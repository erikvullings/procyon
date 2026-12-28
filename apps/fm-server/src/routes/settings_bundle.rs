//! Settings export, import and backups (task 0525).

use axum::extract::State;
use axum::{Extension, Json};
use fm_transport_dto::{
    ApplicationErrorDto, ExportSettingsRequestDto, ImportSettingsRequestDto, LocationDto,
    RestoreSettingsBackupRequestDto, SettingsBackupDto, SettingsBundleRequestDto,
    SettingsSectionPreviewDto,
};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id, require_within_roots};
use crate::state::AppState;

#[utoipa::path(
    post,
    path = "/api/v1/settings/bundle/export",
    operation_id = "exportSettings",
    request_body = ExportSettingsRequestDto,
    responses(
        (status = 200, description = "The new bundle file", body = LocationDto),
        (status = 403, description = "The folder is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn export_settings(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ExportSettingsRequestDto>,
) -> Result<Json<LocationDto>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.folder, &state.accessible_roots, request_id)?;
    state
        .service
        .export_settings(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/settings/bundle/preview",
    operation_id = "previewSettingsImport",
    request_body = SettingsBundleRequestDto,
    responses(
        (status = 200, description = "What importing would change", body = Vec<SettingsSectionPreviewDto>),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn preview_settings_import(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<SettingsBundleRequestDto>,
) -> Result<Json<Vec<SettingsSectionPreviewDto>>, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.file, &state.accessible_roots, request_id)?;
    state
        .service
        .preview_settings_import(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    post,
    path = "/api/v1/settings/bundle/import",
    operation_id = "importSettings",
    request_body = ImportSettingsRequestDto,
    responses(
        (status = 204, description = "Imported"),
        (status = 403, description = "The file is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn import_settings(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ImportSettingsRequestDto>,
) -> Result<axum::http::StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    require_within_roots(&request.file, &state.accessible_roots, request_id)?;
    state
        .service
        .import_settings(request)
        .await
        .map(|()| axum::http::StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}

#[utoipa::path(
    get,
    path = "/api/v1/settings/backups",
    operation_id = "listSettingsBackups",
    responses((status = 200, description = "Newest first", body = Vec<SettingsBackupDto>))
)]
pub(crate) async fn list_settings_backups(
    State(state): State<AppState>,
) -> Json<Vec<SettingsBackupDto>> {
    Json(state.service.list_settings_backups())
}

#[utoipa::path(
    post,
    path = "/api/v1/settings/backups/restore",
    operation_id = "restoreSettingsBackup",
    request_body = RestoreSettingsBackupRequestDto,
    responses(
        (status = 204, description = "Restored"),
        (status = 404, description = "No such backup", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn restore_settings_backup(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<RestoreSettingsBackupRequestDto>,
) -> Result<axum::http::StatusCode, ApiError> {
    let request_id = extract_request_id(&request_id);
    state
        .service
        .restore_settings_backup(&request.id)
        .map(|()| axum::http::StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, request_id))
}
