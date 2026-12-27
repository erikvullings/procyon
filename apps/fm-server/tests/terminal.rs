//! The browser host's embedded terminal over WebSocket (task 0515): who gets it, and that it is a
//! working shell. Test names start with `terminal_` so `nextest run -p fm-server terminal` finds
//! them.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{TestServer, build_with_room, file_uri};
use fm_application::FileManagerService;
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

async fn spawn(change: impl FnOnce(&mut ServerConfig)) -> (TestServer, ServerConfig) {
    let directory = tempfile::tempdir().expect("temp directory");
    let mut config = ServerConfig {
        port: 0,
        workspace_directory: directory.path().to_path_buf(),
        settings_directory: directory.path().join("config"),
        ..ServerConfig::default()
    };
    change(&mut config);
    let service_config = fm_application::ServiceConfig::new(
        RuntimeKindDto::BrowserServer,
        config.workspace_directory.clone(),
        config.settings_directory.clone(),
    );
    let service = Arc::new(build_with_room(move || {
        FileManagerService::from_config(service_config)
    }));
    let server = TestServer::spawn_with_service(config.clone(), service, directory).await;
    (server, config)
}

/// Connects to the terminal, or returns the HTTP status that refused the upgrade.
async fn connect(server: &TestServer, query: &str, origin: Option<&str>) -> Result<Socket, u16> {
    let url = format!(
        "{}/api/v1/terminal{query}",
        server.base_url.replacen("http", "ws", 1)
    );
    let mut request = url.into_client_request().expect("websocket request");
    if let Some(origin) = origin {
        request
            .headers_mut()
            .insert("origin", origin.parse().expect("origin header"));
    }
    match connect_async(request).await {
        Ok((socket, _)) => Ok(socket),
        Err(Error::Http(response)) => Err(response.status().as_u16()),
        Err(error) => panic!("websocket failed: {error}"),
    }
}

async fn open(socket: &mut Socket, folder: &std::path::Path) {
    let request = json!({
        "type": "open",
        "location": { "providerId": "local", "uri": file_uri(folder) },
        "columns": 80,
        "rows": 24,
        "shellIntegration": false,
    });
    socket
        .send(Message::text(request.to_string()))
        .await
        .expect("open sends");
}

async fn next(socket: &mut Socket) -> Message {
    tokio::time::timeout(Duration::from_secs(30), socket.next())
        .await
        .expect("the server answers in time")
        .expect("the socket is open")
        .expect("a readable message")
}

/// The next JSON reply, skipping output.
async fn next_reply(socket: &mut Socket) -> Value {
    loop {
        if let Message::Text(text) = next(socket).await {
            return serde_json::from_str(&text).expect("a JSON reply");
        }
    }
}

async fn embedded_terminal(server: &TestServer, token: Option<&str>) -> bool {
    let mut request = reqwest::Client::new().get(format!("{}/api/v1/runtime", server.base_url));
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    let capabilities: Value = request
        .send()
        .await
        .expect("runtime request")
        .json()
        .await
        .expect("runtime JSON");
    capabilities["embeddedTerminal"].as_bool().expect("a flag")
}

#[cfg(unix)]
#[tokio::test]
async fn terminal_runs_commands_resizes_and_closes() {
    let (server, _) = spawn(|config| config.dev_mode_auth_disabled = true).await;
    assert!(embedded_terminal(&server, None).await);
    let folder = tempfile::tempdir().expect("temp directory");
    let mut socket = connect(&server, "", None).await.expect("upgrade");
    open(&mut socket, folder.path()).await;
    assert_eq!(next_reply(&mut socket).await["type"], "opened");

    socket
        .send(Message::text(
            json!({"type": "resize", "columns": 101, "rows": 30}).to_string(),
        ))
        .await
        .expect("resize sends");
    // The arithmetic and `stty` show output, which differs from the echoed input.
    socket
        .send(Message::binary(b"stty size; echo sum-$((40+2))\n".to_vec()))
        .await
        .expect("input sends");
    let mut output = String::new();
    while !(output.contains("sum-42") && output.contains("30 101")) {
        if let Message::Binary(bytes) = next(&mut socket).await {
            output.push_str(&String::from_utf8_lossy(&bytes));
        }
    }

    socket
        .send(Message::binary(b"exit\n".to_vec()))
        .await
        .expect("exit sends");
    assert_eq!(next_reply(&mut socket).await["type"], "exited");
}

#[tokio::test]
async fn terminal_is_refused_on_a_restricted_server_until_enabled() {
    let root = tempfile::tempdir().expect("temp directory");
    let restricted = |config: &mut ServerConfig| {
        config.dev_mode_auth_disabled = true;
        config.roots = vec![root.path().to_path_buf()];
    };
    let (server, _) = spawn(restricted).await;
    assert!(!embedded_terminal(&server, None).await);
    assert_eq!(connect(&server, "", None).await.err(), Some(404));

    let (server, _) = spawn(|config| {
        restricted(config);
        config.enable_terminal = true;
    })
    .await;
    assert!(embedded_terminal(&server, None).await);
    let outside = tempfile::tempdir().expect("temp directory");
    let mut socket = connect(&server, "", None).await.expect("upgrade");
    open(&mut socket, outside.path()).await;
    assert_eq!(next_reply(&mut socket).await["type"], "error");
}

#[tokio::test]
async fn terminal_refuses_another_web_page() {
    let (server, _) = spawn(|config| config.dev_mode_auth_disabled = true).await;
    let refused = connect(&server, "", Some("https://evil.example.net")).await;
    assert_eq!(refused.err(), Some(403));
    assert!(connect(&server, "", Some(&server.base_url)).await.is_ok());
}

#[tokio::test]
async fn terminal_needs_a_session_token() {
    let (server, config) = spawn(|_| {}).await;
    assert_eq!(connect(&server, "", None).await.err(), Some(401));

    let device = fm_server::auth::SessionManager::new(config.session_secret.clone(), false)
        .issue_token()
        .as_str()
        .to_owned();
    // The long-lived device token never travels in a URL.
    let leaked = connect(&server, &format!("?token={device}"), None).await;
    assert_eq!(leaked.err(), Some(401));

    let minted: Value = reqwest::Client::new()
        .post(format!("{}/api/v1/auth/media-token", server.base_url))
        .bearer_auth(&device)
        .json(&json!({ "path": "/api/v1/terminal" }))
        .send()
        .await
        .expect("media token request")
        .json()
        .await
        .expect("media token JSON");
    let token = minted["token"].as_str().expect("token");
    assert!(
        connect(&server, &format!("?token={token}"), None)
            .await
            .is_ok()
    );
}
