//! `createFile` with a `sourceUrl` (task 0528): the download behind a dropped link, served by a
//! one-shot local server and confined to temporary roots.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{OperationDto, OperationStateDto, RuntimeKindDto, StartOperationRequestDto};

fn service(root: &tempfile::TempDir) -> FileManagerService {
    FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    )
}

/// Answers one request with `response`, then closes the connection.
fn serve(response: &'static [u8]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
    let address = listener.local_addr().expect("address");
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut request = [0_u8; 4096];
        let _ = stream.read(&mut request);
        let _ = stream.write_all(response);
    });
    format!("http://{address}/files/data.bin?token=secret")
}

async fn download(
    service: &FileManagerService,
    root: &tempfile::TempDir,
    url: &str,
) -> OperationDto {
    let parent = Location::from_native_path(root.path()).expect("location");
    let request: StartOperationRequestDto = serde_json::from_value(serde_json::json!({
        "type": "createFile",
        "sources": [],
        "destination": { "providerId": parent.provider_id, "uri": parent.uri },
        "conflictPolicy": "ask",
        "name": "data.bin",
        "sourceUrl": url,
    }))
    .expect("request");
    let operation = service
        .start_operation(request, None)
        .expect("operation accepted");
    loop {
        let current = service
            .get_operation(operation.id.into())
            .expect("operation");
        if matches!(
            current.state,
            OperationStateDto::Completed | OperationStateDto::Failed
        ) {
            return current;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn downloads_into_a_new_file_and_never_overwrites() {
    let root = tempfile::tempdir().expect("temporary directory");
    let service = service(&root);
    let response: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello";

    let created = download(&service, &root, &serve(response)).await;
    assert_eq!(created.state, OperationStateDto::Completed);
    let file = root.path().join("data.bin");
    assert_eq!(std::fs::read(&file).expect("content"), b"hello");

    std::fs::write(&file, b"mine").expect("replace");
    let again = download(&service, &root, &serve(response)).await;
    assert_eq!(again.state, OperationStateDto::Failed);
    assert_eq!(std::fs::read(&file).expect("content"), b"mine");
}

#[tokio::test]
async fn leaves_no_file_after_a_failed_download() {
    let root = tempfile::tempdir().expect("temporary directory");
    let service = service(&root);

    for response in [
        &b"HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnope"[..],
        &b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nshort"[..],
    ] {
        let url = serve(response);
        let failed = download(&service, &root, &url).await;
        assert_eq!(failed.state, OperationStateDto::Failed);
        assert!(!root.path().join("data.bin").exists());
        let reported = serde_json::to_string(&failed).expect("serialise");
        assert!(!reported.contains("secret"), "{reported}");
    }
}

#[tokio::test]
async fn refuses_anything_but_http() {
    let root = tempfile::tempdir().expect("temporary directory");
    let service = service(&root);
    let parent = Location::from_native_path(root.path()).expect("location");

    for url in ["data:text/plain,x", "ftp://example.com/a.bin", "not a url"] {
        let request: StartOperationRequestDto = serde_json::from_value(serde_json::json!({
            "type": "createFile",
            "sources": [],
            "destination": { "providerId": parent.provider_id, "uri": parent.uri },
            "conflictPolicy": "ask",
            "name": "data.bin",
            "sourceUrl": url,
        }))
        .expect("request");
        assert!(service.start_operation(request, None).is_err(), "{url}");
    }
}
