//! Procyon's own file name index (task 0564).

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{ApplicationErrorDto, ConfigureNameIndexDto, NameIndexDto};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id, require_within_roots};
use crate::state::AppState;

/// The chosen folders and how far each index is.
#[utoipa::path(
    get,
    path = "/api/v1/name-index",
    operation_id = "getNameIndex",
    responses((status = 200, description = "The name index", body = NameIndexDto))
)]
pub(crate) async fn get_name_index(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Json<NameIndexDto> {
    let request_id = extract_request_id(&request_id);
    let mut index = state.service.name_index();
    // Folders chosen under wider roots are not shown under narrower ones.
    index.folders.retain(|folder| {
        require_within_roots(&folder.location, &state.accessible_roots, request_id).is_ok()
    });
    Json(index)
}

/// Chooses what to index; no folders turns the index off and deletes it.
#[utoipa::path(
    put,
    path = "/api/v1/name-index",
    operation_id = "configureNameIndex",
    request_body = ConfigureNameIndexDto,
    responses(
        (status = 200, description = "The name index afterwards", body = NameIndexDto),
        (status = 400, description = "Not a readable local folder", body = ApplicationErrorDto),
        (status = 403, description = "Outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn configure_name_index(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ConfigureNameIndexDto>,
) -> Result<Json<NameIndexDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    for folder in &request.folders {
        require_within_roots(folder, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .configure_name_index(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}
