//! Thin HTTP adapter for Cryptomator vaults (task 0535).
//!
//! Passphrases cross this boundary, so a server reached over an unencrypted network connection
//! only reports and locks, and a vault's folder has to lie within the accessible roots.

use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use fm_application::ApplicationError;
use fm_application::rejection::{Rejection, reason};
use fm_transport_dto::{
    ApplicationErrorDto, EncryptedFolderCreatedDto, EncryptedFolderDto,
    EncryptedFolderInspectRequestDto, EncryptedFolderInspectionDto, EncryptedFolderLockRequestDto,
    EncryptedFolderOpenRequestDto, EncryptedFolderPassphraseRequestDto, EncryptedFolderSettingsDto,
    EncryptedFoldersDto, LocationDto,
};
use tower_http::request_id::RequestId;
use uuid::Uuid;

use crate::error::{ApiError, extract_request_id, require_within_roots};
use crate::state::AppState;

/// Both checks for a request that carries a passphrase or opens a folder.
fn guard(state: &AppState, folder: &LocationDto, request_id: Uuid) -> Result<(), ApiError> {
    if !state.secure_transport {
        return Err(ApiError::new(
            ApplicationError::Rejected(Rejection::new(
                reason::VAULT_INSECURE_TRANSPORT,
                "a vault needs TLS or a loopback address",
            )),
            request_id,
        ));
    }
    require_within_roots(folder, &state.accessible_roots, request_id)
}

#[utoipa::path(
    get,
    path = "/api/v1/encrypted-folders",
    operation_id = "getEncryptedFolders",
    responses((status = 200, body = EncryptedFoldersDto))
)]
pub(crate) async fn get_encrypted_folders(
    State(state): State<AppState>,
) -> Json<EncryptedFoldersDto> {
    Json(state.service.encrypted_folders())
}

#[utoipa::path(
    post,
    path = "/api/v1/encrypted-folders/inspect",
    operation_id = "inspectEncryptedFolder",
    request_body = EncryptedFolderInspectRequestDto,
    responses(
        (status = 200, body = EncryptedFolderInspectionDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn inspect_encrypted_folder(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<EncryptedFolderInspectRequestDto>,
) -> Result<Json<EncryptedFolderInspectionDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.folder, &state.accessible_roots, request_id)?;
    let mut inspection = state
        .service
        .inspect_encrypted_folder(request)
        .await
        .map_err(|error| ApiError::new(error, request_id))?;
    // A vault above the accessible roots is not this session's to see.
    inspection.vault_folder = inspection
        .vault_folder
        .filter(|folder| require_within_roots(folder, &state.accessible_roots, request_id).is_ok());
    Ok(Json(inspection))
}

#[utoipa::path(
    post,
    path = "/api/v1/encrypted-folders/unlock",
    operation_id = "unlockEncryptedFolder",
    request_body = EncryptedFolderOpenRequestDto,
    responses(
        (status = 200, body = EncryptedFolderDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn unlock_encrypted_folder(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<EncryptedFolderOpenRequestDto>,
) -> Result<Json<EncryptedFolderDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, &request.folder, request_id)?;
    state
        .service
        .unlock_encrypted_folder(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/encrypted-folders/create",
    operation_id = "createEncryptedFolder",
    request_body = EncryptedFolderOpenRequestDto,
    responses(
        (status = 201, body = EncryptedFolderCreatedDto),
        (status = 403, body = ApplicationErrorDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn create_encrypted_folder(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<EncryptedFolderOpenRequestDto>,
) -> Result<(StatusCode, Json<EncryptedFolderCreatedDto>), ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, &request.folder, request_id)?;
    state
        .service
        .create_encrypted_folder(request)
        .await
        .map(|created| (StatusCode::CREATED, Json(created)))
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/encrypted-folders/passphrase",
    operation_id = "changeEncryptedFolderPassphrase",
    request_body = EncryptedFolderPassphraseRequestDto,
    responses(
        (status = 204),
        (status = 403, body = ApplicationErrorDto),
        (status = 400, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn change_encrypted_folder_passphrase(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<EncryptedFolderPassphraseRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, &request.folder, request_id)?;
    state
        .service
        .change_encrypted_folder_passphrase(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/encrypted-folders/lock",
    operation_id = "lockEncryptedFolder",
    request_body = EncryptedFolderLockRequestDto,
    responses((status = 200, body = EncryptedFoldersDto))
)]
pub(crate) async fn lock_encrypted_folder(
    State(state): State<AppState>,
    Json(request): Json<EncryptedFolderLockRequestDto>,
) -> Json<EncryptedFoldersDto> {
    Json(state.service.lock_encrypted_folder(request.location))
}

#[utoipa::path(
    post,
    path = "/api/v1/encrypted-folders/settings",
    operation_id = "setEncryptedFolderSettings",
    request_body = EncryptedFolderSettingsDto,
    responses((status = 200, body = EncryptedFoldersDto), (status = 400, body = ApplicationErrorDto))
)]
pub(crate) async fn set_encrypted_folder_settings(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<EncryptedFolderSettingsDto>,
) -> Result<Json<EncryptedFoldersDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .set_encrypted_folder_idle_minutes(request.idle_minutes)
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}
