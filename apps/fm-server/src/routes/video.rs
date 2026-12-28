//! Video description, subtitles and on-the-fly fragmented MP4 (task 0519).

use axum::Json;
use axum::body::Body;
use axum::extract::{Extension, Query, State};
use axum::http::{HeaderMap, Response, StatusCode, header};
use fm_application::media_stream::{RangeResolution, resolve_range};
use fm_application::{ApplicationError, VideoSegmentRequest};
use fm_transport_dto::{
    ApplicationErrorDto, DescribeVideoRequestDto, LocationDto, ReadVideoSubtitleRequestDto,
    VideoDescriptionDto, VideoSubtitleDocumentDto,
};
use serde::Deserialize;
use tower_http::request_id::RequestId;
use utoipa::IntoParams;

use crate::error::{ApiError, extract_request_id, require_within_roots};
use crate::state::AppState;

/// The tracks, subtitles and fragments of a video.
#[utoipa::path(
    post,
    path = "/api/v1/video/describe",
    operation_id = "describeVideo",
    request_body = DescribeVideoRequestDto,
    responses(
        (status = 200, description = "What the file holds", body = VideoDescriptionDto),
        (status = 400, description = "The file cannot be read as video", body = ApplicationErrorDto),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn describe_video(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<DescribeVideoRequestDto>,
) -> Result<Json<VideoDescriptionDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    state
        .service
        .describe_video(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// One subtitle of a video as WebVTT.
#[utoipa::path(
    post,
    path = "/api/v1/video/subtitle",
    operation_id = "readVideoSubtitle",
    request_body = ReadVideoSubtitleRequestDto,
    responses(
        (status = 200, description = "The subtitle", body = VideoSubtitleDocumentDto),
        (status = 400, description = "The subtitle cannot be read", body = ApplicationErrorDto),
        (status = 403, description = "A file is outside the accessible roots", body = ApplicationErrorDto),
        (status = 404, description = "No such subtitle", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn read_video_subtitle(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadVideoSubtitleRequestDto>,
) -> Result<Json<VideoSubtitleDocumentDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.location, &state.accessible_roots, request_id)?;
    if let Some(sidecar) = &request.sidecar {
        require_within_roots(sidecar, &state.accessible_roots, request_id)?;
    }
    state
        .service
        .read_video_subtitle(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Query string of the segment route.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct VideoSegmentQuery {
    /// JSON-encoded `LocationDto` of the video.
    location: String,
    /// Video track id.
    video: Option<u32>,
    /// Audio track id.
    audio: Option<u32>,
    /// Convert the audio to AAC with the system `ffmpeg`.
    #[serde(default)]
    transcode: bool,
    /// Fragment number; absent for the initialization segment.
    part: Option<usize>,
    /// Session token, accepted by the auth middleware for requests that cannot set headers.
    #[serde(default)]
    #[allow(dead_code)]
    token: Option<String>,
}

/// The initialization segment or one fragment of the repackaged video, honouring `Range`.
#[utoipa::path(
    get,
    path = "/api/v1/media/video-segment",
    operation_id = "streamVideoSegment",
    params(VideoSegmentQuery),
    responses(
        (status = 200, description = "The whole part", content_type = "video/mp4"),
        (status = 206, description = "The requested byte range", content_type = "video/mp4"),
        (status = 400, description = "No such part", body = ApplicationErrorDto),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
        (status = 416, description = "The range is outside the part"),
    )
)]
pub(crate) async fn stream_video_segment(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Query(query): Query<VideoSegmentQuery>,
    headers: HeaderMap,
) -> Result<Response<Body>, ApiError> {
    let request_id = extract_request_id(&request_id);
    let location: LocationDto = serde_json::from_str(&query.location).map_err(|error| {
        ApiError::new(
            ApplicationError::InvalidRequest(format!("location must be JSON: {error}")),
            request_id,
        )
    })?;
    require_within_roots(&location, &state.accessible_roots, request_id)?;
    let bytes = state
        .service
        .video_segment(
            location.into(),
            VideoSegmentRequest {
                video: query.video,
                audio: query.audio,
                transcode: query.transcode,
                part: query.part,
            },
        )
        .await
        .map_err(|error| ApiError::new(error, request_id))?;
    let total = bytes.len() as u64;
    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok());
    let builder = Response::builder()
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, "video/mp4");
    let response = match resolve_range(range, total) {
        RangeResolution::Full => builder.status(StatusCode::OK).body(Body::from(bytes)),
        RangeResolution::Partial(span) => {
            let part = bytes
                .get(span.start as usize..=span.end as usize)
                .unwrap_or_default()
                .to_vec();
            builder
                .status(StatusCode::PARTIAL_CONTENT)
                .header(
                    header::CONTENT_RANGE,
                    format!("bytes {}-{}/{total}", span.start, span.end),
                )
                .body(Body::from(part))
        }
        RangeResolution::Unsatisfiable => builder
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{total}"))
            .body(Body::empty()),
    };
    Ok(response.unwrap_or_default())
}
