//! Handlers that create files the request describes: the favicon set (task 0569) and a file with
//! given content (task 0567).

use axum::extract::{Extension, State};
use axum::{Json, http::StatusCode};
use fm_transport_dto::{
    ApplicationErrorDto, CreateFaviconRequestDto, CreateFaviconResponseDto,
    CreateFileWithContentRequestDto,
};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

/// Draws a website icon set from a picture into a `favicon` folder.
#[utoipa::path(
    post,
    path = "/api/v1/files/favicon",
    operation_id = "createFavicon",
    request_body = CreateFaviconRequestDto,
    responses(
        (status = 200, body = CreateFaviconResponseDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 409, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn create_favicon(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CreateFaviconRequestDto>,
) -> Result<Json<CreateFaviconResponseDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    for location in [&request.source, &request.folder] {
        crate::error::require_within_roots(location, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .create_favicon(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Creates a file with the given content; refuses to replace one.
#[utoipa::path(
    post,
    path = "/api/v1/files/create",
    operation_id = "createFileWithContent",
    request_body = CreateFileWithContentRequestDto,
    responses(
        (status = 204, description = "The file was created"),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 409, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn create_file_with_content(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CreateFileWithContentRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    crate::error::require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .create_file_with_content(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}
