//! End-to-end viewer rendition coverage (task 0502): the HTTP runtime draws what browsers cannot.

use crate::common;

use std::io::Cursor;
use std::sync::Arc;

use common::TestServer;
use fm_application::FileManagerService;
use fm_events::EventBus;
use fm_metadata::{
    cmyk_tiff_for_tests, heif_with_jpeg_for_tests, psd_for_tests, tiff_16_bit_for_tests,
    tiff_with_previews_for_tests,
};
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;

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
        .events(EventBus::default())
        .platform(Arc::new(fm_platform::FallbackPlatformAdapter)),
    ));
    (
        TestServer::spawn_with_service(config, service, workspace_directory).await,
        fixture_directory,
    )
}

fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(width, height, image::Rgb([0, 0, 255]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .expect("encode");
    bytes
}

async fn get(
    server: &TestServer,
    fixtures: &tempfile::TempDir,
    name: &str,
    bytes: &[u8],
    query: &[(&str, &str)],
) -> reqwest::Response {
    let path = fixtures.path().join(name);
    std::fs::write(&path, bytes).expect("must write fixture");
    let uri = fm_domain::Location::from_native_path(&path)
        .expect("path must become a location")
        .uri;
    let mut url =
        reqwest::Url::parse(&format!("{}/api/v1/renditions", server.base_url)).expect("endpoint");
    url.query_pairs_mut()
        .append_pair("uri", &uri)
        .extend_pairs(query);
    reqwest::Client::new()
        .get(url)
        .send()
        .await
        .expect("request must succeed")
}

#[tokio::test]
async fn pictures_browsers_cannot_decode_arrive_upright_as_jpeg() {
    let (server, fixtures) = spawn().await;
    for (name, bytes, expected) in [
        ("a.tif", tiff_16_bit_for_tests(30, 20), (30, 20)),
        ("b.tif", cmyk_tiff_for_tests(30, 20, 6), (20, 30)),
        (
            "c.dng",
            tiff_with_previews_for_tests(&jpeg(16, 12), &jpeg(64, 48), 6),
            (48, 64),
        ),
        ("d.psd", psd_for_tests(30, 20, [1, 2, 3], true), (30, 20)),
        (
            "e.heic",
            heif_with_jpeg_for_tests(&jpeg(32, 24), false, 1),
            (24, 32),
        ),
    ] {
        let response = get(&server, &fixtures, name, &bytes, &[("format", "jpeg")]).await;
        assert_eq!(response.status(), reqwest::StatusCode::OK, "{name}");
        assert_eq!(response.headers()["content-type"], "image/jpeg", "{name}");
        let body = response.bytes().await.expect("body");
        let decoded = image::load_from_memory(&body).expect("decode");
        assert_eq!((decoded.width(), decoded.height()), expected, "{name}");
    }
}

#[tokio::test]
async fn size_and_format_are_honoured_and_bad_requests_rejected() {
    let (server, fixtures) = spawn().await;
    let psd = psd_for_tests(300, 200, [1, 2, 3], false);
    let response = get(
        &server,
        &fixtures,
        "a.psd",
        &psd,
        &[("format", "webp"), ("maxPx", "30")],
    )
    .await;
    assert_eq!(response.headers()["content-type"], "image/webp");
    let body = response.bytes().await.expect("body");
    let decoded = image::load_from_memory(&body).expect("decode");
    assert_eq!((decoded.width(), decoded.height()), (30, 20));

    for (name, query, status) in [
        ("b.psd", ("format", "bmp"), reqwest::StatusCode::BAD_REQUEST),
        ("c.txt", ("format", "png"), reqwest::StatusCode::BAD_REQUEST),
        ("d.psd", ("format", "png"), reqwest::StatusCode::NOT_FOUND),
    ] {
        let response = get(&server, &fixtures, name, b"junk", &[query]).await;
        assert_eq!(response.status(), status, "{name}");
    }
}
