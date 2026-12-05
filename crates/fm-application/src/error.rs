//! Application-level errors shared by every host (specification §7, §8).

use fm_connections::ConnectionError;
use fm_credentials::CredentialError;
use fm_domain::ActionId;
use fm_transport_dto::{ApplicationErrorCode, ApplicationErrorDto};
use fm_vfs::VfsError;
use uuid::Uuid;

use crate::image_generation::ImageGenerationError;
use crate::llm_profiles::LlmProfileError;
use crate::rejection::{Rejection, reason};
use crate::workspace::WorkspaceError;
use fm_knowledge::KnowledgeError;

/// Failure modes the application service layer can report to a host.
///
/// Hosts translate these into transport-specific responses. The service layer
/// itself never leaks raw OS or filesystem error details (spec §8); each
/// variant carries only a user-readable message.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ApplicationError {
    /// The requested resource does not exist.
    #[error("resource not found")]
    NotFound,
    /// The current caller is not permitted to perform this action.
    #[error("permission denied")]
    PermissionDenied,
    /// The entry is held open by another program and cannot be read or
    /// modified until that program releases it (task 0060, spec §8/§23).
    #[error("The file is in use by another program.")]
    FileLocked,
    /// The request failed validation.
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    /// The request was rejected for a stable, localisable reason (see [`crate::rejection`]).
    #[error("{}", .0.message)]
    Rejected(Rejection),
    /// A native platform or provider call failed for a stable, localisable reason (see
    /// [`crate::rejection`]); reported with the `platformOperationFailed` code.
    #[error("{}", .0.message)]
    PlatformFailed(Rejection),
    /// The operation's destination already exists.
    #[error("destination already exists")]
    DestinationAlreadyExists,
    /// The location's provider is unavailable or not registered.
    #[error("provider unavailable")]
    ProviderUnavailable,
    /// The operation was cancelled by the caller.
    #[error("operation cancelled")]
    OperationCancelled,
    /// The archive is encrypted and needs a password for this backend session.
    #[error("archive password required")]
    CredentialRequired,
    /// The supplied archive password was rejected.
    #[error("archive password is incorrect")]
    InvalidCredential,
    /// A workspace mutation's `expected_revision` no longer matches the
    /// stored revision (spec §5.3.10).
    #[error("The workspace changed after this view was loaded.")]
    WorkspaceRevisionConflict {
        /// The workspace whose revision changed.
        workspace_id: uuid::Uuid,
        /// The revision the caller last observed.
        expected_revision: u64,
        /// The revision actually stored.
        actual_revision: u64,
    },
    /// Editable file content changed after it was loaded.
    #[error("The file changed after it was loaded.")]
    FileRevisionConflict {
        /// Revision supplied by the editor session.
        expected_revision: String,
        /// Revision computed from the current file bytes.
        actual_revision: String,
    },
    /// No action is registered with this id (spec §18).
    #[error("unknown action {0:?}")]
    ActionNotFound(ActionId),
    /// The action is registered but not currently invokable, either because
    /// its feature is not implemented yet or its context requirements are
    /// not met by the caller's invocation context (spec §18).
    #[error("action {0:?} is not currently available")]
    ActionUnavailable(ActionId),
    /// A native platform operation (open/reveal/terminal) failed for a
    /// reason safe to show the user, e.g. no default application or the
    /// configured terminal was not found (spec §21, task 0061). Never wraps
    /// a raw OS error string directly; the message is already sanitized by
    /// [`fm_platform::PlatformError`].
    #[error("{0}")]
    PlatformOperationFailed(String),
    /// An SSH host key has never been verified before (task 0104, spec
    /// §6.4); the caller must explicitly accept it (see
    /// `FileManagerService::accept_ssh_host_key`) before a connect attempt
    /// can succeed.
    #[error("host key {fingerprint} has not been verified yet")]
    HostKeyUnverified {
        /// `SHA256:<base64>` fingerprint of the presented host key.
        fingerprint: String,
    },
    /// An SSH host key changed since it was last accepted (task 0104, spec
    /// §6.4); never silently accepted.
    #[error("host key {fingerprint} does not match the previously accepted {expected_fingerprint}")]
    HostKeyMismatch {
        /// `SHA256:<base64>` fingerprint the host presented this time.
        fingerprint: String,
        /// `SHA256:<base64>` fingerprint previously accepted and stored.
        expected_fingerprint: String,
    },
    /// The knowledge evidence set an answer was requested for is no longer
    /// cached, so retrieval must be run again before answering (task 0207).
    /// Answer generation never reruns retrieval on the caller's behalf.
    #[error("the inspected knowledge evidence set is no longer available; run the search again")]
    KnowledgeEvidenceRefreshRequired {
        /// Fingerprint the caller asked to answer from.
        evidence_fingerprint: String,
    },
    /// An unexpected, unclassified failure occurred.
    #[error("internal error")]
    Internal,
}

impl ApplicationError {
    /// The stable, machine-readable code for this error (spec §8).
    pub fn code(&self) -> ApplicationErrorCode {
        match self {
            Self::NotFound => ApplicationErrorCode::NotFound,
            Self::PermissionDenied => ApplicationErrorCode::PermissionDenied,
            Self::FileLocked => ApplicationErrorCode::FileLocked,
            Self::InvalidRequest(_) | Self::Rejected(_) => ApplicationErrorCode::InvalidRequest,
            Self::DestinationAlreadyExists => ApplicationErrorCode::DestinationAlreadyExists,
            Self::ProviderUnavailable => ApplicationErrorCode::ProviderUnavailable,
            Self::OperationCancelled => ApplicationErrorCode::OperationCancelled,
            Self::CredentialRequired => ApplicationErrorCode::CredentialRequired,
            Self::InvalidCredential => ApplicationErrorCode::InvalidCredential,
            Self::WorkspaceRevisionConflict { .. } => {
                ApplicationErrorCode::WorkspaceRevisionConflict
            }
            Self::FileRevisionConflict { .. } => ApplicationErrorCode::FileRevisionConflict,
            Self::ActionNotFound(_) => ApplicationErrorCode::ActionNotFound,
            Self::ActionUnavailable(_) => ApplicationErrorCode::ActionUnavailable,
            Self::PlatformOperationFailed(_) | Self::PlatformFailed(_) => {
                ApplicationErrorCode::PlatformOperationFailed
            }
            Self::HostKeyUnverified { .. } => ApplicationErrorCode::HostKeyUnverified,
            Self::HostKeyMismatch { .. } => ApplicationErrorCode::HostKeyMismatch,
            Self::KnowledgeEvidenceRefreshRequired { .. } => {
                ApplicationErrorCode::KnowledgeEvidenceRefreshRequired
            }
            Self::Internal => ApplicationErrorCode::Internal,
        }
    }

    /// Builds the transport DTO for this error, tagged with the request that
    /// produced it (spec §8).
    pub fn into_dto(self, request_id: Uuid) -> ApplicationErrorDto {
        let details = match &self {
            Self::WorkspaceRevisionConflict {
                workspace_id,
                expected_revision,
                actual_revision,
            } => Some(serde_json::json!({
                "workspaceId": workspace_id,
                "expectedRevision": expected_revision,
                "actualRevision": actual_revision,
            })),
            Self::FileRevisionConflict {
                expected_revision,
                actual_revision,
            } => Some(serde_json::json!({
                "expectedRevision": expected_revision,
                "actualRevision": actual_revision,
            })),
            Self::ActionNotFound(action_id) | Self::ActionUnavailable(action_id) => {
                Some(serde_json::json!({ "actionId": action_id.as_str() }))
            }
            Self::HostKeyUnverified { fingerprint } => Some(serde_json::json!({
                "fingerprint": fingerprint,
            })),
            Self::HostKeyMismatch {
                fingerprint,
                expected_fingerprint,
            } => Some(serde_json::json!({
                "fingerprint": fingerprint,
                "expectedFingerprint": expected_fingerprint,
            })),
            Self::KnowledgeEvidenceRefreshRequired {
                evidence_fingerprint,
            } => Some(serde_json::json!({
                "evidenceFingerprint": evidence_fingerprint,
            })),
            Self::Rejected(rejection) | Self::PlatformFailed(rejection) => {
                let mut details = serde_json::Map::new();
                details.insert("reason".into(), rejection.reason.clone().into());
                for (key, value) in &rejection.params {
                    details.insert(key.clone(), value.clone().into());
                }
                Some(serde_json::Value::Object(details))
            }
            _ => None,
        };
        ApplicationErrorDto {
            code: self.code(),
            message: self.to_string(),
            request_id,
            details,
        }
    }
}

impl From<WorkspaceError> for ApplicationError {
    fn from(error: WorkspaceError) -> Self {
        match error {
            WorkspaceError::NotFound { .. } => Self::NotFound,
            WorkspaceError::RevisionConflict {
                id,
                expected,
                actual,
            } => Self::WorkspaceRevisionConflict {
                workspace_id: id.into(),
                expected_revision: expected.unwrap_or(0),
                actual_revision: actual,
            },
            WorkspaceError::Invalid(details) => Rejection::new(
                reason::WORKSPACE_INVALID,
                format!("workspace failed validation: {details:?}"),
            )
            .into(),
            WorkspaceError::UnsupportedSchemaVersion { .. } => Self::Internal,
            WorkspaceError::Corrupt { .. } => Self::Internal,
            WorkspaceError::Io(_) => Self::Internal,
            WorkspaceError::Serialization(_) => Self::Internal,
            WorkspaceError::PaneNotFound { .. } => Rejection::new(
                reason::PANE_NOT_FOUND,
                "pane does not exist in this workspace",
            )
            .into(),
            WorkspaceError::TabNotFound { .. } => {
                Rejection::new(reason::TAB_NOT_FOUND, "tab does not exist in this pane").into()
            }
            WorkspaceError::InvalidCommand(message) => Self::InvalidRequest(message),
            WorkspaceError::DuplicateName { name } => Rejection::new(
                reason::WORKSPACE_NAME_EXISTS,
                format!("a workspace named {name:?} already exists"),
            )
            .with("name", &name)
            .into(),
            WorkspaceError::NotEphemeral { id } => Rejection::new(
                reason::WORKSPACE_NOT_EPHEMERAL,
                format!("workspace {id} is not an ephemeral workspace"),
            )
            .into(),
            WorkspaceError::TargetIsEphemeral { id } => Rejection::new(
                reason::WORKSPACE_TARGET_EPHEMERAL,
                format!("workspace {id} is ephemeral and cannot be a resync target"),
            )
            .into(),
        }
    }
}

impl From<ConnectionError> for ApplicationError {
    fn from(error: ConnectionError) -> Self {
        match error {
            ConnectionError::NotFound { .. } => Self::NotFound,
            ConnectionError::Invalid(details) => Rejection::new(
                reason::CONNECTION_INVALID,
                format!("connection failed validation: {details:?}"),
            )
            .into(),

            ConnectionError::Io(_)
            | ConnectionError::Serialization(_)
            | ConnectionError::Corrupt { .. } => Self::Internal,
            ConnectionError::Credential(credential_error) => match credential_error {
                CredentialError::NotFound { .. } => Self::CredentialRequired,
                CredentialError::Unavailable(message) | CredentialError::Backend(message) => {
                    Rejection::new(reason::CREDENTIAL_STORE_FAILED, message.clone())
                        .with("detail", message)
                        .into_platform()
                }
            },
            ConnectionError::HostKeyUnverified { fingerprint } => {
                Self::HostKeyUnverified { fingerprint }
            }
            ConnectionError::HostKeyMismatch {
                fingerprint,
                expected_fingerprint,
            } => Self::HostKeyMismatch {
                fingerprint,
                expected_fingerprint,
            },
            // In practice `ConnectionService::evaluate` always turns this
            // into `Ok(ConnectionStatus::Failed)` plus a stored
            // `last_error` message rather than letting it propagate as an
            // `Err` - this arm exists only for match exhaustiveness.
            ConnectionError::DialFailed(message) => {
                Rejection::new(reason::CONNECTION_FAILED, message.clone())
                    .with("detail", message)
                    .into_platform()
            }
        }
    }
}

impl From<LlmProfileError> for ApplicationError {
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
            LlmProfileError::Authentication => Rejection::new(
                reason::LLM_AUTHENTICATION,
                "the AI service requires a valid API key",
            )
            .into_platform(),
            LlmProfileError::Cancelled => Self::OperationCancelled,
            LlmProfileError::Credential => Self::CredentialRequired,
            LlmProfileError::ModelUnavailable => Rejection::new(
                reason::LLM_MODEL_UNAVAILABLE,
                "the configured LLM model is unavailable",
            )
            .into(),
            LlmProfileError::Timeout => {
                Rejection::new(reason::LLM_TIMEOUT, error.to_string()).into_platform()
            }
            LlmProfileError::Tls => {
                Rejection::new(reason::LLM_TLS, error.to_string()).into_platform()
            }
            LlmProfileError::MalformedResponse | LlmProfileError::ReplyCutOff => {
                Rejection::new(reason::LLM_MALFORMED_RESPONSE, error.to_string()).into_platform()
            }
            LlmProfileError::Transport => {
                Rejection::new(reason::LLM_TRANSPORT, error.to_string()).into_platform()
            }
            LlmProfileError::Persistence => Self::Internal,
        }
    }
}

impl From<VfsError> for ApplicationError {
    fn from(error: VfsError) -> Self {
        let code = error.code();
        match error {
            VfsError::NotFound { .. } => Self::NotFound,
            VfsError::PermissionDenied { .. } | VfsError::PrivilegeRequired { .. } => {
                Self::PermissionDenied
            }
            VfsError::Locked { .. } => Self::FileLocked,
            VfsError::AlreadyExists { .. } => Self::DestinationAlreadyExists,
            VfsError::Cancelled => Self::OperationCancelled,
            VfsError::UnknownProvider { .. } => Self::ProviderUnavailable,
            VfsError::InvalidLocation { .. }
            | VfsError::EmptyName
            | VfsError::InvalidNameCharacters
            | VfsError::ReservedName
            | VfsError::PathTraversalName
            | VfsError::NotADirectory { .. }
            | VfsError::IsADirectory { .. }
            | VfsError::LinkCycle { .. }
            | VfsError::UnsupportedCapability { .. } => {
                Rejection::new(code, "the requested filesystem operation is not valid").into()
            }
            VfsError::CredentialRequired => Self::CredentialRequired,
            VfsError::InvalidCredential => Self::InvalidCredential,
            VfsError::AuthenticationFailed { message } => Rejection::new(code, message.clone())
                .with("detail", message)
                .into_platform(),
            VfsError::InsufficientSpace { .. } => {
                Rejection::new(code, "the destination does not have enough available space")
                    .into_platform()
            }
            VfsError::Io { .. }
            | VfsError::UnsafeArchiveEntry
            | VfsError::ArchiveResourceLimit { .. } => Self::Internal,
        }
    }
}

impl From<ImageGenerationError> for ApplicationError {
    fn from(error: ImageGenerationError) -> Self {
        match error {
            ImageGenerationError::InvalidRequest(detail) => Self::InvalidRequest(detail.to_owned()),
            ImageGenerationError::RoleNotAssigned => Rejection::new(
                reason::LLM_ROLE_NOT_ASSIGNED,
                "no AI endpoint is assigned to this role",
            )
            .into(),
            ImageGenerationError::ConsentRequired(host) => Rejection::new(
                reason::CLOUD_CONSENT_REQUIRED,
                format!("cloud consent is required before using {host}"),
            )
            .with("host", host)
            .into(),
            ImageGenerationError::Unavailable => Rejection::new(
                reason::IMAGE_GENERATION_FAILED,
                "the image endpoint could not produce images",
            )
            .into(),
            // Named apart from a refusal: the model was working, it just needed longer than the
            // endpoint allows, so the person is pointed at the timeout and at asking for less.
            ImageGenerationError::TimedOut => Rejection::new(
                reason::LLM_TIMEOUT,
                "the image model did not answer in time",
            )
            .into(),
            ImageGenerationError::TooLarge => Rejection::new(
                reason::IMAGE_TOO_LARGE,
                "the generated image was too large; ask for a smaller size or fewer images",
            )
            .into(),
            ImageGenerationError::SourceUnusable(detail) => Rejection::new(
                reason::IMAGE_SOURCE_UNUSABLE,
                format!("that file cannot be used as a starting picture ({detail})"),
            )
            .into(),
            ImageGenerationError::SourceTooLarge => Rejection::new(
                reason::IMAGE_SOURCE_TOO_LARGE,
                "the picture to start from is too large; pick a smaller one",
            )
            .into(),
            ImageGenerationError::SourceUnsupported => Rejection::new(
                reason::IMAGE_SOURCE_UNSUPPORTED,
                "this image endpoint cannot start from an existing picture",
            )
            .into(),
            ImageGenerationError::Expired => Rejection::new(
                reason::IMAGE_BATCH_EXPIRED,
                "these images are no longer held; generate them again",
            )
            .into(),
            ImageGenerationError::Cancelled => Self::OperationCancelled,
        }
    }
}

impl From<Rejection> for ApplicationError {
    fn from(rejection: Rejection) -> Self {
        Self::Rejected(rejection)
    }
}

impl From<KnowledgeError> for ApplicationError {
    fn from(error: KnowledgeError) -> Self {
        match error {
            KnowledgeError::NotFound => Self::NotFound,
            KnowledgeError::PermissionDenied => Self::PermissionDenied,
            KnowledgeError::InvalidRequest(message) => Self::InvalidRequest(message),
            KnowledgeError::Rejected(rejection) => Self::Rejected(rejection),
            KnowledgeError::PlatformFailed(rejection) => Self::PlatformFailed(rejection),
            KnowledgeError::ProviderUnavailable => Self::ProviderUnavailable,
            KnowledgeError::OperationCancelled => Self::OperationCancelled,
            KnowledgeError::KnowledgeEvidenceRefreshRequired {
                evidence_fingerprint,
            } => Self::KnowledgeEvidenceRefreshRequired {
                evidence_fingerprint,
            },
            KnowledgeError::Provider(error) => Self::from(error),
            KnowledgeError::Internal => Self::Internal,
        }
    }
}

/// Reports a [`Rejection`] as an application-level platform failure.
pub trait RejectionExt {
    /// Reports the rejection as a platform/provider failure (`platformOperationFailed`).
    #[must_use]
    fn into_platform(self) -> ApplicationError;
}

impl RejectionExt for Rejection {
    fn into_platform(self) -> ApplicationError {
        ApplicationError::PlatformFailed(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_variant_maps_to_its_matching_error_code() {
        let cases = [
            (ApplicationError::NotFound, ApplicationErrorCode::NotFound),
            (
                ApplicationError::PermissionDenied,
                ApplicationErrorCode::PermissionDenied,
            ),
            (
                ApplicationError::InvalidRequest("bad field".to_owned()),
                ApplicationErrorCode::InvalidRequest,
            ),
            (
                ApplicationError::DestinationAlreadyExists,
                ApplicationErrorCode::DestinationAlreadyExists,
            ),
            (
                ApplicationError::ProviderUnavailable,
                ApplicationErrorCode::ProviderUnavailable,
            ),
            (
                ApplicationError::OperationCancelled,
                ApplicationErrorCode::OperationCancelled,
            ),
            (
                ApplicationError::CredentialRequired,
                ApplicationErrorCode::CredentialRequired,
            ),
            (
                ApplicationError::InvalidCredential,
                ApplicationErrorCode::InvalidCredential,
            ),
            (
                ApplicationError::WorkspaceRevisionConflict {
                    workspace_id: uuid::Uuid::new_v4(),
                    expected_revision: 14,
                    actual_revision: 16,
                },
                ApplicationErrorCode::WorkspaceRevisionConflict,
            ),
            (
                ApplicationError::ActionNotFound(ActionId::new("core.missing")),
                ApplicationErrorCode::ActionNotFound,
            ),
            (
                ApplicationError::ActionUnavailable(ActionId::new("core.rename")),
                ApplicationErrorCode::ActionUnavailable,
            ),
            (
                ApplicationError::PlatformOperationFailed("no default application".to_owned()),
                ApplicationErrorCode::PlatformOperationFailed,
            ),
            (
                ApplicationError::HostKeyUnverified {
                    fingerprint: "SHA256:abc".to_owned(),
                },
                ApplicationErrorCode::HostKeyUnverified,
            ),
            (
                ApplicationError::HostKeyMismatch {
                    fingerprint: "SHA256:new".to_owned(),
                    expected_fingerprint: "SHA256:old".to_owned(),
                },
                ApplicationErrorCode::HostKeyMismatch,
            ),
            (ApplicationError::Internal, ApplicationErrorCode::Internal),
        ];

        for (error, expected_code) in cases {
            assert_eq!(error.code(), expected_code);
        }
    }

    #[test]
    fn platform_operation_failed_keeps_its_user_readable_message_instead_of_a_generic_string() {
        let request_id = Uuid::new_v4();
        let dto = ApplicationError::PlatformOperationFailed(
            "no default application is set for this file type".to_owned(),
        )
        .into_dto(request_id);

        assert_eq!(dto.code, ApplicationErrorCode::PlatformOperationFailed);
        assert_eq!(
            dto.message,
            "no default application is set for this file type"
        );
    }

    #[test]
    fn an_llm_service_wanting_an_api_key_is_not_reported_as_an_archive_password() {
        let ApplicationError::PlatformFailed(rejection) =
            ApplicationError::from(LlmProfileError::Authentication)
        else {
            panic!("expected a localisable platform rejection");
        };
        assert_eq!(rejection.reason, reason::LLM_AUTHENTICATION);
    }

    #[test]
    fn vfs_authentication_failure_keeps_safe_recovery_guidance() {
        let request_id = Uuid::new_v4();
        let dto = ApplicationError::from(VfsError::AuthenticationFailed {
            message: "SSH agent authentication is unavailable. Run ssh-add and try again."
                .to_owned(),
        })
        .into_dto(request_id);

        assert_eq!(dto.code, ApplicationErrorCode::PlatformOperationFailed);
        assert_eq!(
            dto.message,
            "SSH agent authentication is unavailable. Run ssh-add and try again."
        );
    }

    #[test]
    fn into_dto_carries_the_given_request_id_and_never_leaks_raw_errors() {
        let request_id = Uuid::new_v4();
        let dto = ApplicationError::Internal.into_dto(request_id);

        assert_eq!(dto.code, ApplicationErrorCode::Internal);
        assert_eq!(dto.request_id, request_id);
        assert_eq!(dto.message, "internal error");
        assert!(dto.details.is_none());
    }

    #[test]
    fn workspace_revision_conflict_into_dto_matches_the_spec_5_3_10_shape() {
        let workspace_id = uuid::Uuid::new_v4();
        let request_id = Uuid::new_v4();
        let dto = ApplicationError::WorkspaceRevisionConflict {
            workspace_id,
            expected_revision: 14,
            actual_revision: 16,
        }
        .into_dto(request_id);

        assert_eq!(dto.code, ApplicationErrorCode::WorkspaceRevisionConflict);
        assert_eq!(
            dto.message,
            "The workspace changed after this view was loaded."
        );
        let details = dto.details.expect("details must be present");
        assert_eq!(details["workspaceId"], workspace_id.to_string());
        assert_eq!(details["expectedRevision"], 14);
        assert_eq!(details["actualRevision"], 16);
    }

    #[test]
    fn action_not_found_into_dto_carries_the_action_id_in_details() {
        let dto = ApplicationError::ActionNotFound(ActionId::new("core.missing"))
            .into_dto(Uuid::new_v4());

        assert_eq!(dto.code, ApplicationErrorCode::ActionNotFound);
        let details = dto.details.expect("details must be present");
        assert_eq!(details["actionId"], "core.missing");
    }

    #[test]
    fn host_key_unverified_into_dto_carries_the_fingerprint_in_details() {
        let dto = ApplicationError::HostKeyUnverified {
            fingerprint: "SHA256:abc".to_owned(),
        }
        .into_dto(Uuid::new_v4());

        assert_eq!(dto.code, ApplicationErrorCode::HostKeyUnverified);
        let details = dto.details.expect("details must be present");
        assert_eq!(details["fingerprint"], "SHA256:abc");
    }

    #[test]
    fn host_key_mismatch_into_dto_carries_both_fingerprints_in_details() {
        let dto = ApplicationError::HostKeyMismatch {
            fingerprint: "SHA256:new".to_owned(),
            expected_fingerprint: "SHA256:old".to_owned(),
        }
        .into_dto(Uuid::new_v4());

        assert_eq!(dto.code, ApplicationErrorCode::HostKeyMismatch);
        let details = dto.details.expect("details must be present");
        assert_eq!(details["fingerprint"], "SHA256:new");
        assert_eq!(details["expectedFingerprint"], "SHA256:old");
    }

    #[test]
    fn from_connection_error_maps_host_key_states_distinctly() {
        assert_eq!(
            ApplicationError::from(ConnectionError::HostKeyUnverified {
                fingerprint: "SHA256:abc".to_owned()
            }),
            ApplicationError::HostKeyUnverified {
                fingerprint: "SHA256:abc".to_owned()
            }
        );
        assert_eq!(
            ApplicationError::from(ConnectionError::HostKeyMismatch {
                fingerprint: "SHA256:new".to_owned(),
                expected_fingerprint: "SHA256:old".to_owned(),
            }),
            ApplicationError::HostKeyMismatch {
                fingerprint: "SHA256:new".to_owned(),
                expected_fingerprint: "SHA256:old".to_owned(),
            }
        );
    }

    #[test]
    fn from_workspace_error_maps_revision_conflict_with_its_details() {
        let workspace_id = fm_domain::WorkspaceId::new();
        let error = WorkspaceError::RevisionConflict {
            id: workspace_id,
            expected: Some(14),
            actual: 16,
        };

        let mapped: ApplicationError = error.into();
        assert_eq!(
            mapped,
            ApplicationError::WorkspaceRevisionConflict {
                workspace_id: workspace_id.into(),
                expected_revision: 14,
                actual_revision: 16,
            }
        );
    }

    /// The pane reads this reason out of the rejection's details to decide what to say; the code
    /// alone is shared by every refusal and would blame the prompt for a model that was drawing.
    #[test]
    fn a_model_that_ran_out_of_time_is_reported_under_the_timeout_reason() {
        let ApplicationError::Rejected(rejection) =
            ApplicationError::from(ImageGenerationError::TimedOut)
        else {
            panic!("a timeout is a rejection the person can act on");
        };
        assert_eq!(rejection.reason, reason::LLM_TIMEOUT);

        let ApplicationError::Rejected(refused) =
            ApplicationError::from(ImageGenerationError::Unavailable)
        else {
            panic!("a refusal is a rejection too");
        };
        assert_eq!(refused.reason, reason::IMAGE_GENERATION_FAILED);
        assert_ne!(
            refused.reason, rejection.reason,
            "an endpoint nobody reached and one that needed longer are said apart"
        );
    }
}
