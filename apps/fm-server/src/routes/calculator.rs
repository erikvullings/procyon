//! The command palette's calculator (task 0570).

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{ApplicationErrorDto, CalculateRequestDto, CalculateResponseDto};

use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

/// Evaluates an expression with units.
#[utoipa::path(
    post,
    path = "/api/v1/calculate",
    operation_id = "calculate",
    request_body = CalculateRequestDto,
    responses(
        (status = 200, body = CalculateResponseDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn calculate(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CalculateRequestDto>,
) -> Result<Json<CalculateResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .calculate(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}
