//! Cryptomator vaults over HTTP (task 0535): the folder must lie inside the accessible roots, an
//! unlocked vault browses like any folder, and a server reached over plain HTTP from the network
//! refuses passphrases.
#![allow(clippy::unwrap_used, missing_docs)]

use crate::common;

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;

use common::TestServer;
use fm_application::FileManagerService;
use fm_domain::Location;
use fm_events::EventBus;
use fm_server::config::ServerConfig;
use fm_transport_dto::{LocationDto, RuntimeKindDto};
use reqwest::StatusCode;
use serde_json::{Value, json};

async fn spawn(roots: Vec<PathBuf>, bind_address: IpAddr) -> TestServer {
    let workspace_directory = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        dev_mode_auth_disabled: true,
        roots,
        bind_address,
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

async fn post(server: &TestServer, path: &str, body: Value) -> (StatusCode, Value) {
    let response = reqwest::Client::new()
        .post(format!("{}/api/v1/{path}", server.base_url))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = response.status();
    (status, response.json().await.unwrap_or(Value::Null))
}

fn folder(path: &std::path::Path) -> Value {
    let location: LocationDto = Location::from_native_path(path).unwrap().into();
    serde_json::to_value(location).unwrap()
}

#[tokio::test]
async fn a_vault_is_created_inside_the_roots_browsed_and_locked() {
    let allowed = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = allowed.path().canonicalize().unwrap();
    let server = spawn(vec![root.clone()], IpAddr::V4(Ipv4Addr::LOCALHOST)).await;

    let elsewhere = json!({
        "folder": folder(&outside.path().canonicalize().unwrap()),
        "passphrase": "correct horse"
    });
    for route in ["create", "unlock"] {
        let path = format!("encrypted-folders/{route}");
        let (status, _) = post(&server, &path, elsewhere.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{route}");
    }
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);

    let request = json!({ "folder": folder(&root), "passphrase": "correct horse" });
    let (status, created) = post(&server, "encrypted-folders/create", request).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert!(created["recoveryKey"].as_str().unwrap().len() > 64);
    let vault = created["location"].clone();

    let list = json!({
        "workspaceId": "00000000-0000-4000-8000-000000000003",
        "requestId": "00000000-0000-4000-8000-000000000001",
        "paneId": "00000000-0000-4000-8000-000000000002",
        "location": vault
    });
    let (status, listed) = post(&server, "directories/list", list.clone()).await;
    assert_eq!(status, StatusCode::OK, "{listed}");

    let (_, locked) = post(
        &server,
        "encrypted-folders/lock",
        json!({ "location": vault }),
    )
    .await;
    assert_eq!(locked["unlocked"], json!([]), "{locked}");
    let (status, _) = post(&server, "directories/list", list).await;
    assert_ne!(status, StatusCode::OK);

    let wrong = json!({ "folder": folder(&root), "passphrase": "battery staple" });
    let (status, body) = post(&server, "encrypted-folders/unlock", wrong).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["details"]["reason"], "encryptedFolderWrongSecret",
        "{body}"
    );
}

#[tokio::test]
async fn plain_http_from_the_network_gets_no_passphrase_requests() {
    let allowed = tempfile::tempdir().unwrap();
    let root = allowed.path().canonicalize().unwrap();
    let server = spawn(vec![root.clone()], IpAddr::V4(Ipv4Addr::UNSPECIFIED)).await;
    let request = json!({ "folder": folder(&root), "passphrase": "correct horse" });
    let (status, body) = post(&server, "encrypted-folders/create", request).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(!root.join("vault.cryptomator").exists());
}
