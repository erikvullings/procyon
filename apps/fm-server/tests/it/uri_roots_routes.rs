//! Routes that take a location as a query parameter stay inside the accessible roots.

use crate::common;

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use common::TestServer;
use fm_application::FileManagerService;
use fm_events::EventBus;
use fm_platform::{FinderTag, PlatformAdapter, PlatformCapabilities, PlatformError};
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;

/// A host that answers every per-file question, so a refusal can only come from the route.
struct Answering;

impl PlatformAdapter for Answering {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities::FILE_ICONS
            | PlatformCapabilities::FINDER_TAGS
            | PlatformCapabilities::EXTENDED_ATTRIBUTES
    }

    fn file_icon(&self, _: &Path) -> Result<Vec<u8>, PlatformError> {
        Ok(b"icon".to_vec())
    }

    fn finder_tags(&self, _: &Path) -> Result<Vec<FinderTag>, PlatformError> {
        Ok(Vec::new())
    }

    fn set_finder_tags(&self, _: &Path, _: &[FinderTag]) -> Result<(), PlatformError> {
        Ok(())
    }

    fn spotlight_comment(&self, _: &Path) -> Result<Option<String>, PlatformError> {
        Ok(None)
    }

    fn set_spotlight_comment(&self, _: &Path, _: Option<&str>) -> Result<(), PlatformError> {
        Ok(())
    }
}

struct Fixture {
    server: TestServer,
    /// Holds `allowed` (the only accessible root) and files beside it.
    folder: tempfile::TempDir,
}

async fn spawn() -> Fixture {
    let workspace_directory = tempfile::tempdir().expect("must create workspace directory");
    let folder = tempfile::tempdir().expect("must create fixture directory");
    let allowed = folder.path().join("allowed");
    std::fs::create_dir(&allowed).expect("root");
    let config = ServerConfig {
        workspace_directory: workspace_directory.path().to_path_buf(),
        settings_directory: workspace_directory.path().join("config"),
        port: 0,
        dev_mode_auth_disabled: true,
        roots: vec![allowed],
        ..ServerConfig::default()
    };
    let service = Arc::new(FileManagerService::from_config(
        fm_application::ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            config.workspace_directory.clone(),
            config.settings_directory.clone(),
        )
        .events(EventBus::default())
        .platform(Arc::new(Answering)),
    ));
    Fixture {
        server: TestServer::spawn_with_service(config, service, workspace_directory).await,
        folder,
    }
}

fn uri(path: &Path) -> String {
    fm_domain::Location::from_native_path(path)
        .expect("path must become a location")
        .uri
}

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbImage::new(8, 8)
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode");
    bytes
}

impl Fixture {
    fn file(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.folder.path().join(name);
        std::fs::write(&path, bytes).expect("must write fixture");
        uri(&path)
    }

    async fn status(
        &self,
        method: reqwest::Method,
        route: &str,
        query: &[(&str, &str)],
        body: Option<serde_json::Value>,
    ) -> reqwest::StatusCode {
        let mut url =
            reqwest::Url::parse(&format!("{}{route}", self.server.base_url)).expect("endpoint");
        url.query_pairs_mut().extend_pairs(query);
        let request = reqwest::Client::new().request(method, url);
        let request = match body {
            Some(body) => request.json(&body),
            None => request,
        };
        request.send().await.expect("request must succeed").status()
    }

    async fn get(&self, route: &str, query: &[(&str, &str)]) -> reqwest::StatusCode {
        self.status(reqwest::Method::GET, route, query, None).await
    }
}

#[tokio::test]
async fn pictures_outside_the_roots_are_not_served() {
    let fixture = spawn().await;
    let psd = fm_metadata::psd_for_tests(8, 8, [1, 2, 3], false);
    let cases = [
        ("/api/v1/thumbnails", ("size", "small"), "a.png", png()),
        ("/api/v1/renditions", ("format", "png"), "a.psd", psd),
    ];
    for (route, parameter, name, bytes) in cases {
        let inside = fixture.file(&format!("allowed/{name}"), &bytes);
        let outside = fixture.file(name, &bytes);
        let get = async |location: &str| fixture.get(route, &[("uri", location), parameter]).await;
        assert_eq!(get(&inside).await, reqwest::StatusCode::OK, "{route}");
        assert_eq!(
            get(&outside).await,
            reqwest::StatusCode::FORBIDDEN,
            "{route}"
        );
        let traversal = inside.replace(name, &format!("%2E%2E/{name}"));
        assert_eq!(
            get(&traversal).await,
            reqwest::StatusCode::FORBIDDEN,
            "{route}"
        );
        #[cfg(unix)]
        {
            let link = fixture
                .folder
                .path()
                .join("allowed")
                .join(format!("link-{name}"));
            std::os::unix::fs::symlink(fixture.folder.path().join(name), &link).expect("link");
            assert_eq!(
                get(&uri(&link)).await,
                reqwest::StatusCode::FORBIDDEN,
                "{route}"
            );
        }
    }
}

#[tokio::test]
async fn icons_tags_and_comments_outside_the_roots_are_refused() {
    let fixture = spawn().await;
    let inside = fixture.file("allowed/a.txt", b"a");
    let outside = fixture.file("a.txt", b"a");
    let routes = [
        (reqwest::Method::GET, "/api/v1/icons", None),
        (reqwest::Method::GET, "/api/v1/finder-tags", None),
        (
            reqwest::Method::PUT,
            "/api/v1/finder-tags",
            Some(serde_json::json!({ "tags": [] })),
        ),
        (reqwest::Method::GET, "/api/v1/spotlight-comment", None),
        (
            reqwest::Method::PUT,
            "/api/v1/spotlight-comment",
            Some(serde_json::json!({ "comment": "x" })),
        ),
    ];
    for (method, route, body) in routes {
        for (location, expected) in [
            (&inside, reqwest::StatusCode::OK),
            (&outside, reqwest::StatusCode::FORBIDDEN),
        ] {
            let status = fixture
                .status(method.clone(), route, &[("uri", location)], body.clone())
                .await;
            assert_eq!(status, expected, "{method} {route}");
        }
    }
}

#[tokio::test]
async fn chat_files_of_an_archive_or_folder_outside_the_roots_are_not_listed() {
    let fixture = spawn().await;
    let archive = fixture.folder.path().join("outside.zip");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&archive).expect("zip"));
    writer
        .start_file("secret.txt", zip::write::SimpleFileOptions::default())
        .expect("entry");
    writer.finish().expect("finish");
    let folder = format!("{}!/", uri(&archive).replacen("file://", "archive://", 1));
    let mut url = reqwest::Url::parse(&format!("{}/api/v1/chat/files", fixture.server.base_url))
        .expect("endpoint");
    url.query_pairs_mut().append_pair("folder", &folder);
    let body = reqwest::get(url)
        .await
        .expect("response")
        .text()
        .await
        .expect("body");
    assert!(!body.contains("secret.txt"), "{body}");
}
