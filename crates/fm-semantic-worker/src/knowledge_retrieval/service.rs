use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use fm_semantic_protocol::v1::QueryIntent;
use tokio_util::sync::CancellationToken;

use crate::embedding::EmbeddingError;
use crate::ingestion::{EmbeddingProvider, is_corrupted_pdf_text};
use crate::semantic_search::SemanticCandidateIndex;
use crate::semantic_storage::{CatalogReader, QueryEvidence, SemanticCatalog};

use super::fusion::{
    build_evidence, fill_candidates, fuse_ranked_candidates, scope_owners, semantic_failure_reason,
    trace_entries, trace_queries, validate_request,
};
use super::types::{
    AUTHORIZATION_BATCH_SIZE, FullTextCandidateIndex, FusedCandidate, KnowledgeCapabilities,
    KnowledgeEvidence, KnowledgeRetrieval, KnowledgeRetrievalError, KnowledgeRetrievalRequest,
    KnowledgeRoute, MAX_DUPLICATE_SOURCES, MAX_RETRIEVAL_SCOPES, RankedCandidateList,
    RetrievalTrace, RouteFallbackReason, RouteOutcome,
};

/// Local hybrid retrieval over one catalog, embedding runtime, and indexes.
pub struct KnowledgeRetrievalService {
    pub(crate) catalog: SemanticCatalog,
    pub(crate) embedder: Option<Arc<dyn EmbeddingProvider>>,
    pub(crate) question_embedder: Option<Arc<dyn EmbeddingProvider>>,
    pub(crate) code_embedder: Option<Arc<dyn EmbeddingProvider>>,
    pub(crate) vector_index: Option<Arc<dyn SemanticCandidateIndex>>,
    pub(crate) full_text_index: Option<Arc<dyn FullTextCandidateIndex>>,
}

impl KnowledgeRetrievalService {
    /// Composes the retrieval capability from independently optional parts.
    #[must_use]
    pub fn new(
        catalog: SemanticCatalog,
        embedder: Option<Arc<dyn EmbeddingProvider>>,
        vector_index: Option<Arc<dyn SemanticCandidateIndex>>,
        full_text_index: Option<Arc<dyn FullTextCandidateIndex>>,
    ) -> Self {
        Self {
            catalog,
            embedder,
            question_embedder: None,
            code_embedder: None,
            vector_index,
            full_text_index,
        }
    }

    /// Selects model-specific query prompts without changing the document index.
    #[must_use]
    pub fn with_intent_embedders(
        mut self,
        question: Arc<dyn EmbeddingProvider>,
        code: Arc<dyn EmbeddingProvider>,
    ) -> Self {
        self.question_embedder = Some(question);
        self.code_embedder = Some(code);
        self
    }

    /// Reports full-text and query-embedding availability independently.
    #[must_use]
    pub fn capabilities(&self) -> KnowledgeCapabilities {
        KnowledgeCapabilities {
            full_text: self.full_text_index.is_some(),
            query_embeddings: self.embedder.is_some() && self.vector_index.is_some(),
        }
    }

    /// Retrieves fused, authorized, source-oriented evidence.
    ///
    /// Every exactly-scoped slice contributes candidates, the slices are fused
    /// into one global ranking, and the bounded budgets are spent once over
    /// that ranking, so a multi-slice scope returns what a single unpartitioned
    /// retrieval of the same authorized scope would have returned.
    ///
    /// # Errors
    ///
    /// Returns typed validation, capability, cancellation, embedding, index,
    /// catalog, or provenance failures.
    pub fn retrieve(
        &self,
        mut request: KnowledgeRetrievalRequest,
        cancellation: &CancellationToken,
    ) -> Result<KnowledgeRetrieval, KnowledgeRetrievalError> {
        validate_request(&request)?;
        // Request-level filters apply to every partition; scope-level filters
        // remain available to callers constructing partitions directly.
        for scope in &mut request.scopes {
            let mut combined = request.facet_filters.clone();
            combined.extend(scope.filters.facet_filters.clone());
            scope.filters.facet_filters = combined;
        }
        if cancellation.is_cancelled() {
            return Err(KnowledgeRetrievalError::Cancelled);
        }
        let capabilities = self.capabilities();
        let mut plan = RoutePlan::select(request.route, capabilities)?;
        // One read lease spans candidate authorization and materialization, so
        // a superseded record cannot be reclaimed between the two.
        let reader = self.catalog.begin_read()?;
        let lists = self.execute_routes(&reader, &request, &mut plan, cancellation)?;
        if cancellation.is_cancelled() {
            return Err(KnowledgeRetrievalError::Cancelled);
        }
        let mut fused = fuse_ranked_candidates(&lists, request.policy.rank_constant);
        let evidence = self.materialize(&reader, &mut fused, &lists, &request, cancellation)?;
        let token_count = evidence
            .iter()
            .map(|item| item.token_count)
            .fold(0, usize::saturating_add);
        let route = plan.outcome(request.route);
        let trace = request.policy.include_trace.then(|| RetrievalTrace {
            route,
            capabilities,
            rank_constant: request.policy.rank_constant,
            queries: trace_queries(&request.queries, &lists),
            entries: trace_entries(&evidence, &fused),
        });
        Ok(KnowledgeRetrieval {
            route,
            capabilities,
            evidence,
            token_count,
            coverage: request.coverage,
            trace,
        })
    }

    fn execute_routes(
        &self,
        reader: &CatalogReader,
        request: &KnowledgeRetrievalRequest,
        plan: &mut RoutePlan,
        cancellation: &CancellationToken,
    ) -> Result<Vec<RankedCandidateList>, KnowledgeRetrievalError> {
        let mut semantic = Vec::new();
        if plan.semantic {
            match self.query_semantic(reader, request, cancellation) {
                Ok(lists) => semantic = lists,
                Err(KnowledgeRetrievalError::Cancelled) => {
                    return Err(KnowledgeRetrievalError::Cancelled);
                }
                Err(error) => {
                    if !plan.full_text {
                        return Err(error);
                    }
                    plan.semantic = false;
                    plan.fallback_reason = Some(semantic_failure_reason(&error));
                }
            }
        }
        let mut full_text = Vec::new();
        if plan.full_text {
            match self.query_full_text(reader, request, cancellation) {
                Ok(lists) => full_text = lists,
                Err(KnowledgeRetrievalError::Cancelled) => {
                    return Err(KnowledgeRetrievalError::Cancelled);
                }
                Err(error) => {
                    if !plan.semantic {
                        return Err(error);
                    }
                    plan.full_text = false;
                    plan.fallback_reason = Some(RouteFallbackReason::FullTextQueryFailed);
                    full_text.clear();
                }
            }
        }
        if !plan.semantic {
            semantic.clear();
        }
        let mut lists = Vec::with_capacity(semantic.len() + full_text.len());
        for index in 0..request.queries.len() {
            lists.extend(
                semantic
                    .iter()
                    .chain(full_text.iter())
                    .filter(|list| list.query_index == index)
                    .cloned(),
            );
        }
        Ok(lists)
    }

    pub(crate) fn query_semantic(
        &self,
        reader: &CatalogReader,
        request: &KnowledgeRetrievalRequest,
        cancellation: &CancellationToken,
    ) -> Result<Vec<RankedCandidateList>, KnowledgeRetrievalError> {
        let (Some(search_embedder), Some(index)) = (&self.embedder, &self.vector_index) else {
            return Err(KnowledgeRetrievalError::SemanticUnavailable);
        };
        let embedder = match request.intent {
            QueryIntent::Search => search_embedder,
            QueryIntent::QuestionAnswering => {
                self.question_embedder.as_ref().unwrap_or(search_embedder)
            }
            QueryIntent::CodeRetrieval => self.code_embedder.as_ref().unwrap_or(search_embedder),
        };
        let texts = request
            .queries
            .iter()
            .map(|query| query.text.clone())
            .collect::<Vec<_>>();
        let vectors = match embedder.embed(&texts, cancellation) {
            Ok(vectors) => vectors,
            Err(EmbeddingError::Cancelled) => return Err(KnowledgeRetrievalError::Cancelled),
            Err(error) => return Err(KnowledgeRetrievalError::Embedding(error)),
        };
        if vectors.len() != texts.len() {
            return Err(KnowledgeRetrievalError::MissingQueryVector);
        }
        let mut lists = Vec::with_capacity(vectors.len() * request.scopes.len());
        for (scope_index, scope) in request.scopes.iter().enumerate() {
            for (query_index, vector) in vectors.iter().enumerate() {
                if cancellation.is_cancelled() {
                    return Err(KnowledgeRetrievalError::Cancelled);
                }
                let record_ids = fill_candidates(reader, scope, request.policy, |limit| {
                    index
                        .query(vector, limit, &scope.filters)
                        .map(|candidates| {
                            candidates
                                .into_iter()
                                .map(|candidate| candidate.record_id)
                                .collect()
                        })
                        .map_err(KnowledgeRetrievalError::Index)
                })?;
                lists.push(RankedCandidateList {
                    scope_index,
                    query_index,
                    route: KnowledgeRoute::Semantic,
                    record_ids,
                });
            }
        }
        Ok(lists)
    }

    fn query_full_text(
        &self,
        reader: &CatalogReader,
        request: &KnowledgeRetrievalRequest,
        cancellation: &CancellationToken,
    ) -> Result<Vec<RankedCandidateList>, KnowledgeRetrievalError> {
        let Some(index) = &self.full_text_index else {
            return Err(KnowledgeRetrievalError::FullTextUnavailable);
        };
        let mut lists = Vec::with_capacity(request.queries.len() * request.scopes.len());
        for (scope_index, scope) in request.scopes.iter().enumerate() {
            for (query_index, query) in request.queries.iter().enumerate() {
                if cancellation.is_cancelled() {
                    return Err(KnowledgeRetrievalError::Cancelled);
                }
                let record_ids = fill_candidates(reader, scope, request.policy, |limit| {
                    index
                        .query_full_text(&query.text, limit, &scope.filters)
                        .map_err(KnowledgeRetrievalError::FullTextIndex)
                })?;
                lists.push(RankedCandidateList {
                    scope_index,
                    query_index,
                    route: KnowledgeRoute::FullText,
                    record_ids,
                });
            }
        }
        Ok(lists)
    }

    /// Materializes one globally ranked candidate list into bounded evidence.
    ///
    /// Authorization is resolved per originating scope, because each scope owns
    /// its own filters and exact source set. The result, per-file, token, and
    /// adjacency budgets are then spent exactly once, walking the global
    /// ranking, so no scope can spend another scope's budget.
    pub(crate) fn materialize(
        &self,
        reader: &CatalogReader,
        fused: &mut [FusedCandidate],
        lists: &[RankedCandidateList],
        request: &KnowledgeRetrievalRequest,
        cancellation: &CancellationToken,
    ) -> Result<Vec<KnowledgeEvidence>, KnowledgeRetrievalError> {
        let authorized = self.authorize_candidates(reader, fused, lists, request, cancellation)?;
        for candidate in fused.iter_mut() {
            if let Some((_, item)) = authorized.get(&candidate.record_id)
                && crate::ingestion::is_pdf_navigation(
                    &item.media_type,
                    &item.record_kind,
                    &item.section_path,
                    &item.content,
                )
            {
                candidate.score *= 0.25;
            }
        }
        fused.sort_by(|left, right| {
            right
                .score
                .total_cmp(&left.score)
                .then_with(|| left.record_id.cmp(&right.record_id))
        });
        let mut primaries = Vec::<(usize, QueryEvidence)>::new();
        let mut duplicates = HashMap::<String, BTreeSet<String>>::new();
        let mut logical_chunks = HashMap::<ChunkIdentity, String>::new();
        let mut results_per_file = HashMap::<String, usize>::new();
        let mut token_count = 0usize;
        for candidate in fused {
            if cancellation.is_cancelled() {
                return Err(KnowledgeRetrievalError::Cancelled);
            }
            let Some((scope_index, evidence)) = authorized.get(&candidate.record_id) else {
                continue;
            };
            if evidence.media_type == "application/pdf" && is_corrupted_pdf_text(&evidence.content)
            {
                continue;
            }
            let identity = ChunkIdentity::of(evidence);
            if let Some(existing) = logical_chunks.get(&identity) {
                let duplicates = duplicates.entry(existing.clone()).or_default();
                if duplicates.len() < MAX_DUPLICATE_SOURCES {
                    duplicates.insert(evidence.source_id.clone());
                }
                continue;
            }
            if primaries.len() >= request.policy.result_limit {
                continue;
            }
            let used = results_per_file
                .get(&evidence.document_id)
                .copied()
                .unwrap_or_default();
            if used >= request.policy.maximum_results_per_file {
                continue;
            }
            let Some(next_tokens) = token_count.checked_add(evidence.token_count) else {
                continue;
            };
            if next_tokens > request.policy.context_token_budget {
                continue;
            }
            token_count = next_tokens;
            logical_chunks.insert(identity, evidence.record_id.clone());
            results_per_file.insert(evidence.document_id.clone(), used + 1);
            primaries.push((*scope_index, evidence.clone()));
        }

        let mut evidence = Vec::new();
        for (index, (scope_index, primary)) in primaries.iter().enumerate() {
            if cancellation.is_cancelled() {
                return Err(KnowledgeRetrievalError::Cancelled);
            }
            let scope =
                request
                    .scopes
                    .get(*scope_index)
                    .ok_or(KnowledgeRetrievalError::InvalidScopes {
                        maximum: MAX_RETRIEVAL_SCOPES,
                        actual: request.scopes.len(),
                    })?;
            let final_rank = index + 1;
            let adjacent = if request.policy.adjacent_chunk_radius == 0 || primary.generated {
                Vec::new()
            } else {
                reader.adjacent_source_chunks(
                    primary,
                    request.policy.adjacent_chunk_radius,
                    &scope.filters,
                )?
            };
            if cancellation.is_cancelled() {
                return Err(KnowledgeRetrievalError::Cancelled);
            }
            evidence.push(build_evidence(
                primary.clone(),
                duplicates.get(&primary.record_id),
                false,
                final_rank,
                request,
            )?);
            for context in adjacent {
                if context.record_id == primary.record_id
                    || !scope.source_restriction.permits(&context.source_id)
                    || (request.policy.section_bounded_context
                        && context.section_path != primary.section_path)
                    || (context.media_type == "application/pdf"
                        && is_corrupted_pdf_text(&context.content))
                    || logical_chunks.contains_key(&ChunkIdentity::of(&context))
                {
                    continue;
                }
                let Some(next_tokens) = token_count.checked_add(context.token_count) else {
                    continue;
                };
                if next_tokens > request.policy.context_token_budget {
                    continue;
                }
                token_count = next_tokens;
                logical_chunks.insert(ChunkIdentity::of(&context), context.record_id.clone());
                evidence.push(build_evidence(context, None, true, final_rank, request)?);
            }
        }
        if cancellation.is_cancelled() {
            return Err(KnowledgeRetrievalError::Cancelled);
        }
        Ok(evidence)
    }

    /// Resolves every fused candidate against the scope that produced it.
    ///
    /// A candidate returned by more than one scope is authorized once, by the
    /// lowest scope index, so overlapping scopes cannot produce two evidence
    /// rows for the same record.
    fn authorize_candidates(
        &self,
        reader: &CatalogReader,
        fused: &[FusedCandidate],
        lists: &[RankedCandidateList],
        request: &KnowledgeRetrievalRequest,
        cancellation: &CancellationToken,
    ) -> Result<HashMap<String, (usize, QueryEvidence)>, KnowledgeRetrievalError> {
        let owners = scope_owners(lists);
        let mut authorized = HashMap::<String, (usize, QueryEvidence)>::new();
        for (scope_index, scope) in request.scopes.iter().enumerate() {
            let candidate_ids = fused
                .iter()
                .filter(|candidate| {
                    owners.get(&candidate.record_id) == Some(&scope_index)
                        && !authorized.contains_key(&candidate.record_id)
                })
                .map(|candidate| candidate.record_id.clone())
                .collect::<Vec<_>>();
            for batch in candidate_ids.chunks(AUTHORIZATION_BATCH_SIZE) {
                if cancellation.is_cancelled() {
                    return Err(KnowledgeRetrievalError::Cancelled);
                }
                for evidence in reader.filter_visible_candidates(batch, &scope.filters)? {
                    // The exact authorized source set is applied before any
                    // budget is spent, so an out-of-scope candidate that
                    // outranks an authorized one cannot consume a result slot,
                    // a per-file slot, or the token budget.
                    if !scope.source_restriction.permits(&evidence.source_id) {
                        continue;
                    }
                    authorized.insert(evidence.record_id.clone(), (scope_index, evidence));
                }
            }
        }
        Ok(authorized)
    }
}

#[derive(Debug, Clone, Copy)]
struct RoutePlan {
    semantic: bool,
    full_text: bool,
    fallback_reason: Option<RouteFallbackReason>,
}

impl RoutePlan {
    fn select(
        requested: KnowledgeRoute,
        capabilities: KnowledgeCapabilities,
    ) -> Result<Self, KnowledgeRetrievalError> {
        match requested {
            KnowledgeRoute::Semantic if !capabilities.query_embeddings => {
                Err(KnowledgeRetrievalError::SemanticUnavailable)
            }
            KnowledgeRoute::Semantic => Ok(Self {
                semantic: true,
                full_text: false,
                fallback_reason: None,
            }),
            KnowledgeRoute::FullText if !capabilities.full_text => {
                Err(KnowledgeRetrievalError::FullTextUnavailable)
            }
            KnowledgeRoute::FullText => Ok(Self {
                semantic: false,
                full_text: true,
                fallback_reason: None,
            }),
            KnowledgeRoute::Hybrid => match (capabilities.query_embeddings, capabilities.full_text)
            {
                (false, false) => Err(KnowledgeRetrievalError::RetrievalUnavailable),
                (true, true) => Ok(Self {
                    semantic: true,
                    full_text: true,
                    fallback_reason: None,
                }),
                (false, true) => Ok(Self {
                    semantic: false,
                    full_text: true,
                    fallback_reason: Some(RouteFallbackReason::QueryEmbeddingsUnavailable),
                }),
                (true, false) => Ok(Self {
                    semantic: true,
                    full_text: false,
                    fallback_reason: Some(RouteFallbackReason::FullTextIndexUnavailable),
                }),
            },
        }
    }

    fn outcome(self, requested: KnowledgeRoute) -> RouteOutcome {
        let applied = match (self.semantic, self.full_text) {
            (true, true) => KnowledgeRoute::Hybrid,
            (true, false) => KnowledgeRoute::Semantic,
            _ => KnowledgeRoute::FullText,
        };
        RouteOutcome {
            requested,
            applied,
            fallback_reason: (applied != requested)
                .then_some(self.fallback_reason)
                .flatten(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ChunkIdentity {
    document_id: String,
    record_kind: String,
    generation: u64,
    source_position: u32,
    image_provenance: Option<String>,
}

impl ChunkIdentity {
    fn of(evidence: &QueryEvidence) -> Self {
        Self {
            document_id: evidence.document_id.clone(),
            record_kind: evidence.record_kind.clone(),
            generation: evidence.generation,
            source_position: evidence.source_position,
            image_provenance: (evidence.record_kind == "pdf_image")
                .then(|| evidence.provenance.clone()),
        }
    }
}
