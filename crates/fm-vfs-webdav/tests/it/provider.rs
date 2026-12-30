//! Wire-level contracts for the WebDAV provider, exercised against the
//! in-process fixture (`fm_vfs_webdav::fixture`) rather than a mocked
//! provider (task 0147).

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use async_trait::async_trait;
use fm_domain::{EntryId, Location, ProviderId};
use fm_vfs::{
    CONSERVATIVE_POLL_INTERVAL, ChangeTracking, EntryRef, FileSystemProvider, ListOptions,
    ProviderCapabilities, RemoveOptions, VfsError, WriteOptions,
};
use fm_vfs_webdav::fixture::{FIXTURE_PASSWORD, FIXTURE_USERNAME, FixtureAuth, WebDavFixture};
use fm_vfs_webdav::{
    WebDavAuthScheme, WebDavConnectionParameters, WebDavConnectionResolver,
    WebDavFileSystemProvider,
};
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

const CONNECTION_ID: &str = "11111111-1111-4111-8111-111111111111";

struct Resolver {
    base_url: String,
    auth_scheme: WebDavAuthScheme,
}

#[async_trait]
impl WebDavConnectionResolver for Resolver {
    async fn resolve(&self, _id: &str) -> Result<WebDavConnectionParameters, VfsError> {
        Ok(WebDavConnectionParameters {
            base_url: self.base_url.clone(),
            username: FIXTURE_USERNAME.to_owned(),
            password: FIXTURE_PASSWORD.to_owned(),
            auth_scheme: self.auth_scheme,
        })
    }
}

fn provider(base_url: &str, auth_scheme: WebDavAuthScheme) -> WebDavFileSystemProvider {
    WebDavFileSystemProvider::new(Arc::new(Resolver {
        base_url: base_url.to_owned(),
        auth_scheme,
    }))
}

fn root() -> Location {
    Location::parse(&format!("webdav://{CONNECTION_ID}/")).unwrap()
}

#[test]
fn reports_only_implemented_webdav_capabilities() {
    let capabilities = provider("http://127.0.0.1:1/dav", WebDavAuthScheme::Basic).capabilities();
    for supported in [
        ProviderCapabilities::LIST,
        ProviderCapabilities::READ,
        ProviderCapabilities::WRITE,
        ProviderCapabilities::CREATE_DIRECTORY,
        ProviderCapabilities::RENAME,
        ProviderCapabilities::MOVE,
        ProviderCapabilities::SERVER_SIDE_COPY,
        ProviderCapabilities::DELETE,
        ProviderCapabilities::RANDOM_ACCESS,
    ] {
        assert!(capabilities.contains(supported));
    }
    for unsupported in [
        ProviderCapabilities::WATCH,
        ProviderCapabilities::CHECKSUM,
        ProviderCapabilities::SET_TIMESTAMPS,
        ProviderCapabilities::SET_PERMISSIONS,
        ProviderCapabilities::TRASH,
    ] {
        assert!(!capabilities.contains(unsupported));
    }
}

#[test]
fn transfer_capabilities_identify_the_connection_rather_than_the_provider_type() {
    let provider = provider("http://127.0.0.1:1/dav", WebDavAuthScheme::Basic);
    let first = provider
        .transfer_capabilities(
            &Location::parse(&format!("webdav://{CONNECTION_ID}/a.txt")).unwrap(),
        )
        .unwrap();
    let same_connection = provider
        .transfer_capabilities(
            &Location::parse(&format!("webdav://{CONNECTION_ID}/nested/b.txt")).unwrap(),
        )
        .unwrap();
    let other_connection = provider
        .transfer_capabilities(
            &Location::parse("webdav://22222222-2222-4222-8222-222222222222/a.txt").unwrap(),
        )
        .unwrap();

    assert!(first.shares_endpoint_with(&same_connection));
    assert!(!first.shares_endpoint_with(&other_connection));
    // WebDAV has native MOVE/COPY.
    assert!(first.server_side_copy);
    assert!(first.server_side_move);
    // Never probed against this endpoint yet: under-advertised, not assumed.
    assert!(!first.random_read);
    assert!(!first.random_write);
    assert!(first.sized_upload);
    assert!(!first.resumable_download);
}

#[test]
fn transfer_capabilities_reject_a_malformed_location() {
    let result = provider("http://127.0.0.1:1/dav", WebDavAuthScheme::Basic).transfer_capabilities(
        &Location::new(ProviderId::new("webdav"), "webdav://not-a-uuid/a.txt"),
    );
    assert!(matches!(result, Err(VfsError::InvalidLocation { .. })));
}

#[test]
fn change_tracking_reports_conservative_polling_rather_than_the_native_watch_default() {
    assert_eq!(
        provider("http://127.0.0.1:1/dav", WebDavAuthScheme::Basic).change_tracking(),
        ChangeTracking::Poll {
            interval: CONSERVATIVE_POLL_INTERVAL
        }
    );
}

#[tokio::test]
async fn cancellation_prevents_a_network_operation() {
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let result = provider("http://127.0.0.1:1/dav", WebDavAuthScheme::Basic)
        .list(&root(), ListOptions::default(), cancellation)
        .await;
    assert!(matches!(result, Err(VfsError::Cancelled)));
}

async fn run_file_workflow(auth_scheme: WebDavAuthScheme) {
    let fixture_auth = match auth_scheme {
        WebDavAuthScheme::Basic => FixtureAuth::Basic,
        WebDavAuthScheme::Digest => FixtureAuth::Digest,
    };
    let fixture = WebDavFixture::start(fixture_auth).await;
    fixture.put("/hello.txt", b"hello").await;
    fixture.create_directory("/downloads").await;
    fixture.put("/downloads/inner.txt", b"nested").await;

    let provider = provider(&fixture.base_url, auth_scheme);
    let cancellation = CancellationToken::new();

    let listed = provider
        .list(&root(), ListOptions::default(), cancellation.clone())
        .await
        .unwrap();
    assert!(listed.entries.iter().any(|entry| entry.name == "hello.txt"));
    assert!(listed.entries.iter().any(|entry| entry.name == "downloads"));

    let nested = root().join("downloads").unwrap();
    let nested_listing = provider
        .list(&nested, ListOptions::default(), cancellation.clone())
        .await
        .unwrap();
    assert!(
        nested_listing
            .entries
            .iter()
            .any(|entry| entry.name == "inner.txt")
    );

    let upload = root().join("upload.txt").unwrap();
    let mut writer = provider
        .open_write(
            &upload,
            WriteOptions {
                overwrite: true,
                ..Default::default()
            },
            cancellation.clone(),
        )
        .await
        .unwrap();
    writer.write_all(b"uploaded").await.unwrap();
    writer.shutdown().await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while fixture.get("/upload.txt").await.is_none() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(fixture.get("/upload.txt").await.unwrap(), b"uploaded");

    let mut reader = provider
        .open_read(
            &EntryRef {
                id: EntryId::new(),
                location: upload.clone(),
            },
            cancellation.clone(),
        )
        .await
        .unwrap();
    let mut downloaded = Vec::new();
    reader.read_to_end(&mut downloaded).await.unwrap();
    assert_eq!(downloaded, b"uploaded");

    let moved = root().join("moved.txt").unwrap();
    provider
        .rename(
            &EntryRef {
                id: EntryId::new(),
                location: upload,
            },
            &moved,
            cancellation.clone(),
        )
        .await
        .unwrap();
    assert!(fixture.get("/upload.txt").await.is_none());
    assert_eq!(fixture.get("/moved.txt").await.unwrap(), b"uploaded");

    provider
        .remove(
            &EntryRef {
                id: EntryId::new(),
                location: moved,
            },
            RemoveOptions::default(),
            cancellation,
        )
        .await
        .unwrap();
    assert!(fixture.get("/moved.txt").await.is_none());
}

#[tokio::test]
async fn basic_auth_fixture_supports_the_file_workflow() {
    run_file_workflow(WebDavAuthScheme::Basic).await;
}

#[tokio::test]
async fn digest_auth_fixture_supports_the_file_workflow() {
    run_file_workflow(WebDavAuthScheme::Digest).await;
}

#[tokio::test]
async fn server_side_copy_uses_the_native_copy_method() {
    let fixture = WebDavFixture::start(FixtureAuth::Basic).await;
    fixture.put("/original.txt", b"payload").await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);
    let source = EntryRef {
        id: EntryId::new(),
        location: root().join("original.txt").unwrap(),
    };
    let temporary = root().join(".fm-copy-test").unwrap();

    let used_native = provider
        .server_side_copy(&source, &temporary, CancellationToken::new())
        .await
        .unwrap();

    assert!(used_native);
    assert_eq!(
        fixture.get("/.fm-copy-test").await.unwrap(),
        b"payload".to_vec()
    );
    // The original must still exist: COPY, unlike MOVE, does not remove it.
    assert_eq!(fixture.get("/original.txt").await.unwrap(), b"payload");
}

#[tokio::test]
async fn a_locked_resource_reports_a_conflict_rather_than_a_generic_failure() {
    let fixture = WebDavFixture::start(FixtureAuth::Basic).await;
    fixture.put("/locked.txt", b"payload").await;
    fixture.lock("/locked.txt").await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);

    let result = provider
        .remove(
            &EntryRef {
                id: EntryId::new(),
                location: root().join("locked.txt").unwrap(),
            },
            RemoveOptions::default(),
            CancellationToken::new(),
        )
        .await;

    assert!(matches!(result, Err(VfsError::Locked { .. })));
}

#[tokio::test]
async fn https_rejects_an_untrusted_server_certificate() {
    let _ = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider().install_default();
    let certificate = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let fixture = WebDavFixture::start_tls(
        certificate.cert.der().to_vec(),
        certificate.signing_key.serialize_der(),
    )
    .await;

    let parameters = WebDavConnectionParameters {
        base_url: format!("https://localhost:{}/dav", fixture.addr.port()),
        username: FIXTURE_USERNAME.to_owned(),
        password: FIXTURE_PASSWORD.to_owned(),
        auth_scheme: WebDavAuthScheme::Basic,
    };

    let result = WebDavFileSystemProvider::verify_connectivity(&parameters).await;

    assert!(matches!(result, Err(VfsError::Io { .. })));
}

#[tokio::test]
async fn wrong_credentials_report_permission_denied() {
    let fixture = WebDavFixture::start(FixtureAuth::Basic).await;
    let parameters = WebDavConnectionParameters {
        base_url: fixture.base_url.clone(),
        username: FIXTURE_USERNAME.to_owned(),
        password: "wrong".to_owned(),
        auth_scheme: WebDavAuthScheme::Basic,
    };
    let result = WebDavFileSystemProvider::verify_connectivity(&parameters).await;
    assert!(matches!(result, Err(VfsError::PermissionDenied { .. })));
}

// ---- task 0316: ranged reads ----

async fn read_range_bytes(
    provider: &WebDavFileSystemProvider,
    name: &str,
    offset: u64,
    length: Option<u64>,
) -> Vec<u8> {
    let mut reader = provider
        .read_range(
            &EntryRef {
                id: EntryId::new(),
                location: root().join(name).unwrap(),
            },
            offset,
            length,
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).await.unwrap();
    bytes
}

#[tokio::test]
async fn read_range_returns_exactly_the_requested_bytes() {
    let fixture = WebDavFixture::start(FixtureAuth::Basic).await;
    fixture.put("/data.bin", b"0123456789").await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);

    assert_eq!(
        read_range_bytes(&provider, "data.bin", 3, None).await,
        b"3456789"
    );
    assert_eq!(
        read_range_bytes(&provider, "data.bin", 2, Some(4)).await,
        b"2345"
    );
    assert_eq!(
        read_range_bytes(&provider, "data.bin", 0, None).await,
        b"0123456789"
    );
    // At or past the end there is nothing left, not an error.
    assert!(
        read_range_bytes(&provider, "data.bin", 10, None)
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn read_range_skips_the_offset_when_the_server_ignores_range() {
    let fixture = WebDavFixture::start(FixtureAuth::Basic).await;
    fixture.put("/no-range-data.bin", b"0123456789").await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);

    assert_eq!(
        read_range_bytes(&provider, "no-range-data.bin", 4, None).await,
        b"456789"
    );
    assert_eq!(
        read_range_bytes(&provider, "no-range-data.bin", 4, Some(2)).await,
        b"45"
    );
}

#[tokio::test]
async fn read_range_of_a_missing_file_is_not_found() {
    let fixture = WebDavFixture::start(FixtureAuth::Basic).await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);
    let result = provider
        .read_range(
            &EntryRef {
                id: EntryId::new(),
                location: root().join("missing.bin").unwrap(),
            },
            1,
            None,
            CancellationToken::new(),
        )
        .await;
    assert!(matches!(result, Err(VfsError::NotFound { .. })));
}

/// Task 0494: `PROPPATCH` of `getlastmodified` keeps a copied file's date, to the second (HTTP
/// dates have no finer resolution), and a missing file is `NotFound`.
#[tokio::test]
async fn a_copied_file_keeps_its_modification_time_through_proppatch() {
    let fixture = WebDavFixture::start(FixtureAuth::Basic).await;
    fixture.put("/dated.txt", b"payload").await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);
    let entry = EntryRef {
        id: EntryId::new(),
        location: root().join("dated.txt").unwrap(),
    };

    provider
        .set_modified_time(&entry, 1_700_000_000, CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(
        fixture.modified_text("/dated.txt").await.as_deref(),
        Some("Tue, 14 Nov 2023 22:13:20 GMT")
    );
    let listed = provider
        .inspect(&entry, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        listed.modified_at.map(|time| time.timestamp()),
        Some(1_700_000_000)
    );

    let missing = EntryRef {
        id: EntryId::new(),
        location: root().join("missing.txt").unwrap(),
    };
    assert!(
        provider
            .set_modified_time(&missing, 1_700_000_000, CancellationToken::new())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn nextcloud_takes_the_modification_time_as_lastmodified_seconds() {
    let fixture = WebDavFixture::start_nextcloud().await;
    fixture.put("/dated.txt", b"payload").await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);
    let entry = EntryRef {
        id: EntryId::new(),
        location: root().join("dated.txt").unwrap(),
    };

    provider
        .set_modified_time(&entry, 1_700_000_000, CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(
        fixture.modified_text("/dated.txt").await.as_deref(),
        Some("Tue, 14 Nov 2023 22:13:20 GMT")
    );
}

/// A file of `length` bytes whose content depends on the position, so chunks assembled in the
/// wrong order or with a gap cannot be mistaken for the original.
fn patterned(length: usize) -> Vec<u8> {
    (0..length)
        .map(|index| u8::try_from((index * 7 + index / 251) % 256).unwrap())
        .collect()
}

async fn write_sized(
    provider: &WebDavFileSystemProvider,
    name: &str,
    body: &[u8],
) -> Result<(), VfsError> {
    let mut writer = provider
        .open_write_sized(
            &Location::parse(&format!("webdav://{CONNECTION_ID}/{name}")).unwrap(),
            WriteOptions {
                overwrite: false,
                ..Default::default()
            },
            body.len() as u64,
            CancellationToken::new(),
        )
        .await?;
    writer.write_all(body).await.map_err(|error| VfsError::Io {
        message: error.to_string(),
    })?;
    writer.shutdown().await.map_err(|error| VfsError::Io {
        message: error.to_string(),
    })
}

/// Task 0508: on a Nextcloud, a file of 50 MiB or more goes up as numbered chunks that are
/// assembled with one `MOVE`; no request carries the whole file and the checksum travels with it.
#[tokio::test]
async fn a_large_file_on_nextcloud_is_uploaded_in_chunks() {
    let fixture = WebDavFixture::start_nextcloud().await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);
    let body = patterned(50 * 1024 * 1024 + 1);

    write_sized(&provider, "big.bin", &body).await.unwrap();

    assert_eq!(fixture.get("/big.bin").await.as_deref(), Some(&body[..]));
    let requests = fixture.requests().await;
    let chunk_puts = requests
        .iter()
        .filter(|request| request.starts_with("PUT /remote.php/dav/uploads/user/"))
        .count();
    assert_eq!(
        chunk_puts, 6,
        "five full chunks and the remainder: {requests:?}"
    );
    assert!(
        !requests
            .iter()
            .any(|request| request == "PUT /remote.php/dav/files/user/big.bin"),
        "the file itself is never sent in one request"
    );
    assert!(requests.iter().any(
        |request| request.starts_with("MOVE /remote.php/dav/uploads/user/")
            && request.ends_with("/.file")
    ));
    let checksum = fixture.checksum_of("/big.bin").await.expect("OC-Checksum");
    assert!(checksum.starts_with("MD5:"), "{checksum}");
    assert!(
        fixture.paths().await.iter().all(|path| path == "/big.bin"),
        "no chunk is left behind"
    );
}

/// Task 0508: a chunk whose request is lost is sent again on its own; the finished file is whole.
#[tokio::test]
async fn a_dropped_chunk_is_sent_again_and_the_upload_still_completes() {
    let fixture = WebDavFixture::start_nextcloud().await;
    fixture.drop_chunk_once("00002").await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);
    let body = patterned(50 * 1024 * 1024 + 123);

    write_sized(&provider, "big.bin", &body).await.unwrap();

    assert_eq!(fixture.get("/big.bin").await.as_deref(), Some(&body[..]));
    let requests = fixture.requests().await;
    let second_chunk = requests
        .iter()
        .filter(|request| request.ends_with("/00002") && request.starts_with("PUT "))
        .count();
    assert_eq!(second_chunk, 2, "the lost chunk is sent a second time");
    assert!(
        requests
            .iter()
            .any(|request| request.starts_with("PROPFIND /remote.php/dav/uploads/user/")),
        "the upload folder is listed before the retry"
    );
}

/// Task 0508: a plain WebDAV server (no `status.php`) keeps the single streaming `PUT`, however
/// large the file, and a small file on a Nextcloud does too.
#[tokio::test]
async fn other_servers_and_small_files_keep_the_single_put() {
    let plain = WebDavFixture::start(FixtureAuth::Basic).await;
    let provider_plain = provider(&plain.base_url, WebDavAuthScheme::Basic);
    let body = patterned(51 * 1024 * 1024);
    write_sized(&provider_plain, "big.bin", &body)
        .await
        .unwrap();
    assert_eq!(plain.get("/big.bin").await.as_deref(), Some(&body[..]));
    assert!(
        !plain
            .requests()
            .await
            .iter()
            .any(|request| request.contains("uploads")),
        "no chunked upload on a plain server"
    );

    let nextcloud = WebDavFixture::start_nextcloud().await;
    let provider_nextcloud = provider(&nextcloud.base_url, WebDavAuthScheme::Basic);
    write_sized(&provider_nextcloud, "small.txt", b"hello")
        .await
        .unwrap();
    assert_eq!(
        nextcloud.get("/small.txt").await.as_deref(),
        Some(&b"hello"[..])
    );
    assert!(
        nextcloud
            .requests()
            .await
            .iter()
            .any(|request| request == "PUT /remote.php/dav/files/user/small.txt")
    );
}

/// Task 0508: a `413` from a server or proxy says that the size was the problem.
#[tokio::test]
async fn a_413_names_the_size_limit() {
    let fixture = WebDavFixture::start(FixtureAuth::Basic).await;
    fixture.limit_put_size(1024).await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);

    let error = write_sized(&provider, "big.bin", &patterned(4096))
        .await
        .expect_err("the server refuses the body");

    match error {
        VfsError::Io { message } => {
            assert!(message.contains("refused a file of this size"), "{message}");
            assert!(message.contains("413"), "{message}");
        }
        other => panic!("expected a size message, got {other:?}"),
    }
}

/// Task 0508: the source's time travels with the upload, as one request or in chunks, and a
/// declared size is asked for so large files are chunked at all.
#[tokio::test]
async fn an_upload_carries_the_modification_time() {
    let fixture = WebDavFixture::start_nextcloud().await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);
    let location =
        |name: &str| Location::parse(&format!("webdav://{CONNECTION_ID}/{name}")).unwrap();
    assert!(
        provider
            .transfer_capabilities(&location("any"))
            .unwrap()
            .sized_upload,
        "the copy engine only declares a size to a destination that asks"
    );

    for (name, length) in [("small.txt", 5_u64), ("big.bin", 50 * 1024 * 1024)] {
        let mut writer = provider
            .open_write_sized(
                &location(name),
                WriteOptions {
                    overwrite: false,
                    modified_unix_seconds: Some(1_700_000_000),
                },
                length,
                CancellationToken::new(),
            )
            .await
            .unwrap();
        writer
            .write_all(&vec![1; usize::try_from(length).unwrap()])
            .await
            .unwrap();
        writer.shutdown().await.unwrap();

        assert_eq!(
            fixture.modified_text(&format!("/{name}")).await.as_deref(),
            Some("Tue, 14 Nov 2023 22:13:20 GMT"),
            "{name}"
        );
    }
}

/// Task 0500: a thumbnail's cache key needs the file's revision, from one request.
#[tokio::test]
async fn identity_reports_the_etag_which_changes_with_the_content() {
    let fixture = WebDavFixture::start(FixtureAuth::Basic).await;
    fixture.put("/photo.jpg", b"first").await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);
    let entry = EntryRef {
        id: EntryId::new(),
        location: root().join("photo.jpg").unwrap(),
    };

    let before = provider
        .identity(&entry, CancellationToken::new())
        .await
        .unwrap();
    fixture.put("/photo.jpg", b"other").await;
    let after = provider
        .identity(&entry, CancellationToken::new())
        .await
        .unwrap();

    assert_eq!(before.size, Some(5));
    assert!(before.revision.is_some());
    assert_ne!(before.revision, after.revision);
}

#[tokio::test]
async fn publishing_without_overwrite_keeps_a_file_that_appears_after_the_check() {
    let fixture = WebDavFixture::start(FixtureAuth::Basic).await;
    fixture.put("/.partial", b"mine").await;
    fixture.appear_before_move("/report.txt", b"theirs").await;
    let provider = provider(&fixture.base_url, WebDavAuthScheme::Basic);
    let temporary = root().join(".partial").unwrap();

    let result = provider
        .commit_copy(
            &EntryRef {
                id: EntryId::new(),
                location: temporary.clone(),
            },
            &temporary,
            &root().join("report.txt").unwrap(),
            fm_vfs::CopyCommitOptions {
                overwrite: false,
                preserve_metadata: false,
            },
            CancellationToken::new(),
        )
        .await;

    assert!(
        matches!(result, Err(VfsError::AlreadyExists { .. })),
        "{result:?}"
    );
    assert_eq!(fixture.get("/report.txt").await.unwrap(), b"theirs");
}
