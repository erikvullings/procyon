use std::collections::{BTreeSet, HashMap};

use fm_semantic_conversion::ChunkProvenance;
use fm_semantic_protocol::v1::QueryIntent;
use serde::{Deserialize, Serialize};

use crate::embedding::EmbeddingError;
use crate::semantic_search::SearchCoverage;
use crate::semantic_storage::{QueryFilters, StorageError};

/// Rank constant used by Procyon's deterministic reciprocal-rank fusion.
pub const DEFAULT_RANK_CONSTANT: u32 = 60;
/// Maximum planned source queries accepted by one retrieval.
pub const MAX_SOURCE_QUERIES: usize = 8;
pub(crate) const MAX_QUERY_BYTES: usize = 8 * 1024;
pub(crate) const MAX_CANDIDATE_LIMIT: usize = 512;
pub(crate) const MAX_RESULT_LIMIT: usize = 200;
pub(crate) const MAX_RESULTS_PER_FILE: usize = 32;
pub(crate) const MAX_CONTEXT_TOKENS: usize = 32_768;
pub(crate) const MAX_ADJACENT_RADIUS: u32 = 4;
pub(crate) const AUTHORIZATION_BATCH_SIZE: usize = 1_024;
/// Maximum exactly-scoped slices accepted by one retrieval.
pub const MAX_RETRIEVAL_SCOPES: usize = 8;
/// Largest candidate page requested while filling a restricted scope's budget.
///
/// Matches the derived index's own top-k ceiling, so an overfetch can never be
/// rejected by the index it is issued against.
pub(crate) const MAX_RESTRICTED_CANDIDATE_PAGE: usize = 1_000;
/// How many times the candidate limit may be overfetched to fill that budget.
pub(crate) const MAX_RESTRICTED_OVERFETCH_FACTOR: usize = 8;
/// Maximum exact authorized source identities accepted by one retrieval.
pub const MAX_ALLOWED_SOURCES: usize = 4_096;
/// Maximum duplicate source identities retained for one evidence row.
pub const MAX_DUPLICATE_SOURCES: usize = 32;

/// Read-only native full-text boundary; the peer of [`SemanticCandidateIndex`].
///
/// Only rank order crosses this boundary. Lexical relevance scores stay inside
/// the index so that no caller can arithmetically combine them with cosine
/// similarity.
pub trait FullTextCandidateIndex: Send + Sync {
    /// Retrieves bounded lexical candidates in descending relevance order.
    ///
    /// # Errors
    ///
    /// Returns a sanitized index failure.
    fn query_full_text(
        &self,
        text: &str,
        limit: usize,
        filters: &QueryFilters,
    ) -> Result<Vec<String>, String>;
}

/// Physical retrieval route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KnowledgeRoute {
    /// Native full-text and dense vectors fused by rank.
    Hybrid,
    /// Native full-text only; requires no query embedding.
    FullText,
    /// Dense vectors only.
    Semantic,
}

/// Why one source query was issued, preserved for every result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KnowledgeRetrievalReason {
    /// The raw subject exactly as the user entered it.
    Subject,
    /// A broad orientation expansion.
    Overview,
    /// A definition expansion.
    Definition,
    /// A procedure or how-to expansion.
    Procedure,
    /// An examples expansion.
    Examples,
    /// A supporting-evidence expansion.
    Evidence,
    /// An arguments expansion.
    Arguments,
    /// A comparison expansion.
    Comparison,
    /// A limitations expansion.
    Limitations,
    /// A references expansion.
    References,
    /// An explicit user-supplied related term.
    Related,
}

/// One planned source query and the reason it exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeQuery {
    /// Query text; never rewritten by this capability.
    pub text: String,
    /// Retrieval reason preserved through fusion into the trace.
    pub reason: KnowledgeRetrievalReason,
}

/// Independently reported retrieval capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeCapabilities {
    /// A native full-text index is present.
    pub full_text: bool,
    /// A compatible embedding runtime and vector index are present.
    pub query_embeddings: bool,
}

/// Sanitized reason an explicitly requested route was not used verbatim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RouteFallbackReason {
    /// No embedding runtime or vector index is configured.
    QueryEmbeddingsUnavailable,
    /// Query embedding failed before retrieval.
    QueryEmbeddingFailed,
    /// The dense route failed during retrieval.
    SemanticQueryFailed,
    /// No native full-text index is available.
    FullTextIndexUnavailable,
    /// The lexical route failed during retrieval.
    FullTextQueryFailed,
}

/// Requested and actually applied routes with an explicit fallback reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteOutcome {
    /// Route the caller asked for.
    pub requested: KnowledgeRoute,
    /// Route actually executed.
    pub applied: KnowledgeRoute,
    /// Present whenever `applied` differs from `requested`.
    pub fallback_reason: Option<RouteFallbackReason>,
}

/// Bounded resource, diversity, and context limits for one retrieval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnowledgeRetrievalPolicy {
    /// Candidates requested per route per source query.
    pub candidate_limit: usize,
    /// Maximum ranked primary results.
    pub result_limit: usize,
    /// Maximum ranked primary results from one file.
    pub maximum_results_per_file: usize,
    /// Maximum complete-chunk tokens across primary and adjacent evidence.
    pub context_token_budget: usize,
    /// Structural chunks expanded on each side of a primary result.
    pub adjacent_chunk_radius: u32,
    /// Restricts adjacent context to the primary result's structural section.
    pub section_bounded_context: bool,
    /// Reciprocal-rank-fusion rank constant.
    pub rank_constant: u32,
    /// Whether a bounded privacy-safe trace is produced.
    pub include_trace: bool,
}

impl KnowledgeRetrievalPolicy {
    /// Returns conservative defaults for interactive knowledge search.
    #[must_use]
    pub const fn default_search() -> Self {
        Self {
            candidate_limit: 64,
            result_limit: 20,
            maximum_results_per_file: 3,
            context_token_budget: 8_192,
            adjacent_chunk_radius: 1,
            section_bounded_context: true,
            rank_constant: DEFAULT_RANK_CONSTANT,
            include_trace: false,
        }
    }

    pub(crate) const fn valid(self) -> bool {
        self.candidate_limit >= 1
            && self.candidate_limit <= MAX_CANDIDATE_LIMIT
            && self.result_limit >= 1
            && self.result_limit <= MAX_RESULT_LIMIT
            && self.maximum_results_per_file >= 1
            && self.maximum_results_per_file <= MAX_RESULTS_PER_FILE
            && self.context_token_budget >= 1
            && self.context_token_budget <= MAX_CONTEXT_TOKENS
            && self.adjacent_chunk_radius <= MAX_ADJACENT_RADIUS
            && self.rank_constant != 0
    }
}

/// Exact host-authorized source identities for one retrieval.
///
/// The host owns consent and enumerates the occurrences a caller may currently
/// see. Applying that set inside the worker — before the result, per-file, and
/// token budgets are spent — keeps a high-ranked out-of-scope candidate from
/// crowding out an authorized one. An empty set means the request filters
/// already describe the authorized scope exactly.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnowledgeSourceRestriction {
    /// Opaque host source identities this retrieval may return.
    pub allowed_source_ids: BTreeSet<String>,
}

impl KnowledgeSourceRestriction {
    /// Whether one opaque source identity may be returned.
    #[must_use]
    pub fn permits(&self, source_id: &str) -> bool {
        self.allowed_source_ids.is_empty() || self.allowed_source_ids.contains(source_id)
    }

    pub(crate) fn bounded(&self) -> bool {
        self.allowed_source_ids.len() <= MAX_ALLOWED_SOURCES
    }
}

/// One bounded knowledge retrieval request.
///
/// A scope that the index filters cannot express exactly is carried as several
/// exactly-scoped slices rather than as one broadened filter. Every slice is
/// retrieved as candidates, all slices are fused into a single global ranking,
/// and the result, per-file, token, and adjacency budgets are then spent once
/// over that ranking — never per slice.
#[derive(Debug, Clone)]
pub struct KnowledgeRetrievalRequest {
    /// Planned source queries; the logical plan is owned by the caller.
    pub queries: Vec<KnowledgeQuery>,
    /// Text prompt role for dense retrieval; full-text queries are unchanged.
    pub intent: QueryIntent,
    /// Requested physical route.
    pub route: KnowledgeRoute,
    /// Exactly-scoped slices retrieved and ranked as one logical scope.
    pub scopes: Vec<KnowledgeRetrievalScope>,
    /// Current host source hashes keyed by opaque source identity.
    pub current_hashes: HashMap<String, String>,
    /// Requested-scope coverage supplied by the authoritative host catalog.
    pub coverage: SearchCoverage,
    /// Bounded retrieval limits applied once across every scope.
    pub policy: KnowledgeRetrievalPolicy,
    /// Typed stored-facet predicates applied before candidate fusion.
    pub facet_filters: Vec<crate::facet_filter::FacetFilter>,
}

/// One exactly-scoped slice of a single authorized retrieval scope.
#[derive(Debug, Clone, Default)]
pub struct KnowledgeRetrievalScope {
    /// Authoritative tenant/library/root/workspace filters.
    pub filters: QueryFilters,
    /// Exact authorized source identities applied while candidates are fetched.
    pub source_restriction: KnowledgeSourceRestriction,
}

/// One ranked candidate list produced by a single scope, route, and query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedCandidateList {
    /// Index of the exactly-scoped slice that produced this list.
    pub scope_index: usize,
    /// Index of the source query that produced this list.
    pub query_index: usize,
    /// Route that produced this list.
    pub route: KnowledgeRoute,
    /// Candidate record identities in descending relevance order.
    pub record_ids: Vec<String>,
}

/// One route/query rank that contributed to a fused candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankContribution {
    /// Index of the contributing source query.
    pub query_index: usize,
    /// Contributing route.
    pub route: KnowledgeRoute,
    /// One-based rank within that route's result list.
    pub rank: usize,
}

/// One deterministically fused candidate before authorization.
#[derive(Debug, Clone, PartialEq)]
pub struct FusedCandidate {
    /// Stable derived record identity.
    pub record_id: String,
    /// Every rank that contributed, in execution order.
    pub contributions: Vec<RankContribution>,
    /// Reciprocal-rank-fusion score; never a mixed raw relevance score.
    pub score: f64,
}

/// One authorized source-oriented evidence row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeEvidence {
    /// Stable derived record identity.
    pub record_id: String,
    /// Source occurrence identity.
    pub occurrence_id: String,
    /// Opaque host source identity.
    pub source_id: String,
    /// Other authorized occurrences carrying this exact chunk.
    pub duplicate_source_ids: Vec<String>,
    /// Content identity shared by every occurrence of the file.
    pub document_id: String,
    /// Owning semantic library.
    pub library_id: String,
    /// `chunk`, `summary`, or a future versioned kind.
    pub chunk_kind: String,
    /// Bounded display excerpt.
    pub excerpt: String,
    /// Complete structurally bounded chunk content.
    pub content: String,
    /// Token count charged against the context budget.
    pub token_count: usize,
    /// Structural heading hierarchy included in the embedding input.
    pub section_path: Vec<String>,
    /// Strongest real converter provenance.
    pub provenance: ChunkProvenance,
    /// Indexed IANA media type.
    pub media_type: Option<String>,
    /// Indexed source modification time.
    pub modified_at_ms: Option<i64>,
    /// Published source hash.
    pub indexed_content_hash: String,
    /// Published generation.
    pub generation: u64,
    /// PDF pages omitted by the configured page-image budget.
    #[serde(default)]
    pub pdf_image_skipped_pages: Option<u32>,
    /// Document order.
    pub source_position: u32,
    /// Generated rather than extracted evidence.
    pub generated: bool,
    /// Source is currently unavailable.
    pub unavailable: bool,
    /// Current known bytes differ from the indexed generation.
    pub stale: bool,
    /// Added after ranking as adjacent structural context.
    pub adjacent: bool,
    /// One-based final rank; adjacent rows inherit their primary's rank.
    pub final_rank: usize,
}

/// One traced source query.
///
/// Candidate counts describe the candidates this retrieval actually ranked,
/// summed over every scope. For a scope described by an exact source set they
/// are therefore already authorized counts, never the index's pre-authorization
/// top-k.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TracedQuery {
    /// Query text supplied by the caller.
    pub text: String,
    /// Reason the query was planned.
    pub reason: KnowledgeRetrievalReason,
    /// Dense candidates ranked for this query.
    pub semantic_candidates: usize,
    /// Lexical candidates ranked for this query.
    pub full_text_candidates: usize,
}

/// One traced evidence row. Content, excerpts, headings, and filesystem paths
/// are deliberately absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TracedEvidence {
    /// Stable derived record identity.
    pub record_id: String,
    /// Source occurrence identity.
    pub occurrence_id: String,
    /// Opaque host source identity.
    pub source_id: String,
    /// Content identity of the file.
    pub document_id: String,
    /// Ranks that produced this row.
    pub contributions: Vec<RankContribution>,
    /// Reciprocal-rank-fusion score.
    pub fused_score: f64,
    /// One-based final rank.
    pub final_rank: usize,
    /// Structural provenance inside the source.
    pub provenance: ChunkProvenance,
    /// Added after ranking as adjacent context.
    pub adjacent: bool,
    /// Generated rather than extracted evidence.
    pub generated: bool,
    /// Source is currently unavailable.
    pub unavailable: bool,
    /// Current known bytes differ from the indexed generation.
    pub stale: bool,
}

/// Bounded privacy-safe explanation of one retrieval.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetrievalTrace {
    /// Requested/applied routes and any fallback reason.
    pub route: RouteOutcome,
    /// Capabilities observed when the route was selected.
    pub capabilities: KnowledgeCapabilities,
    /// Rank constant used by fusion.
    pub rank_constant: u32,
    /// Source queries in execution order.
    pub queries: Vec<TracedQuery>,
    /// Final evidence rows in emitted order.
    pub entries: Vec<TracedEvidence>,
}

/// Deterministic bounded retrieval output.
#[derive(Debug, Clone, PartialEq)]
pub struct KnowledgeRetrieval {
    /// Requested/applied routes and any explicit fallback.
    pub route: RouteOutcome,
    /// Capabilities observed for this retrieval.
    pub capabilities: KnowledgeCapabilities,
    /// Ranked primary evidence with post-rank adjacent context.
    pub evidence: Vec<KnowledgeEvidence>,
    /// Complete-chunk tokens retained.
    pub token_count: usize,
    /// Honest requested-scope coverage.
    pub coverage: SearchCoverage,
    /// Optional bounded trace.
    pub trace: Option<RetrievalTrace>,
}

/// Typed knowledge retrieval failure.
#[derive(Debug, thiserror::Error)]
pub enum KnowledgeRetrievalError {
    /// No query, a blank query, or an oversized query was supplied.
    #[error("knowledge query must be non-empty and bounded")]
    EmptyQuery,
    /// More source queries than the bounded planner contract allows.
    #[error("{actual} source queries exceed the maximum of {maximum}")]
    TooManyQueries {
        /// Configured maximum.
        maximum: usize,
        /// Submitted count.
        actual: usize,
    },
    /// One or more bounded limits are invalid.
    #[error("knowledge retrieval policy is invalid")]
    InvalidPolicy,
    /// The exact authorized source set exceeded its bounded contract.
    #[error("{actual} authorized source identities exceed the maximum of {maximum}")]
    UnboundedSourceRestriction {
        /// Configured maximum.
        maximum: usize,
        /// Submitted count.
        actual: usize,
    },
    /// No scope, or more exactly-scoped slices than the contract allows.
    #[error("{actual} retrieval scopes exceed the maximum of {maximum}")]
    InvalidScopes {
        /// Configured maximum.
        maximum: usize,
        /// Submitted count.
        actual: usize,
    },
    /// The retrieval was cancelled.
    #[error("knowledge retrieval was cancelled")]
    Cancelled,
    /// A dense route was requested without a usable embedding capability.
    #[error("semantic retrieval is unavailable")]
    SemanticUnavailable,
    /// A lexical route was requested without a native full-text index.
    #[error("full-text retrieval is unavailable")]
    FullTextUnavailable,
    /// Neither route is available.
    #[error("no knowledge retrieval route is available")]
    RetrievalUnavailable,
    /// Local query embedding failed.
    #[error(transparent)]
    Embedding(#[from] EmbeddingError),
    /// The embedding backend omitted a query vector.
    #[error("knowledge query embedding is missing")]
    MissingQueryVector,
    /// Dense candidate retrieval failed.
    #[error("semantic candidate retrieval failed: {0}")]
    Index(String),
    /// Lexical candidate retrieval failed.
    #[error("full-text candidate retrieval failed: {0}")]
    FullTextIndex(String),
    /// Authoritative catalog reauthorization failed.
    #[error(transparent)]
    Storage(#[from] StorageError),
    /// Persisted evidence provenance was malformed.
    #[error("knowledge evidence provenance is invalid")]
    InvalidProvenance,
    /// A structured facet predicate is malformed or exceeds its bounds.
    #[error("knowledge facet filters are invalid")]
    InvalidFacetFilter,
}
