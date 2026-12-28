//! HTTP coverage for the window toolbar layout (task 0332): unset reads as `null`, a saved layout
//! round-trips, an invalid layout is rejected with a typed error, and reset restores the default.

use crate::common;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use common::TestServer;
use fm_application::FileManagerService;
use fm_events::EventBus;
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;
use reqwest::StatusCode;
use serde_json::{Value, json};

async fn spawn() -> TestServer {
    let workspace_directory = tempfile::tempdir().expect("must create workspace directory");
    let config = ServerConfig {
        dev_mode_auth_disabled: true,
        roots: vec![workspace_directory.path().to_path_buf()],
        bind_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 0,
        workspace_directory: workspace_directory.path().to_path_buf(),
        settings_directory: workspace_directory.path().join("config"),
        ..ServerConfig::default()
    };
    let service = Arc::new(FileManagerService::from_config(
        fm_application::ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            config.workspace_directory.clone(),
            config.settings_directory.clone(),
        )
        .events(EventBus::new(8)),
    ));
    TestServer::spawn_with_service(config, service, workspace_directory).await
}

#[tokio::test]
async fn saved_toolbar_layout_round_trips_and_resets_to_the_default() {
    let server = spawn().await;
    let client = reqwest::Client::new();
    let url = format!("{}/api/v1/toolbar-layout", server.base_url);

    let unset: Value = client.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(unset, Value::Null);

    let layout = json!({
        "items": [
            { "kind": "action", "actionId": "core.copy", "labels": "icon-text" },
            { "kind": "separator" },
            { "kind": "action", "actionId": "core.palette", "labels": "icon" },
            { "kind": "overflow" },
        ],
        "sidebar": [{ "kind": "action", "actionId": "core.copyPath" }]
    });
    let saved = client.put(&url).json(&layout).send().await.unwrap();
    assert_eq!(saved.status(), StatusCode::OK);
    assert_eq!(saved.json::<Value>().await.unwrap(), layout);

    let stored: Value = client.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(stored, layout);

    let reset = client.delete(&url).send().await.unwrap();
    assert_eq!(reset.status(), StatusCode::NO_CONTENT);
    let after: Value = client.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(after, Value::Null);
}

#[tokio::test]
async fn invalid_toolbar_layout_is_rejected_and_nothing_is_stored() {
    let server = spawn().await;
    let client = reqwest::Client::new();
    let url = format!("{}/api/v1/toolbar-layout", server.base_url);

    let duplicate = json!({
        "items": [
            { "kind": "action", "actionId": "core.copy", "labels": "icon" },
            { "kind": "action", "actionId": "core.copy", "labels": "icon-text" },
        ]
    });
    let rejected = client.put(&url).json(&duplicate).send().await.unwrap();
    assert_eq!(rejected.status(), StatusCode::BAD_REQUEST);

    let stored: Value = client.get(&url).send().await.unwrap().json().await.unwrap();
    assert_eq!(stored, Value::Null);
}
