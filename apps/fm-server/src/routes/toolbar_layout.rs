//! Thin REST adapter for the window toolbar layout.

use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use fm_transport_dto::ToolbarLayoutDto;
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

/// The saved toolbar layout, or `null` while the shipped default applies.
#[utoipa::path(
    get,
    path = "/api/v1/toolbar-layout",
    operation_id = "getToolbarLayout",
    responses((status = 200, description = "The saved layout, or null for the default", body = Option<ToolbarLayoutDto>))
)]
pub(crate) async fn get_toolbar_layout(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<Option<ToolbarLayoutDto>>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .get_toolbar_layout()
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Replaces the saved toolbar layout.
#[utoipa::path(
    put,
    path = "/api/v1/toolbar-layout",
    operation_id = "saveToolbarLayout",
    request_body = ToolbarLayoutDto,
    responses(
        (status = 200, description = "The stored layout", body = ToolbarLayoutDto),
        (status = 400, description = "The layout was outside the bounds", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn save_toolbar_layout(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(layout): Json<ToolbarLayoutDto>,
) -> Result<Json<ToolbarLayoutDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .save_toolbar_layout(layout)
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Forgets the saved toolbar layout so the shipped default applies again.
#[utoipa::path(
    delete,
    path = "/api/v1/toolbar-layout",
    operation_id = "resetToolbarLayout",
    responses(
        (status = 204, description = "The saved layout was forgotten"),
        (status = 500, description = "The layout could not be removed", body = fm_transport_dto::ApplicationErrorDto),
    )
)]
pub(crate) async fn reset_toolbar_layout(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .reset_toolbar_layout()
        .map_err(|error| ApiError::new(error, request_id))?;
    Ok(StatusCode::NO_CONTENT)
}
