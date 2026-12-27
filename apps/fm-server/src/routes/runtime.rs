//! `GET /api/v1/runtime` (spec §21).

use axum::Json;
use axum::extract::State;
use fm_transport_dto::RuntimeCapabilitiesDto;

use crate::state::AppState;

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
