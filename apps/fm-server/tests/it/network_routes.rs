//! Network discovery routes (task 0541): off unless the operator allows it, never mounting an
//! unknown host.

use crate::common;

use std::sync::Arc;

use common::TestServer;
use fm_application::FileManagerService;
use fm_events::EventBus;
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;

async fn spawn() -> (TestServer, Arc<FileManagerService>) {
    let root = tempfile::tempdir().expect("must create test root");
    let config = ServerConfig {
        workspace_directory: root.path().join("workspaces"),
        settings_directory: root.path().join("settings"),
        port: 0,
        dev_mode_auth_disabled: true,
        ..ServerConfig::default()
    };
    let service = Arc::new(FileManagerService::from_config(
        fm_application::ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            config.workspace_directory.clone(),
            config.settings_directory.clone(),
        )
        .events(EventBus::default()),
    ));
    let server = TestServer::spawn_with_service(config, Arc::clone(&service), root).await;
    (server, service)
}

#[tokio::test]
async fn a_server_host_does_not_browse_the_network_unless_its_operator_allows_it() {
    let (server, service) = spawn().await;
    let url = format!("{}/api/v1/network/hosts", server.base_url);

    let body: serde_json::Value = reqwest::get(&url)
        .await
        .expect("request")
        .json()
        .await
        .expect("JSON");
    assert_eq!(body["available"], false);
    assert_eq!(body["hosts"], serde_json::json!([]));

    service.allow_network_discovery();
    let body: serde_json::Value = reqwest::get(&url)
        .await
        .expect("request")
        .json()
        .await
        .expect("JSON");
    assert_eq!(body["available"], true);
    assert_eq!(
        body["enabled"], false,
        "allowed is not the same as switched on"
    );
    assert_eq!(body["hosts"], serde_json::json!([]));
}

#[tokio::test]
async fn mounting_a_host_nobody_discovered_is_refused() {
    let (server, service) = spawn().await;
    service.allow_network_discovery();
    let response = reqwest::Client::new()
        .post(format!("{}/api/v1/network/mount", server.base_url))
        .json(&serde_json::json!({ "host": "evil; rm -rf" }))
        .send()
        .await
        .expect("request");
    assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
}
