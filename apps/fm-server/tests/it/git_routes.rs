//! Git routes and the accessible roots (task 0526). The repository lives in a temporary folder.

use crate::common;

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use common::TestServer;
use fm_application::FileManagerService;
use fm_domain::Location;
use fm_events::EventBus;
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;
use reqwest::StatusCode;
use serde_json::{Value, json};

fn location_json(path: &Path) -> Value {
    let location = Location::from_native_path(path).expect("temp path must be representable");
    json!({ "providerId": location.provider_id.as_str(), "uri": location.uri })
}

async fn server_with_roots(roots: Vec<PathBuf>) -> TestServer {
    let workspace = tempfile::tempdir().expect("workspace");
    let config = ServerConfig {
        bind_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 0,
        workspace_directory: workspace.path().to_path_buf(),
        settings_directory: workspace.path().join("config"),
        dev_mode_auth_disabled: true,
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

fn git(directory: &Path, arguments: &[&str]) {
    let status = Command::new("git")
        .current_dir(directory)
        .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(arguments)
        .status()
        .expect("git");
    assert!(status.success());
}

/// A repository with a changed file in `sub/`; returns it and the file.
fn repository() -> (tempfile::TempDir, PathBuf) {
    let repository = tempfile::tempdir().expect("repository");
    let file = repository.path().join("sub").join("a.txt");
    std::fs::create_dir(repository.path().join("sub")).expect("dir");
    std::fs::write(&file, "one").expect("write");
    git(repository.path(), &["init", "-q"]);
    git(repository.path(), &["add", "-A"]);
    git(repository.path(), &["commit", "-q", "-m", "one"]);
    std::fs::write(&file, "two").expect("write");
    (repository, file)
}

async fn post(server: &TestServer, path: &str, body: &Value) -> StatusCode {
    reqwest::Client::new()
        .post(format!("{}{path}", server.base_url))
        .json(body)
        .send()
        .await
        .expect("request must succeed")
        .status()
}

#[tokio::test]
async fn a_repository_reaching_above_the_accessible_roots_is_refused() {
    let (repository, file) = repository();
    let folder = repository.path().join("sub");
    let server = server_with_roots(vec![folder.clone()]).await;
    let file_location = location_json(&file);
    let requests = [
        (
            "/api/v1/git/file-diff",
            json!({ "location": file_location }),
        ),
        (
            "/api/v1/git/stage",
            json!({ "locations": [file_location], "staged": true }),
        ),
        ("/api/v1/git/discard", json!({ "location": file_location })),
        (
            "/api/v1/git/staged",
            json!({ "location": location_json(&folder) }),
        ),
        (
            "/api/v1/operations",
            json!({
                "type": "gitCommit",
                "sources": [location_json(&folder)],
                "conflictPolicy": "ask",
                "gitCommit": { "message": "two" },
            }),
        ),
    ];
    for (path, body) in requests {
        assert_eq!(
            post(&server, path, &body).await,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    assert_eq!(std::fs::read_to_string(&file).expect("read"), "two");
}

#[tokio::test]
async fn a_repository_inside_the_accessible_roots_is_served() {
    let (repository, file) = repository();
    let server = server_with_roots(vec![repository.path().to_path_buf()]).await;
    let location = location_json(&file);
    assert_eq!(
        post(
            &server,
            "/api/v1/git/file-diff",
            &json!({ "location": location })
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        post(
            &server,
            "/api/v1/git/stage",
            &json!({ "locations": [location], "staged": true })
        )
        .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        post(
            &server,
            "/api/v1/git/staged",
            &json!({ "location": location })
        )
        .await,
        StatusCode::OK
    );
}

#[tokio::test]
async fn repository_state_switching_and_syncing_respect_the_accessible_roots() {
    let (repository, _file) = repository();
    git(repository.path(), &["branch", "other"]);
    let folder = repository.path().join("sub");
    let server = server_with_roots(vec![folder.clone()]).await;
    let location = location_json(&folder);
    let sync = |kind: &str| json!({ "type": kind, "sources": [location], "conflictPolicy": "ask" });
    let requests = [
        (
            "/api/v1/files/git-repository",
            json!({ "location": location }),
        ),
        (
            "/api/v1/files/git-switch-branch",
            json!({ "location": location, "branch": "other" }),
        ),
        ("/api/v1/operations", sync("gitPull")),
        ("/api/v1/operations", sync("gitPush")),
    ];
    for (path, body) in requests {
        assert_eq!(
            post(&server, path, &body).await,
            StatusCode::FORBIDDEN,
            "{path} {body}"
        );
    }
}
