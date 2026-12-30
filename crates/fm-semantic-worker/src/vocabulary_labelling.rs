//! Labels indexed chunks with the concepts of a user-supplied SKOS vocabulary (task 0460).
//!
//! The host embeds each concept label, definition, and example separately with the library's own
//! model and sends one vector per text, grouped by concept URI; the worker compares them with the
//! stored chunk vectors it already holds. Nothing is re-embedded and no passage text leaves the worker.
//! The result is one complete annotation generation per vocabulary, published atomically, which
//! the theme analysis of [`crate::vocabulary_themes`] then counts.
//!
//! # Scoring
//!
//! A chunk's score for a concept is the maximum cosine over its positive vectors, not the cosine
//! with an averaged concept vector. Cosine similarities of short labels to passages are not
//! comparable between models or concepts: some concepts sit at 0.6 against everything. A concept
//! therefore matches a chunk when that maximum score is clearly above the concept's *own
//! background*, measured as the median and the median absolute deviation of those maximum scores
//! over a bounded sample of the scope. Median and MAD, not mean and standard deviation, so a
//! concept that a quarter of the corpus is about does not lift its own threshold out of reach.
//! Negative examples do not alter that positive background score; during matching, a strictly
//! closer negative example vetoes the concept for that chunk. Each chunk keeps at most a few
//! concepts, the ones furthest above their thresholds.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::concept_vector_sets::VectorSetKey;
use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::{CorpusThemeError, CorpusThemeService};
use crate::semantic_storage::chunk_hash;
use crate::semantic_storage::labelling_memo::{LabellingRecord, LabellingUpdate};
use crate::semantic_storage::{
    CatalogReader, ConceptAnnotation, ConceptAnnotationGeneration, ConceptEvidenceKind,
};

mod lexical;
use lexical::{LexicalHit, LexicalMatcher};

/// Most distinct concepts one labelling may use. Bounds the per-chunk work.
pub const MAX_LABEL_CONCEPTS: usize = 5_000;
/// Most concept vectors one labelling request may carry, across all concepts.
/// This is separate from the distinct-concept bound because one URI may have many texts.
pub const MAX_LABEL_VECTORS: usize = 40_000;
/// Most vectors one concept may carry. Bounds grouping and the work for one concept.
pub const MAX_LABEL_VECTORS_PER_CONCEPT: usize = 64;
/// Most dimensions of a concept or chunk vector.
pub const MAX_VECTOR_DIMENSIONS: usize = 4_096;
/// Longest concept source text retained for embedding provenance and annotation evidence.
/// This is the same bound enforced when annotations are staged in the catalog.
pub const MAX_CONCEPT_TEXT_BYTES: usize = 32 * 1024;
/// Longest hidden or exact-alt label accepted by the lexical matcher.
/// Import and worker validation deliberately share this bound.
pub const MAX_LEXICAL_LABEL_BYTES: usize = 256;
/// Chunks sampled to measure each concept's background.
const BACKGROUND_SAMPLE: u64 = 20_000;
/// MAD to standard-deviation factor for normally distributed scores.
const MAD_SCALE: f32 = 1.4826;
/// Floor on the background spread, so a concept that scores identically everywhere does not
/// match on rounding noise.
const MIN_SPREAD: f32 = 1e-3;
/// How often the scan polls for cancellation.
const CANCELLATION_STRIDE: u64 = 1_024;

/// The source of one concept embedding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum ConceptVectorKind {
    /// Preferred label; also the legacy default for requests without a kind.
    #[default]
    PrefLabel = 1,
    /// Alternative label.
    AltLabel = 2,
    /// Concept definition.
    Definition = 3,
    /// Example passage and positive evidence for its concept.
    Example = 4,
    /// Example passage that explicitly does not belong to its concept.
    NegativeExample = 5,
}

impl ConceptVectorKind {
    fn is_positive(self) -> bool {
        matches!(
            self,
            Self::PrefLabel | Self::AltLabel | Self::Definition | Self::Example
        )
    }
}

/// One labelled text and its embedding for a concept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConceptVector {
    /// Concept identity as stored on annotations.
    pub uri: String,
    /// Which kind of concept text this vector represents.
    #[serde(default)]
    pub kind: ConceptVectorKind,
    /// Source text, retained for provenance and later evidence reporting.
    #[serde(default)]
    pub text: String,
    /// Embedding of this text; every vector in a request must match the chunks' dimensions.
    pub vector: Vec<f32>,
}

/// One hidden or explicitly exact label matched without embedding it as a vector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptLexicalLabel {
    /// Concept identity as stored on annotations.
    pub uri: String,
    /// Label text to match at symbol-aware word boundaries.
    pub text: String,
}

/// Bounded labelling parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
pub struct LabellingConfig {
    /// A chunk matches when its score exceeds the concept's background median by this many
    /// scaled MADs.
    #[serde(alias = "spreadFactor")]
    pub spread_factor: f32,
    /// Lowest raw cosine that can match, whatever the background.
    #[serde(alias = "minScore")]
    pub min_score: f32,
    /// Most concepts one chunk keeps, strongest first.
    #[serde(alias = "maxConceptsPerChunk")]
    pub max_concepts_per_chunk: usize,
    /// Legacy fuzzy-distance setting retained for wire compatibility. Lexical matching is now
    /// exact/accent-folded only; this value is validated but never used for scoring.
    #[serde(alias = "lexicalFuzzyDistance")]
    pub lexical_fuzzy_distance: u8,
}

impl Default for LabellingConfig {
    fn default() -> Self {
        Self {
            spread_factor: 6.0,
            min_score: 0.2,
            max_concepts_per_chunk: 3,
            lexical_fuzzy_distance: 0,
        }
    }
}

/// Whether text becomes empty after Unicode accent and whitespace normalization.
///
/// The authoritative SKOS importer uses this same rule so hosts cannot accept labels that the
/// worker would reject before scanning.
pub fn normalized_text_is_empty(value: &str) -> bool {
    lexical::normalized_text_is_empty(value)
}

impl LabellingConfig {
    /// Whether the options-aware labelling protocol is required. The legacy fuzzy field is
    /// deliberately excluded because it no longer affects matching or negotiation.
    pub fn requires_options(&self) -> bool {
        let default = Self::default();
        self.spread_factor != default.spread_factor
            || self.min_score != default.min_score
            || self.max_concepts_per_chunk != default.max_concepts_per_chunk
    }

    /// Validates the bounded matching parameters before they are persisted or executed.
    pub fn validate(&self) -> Result<(), CorpusThemeError> {
        if !self.spread_factor.is_finite()
            || !(0.0..=100.0).contains(&self.spread_factor)
            || !(0.0..=1.0).contains(&self.min_score)
            || self.max_concepts_per_chunk == 0
            || self.max_concepts_per_chunk > 32
            || self.lexical_fuzzy_distance > 2
        {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        Ok(())
    }
}

/// What one labelling request did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabellingOutcome {
    /// Published annotation generation.
    pub generation: u64,
    /// Chunk texts compared with the concepts now; the rest were remembered.
    #[serde(default)]
    pub labelled: u64,
    /// Whether the existing labelling already matched this request, so nothing was recomputed.
    pub unchanged: bool,
    /// Eligible chunks compared.
    pub chunks: u64,
    /// Annotations published.
    pub annotations: u64,
    /// Distinct concepts that matched at least one chunk.
    pub matched_concepts: u32,
}

/// Share of the last full pass's texts that may be added before thresholds are measured again.
const FULL_PASS_GROWTH_DIVISOR: u64 = 4;

/// Matches by content hash, with an empty record identity.
type TextMatches = HashMap<String, Vec<ConceptAnnotation>>;

/// What one scan of the scope produced.
struct Matched {
    /// Annotations of every chunk in the scope.
    annotations: Vec<ConceptAnnotation>,
    /// Texts compared now rather than remembered.
    fresh: TextMatches,
    /// Records the scan covered.
    records: HashSet<String>,
    chunks: u64,
}

/// One concept text vector scaled to unit length.
struct UnitVector {
    kind: ConceptVectorKind,
    text: String,
    vector: Vec<f32>,
}

/// All positive and negative vectors belonging to one concept, scaled to unit length.
struct Unit {
    uri: String,
    vectors: Vec<UnitVector>,
}

/// Validates one embedding and returns its unit-length representation. Empty, oversized,
/// non-finite, and zero-norm vectors are rejected before any normalized values are allocated.
pub fn unit_vector(vector: &[f32]) -> Option<Vec<f32>> {
    let norm = vector_norm(vector)?;
    Some(vector.iter().map(|value| value / norm).collect())
}

fn vector_norm(vector: &[f32]) -> Option<f32> {
    if vector.is_empty()
        || vector.len() > MAX_VECTOR_DIMENSIONS
        || vector.iter().any(|value| !value.is_finite())
    {
        return None;
    }
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    (norm.is_finite() && norm > 0.0).then_some(norm)
}

struct VectorEvidence {
    score: f32,
    best_label_text: String,
}

struct ConceptVectorEvidence {
    evidence: Option<VectorEvidence>,
    vetoed: bool,
}

struct MatchCandidate {
    rank: f32,
    score: f32,
    position: usize,
    evidence_kind: ConceptEvidenceKind,
    best_label_text: String,
    threshold: f32,
}

impl CorpusThemeService {
    /// Labels the authorized scope's chunks with the concepts of one vocabulary and publishes the
    /// result as the vocabulary's next annotation generation.
    ///
    /// Facet filters are validated but never restrict labelling: an annotation generation must
    /// remain complete so a filtered vocabulary analysis cannot erase labels outside its scope.
    /// Filtered analysis applies its facets after labelling instead.
    ///
    /// `request_digest` identifies the host-derived concept inputs and non-threshold configuration.
    /// The separate matching identity also covers lexical labels and the full configuration,
    /// including `spread_factor`; a generation is reused only when both identities and the visible
    /// documents are unchanged.
    ///
    /// # Errors
    ///
    /// Returns configuration, empty-scope, embedding, cancellation and storage failures.
    pub fn label_vocabulary(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        request_digest: &str,
        concepts: &[ConceptVector],
        config: &LabellingConfig,
        cancellation: &CancellationToken,
    ) -> Result<LabellingOutcome, CorpusThemeError> {
        self.label_vocabulary_with_progress_and_lexical(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            &[],
            config,
            cancellation,
            &|_, _| {},
        )
    }

    /// Labels a vocabulary while reporting ordered chunk progress. The existing
    /// `label_vocabulary` API remains the no-progress compatibility wrapper.
    ///
    /// # Errors
    ///
    /// Returns the same typed failures as [`Self::label_vocabulary`].
    #[expect(
        clippy::too_many_arguments,
        reason = "the existing labelling inputs plus the progress callback are one operation"
    )]
    pub fn label_vocabulary_with_progress(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        request_digest: &str,
        concepts: &[ConceptVector],
        config: &LabellingConfig,
        cancellation: &CancellationToken,
        progress: &dyn Fn(u64, u64),
    ) -> Result<LabellingOutcome, CorpusThemeError> {
        self.label_vocabulary_with_progress_and_lexical(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            &[],
            config,
            cancellation,
            progress,
        )
    }

    /// Labels with additional hidden or explicitly exact lexical labels.
    #[expect(
        clippy::too_many_arguments,
        reason = "the vector, lexical, and matching inputs belong to one labelling request"
    )]
    pub fn label_vocabulary_with_lexical(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        request_digest: &str,
        concepts: &[ConceptVector],
        lexical_labels: &[ConceptLexicalLabel],
        config: &LabellingConfig,
        cancellation: &CancellationToken,
    ) -> Result<LabellingOutcome, CorpusThemeError> {
        self.label_vocabulary_with_progress_and_lexical(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            lexical_labels,
            config,
            cancellation,
            &|_, _| {},
        )
    }

    /// Labels with lexical labels and ordered chunk progress.
    #[expect(
        clippy::too_many_arguments,
        reason = "the complete labelling request and its progress callback are one operation"
    )]
    pub fn label_vocabulary_with_progress_and_lexical(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        request_digest: &str,
        concepts: &[ConceptVector],
        lexical_labels: &[ConceptLexicalLabel],
        config: &LabellingConfig,
        cancellation: &CancellationToken,
        progress: &dyn Fn(u64, u64),
    ) -> Result<LabellingOutcome, CorpusThemeError> {
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }
        config.validate()?;
        scope.validate()?;
        // A request without any concept text refers to the set uploaded under its digest.
        let stored;
        let (concepts, lexical_labels) = if concepts.is_empty() && lexical_labels.is_empty() {
            stored = self.stored_concept_vectors(
                scope,
                &VectorSetKey {
                    vocabulary_id: vocabulary_id.to_owned(),
                    digest: request_digest.to_owned(),
                },
            )?;
            (&stored.concepts[..], &stored.lexical_labels[..])
        } else {
            (concepts, lexical_labels)
        };
        // This check deliberately precedes matcher/vector allocation and the authorized scan.
        validate_request_counts(concepts, lexical_labels)?;
        let matcher = LexicalMatcher::new(lexical_labels, config)?;
        let units = normalise_request(concepts, lexical_labels)?;
        let scope = CorpusScope {
            facet_filters: Vec::new(),
            ..scope.clone()
        };
        let scope = &scope;
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }
        let reader = self.catalog.begin_read()?;
        let documents = reader.corpus_documents_snapshot(scope, || cancellation.is_cancelled())?;
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }
        if documents.is_empty() {
            return Err(CorpusThemeError::EmptyScope);
        }
        let chunk_total = documents
            .iter()
            .map(|document| u64::from(document.chunk_count))
            .sum::<u64>();
        progress(0, chunk_total);
        let request_matching = matching_digest(lexical_labels, config)?;
        let revision = documents_revision(&documents);
        let scope_key = scope.scope_key();
        let (tenant, library) = (&scope.tenant_id, &scope.library_id);
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }
        let active = self
            .catalog
            .active_concept_generations(tenant, library)?
            .into_iter()
            .find(|(vocabulary, _)| vocabulary == vocabulary_id);
        // Remembered matches are only usable for the same concepts and configuration.
        let memo = self
            .catalog
            .labelling_record(tenant, library, vocabulary_id)?
            .filter(|memo| {
                active.is_some()
                    && memo.request_digest == request_digest
                    && memo.matching_digest == request_matching
                    && units
                        .iter()
                        .all(|unit| memo.thresholds.contains_key(&unit.uri))
            });
        if let (Some((_, generation)), Some(_)) = (&active, &memo)
            && self
                .catalog
                .labelled_scope_revision(tenant, library, vocabulary_id, &scope_key)?
                .as_ref()
                == Some(&revision)
        {
            progress(chunk_total, chunk_total);
            if cancellation.is_cancelled() {
                return Err(CorpusThemeError::Cancelled);
            }
            return Ok(LabellingOutcome {
                generation: *generation,
                labelled: 0,
                unchanged: true,
                chunks: chunk_total,
                annotations: 0,
                matched_concepts: 0,
            });
        }

        let mut known = match &memo {
            Some(_) => self
                .catalog
                .labelled_texts(tenant, library, vocabulary_id)?,
            None => TextMatches::new(),
        };
        // Thresholds describe the corpus they were measured on; measure again once it has grown.
        let grown = match &memo {
            Some(memo) => {
                let added = memo.added_texts
                    + self.count_new_texts(&reader, scope, &known, cancellation)?;
                added > memo.full_pass_texts / FULL_PASS_GROWTH_DIVISOR
            }
            None => false,
        };
        let full = memo.is_none() || grown;
        // New thresholds or concepts invalidate every label, so a full pass covers all that was
        // labelled before, not only the scope asked for now.
        let mut pass_scope = scope.clone();
        let mut pass_chunks = chunk_total;
        if full {
            known.clear();
            let mut sources = self
                .catalog
                .labelled_sources(tenant, library, vocabulary_id)?;
            sources.extend(scope.source_ids.iter().cloned());
            pass_scope.source_ids = sources.into_iter().collect();
            if pass_scope.scope_key() != scope_key {
                pass_chunks = reader
                    .corpus_documents_snapshot(&pass_scope, || cancellation.is_cancelled())?
                    .iter()
                    .map(|document| u64::from(document.chunk_count))
                    .sum();
                progress(0, pass_chunks);
            }
        }
        let thresholds = match &memo {
            Some(memo) if !full => units
                .iter()
                .map(|unit| memo.thresholds[&unit.uri])
                .collect(),
            _ => self.background_thresholds(
                &reader,
                &pass_scope,
                &units,
                pass_chunks,
                config,
                cancellation,
            )?,
        };
        let matched = self.match_chunks(
            &reader,
            &pass_scope,
            &units,
            &thresholds,
            &matcher,
            config,
            &known,
            cancellation,
            progress,
            pass_chunks,
        )?;
        drop(reader);
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }
        let chunks = matched.chunks;
        let mut annotations = matched.annotations;
        // Another scope's labels stay, as long as they were made for the same concepts.
        if memo.is_some() {
            annotations.extend(
                self.catalog
                    .published_annotations(tenant, library, vocabulary_id)?
                    .into_iter()
                    .filter(|annotation| !matched.records.contains(&annotation.record_id)),
            );
        }
        let matched_concepts = u32::try_from(
            annotations
                .iter()
                .map(|annotation| annotation.concept_uri.as_str())
                .collect::<BTreeSet<_>>()
                .len(),
        )
        .unwrap_or(u32::MAX);
        let generation = self
            .catalog
            .next_concept_generation(tenant, library, vocabulary_id)?;
        let annotation_count = annotations.len() as u64;
        self.catalog
            .stage_concept_annotations(&ConceptAnnotationGeneration {
                tenant_id: tenant.clone(),
                library_id: library.clone(),
                vocabulary_id: vocabulary_id.to_owned(),
                generation,
                annotations,
            })?;
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }
        // Publishing and remembering are two writes: with no record in between, an interrupted
        // run is followed by a full pass instead of trusting labels it did not describe.
        self.catalog
            .forget_labelling_record(tenant, library, vocabulary_id)?;
        self.catalog
            .publish_concept_annotations(tenant, library, vocabulary_id, generation)?;
        let labelled = matched.fresh.len() as u64;
        let record = LabellingRecord {
            request_digest: request_digest.to_owned(),
            matching_digest: request_matching,
            thresholds: units
                .iter()
                .map(|unit| unit.uri.clone())
                .zip(thresholds)
                .collect(),
            full_pass_texts: match &memo {
                Some(memo) if !full => memo.full_pass_texts,
                _ => labelled,
            },
            added_texts: match &memo {
                Some(memo) if !full => memo.added_texts + labelled,
                _ => 0,
            },
        };
        self.catalog.remember_labelling(
            tenant,
            library,
            vocabulary_id,
            &LabellingUpdate {
                record: &record,
                reset: full,
                matches: &matched.fresh,
                scope_key: &scope_key,
                source_ids: &scope.source_ids,
                documents_revision: &revision,
            },
        )?;
        progress(pass_chunks, pass_chunks);
        // The labels are published and remembered by now; the caller still asked to stop.
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }
        Ok(LabellingOutcome {
            generation,
            labelled,
            unchanged: false,
            chunks,
            annotations: annotation_count,
            matched_concepts,
        })
    }

    /// Distinct texts of the scope that have no remembered matches.
    fn count_new_texts(
        &self,
        reader: &CatalogReader,
        scope: &CorpusScope,
        known: &TextMatches,
        cancellation: &CancellationToken,
    ) -> Result<u64, CorpusThemeError> {
        let mut new = HashSet::new();
        reader.visit_corpus_chunks_snapshot(
            scope,
            |chunk| {
                let hash = chunk_hash(&chunk.text);
                if !known.contains_key(&hash) {
                    new.insert(hash);
                }
                true
            },
            || cancellation.is_cancelled(),
        )?;
        Ok(new.len() as u64)
    }

    /// Per concept, the raw-cosine score a chunk must reach: its background median plus the scaled
    /// spread. Keeping this in cosine space preserves the Phase A/B vector matching behavior;
    /// annotation scores are normalized only when evidence is fused.
    fn background_thresholds(
        &self,
        reader: &CatalogReader,
        scope: &CorpusScope,
        units: &[Unit],
        chunk_total: u64,
        config: &LabellingConfig,
        cancellation: &CancellationToken,
    ) -> Result<Vec<f32>, CorpusThemeError> {
        let stride = chunk_total.div_ceil(BACKGROUND_SAMPLE).max(1);
        let has_vectors = units.iter().any(|unit| !unit.vectors.is_empty());
        let mut samples: Vec<Vec<f32>> = vec![Vec::new(); units.len()];
        let (mut index, mut failure) = (0_u64, None);
        reader.visit_corpus_chunks_snapshot(
            scope,
            |chunk| {
                index += 1;
                if cancellation.is_cancelled() {
                    failure = Some(CorpusThemeError::Cancelled);
                    return false;
                }
                if !(index - 1).is_multiple_of(stride) {
                    return true;
                }
                let norm = if has_vectors {
                    let Some(norm) = unit_norm(&chunk.vector, units) else {
                        failure = Some(CorpusThemeError::InvalidEmbeddings);
                        return false;
                    };
                    Some(norm)
                } else {
                    None
                };
                for (unit, scores) in units.iter().zip(&mut samples) {
                    if unit.vectors.iter().any(|vector| vector.kind.is_positive()) {
                        let Some(norm) = norm else {
                            failure = Some(CorpusThemeError::InvalidEmbeddings);
                            return false;
                        };
                        scores.push(concept_score(&chunk.vector, norm, unit));
                    }
                }
                true
            },
            || cancellation.is_cancelled(),
        )?;
        if let Some(error) = failure {
            return Err(error);
        }
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }
        Ok(samples
            .into_iter()
            .map(|scores| {
                let (median, spread) = median_and_spread(scores);
                (median + config.spread_factor * spread).max(config.min_score)
            })
            .collect())
    }

    /// Compares every chunk with every concept and keeps the strongest few per chunk.
    #[expect(
        clippy::too_many_arguments,
        reason = "the matching inputs and ordered progress callback belong to one scan"
    )]
    fn match_chunks(
        &self,
        reader: &CatalogReader,
        scope: &CorpusScope,
        units: &[Unit],
        thresholds: &[f32],
        matcher: &LexicalMatcher,
        config: &LabellingConfig,
        known: &TextMatches,
        cancellation: &CancellationToken,
        progress: &dyn Fn(u64, u64),
        chunk_total: u64,
    ) -> Result<Matched, CorpusThemeError> {
        let mut annotations = Vec::new();
        let mut fresh = TextMatches::new();
        let mut records = HashSet::new();
        let (mut chunks, mut failure) = (0_u64, None);
        let has_vectors = units.iter().any(|unit| !unit.vectors.is_empty());
        let mut candidates: Vec<MatchCandidate> = Vec::new();
        let mut lexical_hits = Vec::new();
        reader.visit_corpus_chunks_snapshot(
            scope,
            |chunk| {
                chunks += 1;
                if cancellation.is_cancelled() {
                    failure = Some(CorpusThemeError::Cancelled);
                    return false;
                }
                records.insert(chunk.chunk_id.clone());
                let hash = chunk_hash(&chunk.text);
                if let Some(matches) = known.get(&hash).or_else(|| fresh.get(&hash)) {
                    annotations.extend(matches.iter().map(|annotation| ConceptAnnotation {
                        record_id: chunk.chunk_id.clone(),
                        ..annotation.clone()
                    }));
                    if chunks.is_multiple_of(CANCELLATION_STRIDE) {
                        progress(chunks.min(chunk_total), chunk_total);
                    }
                    return true;
                }
                let norm = if has_vectors {
                    let Some(norm) = unit_norm(&chunk.vector, units) else {
                        failure = Some(CorpusThemeError::InvalidEmbeddings);
                        return false;
                    };
                    Some(norm)
                } else {
                    None
                };
                candidates.clear();
                if !matcher.is_empty() {
                    matcher.score_into(&chunk.text, &mut lexical_hits);
                }
                for (position, (unit, threshold)) in units.iter().zip(thresholds).enumerate() {
                    let vector = if let Some(norm) = norm {
                        concept_vector_evidence(&chunk.vector, norm, unit)
                    } else {
                        ConceptVectorEvidence {
                            evidence: None,
                            vetoed: false,
                        }
                    };
                    // A negative example vetoes both evidence channels for this concept/chunk.
                    if vector.vetoed {
                        continue;
                    }
                    let lexical = best_lexical_hit(&lexical_hits, matcher, &unit.uri);
                    let Some(fused) = fuse_evidence(&vector, *threshold, lexical, matcher) else {
                        continue;
                    };
                    let threshold = normalise_vector_score(*threshold);
                    candidates.push(MatchCandidate {
                        rank: fused.score - threshold,
                        score: fused.score,
                        position,
                        evidence_kind: fused.evidence_kind,
                        best_label_text: fused.best_label_text,
                        threshold,
                    });
                }
                candidates.sort_by(|left, right| {
                    right
                        .rank
                        .total_cmp(&left.rank)
                        .then_with(|| units[left.position].uri.cmp(&units[right.position].uri))
                });
                let mut matches = Vec::new();
                for candidate in candidates.iter().take(config.max_concepts_per_chunk) {
                    matches.push(ConceptAnnotation {
                        record_id: chunk.chunk_id.clone(),
                        concept_uri: units[candidate.position].uri.clone(),
                        confidence: candidate.score,
                        supporting_chunk_ids: Vec::new(),
                        evidence_kind: candidate.evidence_kind,
                        best_label_text: candidate.best_label_text.clone(),
                        score: candidate.score,
                        threshold: candidate.threshold,
                    });
                }
                annotations.extend(matches.iter().cloned());
                fresh.insert(
                    hash,
                    matches
                        .into_iter()
                        .map(|annotation| ConceptAnnotation {
                            record_id: String::new(),
                            ..annotation
                        })
                        .collect(),
                );
                if chunks.is_multiple_of(CANCELLATION_STRIDE) {
                    progress(chunks.min(chunk_total), chunk_total);
                }
                true
            },
            || cancellation.is_cancelled(),
        )?;
        match failure {
            Some(error) => Err(error),
            None if cancellation.is_cancelled() => Err(CorpusThemeError::Cancelled),
            None => Ok(Matched {
                annotations,
                fresh,
                records,
                chunks,
            }),
        }
    }
}

struct FusedEvidence {
    score: f32,
    best_label_text: String,
    evidence_kind: ConceptEvidenceKind,
}

/// Selects the strongest lexical label for one concept, with a deterministic text tie-break.
fn best_lexical_hit(
    hits: &[LexicalHit],
    matcher: &LexicalMatcher,
    uri: &str,
) -> Option<LexicalHit> {
    hits.iter()
        .copied()
        .filter(|hit| matcher.labels()[hit.label].uri == uri)
        .max_by(|left, right| {
            left.score.total_cmp(&right.score).then_with(|| {
                matcher.labels()[right.label]
                    .text
                    .cmp(&matcher.labels()[left.label].text)
            })
        })
}

/// Fuses only evidence that actually fired. When both channels fire, `Both` describes the pair,
/// while score and label always come from the single higher-scoring channel (vector wins ties).
fn fuse_evidence(
    vector: &ConceptVectorEvidence,
    threshold: f32,
    lexical: Option<LexicalHit>,
    matcher: &LexicalMatcher,
) -> Option<FusedEvidence> {
    if vector.vetoed {
        return None;
    }
    let vector = vector.evidence.as_ref().and_then(|evidence| {
        (evidence.score >= threshold).then(|| {
            (
                normalise_vector_score(evidence.score),
                evidence.best_label_text.clone(),
            )
        })
    });
    let lexical = lexical.map(|hit| (hit.score, matcher.labels()[hit.label].text.clone()));
    match (vector, lexical) {
        (None, None) => None,
        (Some((score, best_label_text)), None) => Some(FusedEvidence {
            score,
            best_label_text,
            evidence_kind: ConceptEvidenceKind::Vector,
        }),
        (None, Some((score, best_label_text))) => Some(FusedEvidence {
            score,
            best_label_text,
            evidence_kind: ConceptEvidenceKind::Lexical,
        }),
        (Some((vector_score, vector_label)), Some((lexical_score, lexical_label))) => {
            let (score, best_label_text) = if lexical_score > vector_score {
                (lexical_score, lexical_label)
            } else {
                (vector_score, vector_label)
            };
            Some(FusedEvidence {
                score: score.clamp(0.0, 1.0),
                best_label_text,
                evidence_kind: ConceptEvidenceKind::Both,
            })
        }
    }
}

/// Checks combined vector+lexical bounds before allocating normalized vectors or starting the scan.
fn validate_request_counts(
    concepts: &[ConceptVector],
    lexical_labels: &[ConceptLexicalLabel],
) -> Result<(), CorpusThemeError> {
    let total = concepts.len().saturating_add(lexical_labels.len());
    if (concepts.is_empty() && lexical_labels.is_empty()) || total > MAX_LABEL_VECTORS {
        return Err(CorpusThemeError::InvalidConfiguration);
    }
    let mut counts = BTreeMap::<&str, usize>::new();
    for concept in concepts {
        if concept.text.len() > MAX_CONCEPT_TEXT_BYTES {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        let count = counts.entry(concept.uri.as_str()).or_default();
        *count = count.saturating_add(1);
        if *count > MAX_LABEL_VECTORS_PER_CONCEPT {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
    }
    for label in lexical_labels {
        if label.uri.is_empty()
            || label.text.len() > MAX_LEXICAL_LABEL_BYTES
            || label.text.contains('\0')
            || normalized_text_is_empty(&label.text)
        {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        let count = counts.entry(label.uri.as_str()).or_default();
        *count = count.saturating_add(1);
        if *count > MAX_LABEL_VECTORS_PER_CONCEPT {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
    }
    if counts.len() > MAX_LABEL_CONCEPTS {
        return Err(CorpusThemeError::InvalidConfiguration);
    }
    Ok(())
}

/// Validates and groups vectors, retaining source text for annotation provenance. Lexical-only
/// concepts are retained as units with no vectors so they can still match through the authorized
/// full-text scan.
#[cfg(test)]
fn normalise(concepts: &[ConceptVector]) -> Result<Vec<Unit>, CorpusThemeError> {
    normalise_request(concepts, &[])
}

fn normalise_request(
    concepts: &[ConceptVector],
    lexical_labels: &[ConceptLexicalLabel],
) -> Result<Vec<Unit>, CorpusThemeError> {
    validate_request_counts(concepts, lexical_labels)?;
    let dimensions = concepts.first().map(|concept| concept.vector.len());
    if dimensions.is_some_and(|dimensions| dimensions == 0 || dimensions > MAX_VECTOR_DIMENSIONS) {
        return Err(CorpusThemeError::InvalidConfiguration);
    }

    let mut grouped: BTreeMap<String, Vec<UnitVector>> = BTreeMap::new();
    for concept in concepts {
        let Some(vector) = unit_vector(&concept.vector) else {
            return Err(CorpusThemeError::InvalidConfiguration);
        };
        if concept.uri.is_empty() || concept.vector.len() != dimensions.unwrap_or(0) {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        grouped
            .entry(concept.uri.clone())
            .or_default()
            .push(UnitVector {
                kind: concept.kind,
                text: concept.text.clone(),
                vector,
            });
    }
    for label in lexical_labels {
        if label.uri.is_empty() {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        grouped.entry(label.uri.clone()).or_default();
    }
    if grouped.is_empty() || grouped.len() > MAX_LABEL_CONCEPTS {
        return Err(CorpusThemeError::InvalidConfiguration);
    }

    grouped
        .into_iter()
        .map(|(uri, vectors)| {
            if !vectors.is_empty() && !vectors.iter().any(|vector| vector.kind.is_positive()) {
                return Err(CorpusThemeError::InvalidConfiguration);
            }
            Ok(Unit { uri, vectors })
        })
        .collect()
}

/// The chunk vector's length when it is usable against the concepts, else `None`.
fn unit_norm(vector: &[f32], units: &[Unit]) -> Option<f32> {
    let dimensions = units
        .iter()
        .flat_map(|unit| unit.vectors.iter())
        .next()
        .map(|vector| vector.vector.len())?;
    (dimensions == vector.len())
        .then(|| vector_norm(vector))
        .flatten()
}

/// The strongest positive evidence for one concept, including its examples.
fn concept_score(chunk: &[f32], chunk_norm: f32, concept: &Unit) -> f32 {
    concept
        .vectors
        .iter()
        .filter(|vector| vector.kind.is_positive())
        .map(|vector| cosine(chunk, chunk_norm, &vector.vector))
        .fold(f32::NEG_INFINITY, f32::max)
}

/// The strongest positive vector and its source text, plus whether a negative example vetoes it.
fn concept_vector_evidence(
    chunk: &[f32],
    chunk_norm: f32,
    concept: &Unit,
) -> ConceptVectorEvidence {
    let positive = concept
        .vectors
        .iter()
        .filter(|vector| vector.kind.is_positive())
        .map(|vector| {
            (
                cosine(chunk, chunk_norm, &vector.vector),
                vector.text.clone(),
                vector.kind,
            )
        })
        .min_by(|left, right| {
            // Highest cosine wins; equal scores use source text and then kind as a total order,
            // independent of the request's vector order.
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.cmp(&right.1))
                .then_with(|| (left.2 as u8).cmp(&(right.2 as u8)))
        });
    let negative = concept
        .vectors
        .iter()
        .filter(|vector| vector.kind == ConceptVectorKind::NegativeExample)
        .map(|vector| cosine(chunk, chunk_norm, &vector.vector))
        .fold(f32::NEG_INFINITY, f32::max);
    let vetoed = negative
        > positive
            .as_ref()
            .map_or(f32::NEG_INFINITY, |positive| positive.0);
    ConceptVectorEvidence {
        evidence: (!vetoed)
            .then_some(positive)
            .flatten()
            .map(|(score, best_label_text, _kind)| VectorEvidence {
                score,
                best_label_text,
            }),
        vetoed,
    }
}

/// The positive score unless a negative example is strictly closer than every positive vector.
#[cfg(test)]
fn concept_match_score(chunk: &[f32], chunk_norm: f32, concept: &Unit) -> Option<f32> {
    let result = concept_vector_evidence(chunk, chunk_norm, concept);
    (!result.vetoed)
        .then_some(result.evidence)
        .flatten()
        .map(|evidence| evidence.score)
}

/// Maps cosine similarity from `[-1, 1]` to the annotation confidence range `[0, 1]`.
fn normalise_vector_score(score: f32) -> f32 {
    ((score + 1.0) * 0.5).clamp(0.0, 1.0)
}

fn cosine(chunk: &[f32], chunk_norm: f32, concept: &[f32]) -> f32 {
    chunk
        .iter()
        .zip(concept)
        .map(|(left, right)| left * right)
        .sum::<f32>()
        / chunk_norm
}

/// Median and scaled median absolute deviation of `scores`.
fn median_and_spread(mut scores: Vec<f32>) -> (f32, f32) {
    if scores.is_empty() {
        return (0.0, MIN_SPREAD);
    }
    let median = median_of(&mut scores);
    let mut deviations = scores
        .iter()
        .map(|score| (score - median).abs())
        .collect::<Vec<_>>();
    let spread = (median_of(&mut deviations) * MAD_SCALE).max(MIN_SPREAD);
    (median, spread)
}

fn median_of(values: &mut [f32]) -> f32 {
    values.sort_by(f32::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        f32::midpoint(values[middle - 1], values[middle])
    } else {
        values[middle]
    }
}

/// Matching identity retained separately from the threshold-independent host request digest.
fn matching_digest(
    lexical_labels: &[ConceptLexicalLabel],
    config: &LabellingConfig,
) -> Result<String, CorpusThemeError> {
    let bytes = serde_json::to_vec(&(
        lexical_labels,
        config.spread_factor,
        config.min_score,
        config.max_concepts_per_chunk,
    ))
    .map_err(|_| CorpusThemeError::InvalidConfiguration)?;
    let digest = Sha256::digest(bytes);
    Ok(digest.iter().fold(String::new(), |mut hex, byte| {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
        hex
    }))
}

/// Digest of the visible documents alone, unlike the theme revision, which also moves when the
/// labelling itself is republished.
fn documents_revision(documents: &[crate::corpus_theme_storage::CorpusDocument]) -> String {
    let mut digest = Sha256::new();
    for document in documents {
        digest.update(document.document_id.as_bytes());
        digest.update([0]);
        digest.update(document.generation.to_le_bytes());
        digest.update(document.content_hash.as_bytes());
        digest.update([0]);
        digest.update(document.chunk_count.to_le_bytes());
    }
    digest
        .finalize()
        .iter()
        .fold(String::new(), |mut hex, byte| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_close_to_one_alt_label_matches_by_max_not_by_the_mean() {
        let pref = [-0.96, -0.28];
        let alt = [1.0, 0.0];
        let concepts = [
            ConceptVector {
                uri: "urn:concept:a".to_owned(),
                kind: ConceptVectorKind::PrefLabel,
                text: "preferred label".to_owned(),
                vector: pref.to_vec(),
            },
            ConceptVector {
                uri: "urn:concept:a".to_owned(),
                kind: ConceptVectorKind::AltLabel,
                text: "alternative label".to_owned(),
                vector: alt.to_vec(),
            },
        ];
        let units = normalise(&concepts).expect("one concept with two vectors");
        assert_eq!(units.len(), 1);
        let chunk = [1.0, 0.0];
        let threshold = 0.2;

        let max_score = concept_score(&chunk, 1.0, &units[0]);
        let mean = [(pref[0] + alt[0]) / 2.0, (pref[1] + alt[1]) / 2.0];
        let mean_norm = mean.iter().map(|value| value * value).sum::<f32>().sqrt();
        let mean_score = (chunk[0] * mean[0] + chunk[1] * mean[1]) / mean_norm;

        assert!(max_score >= threshold, "the alt label should match");
        assert!(
            mean_score < threshold,
            "the averaged concept vector should not match"
        );
    }

    #[test]
    fn chunk_close_to_an_example_matches_by_the_best_positive_score() {
        let concepts = [
            ConceptVector {
                uri: "urn:concept:a".to_owned(),
                kind: ConceptVectorKind::PrefLabel,
                text: "abstract label".to_owned(),
                vector: vec![-1.0, 0.0],
            },
            ConceptVector {
                uri: "urn:concept:a".to_owned(),
                kind: ConceptVectorKind::Example,
                text: "worked example".to_owned(),
                vector: vec![1.0, 0.0],
            },
        ];
        let units = normalise(&concepts).expect("one concept with label and example");
        let chunk = [1.0, 0.0];

        let score = concept_score(&chunk, 1.0, &units[0]);

        assert!(
            score >= 0.2,
            "the example should be positive evidence, not a reserved placeholder"
        );
    }

    #[test]
    fn a_stronger_negative_example_suppresses_an_otherwise_matching_chunk() {
        let concepts = [
            ConceptVector {
                uri: "urn:concept:a".to_owned(),
                kind: ConceptVectorKind::PrefLabel,
                text: "positive label".to_owned(),
                vector: vec![0.6, 0.8],
            },
            ConceptVector {
                uri: "urn:concept:a".to_owned(),
                kind: ConceptVectorKind::NegativeExample,
                text: "explicit non-example".to_owned(),
                vector: vec![1.0, 0.0],
            },
        ];
        let units = normalise(&concepts).expect("one concept with positive and negative vectors");
        let chunk = [1.0, 0.0];

        assert!(concept_score(&chunk, 1.0, &units[0]) >= 0.2);
        assert_eq!(concept_match_score(&chunk, 1.0, &units[0]), None);
    }

    #[test]
    fn vectors_and_evidence_text_are_validated_before_grouping() {
        assert!(unit_vector(&[]).is_none());
        assert!(unit_vector(&[0.0]).is_none());
        assert!(unit_vector(&[f32::NAN]).is_none());
        assert!(unit_vector(&[f32::INFINITY]).is_none());
        assert!(unit_vector(&[f32::MAX]).is_none());
        assert!(unit_vector(&vec![1.0; MAX_VECTOR_DIMENSIONS + 1]).is_none());

        let valid = ConceptVector {
            uri: "urn:concept:a".into(),
            kind: ConceptVectorKind::PrefLabel,
            text: "label".into(),
            vector: vec![1.0, 0.0],
        };
        let wrong_dimensions = ConceptVector {
            vector: vec![1.0],
            ..valid.clone()
        };
        assert!(normalise(&[valid.clone(), wrong_dimensions]).is_err());
        let oversized_text = ConceptVector {
            text: "x".repeat(MAX_CONCEPT_TEXT_BYTES + 1),
            ..valid
        };
        assert!(normalise(&[oversized_text]).is_err());
    }

    #[test]
    fn spread_factor_changes_matching_identity() {
        let digests = (3..=9)
            .map(|spread_factor| {
                let config = LabellingConfig {
                    spread_factor: spread_factor as f32,
                    ..LabellingConfig::default()
                };
                matching_digest(&[], &config).unwrap()
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(digests.len(), 7);
    }

    #[test]
    fn legacy_fuzzy_setting_does_not_change_matching_identity() {
        let config = LabellingConfig {
            lexical_fuzzy_distance: 2,
            ..LabellingConfig::default()
        };
        assert!(!config.requires_options());
        assert_eq!(
            matching_digest(&[], &LabellingConfig::default()).unwrap(),
            matching_digest(&[], &config).unwrap()
        );
    }

    #[test]
    fn equal_score_vector_provenance_is_independent_of_request_order() {
        let first = ConceptVector {
            uri: "urn:concept:a".into(),
            kind: ConceptVectorKind::AltLabel,
            text: "z label".into(),
            vector: vec![1.0, 0.0],
        };
        let second = ConceptVector {
            uri: "urn:concept:a".into(),
            kind: ConceptVectorKind::PrefLabel,
            text: "a label".into(),
            vector: vec![1.0, 0.0],
        };
        let evidence = |concepts: &[ConceptVector]| {
            let units = normalise(concepts).expect("valid vectors");
            concept_vector_evidence(&[1.0, 0.0], 1.0, &units[0])
                .evidence
                .expect("positive evidence")
        };

        let forward = evidence(&[first.clone(), second.clone()]);
        let reversed = evidence(&[second, first]);
        assert_eq!(forward.best_label_text, "a label");
        assert_eq!(reversed.best_label_text, forward.best_label_text);
        assert_eq!(forward.score, reversed.score);
    }

    #[test]
    fn fusion_uses_one_winning_evidence_channel() {
        let matcher = LexicalMatcher::new(
            &[ConceptLexicalLabel {
                uri: "urn:concept:a".into(),
                text: "harbour".into(),
            }],
            &LabellingConfig::default(),
        )
        .expect("matcher");
        let vector = ConceptVectorEvidence {
            evidence: Some(VectorEvidence {
                score: 0.8,
                best_label_text: "vector label".into(),
            }),
            vetoed: false,
        };
        let lexical = Some(LexicalHit {
            label: 0,
            score: 0.7,
        });

        let vector_wins = fuse_evidence(&vector, 0.2, lexical, &matcher).expect("fused evidence");
        assert_eq!(vector_wins.score, normalise_vector_score(0.8));
        assert_eq!(vector_wins.best_label_text, "vector label");
        assert_eq!(vector_wins.evidence_kind, ConceptEvidenceKind::Both);

        let lexical_wins =
            fuse_evidence(&vector, 0.9, lexical, &matcher).expect("lexical evidence");
        assert_eq!(lexical_wins.score, 0.7);
        assert_eq!(lexical_wins.best_label_text, "harbour");
        assert_eq!(lexical_wins.evidence_kind, ConceptEvidenceKind::Lexical);
    }
}
