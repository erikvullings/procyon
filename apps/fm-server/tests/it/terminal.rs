//! The browser host's embedded terminal over WebSocket (task 0515): who gets it, and that it is a
//! working shell. Test names start with `terminal_` so `nextest run -p fm-server terminal` finds
//! them.

use crate::common;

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

/// A local server without authentication, which has to ask for the terminal.
fn unauthenticated(config: &mut ServerConfig) {
    config.dev_mode_auth_disabled = true;
    config.enable_terminal = true;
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
    let (server, _) = spawn(unauthenticated).await;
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
    let (server, _) = spawn(unauthenticated).await;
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

    let token = terminal_token(&server, &device).await;
    let query = format!("?token={token}");
    assert!(connect(&server, &query, None).await.is_ok());
    assert_eq!(connect(&server, &query, None).await.err(), Some(401));
}

async fn terminal_token(server: &TestServer, device: &str) -> String {
    let minted: Value = reqwest::Client::new()
        .post(format!("{}/api/v1/auth/media-token", server.base_url))
        .bearer_auth(device)
        .json(&json!({ "path": "/api/v1/terminal" }))
        .send()
        .await
        .expect("media token request")
        .json()
        .await
        .expect("media token JSON");
    assert!(minted["expiresInSeconds"].as_u64().expect("lifetime") <= 30);
    minted["token"].as_str().expect("token").to_owned()
}

#[cfg(unix)]
async fn read_until(socket: &mut Socket, text: &str) -> String {
    let mut output = String::new();
    while !output.contains(text) {
        if let Message::Binary(bytes) = next(socket).await {
            output.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    output
}

/// Types `echo` of the shell's process id and returns it.
#[cfg(unix)]
async fn shell_pid(socket: &mut Socket) -> String {
    socket
        .send(Message::binary(b"echo pid-$$-end\n".to_vec()))
        .await
        .expect("input sends");
    let mut output = String::new();
    loop {
        output.push_str(&read_until(socket, "-end").await);
        // The echoed command line holds `$$`, the output the number.
        let pid = output
            .split("pid-")
            .filter_map(|part| part.split_once("-end").map(|(pid, _)| pid))
            .find(|pid| !pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit()));
        if let Some(pid) = pid {
            return pid.to_owned();
        }
    }
}

#[cfg(unix)]
async fn gone(pid: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("kill runs")
        .success()
    {
        assert!(std::time::Instant::now() < deadline, "the shell survived");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[cfg(unix)]
#[tokio::test]
async fn terminal_close_is_heard_by_every_view_and_the_next_open_is_a_new_shell() {
    let (server, _) = spawn(unauthenticated).await;
    let folder = tempfile::tempdir().expect("temp directory");
    let mut first = connect(&server, "", None).await.expect("upgrade");
    open(&mut first, folder.path()).await;
    assert_eq!(next_reply(&mut first).await["type"], "opened");
    let pid = shell_pid(&mut first).await;
    let mut second = connect(&server, "", None).await.expect("upgrade");
    open(&mut second, folder.path()).await;
    assert_eq!(next_reply(&mut second).await["type"], "opened");
    assert_eq!(shell_pid(&mut second).await, pid);

    first
        .send(Message::text(json!({"type": "close"}).to_string()))
        .await
        .expect("close sends");
    assert_eq!(next_reply(&mut second).await["type"], "exited");
    gone(&pid).await;

    let mut third = connect(&server, "", None).await.expect("upgrade");
    open(&mut third, folder.path()).await;
    assert_eq!(next_reply(&mut third).await["type"], "opened");
    assert_ne!(shell_pid(&mut third).await, pid);
}

#[cfg(unix)]
#[tokio::test]
async fn terminal_shell_of_a_revoked_device_ends_without_a_connection() {
    let store = tempfile::tempdir().expect("temp directory");
    let path = store.path().join("paired-devices.json");
    let secret = ServerConfig::default().session_secret;
    let manager =
        fm_server::auth::SessionManager::new(secret.clone(), false).with_device_store(path.clone());
    let revoked = manager.issue_token().as_str().to_owned();
    let operator = manager.issue_token().as_str().to_owned();
    let (server, _) = spawn(|config| {
        config.session_secret = secret;
        config.device_store_path = Some(path);
    })
    .await;
    let folder = tempfile::tempdir().expect("temp directory");
    let query = format!("?token={}", terminal_token(&server, &revoked).await);
    let mut socket = connect(&server, &query, None).await.expect("upgrade");
    open(&mut socket, folder.path()).await;
    assert_eq!(next_reply(&mut socket).await["type"], "opened");
    let pid = shell_pid(&mut socket).await;
    socket.close(None).await.expect("closes");

    let id = revoked.split('.').nth(2).expect("a device id");
    let response = reqwest::Client::new()
        .delete(format!("{}/api/v1/auth/devices/{id}", server.base_url))
        .bearer_auth(&operator)
        .send()
        .await
        .expect("revoke request");
    assert_eq!(response.status(), reqwest::StatusCode::NO_CONTENT);
    gone(&pid).await;
}
