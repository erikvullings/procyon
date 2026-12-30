//! Thin HTTP adapter for stance verification (task 0479).

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{
    ApplicationErrorDto, OverruleStanceRequestDto, StanceDto, StanceJobRequestDto,
    StanceJobStatusDto, VerifyConceptHitsRequestDto, VerifyConceptHitsResponseDto,
};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

#[utoipa::path(
    post,
    path = "/api/v1/semantic/stance/verify",
    operation_id = "verifyConceptHits",
    request_body = VerifyConceptHitsRequestDto,
    responses(
        (status = 200, body = VerifyConceptHitsResponseDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn verify_concept_hits(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VerifyConceptHitsRequestDto>,
) -> Result<Json<VerifyConceptHitsResponseDto>, ApiError> {
    state
        .service
        .verify_concept_hits(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/stance/status",
    operation_id = "getStanceJobStatus",
    request_body = StanceJobRequestDto,
    responses((status = 200, body = StanceJobStatusDto))
)]
pub(crate) async fn stance_job_status(
    State(state): State<AppState>,
    Json(request): Json<StanceJobRequestDto>,
) -> Json<StanceJobStatusDto> {
    Json(state.service.stance_job_status(&request))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/stance/cancel",
    operation_id = "cancelStanceJob",
    request_body = StanceJobRequestDto,
    responses(
        (status = 200, body = StanceJobStatusDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn cancel_stance_job(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<StanceJobRequestDto>,
) -> Result<Json<StanceJobStatusDto>, ApiError> {
    state
        .service
        .cancel_stance_job(&request)
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/stance/overrule",
    operation_id = "overruleStance",
    request_body = OverruleStanceRequestDto,
    responses(
        (status = 200, body = StanceDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn overrule_stance(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<OverruleStanceRequestDto>,
) -> Result<Json<StanceDto>, ApiError> {
    state
        .service
        .overrule_stance(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}
