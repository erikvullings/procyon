//! Search and directory-comparison coordination (task 0119).

use crate::rejection::{Rejection, reason};
use std::sync::Arc;
use std::time::Duration;

use fm_comparison::{
    ComparisonEngine, ComparisonResultsStore, PathFilter, SyncAction, generate_filtered_sync_plan,
};
use fm_domain::{EntryId, EntryKind, EntrySummary, Location, OperationId, ProviderId};
use fm_events::{
    BackendEventPayload, ConflictPolicyPayload, EntryRefPayload, EventAudience, EventBus,
    OperationKindPayload, OperationPayload, OperationProgressDetails, OperationStatePayload,
    SearchExecutionModePayload,
};
use fm_search::{MatchMode, SearchEngine, UnevaluatedPredicate};
use fm_transport_dto::{
    ApplySyncPlanRequestDto, ApplySyncPlanResponseDto, ComparisonPageDto,
    GenerateSyncPlanRequestDto, OperationConflictPolicyDto, SearchEntryKindDto,
    SearchExecutionModeDto, SearchModeDto, SearchNameModeDto, SearchPredicateKindDto,
    SearchProviderLimitationDto, SemanticEvidenceDto, SemanticSearchCoverageDto,
    SemanticSearchResultDto, SemanticSearchScopeDto, StartComparisonRequestDto,
    StartComparisonResponseDto, StartSearchRequestDto, StartSearchResponseDto, SyncPlanDto,
};
use fm_vfs::{EntryRef, ProviderRegistry};
use futures::{StreamExt, stream};
use tokio::time::{Instant, timeout_at};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::ApplicationError;
use crate::operations::operations_coordinator::OperationsCoordinator;
use crate::operations::operations_coordinator::{copy_request, delete_request, rename_request};
use crate::semantic::{
    LibraryId, SemanticOperationId, SemanticQuery, SemanticScope, SemanticService, TenantId,
};
use fm_comparison::{
    ComparisonCriteria, ComparisonEntry, ComparisonEntrySide, ComparisonStatus, SyncMode,
    SyncPlanItem, TimestampRules,
};
use fm_transport_dto::{
    ComparisonCriteriaDto, ComparisonEntryDto, ComparisonEntrySideDto, ComparisonStatusDto,
    SyncActionDto, SyncModeDto, SyncPlanItemDto,
};

pub(crate) struct SearchComparisonCoordinator {
    search: SearchEngine,
    comparison: ComparisonEngine,
    comparison_store: Arc<ComparisonResultsStore>,
    events: EventBus,
    semantic: SemanticService,
    providers: ProviderRegistry,
    file_tags: Arc<crate::files::file_tags::FileTagStore>,
}

impl SearchComparisonCoordinator {
    pub(crate) fn new(
        search: SearchEngine,
        comparison: ComparisonEngine,
        comparison_store: Arc<ComparisonResultsStore>,
        events: EventBus,
        semantic: SemanticService,
        providers: ProviderRegistry,
        file_tags: Arc<crate::files::file_tags::FileTagStore>,
    ) -> Self {
        Self {
            search,
            comparison,
            comparison_store,
            events,
            semantic,
            providers,
            file_tags,
        }
    }

    pub(crate) fn set_semantic(&mut self, semantic: SemanticService) {
        self.semantic = semantic;
    }

    pub(crate) async fn start_search(
        &self,
        request: StartSearchRequestDto,
        semantic_library: Option<&crate::semantic_library::SemanticLibraryService>,
        vocabulary_store: Option<&crate::semantic_vocabulary::VocabularyStore>,
    ) -> Result<StartSearchResponseDto, ApplicationError> {
        let structured = request.structured_query.as_ref();
        if structured.is_some_and(|query| {
            !(1..=fm_transport_dto::search::SEARCH_QUERY_SCHEMA_VERSION)
                .contains(&query.schema_version)
        }) {
            return Err(ApplicationError::from(Rejection::new(
                reason::UNSUPPORTED_QUERY_SCHEMA,
                "unsupported search query schema version",
            )));
        }
        let roots: Vec<Location> = structured.map_or_else(
            || request.roots.iter().cloned().map(Into::into).collect(),
            |query| {
                query
                    .scope
                    .locations
                    .iter()
                    .cloned()
                    .map(Into::into)
                    .collect()
            },
        );
        if let Some(query) = structured.filter(|query| query.mode == SearchModeDto::Tag) {
            return self.start_tag_search(request.workspace_id, query).await;
        }
        if let Some(query) = structured.filter(|query| query.mode == SearchModeDto::Semantic) {
            return self
                .start_semantic_search(request.workspace_id, query, roots, semantic_library)
                .await;
        }
        if let Some(query) = structured.filter(|query| query.mode == SearchModeDto::Concept) {
            return self
                .start_concept_search(
                    request.workspace_id,
                    query,
                    roots,
                    semantic_library,
                    vocabulary_store,
                )
                .await;
        }

        let content = structured
            .and_then(|query| query.content.as_ref())
            .map(|predicate| {
                (
                    predicate.query.as_str(),
                    predicate.regex,
                    predicate.case_sensitive,
                    predicate.whole_word,
                )
            })
            .or_else(|| {
                request.content_query.as_deref().map(|query| {
                    (
                        query,
                        request.content_regex,
                        request.content_case_sensitive,
                        request.content_whole_word,
                    )
                })
            });
        let content_query = content
            .as_ref()
            .map(|(query, regex, case_sensitive, whole_word)| {
                fm_vfs::ContentQuery::new(query, *regex, *case_sensitive, *whole_word)
                    .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
            })
            .transpose()?;
        let search_id = Uuid::new_v4();
        let operation_id = OperationId::from(search_id);
        let audience = EventAudience::Workspace(request.workspace_id.into());
        self.publish_operation(
            audience.clone(),
            operation_id,
            OperationKindPayload::Search,
            roots.clone(),
            None,
        );
        let options = fm_search::SearchOptions {
            excluded_file_names: structured
                .into_iter()
                .flat_map(|query| &query.scope.excluded_file_names)
                .take(64)
                .filter(|name| name.len() <= 255)
                .map(|name| name.to_lowercase())
                .collect(),
            excluded_directory_names: structured
                .into_iter()
                .flat_map(|query| &query.scope.excluded_directory_names)
                .take(64)
                .filter(|name| name.len() <= 255)
                .map(|name| name.to_lowercase())
                .collect(),
            filename_query: structured
                .and_then(|query| query.name.as_ref())
                .map_or(request.query, |name| name.pattern.clone()),
            filename_mode: structured
                .and_then(|query| query.name.as_ref())
                .map(|name| match name.mode {
                    SearchNameModeDto::Substring => MatchMode::Substring,
                    SearchNameModeDto::Glob => MatchMode::Glob,
                }),
            filename_case_sensitive: structured
                .and_then(|query| query.name.as_ref())
                .is_some_and(|name| name.case_sensitive),
            content_query,
            recurse: structured.map_or(request.recurse, |query| query.scope.recurse),
            show_hidden: structured.map_or(request.show_hidden, |query| query.scope.show_hidden),
            operation_id: Some(operation_id),
            entry_kinds: structured.map_or_else(
                || vec![EntryKind::File],
                |query| {
                    query
                        .entry_kinds
                        .iter()
                        .map(|kind| match kind {
                            SearchEntryKindDto::File => EntryKind::File,
                            SearchEntryKindDto::Directory => EntryKind::Directory,
                            SearchEntryKindDto::Symlink => EntryKind::Symlink,
                        })
                        .collect()
                },
            ),
            mime_types: structured.map_or_else(Vec::new, |query| query.mime_types.clone()),
            min_size_bytes: structured.and_then(|query| query.min_size_bytes),
            max_size_bytes: structured.and_then(|query| query.max_size_bytes),
            modified_after: structured.and_then(|query| query.modified_after),
            modified_before: structured.and_then(|query| query.modified_before),
            // Git status, tags, and arbitrary metadata are represented in the
            // query but explicitly reported as provider limitations for now.
            git_statuses: Vec::new(),
            respect_ignore_files: structured.is_some_and(|query| query.scope.respect_ignore_files),
        };
        let limitations = self
            .search
            .limitations(
                &roots,
                content.is_some(),
                structured.is_some_and(|query| !query.git_statuses.is_empty()),
                structured.is_some_and(|query| !query.tags.is_empty()),
                structured.is_some_and(|query| !query.metadata.is_empty()),
            )
            .into_iter()
            .map(|limitation| SearchProviderLimitationDto {
                provider_id: limitation.provider_id.as_str().to_owned(),
                unevaluated_predicates: limitation
                    .predicates
                    .into_iter()
                    .map(|predicate| match predicate {
                        UnevaluatedPredicate::Content => SearchPredicateKindDto::Content,
                        UnevaluatedPredicate::GitStatus => SearchPredicateKindDto::GitStatus,
                        UnevaluatedPredicate::Tags => SearchPredicateKindDto::Tags,
                        UnevaluatedPredicate::Metadata => SearchPredicateKindDto::Metadata,
                    })
                    .collect(),
            })
            .collect();
        let started = self
            .search
            .start(search_id, roots, options, audience)
            .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
        Ok(StartSearchResponseDto {
            search_id,
            location: started.location.into(),
            limitations,
            execution_mode: match started.execution_mode {
                SearchExecutionModePayload::Indexed => SearchExecutionModeDto::Indexed,
                SearchExecutionModePayload::LiveRecursive => SearchExecutionModeDto::LiveRecursive,
                SearchExecutionModePayload::Mixed => SearchExecutionModeDto::Mixed,
                SearchExecutionModePayload::Semantic => SearchExecutionModeDto::Semantic,
            },
            semantic_results: Vec::new(),
            semantic_coverage: None,
        })
    }

    async fn start_semantic_search(
        &self,
        workspace_id: Uuid,
        query: &fm_transport_dto::SearchQueryDto,
        roots: Vec<Location>,
        semantic_library: Option<&crate::semantic_library::SemanticLibraryService>,
    ) -> Result<StartSearchResponseDto, ApplicationError> {
        let semantic = query.semantic.as_ref().ok_or_else(|| {
            ApplicationError::from(Rejection::new(
                reason::SEMANTIC_PREDICATE_REQUIRED,
                "semantic mode requires a semantic predicate",
            ))
        })?;
        if semantic.query.trim().is_empty() {
            return Err(ApplicationError::from(Rejection::new(
                reason::SEMANTIC_QUERY_EMPTY,
                "semantic query must not be empty",
            )));
        }

        if query.name.is_some() || query.content.is_some() {
            return Err(ApplicationError::from(Rejection::new(
                reason::SEMANTIC_EXCLUSIVE,
                "semantic mode cannot be combined with name or content predicates",
            )));
        }
        let search_id = Uuid::new_v4();
        let results = self
            .semantic
            .query(SemanticQuery {
                scope: SemanticScope::new(
                    TenantId::new(workspace_id.to_string()),
                    LibraryId::new(semantic.library_id.clone()),
                ),
                request_id: SemanticOperationId::new(search_id.to_string()),
                text: semantic.query.clone(),
                concept: None,
                // At most the nearest 50; those far below the best one are dropped further down.
                maximum_results: if semantic.similar_to.is_some() {
                    50
                } else {
                    500
                },
            })
            .await
            .map_err(|error| match error {
                crate::semantic::SemanticError::Unavailable => {
                    ApplicationError::ProviderUnavailable
                }
                _ => ApplicationError::InvalidRequest(error.to_string()),
            })?;
        let mut entries = Vec::new();
        let mut semantic_results = Vec::new();
        let mut coverage = None;
        let (root_pdf_image_policies, gemma_media) = if let Some(library) = semantic_library {
            let status = library
                .status(&crate::semantic_library::SemanticAccessContext::Host)
                .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
            (
                status
                    .roots
                    .into_iter()
                    .map(|root| (root.id, root.pdf_images_enabled, root.pdf_image_page_budget))
                    .collect::<Vec<_>>(),
                status.gemma_media,
            )
        } else {
            (Vec::new(), None)
        };
        fn semantic_source_ids(result: &crate::semantic::SemanticSearchResult) -> Vec<String> {
            serde_json::from_str::<Vec<fm_semantic_worker::semantic_search::SemanticEvidence>>(
                result
                    .metadata
                    .get("semantic.evidence")
                    .map(String::as_str)
                    .unwrap_or("[]"),
            )
            .unwrap_or_default()
            .into_iter()
            .map(|evidence| evidence.source_id)
            .chain(
                result
                    .metadata
                    .get("semantic.additionalSourceIds")
                    .and_then(|value| serde_json::from_str::<Vec<String>>(value).ok())
                    .unwrap_or_default(),
            )
            .collect()
        }
        for mut result in results {
            if let Some(media) = gemma_media {
                let mut evidence: Vec<fm_semantic_worker::semantic_search::SemanticEvidence> =
                    serde_json::from_str(
                        result
                            .metadata
                            .get("semantic.evidence")
                            .map(String::as_str)
                            .unwrap_or("[]"),
                    )
                    .unwrap_or_default();
                evidence.retain(|item| {
                    item.media_type.as_deref().is_none_or(|mime| {
                        !(mime.starts_with("image/") && !media.images
                            || mime.starts_with("audio/") && !media.audio
                            || mime.starts_with("video/") && !media.video)
                    }) && (item.chunk_kind != "pdf_image" || media.images)
                });
                if evidence.is_empty() {
                    continue;
                }
                result.metadata.insert(
                    "semantic.evidence".to_owned(),
                    serde_json::to_string(&evidence)
                        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?,
                );
            }
            if let Some(library) = semantic_library
                && let Some(source_id) = semantic_source_ids(&result).into_iter().next()
                && let Some(occurrence) = library
                    .resolve_occurrence(
                        &crate::semantic_library::SemanticAccessContext::Host,
                        workspace_id.into(),
                        &source_id,
                    )
                    .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?
            {
                if !result.metadata.contains_key("uri") {
                    result.metadata.insert(
                        "provider_id".to_owned(),
                        occurrence.location.provider_id.as_str().to_owned(),
                    );
                    result
                        .metadata
                        .insert("uri".to_owned(), occurrence.location.uri.clone());
                    result
                        .metadata
                        .insert("entry_id".to_owned(), occurrence.entry_id.to_string());
                    result
                        .metadata
                        .insert("available".to_owned(), occurrence.available.to_string());
                }
                if let Some((_, enabled, page_budget)) = root_pdf_image_policies
                    .iter()
                    .find(|(root_id, _, _)| root_id == &occurrence.root_id.to_string())
                {
                    result
                        .metadata
                        .insert("semantic.pdfImagesEnabled".to_owned(), enabled.to_string());
                    if let Some(page_budget) = page_budget {
                        result.metadata.insert(
                            "semantic.pdfImagePageBudget".to_owned(),
                            page_budget.to_string(),
                        );
                    }
                }
            }
            if coverage.is_none() {
                coverage = semantic_coverage(&result);
            }
            if let Some(entry) = semantic_result_entry(&result, query, &roots)
                // The file asked about is not similar to itself.
                && semantic
                    .similar_to
                    .as_ref()
                    .is_none_or(|seed| seed.uri != entry.location.uri)
            {
                if let Some(evidence) =
                    semantic_result_dto(&result, entry.id, entry.location.clone())
                {
                    semantic_results.push(evidence);
                }
                entries.push(entry);
            }
        }
        if semantic.similar_to.is_some() {
            // Judged after the file itself is left out: it would always be the best hit.
            let far = crate::files::similar_files::far_from_best(
                semantic_results
                    .iter()
                    .map(|result| (result.entry_id, result.best_evidence.score)),
            );
            semantic_results.retain(|result| !far.contains(&result.entry_id));
            entries.retain(|entry| !far.contains(&entry.id.into_inner()));
        }
        self.fill_missing_sizes(&mut entries).await;
        let started = self.search.start_materialized(
            search_id,
            entries,
            EventAudience::Workspace(workspace_id.into()),
        );
        Ok(StartSearchResponseDto {
            search_id,
            location: started.location.into(),
            limitations: Vec::new(),
            execution_mode: SearchExecutionModeDto::Semantic,
            semantic_results,
            semantic_coverage: coverage,
        })
    }

    async fn start_concept_search(
        &self,
        workspace_id: Uuid,
        query: &fm_transport_dto::SearchQueryDto,
        roots: Vec<Location>,
        semantic_library: Option<&crate::semantic_library::SemanticLibraryService>,
        vocabulary_store: Option<&crate::semantic_vocabulary::VocabularyStore>,
    ) -> Result<StartSearchResponseDto, ApplicationError> {
        let concept = query.concept.as_ref().ok_or_else(|| {
            ApplicationError::from(Rejection::new(
                reason::CONCEPT_PREDICATE_REQUIRED,
                "concept mode requires a concept predicate",
            ))
        })?;
        let vocabulary = vocabulary_store
            .ok_or(ApplicationError::ProviderUnavailable)?
            .get(&concept.vocabulary_id)
            .map_err(crate::semantic_vocabulary::vocabulary_error)?;
        if !vocabulary.workspace_ids.contains(&workspace_id.to_string())
            && !concept
                .enrolled_root_ids
                .iter()
                .any(|root| vocabulary.root_ids.contains(root))
        {
            return Err(ApplicationError::PermissionDenied);
        }
        let hierarchy = match concept.hierarchy {
            fm_transport_dto::ConceptHierarchyScopeDto::Exact => (false, false),
            fm_transport_dto::ConceptHierarchyScopeDto::Narrower => (false, true),
            fm_transport_dto::ConceptHierarchyScopeDto::Broader => (true, false),
            fm_transport_dto::ConceptHierarchyScopeDto::BroaderAndNarrower => (true, true),
        };
        let concept_uris = vocabulary
            .expanded_concept_uris(&concept.concept_uri, hierarchy.0, hierarchy.1)
            .map_err(crate::semantic_vocabulary::vocabulary_error)?;
        let search_id = Uuid::new_v4();
        let mut results = self
            .semantic
            .query(SemanticQuery {
                scope: SemanticScope::new(
                    TenantId::new(workspace_id.to_string()),
                    LibraryId::new(concept.library_id.clone()),
                ),
                request_id: SemanticOperationId::new(search_id.to_string()),
                text: String::new(),
                concept: Some(crate::semantic::SemanticConceptQuery {
                    vocabulary_id: concept.vocabulary_id.clone(),
                    concept_uris,
                    root_id: concept.enrolled_root_ids.first().cloned(),
                    workspace_id: Some(workspace_id.to_string()),
                    include_unavailable: true,
                    offset: 0,
                }),
                maximum_results: 500,
            })
            .await
            .map_err(|error| match error {
                crate::semantic::SemanticError::Unavailable => {
                    ApplicationError::ProviderUnavailable
                }
                _ => ApplicationError::InvalidRequest(error.to_string()),
            })?;
        let mut entries = Vec::new();
        for result in &mut results {
            if let Some(library) = semantic_library
                && let Some(source_id) = result.metadata.get("semantic.sourceId")
                && let Ok(Some(occurrence)) = library.resolve_occurrence(
                    &crate::semantic_library::SemanticAccessContext::Host,
                    workspace_id.into(),
                    source_id,
                )
            {
                result.metadata.insert(
                    "provider_id".into(),
                    occurrence.location.provider_id.as_str().to_owned(),
                );
                result
                    .metadata
                    .insert("uri".into(), occurrence.location.uri.clone());
                result
                    .metadata
                    .insert("entry_id".into(), occurrence.entry_id.to_string());
            }
            if let Some(entry) = semantic_result_entry(result, query, &roots) {
                entries.push(entry);
            }
        }
        self.fill_missing_sizes(&mut entries).await;
        let started = self.search.start_materialized(
            search_id,
            entries,
            EventAudience::Workspace(workspace_id.into()),
        );
        Ok(StartSearchResponseDto {
            search_id,
            location: started.location.into(),
            limitations: Vec::new(),
            execution_mode: SearchExecutionModeDto::Semantic,
            semantic_results: Vec::new(),
            semantic_coverage: None,
        })
    }

    /// Materialises every entry carrying one of the requested tag colours.
    /// Entries that can no longer be inspected stay listed as unavailable
    /// placeholders instead of failing the whole listing.
    async fn start_tag_search(
        &self,
        workspace_id: Uuid,
        query: &fm_transport_dto::SearchQueryDto,
    ) -> Result<StartSearchResponseDto, ApplicationError> {
        let locations = self.file_tags.locations_with(&query.tags);
        let providers = &self.providers;
        let mut entries: Vec<EntrySummary> =
            stream::iter(locations.into_iter().map(|location| async move {
                let reference = EntryRef {
                    id: EntryId::default(),
                    location: location.clone(),
                };
                let inspected = match providers.resolve(&location) {
                    Ok(provider) => provider
                        .inspect(&reference, CancellationToken::new())
                        .await
                        .ok(),
                    Err(_) => None,
                };
                inspected.unwrap_or_else(|| unavailable_entry(location))
            }))
            .buffered(16)
            .collect()
            .await;
        entries.sort_by_key(|entry| entry.name.to_lowercase());
        let search_id = Uuid::new_v4();
        let started = self.search.start_materialized(
            search_id,
            entries,
            EventAudience::Workspace(workspace_id.into()),
        );
        Ok(StartSearchResponseDto {
            search_id,
            location: started.location.into(),
            limitations: Vec::new(),
            execution_mode: SearchExecutionModeDto::LiveRecursive,
            semantic_results: Vec::new(),
            semantic_coverage: None,
        })
    }

    async fn fill_missing_sizes(&self, entries: &mut [EntrySummary]) {
        let missing: Vec<_> = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.kind == EntryKind::File && entry.size.is_none())
            .map(|(index, entry)| {
                (
                    index,
                    EntryRef {
                        id: entry.id,
                        location: entry.location.clone(),
                    },
                )
            })
            .collect();
        if missing.is_empty() {
            return;
        }
        let total = missing.len();
        let providers = &self.providers;
        let cancellation = CancellationToken::new();
        let mut pending = stream::iter(missing.into_iter().map(|(index, reference)| {
            let cancellation = cancellation.child_token();
            async move {
                let result = match providers.resolve(&reference.location) {
                    Ok(provider) => provider.file_size(&reference, cancellation).await,
                    Err(error) => Err(error),
                };
                (index, result)
            }
        }))
        .buffer_unordered(16);
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut resolved = 0_usize;
        let mut unavailable = 0_usize;
        loop {
            match timeout_at(deadline, pending.next()).await {
                Ok(Some((index, Ok(size)))) => {
                    entries[index].size = Some(size);
                    resolved += 1;
                }
                Ok(Some((_, Err(_)))) => unavailable += 1,
                Ok(None) => break,
                Err(_) => {
                    cancellation.cancel();
                    tracing::warn!(
                        unresolved = total - resolved - unavailable,
                        "semantic result file-size lookup timed out"
                    );
                    break;
                }
            }
        }
        if unavailable > 0 {
            tracing::debug!(
                unavailable,
                "semantic result file sizes unavailable from providers"
            );
        }
    }

    pub(crate) fn cancel_search(&self, search_id: Uuid) -> Result<(), ApplicationError> {
        self.search
            .cancel(search_id)
            .map_err(|_| ApplicationError::NotFound)
    }

    pub(crate) fn start_comparison(
        &self,
        request: StartComparisonRequestDto,
    ) -> Result<StartComparisonResponseDto, ApplicationError> {
        let timestamps = timestamp_rules(
            request.timestamp_tolerance_seconds,
            request.ignore_hour_shift,
        );
        let left: Location = request.left.into();
        let right: Location = request.right.into();
        let comparison_id = Uuid::new_v4();
        let operation_id = OperationId::from(comparison_id);
        let audience = EventAudience::Workspace(request.workspace_id.into());
        self.publish_operation(
            audience.clone(),
            operation_id,
            OperationKindPayload::Compare,
            vec![left.clone()],
            Some(right.clone()),
        );
        let options = fm_comparison::ComparisonOptions {
            criteria: comparison_criteria(request.criteria),
            show_hidden: request.show_hidden,
            operation_id: Some(operation_id),
            timestamps,
            case_insensitive: request.case_insensitive,
        };
        self.comparison
            .start(comparison_id, left, right, options, audience)
            .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
        Ok(StartComparisonResponseDto { comparison_id })
    }

    pub(crate) fn cancel_comparison(&self, comparison_id: Uuid) -> Result<(), ApplicationError> {
        self.comparison
            .cancel(comparison_id)
            .map_err(|_| ApplicationError::NotFound)
    }

    pub(crate) fn comparison_page(
        &self,
        comparison_id: Uuid,
        offset: u64,
        limit: u16,
        differences_only: bool,
    ) -> Result<ComparisonPageDto, ApplicationError> {
        let limit = crate::files::job_registry::clamp_page_limit(limit);
        let page = self
            .comparison_store
            .page(
                comparison_id,
                usize::try_from(offset).unwrap_or(usize::MAX),
                usize::from(limit),
                differences_only,
            )
            .ok_or(ApplicationError::NotFound)?;
        Ok(ComparisonPageDto {
            comparison_id,
            left: page.left_root.into(),
            right: page.right_root.into(),
            criteria: comparison_criteria_dto(page.criteria),
            offset,
            limit,
            total: u64::try_from(page.total).unwrap_or(u64::MAX),
            entries: page.entries.iter().map(comparison_entry_dto).collect(),
            is_complete: page.is_complete,
            warnings_count: page.warnings_count,
        })
    }

    pub(crate) fn generate_sync_plan(
        &self,
        comparison_id: Uuid,
        request: GenerateSyncPlanRequestDto,
    ) -> Result<SyncPlanDto, ApplicationError> {
        let entries = self
            .comparison_store
            .all_entries(comparison_id)
            .ok_or(ApplicationError::NotFound)?;
        let filter = PathFilter::new(&request.include, &request.exclude);
        let items = generate_filtered_sync_plan(&entries, sync_mode(request.mode), &filter);
        Ok(SyncPlanDto {
            comparison_id,
            items: items.iter().map(sync_plan_item_dto).collect(),
        })
    }

    pub(crate) fn apply_sync_plan(
        &self,
        comparison_id: Uuid,
        request: ApplySyncPlanRequestDto,
        operations: &OperationsCoordinator,
    ) -> Result<ApplySyncPlanResponseDto, ApplicationError> {
        let (left_root, right_root) = self
            .comparison_store
            .roots(comparison_id)
            .ok_or(ApplicationError::NotFound)?;
        let policy = request
            .conflict_policy
            .unwrap_or(OperationConflictPolicyDto::Overwrite);
        let mut operation_ids = Vec::with_capacity(request.items.len());
        for item in request.items {
            let start_request = match sync_action(item.action) {
                SyncAction::Skip => continue,
                SyncAction::CopyLeftToRight => {
                    copy_request(&left_root, &right_root, &item.relative_path, policy)?
                }
                SyncAction::CopyRightToLeft => {
                    copy_request(&right_root, &left_root, &item.relative_path, policy)?
                }
                SyncAction::DeleteLeft => delete_request(&left_root, &item.relative_path)?,
                SyncAction::DeleteRight => delete_request(&right_root, &item.relative_path)?,
                SyncAction::MoveRight => rename_request(
                    &right_root,
                    item.move_from
                        .as_deref()
                        .ok_or(ApplicationError::InvalidRequest(
                            "a move needs `moveFrom`".to_owned(),
                        ))?,
                    &item.relative_path,
                    policy,
                )?,
                SyncAction::MoveLeft => rename_request(
                    &left_root,
                    item.move_from
                        .as_deref()
                        .ok_or(ApplicationError::InvalidRequest(
                            "a move needs `moveFrom`".to_owned(),
                        ))?,
                    &item.relative_path,
                    policy,
                )?,
            };
            operation_ids.push(operations.start(start_request, None)?.id);
        }
        Ok(ApplySyncPlanResponseDto { operation_ids })
    }

    fn publish_operation(
        &self,
        audience: EventAudience,
        operation_id: OperationId,
        kind: OperationKindPayload,
        sources: Vec<Location>,
        destination: Option<Location>,
    ) {
        self.events.publish(
            audience,
            BackendEventPayload::OperationCreated {
                operation: OperationPayload {
                    id: operation_id,
                    kind,
                    state: OperationStatePayload::Running,
                    sources: sources
                        .into_iter()
                        .map(|location| EntryRefPayload {
                            id: EntryId::from(operation_id.into_inner()),
                            location: location.into(),
                        })
                        .collect(),
                    destination: destination.map(Into::into),
                    progress: OperationProgressDetails {
                        completed_items: 0,
                        total_items: None,
                        completed_bytes: 0,
                        total_bytes: None,
                        current_entry: None,
                        bytes_per_second: None,
                    },
                    conflict_policy: ConflictPolicyPayload::Ask,
                    created_at: chrono::Utc::now(),
                    started_at: None,
                    completed_at: None,
                    undo: None,
                    undo_of: None,
                    verification: None,
                },
            },
        );
    }
}

fn semantic_result_entry(
    result: &crate::semantic::SemanticSearchResult,
    query: &fm_transport_dto::SearchQueryDto,
    roots: &[Location],
) -> Option<EntrySummary> {
    let provider_id = result.metadata.get("provider_id")?;
    let uri = result.metadata.get("uri")?;
    let location = Location::try_new(ProviderId::new(provider_id), uri.clone()).ok()?;
    if (query
        .semantic
        .as_ref()
        .is_some_and(|semantic| semantic.scope == SemanticSearchScopeDto::CurrentFolder)
        || (query.mode == SearchModeDto::Concept && !roots.is_empty()))
        && !roots.iter().any(|root| location_is_within(&location, root))
    {
        return None;
    }
    let mime_type = result.metadata.get("media_type").cloned();
    if !query.mime_types.is_empty()
        && !mime_type.as_deref().is_some_and(|actual| {
            query
                .mime_types
                .iter()
                .any(|expected| mime_matches(expected, actual))
        })
    {
        return None;
    }
    let modified_at = result
        .metadata
        .get("modified_at")
        .and_then(|value| value.parse().ok())
        .or_else(|| {
            result
                .metadata
                .get("modified_at_ms")
                .and_then(|value| value.parse::<i64>().ok())
                .and_then(chrono::DateTime::from_timestamp_millis)
        });
    if query
        .modified_after
        .is_some_and(|minimum| modified_at.is_none_or(|actual| actual < minimum))
        || query
            .modified_before
            .is_some_and(|maximum| modified_at.is_none_or(|actual| actual > maximum))
    {
        return None;
    }
    let name = result
        .metadata
        .get("name")
        .cloned()
        .or_else(|| location.name().ok())
        .unwrap_or_else(|| result.document_id.as_str().to_owned());
    let extension = result
        .metadata
        .get("extension")
        .filter(|value| !value.is_empty())
        .cloned()
        .or_else(|| {
            location.name().ok().and_then(|name| {
                std::path::Path::new(&name)
                    .extension()?
                    .to_str()
                    .map(str::to_owned)
            })
        });
    Some(EntrySummary {
        id: result
            .metadata
            .get("entry_id")
            .and_then(|value| value.parse().ok())
            .unwrap_or_default(),
        location,
        name,
        kind: EntryKind::File,
        size: result
            .metadata
            .get("size_bytes")
            .and_then(|value| value.parse().ok()),
        modified_at,
        created_at: None,
        hidden: false,
        read_only: false,
        extension,
        mime_type,
        icon_key: None,
        metadata_revision: 0,
        git_status: None,
        availability: None,
        cloud_provider: None,
    })
}

/// Icon key marking a tagged entry whose target no longer resolves.
pub(crate) const UNAVAILABLE_ICON_KEY: &str = "unavailable";

fn unavailable_entry(location: Location) -> EntrySummary {
    let name = location.name().unwrap_or_else(|_| location.uri.clone());
    EntrySummary {
        id: EntryId::default(),
        location,
        name,
        kind: EntryKind::File,
        size: None,
        modified_at: None,
        created_at: None,
        hidden: false,
        read_only: true,
        extension: None,
        mime_type: None,
        icon_key: Some(UNAVAILABLE_ICON_KEY.to_owned()),
        metadata_revision: 0,
        git_status: None,
        availability: None,
        cloud_provider: None,
    }
}

fn location_is_within(candidate: &Location, root: &Location) -> bool {
    if candidate.provider_id != root.provider_id {
        return false;
    }
    let mut current = Some(candidate.clone());
    while let Some(location) = current {
        if location == *root {
            return true;
        }
        current = location.parent().ok().flatten();
    }
    false
}

fn mime_matches(expected: &str, actual: &str) -> bool {
    expected == actual
        || expected.strip_suffix("/*").is_some_and(|prefix| {
            actual.starts_with(prefix) && actual.as_bytes().get(prefix.len()) == Some(&b'/')
        })
}

fn semantic_coverage(
    result: &crate::semantic::SemanticSearchResult,
) -> Option<SemanticSearchCoverageDto> {
    let coverage: fm_semantic_worker::semantic_search::SearchCoverage =
        serde_json::from_str(result.metadata.get("semantic.coverage")?).ok()?;
    Some(SemanticSearchCoverageDto {
        eligible: coverage.eligible,
        indexed: coverage.indexed,
        stale: coverage.stale,
        pending: coverage.pending,
        excluded: coverage.excluded,
        skipped: coverage.skipped,
        failed: coverage.failed,
        unavailable: coverage.unavailable,
        partial: coverage.partial(),
    })
}

fn semantic_result_dto(
    result: &crate::semantic::SemanticSearchResult,
    entry_id: EntryId,
    location: Location,
) -> Option<SemanticSearchResultDto> {
    let evidence: Vec<fm_semantic_worker::semantic_search::SemanticEvidence> =
        serde_json::from_str(result.metadata.get("semantic.evidence")?).ok()?;
    let has_pdf_evidence = evidence
        .iter()
        .any(|item| item.media_type.as_deref() == Some("application/pdf"));
    let mut evidence = evidence.into_iter();
    let best_evidence = semantic_evidence_dto(evidence.next()?)?;
    Some(SemanticSearchResultDto {
        entry_id: entry_id.into_inner(),
        location: location.into(),
        score: result.score as f32,
        pdf_images_enabled: has_pdf_evidence
            && result
                .metadata
                .get("semantic.pdfImagesEnabled")
                .is_some_and(|enabled| enabled == "true"),
        pdf_image_page_budget: result
            .metadata
            .get("semantic.pdfImagePageBudget")
            .and_then(|budget| budget.parse().ok()),
        best_evidence,
        additional_evidence: evidence
            .map(semantic_evidence_dto)
            .collect::<Option<Vec<_>>>()?,
        additional_source_ids: result
            .metadata
            .get("semantic.additionalSourceIds")
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or_default(),
    })
}

fn semantic_evidence_dto(
    evidence: fm_semantic_worker::semantic_search::SemanticEvidence,
) -> Option<SemanticEvidenceDto> {
    Some(SemanticEvidenceDto {
        record_id: evidence.record_id,
        source_id: evidence.source_id,
        score: evidence.score,
        chunk_kind: evidence.chunk_kind,
        media_type: evidence.media_type,
        excerpt: evidence.excerpt,
        provenance_json: serde_json::to_string(&evidence.provenance).ok()?,
        indexed_content_hash: evidence.indexed_content_hash,
        generation: evidence.generation,
        available: !evidence.unavailable,
        stale: evidence.stale,
        generated: evidence.generated,
        source_position: evidence.source_position,
        pdf_image_skipped_pages: evidence.pdf_image_skipped_pages,
    })
}

// --- Conversions (folded from `comparison_mapping`) ---

pub(crate) const fn comparison_criteria(dto: ComparisonCriteriaDto) -> ComparisonCriteria {
    match dto {
        ComparisonCriteriaDto::NameOnly => ComparisonCriteria::NameOnly,
        ComparisonCriteriaDto::SizeAndTimestamp => ComparisonCriteria::SizeAndTimestamp,
        ComparisonCriteriaDto::ContentHash => ComparisonCriteria::ContentHash,
        ComparisonCriteriaDto::Content => ComparisonCriteria::Content,
    }
}

pub(crate) const fn comparison_criteria_dto(criteria: ComparisonCriteria) -> ComparisonCriteriaDto {
    match criteria {
        ComparisonCriteria::NameOnly => ComparisonCriteriaDto::NameOnly,
        ComparisonCriteria::SizeAndTimestamp => ComparisonCriteriaDto::SizeAndTimestamp,
        ComparisonCriteria::ContentHash => ComparisonCriteriaDto::ContentHash,
        ComparisonCriteria::Content => ComparisonCriteriaDto::Content,
    }
}

const fn comparison_status_dto(status: ComparisonStatus) -> ComparisonStatusDto {
    match status {
        ComparisonStatus::OnlyLeft => ComparisonStatusDto::OnlyLeft,
        ComparisonStatus::OnlyRight => ComparisonStatusDto::OnlyRight,
        ComparisonStatus::Newer => ComparisonStatusDto::Newer,
        ComparisonStatus::Older => ComparisonStatusDto::Older,
        ComparisonStatus::DifferentSize => ComparisonStatusDto::DifferentSize,
        ComparisonStatus::Identical => ComparisonStatusDto::Identical,
        ComparisonStatus::TypeMismatch => ComparisonStatusDto::TypeMismatch,
    }
}

fn comparison_entry_side_dto(side: &ComparisonEntrySide) -> ComparisonEntrySideDto {
    ComparisonEntrySideDto {
        kind: side.kind.into(),
        size: side.size,
        modified_at: side.modified_at,
        content_hash: side.content_hash.clone(),
    }
}

pub(crate) fn comparison_entry_dto(entry: &ComparisonEntry) -> ComparisonEntryDto {
    ComparisonEntryDto {
        relative_path: entry.relative_path.clone(),
        left: entry.left.as_ref().map(comparison_entry_side_dto),
        right: entry.right.as_ref().map(comparison_entry_side_dto),
        status: comparison_status_dto(entry.status),
        right_relative_path: entry.right_relative_path.clone(),
    }
}

pub(crate) const fn sync_mode(dto: SyncModeDto) -> SyncMode {
    match dto {
        SyncModeDto::MirrorLeftToRight => SyncMode::MirrorLeftToRight,
        SyncModeDto::MirrorRightToLeft => SyncMode::MirrorRightToLeft,
        SyncModeDto::TwoWayUpdate => SyncMode::TwoWayUpdate,
    }
}

pub(crate) const fn sync_action(dto: SyncActionDto) -> SyncAction {
    match dto {
        SyncActionDto::CopyLeftToRight => SyncAction::CopyLeftToRight,
        SyncActionDto::CopyRightToLeft => SyncAction::CopyRightToLeft,
        SyncActionDto::DeleteLeft => SyncAction::DeleteLeft,
        SyncActionDto::DeleteRight => SyncAction::DeleteRight,
        SyncActionDto::MoveRight => SyncAction::MoveRight,
        SyncActionDto::MoveLeft => SyncAction::MoveLeft,
        SyncActionDto::Skip => SyncAction::Skip,
    }
}

const fn sync_action_dto(action: SyncAction) -> SyncActionDto {
    match action {
        SyncAction::CopyLeftToRight => SyncActionDto::CopyLeftToRight,
        SyncAction::CopyRightToLeft => SyncActionDto::CopyRightToLeft,
        SyncAction::DeleteLeft => SyncActionDto::DeleteLeft,
        SyncAction::DeleteRight => SyncActionDto::DeleteRight,
        SyncAction::MoveRight => SyncActionDto::MoveRight,
        SyncAction::MoveLeft => SyncActionDto::MoveLeft,
        SyncAction::Skip => SyncActionDto::Skip,
    }
}

pub(crate) fn sync_plan_item_dto(item: &SyncPlanItem) -> SyncPlanItemDto {
    SyncPlanItemDto {
        relative_path: item.relative_path.clone(),
        status: comparison_status_dto(item.status),
        action: sync_action_dto(item.action),
        left: item.left.as_ref().map(comparison_entry_side_dto),
        right: item.right.as_ref().map(comparison_entry_side_dto),
        move_from: item.move_from.clone(),
    }
}

/// The modification-time rules a comparison request asks for (task 0514).
fn timestamp_rules(tolerance_seconds: Option<u32>, ignore_hour_shift: bool) -> TimestampRules {
    let default = TimestampRules::default();
    TimestampRules {
        tolerance_seconds: tolerance_seconds.map_or(default.tolerance_seconds, i64::from),
        ignore_hour_shift,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use fm_comparison::{ComparisonEngine, ComparisonResultsStore};
    use fm_domain::{Location, ProviderId};
    use fm_events::{BackendEventPayload, EventBus, SessionId, SubscriptionEvent};
    use fm_search::{SearchEngine, SearchResultsStore};
    use fm_transport_dto::{
        ConceptHierarchyScopeDto, SearchConceptPredicateDto, SearchExecutionModeDto, SearchModeDto,
        SearchQueryDto, SearchScopeDto, SearchSemanticPredicateDto, SemanticSearchScopeDto,
        StartSearchRequestDto,
    };
    use fm_vfs::ProviderRegistry;
    use fm_vfs_local::LocalFileSystemProvider;
    use uuid::Uuid;

    use super::SearchComparisonCoordinator;
    use crate::error::ApplicationError;
    use crate::semantic::{
        DocumentId, DocumentIngestion, FakeSemanticCapability, LibraryId, SemanticCapability,
        SemanticOperationId, SemanticScope, SemanticService, TenantId,
    };

    fn coordinator() -> SearchComparisonCoordinator {
        let providers = ProviderRegistry::new();
        let events = EventBus::default();
        let search_store = Arc::new(SearchResultsStore::new());
        let comparison_store = Arc::new(ComparisonResultsStore::new());
        SearchComparisonCoordinator::new(
            SearchEngine::new(search_store, events.clone(), providers.clone()),
            ComparisonEngine::new(
                Arc::clone(&comparison_store),
                events.clone(),
                providers.clone(),
            ),
            comparison_store,
            events,
            crate::semantic::SemanticService::unavailable(),
            providers,
            Arc::new(crate::files::file_tags::FileTagStore::load(
                std::path::Path::new("/nonexistent-fm-tags"),
            )),
        )
    }

    #[tokio::test]
    async fn semantic_mode_uses_the_existing_paged_virtual_location() {
        let directory = tempfile::tempdir().expect("temporary search root");
        let png = directory.path().join("page_000.png");
        std::fs::write(&png, vec![42_u8; 1_029]).expect("write synthetic PNG bytes");
        let file_location = Location::from_native_path(&png).expect("PNG location");
        let root_location = Location::from_native_path(directory.path()).expect("root location");
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(LocalFileSystemProvider));
        let events = EventBus::default();
        let search_store = Arc::new(SearchResultsStore::new());
        let comparison_store = Arc::new(ComparisonResultsStore::new());
        let capability = Arc::new(FakeSemanticCapability::new());
        let workspace_id = Uuid::new_v4();
        let library_id = "library-1";
        capability
            .ingest(DocumentIngestion {
                scope: SemanticScope::new(
                    TenantId::new(workspace_id.to_string()),
                    LibraryId::new(library_id),
                ),
                operation_id: SemanticOperationId::new("ingest-1"),
                document_id: DocumentId::new("document-1"),
                metadata: BTreeMap::from([
                    ("provider_id".to_owned(), "local".to_owned()),
                    ("uri".to_owned(), file_location.uri.clone()),
                    ("name".to_owned(), "page_000.png".to_owned()),
                    ("media_type".to_owned(), "image/png".to_owned()),
                ]),
                media_type: "image/png".to_owned(),
                pdf_images_consented: false,
                content: b"multilingual semantic retrieval".to_vec(),
            })
            .await
            .expect("ingest fixture");
        let mut subscription = events.subscribe_all_workspaces(SessionId::new("test"), None);
        let coordinator = SearchComparisonCoordinator::new(
            SearchEngine::new(Arc::clone(&search_store), events.clone(), providers.clone()),
            ComparisonEngine::new(
                Arc::clone(&comparison_store),
                events.clone(),
                providers.clone(),
            ),
            comparison_store,
            events,
            SemanticService::new(capability),
            providers,
            Arc::new(crate::files::file_tags::FileTagStore::load(
                std::path::Path::new("/nonexistent-fm-tags"),
            )),
        );
        let response = coordinator
            .start_search(
                StartSearchRequestDto {
                    workspace_id,
                    roots: vec![fm_transport_dto::LocationDto {
                        provider_id: "local".to_owned(),
                        uri: root_location.uri.clone(),
                    }],
                    query: String::new(),
                    content_query: None,
                    content_regex: false,
                    content_case_sensitive: false,
                    content_whole_word: false,
                    recurse: true,
                    show_hidden: false,
                    structured_query: Some(SearchQueryDto {
                        schema_version: 2,
                        mode: SearchModeDto::Semantic,
                        scope: SearchScopeDto {
                            excluded_file_names: Vec::new(),
                            excluded_directory_names: Vec::new(),
                            locations: vec![fm_transport_dto::LocationDto {
                                provider_id: "local".to_owned(),
                                uri: root_location.uri.clone(),
                            }],
                            recurse: true,
                            show_hidden: false,
                            respect_ignore_files: false,
                        },
                        name: None,
                        entry_kinds: Vec::new(),
                        mime_types: vec!["image/png".to_owned()],
                        min_size_bytes: None,
                        max_size_bytes: None,
                        modified_after: None,
                        modified_before: None,
                        content: None,
                        semantic: Some(SearchSemanticPredicateDto {
                            similar_to: None,
                            query: "semantic retrieval".to_owned(),
                            library_id: library_id.to_owned(),
                            scope: SemanticSearchScopeDto::CurrentFolder,
                            enrolled_root_ids: Vec::new(),
                            selected_concept: None,
                        }),
                        concept: None,
                        git_statuses: Vec::new(),
                        tags: Vec::new(),
                        metadata: BTreeMap::new(),
                    }),
                },
                None,
                None,
            )
            .await
            .expect("start semantic search");

        assert_eq!(response.execution_mode, SearchExecutionModeDto::Semantic);
        let (entries, more) = search_store
            .page(response.search_id, 0, 10)
            .expect("registered search");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "page_000.png");
        assert_eq!(entries[0].extension.as_deref(), Some("png"));
        assert_eq!(entries[0].size, Some(1_029));
        assert!(!more);
        let SubscriptionEvent::Event(event) = subscription.recv().await.expect("search batch")
        else {
            panic!("expected a search result event");
        };
        assert!(matches!(
            event.payload,
            BackendEventPayload::SearchResultsBatch {
                search_id,
                ref entries,
                is_complete: true,
                execution_mode: fm_events::SearchExecutionModePayload::Semantic,
                ..
            } if search_id == response.search_id && entries.len() == 1 && entries[0].size == Some(1_029)
        ));
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(30), subscription.recv())
                .await
                .is_err(),
            "one materialized search must emit only one complete batch"
        );
        let mut unavailable = entries;
        unavailable[0].location = Location::new(
            ProviderId::new("sftp"),
            "sftp://unavailable.example/page_000.png",
        );
        unavailable[0].size = None;
        coordinator.fill_missing_sizes(&mut unavailable).await;
        assert_eq!(unavailable[0].size, None);
    }

    #[tokio::test]
    async fn concept_mode_authorizes_attachment_and_expands_hierarchy() {
        let files = tempfile::tempdir().expect("temporary concept root");
        let pdf = files.path().join("ml.pdf");
        std::fs::write(&pdf, vec![42_u8; 2_053]).expect("write synthetic PDF bytes");
        let file_location = Location::from_native_path(&pdf).expect("PDF location");
        let root_location = Location::from_native_path(files.path()).expect("root location");
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(LocalFileSystemProvider));
        let events = EventBus::default();
        let search_store = Arc::new(SearchResultsStore::new());
        let comparison_store = Arc::new(ComparisonResultsStore::new());
        let capability = Arc::new(FakeSemanticCapability::new());
        let workspace_id = Uuid::new_v4();
        capability
            .ingest(DocumentIngestion {
                scope: SemanticScope::new(
                    TenantId::new(workspace_id.to_string()),
                    LibraryId::new("library-1"),
                ),
                operation_id: SemanticOperationId::new("ingest-concept"),
                document_id: DocumentId::new("document-1"),
                metadata: BTreeMap::from([
                    ("provider_id".to_owned(), "local".to_owned()),
                    ("uri".to_owned(), file_location.uri.clone()),
                    ("name".to_owned(), "ml.pdf".to_owned()),
                    (
                        "concept_uri".to_owned(),
                        "https://example.test/concepts/ml".to_owned(),
                    ),
                ]),
                media_type: "application/pdf".to_owned(),
                pdf_images_consented: false,
                content: b"machine learning".to_vec(),
            })
            .await
            .expect("ingest fixture");
        capability
            .ingest(DocumentIngestion {
                scope: SemanticScope::new(
                    TenantId::new(workspace_id.to_string()),
                    LibraryId::new("library-1"),
                ),
                operation_id: SemanticOperationId::new("ingest-other"),
                document_id: DocumentId::new("document-other"),
                metadata: BTreeMap::from([
                    ("provider_id".to_owned(), "local".to_owned()),
                    ("uri".to_owned(), "file:///other/ml.pdf".to_owned()),
                    ("name".to_owned(), "other-ml.pdf".to_owned()),
                    (
                        "concept_uri".to_owned(),
                        "https://example.test/concepts/ml".to_owned(),
                    ),
                ]),
                media_type: "application/pdf".to_owned(),
                pdf_images_consented: false,
                content: b"machine learning".to_vec(),
            })
            .await
            .expect("ingest out-of-scope fixture");
        let coordinator = SearchComparisonCoordinator::new(
            SearchEngine::new(Arc::clone(&search_store), events.clone(), providers.clone()),
            ComparisonEngine::new(
                Arc::clone(&comparison_store),
                events.clone(),
                providers.clone(),
            ),
            comparison_store,
            events,
            SemanticService::new(capability),
            providers,
            Arc::new(crate::files::file_tags::FileTagStore::load(
                std::path::Path::new("/nonexistent-fm-tags"),
            )),
        );
        let directory = tempfile::tempdir().expect("temporary vocabulary store");
        let store = crate::semantic_vocabulary::VocabularyStore::open(
            directory.path().join("vocabularies.json"),
        )
        .expect("open vocabulary store");
        store
            .import(
                r#"{
                  "format":"procyon-skos-1",
                  "id":"topics",
                  "name":"Topics",
                  "concepts":[
                    {"uri":"https://example.test/concepts/ai","prefLabels":{"en":"AI"},
                     "broader":[],"narrower":["https://example.test/concepts/ml"],"related":[]},
                    {"uri":"https://example.test/concepts/ml","prefLabels":{"en":"ML"},
                     "broader":["https://example.test/concepts/ai"],"narrower":[],"related":[]}
                  ]
                }"#,
                None,
            )
            .expect("import vocabulary");
        store
            .update("topics", |vocabulary| {
                vocabulary.attach(Some(workspace_id.to_string()), None)
            })
            .expect("attach vocabulary");
        let query = StartSearchRequestDto {
            workspace_id,
            roots: vec![fm_transport_dto::LocationDto {
                provider_id: "local".to_owned(),
                uri: root_location.uri.clone(),
            }],
            query: String::new(),
            content_query: None,
            content_regex: false,
            content_case_sensitive: false,
            content_whole_word: false,
            recurse: true,
            show_hidden: false,
            structured_query: Some(SearchQueryDto {
                schema_version: 3,
                mode: SearchModeDto::Concept,
                scope: SearchScopeDto {
                    excluded_file_names: Vec::new(),
                    excluded_directory_names: Vec::new(),
                    locations: vec![fm_transport_dto::LocationDto {
                        provider_id: "local".to_owned(),
                        uri: root_location.uri.clone(),
                    }],
                    recurse: true,
                    show_hidden: false,
                    respect_ignore_files: false,
                },
                name: None,
                entry_kinds: Vec::new(),
                mime_types: Vec::new(),
                min_size_bytes: None,
                max_size_bytes: None,
                modified_after: None,
                modified_before: None,
                content: None,
                semantic: None,
                concept: Some(SearchConceptPredicateDto {
                    vocabulary_id: "topics".to_owned(),
                    concept_uri: "https://example.test/concepts/ai".to_owned(),
                    hierarchy: ConceptHierarchyScopeDto::Narrower,
                    library_id: "library-1".to_owned(),
                    enrolled_root_ids: Vec::new(),
                }),
                git_statuses: Vec::new(),
                tags: Vec::new(),
                metadata: BTreeMap::new(),
            }),
        };

        let denied = coordinator
            .start_search(query.clone(), None, None)
            .await
            .expect_err("missing vocabulary store must deny concept navigation");
        assert_eq!(denied, ApplicationError::ProviderUnavailable);

        let response = coordinator
            .start_search(query, None, Some(&store))
            .await
            .expect("navigate concept folder");
        let (entries, more) = search_store
            .page(response.search_id, 0, 10)
            .expect("materialized concept search");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "ml.pdf");
        assert_eq!(entries[0].size, Some(2_053));
        assert!(!more);
    }

    #[test]
    fn comparison_page_reports_an_unknown_comparison() {
        let error = coordinator()
            .comparison_page(uuid::Uuid::new_v4(), 0, 50, false)
            .expect_err("unknown comparisons must not return an empty page");

        assert_eq!(error, ApplicationError::NotFound);
    }

    #[tokio::test]
    async fn start_search_rejects_an_invalid_content_regex_before_starting() {
        let error = coordinator()
            .start_search(
                StartSearchRequestDto {
                    workspace_id: uuid::Uuid::new_v4(),
                    roots: Vec::new(),
                    query: String::new(),
                    content_query: Some("(".to_owned()),
                    content_regex: true,
                    content_case_sensitive: false,
                    content_whole_word: false,
                    recurse: true,
                    show_hidden: true,
                    structured_query: None,
                },
                None,
                None,
            )
            .await
            .expect_err("invalid regex must be rejected");

        assert!(matches!(
            error,
            ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_)
        ));
    }
}
