//! Servers found on the local network (task 0541).

use axum::Json;
use axum::extract::{Extension, State};
use fm_transport_dto::{ApplicationErrorDto, MountNetworkHostRequestDto, NetworkHostsDto};
use tower_http::request_id::RequestId;

use crate::error::{ApiError, extract_request_id};
use crate::state::AppState;

/// Lists the servers found on the local network.
#[utoipa::path(
    get,
    path = "/api/v1/network/hosts",
    operation_id = "getNetworkHosts",
    responses((status = 200, description = "Discovered hosts", body = NetworkHostsDto))
)]
pub(crate) async fn get_network_hosts(State(state): State<AppState>) -> Json<NetworkHostsDto> {
    Json(state.service.network_hosts())
}

/// Opens a discovered SMB host in the operating system's file browser.
#[utoipa::path(
    post,
    path = "/api/v1/network/mount",
    operation_id = "mountNetworkHost",
    request_body = MountNetworkHostRequestDto,
    responses(
        (status = 204, description = "Opened"),
        (status = 400, description = "Unknown host", body = ApplicationErrorDto),
        (status = 502, description = "The operating system refused", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn mount_network_host(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<MountNetworkHostRequestDto>,
) -> Result<axum::http::StatusCode, ApiError> {
    state
        .service
        .mount_network_host(&request.host)
        .await
        .map(|()| axum::http::StatusCode::NO_CONTENT)
        .map_err(|error| ApiError::new(error, extract_request_id(&request_id)))
}
