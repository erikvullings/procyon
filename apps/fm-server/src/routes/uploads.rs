//! Resumable browser uploads (task 0527). Chunks land in private staging; finishing starts a
//! move operation, so conflicts, progress, pause and cancel are the operation engine's.

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use fm_domain::Location;
use fm_transport_dto::{
    ApplicationErrorDto, LocationDto, OperationConflictPolicyDto, OperationDto, OperationKindDto,
    OperationStateDto, StartOperationRequestDto,
};
use serde::{Deserialize, Serialize};
use tower_http::request_id::RequestId;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::audit::{AuditEvent, AuditOperation, SessionIdHeader};
use crate::error::{ApiError, extract_request_id, require_within_roots};
use crate::state::AppState;
use crate::uploads::{CHUNK_BYTES, UploadError};

/// Starts an upload.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateUploadRequest {
    /// Folder the file is delivered into.
    directory: LocationDto,
    /// File name, without any path.
    name: String,
    /// Total size in bytes.
    size: u64,
}

/// How far an upload has got.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UploadStatus {
    /// Upload identifier.
    id: Uuid,
    /// Bytes stored so far: resume from here.
    received: u64,
    /// Total size announced.
    size: u64,
    /// Largest chunk one `PUT` may carry.
    chunk_bytes: u64,
}

/// Finishing options.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FinishUploadRequest {
    /// What to do when the target already has this name; defaults to asking.
    conflict_policy: Option<OperationConflictPolicyDto>,
}

/// An upload call that was refused.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UploadProblem {
    /// Short machine-readable reason.
    code: &'static str,
    /// Human-readable reason.
    message: String,
    /// For an out-of-order chunk: the offset to resume from.
    received: Option<u64>,
}

fn problem(error: UploadError) -> Response {
    let (status, code, received) = match &error {
        UploadError::InvalidName => (StatusCode::BAD_REQUEST, "invalidName", None),
        UploadError::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "tooLarge", None),
        UploadError::TooManyOpen => (StatusCode::TOO_MANY_REQUESTS, "tooManyOpen", None),
        UploadError::NoSpace => (StatusCode::INSUFFICIENT_STORAGE, "noSpace", None),
        UploadError::Unknown => (StatusCode::NOT_FOUND, "unknownUpload", None),
        UploadError::OutOfOrder { received } => {
            (StatusCode::CONFLICT, "outOfOrder", Some(*received))
        }
        UploadError::BadChunk => (StatusCode::BAD_REQUEST, "badChunk", None),
        UploadError::Incomplete => (StatusCode::CONFLICT, "incomplete", None),
        UploadError::AlreadyFinished => (StatusCode::CONFLICT, "alreadyFinished", None),
        UploadError::Io(_) => (StatusCode::INTERNAL_SERVER_ERROR, "stagingFailed", None),
    };
    // The detail of an I/O failure can name server paths; keep it out of the response.
    let message = match error {
        UploadError::Io(_) => "the upload could not be stored".to_owned(),
        other => other.to_string(),
    };
    (
        status,
        Json(UploadProblem {
            code,
            message,
            received,
        }),
    )
        .into_response()
}

/// Parses `Content-Range: bytes START-END/TOTAL` into `(start, end_inclusive)`.
fn parse_content_range(headers: &HeaderMap) -> Option<(u64, u64)> {
    let value = headers.get(header::CONTENT_RANGE)?.to_str().ok()?;
    let range = value.strip_prefix("bytes ")?;
    let (span, _total) = range.split_once('/')?;
    let (start, end) = span.split_once('-')?;
    let (start, end) = (start.parse::<u64>().ok()?, end.parse::<u64>().ok()?);
    (end >= start).then_some((start, end))
}

/// Opens an upload and returns its id.
#[utoipa::path(
    post,
    path = "/api/v1/uploads",
    operation_id = "createUpload",
    request_body = CreateUploadRequest,
    responses(
        (status = 201, description = "Upload opened", body = UploadStatus),
        (status = 400, description = "Invalid name", body = UploadProblem),
        (status = 403, description = "Folder outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn create_upload(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CreateUploadRequest>,
) -> Response {
    let request_id = extract_request_id(&request_id);
    if let Err(error) =
        require_within_roots(&request.directory, &state.accessible_roots, request_id)
    {
        return error.into_response();
    }
    let service = Arc::clone(&state.service);
    state
        .uploads
        .sweep(|operation| {
            service
                .get_operation(operation.into())
                .is_ok_and(|operation| {
                    matches!(
                        operation.state,
                        OperationStateDto::Completed | OperationStateDto::Cancelled
                    )
                })
        })
        .await;
    let directory: Location = request.directory.into();
    match state
        .uploads
        .create(directory, request.name, request.size)
        .await
    {
        Ok(id) => (
            StatusCode::CREATED,
            Json(UploadStatus {
                id,
                received: 0,
                size: request.size,
                chunk_bytes: CHUNK_BYTES,
            }),
        )
            .into_response(),
        Err(error) => problem(error),
    }
}

/// Reports how many bytes the server holds, so an interrupted upload resumes.
#[utoipa::path(
    get,
    path = "/api/v1/uploads/{id}",
    operation_id = "getUpload",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, body = UploadStatus),
        (status = 404, body = UploadProblem),
    )
)]
pub(crate) async fn get_upload(State(state): State<AppState>, Path(id): Path<Uuid>) -> Response {
    match state.uploads.status(id).await {
        Ok((received, size)) => Json(UploadStatus {
            id,
            received,
            size,
            chunk_bytes: CHUNK_BYTES,
        })
        .into_response(),
        Err(error) => problem(error),
    }
}

/// Appends one chunk. `Content-Range: bytes START-END/TOTAL` must start where the server stopped.
#[utoipa::path(
    put,
    path = "/api/v1/uploads/{id}",
    operation_id = "appendUploadChunk",
    params(("id" = Uuid, Path)),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses(
        (status = 200, body = UploadStatus),
        (status = 409, description = "Out of order; `received` says where to resume", body = UploadProblem),
    )
)]
pub(crate) async fn append_upload_chunk(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some((start, end)) = parse_content_range(&headers) else {
        return problem(UploadError::BadChunk);
    };
    if end - start + 1 != body.len() as u64 {
        return problem(UploadError::BadChunk);
    }
    match state.uploads.append(id, start, &body).await {
        Ok(received) => {
            let size = state.uploads.status(id).await.map_or(0, |(_, size)| size);
            Json(UploadStatus {
                id,
                received,
                size,
                chunk_bytes: CHUNK_BYTES,
            })
            .into_response()
        }
        Err(error) => problem(error),
    }
}

/// Completes the upload: starts the move from staging into the folder.
#[utoipa::path(
    post,
    path = "/api/v1/uploads/{id}/finish",
    operation_id = "finishUpload",
    params(("id" = Uuid, Path)),
    request_body = FinishUploadRequest,
    responses(
        (status = 201, description = "The delivery operation", body = OperationDto),
        (status = 409, description = "Incomplete or already finished", body = UploadProblem),
    )
)]
pub(crate) async fn finish_upload(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    session_id: SessionIdHeader,
    Path(id): Path<Uuid>,
    body: Option<Json<FinishUploadRequest>>,
) -> Response {
    let request_id = extract_request_id(&request_id);
    let finished = match state.uploads.finish(id).await {
        Ok(finished) => finished,
        Err(error) => return problem(error),
    };
    let directory = LocationDto::from(finished.directory.clone());
    if let Err(error) = require_within_roots(&directory, &state.accessible_roots, request_id) {
        state.uploads.reopen(id).await;
        return error.into_response();
    }
    let Ok(staged) = Location::from_native_path(&finished.staged_file) else {
        state.uploads.reopen(id).await;
        return problem(UploadError::Io("staging path".into()));
    };
    let policy = body
        .and_then(|Json(body)| body.conflict_policy)
        .unwrap_or(OperationConflictPolicyDto::Ask);
    let audit_path = format!(
        "{}/{}",
        finished.directory.uri,
        finished
            .staged_file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("upload")
    );
    match state.service.start_operation(
        StartOperationRequestDto {
            operation_type: OperationKindDto::Move,
            sources: vec![staged.into()],
            destination: Some(directory),
            destinations: vec![],
            conflict_policy: policy,
            name: None,
            archive_format: None,
            archive_compression_level: None,
            archive_options: None,
            create_intermediate_directories: false,
            initial_content: None,
            source_url: None,
            skip_space_check: false,
            image_metadata_edit: None,
            photo_write_back: None,
            photo_culling: None,
            attribute_change: None,
            split_file: None,
            geo_transform: None,
            image_transform: None,
            pdf_edit: None,
            audio_tag_edit: None,
            comic_compression: None,
            git_commit: None,
            symlink_policy: Default::default(),
            permanent_delete_confirmed: false,
            override_read_only: false,
            link: None,
            verify_transfer: false,
            keep_modified_times: None,
            keep_windows_metadata: None,
            allow_partial: false,
        },
        None,
    ) {
        Ok(operation) => {
            state.uploads.delivering(id, operation.id).await;
            AuditEvent::new(AuditOperation::Upload, audit_path, session_id.0).log();
            (StatusCode::CREATED, Json(operation)).into_response()
        }
        Err(error) => {
            state.uploads.reopen(id).await;
            ApiError::new(error, request_id).into_response()
        }
    }
}

/// Abandons an upload and deletes what was stored.
#[utoipa::path(
    delete,
    path = "/api/v1/uploads/{id}",
    operation_id = "abortUpload",
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = UploadProblem))
)]
pub(crate) async fn abort_upload(State(state): State<AppState>, Path(id): Path<Uuid>) -> Response {
    match state.uploads.abort(id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => problem(error),
    }
}
