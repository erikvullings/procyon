//! Thin HTTP adapter for corpus themes.

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{
    AnalystDecisionAckDto, AnalyzeCorpusThemesRequestDto, AnalyzeVocabularyThemesRequestDto,
    ApplicationErrorDto, ApplyAnalystExamplesRequestDto, ApplyAnalystExamplesResponseDto,
    ConceptReviewSampleDto, CorpusThemeSourcesDto, CorpusThemeStatusDto, CorpusThemesResponseDto,
    ExportCorpusThemesRequestDto, ExportCorpusThemesResponseDto, GetCorpusThemeSourcesRequestDto,
    GetCorpusThemeStatusRequestDto, RecordAnalystDecisionRequestDto, SampleConceptHitsRequestDto,
    VocabularyThemesResponseDto,
};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

#[utoipa::path(
    post,
    path = "/api/v1/semantic/themes/status",
    operation_id = "getCorpusThemeStatus",
    request_body = GetCorpusThemeStatusRequestDto,
    responses(
        (status = 200, body = CorpusThemeStatusDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_corpus_theme_status(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<GetCorpusThemeStatusRequestDto>,
) -> Result<Json<CorpusThemeStatusDto>, ApiError> {
    state
        .service
        .get_corpus_theme_status(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/themes/analyze",
    operation_id = "analyzeCorpusThemes",
    request_body = AnalyzeCorpusThemesRequestDto,
    responses(
        (status = 200, body = CorpusThemesResponseDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn analyze_corpus_themes(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<AnalyzeCorpusThemesRequestDto>,
) -> Result<Json<CorpusThemesResponseDto>, ApiError> {
    state
        .service
        .analyze_corpus_themes(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/themes/vocabulary",
    operation_id = "analyzeVocabularyThemes",
    request_body = AnalyzeVocabularyThemesRequestDto,
    responses(
        (status = 200, body = VocabularyThemesResponseDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn analyze_vocabulary_themes(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<AnalyzeVocabularyThemesRequestDto>,
) -> Result<Json<VocabularyThemesResponseDto>, ApiError> {
    state
        .service
        .analyze_vocabulary_themes(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/themes/sources",
    operation_id = "getCorpusThemeSources",
    request_body = GetCorpusThemeSourcesRequestDto,
    responses(
        (status = 200, body = CorpusThemeSourcesDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_corpus_theme_sources(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<GetCorpusThemeSourcesRequestDto>,
) -> Result<Json<CorpusThemeSourcesDto>, ApiError> {
    state
        .service
        .get_corpus_theme_sources(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/themes/decision",
    operation_id = "recordAnalystDecision",
    request_body = RecordAnalystDecisionRequestDto,
    responses(
        (status = 200, body = AnalystDecisionAckDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn record_analyst_decision(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<RecordAnalystDecisionRequestDto>,
) -> Result<Json<AnalystDecisionAckDto>, ApiError> {
    state
        .service
        .record_analyst_decision(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/themes/apply-examples",
    operation_id = "applyAnalystExamples",
    request_body = ApplyAnalystExamplesRequestDto,
    responses(
        (status = 200, body = ApplyAnalystExamplesResponseDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn apply_analyst_examples(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ApplyAnalystExamplesRequestDto>,
) -> Result<Json<ApplyAnalystExamplesResponseDto>, ApiError> {
    state
        .service
        .apply_analyst_examples(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/themes/review-sample",
    operation_id = "sampleConceptHits",
    request_body = SampleConceptHitsRequestDto,
    responses(
        (status = 200, body = ConceptReviewSampleDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn sample_concept_hits(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<SampleConceptHitsRequestDto>,
) -> Result<Json<ConceptReviewSampleDto>, ApiError> {
    state
        .service
        .sample_concept_hits(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/themes/export",
    operation_id = "exportCorpusThemes",
    request_body = ExportCorpusThemesRequestDto,
    responses(
        (status = 200, body = ExportCorpusThemesResponseDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn export_corpus_themes(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ExportCorpusThemesRequestDto>,
) -> Result<Json<ExportCorpusThemesResponseDto>, ApiError> {
    state
        .service
        .export_corpus_themes(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}
