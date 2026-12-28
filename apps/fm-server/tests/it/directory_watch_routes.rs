//! Route coverage for the directory tree's folder watches (task 0517).

use crate::common;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use common::{TestServer, build_with_room};
use fm_application::FileManagerService;
use fm_domain::Location;
use fm_events::EventBus;
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;
use serde_json::{Value, json};
use uuid::Uuid;

/// A server that only exposes `accessible`.
async fn server_with_root(accessible: &std::path::Path) -> TestServer {
    let directory = tempfile::tempdir().expect("must create a temp workspace directory");
    let config = ServerConfig {
        bind_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 0,
        workspace_directory: directory.path().to_path_buf(),
        settings_directory: directory.path().join("config"),
        roots: vec![accessible.to_path_buf()],
        dev_mode_auth_disabled: true,
        ..ServerConfig::default()
    };
    let service_config = fm_application::ServiceConfig::new(
        RuntimeKindDto::BrowserServer,
        config.workspace_directory.clone(),
        config.settings_directory.clone(),
    )
    .events(EventBus::new(8));
    let service = Arc::new(build_with_room(move || {
        FileManagerService::from_config(service_config)
    }));
    TestServer::spawn_with_service(config, service, directory).await
}

fn location_json(path: &std::path::Path) -> Value {
    let location = Location::from_native_path(path).expect("temp path must be representable");
    json!({ "providerId": location.provider_id.as_str(), "uri": location.uri })
}

async fn new_workspace(server: &TestServer) -> String {
    let response = reqwest::Client::new()
        .post(format!("{}/api/v1/workspaces", server.base_url))
        .json(&json!({ "name": "Watched" }))
        .send()
        .await
        .expect("request must succeed");
    let body: Value = response.json().await.expect("body must be JSON");
    body["id"].as_str().expect("workspace id").to_owned()
}

async fn watch(server: &TestServer, workspace_id: &str, locations: Value) -> reqwest::StatusCode {
    reqwest::Client::new()
        .post(format!("{}/api/v1/directories/watches", server.base_url))
        .json(&json!({ "workspaceId": workspace_id, "locations": locations }))
        .send()
        .await
        .expect("request must succeed")
        .status()
}

#[tokio::test]
async fn watches_are_limited_to_accessible_roots() {
    let allowed = tempfile::tempdir().expect("temp dir");
    let outside = tempfile::tempdir().expect("temp dir");
    let server = server_with_root(allowed.path()).await;
    let workspace = new_workspace(&server).await;

    let inside = location_json(allowed.path());
    assert_eq!(
        watch(&server, &workspace, json!([inside])).await,
        reqwest::StatusCode::NO_CONTENT
    );
    assert_eq!(
        watch(
            &server,
            &workspace,
            json!([inside, location_json(outside.path())])
        )
        .await,
        reqwest::StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn watches_for_an_unknown_workspace_are_refused() {
    let allowed = tempfile::tempdir().expect("temp dir");
    let server = server_with_root(allowed.path()).await;

    assert_eq!(
        watch(
            &server,
            &Uuid::new_v4().to_string(),
            json!([location_json(allowed.path())])
        )
        .await,
        reqwest::StatusCode::NOT_FOUND
    );
}
