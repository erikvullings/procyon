//! Download-now REST transport for cloud placeholders (task 0164, phase 2).

use axum::Json;
use axum::extract::{Extension, State};
use fm_domain::Location;
use fm_transport_dto::{ApplicationErrorDto, DownloadEntryRequestDto, HydrationOutcomeDto};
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
    request_body = DownloadEntryRequestDto,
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
    Json(request): Json<DownloadEntryRequestDto>,
) -> Result<Json<HydrationOutcomeDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    let location = Location::from(request.location);
    // A dropped HTTP request drops this future, which stops the read; nothing else to cancel.
    state
        .service
        .hydrate_entry(&location, CancellationToken::new())
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}
