//! Thin HTTP adapter for message-level concept results (task 0482).

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{
    ApplicationErrorDto, BestSentenceDto, BestSentenceRequestDto, ConceptAnalysisDto,
    ConceptAnalysisRequestDto, ConceptRecordsDto, ConceptRecordsRequestDto,
};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

#[utoipa::path(
    post,
    path = "/api/v1/semantic/concept-records",
    operation_id = "listConceptRecords",
    request_body = ConceptRecordsRequestDto,
    responses(
        (status = 200, body = ConceptRecordsDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn concept_records(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ConceptRecordsRequestDto>,
) -> Result<Json<ConceptRecordsDto>, ApiError> {
    state
        .service
        .concept_records(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/concept-records/best-sentence",
    operation_id = "findBestSentence",
    request_body = BestSentenceRequestDto,
    responses(
        (status = 200, body = BestSentenceDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn best_sentence(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<BestSentenceRequestDto>,
) -> Result<Json<BestSentenceDto>, ApiError> {
    state
        .service
        .best_sentence(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/concept-analysis",
    operation_id = "analyzeConceptCounts",
    request_body = ConceptAnalysisRequestDto,
    responses(
        (status = 200, body = ConceptAnalysisDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn concept_analysis(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ConceptAnalysisRequestDto>,
) -> Result<Json<ConceptAnalysisDto>, ApiError> {
    state
        .service
        .concept_analysis(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}
