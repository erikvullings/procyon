//! The Anthropic Messages protocol (task 0466): the request body from the provider-neutral
//! conversation, and the parse of its server-sent event stream. Thinking blocks come back with
//! their signatures and are replayed within a turn; the system prompt, the last tool and the
//! compaction summary carry cache breakpoints; usage includes cache reads and writes.

use base64::Engine as _;
use sendril_agent::{FinishReason, Message, NativeCall, Reasoning, TokenUsage};
use serde_json::{Value, json};

use crate::error::LlmError;
use crate::request::*;
use crate::retry::Failure;
use crate::vendor_stream;
use crate::wire::ParsedReply;

/// The API version header value.
pub(crate) const ANTHROPIC_VERSION: &str = "2023-06-01";
/// `max_tokens` when the caller sets none (the API requires one).
const DEFAULT_MAX_TOKENS: u32 = 16_384;
/// Room left for the answer on top of the thinking budget.
const ANSWER_ROOM: u32 = 4096;
/// Smallest thinking budget the API accepts.
const MIN_BUDGET: u32 = 1024;

fn ephemeral() -> Value {
    json!({"type": "ephemeral"})
}

/// The thinking budget an effort stands for.
fn budget_of(effort: &str) -> Option<u32> {
    match effort {
        "minimal" | "low" => Some(MIN_BUDGET.max(2048)),
        "medium" => Some(8192),
        "high" | "xhigh" | "max" => Some(16_384),
        _ => None,
    }
}

fn image_block(image: &LlmImageAttachment) -> Value {
    json!({"type": "image", "source": {
        "type": "base64",
        "media_type": image.media_type,
        "data": base64::engine::general_purpose::STANDARD.encode(&image.data),
    }})
}

fn part_block(image: &sendril_agent::ImagePart) -> Value {
    image_block(&LlmImageAttachment {
        media_type: image.media_type.clone(),
        data: image.data.clone(),
    })
}

/// Appends `content` blocks to the last message when it has the same role, else starts one:
/// consecutive turns of one role are one message here.
fn push_blocks(messages: &mut Vec<Value>, role: &str, blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    if let Some(last) = messages.last_mut()
        && last["role"] == role
        && let Some(content) = last["content"].as_array_mut()
    {
        content.extend(blocks);
        return;
    }
    messages.push(json!({"role": role, "content": blocks}));
}

/// The thinking blocks a reply carried, as stored in its [`Reasoning`] payload.
fn replayed_blocks(reasoning: Option<&Reasoning>) -> Vec<Value> {
    reasoning
        .and_then(|reasoning| reasoning.provider_payload.as_ref())
        .filter(|payload| payload.get("protocol").and_then(Value::as_str) == Some("anthropic"))
        .and_then(|payload| payload.get("blocks")?.as_array().cloned())
        .unwrap_or_default()
}

/// The body of a streaming Messages request.
pub(crate) fn anthropic_generation_body(
    request: &LlmProbeRequest,
    generation: &LlmChatGeneration,
) -> Value {
    let mut messages: Vec<Value> = Vec::new();
    let mut first = Vec::new();
    if !generation.user_prompt.is_empty() {
        first.push(json!({"type": "text", "text": generation.user_prompt}));
    }
    first.extend(generation.images.iter().map(image_block));
    push_blocks(&mut messages, "user", first);
    let mut summary_at = None;
    for message in &generation.followups {
        match message {
            Message::User(text) => {
                push_blocks(
                    &mut messages,
                    "user",
                    vec![json!({"type": "text", "text": text})],
                );
            }
            Message::Note(text) => {
                push_blocks(
                    &mut messages,
                    "user",
                    vec![json!({"type": "text", "text": text})],
                );
                if text.starts_with(sendril_agent::compact::COMPACTED_INTRO) {
                    summary_at = Some(messages.len() - 1);
                }
            }
            Message::Assistant {
                text,
                calls,
                reasoning,
            } => {
                let mut blocks = replayed_blocks(reasoning.as_ref());
                let prose = Message::prose(text);
                if !prose.is_empty() {
                    blocks.push(json!({"type": "text", "text": prose}));
                }
                blocks.extend(calls.iter().map(|call| {
                    json!({"type": "tool_use", "id": call.id, "name": call.name,
                           "input": call.arguments})
                }));
                push_blocks(&mut messages, "assistant", blocks);
            }
            Message::ToolResult {
                call_id,
                text,
                images,
                ..
            } => {
                let content = if images.is_empty() {
                    json!(text)
                } else {
                    let mut parts = vec![json!({"type": "text", "text": text})];
                    parts.extend(images.iter().map(part_block));
                    Value::Array(parts)
                };
                push_blocks(
                    &mut messages,
                    "user",
                    vec![
                        json!({"type": "tool_result", "tool_use_id": call_id, "content": content}),
                    ],
                );
            }
        }
    }
    // The compaction summary ends a stable prefix: everything up to it is cacheable.
    if let Some(index) = summary_at
        && let Some(block) = messages[index]["content"]
            .as_array_mut()
            .and_then(|blocks| blocks.last_mut())
    {
        block["cache_control"] = ephemeral();
    }
    let budget = request.reasoning_effort.and_then(budget_of);
    let requested = generation.maximum_tokens.unwrap_or(DEFAULT_MAX_TOKENS);
    let max_tokens = match budget {
        Some(budget) => requested.max(budget + ANSWER_ROOM),
        None => requested,
    };
    let mut body = json!({
        "model": request.model,
        "max_tokens": max_tokens,
        "stream": true,
        "system": [{"type": "text", "text": generation.system_prompt,
                    "cache_control": ephemeral()}],
        "messages": messages,
    });
    if !generation.tools.is_empty() {
        let mut tools: Vec<Value> = generation
            .tools
            .iter()
            .map(|tool| {
                json!({"name": tool.name, "description": tool.description,
                       "input_schema": tool.schema})
            })
            .collect();
        if let Some(last) = tools.last_mut() {
            last["cache_control"] = ephemeral();
        }
        body["tools"] = Value::Array(tools);
    }
    match budget {
        // Thinking needs the default temperature.
        Some(budget) => body["thinking"] = json!({"type": "enabled", "budget_tokens": budget}),
        None => {
            if let Some(temperature) = generation.temperature {
                body["temperature"] = json!(temperature);
            }
        }
    }
    body
}

/// What one streamed content block has collected.
enum Block {
    Text,
    Thinking {
        text: String,
        signature: String,
    },
    Redacted(Value),
    ToolUse {
        id: String,
        name: String,
        input: String,
    },
}

/// The usage block of a `message_start` or `message_delta` event, with cache reads and writes
/// counted into the input (`input_tokens` excludes them).
fn usage_of(usage: &Value, into: &mut TokenUsage) {
    let count = |key: &str| usage.get(key).and_then(Value::as_u64);
    if let Some(input) = count("input_tokens") {
        let read = count("cache_read_input_tokens").unwrap_or(0);
        let written = count("cache_creation_input_tokens").unwrap_or(0);
        into.input = input + read + written;
        into.cached = read;
    }
    if let Some(output) = count("output_tokens") {
        into.output = output;
    }
}

/// Parses a whole streamed Messages reply.
pub(crate) fn parse_anthropic_stream(bytes: &[u8]) -> Result<ParsedReply, Failure> {
    let text = vendor_stream::utf8(bytes)?;
    let mut blocks: Vec<(usize, Block)> = Vec::new();
    let mut answer = String::new();
    let mut usage = TokenUsage::default();
    let mut saw_usage = false;
    let mut stop = None;
    let mut started = false;
    let mut ended = false;
    for event in vendor_stream::events(text) {
        let value = event?;
        let index = value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
        match value.get("type").and_then(Value::as_str) {
            Some("message_start") => {
                started = true;
                if let Some(u) = value.pointer("/message/usage") {
                    usage_of(u, &mut usage);
                    saw_usage = true;
                }
            }
            Some("content_block_start") => {
                let block = value.get("content_block").unwrap_or(&Value::Null);
                let kind = block.get("type").and_then(Value::as_str);
                let started_block = match kind {
                    Some("text") => {
                        if let Some(first) = block.get("text").and_then(Value::as_str) {
                            answer.push_str(first);
                        }
                        Block::Text
                    }
                    Some("thinking") => Block::Thinking {
                        text: String::new(),
                        signature: String::new(),
                    },
                    Some("redacted_thinking") => Block::Redacted(block.clone()),
                    Some("tool_use") => Block::ToolUse {
                        id: block
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                        name: block
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned(),
                        input: String::new(),
                    },
                    _ => Block::Text,
                };
                blocks.push((index, started_block));
            }
            Some("content_block_delta") => {
                let delta = value.get("delta").unwrap_or(&Value::Null);
                let slot = blocks.iter_mut().rev().find(|(i, _)| *i == index);
                match (delta.get("type").and_then(Value::as_str), slot) {
                    (Some("text_delta"), _) => {
                        if let Some(fragment) = delta.get("text").and_then(Value::as_str) {
                            answer.push_str(fragment);
                        }
                    }
                    (Some("thinking_delta"), Some((_, Block::Thinking { text, .. }))) => {
                        text.push_str(delta.get("thinking").and_then(Value::as_str).unwrap_or(""));
                    }
                    (Some("signature_delta"), Some((_, Block::Thinking { signature, .. }))) => {
                        signature
                            .push_str(delta.get("signature").and_then(Value::as_str).unwrap_or(""));
                    }
                    (Some("input_json_delta"), Some((_, Block::ToolUse { input, .. }))) => {
                        input.push_str(
                            delta
                                .get("partial_json")
                                .and_then(Value::as_str)
                                .unwrap_or(""),
                        );
                    }
                    _ => {}
                }
            }
            Some("message_delta") => {
                if let Some(u) = value.get("usage") {
                    usage_of(u, &mut usage);
                    saw_usage = true;
                }
                stop = value
                    .pointer("/delta/stop_reason")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or(stop);
            }
            Some("message_stop") => ended = true,
            Some("error") => return Err(vendor_stream::anthropic_error(&value)),
            _ => {}
        }
    }
    if !started || !ended {
        return Err(LlmError::MalformedResponse.into());
    }
    let mut calls = Vec::new();
    let mut thinking = String::new();
    let mut replay = Vec::new();
    for (_, block) in blocks {
        match block {
            Block::ToolUse { id, name, input } => calls.push(NativeCall {
                id,
                name,
                arguments: if input.trim().is_empty() {
                    "{}".to_owned()
                } else {
                    input
                },
            }),
            Block::Thinking { text, signature } => {
                thinking.push_str(&text);
                replay.push(json!({"type": "thinking", "thinking": text, "signature": signature}));
            }
            Block::Redacted(block) => replay.push(block),
            Block::Text => {}
        }
    }
    let (finish, cut_off) = match stop.as_deref() {
        Some("max_tokens") => (FinishReason::Length, true),
        Some("tool_use") => (FinishReason::ToolCalls, false),
        Some("end_turn" | "stop_sequence") | None => (FinishReason::Stop, false),
        Some(other) => (FinishReason::Other(other.to_owned()), false),
    };
    let reasoning_seen = !replay.is_empty();
    Ok(ParsedReply {
        text: answer,
        reasoning_seen,
        cut_off,
        usage: saw_usage.then_some(usage),
        calls: vendor_stream::kept_calls(cut_off, calls),
        reasoning: reasoning_seen.then(|| Reasoning {
            text: thinking,
            provider_payload: Some(json!({"protocol": "anthropic", "blocks": replay})),
        }),
        finish,
    })
}

/// The fragment of a call's arguments a streamed line carries.
pub(crate) fn anthropic_tool_input(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line.trim().strip_prefix("data:")?.trim()).ok()?;
    let delta = value.get("delta")?;
    (delta.get("type")?.as_str()? == "input_json_delta")
        .then(|| delta.get("partial_json")?.as_str().map(str::to_owned))
        .flatten()
        .filter(|text| !text.is_empty())
}

/// The fragment of thinking a streamed line carries.
pub(crate) fn anthropic_reasoning(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line.trim().strip_prefix("data:")?.trim()).ok()?;
    let delta = value.get("delta")?;
    (delta.get("type")?.as_str()? == "thinking_delta")
        .then(|| delta.get("thinking")?.as_str().map(str::to_owned))
        .flatten()
        .filter(|text| !text.is_empty())
}

/// The fragment of text a streamed line carries, for live display.
pub(crate) fn anthropic_fragment(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line.trim().strip_prefix("data:")?.trim()).ok()?;
    if value.get("type")?.as_str()? != "content_block_delta" {
        return None;
    }
    let delta = value.get("delta")?;
    (delta.get("type")?.as_str()? == "text_delta")
        .then(|| delta.get("text")?.as_str().map(str::to_owned))
        .flatten()
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests;
