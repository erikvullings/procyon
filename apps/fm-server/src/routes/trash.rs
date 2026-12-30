//! The Trash view (task 0496). With accessible roots configured, an item is visible only when
//! both where it lies and where it came from are within them.

use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use fm_application::ApplicationError;
use fm_transport_dto::{
    ApplicationErrorDto, PurgeTrashResultDto, TrashItemDto, TrashItemsRequestDto,
};
use tower_http::request_id::RequestId;
use uuid::Uuid;

use crate::error::{ApiError, extract_request_id, require_uri_within_roots};
use crate::state::AppState;

async fn visible_items(state: &AppState, request_id: Uuid) -> Result<Vec<TrashItemDto>, ApiError> {
    let mut items = state
        .service
        .trash_items()
        .await
        .map_err(|error| ApiError::new(error, request_id))?;
    items.retain(|item| {
        require_uri_within_roots(&item.id, &state.accessible_roots, request_id).is_ok()
            && item.original_location.as_ref().is_none_or(|original| {
                require_uri_within_roots(&original.uri, &state.accessible_roots, request_id).is_ok()
            })
    });
    Ok(items)
}

/// Rejects ids the person could not have been shown.
async fn require_visible(
    state: &AppState,
    ids: &[String],
    request_id: Uuid,
) -> Result<(), ApiError> {
    if state.accessible_roots.is_empty() {
        return Ok(());
    }
    let visible = visible_items(state, request_id).await?;
    let known: std::collections::HashSet<&str> =
        visible.iter().map(|item| item.id.as_str()).collect();
    if ids.iter().all(|id| known.contains(id.as_str())) {
        Ok(())
    } else {
        Err(ApiError::new(
            ApplicationError::PermissionDenied,
            request_id,
        ))
    }
}

/// Lists what is in the server's trash.
#[utoipa::path(
    get,
    path = "/api/v1/trash",
    operation_id = "getTrash",
    responses(
        (status = 200, description = "Trash items, newest first", body = [TrashItemDto]),
        (status = 502, description = "The trash could not be read", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn get_trash(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<Vec<TrashItemDto>>, ApiError> {
    visible_items(&state, extract_request_id(&request_id))
        .await
        .map(Json)
}

/// Puts trash items back where they came from, never replacing anything.
#[utoipa::path(
    post,
    path = "/api/v1/trash/restore",
    operation_id = "restoreTrashItems",
    request_body = TrashItemsRequestDto,
    responses(
        (status = 204, description = "Restored"),
        (status = 403, description = "Outside the accessible roots", body = ApplicationErrorDto),
        (status = 502, description = "An item could not be restored", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn restore_trash_items(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<TrashItemsRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_visible(&state, &request.ids, request_id).await?;
    for id in &request.ids {
        state
            .service
            .restore_trash_item(id)
            .await
            .map_err(|error| ApiError::new(error, request_id))?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Permanently deletes trash items.
#[utoipa::path(
    post,
    path = "/api/v1/trash/purge",
    operation_id = "purgeTrashItems",
    request_body = TrashItemsRequestDto,
    responses(
        (status = 200, description = "How many were deleted", body = PurgeTrashResultDto),
        (status = 403, description = "Outside the accessible roots", body = ApplicationErrorDto),
        (status = 502, description = "An item could not be deleted", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn purge_trash_items(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<TrashItemsRequestDto>,
) -> Result<Json<PurgeTrashResultDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_visible(&state, &request.ids, request_id).await?;
    state
        .service
        .purge_trash_items(&request.ids)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}
