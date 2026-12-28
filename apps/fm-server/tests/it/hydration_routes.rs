//! Download-now and free-space route coverage (task 0164).

use crate::common;

use common::TestServer;
use fm_application::FileManagerService;
use fm_events::EventBus;
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;
use std::sync::Arc;

async fn spawn() -> (TestServer, tempfile::TempDir) {
    let workspace_directory = tempfile::tempdir().expect("must create workspace directory");
    let fixture_directory = tempfile::tempdir().expect("must create fixture directory");
    let config = ServerConfig {
        workspace_directory: workspace_directory.path().to_path_buf(),
        settings_directory: workspace_directory.path().join("config"),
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
    (
        TestServer::spawn_with_service(config, service, workspace_directory).await,
        fixture_directory,
    )
}

fn location_body(path: &std::path::Path) -> serde_json::Value {
    let uri = fm_domain::Location::from_native_path(path)
        .expect("path must become a location")
        .uri;
    serde_json::json!({ "location": { "providerId": "local", "uri": uri } })
}

#[tokio::test]
async fn download_route_reports_a_local_file_as_already_local_without_reading_it() {
    let (server, fixtures) = spawn().await;
    let path = fixtures.path().join("local.txt");
    std::fs::write(&path, b"already here").expect("must write fixture");

    let response = reqwest::Client::new()
        .post(format!("{}/api/v1/entries/download", server.base_url))
        .json(&location_body(&path))
        .send()
        .await
        .expect("request must succeed");

    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = response.json().await.expect("body must be JSON");
    assert_eq!(body, serde_json::json!({ "status": "alreadyLocal" }));
}

#[tokio::test]
async fn download_route_rejects_a_folder() {
    let (server, fixtures) = spawn().await;
    let folder = fixtures.path().join("folder");
    std::fs::create_dir(&folder).expect("must create folder");

    let response = reqwest::Client::new()
        .post(format!("{}/api/v1/entries/download", server.base_url))
        .json(&location_body(&folder))
        .send()
        .await
        .expect("request must succeed");

    assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn free_space_route_rejects_a_file_that_is_not_an_icloud_copy() {
    let (server, fixtures) = spawn().await;
    let path = fixtures.path().join("plain.txt");
    std::fs::write(&path, b"not in iCloud").expect("must write fixture");

    let response = reqwest::Client::new()
        .post(format!(
            "{}/api/v1/entries/free-local-space",
            server.base_url
        ))
        .json(&location_body(&path))
        .send()
        .await
        .expect("request must succeed");

    assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
    assert_eq!(std::fs::read(&path).expect("file kept"), b"not in iCloud");
}

#[tokio::test]
async fn keep_downloaded_route_rejects_a_file_that_is_not_a_onedrive_file() {
    let (server, fixtures) = spawn().await;
    let path = fixtures.path().join("plain.txt");
    std::fs::write(&path, b"not in OneDrive").expect("must write fixture");

    let response = reqwest::Client::new()
        .post(format!(
            "{}/api/v1/entries/keep-downloaded",
            server.base_url
        ))
        .json(&location_body(&path))
        .send()
        .await
        .expect("request must succeed");

    assert_eq!(response.status(), reqwest::StatusCode::BAD_REQUEST);
}
