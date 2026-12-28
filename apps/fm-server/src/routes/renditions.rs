//! Viewer renditions of pictures a browser cannot decode (task 0502).

use axum::extract::{Extension, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use fm_transport_dto::ApplicationErrorDto;
use serde::Deserialize;
use tower_http::request_id::RequestId;
use utoipa::IntoParams;

use crate::error::{ApiError, extract_request_id, require_uri_within_roots};
use crate::state::AppState;

/// Which picture, how large, and in what format.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ImageRenditionQuery {
    uri: String,
    /// Longest edge wanted; absent for the picture in full size.
    max_px: Option<u32>,
    /// One of `jpeg`, `png`, `webp`.
    format: String,
}

/// Returns a HEIC, AVIF, TIFF, RAW or PSD picture as JPEG, PNG or WebP, turned upright and in
/// sRGB. A transparent picture asked for as JPEG is sent as PNG.
#[utoipa::path(
    get,
    path = "/api/v1/renditions",
    operation_id = "getImageRendition",
    params(ImageRenditionQuery),
    responses(
        (status = 200, description = "The rendition", content_type = "image/*"),
        (status = 400, description = "The location, size, format or kind of file was invalid", body = ApplicationErrorDto),
        (status = 404, description = "The picture cannot be drawn", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn get_image_rendition(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Query(query): Query<ImageRenditionQuery>,
) -> Result<impl IntoResponse, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_uri_within_roots(&query.uri, &state.accessible_roots, request_id)?;
    state
        .service
        .image_rendition(&query.uri, query.max_px, &query.format)
        .await
        .map(|bytes| {
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, content_type(&bytes))],
                bytes,
            )
        })
        .map_err(|error| ApiError::new(error, request_id))
}

/// The type of the encoded bytes, which a cache hit does not otherwise say.
fn content_type(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"RIFF") {
        "image/webp"
    } else {
        fm_application::thumbnail_content_type(bytes)
    }
}
