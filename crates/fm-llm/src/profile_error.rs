//! Normalised outcomes of talking to a configured LLM endpoint: the failure classes, and the
//! network locality a profile is shown with. Shared by the application's profile service and by
//! capabilities that only generate text.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::LlmError;

/// Network locality visible wherever a profile is selected. `Loopback` is the local class: the
/// loopback interface or a private LAN address. Everything else, including host names, is `Cloud`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EndpointLocality {
    /// The loopback interface or a private LAN address.
    Loopback,
    /// Any other endpoint, including host names.
    Cloud,
}

/// Stable normalized failure classes safe for diagnostics and UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LlmTestErrorCategory {
    /// The profile or request is not valid.
    InvalidConfiguration,
    /// Administrator policy denies the endpoint.
    PolicyDenied,
    /// The user has not yet consented to this cloud host.
    ConsentRequired,
    /// The endpoint rejected the credential.
    Authentication,
    /// The model is not available at the endpoint.
    ModelUnavailable,
    /// The request timed out.
    Timeout,
    /// The TLS policy failed.
    Tls,
    /// The response was malformed.
    MalformedResponse,
    /// The request was cancelled.
    Cancelled,
    /// The transport failed.
    Transport,
}

impl LlmTestErrorCategory {
    /// The provider failure this category stands for, for callers that keep only the content-free
    /// category (e.g. a `Copy` answer error) but must still report the reason to the user.
    #[must_use]
    pub const fn into_error(self) -> LlmProfileError {
        match self {
            Self::InvalidConfiguration => LlmProfileError::InvalidConfiguration,
            Self::PolicyDenied => LlmProfileError::PolicyDenied,
            Self::Authentication => LlmProfileError::Authentication,
            Self::ModelUnavailable => LlmProfileError::ModelUnavailable,
            Self::Timeout => LlmProfileError::Timeout,
            Self::Tls => LlmProfileError::Tls,
            Self::MalformedResponse => LlmProfileError::MalformedResponse,
            Self::Cancelled => LlmProfileError::Cancelled,
            Self::ConsentRequired | Self::Transport => LlmProfileError::Transport,
        }
    }
}

/// Typed generation-profile failure with no response or secret content.
#[derive(Debug, Error, PartialEq)]
pub enum LlmProfileError {
    /// The profile or request is not valid.
    #[error("invalid LLM profile configuration")]
    InvalidConfiguration,
    /// The profile does not exist.
    #[error("LLM profile not found")]
    NotFound,
    /// A credential operation failed.
    #[error("LLM credential operation failed")]
    Credential,
    /// Persisting the profile failed.
    #[error("LLM profile persistence failed")]
    Persistence,
    /// Administrator policy denies the endpoint.
    #[error("LLM endpoint denied by administrator policy")]
    PolicyDenied,
    /// The user has not yet consented to this cloud host.
    #[error("cloud consent required for host {0}")]
    ConsentRequired(String),
    /// No endpoint is assigned to the role.
    #[error("no endpoint is assigned to this role")]
    RoleNotAssigned,
    /// The role may not use a cloud endpoint yet.
    #[error("this role may not use a cloud endpoint until cloud use is allowed")]
    CloudEmbeddingNotAllowed,
    /// The image role may not use a cloud endpoint yet.
    #[error("the image role may not use a cloud endpoint until cloud use is allowed for it")]
    CloudImageNotAllowed,
    /// The endpoint rejected the credential.
    #[error("LLM authentication failed")]
    Authentication,
    /// The model is not available at the endpoint.
    #[error("LLM model is unavailable")]
    ModelUnavailable,
    /// The request timed out.
    #[error("LLM request timed out")]
    Timeout,
    /// The TLS policy failed.
    #[error("LLM TLS policy failed")]
    Tls,
    /// The response was malformed.
    #[error("LLM streaming response was malformed")]
    MalformedResponse,
    /// The model stopped at its token limit (`finish_reason: "length"`), so the reply is cut off.
    /// A model that reasons first may spend the whole limit before it writes.
    #[error("the model's reply was cut off at its token limit")]
    ReplyCutOff,
    /// The endpoint refused the prompt itself (a safety filter or policy); asking again is pointless.
    #[error("the endpoint refused the prompt")]
    PromptBlocked,
    /// The request was cancelled.
    #[error("LLM request was cancelled")]
    Cancelled,
    /// The transport failed.
    #[error("LLM transport failed")]
    Transport,
}

impl From<LlmError> for LlmProfileError {
    fn from(error: LlmError) -> Self {
        match error {
            LlmError::InvalidConfiguration => Self::InvalidConfiguration,
            LlmError::Authentication => Self::Authentication,
            LlmError::ModelUnavailable => Self::ModelUnavailable,
            LlmError::Timeout => Self::Timeout,
            LlmError::Tls => Self::Tls,
            LlmError::MalformedResponse => Self::MalformedResponse,
            LlmError::ReplyCutOff => Self::ReplyCutOff,
            LlmError::PromptBlocked => Self::PromptBlocked,
            LlmError::Cancelled => Self::Cancelled,
            LlmError::Transport | LlmError::ContextTooLong => Self::Transport,
        }
    }
}

impl LlmProfileError {
    /// The content-free failure class of this error.
    #[must_use]
    pub const fn category(&self) -> LlmTestErrorCategory {
        match self {
            Self::InvalidConfiguration | Self::NotFound | Self::Credential | Self::Persistence => {
                LlmTestErrorCategory::InvalidConfiguration
            }
            Self::PolicyDenied | Self::CloudEmbeddingNotAllowed | Self::CloudImageNotAllowed => {
                LlmTestErrorCategory::PolicyDenied
            }
            Self::ConsentRequired(_) => LlmTestErrorCategory::ConsentRequired,
            Self::RoleNotAssigned => LlmTestErrorCategory::InvalidConfiguration,
            Self::Authentication => LlmTestErrorCategory::Authentication,
            Self::ModelUnavailable => LlmTestErrorCategory::ModelUnavailable,
            Self::Timeout => LlmTestErrorCategory::Timeout,
            Self::Tls => LlmTestErrorCategory::Tls,
            Self::MalformedResponse | Self::ReplyCutOff | Self::PromptBlocked => {
                LlmTestErrorCategory::MalformedResponse
            }
            Self::Cancelled => LlmTestErrorCategory::Cancelled,
            Self::Transport => LlmTestErrorCategory::Transport,
        }
    }
}
