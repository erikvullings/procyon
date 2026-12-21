//! What the three vendor stream parsers (Anthropic, Responses, Gemini) share: the `data:` lines,
//! the rule for a reply that stopped at its token limit, and how an `error` event inside a stream
//! is told apart (a busy server may be asked again, a refused request may not).

use serde_json::Value;

use crate::error::LlmError;
use crate::retry::Failure;
use sendril_agent::NativeCall;

/// The JSON events of a streamed reply, in order. Lines that are not `data:` are skipped, and so is
/// the `[DONE]` marker that gateways in front of these APIs may append like OpenAI's chat
/// completions do.
pub(crate) fn events(text: &str) -> impl Iterator<Item = Result<Value, LlmError>> + '_ {
    text.lines().filter_map(|line| {
        let data = line.strip_prefix("data:")?.trim();
        (data != "[DONE]")
            .then(|| serde_json::from_str(data).map_err(|_| LlmError::MalformedResponse))
    })
}

/// The reply text of a body, or why it is not one.
pub(crate) fn utf8(bytes: &[u8]) -> Result<&str, LlmError> {
    std::str::from_utf8(bytes).map_err(|_| LlmError::MalformedResponse)
}

/// The calls a reply keeps: none when it was cut off, because a call's arguments may be incomplete
/// and a half-written call must never reach a tool.
pub(crate) fn kept_calls(cut_off: bool, calls: Vec<NativeCall>) -> Vec<NativeCall> {
    if cut_off { Vec::new() } else { calls }
}

/// An error event of an Anthropic stream (`{"type":"error","error":{"type":"overloaded_error"}}`).
pub(crate) fn anthropic_error(event: &Value) -> Failure {
    let kind = event.pointer("/error/type").and_then(Value::as_str);
    match kind {
        Some("overloaded_error") => {
            Failure::server(LlmError::Transport, "the endpoint is overloaded")
        }
        Some("rate_limit_error") => {
            Failure::server(LlmError::Transport, "the endpoint rate-limited the request")
        }
        Some("api_error" | "timeout_error") => {
            Failure::server(LlmError::Transport, "the endpoint failed")
        }
        Some("authentication_error" | "permission_error") => {
            Failure::fatal(LlmError::Authentication)
        }
        Some("not_found_error") => Failure::fatal(LlmError::ModelUnavailable),
        _ => Failure::fatal(LlmError::Transport),
    }
}

/// An `error` or `response.failed` event of a Responses stream. The code sits in `error.code`,
/// or in `response.error.code` for a failed response.
pub(crate) fn responses_error(event: &Value) -> Failure {
    let code = event
        .pointer("/error/code")
        .or_else(|| event.pointer("/response/error/code"))
        .or_else(|| event.pointer("/code"))
        .and_then(Value::as_str);
    match code {
        Some("server_error" | "rate_limit_exceeded" | "overloaded" | "timeout") => {
            Failure::server(LlmError::Transport, "the endpoint failed or is busy")
        }
        // `insufficient_quota` is a billing state, not a busy moment: asking again does not help,
        // so it falls through to a final failure like any code not listed here.
        Some("invalid_api_key") => Failure::fatal(LlmError::Authentication),
        Some("model_not_found") => Failure::fatal(LlmError::ModelUnavailable),
        _ => Failure::fatal(LlmError::Transport),
    }
}

/// The `error` object of a Gemini stream chunk (`{"error":{"status":"UNAVAILABLE"}}`).
pub(crate) fn gemini_error(event: &Value) -> Failure {
    let status = event.pointer("/error/status").and_then(Value::as_str);
    match status {
        Some("UNAVAILABLE" | "INTERNAL" | "DEADLINE_EXCEEDED" | "RESOURCE_EXHAUSTED") => {
            Failure::server(LlmError::Transport, "the endpoint failed or is busy")
        }
        Some("UNAUTHENTICATED" | "PERMISSION_DENIED") => Failure::fatal(LlmError::Authentication),
        Some("NOT_FOUND") => Failure::fatal(LlmError::ModelUnavailable),
        _ => Failure::fatal(LlmError::Transport),
    }
}
