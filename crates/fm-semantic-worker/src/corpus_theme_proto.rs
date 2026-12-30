//! Typed protobuf projections and stream assembly for corpus-theme IPC.
//!
//! The legacy JSON wire model remains in `corpus_theme_ipc`. This module is the
//! new path: requests and responses are protobuf messages, and large repeated
//! fields are carried as ordered response pages rather than thinned.

use fm_semantic_protocol::v1;
use prost::Message;

use crate::corpus_theme_ipc::{ThemeFailure, ThemeRequest, ThemeResponse, ThemeWireError};
use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::{
    CorpusThemeConfig, CorpusThemes, DocumentThemeMixture, MapPoint, NoTheme, Theme, ThemeConcept,
    ThemeKeyword, ThemePassage, ThemeShare,
};
use crate::vocabulary_labelling::{
    ConceptLexicalLabel, ConceptVector, ConceptVectorKind, LabellingConfig, LabellingOutcome,
};
#[cfg(test)]
use crate::vocabulary_themes::ConceptPassage;
use crate::vocabulary_themes::{
    ConceptMapPoint, ConceptTheme, VocabularyConceptNode, VocabularyThemeConfig, VocabularyThemes,
};

mod analyst;
use analyst::{concept_passage_from_wire, concept_passage_to_wire};

fn malformed<T>() -> Result<T, ThemeWireError> {
    Err(ThemeWireError::Malformed)
}

fn required<T>(value: Option<T>) -> Result<T, ThemeWireError> {
    value.ok_or(ThemeWireError::Malformed)
}

fn usize_from_wire(value: u64) -> Result<usize, ThemeWireError> {
    usize::try_from(value).map_err(|_| ThemeWireError::Malformed)
}

fn usize_to_wire(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

fn scope_to_wire(scope: &CorpusScope) -> v1::ThemeScope {
    v1::ThemeScope {
        tenant_id: scope.tenant_id.clone(),
        library_id: scope.library_id.clone(),
        source_ids: scope.source_ids.clone(),
        facet_filters: scope
            .facet_filters
            .iter()
            .map(crate::facet_filter::facet_filter_to_wire)
            .collect(),
    }
}

fn scope_from_wire(scope: v1::ThemeScope) -> Result<CorpusScope, ThemeWireError> {
    Ok(CorpusScope {
        tenant_id: scope.tenant_id,
        library_id: scope.library_id,
        source_ids: scope.source_ids,
        facet_filters: scope
            .facet_filters
            .into_iter()
            .map(crate::facet_filter::facet_filter_from_wire)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| ThemeWireError::Malformed)?,
    })
}

fn config_to_wire(config: &CorpusThemeConfig) -> v1::CorpusThemeConfig {
    v1::CorpusThemeConfig {
        seed: config.seed,
        min_themes: usize_to_wire(config.min_themes),
        max_themes: usize_to_wire(config.max_themes),
        max_iterations: usize_to_wire(config.max_iterations),
        min_chunks: usize_to_wire(config.min_chunks),
        max_fit_chunks: usize_to_wire(config.max_fit_chunks),
        min_theme_chunks: usize_to_wire(config.min_theme_chunks),
        outlier_sigma: config.outlier_sigma,
        keywords_per_theme: usize_to_wire(config.keywords_per_theme),
        passages_per_theme: usize_to_wire(config.passages_per_theme),
        max_document_mixtures: usize_to_wire(config.max_document_mixtures),
        max_map_points: usize_to_wire(config.max_map_points),
        incremental_max_change: config.incremental_max_change,
    }
}

fn config_from_wire(config: v1::CorpusThemeConfig) -> Result<CorpusThemeConfig, ThemeWireError> {
    Ok(CorpusThemeConfig {
        seed: config.seed,
        min_themes: usize_from_wire(config.min_themes)?,
        max_themes: usize_from_wire(config.max_themes)?,
        max_iterations: usize_from_wire(config.max_iterations)?,
        min_chunks: usize_from_wire(config.min_chunks)?,
        max_fit_chunks: usize_from_wire(config.max_fit_chunks)?,
        min_theme_chunks: usize_from_wire(config.min_theme_chunks)?,
        outlier_sigma: config.outlier_sigma,
        keywords_per_theme: usize_from_wire(config.keywords_per_theme)?,
        passages_per_theme: usize_from_wire(config.passages_per_theme)?,
        max_document_mixtures: usize_from_wire(config.max_document_mixtures)?,
        max_map_points: usize_from_wire(config.max_map_points)?,
        incremental_max_change: config.incremental_max_change,
    })
}

fn vocabulary_config_to_wire(config: &VocabularyThemeConfig) -> v1::VocabularyThemeConfig {
    v1::VocabularyThemeConfig {
        min_confidence: config.min_confidence,
        passages_per_concept: usize_to_wire(config.passages_per_concept),
        sources_per_concept: usize_to_wire(config.sources_per_concept),
    }
}

fn vocabulary_config_from_wire(
    config: v1::VocabularyThemeConfig,
) -> Result<VocabularyThemeConfig, ThemeWireError> {
    Ok(VocabularyThemeConfig {
        min_confidence: config.min_confidence,
        passages_per_concept: usize_from_wire(config.passages_per_concept)?,
        sources_per_concept: usize_from_wire(config.sources_per_concept)?,
    })
}

fn concept_vector_kind_to_wire(kind: ConceptVectorKind) -> i32 {
    match kind {
        ConceptVectorKind::PrefLabel => v1::ConceptVectorKind::PrefLabel as i32,
        ConceptVectorKind::AltLabel => v1::ConceptVectorKind::AltLabel as i32,
        ConceptVectorKind::Definition => v1::ConceptVectorKind::Definition as i32,
        ConceptVectorKind::Example => v1::ConceptVectorKind::Example as i32,
        ConceptVectorKind::NegativeExample => v1::ConceptVectorKind::NegativeExample as i32,
    }
}

fn concept_vector_kind_from_wire(value: i32) -> Result<ConceptVectorKind, ThemeWireError> {
    match v1::ConceptVectorKind::try_from(value).map_err(|_| ThemeWireError::Malformed)? {
        // Unspecified is the legacy single-positive-vector representation.
        v1::ConceptVectorKind::Unspecified | v1::ConceptVectorKind::PrefLabel => {
            Ok(ConceptVectorKind::PrefLabel)
        }
        v1::ConceptVectorKind::AltLabel => Ok(ConceptVectorKind::AltLabel),
        v1::ConceptVectorKind::Definition => Ok(ConceptVectorKind::Definition),
        v1::ConceptVectorKind::Example => Ok(ConceptVectorKind::Example),
        v1::ConceptVectorKind::NegativeExample => Ok(ConceptVectorKind::NegativeExample),
    }
}

fn labelling_config_to_wire(config: &LabellingConfig) -> v1::LabellingConfig {
    v1::LabellingConfig {
        spread_factor: config.spread_factor,
        min_score: config.min_score,
        max_concepts_per_chunk: usize_to_wire(config.max_concepts_per_chunk),
        lexical_fuzzy_distance: u32::from(config.lexical_fuzzy_distance),
    }
}

fn labelling_config_from_wire(
    config: v1::LabellingConfig,
) -> Result<LabellingConfig, ThemeWireError> {
    Ok(LabellingConfig {
        spread_factor: config.spread_factor,
        min_score: config.min_score,
        max_concepts_per_chunk: usize_from_wire(config.max_concepts_per_chunk)?,
        lexical_fuzzy_distance: u8::try_from(config.lexical_fuzzy_distance)
            .map_err(|_| ThemeWireError::Malformed)?,
    })
}

/// Converts a request to the new envelope, or returns `None` for operations
/// that intentionally remain on the legacy JSON compatibility path.
pub(crate) fn request_to_wire(
    request: &ThemeRequest,
    session: v1::SessionContext,
    request_id: String,
) -> Option<v1::CorpusThemesRequest> {
    let mut wire = v1::CorpusThemesRequest {
        session: Some(session),
        request_id,
        ..Default::default()
    };
    match request {
        ThemeRequest::Analyze { scope, config } => {
            wire.analyze = Some(v1::ThemeAnalyzeRequest {
                scope: Some(scope_to_wire(scope)),
                config: Some(config_to_wire(config)),
            });
        }
        ThemeRequest::Concepts {
            scope,
            vocabulary_id,
            hierarchy,
            config,
        } => {
            wire.concept_themes = Some(v1::ConceptThemesRequest {
                scope: Some(scope_to_wire(scope)),
                vocabulary_id: vocabulary_id.clone(),
                hierarchy: hierarchy
                    .iter()
                    .map(|node| v1::VocabularyConceptNode {
                        uri: node.uri.clone(),
                        broader: node.broader.clone(),
                    })
                    .collect(),
                config: Some(vocabulary_config_to_wire(config)),
            });
        }
        ThemeRequest::LabelConcepts {
            scope,
            vocabulary_id,
            request_digest,
            concepts,
            lexical_labels,
            config,
        } => {
            wire.label_concepts = Some(v1::LabelConceptsRequest {
                scope: Some(scope_to_wire(scope)),
                vocabulary_id: vocabulary_id.clone(),
                request_digest: request_digest.clone(),
                concepts: concepts
                    .iter()
                    .map(|concept| v1::ConceptVector {
                        uri: concept.uri.clone(),
                        vector: concept.vector.clone(),
                        kind: concept_vector_kind_to_wire(concept.kind),
                        text: concept.text.clone(),
                    })
                    .collect(),
                lexical_labels: lexical_labels
                    .iter()
                    .map(|label| v1::ConceptLexicalLabel {
                        uri: label.uri.clone(),
                        text: label.text.clone(),
                    })
                    .collect(),
                config: Some(labelling_config_to_wire(config)),
            });
        }
        ThemeRequest::Status { .. }
        | ThemeRequest::Sources { .. }
        | ThemeRequest::RecordAnalystDecision { .. }
        | ThemeRequest::AnalystExamples { .. }
        | ThemeRequest::ConceptReviewSample { .. }
        | ThemeRequest::Gaps { .. }
        | ThemeRequest::ConceptVectorsStored { .. }
        | ThemeRequest::StoreConceptVectors { .. }
        | ThemeRequest::ChunkEvidence { .. }
        | ThemeRequest::ConceptAnalysis { .. }
        | ThemeRequest::ConceptRecords { .. } => return None,
    }
    Some(wire)
}

/// Decodes exactly one typed operation from an envelope. `Ok(None)` means the
/// envelope is the legacy JSON form and should be handled by the old decoder.
pub(crate) fn request_from_wire(
    request: &v1::CorpusThemesRequest,
) -> Result<Option<ThemeRequest>, ThemeWireError> {
    let typed = [
        request.analyze.is_some(),
        request.concept_themes.is_some(),
        request.label_concepts.is_some(),
    ]
    .into_iter()
    .filter(|present| *present)
    .count();
    if typed > 1 || (typed > 0 && !request.payload.is_empty()) {
        return malformed();
    }
    if let Some(request) = &request.analyze {
        return Ok(Some(ThemeRequest::Analyze {
            scope: scope_from_wire(required(request.scope.clone())?)?,
            config: config_from_wire(required(request.config)?)?,
        }));
    }
    if let Some(request) = &request.concept_themes {
        return Ok(Some(ThemeRequest::Concepts {
            scope: scope_from_wire(required(request.scope.clone())?)?,
            vocabulary_id: request.vocabulary_id.clone(),
            hierarchy: request
                .hierarchy
                .iter()
                .map(|node| VocabularyConceptNode {
                    uri: node.uri.clone(),
                    broader: node.broader.clone(),
                })
                .collect(),
            config: vocabulary_config_from_wire(required(request.config)?)?,
        }));
    }
    if let Some(request) = &request.label_concepts {
        return Ok(Some(ThemeRequest::LabelConcepts {
            scope: scope_from_wire(required(request.scope.clone())?)?,
            vocabulary_id: request.vocabulary_id.clone(),
            request_digest: request.request_digest.clone(),
            concepts: request
                .concepts
                .iter()
                .map(|concept| {
                    Ok(ConceptVector {
                        uri: concept.uri.clone(),
                        kind: concept_vector_kind_from_wire(concept.kind)?,
                        text: concept.text.clone(),
                        vector: concept.vector.clone(),
                    })
                })
                .collect::<Result<Vec<_>, ThemeWireError>>()?,
            lexical_labels: request
                .lexical_labels
                .iter()
                .map(|label| ConceptLexicalLabel {
                    uri: label.uri.clone(),
                    text: label.text.clone(),
                })
                .collect(),
            config: labelling_config_from_wire(required(request.config)?)?,
        }));
    }
    if typed == 0 && request.payload.is_empty() {
        return malformed();
    }
    Ok(None)
}

fn passage_to_wire(passage: ThemePassage) -> v1::ThemePassage {
    v1::ThemePassage {
        chunk_id: passage.chunk_id,
        document_id: passage.document_id,
        source_id: passage.source_id,
        source_position: passage.source_position,
        section_path: passage.section_path,
        provenance: passage.provenance,
        excerpt: passage.excerpt,
        distance: passage.distance,
    }
}

fn passage_from_wire(passage: v1::ThemePassage) -> ThemePassage {
    ThemePassage {
        chunk_id: passage.chunk_id,
        document_id: passage.document_id,
        source_id: passage.source_id,
        source_position: passage.source_position,
        section_path: passage.section_path,
        provenance: passage.provenance,
        excerpt: passage.excerpt,
        distance: passage.distance,
    }
}

fn keyword_to_wire(keyword: ThemeKeyword) -> v1::ThemeKeyword {
    v1::ThemeKeyword {
        term: keyword.term,
        score: keyword.score,
    }
}

fn keyword_from_wire(keyword: v1::ThemeKeyword) -> ThemeKeyword {
    ThemeKeyword {
        term: keyword.term,
        score: keyword.score,
    }
}

fn theme_to_wire(theme: Theme) -> v1::Theme {
    v1::Theme {
        id: theme.id,
        chunk_count: theme.chunk_count,
        document_count: theme.document_count,
        share: theme.share,
        keywords: theme.keywords.into_iter().map(keyword_to_wire).collect(),
        passages: theme.passages.into_iter().map(passage_to_wire).collect(),
        concepts: theme
            .concepts
            .into_iter()
            .map(|concept| v1::ThemeConcept {
                concept_id: concept.concept_id,
                chunk_count: concept.chunk_count,
            })
            .collect(),
    }
}

fn theme_from_wire(theme: v1::Theme) -> Theme {
    Theme {
        id: theme.id,
        chunk_count: theme.chunk_count,
        document_count: theme.document_count,
        share: theme.share,
        keywords: theme.keywords.into_iter().map(keyword_from_wire).collect(),
        passages: theme.passages.into_iter().map(passage_from_wire).collect(),
        concepts: theme
            .concepts
            .into_iter()
            .map(|concept| ThemeConcept {
                concept_id: concept.concept_id,
                chunk_count: concept.chunk_count,
            })
            .collect(),
    }
}

fn no_theme_to_wire(no_theme: NoTheme) -> v1::NoTheme {
    v1::NoTheme {
        chunk_count: no_theme.chunk_count,
        document_count: no_theme.document_count,
        share: no_theme.share,
        passages: no_theme.passages.into_iter().map(passage_to_wire).collect(),
    }
}

fn no_theme_from_wire(no_theme: v1::NoTheme) -> NoTheme {
    NoTheme {
        chunk_count: no_theme.chunk_count,
        document_count: no_theme.document_count,
        share: no_theme.share,
        passages: no_theme
            .passages
            .into_iter()
            .map(passage_from_wire)
            .collect(),
    }
}

fn share_to_wire(share: ThemeShare) -> v1::ThemeShare {
    v1::ThemeShare {
        theme: share.theme,
        chunk_count: share.chunk_count,
        share: share.share,
    }
}

fn share_from_wire(share: v1::ThemeShare) -> ThemeShare {
    ThemeShare {
        theme: share.theme,
        chunk_count: share.chunk_count,
        share: share.share,
    }
}

fn mixture_to_wire(mixture: DocumentThemeMixture) -> v1::DocumentThemeMixture {
    v1::DocumentThemeMixture {
        document_id: mixture.document_id,
        source_id: mixture.source_id,
        chunk_count: mixture.chunk_count,
        shares: mixture.shares.into_iter().map(share_to_wire).collect(),
    }
}

fn mixture_from_wire(mixture: v1::DocumentThemeMixture) -> DocumentThemeMixture {
    DocumentThemeMixture {
        document_id: mixture.document_id,
        source_id: mixture.source_id,
        chunk_count: mixture.chunk_count,
        shares: mixture.shares.into_iter().map(share_from_wire).collect(),
    }
}

fn map_point_to_wire(point: MapPoint) -> v1::ThemeMapPoint {
    v1::ThemeMapPoint {
        x: point.x,
        y: point.y,
        theme: point.theme,
        passage: Some(passage_to_wire(point.passage)),
    }
}

fn map_point_from_wire(point: v1::ThemeMapPoint) -> Result<MapPoint, ThemeWireError> {
    Ok(MapPoint {
        x: point.x,
        y: point.y,
        theme: point.theme,
        passage: passage_from_wire(required(point.passage)?),
    })
}

fn themes_to_wire(themes: CorpusThemes) -> v1::ThemeAnalyzeResponse {
    v1::ThemeAnalyzeResponse {
        algorithm_version: themes.algorithm_version,
        model_tag: themes.model_tag,
        index_revision: themes.index_revision,
        fingerprint: themes.fingerprint,
        chunk_count: themes.chunk_count,
        document_count: themes.document_count,
        sampled: themes.sampled,
        fitted_chunks: themes.fitted_chunks,
        themes: themes.themes.into_iter().map(theme_to_wire).collect(),
        no_theme: Some(no_theme_to_wire(themes.no_theme)),
        document_mixtures: themes
            .document_mixtures
            .into_iter()
            .map(mixture_to_wire)
            .collect(),
        mixtures_truncated: themes.mixtures_truncated,
        map_points: themes
            .map_points
            .into_iter()
            .map(map_point_to_wire)
            .collect(),
        map_sampled: themes.map_sampled,
        centroids_recomputed: themes.centroids_recomputed,
        centroids_reused: themes.centroids_reused,
        from_cache: themes.from_cache,
        incremental: themes.incremental,
    }
}

fn themes_from_wire(themes: v1::ThemeAnalyzeResponse) -> Result<CorpusThemes, ThemeWireError> {
    Ok(CorpusThemes {
        algorithm_version: themes.algorithm_version,
        model_tag: themes.model_tag,
        index_revision: themes.index_revision,
        fingerprint: themes.fingerprint,
        chunk_count: themes.chunk_count,
        document_count: themes.document_count,
        sampled: themes.sampled,
        fitted_chunks: themes.fitted_chunks,
        themes: themes.themes.into_iter().map(theme_from_wire).collect(),
        no_theme: no_theme_from_wire(required(themes.no_theme)?),
        document_mixtures: themes
            .document_mixtures
            .into_iter()
            .map(mixture_from_wire)
            .collect(),
        mixtures_truncated: themes.mixtures_truncated,
        map_points: themes
            .map_points
            .into_iter()
            .map(map_point_from_wire)
            .collect::<Result<_, _>>()?,
        map_sampled: themes.map_sampled,
        response_truncated: false,
        map_points_truncated: false,
        centroids_recomputed: themes.centroids_recomputed,
        centroids_reused: themes.centroids_reused,
        from_cache: themes.from_cache,
        incremental: themes.incremental,
    })
}

fn concept_theme_to_wire(concept: ConceptTheme) -> v1::ConceptTheme {
    v1::ConceptTheme {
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
            .map(concept_passage_to_wire)
            .collect(),
        source_ids: concept.source_ids,
        sources_truncated: concept.sources_truncated,
    }
}

fn concept_theme_from_wire(concept: v1::ConceptTheme) -> Result<ConceptTheme, ThemeWireError> {
    Ok(ConceptTheme {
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
            .map(concept_passage_from_wire)
            .collect::<Result<_, _>>()?,
        source_ids: concept.source_ids,
        sources_truncated: concept.sources_truncated,
    })
}

fn concept_map_point_to_wire(point: ConceptMapPoint) -> v1::ConceptMapPoint {
    v1::ConceptMapPoint {
        x: point.x,
        y: point.y,
        concept_uri: point.concept_uri,
        passage: Some(passage_to_wire(point.passage)),
    }
}

fn concept_map_point_from_wire(
    point: v1::ConceptMapPoint,
) -> Result<ConceptMapPoint, ThemeWireError> {
    Ok(ConceptMapPoint {
        x: point.x,
        y: point.y,
        concept_uri: point.concept_uri,
        passage: passage_from_wire(required(point.passage)?),
    })
}

fn vocabulary_themes_to_wire(themes: VocabularyThemes) -> v1::ConceptThemesResponse {
    v1::ConceptThemesResponse {
        vocabulary_id: themes.vocabulary_id,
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
            .map(concept_theme_to_wire)
            .collect(),
        map_points: themes
            .map_points
            .into_iter()
            .map(concept_map_point_to_wire)
            .collect(),
        map_sampled: themes.map_sampled,
    }
}

fn vocabulary_themes_from_wire(
    themes: v1::ConceptThemesResponse,
) -> Result<VocabularyThemes, ThemeWireError> {
    Ok(VocabularyThemes {
        vocabulary_id: themes.vocabulary_id,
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
            .map(concept_theme_from_wire)
            .collect::<Result<_, _>>()?,
        map_points: themes
            .map_points
            .into_iter()
            .map(concept_map_point_from_wire)
            .collect::<Result<_, _>>()?,
        map_sampled: themes.map_sampled,
        response_truncated: false,
        map_points_truncated: false,
    })
}

fn failure_to_wire(failure: ThemeFailure) -> v1::ThemeFailure {
    use v1::theme_failure::Kind;
    let kind = match failure {
        ThemeFailure::ProfileTooWeak { model_id } => {
            Kind::ProfileTooWeak(v1::ThemeProfileTooWeak { model_id })
        }
        ThemeFailure::ProfileMismatch => Kind::ProfileMismatch(v1::ThemeFailureMarker {}),
        ThemeFailure::EmptyScope => Kind::EmptyScope(v1::ThemeFailureMarker {}),
        ThemeFailure::InsufficientContent { chunks } => {
            Kind::InsufficientContent(v1::ThemeInsufficientContent { chunks })
        }
        ThemeFailure::InvalidConfiguration => Kind::InvalidConfiguration(v1::ThemeFailureMarker {}),
        ThemeFailure::InvalidEmbeddings => Kind::InvalidEmbeddings(v1::ThemeFailureMarker {}),
        ThemeFailure::ThemesStale => Kind::ThemesStale(v1::ThemeFailureMarker {}),
        ThemeFailure::CorruptRun => Kind::CorruptRun(v1::ThemeFailureMarker {}),
        ThemeFailure::IndexNotBuilt => Kind::IndexNotBuilt(v1::ThemeFailureMarker {}),
        ThemeFailure::Other => Kind::Other(v1::ThemeFailureMarker {}),
        ThemeFailure::InvalidFacetFilter => Kind::InvalidFacetFilter(v1::ThemeFailureMarker {}),
    };
    v1::ThemeFailure { kind: Some(kind) }
}

fn failure_from_wire(failure: v1::ThemeFailure) -> Result<ThemeFailure, ThemeWireError> {
    use v1::theme_failure::Kind;
    Ok(match required(failure.kind)? {
        Kind::ProfileTooWeak(failure) => ThemeFailure::ProfileTooWeak {
            model_id: failure.model_id,
        },
        Kind::ProfileMismatch(_) => ThemeFailure::ProfileMismatch,
        Kind::EmptyScope(_) => ThemeFailure::EmptyScope,
        Kind::InsufficientContent(failure) => ThemeFailure::InsufficientContent {
            chunks: failure.chunks,
        },
        Kind::InvalidConfiguration(_) => ThemeFailure::InvalidConfiguration,
        Kind::InvalidEmbeddings(_) => ThemeFailure::InvalidEmbeddings,
        Kind::ThemesStale(_) => ThemeFailure::ThemesStale,
        Kind::CorruptRun(_) => ThemeFailure::CorruptRun,
        Kind::IndexNotBuilt(_) => ThemeFailure::IndexNotBuilt,
        Kind::Other(_) => ThemeFailure::Other,
        Kind::InvalidFacetFilter(_) => ThemeFailure::InvalidFacetFilter,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ThemeResponseSection {
    Base,
    Themes,
    DocumentMixtures,
    Concepts,
    MapPoints,
    Single,
}

pub(crate) struct ThemeResponsePageFrame {
    pub(crate) section: ThemeResponseSection,
    pub(crate) page: v1::ThemeResponsePage,
}

pub(crate) struct ThemeResponsePages {
    pub(crate) kind: v1::ThemeResponseKind,
    pub(crate) pages: Vec<ThemeResponsePageFrame>,
}

pub(crate) struct BoundedThemePages {
    pub(crate) page_count: u64,
    pub(crate) pages: Vec<ThemeResponsePageFrame>,
    pub(crate) truncated: bool,
    pub(crate) non_sampleable_truncated: bool,
    pub(crate) map_points_truncated: bool,
}

/// Applies the stream budget to ordered response pages. The first omitted page
/// and all following pages are reported by section, so a map-only omission can
/// be returned as an explicitly partial result while any other omission is
/// rejected by the assembler.
pub(crate) fn bound_pages(
    pages: Vec<ThemeResponsePageFrame>,
    consumed: u64,
    maximum: u64,
    reserve: u64,
    frame_bytes: impl Fn(&ThemeResponsePageFrame) -> u64,
) -> BoundedThemePages {
    let page_count = u64::try_from(pages.len()).unwrap_or(u64::MAX);
    let mut bounded = BoundedThemePages {
        page_count,
        pages: Vec::new(),
        truncated: false,
        non_sampleable_truncated: false,
        map_points_truncated: false,
    };
    let mut consumed = consumed;
    let mut pages = pages.into_iter().peekable();
    while let Some(frame) = pages.next() {
        let bytes = frame_bytes(&frame);
        if consumed.saturating_add(bytes).saturating_add(reserve) > maximum {
            bounded.truncated = true;
            for omitted in std::iter::once(frame).chain(pages) {
                match omitted.section {
                    ThemeResponseSection::MapPoints => bounded.map_points_truncated = true,
                    _ => bounded.non_sampleable_truncated = true,
                }
            }
            break;
        }
        consumed = consumed.saturating_add(bytes);
        bounded.pages.push(frame);
    }
    bounded
}

fn page(payload: v1::theme_response_page::Payload) -> v1::ThemeResponsePage {
    v1::ThemeResponsePage {
        payload: Some(payload),
    }
}

fn page_frame(
    section: ThemeResponseSection,
    page: v1::ThemeResponsePage,
) -> ThemeResponsePageFrame {
    ThemeResponsePageFrame { section, page }
}

fn frame_size(page: &v1::ThemeResponsePage) -> usize {
    v1::ServerFrame {
        correlation_id: u64::MAX,
        payload: Some(v1::server_frame::Payload::ThemeEvent(v1::ThemeEvent {
            payload: Some(v1::theme_event::Payload::Page(page.clone())),
        })),
    }
    .encoded_len()
}

fn check_page(page: &v1::ThemeResponsePage, maximum: usize) -> Result<(), ThemeWireError> {
    if frame_size(page) > maximum {
        Err(ThemeWireError::ResponseTooLarge { maximum })
    } else {
        Ok(())
    }
}

/// Splits items without cloning them while measuring. The reserve covers the
/// outer oneof/message tags and length varints; `check_page` verifies the exact
/// encoded frame before it is sent. An individual nested entry that exceeds the
/// payload budget is an error, not a candidate for silent omission.
fn chunks_by_size<T: Message>(
    items: Vec<T>,
    maximum: usize,
) -> Result<Vec<Vec<T>>, ThemeWireError> {
    let payload_maximum = maximum.saturating_sub(256);
    if payload_maximum == 0 {
        return Err(ThemeWireError::ResponseTooLarge { maximum });
    }
    let mut chunks = Vec::new();
    let mut current = Vec::new();
    let mut current_bytes = 0_usize;
    for item in items {
        let item_bytes = item.encoded_len().saturating_add(16);
        if item_bytes > payload_maximum {
            return Err(ThemeWireError::ResponseTooLarge { maximum });
        }
        if !current.is_empty() && current_bytes.saturating_add(item_bytes) > payload_maximum {
            chunks.push(std::mem::take(&mut current));
            current_bytes = 0;
        }
        current_bytes = current_bytes.saturating_add(item_bytes);
        current.push(item);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    Ok(chunks)
}

fn analyze_pages(
    mut response: v1::ThemeAnalyzeResponse,
    maximum: usize,
) -> Result<Vec<ThemeResponsePageFrame>, ThemeWireError> {
    let themes = std::mem::take(&mut response.themes);
    let mixtures = std::mem::take(&mut response.document_mixtures);
    let points = std::mem::take(&mut response.map_points);
    let base = page(v1::theme_response_page::Payload::Analyze(response));
    check_page(&base, maximum)?;
    let mut pages = vec![page_frame(ThemeResponseSection::Base, base)];
    for chunk in chunks_by_size(themes, maximum)? {
        let fragment = v1::ThemeAnalyzeResponse {
            themes: chunk,
            ..Default::default()
        };
        let fragment = page(v1::theme_response_page::Payload::Analyze(fragment));
        check_page(&fragment, maximum)?;
        pages.push(page_frame(ThemeResponseSection::Themes, fragment));
    }
    for chunk in chunks_by_size(mixtures, maximum)? {
        let fragment = v1::ThemeAnalyzeResponse {
            document_mixtures: chunk,
            ..Default::default()
        };
        let fragment = page(v1::theme_response_page::Payload::Analyze(fragment));
        check_page(&fragment, maximum)?;
        pages.push(page_frame(ThemeResponseSection::DocumentMixtures, fragment));
    }
    for chunk in chunks_by_size(points, maximum)? {
        let fragment = v1::ThemeAnalyzeResponse {
            map_points: chunk,
            ..Default::default()
        };
        let fragment = page(v1::theme_response_page::Payload::Analyze(fragment));
        check_page(&fragment, maximum)?;
        pages.push(page_frame(ThemeResponseSection::MapPoints, fragment));
    }
    Ok(pages)
}

fn concept_pages(
    mut response: v1::ConceptThemesResponse,
    maximum: usize,
) -> Result<Vec<ThemeResponsePageFrame>, ThemeWireError> {
    let concepts = std::mem::take(&mut response.concepts);
    let points = std::mem::take(&mut response.map_points);
    let base = page(v1::theme_response_page::Payload::ConceptThemes(response));
    check_page(&base, maximum)?;
    let mut pages = vec![page_frame(ThemeResponseSection::Base, base)];
    for chunk in chunks_by_size(concepts, maximum)? {
        let fragment = v1::ConceptThemesResponse {
            concepts: chunk,
            ..Default::default()
        };
        let fragment = page(v1::theme_response_page::Payload::ConceptThemes(fragment));
        check_page(&fragment, maximum)?;
        pages.push(page_frame(ThemeResponseSection::Concepts, fragment));
    }
    for chunk in chunks_by_size(points, maximum)? {
        let fragment = v1::ConceptThemesResponse {
            map_points: chunk,
            ..Default::default()
        };
        let fragment = page(v1::theme_response_page::Payload::ConceptThemes(fragment));
        check_page(&fragment, maximum)?;
        pages.push(page_frame(ThemeResponseSection::MapPoints, fragment));
    }
    Ok(pages)
}

/// Converts a typed response into an ordered sequence of bounded pages. The
/// first page carries scalar fields and `no_theme`; subsequent pages carry only
/// repeated-field fragments.
pub(crate) fn response_to_pages(
    response: ThemeResponse,
    maximum: usize,
) -> Result<ThemeResponsePages, ThemeWireError> {
    match response {
        ThemeResponse::Themes(themes) => Ok(ThemeResponsePages {
            kind: v1::ThemeResponseKind::Analyze,
            pages: analyze_pages(themes_to_wire(*themes), maximum)?,
        }),
        ThemeResponse::Concepts(themes) => Ok(ThemeResponsePages {
            kind: v1::ThemeResponseKind::ConceptThemes,
            pages: concept_pages(vocabulary_themes_to_wire(*themes), maximum)?,
        }),
        ThemeResponse::Labelled(outcome) => {
            let response = page(v1::theme_response_page::Payload::LabelConcepts(
                v1::LabelConceptsResponse {
                    generation: outcome.generation,
                    unchanged: outcome.unchanged,
                    chunks: outcome.chunks,
                    annotations: outcome.annotations,
                    matched_concepts: outcome.matched_concepts,
                    labelled: outcome.labelled,
                },
            ));
            check_page(&response, maximum)?;
            Ok(ThemeResponsePages {
                kind: v1::ThemeResponseKind::LabelConcepts,
                pages: vec![page_frame(ThemeResponseSection::Single, response)],
            })
        }
        ThemeResponse::Failure(failure) => {
            let response = page(v1::theme_response_page::Payload::Failure(failure_to_wire(
                failure,
            )));
            check_page(&response, maximum)?;
            Ok(ThemeResponsePages {
                kind: v1::ThemeResponseKind::Failure,
                pages: vec![page_frame(ThemeResponseSection::Single, response)],
            })
        }
        ThemeResponse::Status(_)
        | ThemeResponse::Sources(_)
        | ThemeResponse::AnalystDecision(_)
        | ThemeResponse::AnalystExamples(_)
        | ThemeResponse::ConceptReviewSample(_)
        | ThemeResponse::Gaps(_)
        | ThemeResponse::VectorsStored(_)
        | ThemeResponse::Evidence(_)
        | ThemeResponse::Analysis(_)
        | ThemeResponse::Records(_) => malformed(),
    }
}

fn merge_analyze(pages: Vec<v1::ThemeResponsePage>) -> Result<ThemeResponse, ThemeWireError> {
    let mut pages = pages.into_iter();
    let first = pages.next().ok_or(ThemeWireError::Malformed)?;
    let Some(v1::theme_response_page::Payload::Analyze(mut merged)) = first.payload else {
        return malformed();
    };
    for fragment in pages {
        let Some(v1::theme_response_page::Payload::Analyze(fragment)) = fragment.payload else {
            return malformed();
        };
        merged.themes.extend(fragment.themes);
        merged.document_mixtures.extend(fragment.document_mixtures);
        merged.map_points.extend(fragment.map_points);
    }
    themes_from_wire(merged).map(|themes| ThemeResponse::Themes(Box::new(themes)))
}

fn merge_concepts(pages: Vec<v1::ThemeResponsePage>) -> Result<ThemeResponse, ThemeWireError> {
    let mut pages = pages.into_iter();
    let first = pages.next().ok_or(ThemeWireError::Malformed)?;
    let Some(v1::theme_response_page::Payload::ConceptThemes(mut merged)) = first.payload else {
        return malformed();
    };
    for fragment in pages {
        let Some(v1::theme_response_page::Payload::ConceptThemes(fragment)) = fragment.payload
        else {
            return malformed();
        };
        merged.concepts.extend(fragment.concepts);
        merged.map_points.extend(fragment.map_points);
    }
    vocabulary_themes_from_wire(merged).map(|themes| ThemeResponse::Concepts(Box::new(themes)))
}

fn merge_single(
    pages: Vec<v1::ThemeResponsePage>,
    kind: v1::ThemeResponseKind,
) -> Result<ThemeResponse, ThemeWireError> {
    if pages.len() != 1 {
        return malformed();
    }
    match (kind, pages.into_iter().next().and_then(|page| page.payload)) {
        (
            v1::ThemeResponseKind::LabelConcepts,
            Some(v1::theme_response_page::Payload::LabelConcepts(outcome)),
        ) => Ok(ThemeResponse::Labelled(LabellingOutcome {
            generation: outcome.generation,
            unchanged: outcome.unchanged,
            chunks: outcome.chunks,
            annotations: outcome.annotations,
            matched_concepts: outcome.matched_concepts,
            labelled: outcome.labelled,
        })),
        (
            v1::ThemeResponseKind::Failure,
            Some(v1::theme_response_page::Payload::Failure(failure)),
        ) => Ok(ThemeResponse::Failure(failure_from_wire(failure)?)),
        _ => malformed(),
    }
}

#[derive(Default)]
pub(crate) struct ThemeProgressState {
    total: Option<u64>,
    done: u64,
    seen: bool,
}

impl ThemeProgressState {
    pub(crate) fn push(&mut self, value: &v1::ThemeProgress) -> Result<(), ThemeWireError> {
        if value.done > value.total {
            return malformed();
        }
        if let Some(total) = self.total {
            if total != value.total || value.done < self.done {
                return malformed();
            }
        } else {
            self.total = Some(value.total);
        }
        self.done = value.done;
        self.seen = true;
        Ok(())
    }

    pub(crate) fn finish(&self) -> Result<(), ThemeWireError> {
        if self.seen && self.total != Some(self.done) {
            return malformed();
        }
        Ok(())
    }
}

/// Incremental state machine for a typed response stream. `push` is called as
/// each frame arrives, so progress callbacks are not delayed until the end.
#[derive(Default)]
pub(crate) struct ThemeResponseAssembler {
    header: Option<v1::ThemeResponseHeader>,
    pages: Vec<v1::ThemeResponsePage>,
    end: Option<v1::ThemeResponseEnd>,
    progress: ThemeProgressState,
}

impl ThemeResponseAssembler {
    pub(crate) fn push(
        &mut self,
        payload: v1::server_frame::Payload,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), ThemeWireError> {
        if self.end.is_some() {
            return malformed();
        }
        let v1::server_frame::Payload::ThemeEvent(event) = payload else {
            return malformed();
        };
        match event.payload {
            Some(v1::theme_event::Payload::Header(value)) => {
                if self.header.is_some()
                    || !self.pages.is_empty()
                    || self.progress.seen
                    || self.end.is_some()
                {
                    return malformed();
                }
                self.header = Some(value);
            }
            Some(v1::theme_event::Payload::Progress(value)) => {
                if self.header.is_none() || !self.pages.is_empty() {
                    return malformed();
                }
                self.progress.push(&value)?;
                progress(value.done, value.total);
            }
            Some(v1::theme_event::Payload::Page(value)) => {
                let Some(header) = self.header.as_ref() else {
                    return malformed();
                };
                let page_kind = match &value.payload {
                    Some(v1::theme_response_page::Payload::Analyze(_)) => {
                        v1::ThemeResponseKind::Analyze as i32
                    }
                    Some(v1::theme_response_page::Payload::ConceptThemes(_)) => {
                        v1::ThemeResponseKind::ConceptThemes as i32
                    }
                    Some(v1::theme_response_page::Payload::LabelConcepts(_)) => {
                        v1::ThemeResponseKind::LabelConcepts as i32
                    }
                    Some(v1::theme_response_page::Payload::Failure(_)) => {
                        v1::ThemeResponseKind::Failure as i32
                    }
                    None => return malformed(),
                };
                if page_kind != header.kind && page_kind != v1::ThemeResponseKind::Failure as i32 {
                    return malformed();
                }
                self.pages.push(value);
            }
            Some(v1::theme_event::Payload::End(value)) => {
                if self.header.is_none() || self.end.replace(value).is_some() {
                    return malformed();
                }
            }
            None => return malformed(),
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<ThemeResponse, ThemeWireError> {
        let header = required(self.header)?;
        let end = required(self.end)?;
        let mut kind =
            v1::ThemeResponseKind::try_from(header.kind).map_err(|_| ThemeWireError::Malformed)?;
        if kind == v1::ThemeResponseKind::Unspecified {
            return malformed();
        }
        if self.pages.iter().any(|page| {
            matches!(
                &page.payload,
                Some(v1::theme_response_page::Payload::Failure(_))
            )
        }) {
            kind = v1::ThemeResponseKind::Failure;
        }
        if end.non_sampleable_truncated
            || (end.truncated
                && matches!(
                    kind,
                    v1::ThemeResponseKind::LabelConcepts | v1::ThemeResponseKind::Failure
                ))
        {
            return Err(ThemeWireError::ResponseTruncated);
        }
        if end.truncated && !end.map_points_truncated
            || end.map_points_truncated && !end.truncated
            || end.non_sampleable_truncated && !end.truncated
        {
            return malformed();
        }
        let page_count = usize::try_from(end.page_count).map_err(|_| ThemeWireError::Malformed)?;
        if self.pages.is_empty()
            || self.pages.len() > page_count
            || !end.truncated && self.pages.len() != page_count
            || end.map_points_truncated && self.pages.len() >= page_count
        {
            return if end.truncated {
                Err(ThemeWireError::ResponseTruncated)
            } else {
                malformed()
            };
        }
        let pages = self.pages;
        let mut response = match kind {
            v1::ThemeResponseKind::Analyze => merge_analyze(pages)?,
            v1::ThemeResponseKind::ConceptThemes => merge_concepts(pages)?,
            v1::ThemeResponseKind::LabelConcepts | v1::ThemeResponseKind::Failure => {
                merge_single(pages, kind)?
            }
            v1::ThemeResponseKind::Unspecified => return malformed(),
        };
        if !matches!(&response, ThemeResponse::Failure(_)) {
            self.progress.finish()?;
        }
        if end.map_points_truncated {
            match &mut response {
                ThemeResponse::Themes(themes) => {
                    themes.response_truncated = true;
                    themes.map_points_truncated = true;
                }
                ThemeResponse::Concepts(themes) => {
                    themes.response_truncated = true;
                    themes.map_points_truncated = true;
                }
                _ => return malformed(),
            }
        }
        Ok(response)
    }
}

#[cfg(test)]
#[path = "corpus_theme_proto_tests.rs"]
mod phase_a_tests;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::corpus_themes::{DocumentThemeMixture, ThemeShare};
    use crate::vocabulary_themes::{ConceptMapPoint, ConceptPassage, ConceptTheme};

    fn passage(index: usize) -> ThemePassage {
        ThemePassage {
            chunk_id: format!("chunk-{index}"),
            document_id: "document".to_owned(),
            source_id: "source".to_owned(),
            source_position: 0,
            section_path: Vec::new(),
            provenance: String::new(),
            excerpt: "x".repeat(300),
            distance: 0.0,
        }
    }

    fn analysis_response() -> ThemeResponse {
        ThemeResponse::Themes(Box::new(CorpusThemes {
            algorithm_version: "test".to_owned(),
            model_tag: "model".to_owned(),
            index_revision: "revision".to_owned(),
            fingerprint: "fingerprint".to_owned(),
            chunk_count: 8,
            document_count: 1,
            sampled: false,
            fitted_chunks: 8,
            themes: (0..8)
                .map(|id| Theme {
                    id,
                    chunk_count: 1,
                    document_count: 1,
                    share: 0.1,
                    keywords: vec![ThemeKeyword {
                        term: "keyword".to_owned(),
                        score: 0.5,
                    }],
                    passages: vec![passage(id as usize)],
                    concepts: Vec::new(),
                })
                .collect(),
            no_theme: NoTheme {
                chunk_count: 0,
                document_count: 0,
                share: 0.0,
                passages: vec![passage(99)],
            },
            document_mixtures: (0..8)
                .map(|id| DocumentThemeMixture {
                    document_id: format!("document-{id}-{}", "d".repeat(200)),
                    source_id: "source".to_owned(),
                    chunk_count: 1,
                    shares: vec![ThemeShare {
                        theme: Some(id),
                        chunk_count: 1,
                        share: 1.0,
                    }],
                })
                .collect(),
            mixtures_truncated: false,
            map_points: (0..40)
                .map(|index| MapPoint {
                    x: 0.5,
                    y: -0.5,
                    theme: None,
                    passage: passage(index),
                })
                .collect(),
            map_sampled: false,
            response_truncated: false,
            map_points_truncated: false,
            centroids_recomputed: 0,
            centroids_reused: 0,
            from_cache: false,
            incremental: false,
        }))
    }

    fn vocabulary_response() -> ThemeResponse {
        ThemeResponse::Concepts(Box::new(VocabularyThemes {
            vocabulary_id: "topics".to_owned(),
            index_revision: "revision".to_owned(),
            chunk_count: 8,
            document_count: 1,
            matched_chunk_count: 8,
            matched_document_count: 1,
            unmatched_chunk_count: 0,
            labelled: true,
            concepts: (0..8)
                .map(|index| ConceptTheme {
                    concept_uri: format!("urn:concept:{index}"),
                    chunk_count: 1,
                    document_count: 1,
                    own_chunk_count: 1,
                    own_document_count: 1,
                    share: 0.1,
                    max_confidence: 0.9,
                    passages: vec![ConceptPassage {
                        confidence: 0.9,
                        passage: passage(index),
                        chunk_hash: String::new(),
                        original_concept_uri: String::new(),
                        decision: None,
                    }],
                    source_ids: vec!["source".to_owned()],
                    sources_truncated: false,
                })
                .collect(),
            map_points: (0..40)
                .map(|index| ConceptMapPoint {
                    x: 0.5,
                    y: -0.5,
                    concept_uri: Some("urn:concept:0".to_owned()),
                    passage: passage(index),
                })
                .collect(),
            map_sampled: false,
            response_truncated: false,
            map_points_truncated: false,
        }))
    }

    fn server_payload(payload: v1::theme_event::Payload) -> v1::server_frame::Payload {
        v1::server_frame::Payload::ThemeEvent(v1::ThemeEvent {
            payload: Some(payload),
        })
    }

    fn page_len(frame: &ThemeResponsePageFrame) -> u64 {
        u64::try_from(frame_size(&frame.page)).unwrap()
    }

    fn bound_after_first_page_of(
        stream: ThemeResponsePages,
        section: ThemeResponseSection,
    ) -> BoundedThemePages {
        let target = stream
            .pages
            .iter()
            .enumerate()
            .filter(|(_, frame)| frame.section == section)
            .nth(1)
            .map(|(index, _)| index)
            .expect("test response must have multiple pages in each field group");
        let maximum = stream.pages.iter().take(target + 1).map(page_len).sum();
        let bounded = bound_pages(stream.pages, 0, maximum, 0, page_len);
        assert!(bounded.truncated);
        assert_eq!(bounded.pages.len(), target + 1);
        bounded
    }

    fn assemble_bounded(
        kind: v1::ThemeResponseKind,
        bounded: BoundedThemePages,
    ) -> Result<ThemeResponse, ThemeWireError> {
        let mut assembler = ThemeResponseAssembler::default();
        let mut progress = |_, _| {};
        assembler
            .push(
                server_payload(v1::theme_event::Payload::Header(v1::ThemeResponseHeader {
                    kind: kind.into(),
                })),
                &mut progress,
            )
            .unwrap();
        for frame in bounded.pages {
            assembler
                .push(
                    server_payload(v1::theme_event::Payload::Page(frame.page)),
                    &mut progress,
                )
                .unwrap();
        }
        assembler
            .push(
                server_payload(v1::theme_event::Payload::End(v1::ThemeResponseEnd {
                    truncated: bounded.truncated,
                    page_count: bounded.page_count,
                    non_sampleable_truncated: bounded.non_sampleable_truncated,
                    map_points_truncated: bounded.map_points_truncated,
                })),
                &mut progress,
            )
            .unwrap();
        assembler.finish()
    }

    #[test]
    fn progress_before_header_and_non_monotonic_progress_are_rejected() {
        let mut assembler = ThemeResponseAssembler::default();
        let mut progress = |_, _| {};
        assert!(matches!(
            assembler.push(
                server_payload(v1::theme_event::Payload::Progress(v1::ThemeProgress {
                    done: 0,
                    total: 2,
                })),
                &mut progress,
            ),
            Err(ThemeWireError::Malformed)
        ));

        let mut assembler = ThemeResponseAssembler::default();
        assembler
            .push(
                server_payload(v1::theme_event::Payload::Header(v1::ThemeResponseHeader {
                    kind: v1::ThemeResponseKind::LabelConcepts as i32,
                })),
                &mut progress,
            )
            .unwrap();
        for (done, total) in [(1, 3), (1, 3)] {
            assembler
                .push(
                    server_payload(v1::theme_event::Payload::Progress(v1::ThemeProgress {
                        done,
                        total,
                    })),
                    &mut progress,
                )
                .unwrap();
        }
        for (done, total) in [(0, 3), (4, 3), (2, 4)] {
            assert!(matches!(
                assembler.push(
                    server_payload(v1::theme_event::Payload::Progress(v1::ThemeProgress {
                        done,
                        total,
                    })),
                    &mut progress,
                ),
                Err(ThemeWireError::Malformed)
            ));
        }
    }

    #[test]
    fn analyze_stream_budget_rejects_non_map_omissions_and_marks_map_only_partial_results() {
        for section in [
            ThemeResponseSection::Themes,
            ThemeResponseSection::DocumentMixtures,
        ] {
            let stream = response_to_pages(analysis_response(), 768).unwrap();
            let bounded = bound_after_first_page_of(stream, section);
            assert!(bounded.non_sampleable_truncated);
            assert!(matches!(
                assemble_bounded(v1::ThemeResponseKind::Analyze, bounded),
                Err(ThemeWireError::ResponseTruncated)
            ));
        }

        let stream = response_to_pages(analysis_response(), 768).unwrap();
        let bounded = bound_after_first_page_of(stream, ThemeResponseSection::MapPoints);
        assert!(!bounded.non_sampleable_truncated);
        assert!(bounded.map_points_truncated);
        let ThemeResponse::Themes(themes) =
            assemble_bounded(v1::ThemeResponseKind::Analyze, bounded).unwrap()
        else {
            panic!("expected analyze response");
        };
        assert_eq!(themes.themes.len(), 8);
        assert_eq!(themes.document_mixtures.len(), 8);
        assert!(themes.map_points.len() < 40);
        assert!(themes.response_truncated);
        assert!(themes.map_points_truncated);
        assert!(!themes.map_sampled);
        assert!(!themes.mixtures_truncated);
    }

    #[test]
    fn vocabulary_stream_budget_rejects_concept_omissions_and_marks_map_only_partial_results() {
        let stream = response_to_pages(vocabulary_response(), 768).unwrap();
        let bounded = bound_after_first_page_of(stream, ThemeResponseSection::Concepts);
        assert!(bounded.non_sampleable_truncated);
        assert!(matches!(
            assemble_bounded(v1::ThemeResponseKind::ConceptThemes, bounded),
            Err(ThemeWireError::ResponseTruncated)
        ));

        let stream = response_to_pages(vocabulary_response(), 768).unwrap();
        let bounded = bound_after_first_page_of(stream, ThemeResponseSection::MapPoints);
        assert!(!bounded.non_sampleable_truncated);
        assert!(bounded.map_points_truncated);
        let ThemeResponse::Concepts(themes) =
            assemble_bounded(v1::ThemeResponseKind::ConceptThemes, bounded).unwrap()
        else {
            panic!("expected vocabulary response");
        };
        assert_eq!(themes.concepts.len(), 8);
        assert!(themes.map_points.len() < 40);
        assert!(themes.response_truncated);
        assert!(themes.map_points_truncated);
        assert!(!themes.map_sampled);
        assert!(
            themes
                .concepts
                .iter()
                .all(|concept| !concept.sources_truncated)
        );
    }
}
