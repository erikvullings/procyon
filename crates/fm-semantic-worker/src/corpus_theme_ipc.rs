//! Wire model for the corpus-theme RPC.
//!
//! The request and response are serde projections of the worker's own theme
//! types, carried as JSON bytes inside one protobuf envelope. Fitted vectors
//! and centroids never cross this boundary: the response types hold keywords,
//! passages, mixtures and map coordinates only.

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::concept_analysis::{ConceptAnalysis, ConceptAnalysisQuery};
use crate::concept_records::{ConceptRecords, ConceptRecordsQuery};
use crate::concept_vector_sets::{ConceptVectorSet, VectorSetKey};
use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::{
    CorpusThemeConfig, CorpusThemeError, CorpusThemeService, CorpusThemeStatus, CorpusThemes,
    ThemeSources,
};
use crate::pinned_chunk::ChunkEvidence;
use crate::semantic_storage::{
    AnalystDecision, AnalystDecisionAck, ConceptReviewSample, StorageError, VerifiedAnalystText,
};
use crate::theme_gaps::ThemeGap;
use crate::vocabulary_labelling::{
    ConceptLexicalLabel, ConceptVector, LabellingConfig, LabellingOutcome,
};
use crate::vocabulary_themes::{VocabularyConceptNode, VocabularyThemeConfig, VocabularyThemes};

/// One corpus-theme operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "camelCase")]
pub enum ThemeRequest {
    /// Cheap revision and profile facts.
    Status {
        /// Authorized scope.
        scope: CorpusScope,
    },
    /// Cluster the scope.
    Analyze {
        /// Authorized scope.
        scope: CorpusScope,
        /// Analysis configuration.
        config: CorpusThemeConfig,
    },
    /// Sources contributing to one theme of a prior analysis.
    Sources {
        /// Authorized scope.
        scope: CorpusScope,
        /// Theme id, or `None` for the "no theme" bucket.
        theme: Option<u32>,
        /// Fingerprint of the analysis the caller holds.
        fingerprint: String,
        /// Maximum number of sources.
        limit: usize,
    },
    /// Group the scope by the concepts of a user-supplied vocabulary (task 0456).
    Concepts {
        /// Authorized scope.
        scope: CorpusScope,
        /// Vocabulary whose active annotations are read.
        vocabulary_id: String,
        /// The vocabulary's concept hierarchy.
        hierarchy: Vec<VocabularyConceptNode>,
        /// Bounded analysis parameters.
        config: VocabularyThemeConfig,
    },
    /// Label the scope's chunks with a vocabulary's concepts (task 0460).
    LabelConcepts {
        /// Authorized scope.
        scope: CorpusScope,
        /// Vocabulary the labels belong to.
        vocabulary_id: String,
        /// Digest of everything the concept vectors were derived from.
        request_digest: String,
        /// Labelled concept vectors; multiple vectors may belong to one concept URI.
        concepts: Vec<ConceptVector>,
        /// Hidden/exact labels matched lexically and never embedded.
        #[serde(default)]
        lexical_labels: Vec<ConceptLexicalLabel>,
        /// Matching parameters.
        config: LabellingConfig,
    },
    /// Records one analyst decision on an exact vocabulary/concept/chunk identity.
    RecordAnalystDecision {
        /// Authorized scope containing the chunk.
        scope: CorpusScope,
        /// Vocabulary owning the original annotation.
        vocabulary_id: String,
        /// Decision and its exact source identity.
        decision: AnalystDecision,
    },
    /// Reads one bounded page of verified texts for a concept's analyst examples.
    AnalystExamples {
        /// Authorized scope containing the chunks.
        scope: CorpusScope,
        /// Vocabulary owning the decisions.
        vocabulary_id: String,
        /// Original concept whose Confirm/Reject decisions are read.
        concept_uri: String,
        /// Stable page offset.
        offset: usize,
        /// Maximum texts in this page (at most 16).
        limit: usize,
    },
    /// Draws or re-reads a seeded, stratified sample for per-concept precision review.
    ConceptReviewSample {
        /// Authorized scope containing the hits.
        scope: CorpusScope,
        /// Vocabulary owning the original annotations and decisions.
        vocabulary_id: String,
        /// Original concept whose unreviewed own hits are sampled.
        concept_uri: String,
        /// Number requested, bounded by `MAX_REVIEW_SAMPLE`.
        sample_size: usize,
        /// Reproducible seed; `None` generates and returns a new one.
        seed: Option<u64>,
    },
    /// Ranks the themes of a prior analysis by what a vocabulary does not cover.
    Gaps {
        /// Authorized scope.
        scope: CorpusScope,
        /// Vocabulary whose annotations count as covered.
        vocabulary_id: String,
        /// Fingerprint of the analysis the caller holds.
        fingerprint: String,
    },
    /// Asks whether a concept vector set is already stored.
    ConceptVectorsStored {
        /// Authorized scope of the library.
        scope: CorpusScope,
        /// Set asked for.
        key: VectorSetKey,
    },
    /// Uploads one part of a concept vector set.
    StoreConceptVectors {
        /// Authorized scope of the library.
        scope: CorpusScope,
        /// Set being uploaded.
        key: VectorSetKey,
        /// Zero-based part number.
        part: u32,
        /// Number of parts in the set.
        parts: u32,
        /// This part's vectors and labels.
        set: ConceptVectorSet,
    },
    /// Reads one indexed passage with what is known about it.
    ChunkEvidence {
        /// Authorized scope containing the passage.
        scope: CorpusScope,
        /// Passage identity.
        chunk_id: String,
        /// Vocabulary and concept it was annotated with.
        concept: Option<(String, String)>,
    },
    /// Counts concept matches over time, sources and each other.
    ConceptAnalysis {
        /// Authorized scope containing the hits.
        scope: CorpusScope,
        /// Vocabulary owning the annotations.
        vocabulary_id: String,
        /// Its broader/narrower relations.
        hierarchy: Vec<VocabularyConceptNode>,
        /// What to count.
        query: ConceptAnalysisQuery,
    },
    /// Lists a concept's matching records, or opens one.
    ConceptRecords {
        /// Authorized scope containing the hits.
        scope: CorpusScope,
        /// Vocabulary owning the annotations.
        vocabulary_id: String,
        /// Its broader/narrower relations.
        hierarchy: Vec<VocabularyConceptNode>,
        /// Which records to return.
        query: ConceptRecordsQuery,
    },
}

/// Typed outcome of a corpus-theme operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "camelCase")]
pub enum ThemeResponse {
    /// Answer to [`ThemeRequest::Status`].
    Status(CorpusThemeStatus),
    /// Answer to [`ThemeRequest::Analyze`].
    Themes(Box<CorpusThemes>),
    /// Answer to [`ThemeRequest::Sources`].
    Sources(ThemeSources),
    /// Answer to [`ThemeRequest::Concepts`].
    Concepts(Box<VocabularyThemes>),
    /// Answer to [`ThemeRequest::LabelConcepts`].
    Labelled(LabellingOutcome),
    /// Answer to [`ThemeRequest::RecordAnalystDecision`].
    AnalystDecision(AnalystDecisionAck),
    /// Answer to [`ThemeRequest::AnalystExamples`].
    AnalystExamples(Vec<VerifiedAnalystText>),
    /// Answer to [`ThemeRequest::ConceptReviewSample`].
    ConceptReviewSample(ConceptReviewSample),
    /// Answer to [`ThemeRequest::Gaps`].
    Gaps(Vec<ThemeGap>),
    /// Answer to [`ThemeRequest::ConceptVectorsStored`] and a stored part: whether the set is
    /// complete.
    VectorsStored(bool),
    /// Answer to [`ThemeRequest::ChunkEvidence`].
    Evidence(Option<Box<ChunkEvidence>>),
    /// Answer to [`ThemeRequest::ConceptAnalysis`].
    Analysis(Box<ConceptAnalysis>),
    /// Answer to [`ThemeRequest::ConceptRecords`].
    Records(Box<ConceptRecords>),
    /// The operation failed in a way the host maps to a typed rejection.
    Failure(ThemeFailure),
}

/// Serializable mirror of [`CorpusThemeError`] without storage detail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ThemeFailure {
    /// See [`CorpusThemeError::ProfileTooWeak`].
    ProfileTooWeak {
        /// Offending model identity.
        model_id: String,
    },
    /// See [`CorpusThemeError::ProfileMismatch`].
    ProfileMismatch,
    /// See [`CorpusThemeError::EmptyScope`].
    EmptyScope,
    /// See [`CorpusThemeError::InsufficientContent`].
    InsufficientContent {
        /// Chunks found.
        chunks: u64,
    },
    /// See [`CorpusThemeError::InvalidConfiguration`].
    InvalidConfiguration,
    /// See [`CorpusThemeError::InvalidFacetFilter`].
    InvalidFacetFilter,
    /// See [`CorpusThemeError::InvalidEmbeddings`].
    InvalidEmbeddings,
    /// See [`CorpusThemeError::ThemesStale`].
    ThemesStale,
    /// See [`CorpusThemeError::CorruptRun`].
    CorruptRun,
    /// See [`CorpusThemeError::IndexNotBuilt`].
    IndexNotBuilt,
    /// Any other worker-side failure.
    Other,
}

impl ThemeFailure {
    /// Converts a typed failure back for the host's existing mapping.
    #[must_use]
    pub fn into_error(self) -> CorpusThemeError {
        match self {
            Self::ProfileTooWeak { model_id } => CorpusThemeError::ProfileTooWeak { model_id },
            Self::ProfileMismatch => CorpusThemeError::ProfileMismatch,
            Self::EmptyScope => CorpusThemeError::EmptyScope,
            Self::InsufficientContent { chunks } => {
                CorpusThemeError::InsufficientContent { chunks }
            }
            Self::InvalidConfiguration => CorpusThemeError::InvalidConfiguration,
            Self::InvalidFacetFilter => CorpusThemeError::InvalidFacetFilter,
            Self::InvalidEmbeddings => CorpusThemeError::InvalidEmbeddings,
            Self::ThemesStale => CorpusThemeError::ThemesStale,
            Self::CorruptRun => CorpusThemeError::CorruptRun,
            Self::IndexNotBuilt => CorpusThemeError::IndexNotBuilt,
            Self::Other => CorpusThemeError::Remote,
        }
    }
}

/// Wire encoding failure; never carries host content.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ThemeWireError {
    /// The payload is not a valid theme message.
    #[error("corpus theme message is malformed")]
    Malformed,
    /// Even the smallest map does not fit the negotiated message budget.
    #[error("corpus theme response exceeds the {maximum}-byte message budget")]
    ResponseTooLarge {
        /// Deterministic budget.
        maximum: usize,
    },
    /// The typed response could not be assembled within the stream budget.
    #[error("typed corpus theme response was truncated by the stream bound")]
    ResponseTruncated,
    /// The operation was cancelled.
    #[error("corpus theme operation was cancelled")]
    Cancelled,
}

/// Encodes a request.
///
/// # Errors
///
/// Returns [`ThemeWireError::Malformed`] when serialization fails.
pub fn encode_request(request: &ThemeRequest) -> Result<Vec<u8>, ThemeWireError> {
    serde_json::to_vec(request).map_err(|_| ThemeWireError::Malformed)
}

/// Decodes a request.
///
/// # Errors
///
/// Returns [`ThemeWireError::Malformed`] for invalid bytes.
pub fn decode_request(bytes: &[u8]) -> Result<ThemeRequest, ThemeWireError> {
    serde_json::from_slice(bytes).map_err(|_| ThemeWireError::Malformed)
}

/// Decodes a response.
///
/// # Errors
///
/// Returns [`ThemeWireError::Malformed`] for invalid bytes.
pub fn decode_response(bytes: &[u8]) -> Result<ThemeResponse, ThemeWireError> {
    serde_json::from_slice(bytes).map_err(|_| ThemeWireError::Malformed)
}

/// Encodes a response inside `budget` bytes.
///
/// An analysis whose map would exceed the budget is thinned (every second
/// point dropped, `map_sampled` set) until it fits; themes and mixtures are
/// never altered, so the thinned map is still a faithful sample.
///
/// # Errors
///
/// Returns [`ThemeWireError::ResponseTooLarge`] when no thinning fits.
pub fn encode_response_bounded(
    response: ThemeResponse,
    budget: usize,
) -> Result<Vec<u8>, ThemeWireError> {
    let mut response = response;
    loop {
        let bytes = serde_json::to_vec(&response).map_err(|_| ThemeWireError::Malformed)?;
        if bytes.len() <= budget {
            return Ok(bytes);
        }
        match &mut response {
            ThemeResponse::Themes(themes) if !themes.map_points.is_empty() => {
                let kept = themes
                    .map_points
                    .iter()
                    .step_by(2)
                    .cloned()
                    .collect::<Vec<_>>();
                themes.map_points = if themes.map_points.len() == 1 {
                    Vec::new()
                } else {
                    kept
                };
                themes.map_sampled = true;
                themes.response_truncated = true;
                themes.map_points_truncated = true;
            }
            ThemeResponse::Concepts(themes) => {
                // Thin the map first, then drop the longest per-concept lists: sources, then
                // passages.
                if themes.map_points.len() > 2 {
                    let kept = themes
                        .map_points
                        .iter()
                        .step_by(2)
                        .cloned()
                        .collect::<Vec<_>>();
                    themes.map_points = kept;
                    themes.map_sampled = true;
                    themes.response_truncated = true;
                    themes.map_points_truncated = true;
                    continue;
                }
                let sources = themes.concepts.iter().map(|c| c.source_ids.len()).max();
                let passages = themes.concepts.iter().map(|c| c.passages.len()).max();
                if sources.is_some_and(|longest| longest > 0) {
                    themes.response_truncated = true;
                    for concept in &mut themes.concepts {
                        concept.source_ids.truncate(concept.source_ids.len() / 2);
                        concept.sources_truncated = true;
                    }
                } else if passages.is_some_and(|longest| longest > 0) {
                    themes.response_truncated = true;
                    for concept in &mut themes.concepts {
                        concept.passages.truncate(concept.passages.len() / 2);
                    }
                } else {
                    return Err(ThemeWireError::ResponseTooLarge { maximum: budget });
                }
            }
            _ => return Err(ThemeWireError::ResponseTooLarge { maximum: budget }),
        }
    }
}

/// Injectable corpus-theme backend used by the local IPC server.
pub trait WorkerCorpusThemeBackend: Send + Sync {
    /// Whether this backend explicitly supports lexical labels and non-default labelling options.
    /// Custom backends remain unsupported unless they opt in; negotiation must not advertise a
    /// capability their `handle` implementation would silently ignore.
    fn supports_lexical_labelling(&self) -> bool {
        false
    }

    /// Executes one operation; blocking and cancellable.
    ///
    /// # Errors
    ///
    /// Returns the typed worker failure.
    fn handle(
        &self,
        request: ThemeRequest,
        cancellation: &CancellationToken,
    ) -> Result<ThemeResponse, CorpusThemeError>;

    /// Executes one operation while reporting ordered `(done, total)` progress.
    /// Backends without incremental progress retain the original `handle` behavior.
    fn handle_with_progress(
        &self,
        request: ThemeRequest,
        cancellation: &CancellationToken,
        progress: &dyn Fn(u64, u64),
    ) -> Result<ThemeResponse, CorpusThemeError> {
        let _ = progress;
        self.handle(request, cancellation)
    }
}

impl WorkerCorpusThemeBackend for CorpusThemeService {
    fn supports_lexical_labelling(&self) -> bool {
        true
    }

    fn handle(
        &self,
        request: ThemeRequest,
        cancellation: &CancellationToken,
    ) -> Result<ThemeResponse, CorpusThemeError> {
        match request {
            ThemeRequest::Status { scope } => self.status(&scope).map(ThemeResponse::Status),
            ThemeRequest::Analyze { scope, config } => self
                .analyze(&scope, &config, cancellation)
                .map(|themes| ThemeResponse::Themes(Box::new(themes))),
            ThemeRequest::Sources {
                scope,
                theme,
                fingerprint,
                limit,
            } => self
                .theme_sources(&scope, theme, &fingerprint, limit, cancellation)
                .map(ThemeResponse::Sources),
            ThemeRequest::Concepts {
                scope,
                vocabulary_id,
                hierarchy,
                config,
            } => self
                .analyze_vocabulary(&scope, &vocabulary_id, &hierarchy, &config, cancellation)
                .map(|themes| ThemeResponse::Concepts(Box::new(themes))),
            ThemeRequest::LabelConcepts {
                scope,
                vocabulary_id,
                request_digest,
                concepts,
                lexical_labels,
                config,
            } => self
                .label_vocabulary_with_lexical(
                    &scope,
                    &vocabulary_id,
                    &request_digest,
                    &concepts,
                    &lexical_labels,
                    &config,
                    cancellation,
                )
                .map(ThemeResponse::Labelled),
            ThemeRequest::RecordAnalystDecision {
                scope,
                vocabulary_id,
                decision,
            } => self
                .record_analyst_decision(&scope, &vocabulary_id, &decision)
                .map(ThemeResponse::AnalystDecision),
            ThemeRequest::AnalystExamples {
                scope,
                vocabulary_id,
                concept_uri,
                offset,
                limit,
            } => self
                .analyst_examples(&scope, &vocabulary_id, &concept_uri, offset, limit)
                .map(ThemeResponse::AnalystExamples),
            ThemeRequest::ConceptReviewSample {
                scope,
                vocabulary_id,
                concept_uri,
                sample_size,
                seed,
            } => self
                .review_concept_sample(&scope, &vocabulary_id, &concept_uri, sample_size, seed)
                .map(ThemeResponse::ConceptReviewSample),
            ThemeRequest::Gaps {
                scope,
                vocabulary_id,
                fingerprint,
            } => self
                .theme_gaps(&scope, &vocabulary_id, &fingerprint, cancellation)
                .map(ThemeResponse::Gaps),
            ThemeRequest::ConceptVectorsStored { scope, key } => self
                .has_concept_vectors(&scope, &key)
                .map(ThemeResponse::VectorsStored),
            ThemeRequest::StoreConceptVectors {
                scope,
                key,
                part,
                parts,
                set,
            } => self
                .store_concept_vectors(&scope, &key, part, parts, &set)
                .and_then(|()| self.has_concept_vectors(&scope, &key))
                .map(ThemeResponse::VectorsStored),
            ThemeRequest::ChunkEvidence {
                scope,
                chunk_id,
                concept,
            } => self
                .chunk_evidence(
                    &scope,
                    &chunk_id,
                    concept
                        .as_ref()
                        .map(|(vocabulary, concept)| (vocabulary.as_str(), concept.as_str())),
                )
                .map(|evidence| ThemeResponse::Evidence(evidence.map(Box::new))),
            ThemeRequest::ConceptAnalysis {
                scope,
                vocabulary_id,
                hierarchy,
                query,
            } => self
                .concept_analysis(&scope, &vocabulary_id, &hierarchy, &query)
                .map(|analysis| ThemeResponse::Analysis(Box::new(analysis))),
            ThemeRequest::ConceptRecords {
                scope,
                vocabulary_id,
                hierarchy,
                query,
            } => self
                .concept_records(&scope, &vocabulary_id, &hierarchy, &query)
                .map(|records| ThemeResponse::Records(Box::new(records))),
        }
    }

    fn handle_with_progress(
        &self,
        request: ThemeRequest,
        cancellation: &CancellationToken,
        progress: &dyn Fn(u64, u64),
    ) -> Result<ThemeResponse, CorpusThemeError> {
        match request {
            ThemeRequest::LabelConcepts {
                scope,
                vocabulary_id,
                request_digest,
                concepts,
                lexical_labels,
                config,
            } => self
                .label_vocabulary_with_progress_and_lexical(
                    &scope,
                    &vocabulary_id,
                    &request_digest,
                    &concepts,
                    &lexical_labels,
                    &config,
                    cancellation,
                    progress,
                )
                .map(ThemeResponse::Labelled),
            other => self.handle(other, cancellation),
        }
    }
}

/// Maps a worker error to its wire failure; `Cancelled` stays an error.
///
/// # Errors
///
/// Returns [`ThemeWireError::Cancelled`] for cancellation.
pub fn failure_of(error: CorpusThemeError) -> Result<ThemeFailure, ThemeWireError> {
    Ok(match error {
        CorpusThemeError::Cancelled => return Err(ThemeWireError::Cancelled),
        CorpusThemeError::ProfileTooWeak { model_id } => ThemeFailure::ProfileTooWeak { model_id },
        CorpusThemeError::ProfileMismatch => ThemeFailure::ProfileMismatch,
        CorpusThemeError::EmptyScope => ThemeFailure::EmptyScope,
        CorpusThemeError::InsufficientContent { chunks } => {
            ThemeFailure::InsufficientContent { chunks }
        }
        CorpusThemeError::InvalidConfiguration => ThemeFailure::InvalidConfiguration,
        CorpusThemeError::InvalidFacetFilter => ThemeFailure::InvalidFacetFilter,
        CorpusThemeError::InvalidEmbeddings => ThemeFailure::InvalidEmbeddings,
        CorpusThemeError::ThemesStale => ThemeFailure::ThemesStale,
        CorpusThemeError::CorruptRun => ThemeFailure::CorruptRun,
        CorpusThemeError::IndexNotBuilt => ThemeFailure::IndexNotBuilt,
        CorpusThemeError::Storage(crate::semantic_storage::StorageError::InvalidFacetFilter(_)) => {
            ThemeFailure::InvalidFacetFilter
        }
        CorpusThemeError::Storage(
            StorageError::InvalidAnalystDecision
            | StorageError::AnalystDecisionSourceNotFound
            | StorageError::AnalystDecisionContentMismatch
            | StorageError::InvalidReviewSample
            | StorageError::InvalidIdentifier(_),
        ) => ThemeFailure::InvalidConfiguration,
        CorpusThemeError::Storage(error) => {
            eprintln!("Procyon semantic worker: corpus themes storage failure: {error}");
            ThemeFailure::Other
        }
        CorpusThemeError::Remote => ThemeFailure::Other,
    })
}

#[cfg(test)]
mod tests {
    use super::{ThemeFailure, failure_of};
    use crate::corpus_themes::CorpusThemeError;
    use crate::semantic_storage::StorageError;

    #[test]
    fn analyst_decisions_storage_failures_map_to_invalid_configuration() {
        for storage_error in [
            StorageError::InvalidAnalystDecision,
            StorageError::AnalystDecisionSourceNotFound,
            StorageError::AnalystDecisionContentMismatch,
            StorageError::InvalidReviewSample,
            StorageError::InvalidIdentifier("concept_uri"),
        ] {
            assert_eq!(
                failure_of(CorpusThemeError::Storage(storage_error)).unwrap(),
                ThemeFailure::InvalidConfiguration
            );
        }
        assert_eq!(
            failure_of(CorpusThemeError::Storage(StorageError::InvalidLimit)).unwrap(),
            ThemeFailure::Other
        );
    }
}
