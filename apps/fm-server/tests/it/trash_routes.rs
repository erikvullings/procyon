//! The Trash view and volume eject over HTTP (task 0496): only what lies within the accessible
//! roots is listed, restored, purged or ejected.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::common::TestServer;
use fm_application::FileManagerService;
use fm_events::EventBus;
use fm_platform::{
    MountedVolume, PlatformAdapter, PlatformCapabilities, PlatformError, TrashedFile,
};
use fm_server::config::ServerConfig;
use fm_transport_dto::RuntimeKindDto;
use reqwest::StatusCode;
use serde_json::{Value, json};

struct Adapter {
    /// `(trashed, original)`.
    trash: Vec<(PathBuf, PathBuf)>,
    volumes: Vec<PathBuf>,
    calls: Arc<Mutex<Vec<String>>>,
}

impl Adapter {
    fn record(&self, verb: &str, path: &Path) {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        self.calls
            .lock()
            .expect("calls")
            .push(format!("{verb} {name}"));
    }
}

impl PlatformAdapter for Adapter {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities::TRASH_BROWSING | PlatformCapabilities::MOUNTED_VOLUMES
    }

    fn list_trash(&self) -> Result<Vec<TrashedFile>, PlatformError> {
        Ok(self
            .trash
            .iter()
            .map(|(trashed, original)| TrashedFile {
                trashed_path: trashed.clone(),
                original_path: Some(original.clone()),
                deleted_at: None,
                is_directory: false,
                size: None,
            })
            .collect())
    }

    fn restore_from_trash(&self, trashed: &Path, _original: &Path) -> Result<(), PlatformError> {
        self.record("restore", trashed);
        Ok(())
    }

    fn purge_trash(&self, trashed_paths: &[PathBuf]) -> Result<usize, PlatformError> {
        for path in trashed_paths {
            self.record("purge", path);
        }
        Ok(trashed_paths.len())
    }

    fn mounted_volumes(&self) -> Result<Vec<MountedVolume>, PlatformError> {
        Ok(self
            .volumes
            .iter()
            .map(|path| MountedVolume {
                name: "stick".into(),
                mount_point: path.clone(),
                ejectable: true,
            })
            .collect())
    }

    fn eject_volume(&self, mount_point: &Path) -> Result<(), PlatformError> {
        self.record("eject", mount_point);
        Ok(())
    }
}

struct Fixture {
    server: TestServer,
    calls: Arc<Mutex<Vec<String>>>,
    inside: PathBuf,
    outside: PathBuf,
}

fn uri(path: &Path) -> String {
    fm_domain::Location::from_native_path(path)
        .expect("location")
        .uri
}

async fn fixture() -> Fixture {
    let root = tempfile::tempdir().expect("root");
    let [inside, outside] = ["inside", "outside"].map(|name| {
        let folder = root.path().join(name);
        std::fs::create_dir(&folder).expect("folder");
        folder
    });
    let calls = Arc::new(Mutex::new(Vec::new()));
    let adapter = Adapter {
        trash: [&inside, &outside]
            .map(|folder| {
                let name = folder.file_name().expect("name");
                (folder.join(name), folder.join("original"))
            })
            .into(),
        volumes: vec![inside.clone(), outside.clone()],
        calls: calls.clone(),
    };
    for (trashed, _) in &adapter.trash {
        std::fs::write(trashed, b"x").expect("trashed file");
    }
    let config = ServerConfig {
        workspace_directory: root.path().join("workspaces"),
        settings_directory: root.path().join("settings"),
        port: 0,
        dev_mode_auth_disabled: true,
        roots: vec![inside.clone()],
        ..ServerConfig::default()
    };
    let service = Arc::new(FileManagerService::from_config(
        fm_application::ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            config.workspace_directory.clone(),
            config.settings_directory.clone(),
        )
        .events(EventBus::default())
        .platform(Arc::new(adapter)),
    ));
    let server = TestServer::spawn_with_service(config, service, root).await;
    Fixture {
        server,
        calls,
        inside,
        outside,
    }
}

async fn post(server: &TestServer, path: &str, body: &Value) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{}{path}", server.base_url))
        .json(body)
        .send()
        .await
        .expect("request succeeds")
}

#[tokio::test]
async fn the_trash_is_limited_to_the_accessible_roots() {
    let fixture = fixture().await;
    let listed: Value = reqwest::get(format!("{}/api/v1/trash", fixture.server.base_url))
        .await
        .expect("request succeeds")
        .json()
        .await
        .expect("JSON");
    let inside = uri(&fixture.inside.join("inside"));
    let outside = uri(&fixture.outside.join("outside"));
    assert_eq!(listed.as_array().map(Vec::len), Some(1), "{listed}");
    assert_eq!(listed[0]["id"], inside.as_str());

    for (path, body) in [
        ("/api/v1/trash/restore", json!({ "ids": [outside] })),
        ("/api/v1/trash/purge", json!({ "ids": [inside, outside] })),
    ] {
        let response = post(&fixture.server, path, &body).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
    }
    assert!(fixture.calls.lock().expect("calls").is_empty());

    let response = post(
        &fixture.server,
        "/api/v1/trash/restore",
        &json!({ "ids": [inside] }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let response = post(
        &fixture.server,
        "/api/v1/trash/purge",
        &json!({ "ids": [inside] }),
    )
    .await;
    assert_eq!(
        response.json::<Value>().await.expect("JSON"),
        json!({ "removed": 1 })
    );
    assert_eq!(
        *fixture.calls.lock().expect("calls"),
        ["restore inside", "purge inside"]
    );
}

#[tokio::test]
async fn only_a_volume_within_the_accessible_roots_is_ejected() {
    let fixture = fixture().await;
    let body = |path: &Path| json!({ "location": { "providerId": "local", "uri": uri(path) } });

    let refused = post(
        &fixture.server,
        "/api/v1/volumes/eject",
        &body(&fixture.outside),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);

    let ejected = post(
        &fixture.server,
        "/api/v1/volumes/eject",
        &body(&fixture.inside),
    )
    .await;
    assert_eq!(ejected.status(), StatusCode::NO_CONTENT);
    assert_eq!(*fixture.calls.lock().expect("calls"), ["eject inside"]);
}
