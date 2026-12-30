//! What a vocabulary does not cover, and proposing it as a concept (task 0486).

use std::collections::HashMap;

use fm_semantic_worker::theme_gaps::ThemeGap;
use fm_transport_dto::{ThemeGapDto, ThemeGapSourceDto, ThemeGapsDto};

use super::dto::passage_to_dto;
use super::*;
use crate::semantic_vocabulary::{CandidateProvenance, ConceptCandidate, vocabulary_error};

/// The concept whose texts are on average closest to the passages.
pub(super) fn nearest(
    concepts: &[ConceptTexts],
    embedded: &[ConceptVector],
    passages: &[Vec<f32>],
) -> Option<usize> {
    let passages = passages
        .iter()
        .filter_map(|passage| unit_vector(passage))
        .collect::<Vec<_>>();
    let mut scores = HashMap::<&str, f32>::new();
    for text in embedded {
        let mean = passages
            .iter()
            .map(|passage| {
                text.vector
                    .iter()
                    .zip(passage)
                    .map(|(left, right)| left * right)
                    .sum::<f32>()
            })
            .sum::<f32>()
            / passages.len().max(1) as f32;
        let best = scores.entry(text.uri.as_str()).or_insert(f32::MIN);
        *best = best.max(mean);
    }
    concepts
        .iter()
        .enumerate()
        .filter_map(|(index, concept)| Some((index, *scores.get(concept.uri.as_str())?)))
        .max_by(|left, right| left.1.total_cmp(&right.1))
        .map(|(index, _)| index)
}

/// The theme proposal the vocabulary already holds for mostly the same passages. A theme keeps its
/// passages across analyses, which its fingerprint does not.
#[must_use]
pub fn earlier_proposal<'a>(
    vocabulary: &'a Vocabulary,
    candidate: &ConceptCandidate,
) -> Option<&'a ConceptCandidate> {
    vocabulary.review_queue.values().find(|earlier| {
        let shared = earlier
            .supporting_chunk_ids
            .iter()
            .filter(|id| candidate.supporting_chunk_ids.contains(id))
            .count();
        earlier.id.starts_with("theme-") && shared * 2 > candidate.supporting_chunk_ids.len()
    })
}

impl CorpusThemeCoordinator {
    /// Labels the scope, then ranks the analysis's themes by their unmatched passages.
    async fn ranked_gaps(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        fingerprint: String,
        cancellation: &CancellationToken,
    ) -> Result<Vec<ThemeGap>, KnowledgeError> {
        validate_scope(&scope)?;
        self.label(&scope, vocabulary, cancellation, None)
            .await
            .map_err(theme_error_to_application)?;
        self.capability
            .theme_gaps(scope, vocabulary.id.as_str().to_owned(), fingerprint)
            .await
            .map_err(theme_error_to_application)
    }

    /// The themes a vocabulary covers least, with host titles.
    ///
    /// # Errors
    /// [`KnowledgeError`] for a stale analysis or an unavailable worker.
    pub async fn theme_gaps(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        fingerprint: String,
        titles: &HashMap<String, String>,
        cancellation: &CancellationToken,
    ) -> Result<ThemeGapsDto, KnowledgeError> {
        let gaps = self
            .ranked_gaps(scope, vocabulary, fingerprint, cancellation)
            .await?;
        Ok(ThemeGapsDto {
            gaps: gaps
                .into_iter()
                .map(|gap| ThemeGapDto {
                    theme: gap.theme,
                    chunk_count: gap.chunk_count,
                    unmatched_count: gap.unmatched_count,
                    passages: gap
                        .passages
                        .into_iter()
                        .map(|passage| {
                            passage_to_dto(passage, &|source| {
                                titles.get(source).cloned().unwrap_or_default()
                            })
                        })
                        .collect(),
                    sources: gap
                        .sources
                        .into_iter()
                        .map(|source| ThemeGapSourceDto {
                            title: titles.get(&source.source_id).cloned().unwrap_or_default(),
                            source_id: source.source_id,
                            passages: source.passages,
                        })
                        .collect(),
                })
                .collect(),
        })
    }

    /// A review candidate for one theme: its unmatched passages as examples, and the closest
    /// existing concept as the broader one.
    ///
    /// # Errors
    /// [`KnowledgeError`] for a covered or unknown theme, an invalid label or a stale analysis.
    pub async fn concept_proposal(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        fingerprint: String,
        theme: u32,
        label: &str,
        cancellation: &CancellationToken,
    ) -> Result<ConceptCandidate, KnowledgeError> {
        use sha2::{Digest, Sha256};
        let gap = self
            .ranked_gaps(scope, vocabulary, fingerprint.clone(), cancellation)
            .await?
            .into_iter()
            .find(|gap| gap.theme == theme && !gap.passages.is_empty())
            .ok_or_else(|| {
                KnowledgeError::InvalidRequest("that theme has no uncovered passages".to_owned())
            })?;
        let examples = gap
            .passages
            .iter()
            .map(|passage| bounded_concept_text(&passage.excerpt))
            .filter(|example| !example.trim().is_empty())
            .collect::<Vec<_>>();
        // Preferred labels are enough to place a theme, and quick to embed.
        let concepts = concept_texts(vocabulary)
            .into_iter()
            .filter_map(|mut concept| {
                concept
                    .texts
                    .retain(|text| text.kind == ConceptVectorKind::PrefLabel);
                (!concept.texts.is_empty()).then_some(concept)
            })
            .collect::<Vec<_>>();
        let broader = self
            .capability
            .nearest_concept(concepts.clone(), examples.clone())
            .await
            .map_err(theme_error_to_application)?
            .and_then(|index| concepts.get(index))
            .map(|concept| concept.uri.clone());
        let digest = Sha256::digest(format!("{fingerprint}:{theme}").as_bytes());
        let id = digest[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        #[allow(clippy::cast_precision_loss)]
        let share = gap.unmatched_count as f32 / gap.chunk_count.max(1) as f32;
        let mut candidate = ConceptCandidate::new(
            format!("theme-{id}"),
            label.trim(),
            Vec::new(),
            gap.passages
                .into_iter()
                .map(|passage| passage.chunk_id)
                .collect(),
            share.clamp(0.0, 1.0),
            gap.unmatched_count,
            CandidateProvenance::Statistical,
        )
        .map_err(vocabulary_error)?;
        candidate.examples = examples;
        candidate.broader = broader;
        Ok(candidate)
    }
}
