//! Thin REST adapter for the photo annotation job, its index and photo search (task 0425).

use axum::{
    Json,
    extract::{Extension, Path, Query, State},
    http::{HeaderMap, StatusCode},
};
use fm_transport_dto::{
    ApplicationErrorDto, PhotoBriefsRequestDto, PhotoBriefsResponseDto,
    PhotoCaptionResetRequestDto, PhotoCaptionResetResponseDto, PhotoClustersRequestDto,
    PhotoClustersResponseDto, PhotoEstimateDto, PhotoExclusionResponseDto, PhotoFailuresPageDto,
    PhotoJobProgressDto, PhotoLocationRequestDto, PhotoOrphansPageDto, PhotoOrphansRequestDto,
    PhotoRecordResponseDto, PhotoRootRequestDto, PhotoSearchRequestDto, PhotoSearchResponseDto,
    PhotoSourceMarkRequestDto, PhotoSourceMarkResponseDto, PhotoSourcePageDto,
    PhotoSourceQueryRequestDto, PhotoSourceSelectionDto, PhotoSourceSelectionRequestDto,
    PhotoWriteBackPreviewDto, PhotoWriteBackRequestDto, StartPhotoJobResponseDto,
    StartPhotoWriteBackResponseDto,
};
use serde::Deserialize;
use tower_http::request_id::RequestId;
use uuid::Uuid;

use crate::{
    error::{ApiError, extract_request_id, require_within_roots},
    state::AppState,
};

/// Paging controls for the failures endpoint.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PhotoFailuresQuery {
    /// Zero-based offset into the failures.
    offset: Option<u64>,
    /// Page size, clamped to 1 through 500.
    limit: Option<u16>,
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-jobs",
    operation_id = "startPhotoJob",
    request_body = PhotoRootRequestDto,
    responses(
        (status = 201, body = StartPhotoJobResponseDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn start_photo_job(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoRootRequestDto>,
) -> Result<(StatusCode, Json<StartPhotoJobResponseDto>), ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_within_roots(&request.root, &state.accessible_roots, correlation_id)?;
    state
        .service
        .start_photo_job(request)
        .await
        .map(|response| (StatusCode::CREATED, Json(response)))
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-estimates",
    operation_id = "estimatePhotoJob",
    request_body = PhotoRootRequestDto,
    responses(
        (status = 200, body = PhotoEstimateDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn estimate_photo_job(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoRootRequestDto>,
) -> Result<Json<PhotoEstimateDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_within_roots(&request.root, &state.accessible_roots, correlation_id)?;
    state
        .service
        .estimate_photo_job(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    get,
    path = "/api/v1/photo-jobs/{jobId}",
    operation_id = "getPhotoJob",
    params(("jobId" = Uuid, Path)),
    responses(
        (status = 200, body = PhotoJobProgressDto),
        (status = 404, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_photo_job(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(job_id): Path<Uuid>,
) -> Result<Json<PhotoJobProgressDto>, ApiError> {
    state
        .service
        .photo_job_progress(job_id)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    get,
    path = "/api/v1/photo-jobs/{jobId}/failures",
    operation_id = "getPhotoJobFailures",
    params(("jobId" = Uuid, Path), PhotoFailuresQuery),
    responses(
        (status = 200, body = PhotoFailuresPageDto),
        (status = 404, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_photo_job_failures(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(job_id): Path<Uuid>,
    Query(query): Query<PhotoFailuresQuery>,
) -> Result<Json<PhotoFailuresPageDto>, ApiError> {
    state
        .service
        .photo_job_failures(
            job_id,
            query.offset.unwrap_or(0),
            query.limit.unwrap_or(100),
        )
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-jobs/{jobId}/cancel",
    operation_id = "cancelPhotoJob",
    params(("jobId" = Uuid, Path)),
    responses(
        (status = 204),
        (status = 404, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn cancel_photo_job(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(job_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    state
        .service
        .cancel_photo_job(job_id)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-records",
    operation_id = "getPhotoRecord",
    request_body = PhotoLocationRequestDto,
    responses(
        (status = 200, body = PhotoRecordResponseDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_photo_record(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoLocationRequestDto>,
) -> Result<Json<PhotoRecordResponseDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_within_roots(&request.location, &state.accessible_roots, correlation_id)?;
    state
        .service
        .photo_record(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-briefs",
    operation_id = "getPhotoBriefs",
    request_body = PhotoBriefsRequestDto,
    responses(
        (status = 200, body = PhotoBriefsResponseDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_photo_briefs(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoBriefsRequestDto>,
) -> Result<Json<PhotoBriefsResponseDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    for location in &request.locations {
        require_within_roots(location, &state.accessible_roots, correlation_id)?;
    }
    state
        .service
        .photo_briefs(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-clusters",
    operation_id = "getPhotoClusters",
    request_body = PhotoClustersRequestDto,
    responses(
        (status = 200, body = PhotoClustersResponseDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_photo_clusters(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoClustersRequestDto>,
) -> Result<Json<PhotoClustersResponseDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    for location in &request.locations {
        require_within_roots(location, &state.accessible_roots, correlation_id)?;
    }
    state
        .service
        .photo_clusters(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-caption-resets",
    operation_id = "resetReusedPhotoCaptions",
    request_body = PhotoCaptionResetRequestDto,
    responses(
        (status = 200, body = PhotoCaptionResetResponseDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn reset_reused_photo_captions(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoCaptionResetRequestDto>,
) -> Result<Json<PhotoCaptionResetResponseDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    for location in &request.locations {
        require_within_roots(location, &state.accessible_roots, correlation_id)?;
    }
    state
        .service
        .reset_reused_photo_captions(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-source-queries",
    operation_id = "listPhotosBySource",
    request_body = PhotoSourceQueryRequestDto,
    responses(
        (status = 200, body = PhotoSourcePageDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn list_photos_by_source(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoSourceQueryRequestDto>,
) -> Result<Json<PhotoSourcePageDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    if let Some(folder) = &request.filter.folder {
        require_within_roots(folder, &state.accessible_roots, correlation_id)?;
    }
    state
        .service
        .photos_by_source(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-source-selections",
    operation_id = "selectPhotosBySource",
    request_body = PhotoSourceSelectionRequestDto,
    responses(
        (status = 200, body = PhotoSourceSelectionDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn select_photos_by_source(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoSourceSelectionRequestDto>,
) -> Result<Json<PhotoSourceSelectionDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    if let Some(folder) = &request.filter.folder {
        require_within_roots(folder, &state.accessible_roots, correlation_id)?;
    }
    state
        .service
        .select_photos_by_source(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-source-marks",
    operation_id = "markPhotosMine",
    request_body = PhotoSourceMarkRequestDto,
    responses(
        (status = 200, body = PhotoSourceMarkResponseDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn mark_photos_mine(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoSourceMarkRequestDto>,
) -> Result<Json<PhotoSourceMarkResponseDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    for location in &request.locations {
        require_within_roots(location, &state.accessible_roots, correlation_id)?;
    }
    state
        .service
        .mark_photos_mine(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-exclusions",
    operation_id = "excludePhotoFolder",
    request_body = PhotoLocationRequestDto,
    responses(
        (status = 200, body = PhotoExclusionResponseDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn exclude_photo_folder(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoLocationRequestDto>,
) -> Result<Json<PhotoExclusionResponseDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_within_roots(&request.location, &state.accessible_roots, correlation_id)?;
    state
        .service
        .exclude_photo_folder(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-searches",
    operation_id = "searchPhotos",
    request_body = PhotoSearchRequestDto,
    responses(
        (status = 200, body = PhotoSearchResponseDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn search_photos(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoSearchRequestDto>,
) -> Result<Json<PhotoSearchResponseDto>, ApiError> {
    state
        .service
        .search_photos(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-orphans",
    operation_id = "getPhotoOrphans",
    request_body = PhotoOrphansRequestDto,
    responses(
        (status = 200, body = PhotoOrphansPageDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_photo_orphans(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoOrphansRequestDto>,
) -> Result<Json<PhotoOrphansPageDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_within_roots(&request.root, &state.accessible_roots, correlation_id)?;
    state
        .service
        .photo_orphans(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/photo-write-back-previews",
    operation_id = "previewPhotoWriteBack",
    request_body = PhotoWriteBackRequestDto,
    responses(
        (status = 200, body = PhotoWriteBackPreviewDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn preview_photo_write_back(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<PhotoWriteBackRequestDto>,
) -> Result<Json<PhotoWriteBackPreviewDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    for photo in &request.photos {
        require_within_roots(photo, &state.accessible_roots, correlation_id)?;
    }
    state
        .service
        .preview_photo_write_back(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

/// Starts the write-back as an operation of kind `writeBackPhotoAnnotations`; progress,
/// cancellation and undo use the operations endpoints with the returned operation.
#[utoipa::path(
    post,
    path = "/api/v1/photo-write-backs",
    operation_id = "startPhotoWriteBack",
    request_body = PhotoWriteBackRequestDto,
    responses(
        (status = 201, body = StartPhotoWriteBackResponseDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn start_photo_write_back(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    Json(request): Json<PhotoWriteBackRequestDto>,
) -> Result<(StatusCode, Json<StartPhotoWriteBackResponseDto>), ApiError> {
    let correlation_id = extract_request_id(&request_id);
    for photo in &request.photos {
        require_within_roots(photo, &state.accessible_roots, correlation_id)?;
    }
    let key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    state
        .service
        .start_photo_write_back(request, key)
        .await
        .map(|started| (StatusCode::CREATED, Json(started)))
        .map_err(|error| ApiError::new(error, correlation_id))
}
