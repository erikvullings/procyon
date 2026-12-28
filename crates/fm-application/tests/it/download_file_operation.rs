//! `createFile` with a `sourceUrl` (task 0528): the download behind a dropped link, served by a
//! one-shot local server and confined to temporary roots. Nothing here leaves this machine.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{OperationDto, OperationStateDto, RuntimeKindDto, StartOperationRequestDto};

const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello";
const TRUNCATED: &[u8] =
    b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nshort";

/// The desktop app: it may read this machine and its network, where the test servers are.
fn service(root: &tempfile::TempDir) -> FileManagerService {
    service_for(RuntimeKindDto::Tauri, root)
}

fn service_for(runtime: RuntimeKindDto, root: &tempfile::TempDir) -> FileManagerService {
    FileManagerService::new(
        runtime,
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

async fn start(
    service: &FileManagerService,
    parent: &Location,
    name: &str,
    url: Option<&str>,
    content: Option<&str>,
) -> OperationDto {
    let request: StartOperationRequestDto = serde_json::from_value(serde_json::json!({
        "type": "createFile",
        "sources": [],
        "destination": { "providerId": parent.provider_id, "uri": parent.uri },
        "conflictPolicy": "ask",
        "name": name,
        "sourceUrl": url,
        "initialContent": content,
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

async fn download(
    service: &FileManagerService,
    root: &tempfile::TempDir,
    url: &str,
) -> OperationDto {
    let parent = Location::from_native_path(root.path()).expect("location");
    start(service, &parent, "data.bin", Some(url), None).await
}

/// Names left in `directory`, without the service's own folders.
fn entries(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .expect("directory")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .into_string()
                .expect("name")
        })
        .filter(|name| name != "settings" && name != "workspaces")
        .collect();
    names.sort();
    names
}

/// A zip holding `keep.txt` = `mine`, and the location of its root.
fn zip_with_entry(directory: &Path) -> (PathBuf, Location) {
    let path = directory.join("box.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).expect("zip"));
    zip.start_file("keep.txt", zip::write::SimpleFileOptions::default())
        .expect("entry");
    zip.write_all(b"mine").expect("content");
    zip.finish().expect("finish");
    let file = Location::from_native_path(&path).expect("location");
    let root = Location::parse(&format!("archive://{}!", &file.uri["file://".len()..]))
        .expect("archive root");
    (path, root)
}

fn zip_entries(path: &Path) -> Vec<(String, String)> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).expect("zip")).expect("archive");
    let mut found: Vec<(String, String)> = (0..zip.len())
        .map(|index| {
            let mut entry = zip.by_index(index).expect("entry");
            let mut content = String::new();
            entry.read_to_string(&mut content).expect("text");
            (entry.name().expect("name").into_owned(), content)
        })
        .collect();
    found.sort();
    found
}

fn pair(name: &str, content: &str) -> (String, String) {
    (name.to_owned(), content.to_owned())
}

fn reported(operation: &OperationDto) -> String {
    serde_json::to_string(operation).expect("serialise")
}

fn redirect(to: &str) -> &'static [u8] {
    format!(
        "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .into_bytes()
    .leak()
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

#[tokio::test]
async fn a_file_another_client_creates_meanwhile_is_neither_replaced_nor_removed() {
    for tail in [&b"llo"[..], &b"l"[..]] {
        let root = tempfile::tempdir().expect("temporary directory");
        let service = service(&root);
        let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
        let url = format!(
            "http://{}/data.bin",
            listener.local_addr().expect("address")
        );
        let directory = root.path().to_path_buf();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.read(&mut [0_u8; 4096]);
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhe");
            // Wait until the download has started writing.
            while entries(&directory).is_empty() {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::fs::write(directory.join("data.bin"), b"theirs").expect("other client");
            let _ = stream.write_all(tail);
        });

        let failed = download(&service, &root, &url).await;

        assert_eq!(failed.state, OperationStateDto::Failed);
        assert_eq!(
            std::fs::read(root.path().join("data.bin")).expect("kept"),
            b"theirs"
        );
        assert_eq!(entries(root.path()), ["data.bin"]);
    }
}

#[tokio::test]
async fn creates_and_downloads_into_a_zip_without_touching_existing_entries() {
    let root = tempfile::tempdir().expect("temporary directory");
    let service = service(&root);
    let (path, inside) = zip_with_entry(root.path());

    let created = start(&service, &inside, "new.txt", None, Some("text")).await;
    assert_eq!(
        created.state,
        OperationStateDto::Completed,
        "{}",
        reported(&created)
    );
    let fetched = start(&service, &inside, "data.bin", Some(&serve(OK)), None).await;
    assert_eq!(
        fetched.state,
        OperationStateDto::Completed,
        "{}",
        reported(&fetched)
    );
    let expected = [
        pair("data.bin", "hello"),
        pair("keep.txt", "mine"),
        pair("new.txt", "text"),
    ];
    assert_eq!(zip_entries(&path), expected);

    for failed in [
        start(&service, &inside, "keep.txt", None, Some("other")).await,
        start(&service, &inside, "keep.txt", Some(&serve(OK)), None).await,
        start(&service, &inside, "keep.txt", Some(&serve(TRUNCATED)), None).await,
        start(&service, &inside, "half.bin", Some(&serve(TRUNCATED)), None).await,
    ] {
        assert_eq!(failed.state, OperationStateDto::Failed);
    }
    assert_eq!(zip_entries(&path), expected);
    assert_eq!(entries(root.path()), ["box.zip"]);
}

#[tokio::test]
async fn a_server_host_never_connects_to_local_or_private_addresses() {
    let root = tempfile::tempdir().expect("temporary directory");
    let service = service_for(RuntimeKindDto::BrowserServer, &root);
    let listener = TcpListener::bind("127.0.0.1:0").expect("listener");
    listener.set_nonblocking(true).expect("nonblocking");
    let port = listener.local_addr().expect("address").port();

    for url in [
        format!("http://127.0.0.1:{port}/"),
        format!("http://localhost:{port}/"),
        format!("http://[::ffff:127.0.0.1]:{port}/"),
        "http://10.0.0.1/".to_owned(),
        "http://[::1]/".to_owned(),
        "http://169.254.169.254/latest/meta-data/".to_owned(),
    ] {
        let failed = download(&service, &root, &url).await;
        assert_eq!(failed.state, OperationStateDto::Failed, "{url}");
    }
    assert!(listener.accept().is_err(), "nothing may connect");
    assert!(entries(root.path()).is_empty());
}

#[tokio::test]
async fn the_desktop_never_reads_metadata_addresses_even_through_a_redirect() {
    let root = tempfile::tempdir().expect("temporary directory");
    let service = service(&root);

    for url in [
        "http://169.254.169.254/latest/meta-data/".to_owned(),
        "http://metadata.google.internal/".to_owned(),
        "http://[fe80::1]/".to_owned(),
        serve(redirect("http://169.254.169.254/latest/meta-data/")),
    ] {
        let failed = download(&service, &root, &url).await;
        assert_eq!(failed.state, OperationStateDto::Failed, "{url}");
    }
    let failed = download(&service, &root, &serve(redirect("ftp://example.com/a"))).await;
    assert_eq!(failed.state, OperationStateDto::Failed);
    assert!(entries(root.path()).is_empty());
}

#[tokio::test]
async fn follows_a_redirect_it_is_allowed_to_read() {
    let root = tempfile::tempdir().expect("temporary directory");
    let service = service(&root);

    let done = download(&service, &root, &serve(redirect(&serve(OK)))).await;

    assert_eq!(
        done.state,
        OperationStateDto::Completed,
        "{}",
        reported(&done)
    );
    assert_eq!(
        std::fs::read(root.path().join("data.bin")).expect("content"),
        b"hello"
    );
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn marks_a_downloaded_file_as_coming_from_the_internet() {
    let root = tempfile::tempdir().expect("temporary directory");
    let service = service(&root);

    let done = download(&service, &root, &serve(OK)).await;
    assert_eq!(done.state, OperationStateDto::Completed);
    let file = root.path().join("data.bin");

    #[cfg(target_os = "macos")]
    {
        let mark = xattr::get(&file, "com.apple.quarantine")
            .expect("attributes")
            .expect("quarantine mark");
        let mark = String::from_utf8(mark).expect("text");
        assert!(mark.starts_with("0081;"), "{mark}");
        assert!(!mark.contains("secret"), "{mark}");
    }
    #[cfg(windows)]
    {
        let mut stream = file.into_os_string();
        stream.push(":Zone.Identifier");
        let mark = std::fs::read_to_string(stream).expect("zone mark");
        assert!(mark.contains("ZoneId=3"), "{mark}");
    }
}
