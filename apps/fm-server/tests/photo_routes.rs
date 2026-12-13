//! REST coverage for the photo annotation job and search (task 0425). The test server has no
//! semantic library, so the capability reports its typed "unavailable" rejection on every route
//! that needs one, which is what a browser host without the capability must do.

mod common;

use common::TestServer;
use fm_domain::Location;
use reqwest::StatusCode;
use serde_json::{Value, json};

fn location_json(path: &std::path::Path) -> Value {
    let location = Location::from_native_path(path).expect("temp path must be representable");
    json!({ "providerId": location.provider_id.as_str(), "uri": location.uri })
}

async fn reason(response: reqwest::Response) -> (StatusCode, Option<String>) {
    let status = response.status();
    let body: Value = response.json().await.expect("error body");
    let reason = body["details"]["reason"].as_str().map(str::to_owned);
    (status, reason)
}

#[tokio::test]
async fn without_a_library_every_photo_route_reports_a_typed_rejection() {
    let root = tempfile::tempdir().expect("temp dir");
    let server = TestServer::spawn().await;
    let client = reqwest::Client::new();
    let base = &server.base_url;
    let location = location_json(root.path());

    let write_back = json!({
        "photos": [location],
        "options": { "target": "sidecar", "includeGeneratedTags": true }
    });
    for (path, body) in [
        ("photo-write-back-previews", write_back.clone()),
        ("photo-write-backs", write_back),
        ("photo-jobs", json!({ "root": location })),
        ("photo-estimates", json!({ "root": location })),
        ("photo-records", json!({ "location": location })),
        ("photo-briefs", json!({ "locations": [location] })),
        ("photo-exclusions", json!({ "location": location })),
        ("photo-orphans", json!({ "root": location })),
        (
            "photo-source-queries",
            json!({ "filter": { "sources": ["messaging"], "folder": location, "recursive": true } }),
        ),
        (
            "photo-source-selections",
            json!({ "filter": { "sources": ["messaging"] } }),
        ),
        (
            "photo-source-marks",
            json!({ "locations": [location], "mine": true }),
        ),
    ] {
        let response = client
            .post(format!("{base}/api/v1/{path}"))
            .json(&body)
            .send()
            .await
            .expect(path);
        let (status, reason) = reason(response).await;
        assert!(status.is_client_error(), "{path}: {status}");
        assert_eq!(reason.as_deref(), Some("photosUnavailable"), "{path}");
    }
}

#[tokio::test]
async fn photo_clusters_report_the_typed_unavailable_code() {
    let root = tempfile::tempdir().expect("temp dir");
    let server = TestServer::spawn().await;
    let response = reqwest::Client::new()
        .post(format!("{}/api/v1/photo-clusters", server.base_url))
        .json(&json!({
            "locations": [location_json(root.path())],
            "minClusters": 2,
            "maxClusters": 8,
            "imageWeight": 1.0,
            "tagWeight": 0.5,
            "timeWeight": 0.5,
            "locationWeight": 0.5
        }))
        .send()
        .await
        .expect("clusters");
    let (status, reason) = reason(response).await;
    assert!(status.is_client_error(), "{status}");
    assert_eq!(reason.as_deref(), Some("photosUnavailable"));
}

#[tokio::test]
async fn photo_search_reports_the_typed_unavailable_code() {
    let server = TestServer::spawn().await;
    let response = reqwest::Client::new()
        .post(format!("{}/api/v1/photo-searches", server.base_url))
        .json(&json!({ "query": "a beach at sunset" }))
        .send()
        .await
        .expect("search");
    let (status, reason) = reason(response).await;
    assert!(status.is_client_error(), "{status}");
    assert!(
        matches!(
            reason.as_deref(),
            Some("photosUnavailable" | "photoSearchUnavailable")
        ),
        "{reason:?}"
    );
}

#[tokio::test]
async fn an_unknown_job_is_not_found_for_progress_failures_and_cancel() {
    let server = TestServer::spawn().await;
    let client = reqwest::Client::new();
    let base = &server.base_url;
    let job = uuid::Uuid::new_v4();

    let progress = client
        .get(format!("{base}/api/v1/photo-jobs/{job}"))
        .send()
        .await
        .expect("progress");
    assert!(progress.status().is_client_error(), "{}", progress.status());
    let failures = client
        .get(format!(
            "{base}/api/v1/photo-jobs/{job}/failures?offset=0&limit=10"
        ))
        .send()
        .await
        .expect("failures");
    assert!(failures.status().is_client_error(), "{}", failures.status());
    let cancel = client
        .post(format!("{base}/api/v1/photo-jobs/{job}/cancel"))
        .send()
        .await
        .expect("cancel");
    assert!(cancel.status().is_client_error(), "{}", cancel.status());
}
