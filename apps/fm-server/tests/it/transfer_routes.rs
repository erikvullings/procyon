//! Browser upload and download routes (task 0527).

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

/// A dev-mode server whose accessible roots are exactly `roots`.
async fn server_with_roots(roots: Vec<std::path::PathBuf>) -> TestServer {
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

/// `path` on the server with one query parameter, percent-encoded.
fn with_query(server: &TestServer, path: &str, key: &str, value: &str) -> String {
    let mut url = reqwest::Url::parse(&format!("{}{path}", server.base_url)).expect("url");
    url.query_pairs_mut().append_pair(key, value);
    url.to_string()
}

async fn create_upload(
    server: &TestServer,
    directory: &std::path::Path,
    name: &str,
    size: u64,
) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{}/api/v1/uploads", server.base_url))
        .json(&json!({ "directory": location_json(directory), "name": name, "size": size }))
        .send()
        .await
        .expect("request must succeed")
}

async fn put_chunk(
    server: &TestServer,
    id: &str,
    start: u64,
    bytes: &[u8],
    total: u64,
) -> reqwest::Response {
    reqwest::Client::new()
        .put(format!("{}/api/v1/uploads/{id}", server.base_url))
        .header(
            "Content-Range",
            format!("bytes {start}-{}/{total}", start + bytes.len() as u64 - 1),
        )
        .body(bytes.to_vec())
        .send()
        .await
        .expect("request must succeed")
}

async fn finish(server: &TestServer, id: &str) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{}/api/v1/uploads/{id}/finish", server.base_url))
        .json(&json!({}))
        .send()
        .await
        .expect("request must succeed")
}

async fn wait_for_state(server: &TestServer, operation: &str, wanted: &[&str]) -> String {
    for _ in 0..500 {
        let body: Value =
            reqwest::get(format!("{}/api/v1/operations/{operation}", server.base_url))
                .await
                .expect("request must succeed")
                .json()
                .await
                .expect("json");
        let state = body["state"].as_str().unwrap_or_default().to_owned();
        if wanted.contains(&state.as_str()) {
            return state;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("operation never reached {wanted:?}");
}

#[tokio::test]
async fn an_interrupted_chunked_upload_resumes_and_is_delivered_by_the_engine() {
    let target = tempfile::tempdir().expect("target");
    let server = server_with_roots(vec![target.path().to_path_buf()]).await;

    let created: Value = create_upload(&server, target.path(), "report.bin", 10)
        .await
        .json()
        .await
        .expect("json");
    let id = created["id"].as_str().expect("id").to_owned();
    assert_eq!(
        put_chunk(&server, &id, 0, b"abcd", 10).await.status(),
        StatusCode::OK
    );

    // The next chunk never arrived; a chunk that skips ahead is refused with the true offset.
    let skipped = put_chunk(&server, &id, 6, b"ghij", 10).await;
    assert_eq!(skipped.status(), StatusCode::CONFLICT);
    let problem: Value = skipped.json().await.expect("json");
    assert_eq!(problem["received"], 4);

    let status: Value = reqwest::get(format!("{}/api/v1/uploads/{id}", server.base_url))
        .await
        .expect("request")
        .json()
        .await
        .expect("json");
    assert_eq!(status["received"], 4);
    assert_eq!(
        finish(&server, &id).await.status(),
        StatusCode::CONFLICT,
        "incomplete"
    );

    assert_eq!(
        put_chunk(&server, &id, 4, b"efghij", 10).await.status(),
        StatusCode::OK
    );
    let delivered = finish(&server, &id).await;
    assert_eq!(delivered.status(), StatusCode::CREATED);
    let operation: Value = delivered.json().await.expect("json");
    wait_for_state(
        &server,
        operation["id"].as_str().expect("id"),
        &["completed"],
    )
    .await;
    assert_eq!(
        std::fs::read(target.path().join("report.bin")).expect("delivered"),
        b"abcdefghij"
    );
}

#[tokio::test]
async fn a_conflicting_upload_asks_and_never_overwrites_silently() {
    let target = tempfile::tempdir().expect("target");
    std::fs::write(target.path().join("report.bin"), b"original").expect("fixture");
    let server = server_with_roots(vec![target.path().to_path_buf()]).await;

    let created: Value = create_upload(&server, target.path(), "report.bin", 3)
        .await
        .json()
        .await
        .expect("json");
    let id = created["id"].as_str().expect("id").to_owned();
    put_chunk(&server, &id, 0, b"new", 3).await;
    let operation: Value = finish(&server, &id).await.json().await.expect("json");

    wait_for_state(
        &server,
        operation["id"].as_str().expect("id"),
        &["waitingForConflictResolution"],
    )
    .await;
    assert_eq!(
        std::fs::read(target.path().join("report.bin")).expect("kept"),
        b"original"
    );
}

#[tokio::test]
async fn uploads_and_downloads_outside_the_accessible_roots_are_refused() {
    let allowed = tempfile::tempdir().expect("allowed");
    let outside = tempfile::tempdir().expect("outside");
    std::fs::write(outside.path().join("secret.txt"), b"secret").expect("fixture");
    let server = server_with_roots(vec![allowed.path().to_path_buf()]).await;

    assert_eq!(
        create_upload(&server, outside.path(), "x.bin", 1)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let download = reqwest::get(with_query(
        &server,
        "/api/v1/download",
        "location",
        &location_json(&outside.path().join("secret.txt")).to_string(),
    ))
    .await
    .expect("request");
    assert_eq!(download.status(), StatusCode::FORBIDDEN);
    let zip = reqwest::get(with_query(
        &server,
        "/api/v1/download/zip",
        "locations",
        &json!([location_json(&outside.path().join("secret.txt"))]).to_string(),
    ))
    .await
    .expect("request");
    assert_eq!(zip.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn upload_names_cannot_climb_out_of_the_folder() {
    let target = tempfile::tempdir().expect("target");
    let server = server_with_roots(vec![target.path().to_path_buf()]).await;
    for name in ["../escape.txt", "a/b.txt", ".."] {
        assert_eq!(
            create_upload(&server, target.path(), name, 1)
                .await
                .status(),
            StatusCode::BAD_REQUEST,
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_file_downloads_as_an_attachment_with_range_support() {
    let root = tempfile::tempdir().expect("root");
    std::fs::write(root.path().join("note.html"), b"0123456789").expect("fixture");
    let server = TestServer::spawn().await;
    let url = with_query(
        &server,
        "/api/v1/download",
        "location",
        &location_json(&root.path().join("note.html")).to_string(),
    );

    let whole = reqwest::get(&url).await.expect("request");
    assert_eq!(whole.status(), StatusCode::OK);
    assert_eq!(whole.headers()["content-type"], "application/octet-stream");
    assert!(
        whole.headers()["content-disposition"]
            .to_str()
            .expect("ascii")
            .starts_with("attachment; filename=\"note.html\"")
    );

    let part = reqwest::Client::new()
        .get(&url)
        .header("Range", "bytes=2-4")
        .send()
        .await
        .expect("request");
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.bytes().await.expect("body").as_ref(), b"234");
}

#[tokio::test]
async fn a_folder_and_a_file_download_as_one_valid_zip() {
    let root = tempfile::tempdir().expect("root");
    std::fs::create_dir_all(root.path().join("tree/sub")).expect("dirs");
    std::fs::write(root.path().join("tree/a.txt"), b"alpha").expect("fixture");
    std::fs::write(root.path().join("tree/sub/b.txt"), b"bravo").expect("fixture");
    std::fs::write(root.path().join("single.txt"), b"solo").expect("fixture");
    let server = TestServer::spawn().await;

    let response = reqwest::get(with_query(
        &server,
        "/api/v1/download/zip",
        "locations",
        &json!([
            location_json(&root.path().join("tree")),
            location_json(&root.path().join("single.txt"))
        ])
        .to_string(),
    ))
    .await
    .expect("request");
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "application/zip");
    let bytes = response.bytes().await.expect("body");

    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).expect("valid zip");
    let mut found = std::collections::BTreeMap::<String, String>::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).expect("entry");
        let mut content = String::new();
        file.read_to_string(&mut content).expect("content");
        found.insert(file.name().expect("entry name").to_string(), content);
    }
    assert_eq!(
        found,
        std::collections::BTreeMap::from([
            ("single.txt".to_owned(), "solo".to_owned()),
            ("tree/a.txt".to_owned(), "alpha".to_owned()),
            ("tree/sub/b.txt".to_owned(), "bravo".to_owned()),
        ])
    );
}
