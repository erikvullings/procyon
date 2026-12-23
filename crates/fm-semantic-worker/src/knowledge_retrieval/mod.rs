//! Bounded hybrid knowledge retrieval and source-oriented evidence.
//!
//! Native full-text and dense-vector retrieval are peers. Their independent
//! rankings are fused with deterministic reciprocal-rank fusion; raw BM25 and
//! cosine scores are never added, normalized, or otherwise combined. Ranking
//! precedes per-file diversification, the complete-chunk token budget, and
//! bounded adjacent context expansion, so context can never change a rank.
//!
//! This capability is a search result model. It never contacts an LLM and is
//! independent of answer generation.
//!
//! Fusion is implemented here rather than through Zvec's physical `MultiQuery`
//! batching, so logical planning, ranking, and evidence remain independently
//! testable and identical for every backend and route combination.

mod fusion;
mod service;
mod types;

#[cfg(test)]
pub(crate) mod knowledge_retrieval_tests;
#[cfg(test)]
mod knowledge_retrieval_tests_1;
#[cfg(test)]
mod knowledge_retrieval_tests_2;
#[cfg(test)]
mod knowledge_retrieval_tests_3;

pub use fusion::fuse_ranked_candidates;
pub use service::KnowledgeRetrievalService;
#[cfg(test)]
pub(crate) use types::AUTHORIZATION_BATCH_SIZE;
pub use types::{
    DEFAULT_RANK_CONSTANT, FullTextCandidateIndex, FusedCandidate, KnowledgeCapabilities,
    KnowledgeEvidence, KnowledgeQuery, KnowledgeRetrieval, KnowledgeRetrievalError,
    KnowledgeRetrievalPolicy, KnowledgeRetrievalReason, KnowledgeRetrievalRequest,
    KnowledgeRetrievalScope, KnowledgeRoute, KnowledgeSourceRestriction, MAX_ALLOWED_SOURCES,
    MAX_DUPLICATE_SOURCES, MAX_RETRIEVAL_SCOPES, MAX_SOURCE_QUERIES, RankContribution,
    RankedCandidateList, RetrievalTrace, RouteFallbackReason, RouteOutcome, TracedEvidence,
    TracedQuery,
};
