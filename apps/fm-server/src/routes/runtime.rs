//! `GET /api/v1/runtime` (spec §21).

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{ApplicationErrorDto, RuntimeCapabilitiesDto};

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;
use tower_http::request_id::RequestId;

/// Reports the capabilities available for the current runtime and platform.
#[utoipa::path(
    get,
    path = "/api/v1/runtime",
    operation_id = "getRuntimeCapabilities",
    responses((status = 200, description = "Current runtime capabilities", body = RuntimeCapabilitiesDto))
)]
pub(crate) async fn get_runtime_capabilities(
    State(state): State<AppState>,
) -> Json<RuntimeCapabilitiesDto> {
    let mut capabilities = state
        .service
        .runtime_capabilities_with_semantic_components()
        .await;
    capabilities.embedded_terminal = state.terminal.is_some();
    Json(capabilities)
}

/// Saves the credentials held for this session only into the store that has become reachable.
#[utoipa::path(
    post,
    path = "/api/v1/runtime/credentials/save",
    operation_id = "saveSessionCredentials",
    responses(
        (status = 200, description = "Capabilities after saving", body = RuntimeCapabilitiesDto),
        (status = 502, description = "There is still no store to save to", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn save_session_credentials(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<RuntimeCapabilitiesDto>, ApiError> {
    let mut capabilities = state
        .service
        .save_session_credentials()
        .await
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))?;
    capabilities.embedded_terminal = state.terminal.is_some();
    Ok(Json(capabilities))
}
