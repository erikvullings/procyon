//! Provider-neutral LLM access (task 0377): the request and response types, the reqwest transport
//! for OpenAI-compatible and Ollama endpoints with bounded streaming, and thinking-effort
//! negotiation (which parameters ask a model to think, from the model catalogue and its chat
//! template).
//!
//! Saved profiles, roles, consent and host policy are the application's (`fm-application`'s
//! `llm_profiles`); a host builds an [`LlmProbeRequest`] from a profile and hands it to an
//! [`LlmProbeTransport`]. The conversation types (`Message`, `ToolSpec`) come from `sendril-agent`,
//! which stays free of workspace dependencies.

mod error;
mod local;
pub mod model_thinking;
mod preset;
mod profile_error;
mod protocol;
mod request;
mod retry;
mod thinking;
mod transport;
mod urls;
mod vendor_stream;
mod wire;
mod wire_anthropic;
mod wire_gemini;
mod wire_responses;

pub use error::LlmError;
pub use local::{
    FoundServer, LOCAL_PROBE_TIMEOUT, LOCAL_SERVERS, LocalServer, MAX_MODELS, bounded_model_ids,
    find_local_servers,
};
pub use preset::LlmPreset;
pub use profile_error::{EndpointLocality, LlmProfileError, LlmTestErrorCategory};
pub use protocol::WireProtocol;
pub use request::*;
pub use retry::{
    RetryObserver, RetryPolicy, is_retryable_status, notify_retry, observe_retries,
    parse_retry_after, with_retry_policy, without_retries,
};
pub use thinking::*;
pub use transport::*;
pub use urls::{generation_url, ollama_chat_url, openai_chat_url};
pub use wire::{
    cap_model_limits, map_reqwest, models_list_url, models_url, parse_streaming_chat,
    strip_reasoning, template_from_tokenizer_config, validate_streaming_chat,
};

#[cfg(test)]
mod tests;
