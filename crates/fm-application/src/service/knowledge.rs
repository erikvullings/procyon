//! The `FileManagerService` capabilities for knowledge.

use super::*;

impl FileManagerService {
    /// Replaces the unavailable default with a worker-backed summary capability.
    #[must_use]
    pub fn with_document_summary_capability(
        mut self,
        capability: Arc<dyn DocumentSummaryCapability>,
    ) -> Self {
        self.document_summaries = DocumentSummaryCoordinator::new(capability);
        self
    }

    /// Replaces the unavailable default with a worker-backed corpus theme capability.
    #[must_use]
    pub fn with_corpus_theme_capability(
        mut self,
        capability: Arc<dyn crate::corpus_themes::CorpusThemeCapability>,
    ) -> Self {
        self.corpus_themes = crate::corpus_themes::CorpusThemeCoordinator::new(capability);
        self
    }

    /// Replaces the unavailable default with a worker-backed Ask retriever.
    #[must_use]
    pub fn with_rag_retrieval_capability(
        mut self,
        capability: Arc<dyn RagRetrievalCapability>,
    ) -> Self {
        self.rag.set_retrieval(capability);
        self
    }

    /// Replaces the unavailable default with a worker-backed knowledge
    /// retriever. Search is complete without any generation profile.
    #[must_use]
    pub fn with_knowledge_retrieval_capability(
        mut self,
        capability: Arc<dyn KnowledgeRetrievalCapability>,
    ) -> Self {
        self.knowledge = KnowledgeService::with_release_access(capability, self.knowledge_release);
        self
    }

    /// Replaces the build-owned Structured Knowledge Search release decision.
    ///
    /// Hosts and tests use this to model a qualified or unqualified release
    /// build explicitly; ordinary construction keeps whatever decision this
    /// build was compiled with.
    #[must_use]
    pub fn with_knowledge_release_access(mut self, access: KnowledgeReleaseAccess) -> Self {
        self.knowledge_release = access;
        self.knowledge.set_release_access(access);
        self
    }

    /// Reports whether themes are meaningful for a scope and its current index revision.
    pub async fn get_corpus_theme_status(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::GetCorpusThemeStatusRequestDto,
    ) -> Result<fm_transport_dto::CorpusThemeStatusDto, ApplicationError> {
        let (scope, _titles) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        self.corpus_themes
            .status(scope)
            .await
            .map_err(ApplicationError::from)
    }

    /// Lists the authorized sources contributing to one theme, for a theme-filtered search.
    pub async fn get_corpus_theme_sources(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::GetCorpusThemeSourcesRequestDto,
    ) -> Result<fm_transport_dto::CorpusThemeSourcesDto, ApplicationError> {
        let (scope, _titles) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        self.corpus_themes
            .sources(
                scope,
                request.theme,
                request.fingerprint,
                &tokio_util::sync::CancellationToken::new(),
            )
            .await
            .map_err(ApplicationError::from)
    }

    /// Discovers labelled themes across the authorized chunks of a scope.
    pub async fn analyze_corpus_themes(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::AnalyzeCorpusThemesRequestDto,
    ) -> Result<fm_transport_dto::CorpusThemesResponseDto, ApplicationError> {
        let (scope, titles) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        self.corpus_themes
            .analyze(
                scope,
                request.max_themes,
                &titles,
                &self.vocabularies.concept_labels(),
                &tokio_util::sync::CancellationToken::new(),
            )
            .await
            .map_err(ApplicationError::from)
    }

    /// Groups the authorized documents of a scope by the concepts of one device SKOS vocabulary
    /// (task 0456). Reads the already-published concept annotations; computes no embeddings.
    pub async fn analyze_vocabulary_themes(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::AnalyzeVocabularyThemesRequestDto,
    ) -> Result<fm_transport_dto::VocabularyThemesResponseDto, ApplicationError> {
        let (scope, titles) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        let vocabulary = self
            .vocabularies
            .open()
            .and_then(|store| store.get(&request.vocabulary_id))
            .map_err(|error| {
                ApplicationError::from(crate::semantic_vocabulary::vocabulary_error(error))
            })?;
        if request.background_labelling {
            self.labelling.start(
                self.corpus_themes.clone(),
                scope.clone(),
                vocabulary.clone(),
            );
        }
        self.corpus_themes
            .analyze_vocabulary_with_stance(
                scope,
                &vocabulary,
                request.min_confidence,
                &titles,
                &self.stance,
                request.background_labelling,
                &tokio_util::sync::CancellationToken::new(),
            )
            .await
            .map_err(ApplicationError::from)
    }

    /// Records analyst feedback on an exact vocabulary passage after re-authorizing its source.
    pub async fn record_analyst_decision(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::RecordAnalystDecisionRequestDto,
    ) -> Result<fm_transport_dto::AnalystDecisionAckDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        let (scope, _titles) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        let vocabulary = self
            .vocabularies
            .open()
            .and_then(|store| store.get(&request.vocabulary_id))
            .map_err(|error| {
                ApplicationError::from(crate::semantic_vocabulary::vocabulary_error(error))
            })?;
        let decision = fm_semantic_worker::semantic_storage::AnalystDecision {
            tenant_id: scope.tenant_id.clone(),
            library_id: scope.library_id.clone(),
            vocabulary_id: request.vocabulary_id,
            concept_uri: request.concept_uri,
            record_id: request.record_id,
            chunk_hash: request.chunk_hash,
            decision: match request.decision {
                fm_transport_dto::AnalystDecisionKindDto::Confirm => {
                    fm_semantic_worker::semantic_storage::AnalystDecisionKind::Confirm
                }
                fm_transport_dto::AnalystDecisionKindDto::Reject => {
                    fm_semantic_worker::semantic_storage::AnalystDecisionKind::Reject
                }
                fm_transport_dto::AnalystDecisionKindDto::Reassign => {
                    fm_semantic_worker::semantic_storage::AnalystDecisionKind::Reassign
                }
            },
            target_concept_uri: request.target_concept_uri,
            at_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
                .unwrap_or(0),
            note: request.note,
        };
        self.corpus_themes
            .record_analyst_decision(scope, &vocabulary, decision)
            .await
            .map_err(ApplicationError::from)
    }

    /// Draws or re-reads a seeded, stratified sample for per-concept precision review.
    pub async fn sample_concept_hits(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::SampleConceptHitsRequestDto,
    ) -> Result<fm_transport_dto::ConceptReviewSampleDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        let (scope, titles) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        let vocabulary = self
            .vocabularies
            .open()
            .and_then(|store| store.get(&request.vocabulary_id))
            .map_err(|error| {
                ApplicationError::from(crate::semantic_vocabulary::vocabulary_error(error))
            })?;
        let mut sample = self
            .corpus_themes
            .review_concept_sample(
                scope,
                &vocabulary,
                &request.concept_uri,
                request.sample_size,
                request.seed,
                &titles,
            )
            .await
            .map_err(ApplicationError::from)?;
        crate::corpus_themes::apply_stance_to_sample(&mut sample, &vocabulary, &self.stance)?;
        Ok(sample)
    }

    /// Applies confirmed/rejected passages as examples of one vocabulary concept.
    pub async fn apply_analyst_examples(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::ApplyAnalystExamplesRequestDto,
    ) -> Result<fm_transport_dto::ApplyAnalystExamplesResponseDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        let (scope, _titles) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        let vocabulary = self
            .vocabularies
            .open()
            .and_then(|store| store.get(&request.vocabulary_id))
            .map_err(|error| {
                ApplicationError::from(crate::semantic_vocabulary::vocabulary_error(error))
            })?;
        self.corpus_themes
            .apply_analyst_examples(&self.vocabularies, scope, &vocabulary, &request.concept_uri)
            .await
            .map_err(ApplicationError::from)
    }

    /// Exports the themes of a re-authorized scope to a file (task 0298).
    ///
    /// The analysis is computed on the backend for the authorized scope; nothing the caller
    /// supplies is trusted as theme content. The file goes through the destination provider's
    /// audited `WRITE` path.
    pub async fn export_corpus_themes(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::ExportCorpusThemesRequestDto,
    ) -> Result<fm_transport_dto::ExportCorpusThemesResponseDto, ApplicationError> {
        let (scope, titles) = self
            .resolve_corpus_theme_scope(access, &request.scope, &request.facets)
            .await?;
        self.corpus_themes
            .export(
                scope,
                &titles,
                &self.vocabularies.concept_labels(),
                request,
                &self.model_files,
            )
            .await
            .map_err(ApplicationError::from)
    }

    /// Re-authorizes a visible scope into the exact sources the worker may read.
    pub(super) async fn resolve_corpus_theme_scope(
        &self,
        access: &SemanticAccessContext,
        scope: &RagScopeDto,
        facets: &[fm_transport_dto::FacetFilterDto],
    ) -> Result<
        (
            fm_semantic_worker::corpus_theme_storage::CorpusScope,
            HashMap<String, String>,
        ),
        ApplicationError,
    > {
        let facet_filters = facets
            .iter()
            .map(crate::knowledge_mapping::facet_filter_from_dto)
            .collect::<Result<Vec<_>, _>>()
            .map_err(ApplicationError::from)?;
        fm_semantic_worker::facet_filter::validate_facet_filters(&facet_filters)
            .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
        let library = self.semantic_library().await;
        let workspace_id = self.semantic_workspace_uuid(scope.workspace_id).await;
        let (mut scope, titles) = crate::corpus_themes::CorpusThemeCoordinator::resolve_scope(
            &library,
            workspace_id,
            access,
            scope,
        )
        .map_err(ApplicationError::from)?;
        scope.facet_filters = facet_filters;
        Ok((scope, titles))
    }

    /// Prepares bounded key passages and the disclosure required before generation.
    pub async fn preview_document_summary(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::PreviewDocumentSummaryRequestDto,
    ) -> Result<fm_transport_dto::DocumentSummaryPreviewDto, ApplicationError> {
        let context = self
            .summary_context(access, request.target.workspace_id)
            .await;
        self.document_summaries
            .preview_request(&context, request)
            .await
            .map_err(ApplicationError::from)
    }

    /// Generates a summary after revalidating the preview fingerprint.
    pub async fn generate_document_summary(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::GenerateDocumentSummaryRequestDto,
    ) -> Result<fm_transport_dto::DocumentSummaryDto, ApplicationError> {
        let context = self
            .summary_context(access, request.target.workspace_id)
            .await;
        self.document_summaries
            .generate_request(&context, request)
            .await
            .map_err(ApplicationError::from)
    }

    /// Returns the current generated summary, including stale-source state.
    pub async fn get_document_summary(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::GetDocumentSummaryRequestDto,
    ) -> Result<Option<fm_transport_dto::DocumentSummaryDto>, ApplicationError> {
        let context = self
            .summary_context(access, request.target.workspace_id)
            .await;
        self.document_summaries
            .current_request(&context, request)
            .await
            .map_err(ApplicationError::from)
    }

    /// Bundles what the summary coordinator needs from the facade for one request.
    pub(super) async fn summary_context<'a>(
        &'a self,
        access: &'a SemanticAccessContext,
        workspace_id: Uuid,
    ) -> SummaryContext<'a> {
        SummaryContext {
            library: self.semantic_library().await,
            workspace_id: self.semantic_workspace_uuid(workspace_id).await,
            access,
            profiles: &self.llm_profiles,
            conversion: &self.document_conversion,
        }
    }

    /// Retrieves inspectable evidence before any generation request.
    pub async fn preview_rag(
        &self,
        access: &SemanticAccessContext,
        request: PreviewRagRequestDto,
    ) -> Result<RagPreviewDto, ApplicationError> {
        self.preview_rag_with_cancellation(
            access,
            request,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
    }

    /// Retrieves inspectable evidence using a host-owned cancellation token.
    pub async fn preview_rag_with_cancellation(
        &self,
        access: &SemanticAccessContext,
        request: PreviewRagRequestDto,
        cancellation: &tokio_util::sync::CancellationToken,
    ) -> Result<RagPreviewDto, ApplicationError> {
        let library = self.semantic_library().await;
        let workspace_id = self
            .semantic_workspace_uuid(request.scope.workspace_id)
            .await;
        self.rag
            .preview_request(
                &library,
                workspace_id,
                access,
                request,
                &self.llm_profiles,
                cancellation,
            )
            .await
            .map_err(ApplicationError::from)
    }

    /// Generates one read-only answer after revalidating inspected evidence.
    pub async fn generate_rag_answer(
        &self,
        access: &SemanticAccessContext,
        request: GenerateRagAnswerRequestDto,
    ) -> Result<GenerateRagAnswerResponseDto, ApplicationError> {
        self.generate_rag_answer_with_cancellation(
            access,
            request,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
    }

    /// Generates one grounded answer using a host-owned cancellation token.
    pub async fn generate_rag_answer_with_cancellation(
        &self,
        access: &SemanticAccessContext,
        request: GenerateRagAnswerRequestDto,
        cancellation: &tokio_util::sync::CancellationToken,
    ) -> Result<GenerateRagAnswerResponseDto, ApplicationError> {
        let library = self.semantic_library().await;
        let workspace_id = self
            .semantic_workspace_uuid(request.scope.workspace_id)
            .await;
        self.rag
            .answer_request(
                &library,
                workspace_id,
                access,
                request,
                &self.llm_profiles,
                cancellation,
            )
            .await
            .map_err(ApplicationError::from)
    }

    /// Previews grounded Ask evidence as a cancellable operation named by the caller.
    ///
    /// A cancel by `operation_id` reaches the preview whether it arrives before or after it starts;
    /// a duplicate id is rejected while the first operation runs.
    pub async fn preview_rag_operation(
        &self,
        access: &SemanticAccessContext,
        request: PreviewRagRequestDto,
        operation_id: Uuid,
    ) -> Result<RagPreviewDto, ApplicationError> {
        let operation = self.rag_operations.begin(operation_id)?;
        self.preview_rag_with_cancellation(access, request, &operation.cancellation)
            .await
    }

    /// Generates a grounded Ask answer as a cancellable operation named by the caller.
    pub async fn generate_rag_answer_operation(
        &self,
        access: &SemanticAccessContext,
        request: GenerateRagAnswerRequestDto,
        operation_id: Uuid,
    ) -> Result<GenerateRagAnswerResponseDto, ApplicationError> {
        let operation = self.rag_operations.begin(operation_id)?;
        self.generate_rag_answer_with_cancellation(access, request, &operation.cancellation)
            .await
    }

    /// Cancels one grounded Ask operation, or remembers the cancel for one that has not started.
    ///
    /// Returns whether a running operation was cancelled.
    pub fn cancel_rag_operation(&self, operation_id: Uuid) -> bool {
        self.rag_operations.cancel(operation_id)
    }

    /// Persists an explicitly saved, server-authored conversation.
    pub fn save_rag_conversation(
        &self,
        access: &SemanticAccessContext,
        request: SaveRagConversationRequestDto,
    ) -> Result<SavedRagConversationDto, ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        self.rag
            .save_conversation(access, request)
            .map_err(ApplicationError::from)
    }

    /// Lists explicitly saved conversations inside the caller's tenant.
    pub fn list_saved_rag_conversations(
        &self,
        access: &SemanticAccessContext,
        workspace_id: Uuid,
    ) -> Result<Vec<SavedRagConversationDto>, ApplicationError> {
        self.rag
            .list_saved_conversations(access, workspace_id)
            .map_err(ApplicationError::from)
    }

    /// Deletes one caller-owned saved conversation.
    pub fn delete_rag_conversation(
        &self,
        access: &SemanticAccessContext,
        request: DeleteRagConversationRequestDto,
    ) -> Result<(), ApplicationError> {
        self.ensure_semantic_shared_store_writable()?;
        self.rag
            .delete_conversation(access, request)
            .map_err(ApplicationError::from)
    }

    /// Resolves a citation against current workspace authorization and availability.
    pub async fn resolve_rag_citation(
        &self,
        access: &SemanticAccessContext,
        request: ResolveRagCitationRequestDto,
    ) -> Result<ResolvedRagCitationDto, ApplicationError> {
        let workspace_id = self.semantic_workspace_uuid(request.workspace_id).await;
        let occurrence = self
            .semantic_library()
            .await
            .resolve_occurrence(access, workspace_id.into(), &request.source_id)
            .map_err(|error| match error {
                SemanticLibraryError::Unavailable => ApplicationError::ProviderUnavailable,
                SemanticLibraryError::AuthorityDenied { .. } => ApplicationError::PermissionDenied,
                _ => ApplicationError::InvalidRequest(error.to_string()),
            })?
            .ok_or(ApplicationError::NotFound)?;
        Ok(ResolvedRagCitationDto {
            entry_id: occurrence.entry_id.into_inner(),
            location: occurrence.location.into(),
            available: occurrence.available,
        })
    }

    /// Reports independent knowledge retrieval and answer capabilities.
    ///
    /// Full-text, semantic, and answer generation are reported separately so a
    /// host can render a complete search experience without an LLM profile.
    pub async fn knowledge_capabilities(&self) -> fm_transport_dto::KnowledgeCapabilitiesDto {
        self.knowledge
            .capabilities(self.answer_generation_available())
            .await
    }

    /// Lists indexed roots a knowledge search may be scoped to.
    pub async fn list_knowledge_roots(
        &self,
        access: &SemanticAccessContext,
        mut request: fm_transport_dto::ListKnowledgeRootsRequestDto,
    ) -> Result<Vec<fm_transport_dto::KnowledgeRootDto>, ApplicationError> {
        request.workspace_id = self.semantic_workspace_uuid(request.workspace_id).await;
        self.knowledge
            .roots(self.semantic_library().await.as_ref(), access, request)
            .map_err(ApplicationError::from)
    }

    /// Interprets DSL or natural-language composer text deterministically.
    ///
    /// This never contacts an LLM and never resolves authorization.
    #[must_use]
    pub fn parse_knowledge_query(
        &self,
        request: fm_transport_dto::ParseKnowledgeQueryRequestDto,
    ) -> fm_transport_dto::KnowledgeQueryInterpretationDto {
        self.knowledge.parse(request)
    }

    /// Builds the deterministic plan for an authorized scope without retrieving.
    pub async fn plan_knowledge_search(
        &self,
        access: &SemanticAccessContext,
        mut request: fm_transport_dto::PlanKnowledgeSearchRequestDto,
    ) -> Result<fm_transport_dto::KnowledgeSearchPlanDto, ApplicationError> {
        request.scope.workspace_id = self
            .semantic_workspace_uuid(request.scope.workspace_id)
            .await;
        self.knowledge
            .plan(self.semantic_library().await.as_ref(), access, request)
            .map_err(ApplicationError::from)
    }

    /// Executes a knowledge search with a fresh cancellation token.
    pub async fn execute_knowledge_search(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::ExecuteKnowledgeSearchRequestDto,
    ) -> Result<fm_transport_dto::KnowledgeSearchResultDto, ApplicationError> {
        self.execute_knowledge_search_with_cancellation(
            access,
            request,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
    }

    /// Executes a knowledge search using a host-owned cancellation token.
    ///
    /// Retrieval never contacts an LLM: a complete result is returned whether
    /// or not answer generation is available.
    pub async fn execute_knowledge_search_with_cancellation(
        &self,
        access: &SemanticAccessContext,
        mut request: fm_transport_dto::ExecuteKnowledgeSearchRequestDto,
        cancellation: &tokio_util::sync::CancellationToken,
    ) -> Result<fm_transport_dto::KnowledgeSearchResultDto, ApplicationError> {
        request.scope.workspace_id = self
            .semantic_workspace_uuid(request.scope.workspace_id)
            .await;
        self.knowledge
            .execute(
                self.semantic_library().await,
                access,
                request,
                self.answer_generation_available(),
                cancellation,
            )
            .await
            .map_err(ApplicationError::from)
    }

    /// Cancels one running or not-yet-started knowledge search.
    pub fn cancel_knowledge_search(
        &self,
        request: fm_transport_dto::CancelKnowledgeSearchRequestDto,
    ) -> bool {
        self.knowledge.cancel(request.request_id)
    }

    /// Generates one optional answer with a fresh cancellation token.
    pub async fn generate_knowledge_answer(
        &self,
        access: &SemanticAccessContext,
        request: fm_transport_dto::GenerateKnowledgeAnswerRequestDto,
    ) -> Result<fm_transport_dto::KnowledgeAnswerDto, ApplicationError> {
        self.generate_knowledge_answer_with_cancellation(
            access,
            request,
            &tokio_util::sync::CancellationToken::new(),
        )
        .await
    }

    /// Generates one optional answer using a host-owned cancellation token.
    ///
    /// Answer generation is a downstream enhancement of a search that already
    /// happened: it consumes the exact evidence set the caller inspected, named
    /// by its fingerprint, and never reruns or replans retrieval. When that set
    /// is no longer retained the caller is told to search again rather than
    /// silently getting a different one. Generation itself requires an
    /// explicitly selected profile and reuses the same endpoint consent,
    /// redaction, grounding, and cancellation behavior as grounded Ask.
    pub async fn generate_knowledge_answer_with_cancellation(
        &self,
        access: &SemanticAccessContext,
        mut request: fm_transport_dto::GenerateKnowledgeAnswerRequestDto,
        cancellation: &tokio_util::sync::CancellationToken,
    ) -> Result<fm_transport_dto::KnowledgeAnswerDto, ApplicationError> {
        request.workspace_id = self.semantic_workspace_uuid(request.workspace_id).await;
        self.knowledge
            .answer(
                self.semantic_library().await,
                access,
                request,
                &self.llm_profiles,
                cancellation,
            )
            .await
            .map_err(ApplicationError::from)
    }

    /// Cancels one running or not-yet-started knowledge answer.
    pub fn cancel_knowledge_answer(
        &self,
        request: fm_transport_dto::CancelKnowledgeAnswerRequestDto,
    ) -> bool {
        self.knowledge.cancel_answer(request.request_id)
    }

    /// Resolves one opaque evidence source into an exact navigable location.
    ///
    /// Reuses the same authorized occurrence resolution that Ask citations use,
    /// so knowledge results open exactly the indexed source.
    pub async fn resolve_knowledge_source(
        &self,
        access: &SemanticAccessContext,
        mut request: fm_transport_dto::ResolveKnowledgeSourceRequestDto,
    ) -> Result<fm_transport_dto::KnowledgeSourceLocationDto, ApplicationError> {
        request.workspace_id = self.semantic_workspace_uuid(request.workspace_id).await;
        self.knowledge
            .resolve_source(self.semantic_library().await.as_ref(), access, request)
            .map_err(ApplicationError::from)
    }

    /// Whether any generation profile exists for optional answer generation.
    pub(super) fn answer_generation_available(&self) -> bool {
        self.llm_profiles
            .list()
            .is_ok_and(|profiles| !profiles.is_empty())
    }
}
