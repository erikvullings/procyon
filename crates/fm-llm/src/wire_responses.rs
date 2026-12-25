//! The OpenAI Responses protocol (task 0466): request body from the provider-neutral conversation
//! and the parse of its event stream. Reasoning items (with their encrypted content) are carried
//! between the steps of a turn, so a reasoning model keeps its chain of thought across tool calls;
//! the conversation is sent in full with `store: false`, so no server-side state is assumed.

use base64::Engine as _;
use sendril_agent::{FinishReason, Message, NativeCall, Reasoning, TokenUsage};
use serde_json::{Value, json};

use crate::error::LlmError;
use crate::request::*;
use crate::retry::Failure;
use crate::vendor_stream;
use crate::wire::ParsedReply;

fn data_url(media_type: &str, data: &[u8]) -> String {
    format!(
        "data:{media_type};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(data)
    )
}

fn image_item(media_type: &str, data: &[u8]) -> Value {
    json!({"type": "input_image", "image_url": data_url(media_type, data)})
}

/// The reasoning items a reply carried, as stored in its [`Reasoning`] payload.
fn replayed_items(reasoning: Option<&Reasoning>) -> Vec<Value> {
    reasoning
        .and_then(|reasoning| reasoning.provider_payload.as_ref())
        .filter(|payload| {
            payload.get("protocol").and_then(Value::as_str) == Some("openai_responses")
        })
        .and_then(|payload| payload.get("items")?.as_array().cloned())
        .unwrap_or_default()
}

/// The body of a streaming Responses request.
pub(crate) fn responses_generation_body(
    request: &LlmProbeRequest,
    generation: &LlmChatGeneration,
) -> Value {
    let mut input: Vec<Value> = Vec::new();
    let mut first = Vec::new();
    if !generation.user_prompt.is_empty() {
        first.push(json!({"type": "input_text", "text": generation.user_prompt}));
    }
    first.extend(
        generation
            .images
            .iter()
            .map(|image| image_item(&image.media_type, &image.data)),
    );
    if !first.is_empty() {
        input.push(json!({"role": "user", "content": first}));
    }
    for message in &generation.followups {
        match message {
            Message::User(text) | Message::Note(text) => {
                input.push(
                    json!({"role": "user", "content": [{"type": "input_text", "text": text}]}),
                );
            }
            Message::Assistant {
                text,
                calls,
                reasoning,
            } => {
                input.extend(replayed_items(reasoning.as_ref()));
                let prose = Message::prose(text);
                if !prose.is_empty() {
                    input.push(json!({"role": "assistant",
                                      "content": [{"type": "output_text", "text": prose}]}));
                }
                input.extend(calls.iter().map(|call| {
                    json!({"type": "function_call", "call_id": call.id, "name": call.name,
                           "arguments": call.arguments.to_string()})
                }));
            }
            Message::ToolResult {
                call_id,
                name,
                text,
                images,
            } => {
                input.push(
                    json!({"type": "function_call_output", "call_id": call_id, "output": text}),
                );
                if !images.is_empty() {
                    // A function output holds text only: the images follow as a user message.
                    let mut parts = vec![json!({"type": "input_text",
                                                "text": format!("Image(s) returned by {name}:")})];
                    parts.extend(
                        images
                            .iter()
                            .map(|image| image_item(&image.media_type, &image.data)),
                    );
                    input.push(json!({"role": "user", "content": parts}));
                }
            }
        }
    }
    let mut body = json!({
        "model": request.model,
        "instructions": generation.system_prompt,
        "input": input,
        "stream": true,
        "store": false,
    });
    if let Some(maximum) = generation.maximum_tokens {
        body["max_output_tokens"] = json!(maximum);
    }
    if let Some(effort) = request.reasoning_effort {
        body["reasoning"] = json!({"effort": effort, "summary": "auto"});
        body["include"] = json!(["reasoning.encrypted_content"]);
    } else if let Some(temperature) = generation.temperature {
        body["temperature"] = json!(temperature);
    }
    if !generation.tools.is_empty() {
        body["tools"] = generation
            .tools
            .iter()
            .map(|tool| {
                json!({"type": "function", "name": tool.name,
                       "description": tool.description, "parameters": tool.schema})
            })
            .collect();
    }
    body
}

/// Parses a whole streamed Responses reply.
pub(crate) fn parse_responses_stream(bytes: &[u8]) -> Result<ParsedReply, Failure> {
    let text = vendor_stream::utf8(bytes)?;
    let mut answer = String::new();
    let mut calls = Vec::new();
    let mut replay = Vec::new();
    let mut summary = String::new();
    let mut usage = None;
    let mut finish = None;
    let mut ended = false;
    for event in vendor_stream::events(text) {
        let value = event?;
        match value.get("type").and_then(Value::as_str) {
            Some("response.output_text.delta") => {
                answer.push_str(value.get("delta").and_then(Value::as_str).unwrap_or(""));
            }
            Some("response.output_item.done") => {
                let item = value.get("item").unwrap_or(&Value::Null);
                match item.get("type").and_then(Value::as_str) {
                    Some("function_call") => calls.push(NativeCall {
                        id: item
                            .get("call_id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                        name: item
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                        arguments: item
                            .get("arguments")
                            .and_then(Value::as_str)
                            .filter(|arguments| !arguments.trim().is_empty())
                            .unwrap_or("{}")
                            .to_owned(),
                    }),
                    Some("reasoning") => {
                        for part in item
                            .get("summary")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                        {
                            summary
                                .push_str(part.get("text").and_then(Value::as_str).unwrap_or(""));
                        }
                        replay.push(item.clone());
                    }
                    _ => {}
                }
            }
            Some(kind @ ("response.completed" | "response.incomplete")) => {
                ended = true;
                let response = value.get("response").unwrap_or(&Value::Null);
                if let Some(u) = response.get("usage").filter(|u| !u.is_null()) {
                    usage = Some(TokenUsage {
                        input: u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
                        output: u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
                        cached: u
                            .pointer("/input_tokens_details/cached_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0),
                    });
                }
                if kind == "response.incomplete" {
                    finish = Some(
                        match response
                            .pointer("/incomplete_details/reason")
                            .and_then(Value::as_str)
                        {
                            Some("max_output_tokens") => FinishReason::Length,
                            Some(other) => FinishReason::Other(other.to_owned()),
                            None => FinishReason::Other("incomplete".to_owned()),
                        },
                    );
                }
            }
            Some("response.failed" | "error") => {
                return Err(vendor_stream::responses_error(&value));
            }
            _ => {}
        }
    }
    if !ended {
        return Err(LlmError::MalformedResponse.into());
    }
    let finish = finish.unwrap_or(if calls.is_empty() {
        FinishReason::Stop
    } else {
        FinishReason::ToolCalls
    });
    let cut_off = finish == FinishReason::Length;
    let reasoning_seen = !replay.is_empty();
    Ok(ParsedReply {
        text: answer,
        reasoning_seen,
        cut_off,
        usage,
        calls: vendor_stream::kept_calls(cut_off, calls),
        reasoning: reasoning_seen.then(|| Reasoning {
            text: summary,
            provider_payload: Some(json!({"protocol": "openai_responses", "items": replay})),
        }),
        finish,
    })
}

/// The fragment of reasoning (or its summary) a streamed line carries.
pub(crate) fn responses_reasoning(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line.trim().strip_prefix("data:")?.trim()).ok()?;
    matches!(
        value.get("type")?.as_str()?,
        "response.reasoning_summary_text.delta" | "response.reasoning_text.delta"
    )
    .then(|| value.get("delta")?.as_str().map(str::to_owned))
    .flatten()
    .filter(|text| !text.is_empty())
}

/// The fragment of a call's arguments a streamed line carries.
pub(crate) fn responses_tool_input(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line.trim().strip_prefix("data:")?.trim()).ok()?;
    (value.get("type")?.as_str()? == "response.function_call_arguments.delta")
        .then(|| value.get("delta")?.as_str().map(str::to_owned))
        .flatten()
        .filter(|text| !text.is_empty())
}

/// The fragment of answer text a streamed line carries, for live display.
pub(crate) fn responses_fragment(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line.trim().strip_prefix("data:")?.trim()).ok()?;
    (value.get("type")?.as_str()? == "response.output_text.delta")
        .then(|| value.get("delta")?.as_str().map(str::to_owned))
        .flatten()
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests;
