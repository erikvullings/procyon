//! Thin REST adapter for the agent's MCP servers (task 0370). The servers themselves are set in
//! the settings document; these two calls show where they stand and keep their secrets in the
//! credential store.

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use fm_transport_dto::{
    ApplicationErrorDto, McpSecretDto, McpServerStatusDto, StoreMcpSecretRequestDto,
};
use tower_http::request_id::RequestId;
use uuid::Uuid;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

/// Where each configured MCP server stands.
#[utoipa::path(
    get,
    path = "/api/v1/mcp/servers/status",
    operation_id = "mcpServerStatus",
    responses((status = 200, description = "One entry per configured server", body = Vec<McpServerStatusDto>))
)]
pub(crate) async fn mcp_server_status(
    State(state): State<AppState>,
) -> Json<Vec<McpServerStatusDto>> {
    Json(state.service.mcp_server_status())
}

/// Keeps a secret value of an MCP server in the credential store and returns its reference. The
/// value is never returned.
#[utoipa::path(
    post,
    path = "/api/v1/mcp/secrets",
    operation_id = "storeMcpSecret",
    request_body = StoreMcpSecretRequestDto,
    responses(
        (status = 200, description = "The reference to put in the server's settings", body = McpSecretDto),
        (status = 400, description = "The secret is empty or too long", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn store_mcp_secret(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<StoreMcpSecretRequestDto>,
) -> Result<Json<McpSecretDto>, ApiError> {
    state
        .service
        .store_mcp_secret(request)
        .await
        .map(Json)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}

/// Deletes a secret stored for an MCP server that was never saved. A secret a saved server uses,
/// or anything that is not an MCP secret, is left alone and answers `404`.
#[utoipa::path(
    delete,
    path = "/api/v1/mcp/secrets/{secret}",
    operation_id = "discardMcpSecret",
    params(("secret" = Uuid, Path, description = "The credential reference returned when it was stored")),
    responses((status = 204), (status = 404, description = "Nothing was discarded"))
)]
pub(crate) async fn discard_mcp_secret(
    State(state): State<AppState>,
    Path(secret): Path<Uuid>,
) -> StatusCode {
    if state.service.discard_mcp_secret(secret).await {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}
