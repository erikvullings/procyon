//! Seekable byte-range media streaming for `<audio>`/`<video>` elements (task 0260).
//!
//! A `GET` with the file location in the query string, because media elements cannot send a
//! body or an `Authorization` header (the session token travels as `?token=`, like SSE).

use axum::body::Body;
use axum::extract::{Extension, Query, State};
use axum::http::{HeaderMap, HeaderValue, Response, StatusCode, header};
use fm_application::ApplicationError;
use fm_application::media_stream::{MediaContent, MediaOutcome, MediaRangeRequest};
use fm_domain::Location;
use fm_transport_dto::{ApplicationErrorDto, LocationDto};
use serde::Deserialize;
use tokio_util::io::ReaderStream;
use tower_http::request_id::RequestId;
use utoipa::IntoParams;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

/// Query string of the media route.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct MediaQuery {
    /// JSON-encoded `LocationDto` of the file to stream.
    location: String,
    /// Session token, accepted by the auth middleware for requests that cannot set headers.
    #[serde(default)]
    #[allow(dead_code)]
    token: Option<String>,
}

/// Streams a file, honouring HTTP `Range` requests.
#[utoipa::path(
    get,
    path = "/api/v1/media",
    operation_id = "streamMedia",
    params(MediaQuery),
    responses(
        (status = 200, description = "The whole file", content_type = "application/octet-stream"),
        (status = 206, description = "The requested byte range", content_type = "application/octet-stream"),
        (status = 400, description = "The request was invalid", body = ApplicationErrorDto),
        (status = 403, description = "The file is unreadable", body = ApplicationErrorDto),
        (status = 404, description = "The file does not exist", body = ApplicationErrorDto),
        (status = 416, description = "The range is outside the file"),
    )
)]
pub(crate) async fn stream_media(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Query(query): Query<MediaQuery>,
    headers: HeaderMap,
) -> Result<Response<Body>, ApiError> {
    serve_location(
        &state,
        extract_request_id(&request_id),
        &query,
        &headers,
        false,
    )
    .await
}

/// Streams one file to the browser as a download, honouring `Range`, with
/// `Content-Disposition: attachment` and a generic content type so the browser saves it rather
/// than rendering it (task 0527).
#[utoipa::path(
    get,
    path = "/api/v1/download",
    operation_id = "downloadFile",
    params(MediaQuery),
    responses(
        (status = 200, description = "The whole file", content_type = "application/octet-stream"),
        (status = 206, description = "The requested byte range", content_type = "application/octet-stream"),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
        (status = 404, description = "The file does not exist", body = ApplicationErrorDto),
        (status = 416, description = "The range is outside the file"),
    )
)]
pub(crate) async fn download_file(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    session_id: crate::audit::SessionIdHeader,
    Query(query): Query<MediaQuery>,
    headers: HeaderMap,
) -> Result<Response<Body>, ApiError> {
    let response = serve_location(
        &state,
        extract_request_id(&request_id),
        &query,
        &headers,
        true,
    )
    .await?;
    // A resumed or ranged request is the same download; log the first byte only.
    if !headers.contains_key(header::RANGE) {
        crate::audit::AuditEvent::new(
            crate::audit::AuditOperation::Download,
            query.location.clone(),
            session_id.0,
        )
        .log();
    }
    Ok(response)
}

async fn serve_location(
    state: &AppState,
    request_id: uuid::Uuid,
    query: &MediaQuery,
    headers: &HeaderMap,
    attachment: bool,
) -> Result<Response<Body>, ApiError> {
    let location: LocationDto = serde_json::from_str(&query.location).map_err(|error| {
        ApiError::new(
            ApplicationError::InvalidRequest(format!("location must be JSON: {error}")),
            request_id,
        )
    })?;
    serve(state, request_id, location, headers, attachment).await
}

/// The bytes of one file within the accessible roots.
pub(crate) async fn serve(
    state: &AppState,
    request_id: uuid::Uuid,
    location: LocationDto,
    headers: &HeaderMap,
    attachment: bool,
) -> Result<Response<Body>, ApiError> {
    crate::error::require_within_roots(&location, &state.accessible_roots, request_id)?;
    let range_header = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let file_name = Location::from(location.clone()).name().ok();
    let outcome = state
        .service
        .open_media_range(MediaRangeRequest {
            location: location.into(),
            range_header,
            max_response_bytes: None,
        })
        .await
        .map_err(|error| ApiError::new(error, request_id))?;
    Ok(match outcome {
        MediaOutcome::Unsatisfiable { total_size } => Response::builder()
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{total_size}"))
            .header(header::ACCEPT_RANGES, "bytes")
            .body(Body::empty())
            .unwrap_or_default(),
        MediaOutcome::Content(content) => content_response(content, attachment, file_name),
    })
}

/// Builds the 200/206 response; the body cancels the provider read when it is dropped.
fn content_response(
    content: MediaContent,
    attachment: bool,
    file_name: Option<String>,
) -> Response<Body> {
    let MediaContent {
        total_size,
        span,
        content_length,
        content_type,
        reader,
        cancellation,
    } = content;
    let guard = cancellation.drop_guard();
    let stream = futures::StreamExt::map(ReaderStream::new(reader), move |chunk| {
        let _keep_alive = &guard;
        chunk
    });
    let content_type = if attachment {
        "application/octet-stream"
    } else {
        content_type
    };
    let mut builder = Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, HeaderValue::from_static(content_type))
        .header(header::CONTENT_LENGTH, content_length);
    if attachment {
        builder = builder.header(
            header::CONTENT_DISPOSITION,
            attachment_disposition(file_name.as_deref().unwrap_or("download")),
        );
    }
    builder = match span {
        Some(span) => builder.status(StatusCode::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!("bytes {}-{}/{total_size}", span.start, span.end),
        ),
        None => builder.status(StatusCode::OK),
    };
    builder.body(Body::from_stream(stream)).unwrap_or_default()
}

/// `attachment; filename="…"; filename*=UTF-8''…` for `name`, safe against header injection.
pub(crate) fn attachment_disposition(name: &str) -> String {
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
    let ascii: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() && !matches!(c, '"' | '\\' | '%') || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!(
        "attachment; filename=\"{ascii}\"; filename*=UTF-8''{}",
        utf8_percent_encode(name, NON_ALPHANUMERIC)
    )
}

#[cfg(test)]
mod tests {
    use super::attachment_disposition;

    #[test]
    fn the_download_name_cannot_inject_headers_or_quotes() {
        let value = attachment_disposition("a\"b\r\nSet-Cookie: x=1.txt");
        assert!(!value.contains('\r') && !value.contains('\n'));
        assert!(value.starts_with("attachment; filename=\"a_b__Set-Cookie: x=1.txt\""));
        assert!(value.contains("filename*=UTF-8''a%22b%0D%0ASet%2DCookie"));
    }
}
