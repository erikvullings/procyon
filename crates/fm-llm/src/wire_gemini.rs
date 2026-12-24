//! The Google Gemini `streamGenerateContent` protocol (task 0466). Calls carry no ids on this
//! wire, so one is made up per call and a result is matched to its call by name; the thought
//! signatures a model attaches to its calls are kept in the reply's reasoning payload and sent
//! back with the call, as the API requires for thinking models.

use base64::Engine as _;
use sendril_agent::{FinishReason, Message, NativeCall, Reasoning, TokenUsage};
use serde_json::{Value, json};

use crate::error::LlmError;
use crate::request::*;
use crate::retry::Failure;
use crate::vendor_stream;
use crate::wire::ParsedReply;

fn thinking_budget(effort: &str) -> Option<u32> {
    match effort {
        "minimal" | "low" => Some(1024),
        "medium" => Some(8192),
        "high" | "xhigh" | "max" => Some(24_576),
        _ => None,
    }
}

fn inline(media_type: &str, data: &[u8]) -> Value {
    json!({"inlineData": {"mimeType": media_type,
        "data": base64::engine::general_purpose::STANDARD.encode(data)}})
}

/// The signatures (one per call, in order) a reply's reasoning payload holds.
fn signatures_of(reasoning: Option<&Reasoning>) -> Vec<Option<String>> {
    reasoning
        .and_then(|reasoning| reasoning.provider_payload.as_ref())
        .filter(|payload| payload.get("protocol").and_then(Value::as_str) == Some("gemini"))
        .and_then(|payload| payload.get("signatures")?.as_array().cloned())
        .map(|list| {
            list.iter()
                .map(|sig| sig.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Appends parts to the last content when it has the same role, else starts one.
fn push_parts(contents: &mut Vec<Value>, role: &str, parts: Vec<Value>) {
    if parts.is_empty() {
        return;
    }
    if let Some(last) = contents.last_mut()
        && last["role"] == role
        && let Some(existing) = last["parts"].as_array_mut()
    {
        existing.extend(parts);
        return;
    }
    contents.push(json!({"role": role, "parts": parts}));
}

/// The body of a streaming `generateContent` request.
pub(crate) fn gemini_generation_body(
    request: &LlmProbeRequest,
    generation: &LlmChatGeneration,
) -> Value {
    let mut contents: Vec<Value> = Vec::new();
    let mut first = Vec::new();
    if !generation.user_prompt.is_empty() {
        first.push(json!({"text": generation.user_prompt}));
    }
    first.extend(
        generation
            .images
            .iter()
            .map(|image| inline(&image.media_type, &image.data)),
    );
    push_parts(&mut contents, "user", first);
    for message in &generation.followups {
        match message {
            Message::User(text) | Message::Note(text) => {
                push_parts(&mut contents, "user", vec![json!({"text": text})]);
            }
            Message::Assistant {
                text,
                calls,
                reasoning,
            } => {
                let signatures = signatures_of(reasoning.as_ref());
                let mut parts = Vec::new();
                let prose = Message::prose(text);
                if !prose.is_empty() {
                    parts.push(json!({"text": prose}));
                }
                for (index, call) in calls.iter().enumerate() {
                    let mut part =
                        json!({"functionCall": {"name": call.name, "args": call.arguments}});
                    if let Some(Some(signature)) = signatures.get(index) {
                        part["thoughtSignature"] = json!(signature);
                    }
                    parts.push(part);
                }
                push_parts(&mut contents, "model", parts);
            }
            Message::ToolResult {
                name, text, images, ..
            } => {
                let mut parts = vec![json!({"functionResponse": {"name": name,
                                                                  "response": {"result": text}}})];
                parts.extend(
                    images
                        .iter()
                        .map(|image| inline(&image.media_type, &image.data)),
                );
                push_parts(&mut contents, "user", parts);
            }
        }
    }
    let mut config = json!({});
    if let Some(maximum) = generation.maximum_tokens {
        config["maxOutputTokens"] = json!(maximum);
    }
    if let Some(temperature) = generation.temperature {
        config["temperature"] = json!(temperature);
    }
    if let Some(budget) = request.reasoning_effort.and_then(thinking_budget) {
        config["thinkingConfig"] = json!({"thinkingBudget": budget, "includeThoughts": true});
    }
    let mut body = json!({
        "systemInstruction": {"parts": [{"text": generation.system_prompt}]},
        "contents": contents,
        "generationConfig": config,
    });
    if !generation.tools.is_empty() {
        body["tools"] = json!([{"functionDeclarations": generation.tools.iter().map(|tool| {
            json!({"name": tool.name, "description": tool.description, "parameters": tool.schema})
        }).collect::<Vec<_>>()}]);
    }
    body
}

/// Parses a whole streamed `streamGenerateContent?alt=sse` reply.
pub(crate) fn parse_gemini_stream(bytes: &[u8]) -> Result<ParsedReply, Failure> {
    let text = vendor_stream::utf8(bytes)?;
    let mut answer = String::new();
    let mut thoughts = String::new();
    let mut calls = Vec::new();
    let mut signatures = Vec::new();
    let mut usage = None;
    let mut finish_reason: Option<String> = None;
    let mut blocked = false;
    for event in vendor_stream::events(text) {
        let value = event?;
        if value.get("error").is_some() {
            return Err(vendor_stream::gemini_error(&value));
        }
        // A prompt the safety filter refused arrives with no candidates and a block reason.
        blocked |= value.pointer("/promptFeedback/blockReason").is_some();
        if let Some(u) = value.get("usageMetadata") {
            let count = |key: &str| u.get(key).and_then(Value::as_u64).unwrap_or(0);
            usage = Some(TokenUsage {
                input: count("promptTokenCount"),
                output: count("candidatesTokenCount") + count("thoughtsTokenCount"),
                cached: count("cachedContentTokenCount"),
            });
        }
        let Some(candidate) = value.pointer("/candidates/0") else {
            continue;
        };
        for part in candidate
            .pointer("/content/parts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(call) = part.get("functionCall") {
                calls.push(NativeCall {
                    // Vertex AI may send an id; the Developer API does not, so the call's position
                    // makes one. Results are paired by position, which Gemini does as well.
                    id: call
                        .get("id")
                        .and_then(Value::as_str)
                        .map_or_else(|| format!("call_{}", calls.len() + 1), str::to_owned),
                    name: call
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    arguments: call
                        .get("args")
                        .map_or_else(|| "{}".to_owned(), Value::to_string),
                });
                signatures.push(
                    part.get("thoughtSignature")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                );
            } else if let Some(fragment) = part.get("text").and_then(Value::as_str) {
                if part.get("thought").and_then(Value::as_bool) == Some(true) {
                    thoughts.push_str(fragment);
                } else {
                    answer.push_str(fragment);
                }
            }
        }
        if let Some(reason) = candidate.get("finishReason").and_then(Value::as_str) {
            finish_reason = Some(reason.to_owned());
        }
    }
    let Some(reason) = finish_reason else {
        return Err(if blocked {
            LlmError::PromptBlocked
        } else {
            LlmError::MalformedResponse
        }
        .into());
    };
    let (finish, cut_off) = match reason.as_str() {
        "MAX_TOKENS" => (FinishReason::Length, true),
        "STOP" if calls.is_empty() => (FinishReason::Stop, false),
        "STOP" => (FinishReason::ToolCalls, false),
        other => (FinishReason::Other(other.to_owned()), false),
    };
    let reasoning_seen = !thoughts.is_empty() || signatures.iter().any(Option::is_some);
    Ok(ParsedReply {
        text: answer,
        reasoning_seen,
        cut_off,
        usage,
        calls: vendor_stream::kept_calls(cut_off, calls),
        reasoning: reasoning_seen.then(|| Reasoning {
            text: thoughts,
            provider_payload: Some(json!({"protocol": "gemini", "signatures": signatures})),
        }),
        finish,
    })
}

/// The fragment of thought a streamed line carries.
pub(crate) fn gemini_reasoning(line: &str) -> Option<String> {
    gemini_parts(line, true)
}

/// The fragment of answer text a streamed line carries, for live display.
pub(crate) fn gemini_fragment(line: &str) -> Option<String> {
    gemini_parts(line, false)
}

/// The text of a streamed line's parts that are thoughts, or of those that are not.
fn gemini_parts(line: &str, thoughts: bool) -> Option<String> {
    let value: Value = serde_json::from_str(line.trim().strip_prefix("data:")?.trim()).ok()?;
    let text: String = value
        .pointer("/candidates/0/content/parts")?
        .as_array()?
        .iter()
        .filter(|part| (part.get("thought").and_then(Value::as_bool) == Some(true)) == thoughts)
        .filter_map(|part| part.get("text")?.as_str())
        .collect();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests;
