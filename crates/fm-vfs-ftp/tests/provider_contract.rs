//! Wire-level contracts for the FTP provider.

#![allow(clippy::unwrap_used)]

use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    sync::Arc,
};

use async_trait::async_trait;
use fm_domain::Location;
use fm_vfs::{
    CONSERVATIVE_POLL_INTERVAL, ChangeTracking, EntryRef, FileSystemProvider, ListOptions,
    ProviderCapabilities, ProviderRegistry, VfsError,
};
use fm_vfs_ftp::{FtpConnectionParameters, FtpConnectionResolver, FtpFileSystemProvider};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::Mutex,
};
use tokio_util::sync::CancellationToken;

struct Resolver {
    secure: bool,
    port: u16,
}

struct RebexResolver {
    explicit_tls: bool,
}

#[async_trait]
impl FtpConnectionResolver for RebexResolver {
    async fn resolve(&self, _id: &str) -> Result<FtpConnectionParameters, VfsError> {
        Ok(FtpConnectionParameters {
            host: "test.rebex.net".to_owned(),
            port: 21,
            username: "demo".to_owned(),
            password: "password".to_owned(),
            explicit_tls: self.explicit_tls,
            implicit_tls: false,
        })
    }
}

#[async_trait]
impl FtpConnectionResolver for Resolver {
    async fn resolve(&self, _id: &str) -> Result<FtpConnectionParameters, VfsError> {
        Ok(FtpConnectionParameters {
            host: "127.0.0.1".to_owned(),
            port: self.port,
            username: "user".to_owned(),
            password: "secret".to_owned(),
            explicit_tls: self.secure,
            implicit_tls: false,
        })
    }
}

fn provider(secure: bool) -> FtpFileSystemProvider {
    provider_at(secure, 1)
}

fn provider_at(secure: bool, port: u16) -> FtpFileSystemProvider {
    FtpFileSystemProvider::new(Arc::new(Resolver { secure, port }))
}

#[test]
fn registry_routes_ftp_and_ftps_to_the_same_validating_provider() {
    let mut registry = ProviderRegistry::new();
    registry.register(Arc::new(provider(false)));
    let id = "11111111-1111-4111-8111-111111111111";

    for scheme in ["ftp", "ftps"] {
        let location = registry
            .parse(&format!("{scheme}://{id}/pub"))
            .expect("valid FTP-family location");
        assert_eq!(location.provider_id.as_str(), "ftp");
    }
    assert!(matches!(
        registry.parse("ftp://not-a-connection/pub"),
        Err(VfsError::InvalidLocation { .. })
    ));
}

/// What the fixture server offers.
#[derive(Clone, Copy)]
struct Offer {
    /// `MLSD`/`MLST`.
    mlsd: bool,
    /// Answers `FEAT` (a server without it says `502`).
    feat: bool,
    /// `HASH` and `XSHA256`.
    hash: bool,
}

struct Fixture {
    addr: SocketAddr,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    /// Every command the server received, in order, across all connections.
    commands: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Fixture {
    async fn start() -> Self {
        Self::start_with(Offer {
            mlsd: true,
            feat: false,
            hash: false,
        })
        .await
    }

    /// A server that does not know `MLSD`, so listings use `LIST`.
    async fn start_without_mlsd() -> Self {
        Self::start_with(Offer {
            mlsd: false,
            feat: false,
            hash: false,
        })
        .await
    }

    /// A server that answers `FEAT`, with `MLST`, `UTF8` and `MFMT` (and the hash commands when
    /// `hash`).
    async fn start_with_feat(hash: bool) -> Self {
        Self::start_with(Offer {
            mlsd: true,
            feat: true,
            hash,
        })
        .await
    }

    /// A server that answers `FEAT` without `MLST`: it must be listed with `LIST` at once.
    async fn start_feat_without_mlst() -> Self {
        Self::start_with(Offer {
            mlsd: false,
            feat: true,
            hash: false,
        })
        .await
    }

    async fn start_with(offer: Offer) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let files = Arc::new(Mutex::new(HashMap::from([(
            "/hello.txt".into(),
            b"hello".to_vec(),
        )])));
        let dirs = Arc::new(Mutex::new(HashSet::from(["/".to_owned()])));
        let shared_files = files.clone();
        let commands = Arc::new(Mutex::new(Vec::new()));
        let shared_commands = commands.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let files = shared_files.clone();
                let dirs = dirs.clone();
                let commands = shared_commands.clone();
                tokio::spawn(async move {
                    serve(stream, files, dirs, offer, commands).await;
                });
            }
        });
        Self {
            addr,
            files,
            commands,
            task,
        }
    }

    /// How many times `command` reached the server.
    async fn count(&self, command: &str) -> usize {
        self.commands
            .lock()
            .await
            .iter()
            .filter(|seen| seen.eq_ignore_ascii_case(command))
            .count()
    }

    async fn put(&self, path: &str, body: &[u8]) {
        self.files
            .lock()
            .await
            .insert(path.to_owned(), body.to_vec());
    }
}

async fn start_untrusted_ftps_fixture() -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let config = tokio_rustls::rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![certificate.cert.der().clone()],
            tokio_rustls::rustls::pki_types::PrivateKeyDer::Pkcs8(
                certificate.signing_key.serialize_der().into(),
            ),
        )
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream
            .write_all(b"220 isolated FTPS fixture\r\n")
            .await
            .unwrap();
        let mut line = Vec::new();
        loop {
            let mut byte = [0];
            if stream.read_exact(&mut byte).await.is_err() {
                return;
            }
            line.push(byte[0]);
            if line.ends_with(b"\r\n") {
                break;
            }
        }
        assert_eq!(String::from_utf8_lossy(&line).trim(), "AUTH TLS");
        stream.write_all(b"234 begin TLS\r\n").await.unwrap();
        let _ = acceptor.accept(stream).await;
    });
    (addr, task)
}

async fn serve(
    stream: TcpStream,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    dirs: Arc<Mutex<HashSet<String>>>,
    offer: Offer,
    commands: Arc<Mutex<Vec<String>>>,
) {
    let Offer { mlsd, feat, hash } = offer;
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    let mut data_listener: Option<TcpListener> = None;
    let mut rename_from = None;
    write.write_all(b"220 isolated fixture\r\n").await.unwrap();
    while let Ok(Some(line)) = lines.next_line().await {
        let (command, argument) = line.split_once(' ').unwrap_or((&line, ""));
        commands.lock().await.push(command.to_ascii_uppercase());
        match command.to_ascii_uppercase().as_str() {
            "FEAT" if feat => {
                let mut reply = String::from("211-Features:\r\n UTF8\r\n MFMT\r\n");
                if mlsd {
                    reply.push_str(" MLST type*;size*;modify*;\r\n");
                }
                if hash {
                    reply.push_str(" HASH SHA-256*;SHA-1\r\n XSHA256\r\n");
                }
                reply.push_str("211 End\r\n");
                write.write_all(reply.as_bytes()).await.unwrap();
            }
            "OPTS" => write.write_all(b"200 ok\r\n").await.unwrap(),
            "MLST" if mlsd => {
                let files = files.lock().await;
                match files.get(argument) {
                    Some(body) => write
                        .write_all(
                            format!(
                                "250-Listing {argument}\r\n type=file;size={};modify=20240102030405; {argument}\r\n250 End\r\n",
                                body.len()
                            )
                            .as_bytes(),
                        )
                        .await
                        .unwrap(),
                    None => write.write_all(b"550 not found\r\n").await.unwrap(),
                }
            }
            "HASH" | "XSHA256" if hash => {
                use sha2::Digest as _;
                let body = files.lock().await.get(argument).cloned();
                match body {
                    Some(body) => {
                        let digest: String = sha2::Sha256::digest(&body)
                            .iter()
                            .map(|byte| format!("{byte:02x}"))
                            .collect();
                        let reply = if command.eq_ignore_ascii_case("HASH") {
                            format!("213 SHA-256 0-{} {digest} {argument}\r\n", body.len())
                        } else {
                            format!("250 {digest}\r\n")
                        };
                        write.write_all(reply.as_bytes()).await.unwrap();
                    }
                    None => write.write_all(b"550 not found\r\n").await.unwrap(),
                }
            }
            "USER" => write.write_all(b"331 password required\r\n").await.unwrap(),
            "PASS" => write.write_all(b"230 logged in\r\n").await.unwrap(),
            "TYPE" | "NOOP" => write.write_all(b"200 ok\r\n").await.unwrap(),
            "EPSV" => {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let port = listener.local_addr().unwrap().port();
                write
                    .write_all(
                        format!("229 Entering Extended Passive Mode (|||{port}|)\r\n").as_bytes(),
                    )
                    .await
                    .unwrap();
                data_listener = Some(listener);
            }
            "PASV" => {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let port = listener.local_addr().unwrap().port();
                write
                    .write_all(
                        format!(
                            "227 Entering Passive Mode (127,0,0,1,{},{})\r\n",
                            port / 256,
                            port % 256
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                data_listener = Some(listener);
            }
            // RFC 3659 facts, a `cdir` and a `pdir` line as real servers send, and names after
            // the first space (so spaces and non-ASCII characters survive).
            "MLSD" if mlsd => {
                write.write_all(b"150 opening data\r\n").await.unwrap();
                let (mut data, _) = data_listener.take().unwrap().accept().await.unwrap();
                let mut listing = String::from(
                    "type=cdir;modify=20240101000000; .\r\ntype=pdir;modify=20240101000000; ..\r\n",
                );
                for dir in dirs.lock().await.iter().filter(|p| p.as_str() != "/") {
                    listing.push_str(&format!(
                        "type=dir;modify=20240102030405; {}\r\n",
                        dir.trim_start_matches('/')
                    ));
                }
                for (path, body) in files.lock().await.iter() {
                    if path.starts_with("mfmt:") {
                        continue;
                    }
                    listing.push_str(&format!(
                        "type=file;size={};modify=20240102030405.250; {}\r\n",
                        body.len(),
                        path.trim_start_matches('/')
                    ));
                }
                data.write_all(listing.as_bytes()).await.unwrap();
                drop(data);
                write.write_all(b"226 transfer complete\r\n").await.unwrap();
            }
            "LIST" => {
                write.write_all(b"150 opening data\r\n").await.unwrap();
                let (mut data, _) = data_listener.take().unwrap().accept().await.unwrap();
                let mut listing = String::new();
                for dir in dirs.lock().await.iter().filter(|p| p.as_str() != "/") {
                    listing.push_str(&format!(
                        "drwxr-xr-x 1 owner group 0 Jan 01 2024 {}\r\n",
                        dir.trim_start_matches('/')
                    ));
                }
                for (path, body) in files.lock().await.iter() {
                    listing.push_str(&format!(
                        "-rw-r--r-- 1 owner group {} Jan 01 2024 {}\r\n",
                        body.len(),
                        path.trim_start_matches('/')
                    ));
                }
                data.write_all(listing.as_bytes()).await.unwrap();
                drop(data);
                write.write_all(b"226 transfer complete\r\n").await.unwrap();
            }
            // The time is kept under `mfmt:<path>` in the same map (a test-only shortcut).
            "MFMT" => match argument.split_once(' ') {
                Some((time, path)) if files.lock().await.contains_key(path) => {
                    files
                        .lock()
                        .await
                        .insert(format!("mfmt:{path}"), time.as_bytes().to_vec());
                    write
                        .write_all(format!("213 Modify={time}; {path}\r\n").as_bytes())
                        .await
                        .unwrap();
                }
                _ => write.write_all(b"550 not found\r\n").await.unwrap(),
            },
            "SIZE" => match files.lock().await.get(argument).map(Vec::len) {
                Some(size) => write
                    .write_all(format!("213 {size}\r\n").as_bytes())
                    .await
                    .unwrap(),
                None => write.write_all(b"550 not found\r\n").await.unwrap(),
            },
            "RETR" => {
                let body = files.lock().await.get(argument).cloned();
                if let Some(body) = body {
                    write.write_all(b"150 opening data\r\n").await.unwrap();
                    let (mut data, _) = data_listener.take().unwrap().accept().await.unwrap();
                    data.write_all(&body).await.unwrap();
                    drop(data);
                    write.write_all(b"226 transfer complete\r\n").await.unwrap();
                } else {
                    write.write_all(b"550 not found\r\n").await.unwrap();
                }
            }
            "STOR" | "APPE" => {
                write.write_all(b"150 opening data\r\n").await.unwrap();
                let (mut data, _) = data_listener.take().unwrap().accept().await.unwrap();
                let mut body = Vec::new();
                data.read_to_end(&mut body).await.unwrap();
                let mut files = files.lock().await;
                if command.eq_ignore_ascii_case("APPE") {
                    files.entry(argument.to_owned()).or_default().extend(body);
                } else {
                    files.insert(argument.to_owned(), body);
                }
                drop(files);
                write.write_all(b"226 transfer complete\r\n").await.unwrap();
            }
            "MKD" => {
                dirs.lock().await.insert(argument.to_owned());
                write.write_all(b"257 created\r\n").await.unwrap();
            }
            "RNFR" => {
                rename_from = Some(argument.to_owned());
                write.write_all(b"350 ready\r\n").await.unwrap();
            }
            "RNTO" => {
                let from = rename_from.take().unwrap();
                let mut files = files.lock().await;
                if let Some(body) = files.remove(&from) {
                    files.insert(argument.to_owned(), body);
                }
                write.write_all(b"250 renamed\r\n").await.unwrap();
            }
            "DELE" => {
                files.lock().await.remove(argument);
                write.write_all(b"250 deleted\r\n").await.unwrap();
            }
            "RMD" => {
                dirs.lock().await.remove(argument);
                write.write_all(b"250 deleted\r\n").await.unwrap();
            }
            "QUIT" => {
                write.write_all(b"221 bye\r\n").await.unwrap();
                break;
            }
            _ => write.write_all(b"502 unsupported\r\n").await.unwrap(),
        }
    }
}

#[test]
fn reports_only_implemented_ftp_capabilities() {
    let capabilities = provider(false).capabilities();
    for supported in [
        ProviderCapabilities::LIST,
        ProviderCapabilities::READ,
        ProviderCapabilities::WRITE,
        ProviderCapabilities::CREATE_DIRECTORY,
        ProviderCapabilities::RENAME,
        ProviderCapabilities::MOVE,
        ProviderCapabilities::DELETE,
    ] {
        assert!(capabilities.contains(supported));
    }
    for unsupported in [
        ProviderCapabilities::WATCH,
        ProviderCapabilities::CHECKSUM,
        ProviderCapabilities::SERVER_SIDE_COPY,
        ProviderCapabilities::SET_TIMESTAMPS,
        ProviderCapabilities::SET_PERMISSIONS,
        ProviderCapabilities::TRASH,
    ] {
        assert!(!capabilities.contains(unsupported));
    }
}

/// Task 0108: the endpoint must identify the concrete connection (id *and*
/// transport security), never just the `ftp` provider type.
#[test]
fn transfer_capabilities_identify_the_connection_rather_than_the_provider_type() {
    let provider = provider(false);
    let first = provider
        .transfer_capabilities(
            &Location::parse("ftp://11111111-1111-4111-8111-111111111111/a.txt").unwrap(),
        )
        .unwrap();
    let same_connection = provider
        .transfer_capabilities(
            &Location::parse("ftp://11111111-1111-4111-8111-111111111111/nested/b.txt").unwrap(),
        )
        .unwrap();
    let other_connection = provider
        .transfer_capabilities(
            &Location::parse("ftp://22222222-2222-4222-8222-222222222222/a.txt").unwrap(),
        )
        .unwrap();
    let same_id_over_tls = provider
        .transfer_capabilities(
            &Location::parse("ftps://11111111-1111-4111-8111-111111111111/a.txt").unwrap(),
        )
        .unwrap();

    assert!(first.shares_endpoint_with(&same_connection));
    assert!(!first.shares_endpoint_with(&other_connection));
    assert!(!first.shares_endpoint_with(&same_id_over_tls));
    // FTP has no server-side copy, but `RNFR`/`RNTO` is a real server-side move.
    assert!(!first.server_side_copy);
    assert!(first.server_side_move);
    assert!(!first.random_read);
    // `APPE` can continue a proven partial (task 0317).
    assert!(first.random_write);
    assert!(!first.sized_upload);
    assert!(!first.resumable_download);
}

#[test]
fn transfer_capabilities_reject_a_malformed_location() {
    let result = provider(false).transfer_capabilities(&Location::new(
        fm_domain::ProviderId::new("ftp"),
        "ftp://not-a-uuid/a.txt",
    ));

    assert!(matches!(result, Err(VfsError::InvalidLocation { .. })));
}

#[test]
fn change_tracking_reports_conservative_polling_rather_than_the_native_watch_default() {
    assert_eq!(
        provider(false).change_tracking(),
        ChangeTracking::Poll {
            interval: CONSERVATIVE_POLL_INTERVAL
        }
    );
}

#[tokio::test]
async fn cancellation_prevents_a_network_operation() {
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let location = Location::parse("ftp://11111111-1111-4111-8111-111111111111/").unwrap();
    let result = provider(false)
        .list(&location, ListOptions::default(), cancellation)
        .await;
    assert!(matches!(result, Err(VfsError::Cancelled)));
}

#[tokio::test]
async fn location_security_must_match_saved_connection_kind() {
    let location = Location::parse("ftps://11111111-1111-4111-8111-111111111111/").unwrap();
    let result = provider(false)
        .list(&location, ListOptions::default(), CancellationToken::new())
        .await;
    assert!(matches!(result, Err(VfsError::InvalidLocation { .. })));
}

#[tokio::test]
async fn explicit_ftps_rejects_an_untrusted_server_certificate() {
    let (addr, task) = start_untrusted_ftps_fixture().await;
    let parameters = FtpConnectionParameters {
        host: "localhost".to_owned(),
        port: addr.port(),
        username: "user".to_owned(),
        password: "secret".to_owned(),
        explicit_tls: true,
        implicit_tls: false,
    };
    let result = FtpFileSystemProvider::verify_connectivity(&parameters).await;
    task.abort();
    assert!(matches!(result, Err(VfsError::Io { .. })));
}

#[tokio::test]
#[ignore = "public Rebex smoke test; requires internet access"]
async fn rebex_ftp_lists_and_reads_its_public_example_file() {
    run_rebex_smoke(false).await;
}

#[tokio::test]
#[ignore = "public Rebex smoke test; requires internet access"]
async fn rebex_explicit_ftps_lists_and_reads_its_public_example_file() {
    run_rebex_smoke(true).await;
}

async fn run_rebex_smoke(explicit_tls: bool) {
    if let Err(message) = try_rebex_smoke(explicit_tls).await {
        if std::env::var_os("FM_REBEX_STRICT").is_some() {
            panic!("{message}");
        }
        eprintln!("Rebex smoke test skipped: {message}");
    }
}

async fn try_rebex_smoke(explicit_tls: bool) -> Result<(), String> {
    let provider = FtpFileSystemProvider::new(Arc::new(RebexResolver { explicit_tls }));
    let scheme = if explicit_tls { "ftps" } else { "ftp" };
    let directory = Location::parse(&format!(
        "{scheme}://11111111-1111-4111-8111-111111111111/pub/example"
    ))
    .map_err(|error| error.to_string())?;
    let page = provider
        .list(&directory, ListOptions::default(), CancellationToken::new())
        .await
        .map_err(|error| format!("{scheme} listing failed: {error}"))?;
    let readme = page
        .entries
        .iter()
        .find(|entry| entry.name == "readme.txt")
        .ok_or_else(|| format!("{scheme} listing did not contain readme.txt"))?;
    let mut reader = provider
        .open_read(
            &EntryRef {
                id: readme.id,
                location: readme.location.clone(),
            },
            CancellationToken::new(),
        )
        .await
        .map_err(|error| format!("{scheme} readme.txt open failed: {error}"))?;
    let mut contents = Vec::new();
    reader
        .read_to_end(&mut contents)
        .await
        .map_err(|error| format!("{scheme} readme.txt download failed: {error}"))?;
    if contents.is_empty() {
        return Err(format!("{scheme} readme.txt was empty"));
    }
    Ok(())
}

#[tokio::test]
async fn passive_ftp_fixture_supports_the_file_workflow() {
    let fixture = Fixture::start().await;
    let provider = provider_at(false, fixture.addr.port());
    let root = Location::parse("ftp://11111111-1111-4111-8111-111111111111/").unwrap();
    let cancellation = CancellationToken::new();

    let listed = provider
        .list(&root, ListOptions::default(), cancellation.clone())
        .await
        .unwrap();
    assert!(listed.entries.iter().any(|entry| entry.name == "hello.txt"));

    let upload = root.join("upload.txt").unwrap();
    let mut writer = provider
        .open_write(
            &upload,
            fm_vfs::WriteOptions {
                overwrite: true,
                ..Default::default()
            },
            cancellation.clone(),
        )
        .await
        .unwrap();
    writer.write_all(b"uploaded").await.unwrap();
    writer.shutdown().await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while !fixture.files.lock().await.contains_key("/upload.txt") {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        fixture.files.lock().await.get("/upload.txt").unwrap(),
        b"uploaded"
    );

    let mut reader = provider
        .open_read(
            &EntryRef {
                id: fm_domain::EntryId::new(),
                location: upload.clone(),
            },
            cancellation.clone(),
        )
        .await
        .unwrap();
    let mut downloaded = Vec::new();
    reader.read_to_end(&mut downloaded).await.unwrap();
    assert_eq!(downloaded, b"uploaded");

    provider
        .create_directory(&root, "folder", cancellation.clone())
        .await
        .unwrap();
    let moved = root.join("moved.txt").unwrap();
    provider
        .rename(
            &EntryRef {
                id: fm_domain::EntryId::new(),
                location: upload,
            },
            &moved,
            cancellation.clone(),
        )
        .await
        .unwrap();
    provider
        .remove(
            &EntryRef {
                id: fm_domain::EntryId::new(),
                location: moved,
            },
            fm_vfs::RemoveOptions::default(),
            cancellation,
        )
        .await
        .unwrap();
    assert!(!fixture.files.lock().await.contains_key("/moved.txt"));
}

// ---- task 0317: upload completion and resuming with APPE ----

fn ftp_root() -> Location {
    Location::parse("ftp://11111111-1111-4111-8111-111111111111/").unwrap()
}

#[tokio::test]
async fn shutdown_waits_until_the_server_has_the_whole_upload() {
    let fixture = Fixture::start().await;
    let provider = provider_at(false, fixture.addr.port());
    let mut writer = provider
        .open_write(
            &ftp_root().join("done.bin").unwrap(),
            fm_vfs::WriteOptions {
                overwrite: true,
                ..Default::default()
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
    writer.write_all(b"complete").await.unwrap();
    writer.shutdown().await.unwrap();
    // No polling: the verdict only arrives once the server has stored the file.
    assert_eq!(
        fixture.files.lock().await.get("/done.bin").unwrap(),
        b"complete"
    );
}

#[tokio::test]
async fn an_interrupted_upload_continues_with_appe_from_its_partial() {
    let fixture = Fixture::start().await;
    fixture.put("/.fm-copy-1", b"0123").await;
    let provider = provider_at(false, fixture.addr.port());
    let partial = ftp_root().join(".fm-copy-1").unwrap();

    let mut writer = provider
        .open_write_at(&partial, 4, CancellationToken::new())
        .await
        .unwrap();
    writer.write_all(b"456789").await.unwrap();
    writer.shutdown().await.unwrap();
    assert_eq!(
        fixture.files.lock().await.get("/.fm-copy-1").unwrap(),
        b"0123456789"
    );
}

#[tokio::test]
async fn resuming_at_the_wrong_offset_or_without_a_partial_is_refused() {
    let fixture = Fixture::start().await;
    fixture.put("/.fm-copy-2", b"0123").await;
    let provider = provider_at(false, fixture.addr.port());

    let wrong = provider
        .open_write_at(
            &ftp_root().join(".fm-copy-2").unwrap(),
            2,
            CancellationToken::new(),
        )
        .await;
    assert!(matches!(wrong, Err(VfsError::Io { .. })));
    let missing = provider
        .open_write_at(
            &ftp_root().join(".fm-copy-3").unwrap(),
            0,
            CancellationToken::new(),
        )
        .await;
    assert!(matches!(missing, Err(VfsError::NotFound { .. })));
    // Nothing was appended to the partial that was refused.
    assert_eq!(
        fixture.files.lock().await.get("/.fm-copy-2").unwrap(),
        b"0123"
    );
}

/// Task 0494: `MFMT` carries the modification time (UTC, to the second).
#[tokio::test]
async fn set_modified_time_sends_mfmt() {
    let fixture = Fixture::start().await;
    let provider = provider_at(false, fixture.addr.port());
    let entry = fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location: ftp_root().join("hello.txt").unwrap(),
    };
    provider
        .set_modified_time(&entry, 1_577_934_245, CancellationToken::new())
        .await
        .expect("MFMT accepted");
    assert_eq!(
        fixture.files.lock().await.get("mfmt:/hello.txt").unwrap(),
        b"20200102030405"
    );
}

async fn list_all(provider: &fm_vfs_ftp::FtpFileSystemProvider) -> Vec<fm_domain::EntrySummary> {
    provider
        .list(
            &ftp_root(),
            fm_vfs::ListOptions::default(),
            CancellationToken::new(),
        )
        .await
        .expect("listing")
        .entries
}

/// Task 0508: `MLSD` gives exact times and names with spaces and non-ASCII characters, and the
/// folder's own `cdir`/`pdir` lines are not entries.
#[tokio::test]
async fn mlsd_lists_exact_facts_and_awkward_names() {
    let fixture = Fixture::start().await;
    fixture.put("/my file é 日本.txt", b"12345").await;
    let provider = provider_at(false, fixture.addr.port());
    let mut entries = list_all(&provider).await;
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["hello.txt", "my file é 日本.txt"]);
    let awkward = &entries[1];
    assert_eq!(awkward.size, Some(5));
    assert_eq!(
        awkward.modified_at.map(|at| at.timestamp()),
        Some(1_704_164_645),
        "2024-01-02 03:04:05 UTC, from the modify fact"
    );
}

/// Task 0508: a server without `MLSD` lists with `LIST` instead.
#[tokio::test]
async fn a_server_without_mlsd_is_listed_with_list() {
    let fixture = Fixture::start_without_mlsd().await;
    let provider = provider_at(false, fixture.addr.port());
    let entries = list_all(&provider).await;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "hello.txt");
    // And a second listing still works (the refusal is remembered, not repeated).
    assert_eq!(list_all(&provider).await.len(), 1);
}

/// Task 0508: `FEAT` is read once at login; a server that lists `MLST` gets `MLST` for a single
/// entry, and the name comes from the location rather than from the reply.
#[tokio::test]
async fn feat_enables_mlst_for_a_single_entry() {
    let fixture = Fixture::start_with_feat(false).await;
    fixture.put("/my file é.txt", b"abc").await;
    let provider = provider_at(false, fixture.addr.port());
    let location = ftp_root().join("my file é.txt").unwrap();
    let summary = provider
        .inspect(
            &EntryRef {
                id: fm_domain::EntryId::from(uuid::Uuid::nil()),
                location,
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(summary.size, Some(3));
    assert_eq!(fixture.count("MLST").await, 1);
    assert_eq!(
        fixture.count("MLSD").await,
        0,
        "one entry must not list the folder"
    );
}

/// Task 0508: a server whose `FEAT` has no `MLST` is listed with `LIST` without trying `MLSD`.
#[tokio::test]
async fn a_server_that_does_not_advertise_mlst_is_never_asked_for_mlsd() {
    let fixture = Fixture::start_feat_without_mlst().await;
    let provider = provider_at(false, fixture.addr.port());
    assert_eq!(list_all(&provider).await.len(), 1);
    assert_eq!(fixture.count("MLSD").await, 0);
    assert_eq!(fixture.count("LIST").await, 1);
}

/// Task 0508: `HASH` (or the vendor `XSHA256`) gives the server's own digest of a stored file.
#[tokio::test]
async fn hash_returns_the_servers_own_digest() {
    use sha2::Digest as _;
    let fixture = Fixture::start_with_feat(true).await;
    let provider = provider_at(false, fixture.addr.port());
    let hash = provider
        .native_hash(
            &ftp_root().join("hello.txt").unwrap(),
            CancellationToken::new(),
        )
        .await
        .unwrap()
        .expect("the server offers HASH");
    assert_eq!(hash.algorithm, fm_vfs::HashAlgorithm::Sha256);
    assert_eq!(hash.value, sha2::Sha256::digest(b"hello").to_vec());
    assert_eq!(fixture.count("HASH").await, 1);

    // A server without either command has none.
    let plain = Fixture::start_with_feat(false).await;
    let provider = provider_at(false, plain.addr.port());
    assert!(
        provider
            .native_hash(
                &ftp_root().join("hello.txt").unwrap(),
                CancellationToken::new()
            )
            .await
            .unwrap()
            .is_none()
    );
}

/// Task 0508: a run of command-style calls logs in once; the idle control connection is reused.
#[tokio::test]
async fn idle_control_connections_are_reused() {
    let fixture = Fixture::start().await;
    let provider = provider_at(false, fixture.addr.port());
    for _ in 0..3 {
        assert_eq!(list_all(&provider).await.len(), 1);
    }
    assert_eq!(
        fixture.count("PASS").await,
        1,
        "three listings share one login"
    );
}

/// Task 0508: implicit FTPS starts TLS before the server says anything, so the handshake is the
/// very first thing the fixture sees (an untrusted certificate is then refused).
#[tokio::test]
async fn implicit_ftps_starts_the_tls_handshake_before_the_greeting() {
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let config = tokio_rustls::rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![certificate.cert.der().clone()],
            tokio_rustls::rustls::pki_types::PrivateKeyDer::Pkcs8(
                certificate.signing_key.serialize_der().into(),
            ),
        )
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        // Nothing is written first: a client that waited for `220` would hang here.
        let accepted = acceptor.accept(stream).await;
        let _ = seen_tx.send(accepted.is_ok());
    });
    let parameters = FtpConnectionParameters {
        host: "localhost".to_owned(),
        port: addr.port(),
        username: "user".to_owned(),
        password: "secret".to_owned(),
        explicit_tls: false,
        implicit_tls: true,
    };
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        FtpFileSystemProvider::verify_connectivity(&parameters),
    )
    .await
    .expect("the handshake must start without waiting for a greeting");
    assert!(
        matches!(result, Err(VfsError::Io { .. })),
        "untrusted certificate"
    );
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx)
            .await
            .unwrap(),
        Ok(false),
        "the client abandoned the handshake over the certificate"
    );
    task.abort();
}

/// Task 0508: a location holds its path percent-encoded; the server must be asked for the real
/// name, so a file with a space and non-ASCII letters can be read and sized.
#[tokio::test]
async fn names_with_spaces_and_accents_reach_the_server_decoded() {
    let fixture = Fixture::start().await;
    fixture.put("/my file é.txt", b"abc").await;
    let provider = provider_at(false, fixture.addr.port());
    let location = ftp_root().join("my file é.txt").unwrap();
    let entry = EntryRef {
        id: fm_domain::EntryId::from(uuid::Uuid::nil()),
        location,
    };
    assert_eq!(
        provider
            .file_size(&entry, CancellationToken::new())
            .await
            .unwrap(),
        3
    );
    let mut stream = provider
        .open_read(&entry, CancellationToken::new())
        .await
        .unwrap();
    let mut body = Vec::new();
    stream.read_to_end(&mut body).await.unwrap();
    assert_eq!(body, b"abc");
}

/// Reads `path` from a real-protocol fixture through the provider.
async fn download(
    fixture: &fm_vfs_ftp::fixture::FtpFixture,
    path: &str,
) -> Result<std::io::Result<Vec<u8>>, VfsError> {
    let provider = provider_at(false, fixture.addr.port());
    let id = "11111111-1111-4111-8111-111111111111";
    let location = Location::parse(&format!("ftp://{id}/{path}")).unwrap();
    let entry = EntryRef {
        id: fm_domain::EntryId::new(),
        location,
    };
    let mut reader = provider.open_read(&entry, CancellationToken::new()).await?;
    let mut body = Vec::new();
    Ok(reader.read_to_end(&mut body).await.map(|_| body))
}

#[tokio::test]
async fn a_download_is_binary_so_line_endings_survive() {
    let fixture = fm_vfs_ftp::fixture::FtpFixture::start().await;
    fixture.put("/lines.txt", b"one\ntwo\n").await;

    let body = download(&fixture, "lines.txt").await.unwrap().unwrap();

    assert_eq!(body, b"one\ntwo\n");
}

#[tokio::test]
async fn a_dropped_data_connection_is_an_error_not_the_end_of_the_file() {
    let fixture = fm_vfs_ftp::fixture::FtpFixture::start().await;
    fixture.put("/big.bin", &[1; 200_000]).await;
    fixture.drop_download("/big.bin", 70_000).await;

    let result = download(&fixture, "big.bin").await.unwrap();

    assert!(result.is_err(), "{:?}", result.map(|body| body.len()));
}

#[tokio::test]
async fn a_refused_download_fails_to_open() {
    let fixture = fm_vfs_ftp::fixture::FtpFixture::start().await;

    assert!(download(&fixture, "missing.bin").await.is_err());
}
