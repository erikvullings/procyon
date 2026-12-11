//! Download-now REST transport for cloud placeholders (task 0164, phase 2).

use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use fm_domain::Location;
use fm_transport_dto::{ApplicationErrorDto, EntryLocationRequestDto, HydrationOutcomeDto};
use tokio_util::sync::CancellationToken;
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

/// Downloads an online-only file by reading it through its provider, so the operating system
/// materialises it. Local files are not read.
#[utoipa::path(
    post,
    path = "/api/v1/entries/download",
    operation_id = "downloadEntry",
    request_body = EntryLocationRequestDto,
    responses(
        (status = 200, description = "The file was downloaded, or was already local", body = HydrationOutcomeDto),
        (status = 400, description = "The entry is a folder", body = ApplicationErrorDto),
        (status = 403, description = "The entry is outside the accessible roots", body = ApplicationErrorDto),
        (status = 404, description = "The entry does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn download_entry(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<EntryLocationRequestDto>,
) -> Result<Json<HydrationOutcomeDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    let location = Location::from(request.location);
    // No server-side cancel: the client stops starting files and aborts its own request. The
    // read in flight runs to the end of that one file.
    state
        .service
        .hydrate_entry(&location, CancellationToken::new())
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Frees the local copy of an iCloud Drive file, keeping it in the cloud (task 0164, phase 3).
#[utoipa::path(
    post,
    path = "/api/v1/entries/free-local-space",
    operation_id = "freeLocalSpace",
    request_body = EntryLocationRequestDto,
    responses(
        (status = 204, description = "The local copy was freed"),
        (status = 400, description = "The entry is not an iCloud Drive file whose content is on this device", body = ApplicationErrorDto),
        (status = 403, description = "The entry is outside the accessible roots", body = ApplicationErrorDto),
        (status = 404, description = "The entry does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn free_local_space(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<EntryLocationRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    let location = Location::from(request.location);
    state
        .service
        .free_local_copy(&location)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Keeps a OneDrive file on this device, downloading it if needed (task 0164, phase 4).
#[utoipa::path(
    post,
    path = "/api/v1/entries/keep-downloaded",
    operation_id = "keepDownloaded",
    request_body = EntryLocationRequestDto,
    responses(
        (status = 204, description = "The file is kept on this device"),
        (status = 400, description = "The entry is not a OneDrive file", body = ApplicationErrorDto),
        (status = 403, description = "The entry is outside the accessible roots", body = ApplicationErrorDto),
        (status = 404, description = "The entry does not exist", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn keep_downloaded(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<EntryLocationRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    let location = Location::from(request.location);
    state
        .service
        .keep_downloaded(&location)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}
