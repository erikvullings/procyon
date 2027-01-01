//! Thin HTTP adapter for notes (task 0337). Drafting a note from a terminal session is not here:
//! like the terminal itself it only exists in the desktop host.

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{
    ApplicationErrorDto, ApplyNoteRenameRequestDto, CaptureNoteRequestDto, DailyNoteRequestDto,
    NoteAttachmentDto, NoteBacklinksDto, NoteBacklinksRequestDto, NoteDto, NoteListDto,
    NoteRenamePreviewDto, NoteRenameRequestDto, NoteTargetDto, NotesPreferencesDto,
    NotesSearchResultDto, NotesSetupDto, OperationDto, ReadNoteRequestDto,
    SaveNoteAttachmentRequestDto, SearchNotesRequestDto, SetNotesRootRequestDto,
};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id, require_within_roots};
use crate::state::AppState;

#[utoipa::path(
    get,
    path = "/api/v1/notes/setup",
    operation_id = "getNotesSetup",
    responses((status = 200, body = NotesSetupDto))
)]
pub(crate) async fn get_notes_setup(State(state): State<AppState>) -> Json<NotesSetupDto> {
    Json(state.service.notes_setup().await)
}

#[utoipa::path(
    post,
    path = "/api/v1/notes/root",
    operation_id = "setNotesRoot",
    request_body = SetNotesRootRequestDto,
    responses(
        (status = 200, body = NotesSetupDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn set_notes_root(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<SetNotesRootRequestDto>,
) -> Result<Json<NotesSetupDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_within_roots(&request.location, &state.accessible_roots, correlation_id)?;
    state
        .service
        .set_notes_root(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/notes/search",
    operation_id = "searchNotes",
    request_body = SearchNotesRequestDto,
    responses(
        (status = 200, body = NotesSearchResultDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn search_notes(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<SearchNotesRequestDto>,
) -> Result<Json<NotesSearchResultDto>, ApiError> {
    require_root_within_roots(&state, extract_request_id(&request_id)).await?;
    state
        .service
        .search_notes(state.semantic_access(), request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/notes/read",
    operation_id = "readNote",
    request_body = ReadNoteRequestDto,
    responses(
        (status = 200, body = NoteDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 404, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn read_note(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ReadNoteRequestDto>,
) -> Result<Json<NoteDto>, ApiError> {
    require_root_within_roots(&state, extract_request_id(&request_id)).await?;
    state
        .service
        .read_note(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

#[utoipa::path(
    post,
    path = "/api/v1/notes/backlinks",
    operation_id = "getNoteBacklinks",
    request_body = NoteBacklinksRequestDto,
    responses(
        (status = 200, body = NoteBacklinksDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn note_backlinks(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<NoteBacklinksRequestDto>,
) -> Result<Json<NoteBacklinksDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_root_within_roots(&state, correlation_id).await?;
    require_within_roots(&request.location, &state.accessible_roots, correlation_id)?;
    state
        .service
        .note_backlinks(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/notes/rename/preview",
    operation_id = "previewNoteRename",
    request_body = NoteRenameRequestDto,
    responses(
        (status = 200, body = NoteRenamePreviewDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn preview_note_rename(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<NoteRenameRequestDto>,
) -> Result<Json<NoteRenamePreviewDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_root_within_roots(&state, correlation_id).await?;
    require_within_roots(&request.from, &state.accessible_roots, correlation_id)?;
    require_within_roots(&request.to, &state.accessible_roots, correlation_id)?;
    state
        .service
        .preview_note_rename(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/notes/rename/apply",
    operation_id = "renameNote",
    request_body = ApplyNoteRenameRequestDto,
    responses(
        (status = 200, body = OperationDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn rename_note(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ApplyNoteRenameRequestDto>,
) -> Result<Json<OperationDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_root_within_roots(&state, correlation_id).await?;
    require_within_roots(&request.from, &state.accessible_roots, correlation_id)?;
    require_within_roots(&request.to, &state.accessible_roots, correlation_id)?;
    state
        .service
        .rename_note(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/notes/today",
    operation_id = "openDailyNote",
    request_body = DailyNoteRequestDto,
    responses(
        (status = 200, body = NoteTargetDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn open_daily_note(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<DailyNoteRequestDto>,
) -> Result<Json<NoteTargetDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_root_within_roots(&state, correlation_id).await?;
    state
        .service
        .open_daily_note(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/notes/capture",
    operation_id = "captureNote",
    request_body = CaptureNoteRequestDto,
    responses(
        (status = 200, body = NoteTargetDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn capture_note(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<CaptureNoteRequestDto>,
) -> Result<Json<NoteTargetDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_root_within_roots(&state, correlation_id).await?;
    state
        .service
        .capture_note(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/notes/attachments",
    operation_id = "saveNoteAttachment",
    request_body = SaveNoteAttachmentRequestDto,
    responses(
        (status = 200, body = NoteAttachmentDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn save_note_attachment(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<SaveNoteAttachmentRequestDto>,
) -> Result<Json<NoteAttachmentDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_root_within_roots(&state, correlation_id).await?;
    require_within_roots(&request.note, &state.accessible_roots, correlation_id)?;
    state
        .service
        .save_note_attachment(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    get,
    path = "/api/v1/notes/list",
    operation_id = "listNotes",
    responses(
        (status = 200, body = NoteListDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn list_notes(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<NoteListDto>, ApiError> {
    let correlation_id = extract_request_id(&request_id);
    require_root_within_roots(&state, correlation_id).await?;
    state
        .service
        .list_notes()
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, correlation_id))
}

#[utoipa::path(
    get,
    path = "/api/v1/notes/preferences",
    operation_id = "getNotesPreferences",
    responses((status = 200, body = NotesPreferencesDto))
)]
pub(crate) async fn get_notes_preferences(
    State(state): State<AppState>,
) -> Json<NotesPreferencesDto> {
    Json(state.service.notes_preferences())
}

#[utoipa::path(
    post,
    path = "/api/v1/notes/preferences",
    operation_id = "setNotesPreferences",
    request_body = NotesPreferencesDto,
    responses(
        (status = 200, body = NotesPreferencesDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn set_notes_preferences(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<NotesPreferencesDto>,
) -> Result<Json<NotesPreferencesDto>, ApiError> {
    state
        .service
        .set_notes_preferences(request)
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

/// The stored notes folder must still lie inside the accessible roots, which may have changed
/// since it was chosen. Notes inside it are reached without following links, so they stay inside.
async fn require_root_within_roots(
    state: &AppState,
    request_id: uuid::Uuid,
) -> Result<(), ApiError> {
    match state.service.notes_setup().await.root {
        Some(root) => require_within_roots(&root, &state.accessible_roots, request_id),
        None => Ok(()),
    }
}
