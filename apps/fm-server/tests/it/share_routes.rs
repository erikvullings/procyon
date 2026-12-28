//! Expiring read-only links to files the server holds (task 0539).

use crate::common;

use std::io::Read as _;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Duration;

use common::TestServer;
use fm_application::FileManagerService;
use fm_domain::Location;
use fm_events::EventBus;
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;
use reqwest::StatusCode;
use serde_json::{Value, json};

fn location_json(path: &std::path::Path) -> Value {
    let location = Location::from_native_path(path).expect("temp path must be representable");
    json!({ "providerId": location.provider_id.as_str(), "uri": location.uri })
}

async fn server(roots: Vec<std::path::PathBuf>, authenticated: bool) -> TestServer {
    let workspace = tempfile::tempdir().expect("workspace");
    let config = ServerConfig {
        bind_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 0,
        workspace_directory: workspace.path().to_path_buf(),
        settings_directory: workspace.path().join("config"),
        dev_mode_auth_disabled: !authenticated,
        roots,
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
    TestServer::spawn_with_service(config, service, workspace).await
}

async fn create(
    server: &TestServer,
    paths: &[&std::path::Path],
    seconds: u64,
) -> reqwest::Response {
    let locations: Vec<Value> = paths.iter().map(|path| location_json(path)).collect();
    reqwest::Client::new()
        .post(format!("{}/api/v1/shares", server.base_url))
        .json(&json!({ "locations": locations, "expiresInSeconds": seconds }))
        .send()
        .await
        .expect("request must succeed")
}

async fn get(server: &TestServer, path: &str) -> reqwest::Response {
    reqwest::get(format!("{}{path}", server.base_url))
        .await
        .expect("request must succeed")
}

#[tokio::test]
async fn a_link_serves_exactly_the_shared_files_until_revoked() {
    let root = tempfile::tempdir().expect("root");
    let file = root.path().join("report.txt");
    std::fs::write(&file, "hello").expect("file");
    let folder = root.path().join("album");
    std::fs::create_dir(&folder).expect("folder");
    std::fs::write(folder.join("one.txt"), "1").expect("file");
    std::fs::write(root.path().join("secret.txt"), "secret").expect("file");
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.path().join("secret.txt"), folder.join("link.txt"))
        .expect("link");
    let server = server(vec![root.path().to_path_buf()], false).await;

    let response = create(&server, &[&file, &folder], 3600).await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let link: Value = response.json().await.expect("json");
    let path = link["path"].as_str().expect("path");
    assert!(path.starts_with("/api/v1/shared/") && path.ends_with('/'));

    let page = get(&server, path).await.text().await.expect("page");
    assert!(page.contains("report.txt") && page.contains("album.zip"));
    let downloaded = get(&server, &format!("{path}0")).await;
    assert!(
        downloaded.headers()["content-disposition"]
            .to_str()
            .expect("header")
            .starts_with("attachment")
    );
    assert_eq!(downloaded.text().await.expect("body"), "hello");

    let bytes = get(&server, &format!("{path}1"))
        .await
        .bytes()
        .await
        .expect("zip");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a zip");
    assert_eq!(zip.len(), 1, "the symbolic link is left out");
    let mut text = String::new();
    zip.by_index(0)
        .expect("entry")
        .read_to_string(&mut text)
        .expect("text");
    assert_eq!(text, "1");
    assert_eq!(
        get(&server, &format!("{path}2")).await.status(),
        StatusCode::NOT_FOUND
    );

    let listed: Value = get(&server, "/api/v1/shares")
        .await
        .json()
        .await
        .expect("json");
    assert_eq!(listed["links"][0]["names"], json!(["report.txt", "album"]));
    assert_eq!(listed["links"][0]["path"], link["path"]);

    let id = link["id"].as_str().expect("id");
    let revoked = reqwest::Client::new()
        .delete(format!("{}/api/v1/shares/{id}", server.base_url))
        .send()
        .await
        .expect("request");
    assert_eq!(revoked.status(), StatusCode::NO_CONTENT);
    assert_eq!(get(&server, path).await.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        get(&server, &format!("{path}0")).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_link_expires() {
    let root = tempfile::tempdir().expect("root");
    let file = root.path().join("a.txt");
    std::fs::write(&file, "a").expect("file");
    let server = server(vec![], false).await;
    let link: Value = create(&server, &[&file], 1)
        .await
        .json()
        .await
        .expect("json");
    let path = link["path"].as_str().expect("path");

    tokio::time::sleep(Duration::from_millis(1200)).await;

    assert_eq!(get(&server, path).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_files_within_the_roots_can_be_shared() {
    let root = tempfile::tempdir().expect("root");
    let outside = tempfile::tempdir().expect("outside");
    let file = outside.path().join("a.txt");
    std::fs::write(&file, "a").expect("file");
    let server = server(vec![root.path().to_path_buf()], false).await;

    assert_eq!(
        create(&server, &[&file], 60).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        create(&server, &[], 60).await.status(),
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn the_link_needs_no_session_but_making_one_does() {
    let server = server(vec![], true).await;

    assert_eq!(
        get(&server, "/api/v1/shares").await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(&server, "/api/v1/shared/0123456789abcdef/")
            .await
            .status(),
        StatusCode::NOT_FOUND,
        "an unknown link is not there, rather than asking for a session"
    );
}
