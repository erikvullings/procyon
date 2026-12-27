//! Pairing, media tokens and device management (task 0521).

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::auth::{DeviceId, DeviceRecord, media_token_seconds};
use crate::state::AppState;

/// Exchanges the pairing code for a device token.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairRequest {
    /// The one-time code printed when the server started.
    code: String,
    /// A name for this browser, shown in the device list.
    device_name: String,
}

/// A newly issued device token, shown once.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairResponse {
    /// The long-lived bearer token for this device.
    token: String,
    /// The device record the token belongs to.
    device: DeviceRecord,
}

/// Asks for a short-lived token for media URLs under one path.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MediaTokenRequest {
    /// URL path prefix the token is bound to, such as `/api/v1/media`.
    path: String,
    /// The exact `location` or `locations` query value the URL will carry; required for media
    /// and download paths.
    #[serde(default)]
    resource: Option<String>,
}

/// A media token and how long it lives.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MediaTokenResponse {
    /// The token, for `?token=` on URLs under the requested path.
    token: String,
    /// Seconds until it expires.
    expires_in_seconds: u64,
}

/// Exchanges the one-time pairing code for a device token (once).
#[utoipa::path(
    post,
    path = "/api/v1/auth/pair",
    operation_id = "pairDevice",
    request_body = PairRequest,
    responses(
        (status = 200, description = "Device paired", body = PairResponse),
        (status = 401, description = "The code is wrong, used or expired"),
    )
)]
pub(crate) async fn pair_device(
    State(state): State<AppState>,
    Json(request): Json<PairRequest>,
) -> Result<Json<PairResponse>, StatusCode> {
    let (device, token) = state
        .session_manager
        .pair(&request.code, &request.device_name)
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    Ok(Json(PairResponse {
        token: token.as_str().to_owned(),
        device,
    }))
}

/// Mints a short-lived token for media URLs under a path.
#[utoipa::path(
    post,
    path = "/api/v1/auth/media-token",
    operation_id = "issueMediaToken",
    request_body = MediaTokenRequest,
    responses(
        (status = 200, description = "Media token", body = MediaTokenResponse),
        (status = 400, description = "The path is not a media path, or the file is missing"),
    )
)]
pub(crate) async fn issue_media_token(
    State(state): State<AppState>,
    device: Option<Extension<DeviceId>>,
    Json(request): Json<MediaTokenRequest>,
) -> Result<Json<MediaTokenResponse>, StatusCode> {
    let token = state
        .session_manager
        .issue_media_token(
            &request.path,
            request.resource.as_deref(),
            device.map(|Extension(device)| device),
        )
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(Json(MediaTokenResponse {
        token: token.as_str().to_owned(),
        expires_in_seconds: media_token_seconds(&request.path),
    }))
}

/// Lists the paired devices, revoked ones included.
#[utoipa::path(
    get,
    path = "/api/v1/auth/devices",
    operation_id = "listPairedDevices",
    responses((status = 200, description = "Paired devices", body = Vec<DeviceRecord>))
)]
pub(crate) async fn list_devices(State(state): State<AppState>) -> Json<Vec<DeviceRecord>> {
    Json(state.session_manager.devices())
}

/// Revokes a paired device; its token stops working at once.
#[utoipa::path(
    delete,
    path = "/api/v1/auth/devices/{id}",
    operation_id = "revokePairedDevice",
    params(("id" = Uuid, Path, description = "Device identifier")),
    responses(
        (status = 204, description = "Device revoked"),
        (status = 404, description = "No such device"),
        (status = 500, description = "Refused now, but the list could not be saved"),
    )
)]
pub(crate) async fn revoke_device(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> StatusCode {
    let revoked = state.session_manager.revoke_device(id);
    // Refused from now on even when the list could not be saved; its shells end either way.
    if !matches!(revoked, Ok(false))
        && let Some(terminal) = &state.terminal
    {
        terminal.close_owned_by(id);
    }
    match revoked {
        Ok(true) => StatusCode::NO_CONTENT,
        Ok(false) => StatusCode::NOT_FOUND,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}
