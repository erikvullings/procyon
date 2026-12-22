//! Typed transport failures, free of response bodies and secrets.

use thiserror::Error;

/// Why a request to a model endpoint failed. Carries no response or secret content.
#[derive(Debug, Clone, Copy, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum LlmError {
    /// The request cannot be built from the given configuration.
    #[error("invalid LLM endpoint configuration")]
    InvalidConfiguration,
    #[error("LLM authentication failed")]
    /// The endpoint refused the credentials (HTTP 401 or 403).
    Authentication,
    #[error("LLM model is unavailable")]
    /// The endpoint does not serve the requested model (HTTP 404).
    ModelUnavailable,
    #[error("LLM request timed out")]
    /// No reply within the request's time limit.
    Timeout,
    #[error("LLM TLS policy failed")]
    /// The TLS handshake or certificate check failed.
    Tls,
    #[error("LLM streaming response was malformed")]
    /// The reply was not the protocol the endpoint claims to speak.
    MalformedResponse,
    /// The model stopped at its token limit (`finish_reason: "length"`), so the reply is cut off.
    /// A model that reasons first may spend the whole limit before it writes.
    #[error("the model's reply was cut off at its token limit")]
    ReplyCutOff,
    /// The endpoint refused the prompt itself (a safety filter or policy), so asking again is pointless.
    #[error("the endpoint refused the prompt")]
    PromptBlocked,
    #[error("LLM request was cancelled")]
    /// The caller cancelled the request.
    Cancelled,
    /// The endpoint refused the request because it does not fit the model's context window, so it
    /// must be made shorter before asking again.
    #[error("the request is too long for the model's context window")]
    ContextTooLong,
    #[error("LLM transport failed")]
    /// Any other connection or HTTP failure.
    Transport,
}
