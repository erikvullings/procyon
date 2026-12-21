//! What a model's reply is, as the agent loop receives it (task 0463): the prose, the tool calls an
//! endpoint made natively, the reasoning it wrote and why it stopped. Native calls travel as
//! values, never as text, so a `TOOL {..}` line the model quotes in its prose cannot run.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One tool call as a native endpoint sent it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeCall {
    /// The endpoint's id for the call; empty when it sent none.
    pub id: String,
    /// The tool's name.
    pub name: String,
    /// The arguments as the endpoint's raw text, valid JSON or not; the loop repairs or rejects it.
    pub arguments: String,
}

/// Why the model stopped writing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum FinishReason {
    /// It finished its answer.
    #[default]
    Stop,
    /// It reached a token limit.
    Length,
    /// It stopped to have its tool calls run.
    ToolCalls,
    /// Any other reason the provider named.
    Other(String),
}

/// The reasoning a model wrote before or between calls. Some providers expect it back, unchanged,
/// within the turn that produced it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reasoning {
    /// The reasoning as text.
    pub text: String,
    /// What a provider needs to accept it back (the field it was sent in, a signature); opaque to
    /// the loop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_payload: Option<Value>,
}

/// A model's reply.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelReply {
    /// What the model wrote, without native calls and reasoning.
    pub text: String,
    /// The calls a native endpoint made, in order. Empty for the text protocol, whose calls are
    /// lines of `text`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<NativeCall>,
    /// The reasoning, when the provider sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<Reasoning>,
    /// Why the model stopped.
    #[serde(default)]
    pub finish: FinishReason,
}

impl ModelReply {
    /// A reply that is only text: what a host of the text protocol, or a test, returns.
    pub fn text_only(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }
}

impl ModelReply {
    /// The reply as one text: the words, then each native call as a `TOOL` line, for a caller that
    /// reads calls from text (the text protocol, and callers that predate typed replies).
    pub fn into_text(self) -> String {
        let mut text = self.text;
        for call in &self.calls {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&crate::protocol::native_tool_call_line(
                Some(&call.id),
                &call.name,
                &call.arguments,
            ));
        }
        text
    }
}

impl From<String> for ModelReply {
    fn from(text: String) -> Self {
        Self::text_only(text)
    }
}

/// A model call that failed and is being asked again (task 0464).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryNotice {
    /// Which attempt comes next, counting the first request as 1.
    pub attempt: u32,
    /// Why the last one failed, in words for the person.
    pub reason: String,
    /// How long until the next request.
    pub wait: std::time::Duration,
    /// Whether the failed attempt had already shown text. The new attempt starts the reply over,
    /// so the host replaces what was shown.
    pub restart: bool,
}
