//! `GET /api/v1/volumes` (task 0144).

use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use fm_transport_dto::{ApplicationErrorDto, EjectVolumeRequestDto, VolumeDto};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id, require_within_roots};
use crate::state::AppState;

/// Lists currently mounted local/removable/disk-image volumes.
#[utoipa::path(
    get,
    path = "/api/v1/volumes",
    operation_id = "getVolumes",
    responses(
        (status = 200, description = "Discovered mounted volumes", body = [VolumeDto]),
        (status = 502, description = "Platform discovery failed", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn get_volumes(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<Vec<VolumeDto>>, ApiError> {
    state
        .service
        .volumes()
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

/// Ejects a removable volume of the server machine (task 0496).
#[utoipa::path(
    post,
    path = "/api/v1/volumes/eject",
    operation_id = "ejectVolume",
    request_body = EjectVolumeRequestDto,
    responses(
        (status = 204, description = "Ejected"),
        (status = 403, description = "Outside the accessible roots", body = ApplicationErrorDto),
        (status = 502, description = "The volume could not be ejected", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn eject_volume(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<EjectVolumeRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .eject_volume(&request.location.uri)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}
