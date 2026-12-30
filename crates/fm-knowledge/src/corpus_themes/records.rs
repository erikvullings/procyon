//! A concept's matches per record, and the sentence that carries a match (task 0482).

use std::collections::HashMap;

use fm_semantic_worker::concept_records::{
    ConceptRecordsQuery, RecordKey, RecordNarrowing, RecordSort,
};
use fm_semantic_worker::pinned_chunk::ChunkEvidence;
use fm_transport_dto::{
    ConceptRecordDto, ConceptRecordsDto, ConceptRecordsRequestDto, RecordFacetDto, RecordKeyDto,
    RecordPassageDto, RecordSortDto, VocabularyConceptPassageDto,
};

use super::analysis::{excluded_hits, period_of};
use super::dto::{analyst_decision_kind_to_dto, passage_to_dto};
use super::stance::current;
use super::*;
use crate::stance::{StanceService, StanceVerdict};

/// Most sentences of one passage that are compared.
const MAX_SENTENCES: usize = 40;
/// Longest passage accepted for sentence scoring.
const MAX_SENTENCE_TEXT_CHARS: usize = 4_096;

/// The broader/narrower relations inside the vocabulary.
pub(super) fn hierarchy_of(vocabulary: &Vocabulary) -> Vec<VocabularyConceptNode> {
    vocabulary
        .concepts
        .values()
        .map(|concept| VocabularyConceptNode {
            uri: concept.uri.clone(),
            broader: concept
                .broader
                .iter()
                .filter(|parent| vocabulary.concepts.contains_key(*parent))
                .cloned()
                .collect(),
        })
        .collect()
}

/// The sentence whose embedding is closest to any of the concept's texts.
pub(super) fn closest(concept: &[ConceptVector], sentences: &[Vec<f32>]) -> Option<usize> {
    sentences
        .iter()
        .enumerate()
        .filter_map(|(index, sentence)| {
            let sentence = unit_vector(sentence)?;
            let score = concept
                .iter()
                .map(|text| {
                    text.vector
                        .iter()
                        .zip(&sentence)
                        .map(|(left, right)| left * right)
                        .sum::<f32>()
                })
                .fold(f32::MIN, f32::max);
            Some((index, score))
        })
        .max_by(|left, right| left.1.total_cmp(&right.1))
        .map(|(index, _)| index)
}

/// Splits at sentence ends and line breaks; every part is a substring of `text`.
pub(super) fn sentences(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut characters = text.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        let ends = character == '\n'
            || (matches!(character, '.' | '!' | '?' | '…')
                && characters
                    .peek()
                    .is_none_or(|(_, next)| next.is_whitespace()));
        if ends {
            parts.push(&text[start..index + character.len_utf8()]);
            start = index + character.len_utf8();
        }
    }
    parts.push(&text[start..]);
    parts
        .into_iter()
        .map(str::trim)
        .filter(|part| part.chars().any(char::is_alphanumeric))
        .take(MAX_SENTENCES)
        .collect()
}

impl CorpusThemeCoordinator {
    /// The records of one concept in an authorized scope, with verdicts where a model gave them.
    ///
    /// # Errors
    /// [`KnowledgeError`] for an unknown concept, an unreadable verdict store or a worker failure.
    pub async fn concept_records(
        &self,
        scope: CorpusScope,
        vocabulary: &Vocabulary,
        request: &ConceptRecordsRequestDto,
        titles: &HashMap<String, String>,
        stance: &StanceService,
    ) -> Result<ConceptRecordsDto, KnowledgeError> {
        validate_scope(&scope)?;
        if !vocabulary.concepts.contains_key(&request.concept_uri) {
            return Err(KnowledgeError::InvalidRequest(
                "records name an unknown vocabulary concept".to_owned(),
            ));
        }
        let verdicts = stance.verdicts(vocabulary.id.as_str())?;
        let query = ConceptRecordsQuery {
            concept_uri: request.concept_uri.clone(),
            sort: match request.sort {
                RecordSortDto::Strength => RecordSort::Strength,
                RecordSortDto::Count => RecordSort::Count,
                RecordSortDto::Date => RecordSort::Date,
                RecordSortDto::Reach => RecordSort::Reach,
            },
            record: request.record.as_ref().map(|key| RecordKey {
                document_id: key.document_id.clone(),
                record_line: key.record_line,
            }),
            narrow: RecordNarrowing {
                exact: request.exact,
                also: request.also_concept_uri.clone(),
                source: request.source.clone(),
                period: period_of(request.period),
                weight_key: request.weight_key.clone(),
                excluded: excluded_hits(stance, vocabulary, request.stance)?,
            },
        };
        let found = self
            .capability
            .concept_records(
                scope,
                vocabulary.id.as_str().to_owned(),
                hierarchy_of(vocabulary),
                query,
            )
            .await
            .map_err(theme_error_to_application)?;
        let title = |source_id: &str| titles.get(source_id).cloned().unwrap_or_default();
        Ok(ConceptRecordsDto {
            total_records: found.total_records,
            records: found
                .records
                .into_iter()
                .map(|record| ConceptRecordDto {
                    title: title(&record.source_id),
                    key: RecordKeyDto {
                        document_id: record.key.document_id,
                        record_line: record.key.record_line,
                    },
                    source_id: record.source_id,
                    facets: record
                        .facets
                        .into_iter()
                        .map(|facet| RecordFacetDto {
                            key: facet.key,
                            kind: facet.kind,
                            number: facet.value_num,
                            text: facet.value_text,
                        })
                        .collect(),
                    matching_chunks: record.matching_chunks,
                    total_chunks: record.total_chunks,
                    confidence: record.confidence,
                    passages: record
                        .passages
                        .into_iter()
                        .map(|passage| {
                            let mut hit = VocabularyConceptPassageDto {
                                confidence: passage.hit.confidence,
                                passage: passage_to_dto(passage.hit.passage, &title),
                                chunk_hash: passage.hit.chunk_hash,
                                original_concept_uri: passage.hit.original_concept_uri,
                                decision: passage.hit.decision.map(analyst_decision_kind_to_dto),
                                stance: None,
                            };
                            hit.stance =
                                current(&verdicts, vocabulary, &hit).map(StanceVerdict::to_dto);
                            RecordPassageDto {
                                hit,
                                evidence_kind: passage.evidence.kind,
                                label: passage.evidence.label,
                                score: passage.evidence.score,
                                threshold: passage.evidence.threshold,
                            }
                        })
                        .collect(),
                })
                .collect(),
        })
    }

    /// What the index holds about one passage of an authorized scope.
    ///
    /// # Errors
    /// [`KnowledgeError::NotFound`] when the scope has no such current passage.
    pub async fn chunk_evidence(
        &self,
        scope: CorpusScope,
        chunk_id: &str,
        concept: Option<(String, String)>,
    ) -> Result<ChunkEvidence, KnowledgeError> {
        validate_scope(&scope)?;
        self.capability
            .chunk_evidence(scope, chunk_id.to_owned(), concept)
            .await
            .map_err(theme_error_to_application)?
            .ok_or(KnowledgeError::NotFound)
    }

    /// The sentence of `text` closest to a concept, if the text has sentences to choose from.
    ///
    /// # Errors
    /// [`KnowledgeError`] for an unknown concept, oversized text or unavailable embeddings.
    pub async fn best_sentence(
        &self,
        vocabulary: &Vocabulary,
        concept_uri: &str,
        text: &str,
    ) -> Result<Option<String>, KnowledgeError> {
        let concept = concept_texts(vocabulary)
            .into_iter()
            .find(|concept| concept.uri == concept_uri);
        let Some(mut concept) = concept.filter(|_| text.chars().count() <= MAX_SENTENCE_TEXT_CHARS)
        else {
            return Err(KnowledgeError::InvalidRequest(
                "sentence scoring needs a known concept and a bounded passage".to_owned(),
            ));
        };
        concept
            .texts
            .retain(|text| text.kind != ConceptVectorKind::NegativeExample);
        let parts = sentences(text);
        if parts.len() < 2 || concept.texts.is_empty() {
            return Ok(None);
        }
        let owned = parts.iter().map(|part| (*part).to_owned()).collect();
        let best = self
            .capability
            .best_sentence(concept, owned)
            .await
            .map_err(theme_error_to_application)?;
        Ok(best
            .and_then(|index| parts.get(index))
            .map(|part| (*part).to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::sentences;

    #[test]
    fn sentences_are_substrings_split_at_ends_and_lines() {
        let text = "De haven is dicht. Waarom? Versie 2.5 komt\nmorgen…  ";
        let parts = sentences(text);
        assert_eq!(
            parts,
            [
                "De haven is dicht.",
                "Waarom?",
                "Versie 2.5 komt",
                "morgen…"
            ]
        );
        assert!(parts.iter().all(|part| text.contains(part)));
    }
}
