//! The vault over HTTP (task 0555): the file must lie inside the accessible roots, details carry
//! no secrets, and a server reached over plain HTTP from the network refuses.
#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use common::TestServer;
use fm_application::FileManagerService;
use fm_events::EventBus;
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;
use reqwest::StatusCode;
use serde_json::{Value, json};

async fn spawn(roots: Vec<std::path::PathBuf>, bind_address: IpAddr) -> TestServer {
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
        .post(format!("{}/api/v1/vault/{path}", server.base_url))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = response.status();
    (status, response.json().await.unwrap_or(Value::Null))
}

#[tokio::test]
async fn a_vault_is_created_inside_the_roots_and_hands_out_secrets_one_at_a_time() {
    let allowed = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = allowed.path().canonicalize().unwrap();
    let server = spawn(vec![root.clone()], IpAddr::V4(Ipv4Addr::LOCALHOST)).await;

    let elsewhere = outside.path().join("v.age");
    let (status, _) = post(
        &server,
        "create",
        json!({ "path": elsewhere, "password": "m" }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(!elsewhere.exists());
    let (status, _) = post(&server, "probe", json!({ "path": elsewhere })).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let path = root.join("v.age");
    let (_, found) = post(&server, "probe", json!({ "path": path })).await;
    assert_eq!(found["exists"], false, "{found}");
    let (status, _) = post(&server, "create", json!({ "path": path, "password": "m" })).await;
    assert_eq!(status, StatusCode::OK);

    let (status, item) = post(
        &server,
        "items/save",
        json!({
            "id": null, "expectedModified": null, "kind": "website", "title": "Site", "tags": [], "notes": "",
            "fields": { "password": "s3cret" }, "custom": [], "totp": null, "recoveryCodes": null
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!item.to_string().contains("s3cret"));

    let target = json!({ "id": item["id"], "target": { "type": "field", "name": "password" } });
    let (_, secret) = post(&server, "items/reveal", target.clone()).await;
    assert_eq!(secret["value"], "s3cret");

    post(&server, "lock", json!({})).await;
    let (status, body) = post(&server, "items/reveal", target).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["details"]["reason"], "vaultLocked", "{body}");
}

#[tokio::test]
async fn plain_http_from_the_network_is_refused() {
    let allowed = tempfile::tempdir().unwrap();
    let root = allowed.path().canonicalize().unwrap();
    let server = spawn(vec![root.clone()], IpAddr::V4(Ipv4Addr::UNSPECIFIED)).await;
    let (status, body) = post(
        &server,
        "create",
        json!({ "path": root.join("v.age"), "password": "m" }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(!root.join("v.age").exists());
}

#[tokio::test]
async fn an_import_reads_only_inside_the_roots_and_a_server_has_no_key_store() {
    let allowed = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = allowed.path().canonicalize().unwrap();
    let server = spawn(vec![root.clone()], IpAddr::V4(Ipv4Addr::LOCALHOST)).await;
    let path = root.join("v.age");
    post(&server, "create", json!({ "path": path, "password": "m" })).await;

    let export = "url,username,password\nhttps://a.example,ann,s3cret\n";
    let elsewhere = outside.path().join("p.csv");
    std::fs::write(&elsewhere, export).unwrap();
    for route in ["import/preview", "import"] {
        let request = json!({ "path": elsewhere, "digest": "x" });
        let (status, _) = post(&server, route, request).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{route}");
    }

    let source = root.join("p.csv");
    std::fs::write(&source, export).unwrap();
    let request = json!({ "path": source, "digest": null });
    let (status, preview) = post(&server, "import/preview", request).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert!(!preview.to_string().contains("s3cret"));
    let request = json!({ "path": source, "digest": preview["digest"] });
    let (_, result) = post(&server, "import", request).await;
    assert_eq!(result["added"], 1, "{result}");

    for (route, request) in [
        ("keychain", json!({ "enabled": true })),
        ("keychain/unlock", json!({ "path": path })),
    ] {
        let (_, body) = post(&server, route, request).await;
        assert_eq!(
            body["details"]["reason"], "vaultKeychainUnavailable",
            "{body}"
        );
    }

    let change = json!({ "currentPassword": "m", "newPassword": "n" });
    let (status, _) = post(&server, "change-password", change).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}
