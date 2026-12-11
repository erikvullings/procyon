//! The `FileManagerService` capabilities for semantic components.

use super::*;

impl FileManagerService {
    /// Reports semantic component authority and lifecycle operations.
    pub async fn semantic_component_capabilities(&self) -> SemanticComponentCapabilities {
        if self.runtime == RuntimeKindDto::BrowserServer {
            return SemanticComponentCapabilities::administrator_provisioned();
        }
        self.semantic_components.capabilities().await
    }

    /// Reports semantic component lifecycle and disk-use state.
    pub async fn semantic_component_status(
        &self,
    ) -> Result<SemanticComponentStatus, SemanticComponentError> {
        self.semantic_components.status().await
    }

    /// Attaches this host read-only to the desktop app's device-local
    /// semantic library and its already-running worker.
    ///
    /// `profile_directory` is the desktop's Procyon configuration directory.
    /// It is an explicit operator choice; nothing is attached by default. The
    /// library resolves lazily from the desktop's durable component state, so
    /// it reports itself unavailable until the desktop has an active model and
    /// a consented library. The attached host never launches, replaces, or
    /// stops the desktop's worker, never runs reconciliation or indexing
    /// commits, and gains no semantic component authority. Callers must serve
    /// requests as [`SemanticAccessContext::Host`], the desktop's principal.
    ///
    /// `accessible_roots` are the host's canonical root restrictions. When
    /// non-empty, the library is reported unavailable while any enrolled root
    /// lies outside them, so retrieval never reveals content the host's file
    /// routes would refuse.
    #[must_use]
    pub fn with_attached_desktop_semantic_library(
        mut self,
        profile_directory: &std::path::Path,
        accessible_roots: Vec<std::path::PathBuf>,
    ) -> Self {
        let runtime_directory =
            crate::semantic_library::attached_desktop_runtime_directory(profile_directory);
        self.semantic_library =
            SemanticLibraryComposition::attached_desktop(profile_directory, accessible_roots);
        self.with_semantic_capability(Arc::new(
            crate::semantic::IpcSemanticCapability::desktop_attached(&runtime_directory),
        ))
    }

    /// Replaces the inert default with a host-provided component capability.
    #[must_use]
    pub fn with_semantic_component_capability(
        mut self,
        capability: Arc<dyn SemanticComponentCapability>,
    ) -> Self {
        self.semantic_components = Arc::new(SemanticComponentService::new(capability));
        self.register_photo_follower();
        self
    }

    /// Returns catalog-backed profiles and exact model revisions.
    pub async fn semantic_component_catalog_profiles(
        &self,
    ) -> Result<Vec<SemanticModelProfile>, SemanticComponentError> {
        self.semantic_components.catalog_profiles().await
    }

    /// Creates a complete component installation disclosure.
    pub async fn semantic_component_installation_offer(
        &self,
        profile: SemanticProfile,
    ) -> Result<SemanticInstallationOffer, SemanticComponentError> {
        self.ensure_semantic_component_mutation(
            SemanticComponentOperation::CreateInstallationOffer,
        )?;
        self.semantic_components.installation_offer(profile).await
    }

    /// Installs or enables exactly one explicitly accepted offer.
    pub async fn semantic_component_install_or_enable(
        &self,
        consent: SemanticInstallationConsent,
    ) -> Result<SemanticInstallReceipt, SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::InstallOrEnable)?;
        self.semantic_components.install_or_enable(consent).await
    }

    /// Reinstalls the model the user chose earlier when an upgrade replaced its components.
    ///
    /// The earlier installation was the user's consent to that profile; Gemma additionally needs
    /// its locked library setup. Returns whether an installation ran.
    ///
    /// # Errors
    ///
    /// Returns the component capability's failure.
    pub async fn restore_remembered_semantic_model(&self) -> Result<bool, SemanticComponentError> {
        let status = self.semantic_components.status().await?;
        let Some(active) = status.active_model() else {
            return Ok(false);
        };
        if !matches!(
            status.lifecycle(),
            crate::semantic_components::SemanticComponentLifecycle::Absent
        ) {
            return Ok(false);
        }
        let profile = active.profile();
        if profile == SemanticProfile::EmbeddingGemma2
            && !matches!(self.semantic_gemma_library_setup().await, Ok(Some(_)))
        {
            return Ok(false);
        }
        let offer = self.semantic_component_installation_offer(profile).await?;
        self.semantic_component_install_or_enable(offer.consent())
            .await?;
        Ok(true)
    }

    /// Applies the newest compatible signed worker patch, if available.
    pub async fn semantic_component_install_compatible_worker_patch(
        &self,
        request: SemanticWorkerPatchRequest,
    ) -> Result<Option<SemanticInstallReceipt>, SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::InstallWorkerPatch)?;
        self.semantic_components
            .install_compatible_worker_patch(request)
            .await
    }

    /// Pauses semantic indexing without uninstalling components.
    pub async fn semantic_component_pause_indexing(&self) -> Result<(), SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::PauseIndexing)?;
        self.semantic_components.pause_indexing().await
    }

    /// Resumes explicitly paused semantic indexing.
    pub async fn semantic_component_resume_indexing(&self) -> Result<(), SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::ResumeIndexing)?;
        self.semantic_components.resume_indexing().await
    }

    /// Removes every record derived from one semantic enrolment.
    pub async fn semantic_component_remove_index(
        &self,
        request: RemoveSemanticIndexRequest,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::RemoveIndex)?;
        self.semantic_components.remove_index(request).await
    }

    /// Inventories enrolment-derived data and returns an opaque confirmation plan.
    pub async fn semantic_component_plan_index_removal(
        &self,
        enrolment_id: String,
    ) -> Result<SemanticIndexRemovalPlan, SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::RemoveIndex)?;
        self.semantic_components
            .plan_index_removal(enrolment_id)
            .await
    }

    /// Confirms one live authoritative enrolment-removal plan.
    pub async fn semantic_component_confirm_index_removal(
        &self,
        confirmation: SemanticIndexRemovalConfirmation,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::RemoveIndex)?;
        self.semantic_components
            .confirm_index_removal(confirmation)
            .await
    }

    /// Moves semantic data through pause-copy-verify-switch.
    pub async fn semantic_component_move_data(
        &self,
        destination: PathBuf,
    ) -> Result<SemanticDataMoveReceipt, SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::MoveData)?;
        self.semantic_components.move_data(destination).await
    }

    /// Uninstalls semantic components using an explicit index decision.
    pub async fn semantic_component_uninstall(
        &self,
        index_decision: SemanticIndexRetentionDecision,
    ) -> Result<SemanticUninstallReceipt, SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::UninstallComponents)?;
        self.semantic
            .restart(Duration::from_secs(10))
            .await
            .map_err(|error| SemanticComponentError::Indexing {
                message: format!("semantic worker could not be stopped before uninstall: {error}"),
            })?;
        self.semantic_components
            .uninstall_components(index_decision)
            .await
    }

    /// Validates an expert local model and returns a confirmation-gated migration.
    pub async fn semantic_component_import_local_model(
        &self,
        request: SemanticLocalModelImportRequest,
        profile: SemanticProfile,
        estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::ImportLocalModel)?;
        self.semantic_components
            .import_local_model(request, profile, estimate)
            .await
    }

    /// Plans migration to a signed catalog model resolution.
    pub async fn semantic_component_plan_model_migration(
        &self,
        profile: SemanticProfile,
        estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::PlanModelMigration)?;
        self.semantic_components
            .plan_model_migration(profile, estimate)
            .await
    }

    /// Confirms and begins a model migration.
    pub async fn semantic_component_confirm_model_migration(
        &self,
        confirmation: SemanticModelMigrationConfirmation,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        self.ensure_semantic_component_mutation(SemanticComponentOperation::ConfirmModelMigration)?;
        self.semantic_components
            .confirm_model_migration(confirmation)
            .await
    }

    /// Persists a resumable model migration checkpoint.
    pub async fn semantic_component_checkpoint_model_migration(
        &self,
        checkpoint: SemanticModelMigrationCheckpoint,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        self.ensure_semantic_component_mutation(
            SemanticComponentOperation::CheckpointModelMigration,
        )?;
        self.semantic_components
            .checkpoint_model_migration(checkpoint)
            .await
    }

    /// Activates a fully reindexed model migration target.
    pub async fn semantic_component_complete_model_migration(
        &self,
        migration_id: SemanticModelMigrationId,
    ) -> Result<SemanticModelSelection, SemanticComponentError> {
        self.ensure_semantic_component_mutation(
            SemanticComponentOperation::CompleteModelMigration,
        )?;
        self.semantic_components
            .complete_model_migration(migration_id)
            .await
    }

    pub(super) fn ensure_semantic_component_mutation(
        &self,
        operation: SemanticComponentOperation,
    ) -> Result<(), SemanticComponentError> {
        if self.runtime == RuntimeKindDto::BrowserServer {
            return Err(SemanticComponentError::AuthorityDenied {
                authority:
                    crate::semantic_components::SemanticComponentAuthority::AdministratorProvisioned,
                operation,
            });
        }
        Ok(())
    }

    /// Reports the optional semantic capability's current health.
    pub async fn semantic_health(&self) -> Result<SemanticHealth, SemanticError> {
        self.semantic.health().await
    }

    /// Sets the byte and line limits of one JSON Lines window fed to the
    /// semantic worker (defaults are sized so a window never reaches the
    /// worker's conversion budgets). Mainly useful to exercise windowing on
    /// small files.
    #[must_use]
    pub fn with_semantic_jsonl_windows(self, bytes: usize, lines: u32) -> Self {
        self.semantic_indexing.set_jsonl_windows(bytes, lines);
        self
    }

    /// Replaces the unavailable default with a host-provided semantic capability.
    #[must_use]
    pub fn with_semantic_capability(mut self, capability: Arc<dyn SemanticCapability>) -> Self {
        let semantic = SemanticService::new(capability);
        self.search_comparison.set_semantic(semantic.clone());
        self.semantic_indexing.set_semantic(semantic.clone());
        self.folder_filing.set_semantic(semantic.clone());
        self.rag
            .set_retrieval(Arc::new(SemanticRagRetrievalCapability::new(
                semantic.clone(),
            )));
        self.knowledge = KnowledgeService::with_release_access(
            Arc::new(
                crate::knowledge_search::SemanticKnowledgeRetrievalCapability::new(
                    semantic.clone(),
                ),
            ),
            self.knowledge_release,
        );
        self.corpus_themes = crate::corpus_themes::CorpusThemeCoordinator::new(Arc::new(
            crate::corpus_themes::SemanticCorpusThemeCapability::new(semantic.clone()),
        ));
        self.semantic = semantic;
        self
    }
}
