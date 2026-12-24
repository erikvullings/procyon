//! Wire formats: request bodies for OpenAI-compatible and Ollama endpoints, streamed and
//! whole-reply parsing (native tool calls become text-protocol lines), limits and status mapping.

use std::error::Error as _;
use std::time::Duration;

use sendril_agent::{FinishReason, Message, NativeCall, Reasoning, ToolSpec};
use serde_json::{Value, json};

use crate::error::LlmError;
use crate::request::*;
use crate::retry::Failure;
use crate::thinking::*;

/// The `/models` URL beside an OpenAI-compatible chat-completions URL.
pub fn models_url(chat_url: &str) -> Option<String> {
    chat_url
        .strip_suffix("/chat/completions")
        .map(|base| format!("{base}/models"))
}

/// The URL that lists the models of the endpoint a chat URL belongs to, for any wire protocol:
/// `/models` beside the chat-completions, Messages or Responses URL (Anthropic's list is asked
/// for 1000 models, its default page being 20), and `/models` of the Gemini API. `None` for
/// Ollama, which has its own listing, and for a URL that does not look like the protocol's.
pub fn models_list_url(protocol: crate::WireProtocol, chat_url: &str) -> Option<String> {
    use crate::WireProtocol::{AnthropicMessages, Gemini, Ollama, OpenAiChat, OpenAiResponses};
    match protocol {
        OpenAiChat => models_url(chat_url),
        AnthropicMessages => chat_url
            .strip_suffix("/messages")
            .map(|base| format!("{base}/models?limit=1000")),
        OpenAiResponses => chat_url
            .strip_suffix("/responses")
            .map(|base| format!("{base}/models")),
        Gemini => chat_url
            .split_once("/models/")
            .map(|(base, _)| format!("{base}/models?pageSize=1000")),
        Ollama => None,
    }
}

/// The model names of a list answer: `data[].id` (OpenAI, Anthropic) or, for Gemini,
/// `models[].name` without its `models/` prefix, keeping the models that can generate content.
pub(crate) fn model_list_ids(protocol: crate::WireProtocol, value: &Value) -> Option<Vec<String>> {
    if protocol == crate::WireProtocol::Gemini {
        return Some(
            value
                .get("models")?
                .as_array()?
                .iter()
                .filter(|model| {
                    model
                        .get("supportedGenerationMethods")
                        .and_then(Value::as_array)
                        .is_none_or(|methods| {
                            methods
                                .iter()
                                .any(|method| method.as_str() == Some("generateContent"))
                        })
                })
                .filter_map(|model| model.get("name").and_then(Value::as_str))
                .map(|name| name.strip_prefix("models/").unwrap_or(name).to_owned())
                .collect(),
        );
    }
    Some(
        value
            .get("data")?
            .as_array()?
            .iter()
            .filter_map(|model| model.get("id").and_then(Value::as_str).map(str::to_owned))
            .collect(),
    )
}

/// The folder oMLX's `/v1/models/status` names for `model`.
pub(crate) fn model_folder(status: &[u8], model: &str) -> Option<std::path::PathBuf> {
    let value: Value = serde_json::from_slice(status).ok()?;
    value
        .get("models")?
        .as_array()?
        .iter()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(model))?
        .get("model_path")?
        .as_str()
        .map(std::path::PathBuf::from)
}

/// Longest `tokenizer_config.json` read for its template (it may list many added tokens).
pub(crate) const MAX_TOKENIZER_CONFIG_BYTES: u64 = 8 * 1024 * 1024;

/// The chat template in a model folder: `chat_template.jinja`, else the one in
/// `tokenizer_config.json`. Bounded in size; anything unreadable is `None`.
pub(crate) async fn read_chat_template(folder: &std::path::Path) -> Option<String> {
    let jinja = folder.join("chat_template.jinja");
    if let Ok(metadata) = tokio::fs::metadata(&jinja).await
        && metadata.is_file()
        && metadata.len() <= crate::model_thinking::template::MAX_TEMPLATE_BYTES as u64
    {
        return tokio::fs::read_to_string(&jinja).await.ok();
    }
    let config = folder.join("tokenizer_config.json");
    let metadata = tokio::fs::metadata(&config).await.ok()?;
    if !metadata.is_file() || metadata.len() > MAX_TOKENIZER_CONFIG_BYTES {
        return None;
    }
    template_from_tokenizer_config(&tokio::fs::read(&config).await.ok()?)
}

/// The `chat_template` of a `tokenizer_config.json`: a string, or the `default` of a named list.
pub fn template_from_tokenizer_config(bytes: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    match value.get("chat_template")? {
        Value::String(template) => Some(template.clone()),
        Value::Array(named) => named
            .iter()
            .find(|entry| entry.get("name").and_then(Value::as_str) == Some("default"))
            .and_then(|entry| entry.get("template")?.as_str().map(str::to_owned)),
        _ => None,
    }
}

/// Removes the chain-of-thought a reasoning model may put inline in its answer
/// (`<think>…</think>`, as emitted by Qwen, DeepSeek-R1, oMLX and LM Studio). A block that is never
/// closed means the model ran out of tokens while thinking, so nothing after it is an answer.
pub fn strip_reasoning(text: &str) -> String {
    const OPEN: &str = "<think>";
    const CLOSE: &str = "</think>";
    let mut rest = text;
    let mut answer = String::with_capacity(text.len());
    while let Some(start) = rest.find(OPEN) {
        answer.push_str(&rest[..start]);
        let after = &rest[start + OPEN.len()..];
        match after.find(CLOSE) {
            Some(end) => rest = &after[end + CLOSE.len()..],
            None => return answer.trim().to_owned(),
        }
    }
    answer.push_str(rest);
    // Some templates open the block in the prompt, so only the closing tag appears in the output.
    let answer = answer
        .rsplit_once(CLOSE)
        .map_or(answer.as_str(), |(_, tail)| tail);
    answer.trim().to_owned()
}

/// Body of an OpenAI-compatible streaming chat request, carrying the thinking-off parameters the
/// given [`ReasoningSwitch`] stands for.
pub(crate) fn openai_generation_body(
    request: &LlmProbeRequest,
    generation: &LlmChatGeneration,
    switch: ReasoningSwitch,
) -> Value {
    let mut messages = vec![json!({"role": "system", "content": generation.system_prompt})];
    if !generation.user_prompt.is_empty() || !generation.images.is_empty() {
        messages.push(json!({"role": "user", "content": openai_user_content(generation)}));
    }
    // Reasoning goes back only within the turn that produced it: a provider that wants it (and one
    // that accepts it) gets it for the replies after the person's latest message.
    let turn_start = generation
        .followups
        .iter()
        .rposition(|message| matches!(message, Message::User(_)))
        .map_or(0, |index| index + 1);
    for (index, message) in generation.followups.iter().enumerate() {
        let mut value = openai_message(message);
        if index >= turn_start {
            replay_reasoning(message, &mut value);
        }
        messages.push(value);
        // The chat format has no images in a `tool` message: a result's images follow it as a
        // user message (task 0472).
        if let Some(images) = result_images_message(message) {
            messages.push(images);
        }
    }
    let mut body = json!({
        "model": request.model,
        "messages": messages,
        "stream": true,
        // The final chunk then carries the token counts (task 0398).
        "stream_options": {"include_usage": true},
    });
    if let Some(maximum) = generation.maximum_tokens {
        body["max_tokens"] = json!(maximum);
    }
    if let Some(temperature) = generation.temperature {
        body["temperature"] = json!(temperature);
    }
    if !generation.tools.is_empty() {
        body["tools"] = tool_definitions(&generation.tools);
    }
    if matches!(
        switch,
        ReasoningSwitch::Both | ReasoningSwitch::TemplateKwargs
    ) {
        body["chat_template_kwargs"] = json!({"enable_thinking": false});
    }
    if matches!(switch, ReasoningSwitch::Both | ReasoningSwitch::EffortNone) {
        body["reasoning_effort"] = json!("none");
    }
    if let Some(effort) = request.reasoning_effort {
        body["reasoning_effort"] = json!(effort);
    }
    if let Some((name, on)) = request.template_switch {
        body["chat_template_kwargs"][name] = json!(on);
    }
    body
}

/// The reasoning a reply came with, put back into its message in the field the endpoint sent it
/// in (`reasoning_content` or `reasoning`).
fn replay_reasoning(message: &Message, value: &mut Value) {
    let Message::Assistant {
        reasoning: Some(reasoning),
        ..
    } = message
    else {
        return;
    };
    let field = reasoning
        .provider_payload
        .as_ref()
        .and_then(|payload| payload.get("field"))
        .and_then(Value::as_str)
        .filter(|field| REASONING_FIELDS.contains(field))
        .unwrap_or(REASONING_FIELDS[0]);
    value[field] = Value::String(reasoning.text.clone());
}

/// The fields endpoints stream reasoning in; the first is the default for replay.
pub(crate) const REASONING_FIELDS: [&str; 2] = ["reasoning_content", "reasoning"];

/// One conversation message in the OpenAI chat format: a reply carries its calls as `tool_calls`
/// (arguments as a JSON string), a result is a `tool` message naming the call's id.
pub(crate) fn openai_message(message: &Message) -> Value {
    match message {
        Message::User(text) | Message::Note(text) => json!({"role": "user", "content": text}),
        Message::Assistant { text, calls, .. } => {
            let prose = Message::prose(text);
            let mut value = json!({"role": "assistant", "content": prose});
            if !calls.is_empty() {
                if prose.is_empty() {
                    value["content"] = Value::Null;
                }
                value["tool_calls"] = calls
                    .iter()
                    .map(|call| {
                        json!({"id": call.id, "type": "function", "function": {
                            "name": call.name,
                            "arguments": call.arguments.to_string(),
                        }})
                    })
                    .collect();
            }
            value
        }
        Message::ToolResult { call_id, text, .. } => {
            json!({"role": "tool", "tool_call_id": call_id, "content": text})
        }
    }
}

/// The user message that carries the images of a tool result, for the OpenAI chat format.
pub(crate) fn result_images_message(message: &Message) -> Option<Value> {
    use base64::Engine as _;

    let Message::ToolResult { name, images, .. } = message else {
        return None;
    };
    if images.is_empty() {
        return None;
    }
    let mut parts = vec![json!({
        "type": "text",
        "text": format!("Image(s) returned by the tool call to {name}:"),
    })];
    parts.extend(images.iter().map(|image| {
        let encoded = base64::engine::general_purpose::STANDARD.encode(&image.data);
        json!({"type": "image_url",
               "image_url": {"url": format!("data:{};base64,{encoded}", image.media_type)}})
    }));
    Some(json!({"role": "user", "content": parts}))
}

/// One conversation message in Ollama's chat format: calls carry their arguments as an object,
/// and a result names its tool (Ollama has no call ids).
pub(crate) fn ollama_message(message: &Message) -> Value {
    match message {
        Message::User(text) | Message::Note(text) => json!({"role": "user", "content": text}),
        Message::Assistant { text, calls, .. } => {
            let mut value = json!({"role": "assistant", "content": Message::prose(text)});
            if !calls.is_empty() {
                value["tool_calls"] = calls
                    .iter()
                    .map(|call| {
                        json!({"function": {"name": call.name, "arguments": call.arguments}})
                    })
                    .collect();
            }
            value
        }
        Message::ToolResult {
            name, text, images, ..
        } => {
            use base64::Engine as _;
            let mut value = json!({"role": "tool", "content": text, "tool_name": name});
            if !images.is_empty() {
                value["images"] = images
                    .iter()
                    .map(|image| base64::engine::general_purpose::STANDARD.encode(&image.data))
                    .collect();
            }
            value
        }
    }
}

/// The `tools` list OpenAI-compatible endpoints and Ollama take.
pub(crate) fn tool_definitions(tools: &[ToolSpec]) -> Value {
    Value::Array(
        tools
            .iter()
            .map(|tool| {
                json!({"type": "function", "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.schema,
                }})
            })
            .collect(),
    )
}

/// The user message: plain text, or a content array with each image as a data URL after the text.
pub(crate) fn openai_user_content(generation: &LlmChatGeneration) -> Value {
    use base64::Engine as _;

    if generation.images.is_empty() {
        return Value::from(generation.user_prompt.as_str());
    }
    let mut parts = vec![json!({"type": "text", "text": generation.user_prompt})];
    parts.extend(generation.images.iter().map(|image| {
        let encoded = base64::engine::general_purpose::STANDARD.encode(&image.data);
        json!({
            "type": "image_url",
            "image_url": {"url": format!("data:{};base64,{encoded}", image.media_type)}
        })
    }));
    Value::Array(parts)
}

pub(crate) fn ollama_generation_body(
    request: &LlmProbeRequest,
    generation: &LlmChatGeneration,
) -> Value {
    use base64::Engine as _;

    let images = generation
        .images
        .iter()
        .map(|image| base64::engine::general_purpose::STANDARD.encode(&image.data))
        .collect::<Vec<_>>();
    let mut options = json!({});
    if let Some(maximum) = generation.maximum_tokens {
        options["num_predict"] = json!(maximum);
    }
    if let Some(temperature) = generation.temperature {
        options["temperature"] = json!(temperature);
    }
    if let Some(context_window) = generation.context_window {
        options["num_ctx"] = Value::from(context_window);
    }
    let mut messages = vec![json!({"role": "system", "content": generation.system_prompt})];
    if !generation.user_prompt.is_empty() || !images.is_empty() {
        messages.push(json!({"role": "user", "content": generation.user_prompt, "images": images}));
    }
    messages.extend(generation.followups.iter().map(ollama_message));
    let mut body = json!({
        "model": request.model,
        "messages": messages,
        "stream": false,
        "think": request.ollama_think.value(),
        "options": options
    });
    if !generation.tools.is_empty() {
        // A JSON-only reply could not be a tool call, so tools replace the JSON constraint.
        body["tools"] = tool_definitions(&generation.tools);
    } else if generation.reply == ReplyFormat::Json {
        body["format"] = json!("json");
    }
    body
}

pub(crate) fn parse_ollama_model_capabilities(
    body: &[u8],
) -> Result<LlmModelCapabilities, LlmError> {
    let value: Value = serde_json::from_slice(body).map_err(|_| LlmError::MalformedResponse)?;
    let capabilities = value
        .get("capabilities")
        .and_then(Value::as_array)
        .ok_or(LlmError::MalformedResponse)?;
    Ok(LlmModelCapabilities {
        vision: capabilities
            .iter()
            .any(|value| value.as_str() == Some("vision")),
        tools: capabilities
            .iter()
            .any(|value| value.as_str() == Some("tools")),
    })
}

pub(crate) fn positive_limit(value: &Value, keys: &[&str]) -> Option<u32> {
    keys.iter().find_map(|key| {
        value
            .get(*key)
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .filter(|value| *value > 0)
    })
}

/// Bounds advertised limits by [`crate::MAX_GENERATION_CONTEXT_WINDOW`].
pub fn cap_model_limits(limits: LlmModelLimits) -> LlmModelLimits {
    LlmModelLimits {
        context_window: limits
            .context_window
            .map(|value| value.min(MAX_GENERATION_CONTEXT_WINDOW)),
        maximum_answer_tokens: limits
            .maximum_answer_tokens
            .map(|value| value.min(MAX_GENERATION_CONTEXT_WINDOW)),
    }
}

pub(crate) fn parse_openai_model_limits(value: &Value, model_id: &str) -> LlmModelLimits {
    let model = value
        .get("data")
        .and_then(Value::as_array)
        .and_then(|models| {
            models
                .iter()
                .find(|model| model.get("id").and_then(Value::as_str) == Some(model_id))
        });
    let Some(model) = model else {
        return LlmModelLimits::default();
    };
    LlmModelLimits {
        context_window: positive_limit(
            model,
            &[
                "context_length",
                "max_context_length",
                "context_window",
                "max_model_len",
            ],
        ),
        maximum_answer_tokens: positive_limit(
            model,
            &["max_output_tokens", "max_completion_tokens", "max_tokens"],
        ),
    }
}

pub(crate) fn parse_ollama_model_limits(value: &Value) -> LlmModelLimits {
    let context_window = value
        .get("model_info")
        .and_then(Value::as_object)
        .and_then(|info| {
            info.get("general.context_length")
                .and_then(Value::as_u64)
                .or_else(|| {
                    info.iter()
                        .find(|(key, _)| key.ends_with(".context_length"))
                        .and_then(|(_, value)| value.as_u64())
                })
        })
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value > 0);
    LlmModelLimits {
        context_window,
        maximum_answer_tokens: None,
    }
}

/// Checks that `bytes` are a complete, well-formed server-sent chat stream.
pub fn validate_streaming_chat(bytes: &[u8]) -> Result<(), LlmError> {
    parse_streaming_chat(bytes).map(|_| ())
}

/// A complete reply's text; a reply cut off at a token limit is an error here.
pub fn parse_streaming_chat(bytes: &[u8]) -> Result<String, LlmError> {
    let reply = parse_streaming_chat_detailed(bytes)?;
    if reply.cut_off {
        return Err(LlmError::ReplyCutOff);
    }
    Ok(reply.text)
}

/// A parsed reply, before the caller decides what a cut-off one is worth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedReply {
    pub(crate) text: String,
    /// The model also produced reasoning (`reasoning_content`/`reasoning`, or `<think>` tags).
    pub(crate) reasoning_seen: bool,
    /// The model stopped at a token limit; `text` is what it wrote until then, without any
    /// native call (a call's arguments may be incomplete).
    pub(crate) cut_off: bool,
    /// What the endpoint reported the call used (task 0398).
    pub(crate) usage: Option<sendril_agent::TokenUsage>,
    /// The native calls, in order; none when the reply was cut off (a call's arguments may be
    /// incomplete). They are values, never lines of `text` (task 0463).
    pub(crate) calls: Vec<NativeCall>,
    /// The reasoning the endpoint streamed, with the field it came in.
    pub(crate) reasoning: Option<Reasoning>,
    /// Why the model stopped.
    pub(crate) finish: FinishReason,
}

/// The usage block of an OpenAI-compatible chunk (`usage` with `prompt_tokens`,
/// `completion_tokens` and, for a cache hit, `prompt_tokens_details.cached_tokens`).
pub(crate) fn openai_usage(value: &Value) -> Option<sendril_agent::TokenUsage> {
    let usage = value.get("usage").filter(|usage| !usage.is_null())?;
    let count = |value: Option<&Value>| value.and_then(Value::as_u64);
    let input = count(usage.get("prompt_tokens"))?;
    Some(sendril_agent::TokenUsage {
        input,
        output: count(usage.get("completion_tokens")).unwrap_or(0),
        cached: count(
            usage
                .get("prompt_tokens_details")
                .and_then(|details| details.get("cached_tokens")),
        )
        .unwrap_or(0),
    })
}

/// The counters of Ollama's final message (`prompt_eval_count`, `eval_count`).
pub(crate) fn ollama_usage(value: &Value) -> Option<sendril_agent::TokenUsage> {
    let input = value.get("prompt_eval_count").and_then(Value::as_u64)?;
    Some(sendril_agent::TokenUsage {
        input,
        output: value.get("eval_count").and_then(Value::as_u64).unwrap_or(0),
        cached: 0,
    })
}

/// Rejects an unfinished generation before its partial text can be parsed as a command.
#[cfg(test)]
pub(crate) fn finish_reply(reply: ParsedReply) -> Result<ParsedReply, LlmError> {
    if reply.cut_off {
        return Err(LlmError::ReplyCutOff);
    }
    Ok(reply)
}

/// The reply as a model call hands it on: a cut-off reply is not an error here but a reply that
/// ended with [`FinishReason::Length`], so the agent loop can ask the model to go on. Callers that
/// need a whole answer turn it into [`LlmError::ReplyCutOff`] themselves.
pub(crate) fn keep_reply(mut reply: ParsedReply) -> ParsedReply {
    if reply.cut_off {
        reply.finish = FinishReason::Length;
        reply.calls.clear();
    }
    reply
}

/// Parses a streamed completion: its content, whether the model also streamed reasoning, and
/// whether it stopped at a token limit.
pub(crate) fn parse_streaming_chat_detailed(bytes: &[u8]) -> Result<ParsedReply, LlmError> {
    let text = std::str::from_utf8(bytes).map_err(|_| LlmError::MalformedResponse)?;
    let mut valid_event = false;
    let mut terminated = false;
    let mut truncated = false;
    let mut content = String::new();
    let mut reasoning_seen = false;
    let mut reasoning_text = String::new();
    let mut reasoning_field = REASONING_FIELDS[0];
    let mut finish = FinishReason::Stop;
    let mut usage = None;
    // Native tool calls arrive in pieces: an id and a name, then argument fragments, by call index.
    let mut tool_calls: Vec<StreamedCall> = Vec::new();
    for line in text.lines() {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data == "[DONE]" {
            terminated = true;
            continue;
        }
        let value: Value = serde_json::from_str(data).map_err(|_| LlmError::MalformedResponse)?;
        let choices = value
            .get("choices")
            .and_then(Value::as_array)
            .ok_or(LlmError::MalformedResponse)?;
        valid_event = true;
        usage = openai_usage(&value).or(usage);
        for choice in choices {
            for key in REASONING_FIELDS {
                if let Some(text) = choice
                    .get("delta")
                    .and_then(|delta| delta.get(key))
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
                {
                    reasoning_seen = true;
                    reasoning_field = key;
                    reasoning_text.push_str(text);
                }
            }
            if let Some(delta) = choice
                .get("delta")
                .and_then(|delta| delta.get("content"))
                .and_then(Value::as_str)
            {
                content.push_str(delta);
            }
        }
        for choice in choices {
            let Some(calls) = choice
                .get("delta")
                .and_then(|delta| delta.get("tool_calls"))
                .and_then(Value::as_array)
            else {
                continue;
            };
            for call in calls {
                let index = call
                    .get("index")
                    .and_then(Value::as_u64)
                    .and_then(|index| usize::try_from(index).ok())
                    .unwrap_or(0)
                    .min(MAX_TOOL_CALLS_PER_REPLY);
                if tool_calls.len() <= index {
                    tool_calls.resize_with(index + 1, StreamedCall::default);
                }
                if let Some(id) = call.get("id").and_then(Value::as_str)
                    && tool_calls[index].id.is_empty()
                {
                    tool_calls[index].id = id.chars().take(MAX_CALL_ID_CHARS).collect();
                }
                let function = call.get("function");
                if let Some(name) = function.and_then(|f| f.get("name")).and_then(Value::as_str) {
                    tool_calls[index].name.push_str(name);
                }
                if let Some(arguments) = function
                    .and_then(|f| f.get("arguments"))
                    .and_then(Value::as_str)
                {
                    tool_calls[index].arguments.push_str(arguments);
                }
            }
        }
        for choice in choices {
            if let Some(reason) = choice
                .get("finish_reason")
                .filter(|reason| !reason.is_null())
            {
                terminated = true;
                truncated |= reason.as_str() == Some("length");
                finish = match reason.as_str() {
                    Some("stop") => FinishReason::Stop,
                    Some("length") => FinishReason::Length,
                    Some("tool_calls") => FinishReason::ToolCalls,
                    Some(other) => FinishReason::Other(other.to_owned()),
                    None => finish,
                };
            }
        }
    }
    if valid_event && terminated {
        // A cut-off reply runs no call: its last call's arguments may be incomplete.
        let calls: Vec<NativeCall> = tool_calls
            .into_iter()
            .filter(|_| !truncated)
            .filter(|call| !call.name.is_empty())
            .map(|call| NativeCall {
                id: call.id,
                name: call.name,
                arguments: call.arguments,
            })
            .collect();
        reasoning_seen |= content.contains("<think>") || content.contains("</think>");
        Ok(ParsedReply {
            text: content,
            reasoning_seen,
            cut_off: truncated,
            usage,
            reasoning: (!reasoning_text.is_empty()).then(|| Reasoning {
                text: reasoning_text,
                provider_payload: Some(json!({ "field": reasoning_field })),
            }),
            finish: if calls.is_empty() {
                finish
            } else {
                FinishReason::ToolCalls
            },
            calls,
        })
    } else {
        Err(LlmError::MalformedResponse)
    }
}

/// Most tool calls looked at in one streamed reply.
pub(crate) const MAX_TOOL_CALLS_PER_REPLY: usize = 16;

/// Longest call id kept from an endpoint.
pub(crate) const MAX_CALL_ID_CHARS: usize = 128;

/// One native call as it streams in.
#[derive(Debug, Clone, Default)]
pub(crate) struct StreamedCall {
    id: String,
    name: String,
    arguments: String,
}

/// A complete Ollama reply's text; one cut off at a token limit is an error here.
#[cfg(test)]
pub(crate) fn parse_ollama_chat(bytes: &[u8]) -> Result<String, LlmError> {
    let reply = parse_ollama_reply(bytes)?;
    if reply.cut_off {
        return Err(LlmError::ReplyCutOff);
    }
    Ok(reply.text)
}

pub(crate) fn parse_ollama_reply(bytes: &[u8]) -> Result<ParsedReply, LlmError> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| LlmError::MalformedResponse)?;
    if value.get("done").and_then(Value::as_bool) != Some(true) {
        return Err(LlmError::MalformedResponse);
    }
    let cut_off = value.get("done_reason").and_then(Value::as_str) == Some("length");
    let message = value.get("message");
    // Native tool calls are values of the reply (task 0463).
    let calls: Vec<NativeCall> = message
        .and_then(|message| message.get("tool_calls"))
        .and_then(Value::as_array)
        // A cut-off reply runs no call: its arguments may be incomplete.
        .filter(|_| !cut_off)
        .map(|calls| {
            calls
                .iter()
                .take(MAX_TOOL_CALLS_PER_REPLY)
                .filter_map(|call| {
                    let function = call.get("function")?;
                    let name = function
                        .get("name")?
                        .as_str()
                        .filter(|name| !name.is_empty())?;
                    Some(NativeCall {
                        id: call
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .chars()
                            .take(MAX_CALL_ID_CHARS)
                            .collect(),
                        name: name.to_owned(),
                        arguments: function
                            .get("arguments")
                            .map(Value::to_string)
                            .unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let content = message
        .and_then(|message| message.get("content"))
        .and_then(Value::as_str)
        .filter(|content| !content.trim().is_empty())
        .map(str::to_owned);
    let text = match content {
        Some(content) => content,
        None if !calls.is_empty() => String::new(),
        None => {
            return Err(if cut_off {
                LlmError::ReplyCutOff
            } else {
                LlmError::MalformedResponse
            });
        }
    };
    Ok(ParsedReply {
        text,
        reasoning_seen: false,
        cut_off,
        usage: ollama_usage(&value),
        reasoning: None,
        finish: if !calls.is_empty() {
            FinishReason::ToolCalls
        } else if cut_off {
            FinishReason::Length
        } else {
            FinishReason::Stop
        },
        calls,
    })
}

/// Most bytes of a refusal's body written to the log.
pub(crate) const MAX_LOGGED_REFUSAL: usize = 2048;

/// The response when its status is a success. Otherwise the endpoint's own explanation (a context
/// that is too long, an unsupported parameter) is logged, since the person only sees that the
/// assistant is unavailable.
pub(crate) async fn refused_generation(
    mut response: reqwest::Response,
) -> Result<reqwest::Response, Failure> {
    let status = response.status().as_u16();
    let Err(error) = classify_http_status(status) else {
        return Ok(response);
    };
    let headers = response.headers().clone();
    let mut body = Vec::new();
    while body.len() < MAX_LOGGED_REFUSAL {
        match tokio::time::timeout(Duration::from_secs(5), response.chunk()).await {
            Ok(Ok(Some(chunk))) => body.extend_from_slice(&chunk),
            _ => break,
        }
    }
    body.truncate(MAX_LOGGED_REFUSAL);
    let body = sendril_agent::redact_secrets(&String::from_utf8_lossy(&body));
    tracing::warn!(status, body = %body, "the chat endpoint refused the request");
    let error = if says_context_too_long(status, &body) {
        LlmError::ContextTooLong
    } else {
        error
    };
    Err(Failure::status(error, status, &headers))
}

/// Whether a refusal says the request does not fit the context window. Servers have no common
/// code for it, so this reads the words of the known ones (OpenAI, Anthropic, Gemini, llama.cpp,
/// vLLM, oMLX, LM Studio).
pub(crate) fn says_context_too_long(status: u16, body: &str) -> bool {
    const PHRASES: &[&str] = &[
        "context_length_exceeded",
        "maximum context length",
        "max context length",
        "context window",
        "context size",
        "prompt is too long",
        "prompt too long",
        "input is too long",
        "exceeds the maximum number of tokens",
    ];
    if status == 413 {
        return true;
    }
    if !matches!(status, 400 | 422) {
        return false;
    }
    let body = body.to_ascii_lowercase();
    PHRASES.iter().any(|phrase| body.contains(phrase))
}

pub(crate) fn classify_http_status(status: u16) -> Result<(), LlmError> {
    match status {
        200..=299 => Ok(()),
        401 | 403 => Err(LlmError::Authentication),
        404 => Err(LlmError::ModelUnavailable),
        _ => Err(LlmError::Transport),
    }
}

/// Classifies a reqwest failure without keeping its message.
pub fn map_reqwest(error: reqwest::Error) -> LlmError {
    if error.is_timeout() {
        LlmError::Timeout
    } else if error.is_connect()
        && error
            .source()
            .is_some_and(|source| source.to_string().to_ascii_lowercase().contains("tls"))
    {
        LlmError::Tls
    } else {
        LlmError::Transport
    }
}
