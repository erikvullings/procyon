//! The `FileManagerService` capabilities for semantic.

use super::*;

impl FileManagerService {
    /// Converts one document into normalized structural units for semantic
    /// retrieval (task 0180).
    ///
    /// Thin delegation to the conversion service: there is deliberately no
    /// HTTP route or Tauri command behind this yet. Ingestion decides what to
    /// convert and what to do with the result (task 0182).
    pub async fn convert_document_for_semantics(
        &self,
        location: fm_domain::Location,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> Result<fm_semantic_conversion::ConversionOutcome, ApplicationError> {
        self.document_conversion
            .convert(location, cancellation)
            .await
            .map_err(ApplicationError::from)
    }

    /// Reports semantic-library authority and the operations this caller may
    /// perform, without touching storage.
    pub async fn semantic_library_capabilities(
        &self,
        access: &SemanticAccessContext,
    ) -> SemanticLibraryCapabilities {
        self.semantic_library().await.capabilities(access)
    }

    /// Lists device-local vocabularies after applying the semantic-library authority check.
    pub async fn list_semantic_vocabularies(
        &self,
        access: &SemanticAccessContext,
    ) -> Result<Vec<fm_transport_dto::SemanticVocabularyDto>, ApplicationError> {
        self.semantic_library()
            .await
            .status(access)
            .map_err(crate::semantic_vocabulary::library_error)?;
        self.vocabularies
            .open()
            .map_err(crate::semantic_vocabulary::vocabulary_error)?
            .list()
            .map(|items| {
                items
                    .into_iter()
                    .map(crate::semantic_vocabulary::vocabulary_to_dto)
                    .collect()
            })
            .map_err(crate::semantic_vocabulary::vocabulary_error)
            .map_err(ApplicationError::from)
    }

    /// Imports one validated deterministic SKOS JSON source.
    pub async fn import_semantic_vocabulary(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::ImportSemanticVocabularyRequestDto,
    ) -> Result<fm_transport_dto::SemanticVocabularyDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        self.semantic_library()
            .await
            .status(access)
            .map_err(crate::semantic_vocabulary::library_error)?;
        self.vocabularies
            .open()
            .map_err(crate::semantic_vocabulary::vocabulary_error)?
            .import(&request.document, request.scheme.as_deref())
            .map(crate::semantic_vocabulary::vocabulary_to_dto)
            .map_err(crate::semantic_vocabulary::vocabulary_error)
            .map_err(ApplicationError::from)
    }

    /// Reads a SKOS file's concept schemes without importing anything.
    pub async fn inspect_semantic_vocabulary(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::ImportSemanticVocabularyRequestDto,
    ) -> Result<fm_transport_dto::SkosDocumentDto, ApplicationError> {
        self.authorized_semantic_status(access).await?;
        crate::semantic_vocabulary::inspect_document(&request.document)
            .map_err(crate::semantic_vocabulary::vocabulary_error)
            .map_err(ApplicationError::from)
    }

    /// Updates one vocabulary's advanced labelling parameters.
    pub async fn update_semantic_vocabulary_labelling(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::UpdateSemanticVocabularyLabellingRequestDto,
    ) -> Result<fm_transport_dto::SemanticVocabularyDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        self.authorized_semantic_status(access).await?;
        self.vocabularies
            .update_labelling_config(request)
            .map_err(ApplicationError::from)
    }

    /// Exports the authoritative source and accepted edits without derived annotations.
    pub async fn export_semantic_vocabulary(
        &self,
        access: &SemanticAccessContext,
        vocabulary_id: &str,
    ) -> Result<fm_transport_dto::ExportSemanticVocabularyResponseDto, ApplicationError> {
        self.semantic_library()
            .await
            .status(access)
            .map_err(crate::semantic_vocabulary::library_error)?;
        let vocabulary = self
            .vocabularies
            .open()
            .map_err(crate::semantic_vocabulary::vocabulary_error)?
            .get(vocabulary_id)
            .map_err(crate::semantic_vocabulary::vocabulary_error)?;
        Ok(fm_transport_dto::ExportSemanticVocabularyResponseDto {
            skos_json: crate::semantic_vocabulary::export_skos_json(&vocabulary)
                .map_err(crate::semantic_vocabulary::vocabulary_error)?,
        })
    }

    /// Attaches a vocabulary only to roots/workspaces already authorized for this caller.
    pub async fn attach_semantic_vocabulary(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::AttachSemanticVocabularyRequestDto,
    ) -> Result<fm_transport_dto::SemanticVocabularyDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        let status = self.authorized_semantic_status(access).await?;
        let attached = self
            .vocabularies
            .attach(&status, request.clone())
            .map_err(ApplicationError::from)?;
        self.label_attached_vocabulary(access, &request).await;
        Ok(attached)
    }

    /// Applies an explicit accept/edit/reject decision to a review-only candidate.
    pub async fn review_semantic_concept_candidate(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::ReviewConceptCandidateRequestDto,
    ) -> Result<fm_transport_dto::SemanticVocabularyDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        self.authorized_semantic_status(access).await?;
        self.vocabularies
            .review_candidate(request)
            .map_err(ApplicationError::from)
    }

    /// Previews or confirms vocabulary deletion, reporting every affected attachment.
    pub async fn delete_semantic_vocabulary(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::DeleteSemanticVocabularyRequestDto,
    ) -> Result<fm_transport_dto::DeleteSemanticVocabularyImpactDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        self.authorized_semantic_status(access).await?;
        let impact = self
            .vocabularies
            .delete(request)
            .map_err(ApplicationError::from)?;
        if impact.deleted {
            self.labelling.forget(&impact.vocabulary_id);
        }
        Ok(impact)
    }

    /// The library status the caller may see, which also proves the caller is authorized.
    pub(super) async fn authorized_semantic_status(
        &self,
        access: &SemanticAccessContext,
    ) -> Result<SemanticLibraryStatus, ApplicationError> {
        self.semantic_library()
            .await
            .status(access)
            .map_err(crate::semantic_vocabulary::library_error)
            .map_err(ApplicationError::from)
    }

    /// Vocabulary and saved-conversation stores live in this host's settings
    /// directory, which an attached host shares with the desktop app that owns
    /// them. An attached host may read them but never change them.
    pub(super) fn ensure_semantic_shared_store_writable(&self) -> Result<(), ApplicationError> {
        if self.semantic_library.is_attached_desktop() {
            return Err(ApplicationError::PermissionDenied);
        }
        Ok(())
    }

    pub(crate) async fn ensure_semantic_library_operation(
        &self,
        access: &SemanticAccessContext,
        operation: SemanticLibraryOperation,
    ) -> Result<(), SemanticLibraryError> {
        self.semantic_library()
            .await
            .ensure_operation_allowed(access, operation)
    }

    /// Reports the safe semantic-library policy/catalog/state projection.
    ///
    /// # Errors
    ///
    /// Returns an authorization, lock, or persistence failure.
    pub async fn semantic_library_status(
        &self,
        access: &SemanticAccessContext,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let mut status = self.semantic_library().await.status(access)?;
        for root in &mut status.roots {
            if let Ok(root_id) = root.id.parse() {
                root.ocr_required_files = self.semantic_indexing.ocr_required_files(root_id);
                root.failed_sources = self.semantic_indexing.failed_sources(root_id);
                root.invalid_facet_counts = self.semantic_indexing.invalid_facet_counts(root_id);
                root.invalid_facet_counts_truncated = self
                    .semantic_indexing
                    .invalid_facet_counts_truncated(root_id);
                root.skipped_files = self
                    .semantic_indexing
                    .skipped_files(root_id)
                    .into_iter()
                    .map(
                        |(reason, files)| crate::semantic_library::SemanticSkippedFiles {
                            reason,
                            files,
                        },
                    )
                    .collect();
            }
        }
        Ok(status)
    }

    /// Changes Gemma's optional media consent without replacing its text index.
    ///
    /// A running worker has its media encoders fixed at launch. Retire it after
    /// the durable change so the next request launches with current consent.
    pub async fn update_semantic_gemma_media(
        &self,
        access: &SemanticAccessContext,
        media: fm_semantic_library::GemmaMediaSelection,
        expected_revision: u64,
        confirm_removal: bool,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let library = self.semantic_library().await;
        self.semantic_indexing
            .apply_gemma_media_change(library, access, media, expected_revision, confirm_removal)
            .await?;
        self.semantic_library_status(access).await
    }

    /// Starts a separate, empty Gemma library after explicit fresh-index consent.
    pub async fn initialize_semantic_gemma_library(
        &self,
        dimensions: u32,
        media: fm_semantic_library::GemmaMediaSelection,
        confirm_fresh_index: bool,
    ) -> Result<(), SemanticLibraryError> {
        if !confirm_fresh_index {
            return Err(SemanticLibraryError::InvalidRequest);
        }
        self.semantic_library
            .initialize_gemma(&self.semantic_components, dimensions, media)
            .await
    }

    /// Reads locked Gemma dimensions and media choices, if initialized.
    pub async fn semantic_gemma_library_setup(
        &self,
    ) -> Result<Option<crate::semantic_library::GemmaLibrarySetup>, SemanticLibraryError> {
        self.semantic_library
            .gemma_setup(&self.semantic_components)
            .await
    }

    /// Replaces the composed default with an explicitly configured library
    /// service.
    #[must_use]
    pub fn with_semantic_library_service(
        mut self,
        semantic_library: SemanticLibraryService,
    ) -> Self {
        self.semantic_library = SemanticLibraryComposition::fixed(semantic_library);
        self
    }

    /// Resolves the composed semantic-library capability.
    ///
    /// Desktop composition is deferred: a device-local library only exists once
    /// managed components (task 0178) report an installed data root and an
    /// active model, because only then are its roots and immutable embedding
    /// identity known backend-authoritatively. Until then the capability is
    /// explicitly unavailable rather than rooted at an invented path.
    pub(crate) async fn semantic_library(&self) -> Arc<SemanticLibraryService> {
        self.semantic_library
            .resolve(&self.semantic_components)
            .await
    }

    /// Re-reads the workspace list for roots enrolled in every workspace and
    /// folds roots that only reference deleted workspaces into all workspaces.
    ///
    /// A deleted workspace's references are detached, and a root left without
    /// any explicit workspace is available everywhere, so its data never
    /// becomes unreachable.
    pub(crate) async fn refresh_semantic_workspace_directory(&self) {
        let limit_mib = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .semantic_max_source_mib;
        self.semantic_indexing.set_max_source_mib(limit_mib);
        let Ok(summaries) = self.workspaces.list().await else {
            return;
        };
        let existing: std::collections::HashSet<uuid::Uuid> =
            summaries.iter().map(|summary| summary.id.into()).collect();
        let library = self.semantic_library().await;
        // An empty workspace store means nothing is known yet, not that every reference is
        // dangling, so nothing is pruned.
        if !existing.is_empty()
            && let Ok(status) = library.status(&SemanticAccessContext::Host)
        {
            let missing: std::collections::BTreeSet<uuid::Uuid> = status
                .roots
                .iter()
                .flat_map(|root| root.workspace_references.iter().copied())
                .filter(|id| !existing.contains(id))
                .collect();
            for id in missing {
                let _ = library.detach_workspace(id.into());
            }
        }
        self.semantic_indexing.set_all_workspaces(
            summaries
                .iter()
                .filter(|summary| !summary.ephemeral)
                .map(|summary| summary.id)
                .collect(),
        );
    }

    /// Reports effective consent for the verified active folder.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, lock, or persistence
    /// failure.
    pub async fn semantic_library_folder_status(
        &self,
        access: &SemanticAccessContext,
        context: SemanticFolderContext,
    ) -> Result<SemanticFolderStatus, SemanticLibraryError> {
        let consent = self.semantic_consent_context(context.clone()).await;
        let status = self
            .semantic_library()
            .await
            .folder_status(access, &consent)?;
        self.ensure_enrolment_folder(&context).await?;
        Ok(status)
    }

    /// Creates an enrolment disclosure for the verified active folder.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, lock, or persistence
    /// failure.
    pub async fn semantic_library_preview_enrolment(
        &self,
        access: &SemanticAccessContext,
        context: SemanticFolderContext,
        recursive: bool,
    ) -> Result<SemanticEnrolmentPreview, SemanticLibraryError> {
        self.semantic_library_preview_enrolment_with_pdf_image_policy(
            access, context, recursive, false, None,
        )
        .await
    }

    /// Creates an enrolment disclosure with additional per-root PDF image consent.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, lock, or persistence
    /// failure.
    pub async fn semantic_library_preview_enrolment_with_pdf_image_policy(
        &self,
        access: &SemanticAccessContext,
        context: SemanticFolderContext,
        recursive: bool,
        pdf_images_enabled: bool,
        pdf_image_page_budget: Option<u32>,
    ) -> Result<SemanticEnrolmentPreview, SemanticLibraryError> {
        self.semantic_library_preview_enrolment_with_options(
            access,
            context,
            recursive,
            pdf_images_enabled,
            pdf_image_page_budget,
            None,
        )
        .await
    }

    /// Creates an enrolment disclosure with every per-root choice. A JSON Lines
    /// key mapping enrols one visible file instead of the active folder.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, lock, or persistence
    /// failure.
    pub async fn semantic_library_preview_enrolment_with_options(
        &self,
        access: &SemanticAccessContext,
        context: SemanticFolderContext,
        recursive: bool,
        pdf_images_enabled: bool,
        pdf_image_page_budget: Option<u32>,
        jsonl_mapping: Option<fm_semantic_library::JsonlRecordMapping>,
    ) -> Result<SemanticEnrolmentPreview, SemanticLibraryError> {
        let library = self.semantic_library().await;
        library.ensure_operation_allowed(access, SemanticLibraryOperation::PreviewEnrolment)?;
        if jsonl_mapping.is_some() {
            self.ensure_enrolment_file(&context).await?;
        } else {
            self.ensure_enrolment_folder(&context).await?;
        }
        let context = self.semantic_consent_context(context).await;
        library.preview_enrolment_with_options(
            access,
            context,
            recursive,
            pdf_images_enabled,
            pdf_image_page_budget,
            jsonl_mapping,
        )
    }

    /// Confirms one live enrolment disclosure for the still-active folder.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, stale-revision,
    /// stale-confirmation, lock, or persistence failure.
    pub async fn semantic_library_confirm_enrolment(
        &self,
        access: &SemanticAccessContext,
        confirmation_id: &str,
        expected_revision: u64,
        context: SemanticFolderContext,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let library = self.semantic_library().await;
        library.ensure_operation_allowed(access, SemanticLibraryOperation::Enrol)?;
        if self.ensure_enrolment_folder(&context).await.is_err() {
            self.ensure_enrolment_file(&context).await?;
        }
        let context = self.semantic_consent_context(context).await;
        library.confirm_enrolment(access, confirmation_id, expected_revision, &context)
    }

    /// Creates an authoritative destructive exclusion plan.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, consent-state,
    /// stale-revision, lock, or persistence failure.
    pub async fn semantic_library_plan_exclusion(
        &self,
        access: &SemanticAccessContext,
        context: SemanticFolderContext,
        expected_revision: u64,
    ) -> Result<SemanticExclusionPlan, SemanticLibraryError> {
        let library = self.semantic_library().await;
        library.ensure_operation_allowed(access, SemanticLibraryOperation::PlanExclusion)?;
        self.ensure_active_or_enrolled_semantic_root(access, &context, &library)
            .await?;
        let context = self.semantic_consent_context(context).await;
        library.plan_exclusion(access, context, expected_revision)
    }

    /// Confirms one exclusion plan for the active folder or an enrolled root.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, stale-revision,
    /// stale-confirmation, lock, or persistence failure.
    pub async fn semantic_library_confirm_exclusion(
        &self,
        access: &SemanticAccessContext,
        confirmation_id: &str,
        expected_revision: u64,
        context: SemanticFolderContext,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let library = self.semantic_library().await;
        library.ensure_operation_allowed(access, SemanticLibraryOperation::ConfirmExclusion)?;
        self.ensure_active_or_enrolled_semantic_root(access, &context, &library)
            .await?;
        let context = self.semantic_consent_context(context).await;
        self.ensure_photo_cleanup().await;
        library.confirm_exclusion(access, confirmation_id, expected_revision, &context)
    }

    /// Resumes one authoritative cleanup plan.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, not-found, stale-revision, lock,
    /// or persistence failure.
    pub async fn semantic_library_resume_cleanup(
        &self,
        access: &SemanticAccessContext,
        plan_id: fm_semantic_library::DeletionPlanId,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.semantic_library()
            .await
            .resume_cleanup(access, plan_id, expected_revision)
    }

    /// Pauses ingestion while preserving consent and indexed data.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, lock, or
    /// persistence failure.
    pub async fn semantic_library_pause(
        &self,
        access: &SemanticAccessContext,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.semantic_library()
            .await
            .pause(access, expected_revision)
    }

    /// Resumes semantic ingestion.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, lock, or
    /// persistence failure.
    pub async fn semantic_library_resume(
        &self,
        access: &SemanticAccessContext,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.semantic_library()
            .await
            .resume(access, expected_revision)
    }

    /// Replaces fixed, safe eligibility overrides for an attached root.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, unsafe-override,
    /// not-found, stale-revision, lock, or persistence failure.
    pub async fn semantic_library_update_eligibility_overrides(
        &self,
        access: &SemanticAccessContext,
        root_id: fm_semantic_library::RootId,
        workspace_id: fm_domain::WorkspaceId,
        expected_revision: u64,
        overrides: std::collections::BTreeMap<
            fm_semantic_library::EligibilityReason,
            fm_semantic_library::EligibilityOverride,
        >,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let library = self.semantic_library().await;
        library.ensure_operation_allowed(
            access,
            SemanticLibraryOperation::UpdateEligibilityOverrides,
        )?;
        self.workspaces
            .load(workspace_id)
            .await
            .map_err(|_| SemanticLibraryError::WorkspaceRequired)?;
        let workspace_id = self.semantic_workspace_id(workspace_id).await;
        library.update_eligibility_overrides(
            access,
            root_id,
            workspace_id,
            expected_revision,
            overrides,
        )
    }

    /// Chooses the workspaces a root is available in; none selected means all.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, not-found, stale-revision, lock, or
    /// persistence failure.
    pub async fn semantic_library_update_root_workspaces(
        &self,
        access: &SemanticAccessContext,
        root_id: fm_semantic_library::RootId,
        workspaces: Vec<fm_domain::WorkspaceId>,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let library = self.semantic_library().await;
        library.ensure_operation_allowed(access, SemanticLibraryOperation::UpdateRootWorkspaces)?;
        for workspace_id in &workspaces {
            self.workspaces
                .load(*workspace_id)
                .await
                .map_err(|_| SemanticLibraryError::WorkspaceRequired)?;
        }
        library.update_root_workspaces(access, root_id, workspaces, expected_revision)
    }

    /// Records that an enrolled semantic root is temporarily unreachable.
    ///
    /// This is an internal reconciliation capability for watchers and the
    /// incremental ingestion scheduler of task 0182, not a user mutation:
    /// consent and every indexed generation survive untouched.
    ///
    /// # Errors
    ///
    /// Returns an authorization, not-found, lock, or persistence failure.
    pub async fn semantic_library_mark_root_unavailable(
        &self,
        access: &SemanticAccessContext,
        root_id: fm_semantic_library::RootId,
        reason: fm_semantic_library::RootUnavailabilityReason,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.semantic_library()
            .await
            .mark_root_unavailable(access, root_id, reason)
    }

    /// Applies provider observations to an enrolled semantic root, following a
    /// move and restoring availability only when stable identity proves it.
    ///
    /// This is the only way a quarantined root becomes available again. The
    /// observations must come from a provider capability that exposes a
    /// verified stable entry and volume identity; an observation without one
    /// leaves the root exactly as unavailable as it was.
    ///
    /// # Errors
    ///
    /// Returns an authorization, invalid-request, lock, or persistence failure.
    pub async fn semantic_library_observe_root_identity(
        &self,
        access: &SemanticAccessContext,
        root_id: fm_semantic_library::RootId,
        observations: &[fm_semantic_library::ObservedRootIdentity],
    ) -> Result<fm_semantic_library::RootMoveResolution, SemanticLibraryError> {
        self.semantic_library()
            .await
            .observe_root_identity(access, root_id, observations)
    }

    /// Commits one complete successful reconciliation of a semantic root.
    ///
    /// # Errors
    ///
    /// Returns an authorization, invalid-request, lock, or persistence failure.
    pub async fn semantic_library_complete_reconciliation(
        &self,
        access: &SemanticAccessContext,
        root_id: fm_semantic_library::RootId,
        observed_occurrences: &std::collections::BTreeSet<fm_semantic_library::OccurrenceId>,
    ) -> Result<u64, SemanticLibraryError> {
        self.semantic_library()
            .await
            .complete_reconciliation(access, root_id, observed_occurrences)
    }

    /// Returns provider-neutral worker feed decisions and curated eligibility
    /// verdicts for host-enumerated candidates.
    ///
    /// # Errors
    ///
    /// Returns an authorization, invalid-request, not-found, lock, or
    /// persistence failure.
    pub async fn semantic_library_worker_feed_plan(
        &self,
        access: &SemanticAccessContext,
        candidates: &[SemanticFeedCandidate],
    ) -> Result<SemanticWorkerFeedPlan, SemanticLibraryError> {
        self.semantic_library()
            .await
            .worker_feed_plan(access, candidates)
    }

    /// Records that an enrolled semantic root could not be reached at its own
    /// location.
    ///
    /// This direction is safe without identity proof because it only ever
    /// *reduces* what the library will do: consent, evidence, and generations
    /// survive, ingestion stops, and source links show as unavailable. The
    /// opposite direction is not symmetric and is deliberately absent —
    /// restoring availability requires
    /// [`semantic_library_observe_root_identity`](Self::semantic_library_observe_root_identity)
    /// and a provider-verified stable identity, because a readable path is not
    /// proof that it is still the same directory.
    ///
    /// Absence is never deletion — only
    /// [`semantic_library_complete_reconciliation`](Self::semantic_library_complete_reconciliation)
    /// may remove missing documents. Scheduling a periodic identity-proving
    /// crawl at the policy cadence remains task 0182's responsibility.
    pub async fn semantic_library_quarantine_unreachable_root(
        &self,
        location: &fm_domain::Location,
    ) {
        let library = self.semantic_library().await;
        let access = SemanticAccessContext::Host;
        let Ok(Some(root_id)) = library.enrolled_root_at(&access, location) else {
            return;
        };
        let _ = library.mark_root_unavailable(
            &access,
            root_id,
            fm_semantic_library::RootUnavailabilityReason::Missing,
        );
    }

    /// Resolves the workspace whose semantic consent a window acts under.
    ///
    /// Semantic roots are referenced by named workspaces. Every window runs in
    /// an ephemeral per-window fork, so a fork acts on behalf of the named
    /// workspace it was forked from; a from-scratch fork (no source), a named
    /// workspace, or an unknown id resolves to itself and is validated by the
    /// caller as before.
    pub(super) async fn semantic_workspace_id(
        &self,
        id: fm_domain::WorkspaceId,
    ) -> fm_domain::WorkspaceId {
        match self.workspaces.load(id).await {
            Ok(workspace) if workspace.ephemeral => workspace.forked_from.unwrap_or(id),
            _ => id,
        }
    }

    /// [`Self::semantic_workspace_id`] for a raw transport workspace id.
    pub(super) async fn semantic_workspace_uuid(&self, id: Uuid) -> Uuid {
        self.semantic_workspace_id(id.into()).await.into()
    }

    /// Re-targets a verified window folder context at its consent workspace.
    pub(super) async fn semantic_consent_context(
        &self,
        context: SemanticFolderContext,
    ) -> SemanticFolderContext {
        let workspace_id = self.semantic_workspace_id(context.workspace_id).await;
        SemanticFolderContext::new(workspace_id, context.location)
    }

    pub(super) async fn ensure_active_semantic_folder(
        &self,
        context: &SemanticFolderContext,
    ) -> Result<(), SemanticLibraryError> {
        let workspace = self
            .workspaces
            .load(context.workspace_id)
            .await
            .map_err(|_| SemanticLibraryError::WorkspaceRequired)?;
        let active = workspace
            .panes
            .iter()
            .find(|pane| pane.id == workspace.active_pane_id)
            .and_then(|pane| pane.tabs.iter().find(|tab| tab.id == pane.active_tab_id))
            .map(|tab| &tab.location);
        if active == Some(&context.location) {
            Ok(())
        } else {
            Err(SemanticLibraryError::WorkspaceRequired)
        }
    }

    /// The folder an enrolment step may act on: the active pane's folder, or the configured notes
    /// folder. The notes dialog sets that folder up and shows it in its consent step, so it needs
    /// no navigation to be the active one.
    pub(super) async fn ensure_enrolment_folder(
        &self,
        context: &SemanticFolderContext,
    ) -> Result<(), SemanticLibraryError> {
        self.workspaces
            .load(context.workspace_id)
            .await
            .map_err(|_| SemanticLibraryError::WorkspaceRequired)?;
        if self.ensure_active_semantic_folder(context).await.is_ok()
            || self.notes.root().as_ref() == Some(&context.location)
        {
            return Ok(());
        }
        Err(SemanticLibraryError::WorkspaceRequired)
    }

    pub(crate) async fn read_jsonl_sample(
        &self,
        location: &Location,
    ) -> Result<JsonlSample, fm_vfs::VfsError> {
        use tokio::io::AsyncReadExt as _;
        let provider = self.model_files.resolve(location)?;
        let cancellation = tokio_util::sync::CancellationToken::new();
        let entry = fm_vfs::EntryRef {
            id: fm_domain::EntryId::new(),
            location: location.clone(),
        };
        let summary = provider.inspect(&entry, cancellation.child_token()).await?;
        if summary.kind != fm_domain::EntryKind::File {
            return Err(fm_vfs::VfsError::Io {
                message: "not a file".to_owned(),
            });
        }
        let reader = provider
            .open_read(&entry, cancellation.child_token())
            .await?;
        let mut bytes = Vec::new();
        let limit = JSONL_INSPECT_SAMPLE_BYTES as u64 + 1;
        reader
            .take(limit)
            .read_to_end(&mut bytes)
            .await
            .map_err(|error| fm_vfs::VfsError::Io {
                message: error.to_string(),
            })?;
        let truncated = bytes.len() > JSONL_INSPECT_SAMPLE_BYTES;
        bytes.truncate(JSONL_INSPECT_SAMPLE_BYTES);
        Ok(JsonlSample { bytes, truncated })
    }

    /// A file may be enrolled on its own while it is listed in the active
    /// folder (its context menu is where the request starts).
    pub(crate) async fn ensure_enrolment_file(
        &self,
        context: &SemanticFolderContext,
    ) -> Result<(), SemanticLibraryError> {
        let parent = context
            .location
            .parent()
            .ok()
            .flatten()
            .ok_or(SemanticLibraryError::WorkspaceRequired)?;
        self.ensure_active_semantic_folder(&SemanticFolderContext::new(
            context.workspace_id,
            parent,
        ))
        .await
    }

    pub(super) async fn ensure_active_or_enrolled_semantic_root(
        &self,
        access: &SemanticAccessContext,
        context: &SemanticFolderContext,
        library: &SemanticLibraryService,
    ) -> Result<(), SemanticLibraryError> {
        if self.ensure_active_semantic_folder(context).await.is_ok() {
            return Ok(());
        }
        self.workspaces
            .load(context.workspace_id)
            .await
            .map_err(|_| SemanticLibraryError::WorkspaceRequired)?;
        if library
            .status(access)?
            .roots
            .iter()
            .any(|root| root.location == context.location)
        {
            Ok(())
        } else {
            Err(SemanticLibraryError::WorkspaceRequired)
        }
    }

    /// Streams a provider-neutral document into the semantic capability.
    pub async fn semantic_ingest(
        &self,
        ingestion: DocumentIngestion,
    ) -> Result<SemanticJobId, SemanticError> {
        self.semantic.ingest(ingestion).await
    }

    /// Executes a scoped semantic query.
    pub async fn semantic_query(
        &self,
        query: SemanticQuery,
    ) -> Result<Vec<SemanticSearchResult>, SemanticError> {
        self.semantic.query(query).await
    }

    /// Reads one scoped semantic ingestion job.
    pub async fn semantic_ingestion_job(
        &self,
        scope: SemanticScope,
        job_id: SemanticJobId,
    ) -> Result<SemanticIngestionJob, SemanticError> {
        self.semantic.ingestion_job(scope, job_id).await
    }

    /// Reads a scoped snapshot of semantic progress events.
    pub async fn semantic_events(
        &self,
        scope: SemanticScope,
    ) -> Result<Vec<SemanticProgressEvent>, SemanticError> {
        self.semantic.events(scope).await
    }

    /// Requests cancellation of an opaque semantic operation.
    pub async fn semantic_cancel(
        &self,
        operation_id: SemanticOperationId,
    ) -> Result<bool, SemanticError> {
        self.semantic.cancel(operation_id).await
    }

    /// Requests bounded graceful shutdown of the semantic capability.
    pub async fn semantic_shutdown(&self, grace: Duration) -> Result<(), SemanticError> {
        self.semantic.shutdown(grace).await
    }
}

/// Bytes of a JSON Lines file looked at to list its keys.
const JSONL_INSPECT_SAMPLE_BYTES: usize = 4 * 1024 * 1024;

/// The start of a JSON Lines file.
pub(crate) struct JsonlSample {
    pub(crate) bytes: Vec<u8>,
    pub(crate) truncated: bool,
}
