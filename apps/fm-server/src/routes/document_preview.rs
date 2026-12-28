//! Thin handlers for the read-only document previews (task 0520).

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{ApplicationErrorDto, FontInfoDto, ReadFontInfoRequestDto};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id, require_within_roots};
use crate::state::AppState;

/// The names and coverage of a font file.
#[utoipa::path(
    post,
    path = "/api/v1/files/font",
    operation_id = "readFontInfo",
    request_body = ReadFontInfoRequestDto,
    responses(
        (status = 200, body = FontInfoDto),
        (status = 400, description = "Not a readable font", body = ApplicationErrorDto),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_font_info(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadFontInfoRequestDto>,
) -> Result<Json<FontInfoDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .read_font_info(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}
