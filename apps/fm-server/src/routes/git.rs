//! Git actions on files (task 0526).
//!
//! Besides the requested path, every directory its repository uses must be inside the accessible
//! roots: a repository can reach above the folder asked for, or elsewhere through a `.git` file.

use axum::extract::{Extension, Json, State};
use axum::http::StatusCode;
use fm_transport_dto::{
    ApplicationErrorDto, GitDiscardRequestDto, GitFileDiffRequestDto, GitFileDiffResponseDto,
    GitStageRequestDto, GitStagedRequestDto, GitStagedResponseDto, LocationDto,
};
use tower_http::request_id::RequestId;
use uuid::Uuid;

use crate::error::{ApiError, require_repository_within_roots};
use crate::state::AppState;

fn check(state: &AppState, location: &LocationDto, request_id: Uuid) -> Result<(), ApiError> {
    crate::error::require_within_roots(location, &state.accessible_roots, request_id)?;
    require_repository_within_roots(state, location, request_id)
}

/// The two sides to compare: the committed version of a file with the current one, or one commit
/// of its history with its parent. A committed version is written to a throwaway copy.
#[utoipa::path(
    post,
    path = "/api/v1/git/file-diff",
    operation_id = "getGitFileDiff",
    request_body = GitFileDiffRequestDto,
    responses(
        (status = 200, description = "Where to read both sides", body = GitFileDiffResponseDto),
        (status = 400, description = "Not a committed file of a working tree", body = ApplicationErrorDto),
        (status = 403, description = "Outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn get_git_file_diff(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<GitFileDiffRequestDto>,
) -> Result<Json<GitFileDiffResponseDto>, ApiError> {
    let request_id = crate::error::extract_request_id(&request_id);
    check(&state, &request.location, request_id)?;
    state
        .service
        .git_file_diff(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Stages or unstages entries of one working tree. No hooks run.
#[utoipa::path(
    post,
    path = "/api/v1/git/stage",
    operation_id = "stageGitFiles",
    request_body = GitStageRequestDto,
    responses(
        (status = 204, description = "The index was updated"),
        (status = 400, description = "Not files of one working tree", body = ApplicationErrorDto),
        (status = 403, description = "Outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn stage_git_files(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<GitStageRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = crate::error::extract_request_id(&request_id);
    for location in &request.locations {
        check(&state, location, request_id)?;
    }
    state
        .service
        .git_stage(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

/// Restores a file from `HEAD`; what it held is moved to the trash first.
#[utoipa::path(
    post,
    path = "/api/v1/git/discard",
    operation_id = "discardGitChanges",
    request_body = GitDiscardRequestDto,
    responses(
        (status = 204, description = "The file was restored"),
        (status = 400, description = "Nothing to discard, or no usable trash", body = ApplicationErrorDto),
        (status = 403, description = "Outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn discard_git_changes(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<GitDiscardRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = crate::error::extract_request_id(&request_id);
    check(&state, &request.location, request_id)?;
    state
        .service
        .git_discard(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

/// What the next commit of a working tree would contain. Committing is the `gitCommit` operation.
#[utoipa::path(
    post,
    path = "/api/v1/git/staged",
    operation_id = "getGitStagedChanges",
    request_body = GitStagedRequestDto,
    responses(
        (status = 200, description = "The staged files and the last message", body = GitStagedResponseDto),
        (status = 400, description = "Not a git working tree", body = ApplicationErrorDto),
        (status = 403, description = "Outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn get_git_staged_changes(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<GitStagedRequestDto>,
) -> Result<Json<GitStagedResponseDto>, ApiError> {
    let request_id = crate::error::extract_request_id(&request_id);
    check(&state, &request.location, request_id)?;
    state
        .service
        .git_staged(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}
