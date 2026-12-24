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

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::{CorpusThemeError, CorpusThemeService};
use crate::semantic_storage::{ConceptAnnotation, ConceptAnnotationGeneration};

/// Most distinct concepts one labelling request may carry. Bounds the message and the per-chunk work.
pub const MAX_LABEL_CONCEPTS: usize = 512;
/// Most concept vectors one labelling request may carry, across all concepts.
/// This is separate from the distinct-concept bound because one URI may have many texts.
pub const MAX_LABEL_VECTORS: usize = 2_048;
/// Most vectors one concept may carry. Bounds grouping and the work for one concept.
pub const MAX_LABEL_VECTORS_PER_CONCEPT: usize = 64;
/// Most dimensions of a concept vector.
const MAX_DIMENSIONS: usize = 4_096;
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

/// Bounded labelling parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LabellingConfig {
    /// A chunk matches when its score exceeds the concept's background median by this many
    /// scaled MADs.
    pub spread_factor: f32,
    /// Lowest raw cosine that can match, whatever the background.
    pub min_score: f32,
    /// Most concepts one chunk keeps, strongest first.
    pub max_concepts_per_chunk: usize,
}

impl Default for LabellingConfig {
    fn default() -> Self {
        Self {
            spread_factor: 6.0,
            min_score: 0.2,
            max_concepts_per_chunk: 3,
        }
    }
}

impl LabellingConfig {
    fn validate(&self) -> Result<(), CorpusThemeError> {
        if !self.spread_factor.is_finite()
            || !(0.0..=100.0).contains(&self.spread_factor)
            || !(0.0..=1.0).contains(&self.min_score)
            || self.max_concepts_per_chunk == 0
            || self.max_concepts_per_chunk > 32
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
    /// Whether the existing labelling already matched this request, so nothing was recomputed.
    pub unchanged: bool,
    /// Eligible chunks compared.
    pub chunks: u64,
    /// Annotations published.
    pub annotations: u64,
    /// Distinct concepts that matched at least one chunk.
    pub matched_concepts: u32,
}

/// What the last labelling of one vocabulary in one scope was computed from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LabelledState {
    request_digest: String,
    documents_revision: String,
}

/// In-memory record of finished labellings, so repeating a request on an unchanged index is
/// free. A worker restart forgets it and labels once more.
#[derive(Debug, Clone, Default)]
pub(crate) struct LabellingMemo {
    state: Arc<Mutex<HashMap<String, LabelledState>>>,
}

impl LabellingMemo {
    fn key(scope: &CorpusScope, vocabulary_id: &str) -> String {
        format!(
            "{}\0{}\0{vocabulary_id}\0{}",
            scope.tenant_id,
            scope.library_id,
            scope.scope_key()
        )
    }

    fn is_current(&self, key: &str, wanted: &LabelledState) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.get(key) == Some(wanted))
    }

    fn remember(&self, key: String, done: LabelledState) {
        if let Ok(mut state) = self.state.lock() {
            state.insert(key, done);
        }
    }
}

/// One concept text vector scaled to unit length.
struct UnitVector {
    kind: ConceptVectorKind,
    vector: Vec<f32>,
}

/// All positive and negative vectors belonging to one concept, scaled to unit length.
struct Unit {
    uri: String,
    vectors: Vec<UnitVector>,
}

impl CorpusThemeService {
    /// Labels the authorized scope's chunks with the concepts of one vocabulary and publishes the
    /// result as the vocabulary's next annotation generation.
    ///
    /// Facet filters are validated but never restrict labelling: an annotation generation must
    /// remain complete so a filtered vocabulary analysis cannot erase labels outside its scope.
    /// Filtered analysis applies its facets after labelling instead.
    ///
    /// `request_digest` identifies everything the host derived the concept vectors from; when it
    /// and the visible documents are those of the previous call, the existing labelling is kept.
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
        self.label_vocabulary_with_progress(
            scope,
            vocabulary_id,
            request_digest,
            concepts,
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
        config.validate()?;
        scope.validate()?;
        let scope = CorpusScope {
            facet_filters: Vec::new(),
            ..scope.clone()
        };
        let scope = &scope;
        let units = normalise(concepts)?;
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }
        let documents = self.catalog.corpus_documents(scope)?;
        if documents.is_empty() {
            return Err(CorpusThemeError::EmptyScope);
        }
        let chunk_total = documents
            .iter()
            .map(|document| u64::from(document.chunk_count))
            .sum::<u64>();
        progress(0, chunk_total);
        let wanted = LabelledState {
            request_digest: request_digest.to_owned(),
            documents_revision: documents_revision(&documents),
        };
        let key = LabellingMemo::key(scope, vocabulary_id);
        let active = self
            .catalog
            .active_concept_generations(&scope.tenant_id, &scope.library_id)?
            .into_iter()
            .find(|(vocabulary, _)| vocabulary == vocabulary_id);
        if let Some((_, generation)) = active
            && self.labelling.is_current(&key, &wanted)
        {
            progress(chunk_total, chunk_total);
            return Ok(LabellingOutcome {
                generation,
                unchanged: true,
                chunks: chunk_total,
                annotations: 0,
                matched_concepts: 0,
            });
        }

        let thresholds =
            self.background_thresholds(scope, &units, chunk_total, config, cancellation)?;
        let (annotations, chunks) = self.match_chunks(
            scope,
            &units,
            &thresholds,
            config,
            cancellation,
            progress,
            chunk_total,
        )?;
        let matched_concepts = u32::try_from(
            annotations
                .iter()
                .map(|annotation| annotation.concept_uri.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
        )
        .unwrap_or(u32::MAX);
        let generation = self.catalog.next_concept_generation(
            &scope.tenant_id,
            &scope.library_id,
            vocabulary_id,
        )?;
        let annotation_count = annotations.len() as u64;
        self.catalog
            .stage_concept_annotations(&ConceptAnnotationGeneration {
                tenant_id: scope.tenant_id.clone(),
                library_id: scope.library_id.clone(),
                vocabulary_id: vocabulary_id.to_owned(),
                generation,
                annotations,
            })?;
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }
        self.catalog.publish_concept_annotations(
            &scope.tenant_id,
            &scope.library_id,
            vocabulary_id,
            generation,
        )?;
        self.labelling.remember(key, wanted);
        progress(chunk_total, chunk_total);
        Ok(LabellingOutcome {
            generation,
            unchanged: false,
            chunks,
            annotations: annotation_count,
            matched_concepts,
        })
    }

    /// Per concept, the score a chunk must reach: its background median plus the scaled spread.
    fn background_thresholds(
        &self,
        scope: &CorpusScope,
        units: &[Unit],
        chunk_total: u64,
        config: &LabellingConfig,
        cancellation: &CancellationToken,
    ) -> Result<Vec<f32>, CorpusThemeError> {
        let stride = chunk_total.div_ceil(BACKGROUND_SAMPLE).max(1);
        let mut samples: Vec<Vec<f32>> = vec![Vec::new(); units.len()];
        let (mut index, mut failure) = (0_u64, None);
        self.catalog.visit_corpus_chunks(scope, |chunk| {
            index += 1;
            if index.is_multiple_of(CANCELLATION_STRIDE) && cancellation.is_cancelled() {
                failure = Some(CorpusThemeError::Cancelled);
                return false;
            }
            if !(index - 1).is_multiple_of(stride) {
                return true;
            }
            let Some(norm) = unit_norm(&chunk.vector, units) else {
                failure = Some(CorpusThemeError::InvalidEmbeddings);
                return false;
            };
            for (unit, scores) in units.iter().zip(&mut samples) {
                scores.push(concept_score(&chunk.vector, norm, unit));
            }
            true
        })?;
        if let Some(error) = failure {
            return Err(error);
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
        scope: &CorpusScope,
        units: &[Unit],
        thresholds: &[f32],
        config: &LabellingConfig,
        cancellation: &CancellationToken,
        progress: &dyn Fn(u64, u64),
        chunk_total: u64,
    ) -> Result<(Vec<ConceptAnnotation>, u64), CorpusThemeError> {
        let mut annotations = Vec::new();
        let (mut chunks, mut failure) = (0_u64, None);
        let mut candidates: Vec<(f32, f32, usize)> = Vec::new();
        self.catalog.visit_corpus_chunks(scope, |chunk| {
            chunks += 1;
            if chunks.is_multiple_of(CANCELLATION_STRIDE) && cancellation.is_cancelled() {
                failure = Some(CorpusThemeError::Cancelled);
                return false;
            }
            let Some(norm) = unit_norm(&chunk.vector, units) else {
                failure = Some(CorpusThemeError::InvalidEmbeddings);
                return false;
            };
            candidates.clear();
            for (position, (unit, threshold)) in units.iter().zip(thresholds).enumerate() {
                if let Some(score) = concept_match_score(&chunk.vector, norm, unit)
                    && score >= *threshold
                {
                    candidates.push((score - threshold, score, position));
                }
            }
            candidates.sort_by(|left, right| {
                right
                    .0
                    .total_cmp(&left.0)
                    .then_with(|| units[left.2].uri.cmp(&units[right.2].uri))
            });
            for (_, score, position) in candidates.iter().take(config.max_concepts_per_chunk) {
                annotations.push(ConceptAnnotation {
                    record_id: chunk.chunk_id.clone(),
                    concept_uri: units[*position].uri.clone(),
                    confidence: score.clamp(0.0, 1.0),
                    supporting_chunk_ids: Vec::new(),
                });
            }
            if chunks.is_multiple_of(CANCELLATION_STRIDE) {
                // Report only after this chunk's annotations have been built;
                // consumers can treat the update as completed work, not as a
                // promise that the chunk is about to be processed.
                progress(chunks.min(chunk_total), chunk_total);
            }
            true
        })?;
        match failure {
            Some(error) => Err(error),
            None => Ok((annotations, chunks)),
        }
    }
}

/// Checks all request-count bounds before allocating normalized vectors or grouping them.
fn validate_vector_counts(concepts: &[ConceptVector]) -> Result<(), CorpusThemeError> {
    if concepts.is_empty() || concepts.len() > MAX_LABEL_VECTORS {
        return Err(CorpusThemeError::InvalidConfiguration);
    }
    let mut counts = BTreeMap::<&str, usize>::new();
    for concept in concepts {
        let count = counts.entry(concept.uri.as_str()).or_default();
        *count += 1;
        if *count > MAX_LABEL_VECTORS_PER_CONCEPT {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
    }
    if counts.len() > MAX_LABEL_CONCEPTS {
        return Err(CorpusThemeError::InvalidConfiguration);
    }
    Ok(())
}

/// Validates the request vectors, groups them by concept and scales each to unit length.
fn normalise(concepts: &[ConceptVector]) -> Result<Vec<Unit>, CorpusThemeError> {
    validate_vector_counts(concepts)?;
    let dimensions = concepts
        .first()
        .map(|concept| concept.vector.len())
        .ok_or(CorpusThemeError::InvalidConfiguration)?;
    if dimensions == 0 || dimensions > MAX_DIMENSIONS {
        return Err(CorpusThemeError::InvalidConfiguration);
    }

    let mut grouped: BTreeMap<String, Vec<UnitVector>> = BTreeMap::new();
    for concept in concepts {
        let norm = concept
            .vector
            .iter()
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt();
        if concept.uri.is_empty()
            || concept.vector.len() != dimensions
            || concept.vector.iter().any(|value| !value.is_finite())
            || !(norm.is_finite() && norm > 0.0)
        {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        grouped
            .entry(concept.uri.clone())
            .or_default()
            .push(UnitVector {
                kind: concept.kind,
                vector: concept.vector.iter().map(|value| value / norm).collect(),
            });
    }
    if grouped.len() > MAX_LABEL_CONCEPTS {
        return Err(CorpusThemeError::InvalidConfiguration);
    }

    grouped
        .into_iter()
        .map(|(uri, vectors)| {
            if !vectors.iter().any(|vector| vector.kind.is_positive()) {
                return Err(CorpusThemeError::InvalidConfiguration);
            }
            Ok(Unit { uri, vectors })
        })
        .collect()
}

/// The chunk vector's length when it is usable against the concepts, else `None`.
fn unit_norm(vector: &[f32], units: &[Unit]) -> Option<f32> {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    (units
        .first()
        .and_then(|unit| unit.vectors.first())
        .is_some_and(|unit| unit.vector.len() == vector.len())
        && norm.is_finite()
        && norm > 0.0)
        .then_some(norm)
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

/// The positive score unless a negative example is strictly closer than every positive vector.
fn concept_match_score(chunk: &[f32], chunk_norm: f32, concept: &Unit) -> Option<f32> {
    let positive = concept_score(chunk, chunk_norm, concept);
    let negative = concept
        .vectors
        .iter()
        .filter(|vector| vector.kind == ConceptVectorKind::NegativeExample)
        .map(|vector| cosine(chunk, chunk_norm, &vector.vector))
        .fold(f32::NEG_INFINITY, f32::max);
    (negative <= positive).then_some(positive)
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
}
