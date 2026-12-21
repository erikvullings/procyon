//! Provider-neutral request and response types.

use std::collections::BTreeMap;
use std::time::Duration;

use sendril_agent::{Message, ToolSpec};

use crate::thinking::*;

/// Hard application bound on the context window, independent of editable profile or provider
/// metadata. An answer limit, when the person sets one, is bounded by the context window only.
pub const MAX_GENERATION_CONTEXT_WINDOW: u32 = 1_048_576;

#[derive(Clone)]
/// Everything one request to a model endpoint needs, resolved from a saved profile.
/// The API key is redacted from `Debug` output.
pub struct LlmProbeRequest {
    /// The OpenAI-compatible chat-completions URL.
    pub url: String,
    /// Ollama's native `/api/chat` URL; set only for Ollama endpoints, which are used through it.
    pub ollama_generation_url: Option<String>,
    /// The model the request addresses.
    pub model: String,
    /// The header value carrying the key (`Bearer …` or the bare key), if any.
    pub api_key: Option<String>,
    /// The header the key travels in (`authorization`, or `api-key` for Azure).
    pub api_key_header: &'static str,
    /// Further allow-listed headers.
    pub headers: BTreeMap<String, String>,
    /// Idle timeout; generations wait longer for a loading model (see the transport).
    pub timeout: Duration,
    /// How to ask the server not to emit reasoning tokens; `Plain` for everything but the local
    /// OpenAI-compatible presets (strict cloud APIs reject unknown parameters).
    pub reasoning_switch: ReasoningSwitch,
    /// `reasoning_effort` to send to an OpenAI-compatible endpoint (task 0361).
    pub reasoning_effort: Option<&'static str>,
    /// Ollama's `think`.
    pub ollama_think: OllamaThink,
    /// A chat-template switch and its value (`chat_template_kwargs`), for a known model.
    pub template_switch: Option<(&'static str, bool)>,
    /// The wire protocol of `url` (task 0466). Ollama endpoints are told apart by
    /// `ollama_generation_url`, as before.
    pub protocol: crate::WireProtocol,
}

impl LlmProbeRequest {
    /// This request asking for one thinking attempt.
    pub fn with_thinking(&self, attempt: ThinkingAttempt) -> Self {
        Self {
            reasoning_switch: attempt.switch,
            reasoning_effort: attempt.effort,
            ollama_think: attempt.ollama_think,
            template_switch: attempt.template,
            ..self.clone()
        }
    }

    /// Whether the request carries a thinking parameter an endpoint might reject.
    pub(crate) fn asks_thinking(&self) -> bool {
        self.reasoning_switch != ReasoningSwitch::Plain
            || self.reasoning_effort.is_some()
            || self.ollama_think != OllamaThink::Off
            || self.template_switch.is_some()
    }
}

impl std::fmt::Debug for LlmProbeRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LlmProbeRequest")
            .field("url", &self.url)
            .field("ollama_generation_url", &self.ollama_generation_url)
            .field("model", &self.model)
            .field("api_key", &self.api_key.as_ref().map(|_| "[redacted]"))
            .field("api_key_header", &self.api_key_header)
            .field("headers", &self.headers.keys().collect::<Vec<_>>())
            .field("timeout", &self.timeout)
            .field("reasoning_switch", &self.reasoning_switch)
            .field("reasoning_effort", &self.reasoning_effort)
            .field("ollama_think", &self.ollama_think)
            .field("template_switch", &self.template_switch)
            .field("protocol", &self.protocol)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// A raw response of a connection test.
pub struct LlmProbeResponse {
    /// HTTP status.
    pub status: u16,
    /// Body, bounded in size.
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
/// What a model takes beyond text, as the endpoint reports it.
pub struct LlmModelCapabilities {
    /// The model accepts images.
    pub vision: bool,
    /// The model takes native tool calls (Ollama reports this per model).
    pub tools: bool,
}

/// Effective advertised limits; absent fields mean the provider did not disclose them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LlmModelLimits {
    /// The context window in tokens.
    pub context_window: Option<u32>,
    /// The most tokens one answer may have.
    pub maximum_answer_tokens: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// An image sent with a generation.
pub struct LlmImageAttachment {
    /// MIME type, for example `image/png`.
    pub media_type: String,
    /// The encoded image bytes.
    pub data: Vec<u8>,
}

/// The form a generation's reply takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyFormat {
    /// Prose or Markdown, or tool calls.
    Text,
    /// One JSON value, for callers that parse the reply.
    Json,
}

/// Bounded host-owned generation request using a saved profile.
#[derive(Debug, Clone, PartialEq)]
pub struct LlmChatGeneration {
    /// Tools the model may call natively (task 0339). Sent only to endpoints whose model was found
    /// to take them (the host's tool-calling probe); a call comes back as a `TOOL {json}` line in the
    /// reply text (with the endpoint's call id), the same form the text protocol uses.
    pub tools: Vec<ToolSpec>,
    /// Trusted system instruction.
    pub system_prompt: String,
    /// User-role evidence payload. May be empty when `followups` starts with the person's message.
    pub user_prompt: String,
    /// The conversation after `user_prompt` (task 0341): replies with their native calls, one
    /// result per call, and further user messages and notes. Sent as structured messages to an
    /// endpoint that takes the `tools`; folded into `user_prompt` as text otherwise.
    pub followups: Vec<Message>,
    /// Bounded image evidence. Only transports with verified vision support may accept it.
    pub images: Vec<LlmImageAttachment>,
    /// A cap on generated tokens, sent only when there is one: `None` lets the model finish its
    /// answer (a runaway generation is stopped by the response size bound instead). The
    /// profile's own limit, when the person set one, still applies.
    pub maximum_tokens: Option<u32>,
    /// Explicit runtime context request, used only after summary capacity is verified.
    pub context_window: Option<u32>,
    /// Sampling temperature, further bounded by the saved profile. `None` keeps the model's own
    /// default, which the server applies when the field is absent.
    pub temperature: Option<f32>,
    /// What the reply must be. A JSON reply is enforced where the endpoint can (Ollama).
    pub reply: ReplyFormat,
    /// How much the model should think (task 0361).
    pub thinking: ThinkingRequest,
}

/// Result of one generation attempt that may carry a thinking-off switch.
#[derive(Debug, Clone, PartialEq, Eq)]
// One value per generation attempt, consumed at once: boxing the reply would only add an
// allocation.
#[allow(clippy::large_enum_variant)]
pub enum ChatOutcome {
    /// The model answered.
    Generated {
        /// The answer's words; native tool calls are in `calls`, never lines of the text.
        text: String,
        /// The calls a native endpoint made, in order (task 0463).
        calls: Vec<sendril_agent::NativeCall>,
        /// The reasoning the endpoint sent, kept for providers that want it back.
        reasoning: Option<sendril_agent::Reasoning>,
        /// Why the model stopped.
        finish: sendril_agent::FinishReason,
        /// The model produced reasoning tokens although a switch was sent.
        reasoning_seen: bool,
        /// What the call used, when the endpoint reported it (task 0398).
        usage: Option<sendril_agent::TokenUsage>,
    },
    /// The server rejected the request because of the thinking-off parameters.
    Rejected,
}
