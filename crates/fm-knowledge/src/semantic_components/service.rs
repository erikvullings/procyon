use std::path::PathBuf;
use std::sync::Arc;

use super::*;

/// Delegates semantic component intentions to one host-provided capability.
pub struct SemanticComponentService {
    capability: Arc<dyn SemanticComponentCapability>,
}

impl SemanticComponentService {
    /// Creates a service over one lifecycle capability.
    #[must_use]
    pub fn new(capability: Arc<dyn SemanticComponentCapability>) -> Self {
        Self { capability }
    }

    /// Creates an inert service that performs no filesystem or network work.
    #[must_use]
    pub fn unavailable() -> Self {
        Self::new(Arc::new(UnavailableSemanticComponentCapability::new()))
    }

    /// Reports authority, supported operations, and executable-download policy.
    pub async fn capabilities(&self) -> SemanticComponentCapabilities {
        self.capability.capabilities().await
    }

    /// Reports current lifecycle and disk-use state.
    pub async fn status(&self) -> Result<SemanticComponentStatus, SemanticComponentError> {
        self.capability.status().await
    }

    /// Returns signed-catalog profile choices.
    pub async fn catalog_profiles(
        &self,
    ) -> Result<Vec<SemanticModelProfile>, SemanticComponentError> {
        self.capability.catalog_profiles().await
    }

    /// Creates a complete disclosure before consent.
    pub async fn installation_offer(
        &self,
        profile: SemanticProfile,
    ) -> Result<SemanticInstallationOffer, SemanticComponentError> {
        self.capability.installation_offer(profile).await
    }

    /// Installs or enables one explicitly accepted offer.
    pub async fn install_or_enable(
        &self,
        consent: SemanticInstallationConsent,
    ) -> Result<SemanticInstallReceipt, SemanticComponentError> {
        self.capability.install_or_enable(consent).await
    }

    /// Applies the newest compatible signed worker patch, if available.
    pub async fn install_compatible_worker_patch(
        &self,
        request: SemanticWorkerPatchRequest,
    ) -> Result<Option<SemanticInstallReceipt>, SemanticComponentError> {
        self.capability
            .install_compatible_worker_patch(request)
            .await
    }

    /// Pauses indexing.
    pub async fn pause_indexing(&self) -> Result<(), SemanticComponentError> {
        self.capability.pause_indexing().await
    }

    /// Resumes indexing.
    pub async fn resume_indexing(&self) -> Result<(), SemanticComponentError> {
        self.capability.resume_indexing().await
    }

    /// Removes every record derived from one enrolment.
    pub async fn remove_index(
        &self,
        request: RemoveSemanticIndexRequest,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        self.capability.remove_index(request).await
    }

    /// Creates an authoritative, opaque confirmation plan for enrolment deletion.
    pub async fn plan_index_removal(
        &self,
        enrolment_id: String,
    ) -> Result<SemanticIndexRemovalPlan, SemanticComponentError> {
        self.capability.plan_index_removal(enrolment_id).await
    }

    /// Executes one live authoritative enrolment-deletion plan.
    pub async fn confirm_index_removal(
        &self,
        confirmation: SemanticIndexRemovalConfirmation,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        self.capability.confirm_index_removal(confirmation).await
    }

    /// Moves semantic data through the capability.
    pub async fn move_data(
        &self,
        destination: PathBuf,
    ) -> Result<SemanticDataMoveReceipt, SemanticComponentError> {
        self.capability.move_data(destination).await
    }

    /// Uninstalls components using an explicit index decision.
    pub async fn uninstall_components(
        &self,
        index_decision: SemanticIndexRetentionDecision,
    ) -> Result<SemanticUninstallReceipt, SemanticComponentError> {
        self.capability.uninstall_components(index_decision).await
    }

    /// Validates and plans an expert local-model migration.
    pub async fn import_local_model(
        &self,
        request: SemanticLocalModelImportRequest,
        profile: SemanticProfile,
        estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        self.capability
            .import_local_model(request, profile, estimate)
            .await
    }

    /// Plans migration to one signed-catalog profile resolution.
    pub async fn plan_model_migration(
        &self,
        profile: SemanticProfile,
        estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        self.capability
            .plan_model_migration(profile, estimate)
            .await
    }

    /// Confirms and begins a model migration.
    pub async fn confirm_model_migration(
        &self,
        confirmation: SemanticModelMigrationConfirmation,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        self.capability.confirm_model_migration(confirmation).await
    }

    /// Persists a model migration checkpoint.
    pub async fn checkpoint_model_migration(
        &self,
        checkpoint: SemanticModelMigrationCheckpoint,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        self.capability.checkpoint_model_migration(checkpoint).await
    }

    /// Completes a fully reindexed model migration.
    pub async fn complete_model_migration(
        &self,
        migration_id: SemanticModelMigrationId,
    ) -> Result<SemanticModelSelection, SemanticComponentError> {
        self.capability.complete_model_migration(migration_id).await
    }
}
