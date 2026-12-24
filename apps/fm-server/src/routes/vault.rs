//! Thin HTTP adapter for the vault (task 0555).
//!
//! Secrets and the master password cross this boundary, so a server reached over an unencrypted
//! network connection refuses everything but status and lock, and the vault file has to lie
//! within the accessible roots.

use axum::Json;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use fm_application::ApplicationError;
use fm_application::rejection::{Rejection, reason};
use fm_transport_dto::{
    ApplicationErrorDto, VaultChangePasswordRequestDto, VaultFileDto, VaultImportPreviewDto,
    VaultImportRequestDto, VaultImportResultDto, VaultItemDto, VaultItemListDto,
    VaultItemRequestDto, VaultKeychainRequestDto, VaultOpenRequestDto, VaultPasswordOptionsDto,
    VaultPathRequestDto, VaultRecoveryCodeRequestDto, VaultRevealRequestDto,
    VaultSaveItemRequestDto, VaultSearchRequestDto, VaultSecretDto, VaultSettingsRequestDto,
    VaultStatusDto, VaultTotpCodeDto,
};
use tower_http::request_id::RequestId;
use uuid::Uuid;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

fn require_secure_transport(state: &AppState, request_id: Uuid) -> Result<(), ApiError> {
    if state.secure_transport {
        return Ok(());
    }
    Err(ApiError::new(
        ApplicationError::Rejected(Rejection::new(
            reason::VAULT_INSECURE_TRANSPORT,
            "the vault needs TLS or a loopback address",
        )),
        request_id,
    ))
}

fn require_path(
    state: &AppState,
    path: &std::path::Path,
    request_id: Uuid,
) -> Result<(), ApiError> {
    crate::accessible_roots::validate_within_accessible_roots(path, &state.accessible_roots)
        .map(drop)
        .map_err(|_| ApiError::new(ApplicationError::PermissionDenied, request_id))
}

/// Both checks for a request that works on the already chosen vault.
async fn guard(state: &AppState, request_id: Uuid) -> Result<(), ApiError> {
    require_secure_transport(state, request_id)?;
    match state.service.vault_path().await {
        Some(path) => require_path(state, &path, request_id),
        None => Ok(()),
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/vault/status",
    operation_id = "getVaultStatus",
    responses((status = 200, body = VaultStatusDto))
)]
pub(crate) async fn get_vault_status(State(state): State<AppState>) -> Json<VaultStatusDto> {
    Json(state.service.vault_status().await)
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/lock",
    operation_id = "lockVault",
    responses((status = 200, body = VaultStatusDto))
)]
pub(crate) async fn lock_vault(State(state): State<AppState>) -> Json<VaultStatusDto> {
    Json(state.service.lock_vault().await)
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/create",
    operation_id = "createVault",
    request_body = VaultOpenRequestDto,
    responses(
        (status = 200, body = VaultStatusDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn create_vault(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultOpenRequestDto>,
) -> Result<Json<VaultStatusDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_secure_transport(&state, request_id)?;
    require_path(
        &state,
        std::path::Path::new(request.path.trim()),
        request_id,
    )?;
    state
        .service
        .create_vault(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/probe",
    operation_id = "probeVaultFile",
    request_body = VaultPathRequestDto,
    responses((status = 200, body = VaultFileDto), (status = 403, body = ApplicationErrorDto))
)]
pub(crate) async fn probe_vault_file(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultPathRequestDto>,
) -> Result<Json<VaultFileDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_secure_transport(&state, request_id)?;
    require_path(
        &state,
        std::path::Path::new(request.path.trim()),
        request_id,
    )?;
    state
        .service
        .probe_vault_file(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/unlock",
    operation_id = "unlockVault",
    request_body = VaultOpenRequestDto,
    responses(
        (status = 200, body = VaultStatusDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn unlock_vault(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultOpenRequestDto>,
) -> Result<Json<VaultStatusDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_secure_transport(&state, request_id)?;
    require_path(
        &state,
        std::path::Path::new(request.path.trim()),
        request_id,
    )?;
    state
        .service
        .unlock_vault(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/settings",
    operation_id = "setVaultSettings",
    request_body = VaultSettingsRequestDto,
    responses(
        (status = 200, body = VaultStatusDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn set_vault_settings(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultSettingsRequestDto>,
) -> Result<Json<VaultStatusDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_secure_transport(&state, request_id)?;
    state
        .service
        .set_vault_settings(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/reload",
    operation_id = "reloadVault",
    responses(
        (status = 204),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn reload_vault(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    state
        .service
        .reload_vault()
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/items/search",
    operation_id = "searchVaultItems",
    request_body = VaultSearchRequestDto,
    responses(
        (status = 200, body = VaultItemListDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn search_vault_items(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultSearchRequestDto>,
) -> Result<Json<VaultItemListDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    state
        .service
        .search_vault_items(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/items/get",
    operation_id = "getVaultItem",
    request_body = VaultItemRequestDto,
    responses(
        (status = 200, body = VaultItemDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_vault_item(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultItemRequestDto>,
) -> Result<Json<VaultItemDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    state
        .service
        .get_vault_item(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/items/save",
    operation_id = "saveVaultItem",
    request_body = VaultSaveItemRequestDto,
    responses(
        (status = 200, body = VaultItemDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn save_vault_item(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultSaveItemRequestDto>,
) -> Result<Json<VaultItemDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    state
        .service
        .save_vault_item(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/items/delete",
    operation_id = "deleteVaultItem",
    request_body = VaultItemRequestDto,
    responses(
        (status = 204),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn delete_vault_item(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultItemRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    state
        .service
        .delete_vault_item(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/items/reveal",
    operation_id = "revealVaultSecret",
    request_body = VaultRevealRequestDto,
    responses(
        (status = 200, body = VaultSecretDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn reveal_vault_secret(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultRevealRequestDto>,
) -> Result<Json<VaultSecretDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    state
        .service
        .reveal_vault_secret(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/items/recovery-code",
    operation_id = "setVaultRecoveryCodeUsed",
    request_body = VaultRecoveryCodeRequestDto,
    responses(
        (status = 200, body = VaultItemDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn set_vault_recovery_code_used(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultRecoveryCodeRequestDto>,
) -> Result<Json<VaultItemDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    state
        .service
        .set_vault_recovery_code_used(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/items/totp",
    operation_id = "getVaultTotpCode",
    request_body = VaultItemRequestDto,
    responses(
        (status = 200, body = VaultTotpCodeDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn get_vault_totp_code(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultItemRequestDto>,
) -> Result<Json<VaultTotpCodeDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    state
        .service
        .vault_totp_code(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/password",
    operation_id = "generateVaultPassword",
    request_body = VaultPasswordOptionsDto,
    responses(
        (status = 200, body = VaultSecretDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn generate_vault_password(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultPasswordOptionsDto>,
) -> Result<Json<VaultSecretDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_secure_transport(&state, request_id)?;
    state
        .service
        .generate_vault_password(request)
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/change-password",
    operation_id = "changeVaultPassword",
    request_body = VaultChangePasswordRequestDto,
    responses(
        (status = 204),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn change_vault_password(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultChangePasswordRequestDto>,
) -> Result<StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    state
        .service
        .change_vault_password(request)
        .await
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/keychain/unlock",
    operation_id = "unlockVaultWithKeychain",
    request_body = VaultPathRequestDto,
    responses(
        (status = 200, body = VaultStatusDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn unlock_vault_with_keychain(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultPathRequestDto>,
) -> Result<Json<VaultStatusDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_secure_transport(&state, request_id)?;
    require_path(
        &state,
        std::path::Path::new(request.path.trim()),
        request_id,
    )?;
    state
        .service
        .unlock_vault_with_keychain(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/keychain",
    operation_id = "setVaultKeychain",
    request_body = VaultKeychainRequestDto,
    responses(
        (status = 200, body = VaultStatusDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn set_vault_keychain(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultKeychainRequestDto>,
) -> Result<Json<VaultStatusDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    state
        .service
        .set_vault_keychain(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/import/preview",
    operation_id = "previewVaultImport",
    request_body = VaultImportRequestDto,
    responses(
        (status = 200, body = VaultImportPreviewDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn preview_vault_import(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultImportRequestDto>,
) -> Result<Json<VaultImportPreviewDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    require_path(
        &state,
        std::path::Path::new(request.path.trim()),
        request_id,
    )?;
    state
        .service
        .preview_vault_import(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/vault/import",
    operation_id = "importIntoVault",
    request_body = VaultImportRequestDto,
    responses(
        (status = 200, body = VaultImportResultDto),
        (status = 400, body = ApplicationErrorDto),
        (status = 403, body = ApplicationErrorDto)
    )
)]
pub(crate) async fn import_into_vault(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<VaultImportRequestDto>,
) -> Result<Json<VaultImportResultDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    guard(&state, request_id).await?;
    require_path(
        &state,
        std::path::Path::new(request.path.trim()),
        request_id,
    )?;
    state
        .service
        .import_into_vault(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}
