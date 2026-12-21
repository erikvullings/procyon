//! The failures the knowledge subsystem reports to its caller.
//!
//! `fm-application` maps them onto its own `ApplicationError`; this crate never depends on it.

use fm_vfs::VfsError;
use thiserror::Error;

use sendril_llm::LlmProfileError;

use crate::rejection::{Rejection, reason};

/// A failure the knowledge subsystem reports.
#[derive(Debug, Error)]
pub enum KnowledgeError {
    /// The requested resource does not exist.
    #[error("resource not found")]
    NotFound,
    /// The caller is not permitted to perform this action.
    #[error("permission denied")]
    PermissionDenied,
    /// The request failed validation.
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    /// The request was rejected for a stable, localisable reason.
    #[error("{}", .0.message)]
    Rejected(Rejection),
    /// A native platform or provider call failed for a stable, localisable reason.
    #[error("{}", .0.message)]
    PlatformFailed(Rejection),
    /// The capability or the location's provider is unavailable.
    #[error("provider unavailable")]
    ProviderUnavailable,
    /// The operation was cancelled by the caller.
    #[error("operation cancelled")]
    OperationCancelled,
    /// The inspected knowledge evidence set is no longer cached, so retrieval must run again.
    #[error("the inspected knowledge evidence set is no longer available; run the search again")]
    KnowledgeEvidenceRefreshRequired {
        /// Fingerprint the caller asked to answer from.
        evidence_fingerprint: String,
    },
    /// A virtual-file-system provider failed.
    #[error(transparent)]
    Provider(#[from] VfsError),
    /// A credential the operation needs is missing.
    #[error("credential required")]
    CredentialRequired,
    /// An unexpected, unclassified failure occurred.
    #[error("internal error")]
    Internal,
}

impl From<Rejection> for KnowledgeError {
    fn from(rejection: Rejection) -> Self {
        Self::Rejected(rejection)
    }
}

impl From<LlmProfileError> for KnowledgeError {
    fn from(error: LlmProfileError) -> Self {
        match error {
            LlmProfileError::NotFound => Self::NotFound,
            LlmProfileError::InvalidConfiguration => {
                Rejection::new(reason::LLM_PROFILE_INVALID, "LLM profile failed validation").into()
            }
            LlmProfileError::PolicyDenied => Self::PermissionDenied,
            LlmProfileError::RoleNotAssigned => Rejection::new(
                reason::LLM_ROLE_NOT_ASSIGNED,
                "no AI endpoint is assigned to this role",
            )
            .into(),
            LlmProfileError::CloudEmbeddingNotAllowed => Rejection::new(
                reason::LLM_CLOUD_EMBEDDING_NOT_ALLOWED,
                "cloud use must be allowed for this role before its endpoint can be used",
            )
            .into(),
            LlmProfileError::CloudImageNotAllowed => Rejection::new(
                reason::LLM_CLOUD_IMAGE_NOT_ALLOWED,
                "cloud use must be allowed for the image role before its endpoint can be used",
            )
            .into(),
            LlmProfileError::ConsentRequired(host) => Rejection::new(
                reason::CLOUD_CONSENT_REQUIRED,
                format!("cloud consent is required before using {host}"),
            )
            .with("host", host)
            .into(),
            // Not `InvalidCredential`, whose message talks about an archive password.
            LlmProfileError::Authentication => Self::PlatformFailed(Rejection::new(
                reason::LLM_AUTHENTICATION,
                "the AI service requires a valid API key",
            )),
            LlmProfileError::Cancelled => Self::OperationCancelled,
            LlmProfileError::Credential => Self::CredentialRequired,
            LlmProfileError::ModelUnavailable => Rejection::new(
                reason::LLM_MODEL_UNAVAILABLE,
                "the configured LLM model is unavailable",
            )
            .into(),
            LlmProfileError::Timeout => {
                Self::PlatformFailed(Rejection::new(reason::LLM_TIMEOUT, error.to_string()))
            }
            LlmProfileError::Tls => {
                Self::PlatformFailed(Rejection::new(reason::LLM_TLS, error.to_string()))
            }
            LlmProfileError::MalformedResponse
            | LlmProfileError::ReplyCutOff
            | LlmProfileError::PromptBlocked => Self::PlatformFailed(Rejection::new(
                reason::LLM_MALFORMED_RESPONSE,
                error.to_string(),
            )),
            LlmProfileError::Transport => {
                Self::PlatformFailed(Rejection::new(reason::LLM_TRANSPORT, error.to_string()))
            }
            LlmProfileError::Persistence => Self::Internal,
        }
    }
}
