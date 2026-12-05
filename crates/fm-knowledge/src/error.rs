//! The failures the knowledge subsystem reports to its caller.
//!
//! `fm-application` maps them onto its own `ApplicationError`; this crate never depends on it.

use fm_vfs::VfsError;
use thiserror::Error;

use crate::rejection::Rejection;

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
    /// An unexpected, unclassified failure occurred.
    #[error("internal error")]
    Internal,
}

impl From<Rejection> for KnowledgeError {
    fn from(rejection: Rejection) -> Self {
        Self::Rejected(rejection)
    }
}
