use std::collections::HashMap;

use fm_semantic_worker::corpus_themes::{CorpusThemes, DocumentThemeMixture, NoTheme, Theme};
use fm_semantic_worker::semantic_storage::{
    AnalystDecisionAck, AnalystDecisionKind, ConceptReviewSample,
};
use fm_semantic_worker::vocabulary_themes::VocabularyThemes;
use fm_transport_dto::{
    AnalystDecisionAckDto, AnalystDecisionDto, AnalystDecisionKindDto, ConceptPrecisionEstimateDto,
    ConceptReviewSampleDto, CorpusThemeDto, CorpusThemesDto, DocumentThemeMixtureDto, NoThemeDto,
    ThemeConceptDto, ThemeKeywordDto, ThemeMapPointDto, ThemePassageDto, ThemeShareDto,
    VocabularyConceptPassageDto, VocabularyConceptThemeDto, VocabularyMapPointDto,
    VocabularyThemesDto,
};

use super::ThemePassage;
use crate::semantic_vocabulary::{SkosConcept, Vocabulary};

/// Preferred label: Dutch first (the police use case), then English, then any.
pub(super) fn concept_label(concept: &SkosConcept) -> String {
    concept
        .pref_labels
        .get("nl")
        .or_else(|| concept.pref_labels.get("en"))
        .or_else(|| concept.pref_labels.values().next())
        .cloned()
        .unwrap_or_else(|| concept.uri.clone())
}

pub(crate) fn vocabulary_themes_to_dto(
    themes: VocabularyThemes,
    vocabulary: &Vocabulary,
    titles: &HashMap<String, String>,
) -> VocabularyThemesDto {
    let title = |source_id: &str| titles.get(source_id).cloned().unwrap_or_default();
    VocabularyThemesDto {
        vocabulary_id: themes.vocabulary_id,
        vocabulary_name: vocabulary.name.clone(),
        index_revision: themes.index_revision,
        chunk_count: themes.chunk_count,
        document_count: themes.document_count,
        matched_chunk_count: themes.matched_chunk_count,
        matched_document_count: themes.matched_document_count,
        unmatched_chunk_count: themes.unmatched_chunk_count,
        labelled: themes.labelled,
        concepts: themes
            .concepts
            .into_iter()
            .filter_map(|concept| {
                let definition = vocabulary.concepts.get(&concept.concept_uri)?;
                Some(VocabularyConceptThemeDto {
                    label: concept_label(definition),
                    broader: definition
                        .broader
                        .iter()
                        .filter(|parent| vocabulary.concepts.contains_key(*parent))
                        .cloned()
                        .collect(),
                    concept_uri: concept.concept_uri,
                    chunk_count: concept.chunk_count,
                    document_count: concept.document_count,
                    own_chunk_count: concept.own_chunk_count,
                    own_document_count: concept.own_document_count,
                    share: concept.share,
                    max_confidence: concept.max_confidence,
                    passages: concept
                        .passages
                        .into_iter()
                        .map(|hit| VocabularyConceptPassageDto {
                            confidence: hit.confidence,
                            passage: passage_to_dto(hit.passage, &title),
                            chunk_hash: hit.chunk_hash,
                            original_concept_uri: hit.original_concept_uri,
                            decision: hit.decision.map(analyst_decision_kind_to_dto),
                            stance: None,
                        })
                        .collect(),
                    source_ids: concept.source_ids,
                    sources_truncated: concept.sources_truncated,
                })
            })
            .collect(),
        map_points: themes
            .map_points
            .into_iter()
            .map(|point| VocabularyMapPointDto {
                x: point.x,
                y: point.y,
                // A concept this vocabulary no longer defines is shown as unmatched.
                concept_uri: point
                    .concept_uri
                    .filter(|uri| vocabulary.concepts.contains_key(uri)),
                passage: passage_to_dto(point.passage, &title),
            })
            .collect(),
        map_sampled: themes.map_sampled,
        response_truncated: themes.response_truncated,
        map_points_truncated: themes.map_points_truncated,
    }
}

pub(crate) fn analyst_decision_kind_to_dto(kind: AnalystDecisionKind) -> AnalystDecisionKindDto {
    match kind {
        AnalystDecisionKind::Confirm => AnalystDecisionKindDto::Confirm,
        AnalystDecisionKind::Reject => AnalystDecisionKindDto::Reject,
        AnalystDecisionKind::Reassign => AnalystDecisionKindDto::Reassign,
    }
}

pub(crate) fn analyst_decision_ack_to_dto(ack: AnalystDecisionAck) -> AnalystDecisionAckDto {
    let decision = ack.decision;
    AnalystDecisionAckDto {
        decision: AnalystDecisionDto {
            vocabulary_id: decision.vocabulary_id,
            concept_uri: decision.concept_uri,
            record_id: decision.record_id,
            chunk_hash: decision.chunk_hash,
            decision: analyst_decision_kind_to_dto(decision.decision),
            target_concept_uri: decision.target_concept_uri,
            at_ms: decision.at_ms,
            note: decision.note,
        },
        decisions_for_concept: ack.decisions_for_concept,
    }
}

pub(crate) fn concept_review_sample_to_dto(
    sample: ConceptReviewSample,
    titles: &HashMap<String, String>,
) -> ConceptReviewSampleDto {
    let title = |source_id: &str| titles.get(source_id).cloned().unwrap_or_default();
    ConceptReviewSampleDto {
        seed: sample.seed.to_string(),
        requested: sample.requested,
        drawn: sample.drawn,
        eligible: sample.eligible,
        passages: sample
            .passages
            .into_iter()
            .map(|hit| VocabularyConceptPassageDto {
                confidence: hit.confidence,
                passage: passage_to_dto(hit.passage, &title),
                chunk_hash: hit.chunk_hash,
                original_concept_uri: hit.original_concept_uri,
                decision: hit.decision.map(analyst_decision_kind_to_dto),
                stance: None,
            })
            .collect(),
        precision: sample
            .precision
            .map(|precision| ConceptPrecisionEstimateDto {
                confirmed: precision.confirmed,
                reviewed: precision.reviewed,
                estimate: precision.estimate,
                lower: precision.lower,
                upper: precision.upper,
            }),
    }
}

pub(crate) fn passage_to_dto(
    passage: ThemePassage,
    title: &impl Fn(&str) -> String,
) -> ThemePassageDto {
    ThemePassageDto {
        title: title(&passage.source_id),
        chunk_id: passage.chunk_id,
        source_id: passage.source_id,
        source_position: passage.source_position,
        section_path: passage.section_path,
        provenance: passage.provenance,
        excerpt: passage.excerpt,
    }
}

pub(super) fn themes_to_dto(
    themes: CorpusThemes,
    titles: &HashMap<String, String>,
    concept_labels: &HashMap<String, String>,
) -> CorpusThemesDto {
    let title = |source_id: &str| titles.get(source_id).cloned().unwrap_or_default();
    CorpusThemesDto {
        index_revision: themes.index_revision,
        fingerprint: themes.fingerprint,
        algorithm_version: themes.algorithm_version,
        model_id: themes.model_tag,
        chunk_count: themes.chunk_count,
        document_count: themes.document_count,
        sampled: themes.sampled,
        incremental: themes.incremental,
        themes: themes
            .themes
            .into_iter()
            .map(|theme| theme_to_dto(theme, &title, concept_labels))
            .collect(),
        no_theme: no_theme_to_dto(themes.no_theme, &title),
        document_mixtures: themes
            .document_mixtures
            .into_iter()
            .map(|mixture| mixture_to_dto(mixture, &title))
            .collect(),
        mixtures_truncated: themes.mixtures_truncated,
        map_points: themes
            .map_points
            .into_iter()
            .map(|point| ThemeMapPointDto {
                x: point.x,
                y: point.y,
                theme: point.theme,
                passage: passage_to_dto(point.passage, &title),
            })
            .collect(),
        map_sampled: themes.map_sampled,
        response_truncated: themes.response_truncated,
        map_points_truncated: themes.map_points_truncated,
    }
}

fn theme_to_dto(
    theme: Theme,
    title: &impl Fn(&str) -> String,
    concept_labels: &HashMap<String, String>,
) -> CorpusThemeDto {
    CorpusThemeDto {
        id: theme.id,
        chunk_count: theme.chunk_count,
        document_count: theme.document_count,
        share: theme.share,
        keywords: theme
            .keywords
            .into_iter()
            .map(|keyword| ThemeKeywordDto {
                term: keyword.term,
                score: keyword.score,
            })
            .collect(),
        passages: theme
            .passages
            .into_iter()
            .map(|passage| passage_to_dto(passage, title))
            .collect(),
        concepts: theme
            .concepts
            .into_iter()
            .map(|concept| ThemeConceptDto {
                label: concept_labels.get(&concept.concept_id).cloned(),
                concept_id: concept.concept_id,
                chunk_count: concept.chunk_count,
            })
            .collect(),
    }
}

fn no_theme_to_dto(no_theme: NoTheme, title: &impl Fn(&str) -> String) -> NoThemeDto {
    NoThemeDto {
        chunk_count: no_theme.chunk_count,
        document_count: no_theme.document_count,
        share: no_theme.share,
        passages: no_theme
            .passages
            .into_iter()
            .map(|passage| passage_to_dto(passage, title))
            .collect(),
    }
}

fn mixture_to_dto(
    mixture: DocumentThemeMixture,
    title: &impl Fn(&str) -> String,
) -> DocumentThemeMixtureDto {
    DocumentThemeMixtureDto {
        title: title(&mixture.source_id),
        source_id: mixture.source_id,
        chunk_count: mixture.chunk_count,
        shares: mixture
            .shares
            .into_iter()
            .map(|share| ThemeShareDto {
                theme: share.theme,
                chunk_count: share.chunk_count,
                share: share.share,
            })
            .collect(),
    }
}
