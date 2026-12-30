//! The browser host's embedded terminal (task 0515): a WebSocket that drives one shell on the
//! server. It is remote code execution for whoever holds a session token, so it only exists when
//! [`ServerConfig::terminal_enabled`](crate::config::ServerConfig::terminal_enabled) allows it.
//!
//! Input and output travel as binary frames, everything else as JSON text frames. A shell outlives
//! its socket, as in the desktop app: opening the same folder again reattaches and replays it.
//! Shells and sockets are limited, unattended idle shells are ended, and revoking a paired device
//! ends every shell it saw, connected or not.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Extension, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use fm_terminal::{
    OpenTerminal, TerminalAttachment, TerminalEvent, TerminalLimits, TerminalRegistry,
    TerminalSink, TerminalSize,
};
use fm_transport_dto::LocationDto;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::accessible_roots::validate_location;
use crate::auth::DeviceId;
use crate::state::AppState;

/// Largest frame a client may send; a large paste is well below it.
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
/// Output waiting for a slow client beyond this ends the connection instead of growing.
const MAX_QUEUED_BYTES: usize = 32 * 1024 * 1024;
/// How long a new socket has to say which shell it wants.
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// How often a connection checks that its device has not been revoked.
const REVOCATION_CHECK: Duration = Duration::from_secs(15);
/// A client that takes longer than this to accept one frame is dropped.
const SEND_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a client has to answer the closing frame.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
/// The most terminal connections served at once.
pub(crate) const MAX_SOCKETS: usize = 64;
/// How many shells a server keeps, and how long an unattended quiet one lasts.
pub(crate) const LIMITS: TerminalLimits = TerminalLimits {
    max_sessions: 32,
    idle_timeout: Duration::from_secs(60 * 60),
};

#[derive(Debug, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type"
)]
enum Request {
    Open {
        location: LocationDto,
        columns: u16,
        rows: u16,
        shell_integration: bool,
    },
    Resize {
        columns: u16,
        rows: u16,
    },
    Close,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
enum Reply {
    Opened,
    Exited,
    Error { message: String },
}

/// Upgrades `GET /api/v1/terminal`. Not part of the OpenAPI document: it is a WebSocket.
pub(crate) async fn connect(
    State(state): State<AppState>,
    device: Option<Extension<DeviceId>>,
    headers: HeaderMap,
    uri: Uri,
    upgrade: WebSocketUpgrade,
) -> Response {
    let Some(registry) = state.terminal.clone() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Browsers apply no CORS rules to WebSockets, so any page could otherwise connect.
    if !origin_is_allowed(&state.cors_allowed_origins, &headers, &uri) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(permit) = Arc::clone(&state.terminal_sockets).try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let device = device.map(|Extension(device)| device);
    upgrade
        .max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| async move {
            serve(socket, state, registry, device).await;
            drop(permit);
        })
}

/// No `Origin` (not a browser), a configured CORS origin, or the server's own.
fn origin_is_allowed(allowed: &[String], headers: &HeaderMap, uri: &Uri) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .or_else(|| uri.authority().map(|authority| authority.as_str()));
    allowed.iter().any(|entry| entry == origin)
        || origin
            .split_once("://")
            .is_some_and(|(_, authority)| Some(authority) == host)
}

/// Sends one frame; `false` when the client is gone or too slow to take it.
async fn send(socket: &mut WebSocket, message: Message) -> bool {
    matches!(
        tokio::time::timeout(SEND_TIMEOUT, socket.send(message)).await,
        Ok(Ok(()))
    )
}

async fn reply(socket: &mut WebSocket, message: &Reply) -> bool {
    let text = serde_json::to_string(message).expect("a terminal reply serialises");
    send(socket, Message::Text(text.into())).await
}

/// Sends the closing frame and reads until the client answers. A socket closed with unread input
/// is reset instead, which can lose the last reply still on its way.
async fn close(mut socket: WebSocket) {
    if send(&mut socket, Message::Close(None)).await {
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, async {
            while matches!(socket.recv().await, Some(Ok(_))) {}
        })
        .await;
    }
}

/// Takes the connection's view off its shell however the connection ends.
struct View {
    registry: Arc<TerminalRegistry>,
    attachment: TerminalAttachment,
}

impl Drop for View {
    fn drop(&mut self) {
        self.registry.detach(&self.attachment);
    }
}

/// The first message: which shell to open.
async fn requested_open(socket: &mut WebSocket) -> Option<Request> {
    let message = tokio::time::timeout(OPEN_TIMEOUT, socket.recv()).await;
    let Ok(Some(Ok(Message::Text(text)))) = message else {
        return None;
    };
    serde_json::from_str(&text).ok()
}

async fn serve(
    mut socket: WebSocket,
    state: AppState,
    registry: Arc<TerminalRegistry>,
    device: Option<DeviceId>,
) {
    let Some(Request::Open {
        location,
        columns,
        rows,
        shell_integration,
    }) = requested_open(&mut socket).await
    else {
        return;
    };
    if let Err(error) = validate_location(&location, &state.accessible_roots) {
        let _ = reply(
            &mut socket,
            &Reply::Error {
                message: error.to_string(),
            },
        )
        .await;
        return;
    }

    let (sender, mut events) = mpsc::unbounded_channel::<TerminalEvent>();
    let queued = Arc::new(AtomicUsize::new(0));
    let sink_queued = Arc::clone(&queued);
    let sink: TerminalSink = Box::new(move |event| {
        if let TerminalEvent::Output(bytes) = &event
            && sink_queued.fetch_add(bytes.len(), Ordering::Relaxed) > MAX_QUEUED_BYTES
        {
            return false;
        }
        sender.send(event).is_ok()
    });

    let uri = location.uri.clone();
    let native_path = fm_domain::Location::from(location).to_native_path().ok();
    let size = TerminalSize { columns, rows };
    let request = OpenTerminal {
        location_uri: &uri,
        native_path: native_path.as_deref(),
        size,
        shell_integration,
        owner: device.map(|device| device.0),
    };
    let attachment = match registry.open(&state.service, request, sink).await {
        Ok(attachment) => attachment,
        Err(error) => {
            let _ = reply(
                &mut socket,
                &Reply::Error {
                    message: error.to_string(),
                },
            )
            .await;
            return;
        }
    };
    tracing::info!(location = %uri, "terminal attached");
    let view = View {
        registry: Arc::clone(&registry),
        attachment,
    };
    let session = view.attachment.session.as_str();
    let revoked = || device.filter(|device| state.session_manager.is_revoked(*device));
    // A device revoked while its shell was opening was not yet listed as an owner of it.
    if let Some(device) = revoked() {
        registry.close_owned_by(device.0);
        return;
    }
    if !reply(&mut socket, &Reply::Opened).await {
        return;
    }

    let mut revocation = tokio::time::interval(REVOCATION_CHECK);
    loop {
        tokio::select! {
            () = state.session_end.cancelled() => break,
            _ = revocation.tick() => {
                if let Some(device) = revoked() {
                    registry.close_owned_by(device.0);
                    break;
                }
            }
            event = events.recv() => match event {
                Some(TerminalEvent::Output(bytes)) => {
                    queued.fetch_sub(bytes.len(), Ordering::Relaxed);
                    // Output already waiting is not for a device revoked meanwhile.
                    if revoked().is_some() || !send(&mut socket, Message::Binary(bytes.into())).await {
                        break;
                    }
                }
                Some(TerminalEvent::Exited) => {
                    let _ = reply(&mut socket, &Reply::Exited).await;
                    break;
                }
                // The sink was dropped because the client fell too far behind.
                None => break,
            },
            message = socket.recv() => {
                let Some(Ok(message)) = message else { break };
                let result = match message {
                    Message::Binary(bytes) => registry.write(session, &bytes).await,
                    Message::Text(text) => match serde_json::from_str::<Request>(&text) {
                        Ok(Request::Resize { columns, rows }) => {
                            registry.resize(session, TerminalSize { columns, rows }).await
                        }
                        Ok(Request::Close) => {
                            registry.close(session);
                            break;
                        }
                        Ok(Request::Open { .. }) | Err(_) => break,
                    },
                    Message::Close(_) => break,
                    Message::Ping(_) | Message::Pong(_) => Ok(()),
                };
                if let Err(error) = result {
                    tracing::debug!(%error, "terminal request failed");
                }
            }
        }
    }
    // The view is taken off its shell before the wait for the client.
    drop(view);
    close(socket).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(origin: &'static str, host: &'static str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, HeaderValue::from_static(origin));
        headers.insert(header::HOST, HeaderValue::from_static(host));
        headers
    }

    #[test]
    fn only_the_server_itself_and_configured_origins_may_connect() {
        let allowed = vec!["https://app.example.com".to_owned()];
        let uri = Uri::from_static("/api/v1/terminal");
        let allows = |origin, host| origin_is_allowed(&allowed, &headers(origin, host), &uri);
        assert!(allows("http://127.0.0.1:8787", "127.0.0.1:8787"));
        assert!(allows("https://app.example.com", "127.0.0.1:8787"));
        assert!(!allows("https://evil.example.net", "127.0.0.1:8787"));
        assert!(!allows("http://127.0.0.1:9999", "127.0.0.1:8787"));
        assert!(!allows("null", "127.0.0.1:8787"));
        assert!(origin_is_allowed(&allowed, &HeaderMap::new(), &uri));
    }
}
