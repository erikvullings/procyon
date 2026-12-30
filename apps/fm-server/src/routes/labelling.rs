//! Thin HTTP adapter for background vocabulary labelling (task 0485).

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{ApplicationErrorDto, CancelLabellingJobRequestDto, LabellingJobsDto};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

#[utoipa::path(
    get,
    path = "/api/v1/semantic/labelling",
    operation_id = "getLabellingJobs",
    responses((status = 200, body = LabellingJobsDto))
)]
pub(crate) async fn labelling_jobs(State(state): State<AppState>) -> Json<LabellingJobsDto> {
    Json(state.service.labelling_jobs())
}

#[utoipa::path(
    post,
    path = "/api/v1/semantic/labelling/cancel",
    operation_id = "cancelLabellingJob",
    request_body = CancelLabellingJobRequestDto,
    responses(
        (status = 200, body = LabellingJobsDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 503, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn cancel_labelling_job(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CancelLabellingJobRequestDto>,
) -> Result<Json<LabellingJobsDto>, ApiError> {
    state
        .service
        .cancel_labelling_job(&request)
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}
