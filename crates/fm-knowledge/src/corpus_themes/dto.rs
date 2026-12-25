use std::collections::HashMap;

use fm_semantic_worker::vocabulary_themes::VocabularyThemes;
use fm_transport_dto::{
    ThemePassageDto, VocabularyConceptPassageDto, VocabularyConceptThemeDto, VocabularyMapPointDto,
    VocabularyThemesDto,
};

use super::ThemePassage;
use crate::semantic_vocabulary::{SkosConcept, Vocabulary};

/// Preferred label: Dutch first (the police use case), then English, then any.
fn concept_label(concept: &SkosConcept) -> String {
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
