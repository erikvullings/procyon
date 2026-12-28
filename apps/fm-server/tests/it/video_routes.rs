//! Video description, subtitles and fragmented MP4 over HTTP (task 0519).
#![allow(clippy::unwrap_used, missing_docs)]

use crate::common;

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::TestServer;
use fm_application::FileManagerService;
use fm_domain::Location;
use fm_events::EventBus;
use fm_server::config::ServerConfig;
use fm_transport_dto::{LocationDto, RuntimeKindDto};
use reqwest::StatusCode;
use serde_json::{Value, json};

const MKV: &[u8] = include_bytes!("../../../../crates/fm-metadata/src/remux/fixtures/h264_aac.mkv");

async fn spawn(root: PathBuf) -> TestServer {
    let workspace_directory = tempfile::tempdir().unwrap();
    let config = ServerConfig {
        dev_mode_auth_disabled: true,
        roots: vec![root],
        bind_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
        port: 0,
        workspace_directory: workspace_directory.path().to_path_buf(),
        settings_directory: workspace_directory.path().join("config"),
        ..ServerConfig::default()
    };
    let service_config = fm_application::ServiceConfig::new(
        RuntimeKindDto::BrowserServer,
        config.workspace_directory.clone(),
        config.settings_directory.clone(),
    )
    .events(EventBus::new(8));
    let service = Arc::new(common::build_with_room(move || {
        FileManagerService::from_config(service_config)
    }));
    TestServer::spawn_with_service(config, service, workspace_directory).await
}

fn location(path: &Path) -> Value {
    let location: LocationDto = Location::from_native_path(path).unwrap().into();
    serde_json::to_value(location).unwrap()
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

async fn segment(
    server: &TestServer,
    video: &Path,
    extra: &[(&str, &str)],
    range: Option<&str>,
) -> reqwest::Response {
    let mut url =
        reqwest::Url::parse(&format!("{}/api/v1/media/video-segment", server.base_url)).unwrap();
    url.query_pairs_mut()
        .append_pair("location", &location(video).to_string())
        .append_pair("video", "1")
        .append_pair("audio", "2")
        .extend_pairs(extra);
    let mut request = reqwest::Client::new().get(url);
    if let Some(range) = range {
        request = request.header("Range", range);
    }
    request.send().await.unwrap()
}

#[tokio::test]
async fn an_h264_aac_mkv_plays_as_fragmented_mp4_with_its_srt_sidecar() {
    let root = tempfile::tempdir().unwrap();
    let video = root.path().join("film.mkv");
    std::fs::write(&video, MKV).unwrap();
    std::fs::write(
        root.path().join("film.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nHallo\n",
    )
    .unwrap();
    let server = spawn(root.path().to_path_buf()).await;

    let (status, description) = post(
        &server,
        "video/describe",
        json!({ "location": location(&video) }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{description}");
    assert_eq!(description["remuxable"], true);
    let sidecar = description["subtitles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|subtitle| subtitle["label"] == "SRT")
        .expect("the sidecar is listed")["sidecar"]
        .clone();
    let (status, subtitle) = post(
        &server,
        "video/subtitle",
        json!({ "location": location(&video), "sidecar": sidecar }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(subtitle["vtt"].as_str().unwrap().contains("Hallo"));

    // The initialization segment and the fragments together are one MP4 file.
    let mut stream = Vec::new();
    let init = segment(&server, &video, &[], None).await;
    assert_eq!(init.status(), StatusCode::OK);
    assert_eq!(init.headers()["content-type"], "video/mp4");
    stream.extend_from_slice(&init.bytes().await.unwrap());
    let fragments = description["fragmentStarts"].as_array().unwrap().len();
    for number in 0..fragments {
        let part = number.to_string();
        let fragment = segment(&server, &video, &[("part", &part)], None).await;
        assert_eq!(fragment.status(), StatusCode::OK);
        stream.extend_from_slice(&fragment.bytes().await.unwrap());
    }
    assert_eq!(&stream[4..8], b"ftyp");
    assert_eq!(
        stream
            .windows(4)
            .filter(|window| *window == b"moof")
            .count(),
        fragments
    );

    let ranged = segment(&server, &video, &[("part", "0")], Some("bytes=4-7")).await;
    assert_eq!(ranged.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(ranged.bytes().await.unwrap().as_ref(), b"moof");
}

#[tokio::test]
async fn files_outside_the_accessible_roots_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let inside = root.path().join("film.mkv");
    let video = outside.path().join("film.mkv");
    let subtitle = outside.path().join("film.srt");
    std::fs::write(&inside, MKV).unwrap();
    std::fs::write(&video, MKV).unwrap();
    std::fs::write(&subtitle, "1\n00:00:01,000 --> 00:00:02,000\nx\n").unwrap();
    let server = spawn(root.path().to_path_buf()).await;

    for (path, body) in [
        ("video/describe", json!({ "location": location(&video) })),
        (
            "video/subtitle",
            json!({ "location": location(&video), "trackId": 3 }),
        ),
        (
            "video/subtitle",
            json!({ "location": location(&inside), "sidecar": location(&subtitle) }),
        ),
    ] {
        let (status, _) = post(&server, path, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    let response = segment(&server, &video, &[], None).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}
