use std::path::PathBuf;

use async_trait::async_trait;

use super::*;

/// Narrow host-neutral interface for semantic component lifecycle management.
#[async_trait]
pub trait SemanticComponentCapability: Send + Sync {
    /// Reports authority and supported operations without touching component storage.
    async fn capabilities(&self) -> SemanticComponentCapabilities;

    /// Reports current lifecycle state.
    async fn status(&self) -> Result<SemanticComponentStatus, SemanticComponentError>;

    /// Returns catalog-backed profile choices and exact resolved model revisions.
    async fn catalog_profiles(&self) -> Result<Vec<SemanticModelProfile>, SemanticComponentError>;

    /// Creates a complete signed disclosure before consent.
    async fn installation_offer(
        &self,
        profile: SemanticProfile,
    ) -> Result<SemanticInstallationOffer, SemanticComponentError>;

    /// Installs or enables exactly one previously reviewed offer.
    async fn install_or_enable(
        &self,
        consent: SemanticInstallationConsent,
    ) -> Result<SemanticInstallReceipt, SemanticComponentError>;

    /// Applies a compatible signed worker patch when one is available.
    async fn install_compatible_worker_patch(
        &self,
        request: SemanticWorkerPatchRequest,
    ) -> Result<Option<SemanticInstallReceipt>, SemanticComponentError>;

    /// Pauses indexing as a distinct lifecycle action.
    async fn pause_indexing(&self) -> Result<(), SemanticComponentError>;

    /// Resumes indexing as a distinct lifecycle action.
    async fn resume_indexing(&self) -> Result<(), SemanticComponentError>;

    /// Removes every record derived from one enrolment, including conversation evidence.
    async fn remove_index(
        &self,
        request: RemoveSemanticIndexRequest,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError>;

    /// Inventories one enrolment and creates an opaque confirmation plan.
    async fn plan_index_removal(
        &self,
        _enrolment_id: String,
    ) -> Result<SemanticIndexRemovalPlan, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    /// Executes one live backend-generated removal plan.
    async fn confirm_index_removal(
        &self,
        _confirmation: SemanticIndexRemovalConfirmation,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    /// Moves the semantic-data root through pause-copy-verify-switch.
    async fn move_data(
        &self,
        destination: PathBuf,
    ) -> Result<SemanticDataMoveReceipt, SemanticComponentError>;

    /// Uninstalls components with an explicit index retention decision.
    async fn uninstall_components(
        &self,
        index_decision: SemanticIndexRetentionDecision,
    ) -> Result<SemanticUninstallReceipt, SemanticComponentError>;

    /// Validates expert local-model metadata and creates a distinct migration plan.
    async fn import_local_model(
        &self,
        request: SemanticLocalModelImportRequest,
        profile: SemanticProfile,
        estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError>;

    /// Creates a migration plan to the signed catalog resolution for a profile.
    async fn plan_model_migration(
        &self,
        profile: SemanticProfile,
        estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError>;

    /// Begins a previously reviewed and explicitly confirmed full reindex.
    async fn confirm_model_migration(
        &self,
        confirmation: SemanticModelMigrationConfirmation,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError>;

    /// Persists a resumable full-reindex checkpoint.
    async fn checkpoint_model_migration(
        &self,
        checkpoint: SemanticModelMigrationCheckpoint,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError>;

    /// Activates the target after the confirmed full reindex completes.
    async fn complete_model_migration(
        &self,
        migration_id: SemanticModelMigrationId,
    ) -> Result<SemanticModelSelection, SemanticComponentError>;
}

/// Inert capability used when no component implementation is configured.
pub struct UnavailableSemanticComponentCapability;

impl UnavailableSemanticComponentCapability {
    /// Creates an unavailable capability without touching component storage.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl Default for UnavailableSemanticComponentCapability {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl SemanticComponentCapability for UnavailableSemanticComponentCapability {
    async fn capabilities(&self) -> SemanticComponentCapabilities {
        SemanticComponentCapabilities::unavailable()
    }

    async fn status(&self) -> Result<SemanticComponentStatus, SemanticComponentError> {
        Ok(SemanticComponentStatus::unavailable())
    }

    async fn catalog_profiles(&self) -> Result<Vec<SemanticModelProfile>, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn installation_offer(
        &self,
        _profile: SemanticProfile,
    ) -> Result<SemanticInstallationOffer, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn install_or_enable(
        &self,
        _consent: SemanticInstallationConsent,
    ) -> Result<SemanticInstallReceipt, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn install_compatible_worker_patch(
        &self,
        _request: SemanticWorkerPatchRequest,
    ) -> Result<Option<SemanticInstallReceipt>, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn pause_indexing(&self) -> Result<(), SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn resume_indexing(&self) -> Result<(), SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn remove_index(
        &self,
        _request: RemoveSemanticIndexRequest,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn move_data(
        &self,
        _destination: PathBuf,
    ) -> Result<SemanticDataMoveReceipt, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn uninstall_components(
        &self,
        _index_decision: SemanticIndexRetentionDecision,
    ) -> Result<SemanticUninstallReceipt, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn import_local_model(
        &self,
        _request: SemanticLocalModelImportRequest,
        _profile: SemanticProfile,
        _estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn plan_model_migration(
        &self,
        _profile: SemanticProfile,
        _estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn confirm_model_migration(
        &self,
        _confirmation: SemanticModelMigrationConfirmation,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn checkpoint_model_migration(
        &self,
        _checkpoint: SemanticModelMigrationCheckpoint,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }

    async fn complete_model_migration(
        &self,
        _migration_id: SemanticModelMigrationId,
    ) -> Result<SemanticModelSelection, SemanticComponentError> {
        Err(SemanticComponentError::Unavailable)
    }
}

/// Read-only server capability whose components are administrator provisioned.
pub struct AdministratorProvisionedSemanticComponentCapability {
    status: SemanticComponentStatus,
    profiles: Vec<SemanticModelProfile>,
}

impl AdministratorProvisionedSemanticComponentCapability {
    /// Creates a read-only capability from administrator-reported state.
    #[must_use]
    pub fn new(status: SemanticComponentStatus, profiles: Vec<SemanticModelProfile>) -> Self {
        Self { status, profiles }
    }

    fn denied(operation: SemanticComponentOperation) -> SemanticComponentError {
        SemanticComponentError::AuthorityDenied {
            authority: SemanticComponentAuthority::AdministratorProvisioned,
            operation,
        }
    }
}

#[async_trait]
impl SemanticComponentCapability for AdministratorProvisionedSemanticComponentCapability {
    async fn capabilities(&self) -> SemanticComponentCapabilities {
        SemanticComponentCapabilities::administrator_provisioned()
    }

    async fn status(&self) -> Result<SemanticComponentStatus, SemanticComponentError> {
        Ok(self.status.clone())
    }

    async fn catalog_profiles(&self) -> Result<Vec<SemanticModelProfile>, SemanticComponentError> {
        Ok(self.profiles.clone())
    }

    async fn installation_offer(
        &self,
        _profile: SemanticProfile,
    ) -> Result<SemanticInstallationOffer, SemanticComponentError> {
        Err(Self::denied(
            SemanticComponentOperation::CreateInstallationOffer,
        ))
    }

    async fn install_or_enable(
        &self,
        _consent: SemanticInstallationConsent,
    ) -> Result<SemanticInstallReceipt, SemanticComponentError> {
        Err(Self::denied(SemanticComponentOperation::InstallOrEnable))
    }

    async fn install_compatible_worker_patch(
        &self,
        _request: SemanticWorkerPatchRequest,
    ) -> Result<Option<SemanticInstallReceipt>, SemanticComponentError> {
        Err(Self::denied(SemanticComponentOperation::InstallWorkerPatch))
    }

    async fn pause_indexing(&self) -> Result<(), SemanticComponentError> {
        Err(Self::denied(SemanticComponentOperation::PauseIndexing))
    }

    async fn resume_indexing(&self) -> Result<(), SemanticComponentError> {
        Err(Self::denied(SemanticComponentOperation::ResumeIndexing))
    }

    async fn remove_index(
        &self,
        _request: RemoveSemanticIndexRequest,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        Err(Self::denied(SemanticComponentOperation::RemoveIndex))
    }

    async fn plan_index_removal(
        &self,
        _enrolment_id: String,
    ) -> Result<SemanticIndexRemovalPlan, SemanticComponentError> {
        Err(Self::denied(SemanticComponentOperation::RemoveIndex))
    }

    async fn confirm_index_removal(
        &self,
        _confirmation: SemanticIndexRemovalConfirmation,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        Err(Self::denied(SemanticComponentOperation::RemoveIndex))
    }

    async fn move_data(
        &self,
        _destination: PathBuf,
    ) -> Result<SemanticDataMoveReceipt, SemanticComponentError> {
        Err(Self::denied(SemanticComponentOperation::MoveData))
    }

    async fn uninstall_components(
        &self,
        _index_decision: SemanticIndexRetentionDecision,
    ) -> Result<SemanticUninstallReceipt, SemanticComponentError> {
        Err(Self::denied(
            SemanticComponentOperation::UninstallComponents,
        ))
    }

    async fn import_local_model(
        &self,
        _request: SemanticLocalModelImportRequest,
        _profile: SemanticProfile,
        _estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        Err(Self::denied(SemanticComponentOperation::ImportLocalModel))
    }

    async fn plan_model_migration(
        &self,
        _profile: SemanticProfile,
        _estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        Err(Self::denied(SemanticComponentOperation::PlanModelMigration))
    }

    async fn confirm_model_migration(
        &self,
        _confirmation: SemanticModelMigrationConfirmation,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        Err(Self::denied(
            SemanticComponentOperation::ConfirmModelMigration,
        ))
    }

    async fn checkpoint_model_migration(
        &self,
        _checkpoint: SemanticModelMigrationCheckpoint,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        Err(Self::denied(
            SemanticComponentOperation::CheckpointModelMigration,
        ))
    }

    async fn complete_model_migration(
        &self,
        _migration_id: SemanticModelMigrationId,
    ) -> Result<SemanticModelSelection, SemanticComponentError> {
        Err(Self::denied(
            SemanticComponentOperation::CompleteModelMigration,
        ))
    }
}
