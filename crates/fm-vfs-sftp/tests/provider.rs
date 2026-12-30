//! Integration tests for [`fm_vfs_sftp::SftpFileSystemProvider`] against the
//! real in-process `fm-ssh` fixture (task 0104, spec §18 "SFTP": "list,
//! upload, download, rename, mkdir, delete, cancellation, ... Unicode
//! paths").

use std::sync::Arc;

use async_trait::async_trait;
use fm_domain::{EntryKind, Location, ProviderId};
use fm_ssh::fixture::{FIXTURE_PASSWORD, FIXTURE_USERNAME, SshFixture};
use fm_ssh::{
    InMemoryKnownHostsStore, KnownHostsStore, SshConnectTarget, SshConnectionManager,
    SshConnectionParameters, SshCredential, SshHostKeyPolicy,
};
use fm_vfs::{
    AttributeChange, CONSERVATIVE_POLL_INTERVAL, ChangeTracking, EntryRef, FileSystemProvider,
    ListOptions, ProviderCapabilities, ProviderRegistry, RemoveOptions, VfsError, WriteOptions,
};
use fm_vfs_sftp::{SftpFileSystemProvider, SshConnectionResolver};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const CONNECTION_ID: &str = "11111111-1111-4111-8111-111111111111";

struct FixtureResolver {
    fixture_addr: std::net::SocketAddr,
    allow_server_commands: bool,
}

#[async_trait]
impl SshConnectionResolver for FixtureResolver {
    async fn allows_server_commands(&self, _connection_id: &str) -> bool {
        self.allow_server_commands
    }

    async fn resolve(&self, connection_id: &str) -> Result<SshConnectionParameters, VfsError> {
        assert_eq!(connection_id, CONNECTION_ID);
        Ok(SshConnectionParameters {
            target: SshConnectTarget {
                host: self.fixture_addr.ip().to_string(),
                port: self.fixture_addr.port(),
                username: FIXTURE_USERNAME.to_owned(),
            },
            credential: SshCredential::Password(FIXTURE_PASSWORD.to_owned().into()),
            host_key_policy: SshHostKeyPolicy::PromptOnFirstUse,
            keepalive: None,
            jump: None,
        })
    }
}

/// Starts a fixture, pre-trusts its host key, and returns a provider wired
/// to browse it under [`CONNECTION_ID`], plus the fixture itself (which
/// callers use as the "remote root" for building test paths).
async fn provider_and_fixture() -> (SftpFileSystemProvider, SshFixture) {
    let (provider, fixture, _connections) = provider_fixture_and_connections().await;
    (provider, fixture)
}

/// Same as [`provider_and_fixture`], but also returns the
/// [`SshConnectionManager`] the provider was built with, for tests that need
/// to directly manipulate the session cache (e.g. simulating a dropped
/// connection).
async fn provider_fixture_and_connections() -> (
    SftpFileSystemProvider,
    SshFixture,
    Arc<SshConnectionManager>,
) {
    provider_with_commands(false).await
}

/// A provider whose connection does (or does not) allow server-side commands, against a fixture
/// that really runs them.
async fn provider_with_commands(
    allow_server_commands: bool,
) -> (
    SftpFileSystemProvider,
    SshFixture,
    Arc<SshConnectionManager>,
) {
    let fixture = SshFixture::start().await;
    fixture.run_commands();
    let known_hosts = Arc::new(InMemoryKnownHostsStore::new());
    known_hosts
        .accept(CONNECTION_ID, fixture.host_key_fingerprint.clone())
        .await
        .expect("seeding the trusted fingerprint must succeed");
    let connections = Arc::new(SshConnectionManager::new(known_hosts));
    let resolver = Arc::new(FixtureResolver {
        fixture_addr: fixture.addr,
        allow_server_commands,
    });
    let provider = SftpFileSystemProvider::new(connections.clone(), resolver);
    (provider, fixture, connections)
}

/// Builds an `sftp://` location from a root-relative Unix-style path. The
/// fixture's wire protocol is always Unix-style, independent of the host
/// OS - see `fm_ssh::fixture`'s module doc for why this must not be built
/// from `fixture.path()`'s native OS path.
fn location(_fixture: &SshFixture, relative: &str) -> Location {
    let uri = format!("sftp://{CONNECTION_ID}/{relative}");
    Location::parse(&uri).expect("test location must parse")
}

fn root_location(_fixture: &SshFixture) -> Location {
    let uri = format!("sftp://{CONNECTION_ID}/");
    Location::parse(&uri).expect("test root location must parse")
}

fn entry_ref(location: Location) -> EntryRef {
    EntryRef {
        id: fm_domain::EntryId::from(Uuid::new_v4()),
        location,
    }
}

fn cancellation() -> CancellationToken {
    CancellationToken::new()
}

/// Like `Result::expect_err`, but does not require the `Ok` type to
/// implement `Debug` - several provider methods return a boxed
/// `AsyncRead`/`AsyncWrite`/stream trait object on success, which cannot.
fn expect_err<T, E>(result: Result<T, E>, message: &str) -> E {
    match result {
        Ok(_) => panic!("{message}"),
        Err(error) => error,
    }
}

#[tokio::test]
async fn id_and_capabilities_are_reported_accurately() {
    let (provider, _fixture) = provider_and_fixture().await;
    assert_eq!(provider.id(), ProviderId::new("sftp"));

    let capabilities = provider.capabilities();
    for expected in [
        ProviderCapabilities::LIST,
        ProviderCapabilities::READ,
        ProviderCapabilities::WRITE,
        ProviderCapabilities::CREATE_DIRECTORY,
        ProviderCapabilities::RENAME,
        ProviderCapabilities::MOVE,
        ProviderCapabilities::DELETE,
        ProviderCapabilities::RANDOM_ACCESS,
    ] {
        assert!(capabilities.contains(expected), "missing {expected:?}");
    }
    for unexpected in [
        ProviderCapabilities::SERVER_SIDE_COPY,
        ProviderCapabilities::TRASH,
        ProviderCapabilities::WATCH,
    ] {
        assert!(
            !capabilities.contains(unexpected),
            "unexpectedly advertised {unexpected:?}"
        );
    }
}

#[tokio::test]
async fn capacity_query_is_optional_when_the_server_lacks_statvfs() {
    let (provider, fixture) = provider_and_fixture().await;
    let available = provider
        .available_space(&root_location(&fixture), cancellation())
        .await
        .expect("capacity query should not fail when statvfs is unsupported");

    assert!(available.is_none_or(|bytes| bytes > 0));
}

#[tokio::test]
async fn registry_rejects_malformed_sftp_locations_through_the_owning_provider() {
    let (provider, _fixture) = provider_and_fixture().await;
    let mut registry = ProviderRegistry::new();
    registry.register(Arc::new(provider));

    assert!(matches!(
        registry.parse("sftp://not-a-connection-id/home"),
        Err(VfsError::InvalidLocation { .. })
    ));
}

/// Task 0108: the endpoint must identify the *connection*, not the provider
/// type, so that a copy between two different SFTP hosts never takes a
/// same-backend fast path.
#[tokio::test]
async fn transfer_capabilities_identify_the_connection_rather_than_the_provider_type() {
    let (provider, fixture) = provider_and_fixture().await;

    let here = provider
        .transfer_capabilities(&location(&fixture, "a.txt"))
        .expect("transfer capabilities must resolve");
    let same_connection = provider
        .transfer_capabilities(&location(&fixture, "nested/b.txt"))
        .expect("transfer capabilities must resolve");
    let other_connection = provider
        .transfer_capabilities(
            &Location::parse("sftp://22222222-2222-4222-8222-222222222222/a.txt")
                .expect("test location must parse"),
        )
        .expect("transfer capabilities must resolve");

    assert!(here.shares_endpoint_with(&same_connection));
    assert!(!here.shares_endpoint_with(&other_connection));
    // SFTPv3 has no portable server-side clone: a copy within one connection is offered, and runs
    // `cp` only when the connection allows server-side commands (task 0506); otherwise the
    // provider answers "not possible" and the copy streams. `rename` is a genuine server-side move.
    assert!(here.server_side_copy);
    assert!(here.server_side_move);
    // Offset reads and writes are implemented over SFTPv3 `seek` (task 0303), and the flags
    // claim exactly that. The sized-upload-session flags stay off: SFTP needs no declared size.
    assert!(here.random_read);
    assert!(here.random_write);
    assert!(!here.sized_upload);
    assert!(!here.resumable_download);
}

#[tokio::test]
async fn transfer_capabilities_reject_a_location_belonging_to_another_provider() {
    let (provider, _fixture) = provider_and_fixture().await;

    let result = provider
        .transfer_capabilities(&Location::new(ProviderId::new("file"), "file:///tmp/a.txt"));

    assert!(matches!(result, Err(VfsError::InvalidLocation { .. })));
}

#[tokio::test]
async fn change_tracking_reports_conservative_polling_rather_than_the_native_watch_default() {
    let (provider, _fixture) = provider_and_fixture().await;

    assert_eq!(
        provider.change_tracking(),
        ChangeTracking::Poll {
            interval: CONSERVATIVE_POLL_INTERVAL
        }
    );
}

#[tokio::test]
async fn watch_reports_unsupported_rather_than_a_default_no_op() {
    let (provider, fixture) = provider_and_fixture().await;
    let error = expect_err(
        provider
            .watch(&root_location(&fixture), cancellation())
            .await,
        "watch must be unsupported",
    );
    assert!(matches!(
        error,
        VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WATCH
        }
    ));
}

#[tokio::test]
async fn mkdir_list_and_metadata_round_trip() {
    let (provider, fixture) = provider_and_fixture().await;
    let root = root_location(&fixture);

    let created = provider
        .create_directory(&root, "docs", cancellation())
        .await
        .expect("mkdir must succeed");
    assert!(fixture.path("docs").is_dir());

    let page = provider
        .list(&root, ListOptions::default(), cancellation())
        .await
        .expect("list must succeed");
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].name, "docs");
    assert_eq!(page.entries[0].kind, EntryKind::Directory);
    assert!(!page.has_more);

    let metadata = provider
        .metadata(&created, cancellation())
        .await
        .expect("metadata must succeed");
    assert_eq!(metadata.entry_id, created.id);
    assert!(metadata.permissions.expect("permissions").readable);
}

#[tokio::test]
async fn list_paginates_across_multiple_pages() {
    // Note: each `list()` call re-lists the whole remote directory fresh (no
    // server-side cursor survives between calls - SFTPv3's own stable
    // cursor, a single `opendir` handle's sequential `readdir`s, cannot
    // outlive one `list()` call the way `ListOptions::continuation_token`
    // requires). Real filesystems/SFTP servers do not guarantee enumeration
    // order is identical across two independent listings of the same
    // directory, so this test only asserts the paging *mechanics*
    // (`has_more`/`continuation_token`/`total_known_entries`), not that a
    // specific item lands on a specific page - documented as a known
    // limitation in this task's Agent Notes.
    let (provider, fixture) = provider_and_fixture().await;
    let root = root_location(&fixture);
    for index in 0..5 {
        std::fs::write(fixture.path(&format!("file-{index}.txt")), b"x").unwrap();
    }

    let first_page = provider
        .list(
            &root,
            ListOptions {
                page_size: 2,
                continuation_token: None,
            },
            cancellation(),
        )
        .await
        .expect("first page must succeed");
    assert_eq!(first_page.entries.len(), 2);
    assert!(first_page.has_more);
    assert_eq!(first_page.total_known_entries, Some(5));
    assert!(first_page.continuation_token.is_some());

    let full_page = provider
        .list(
            &root,
            ListOptions {
                page_size: 10,
                continuation_token: None,
            },
            cancellation(),
        )
        .await
        .expect("a page large enough for everything must succeed");
    assert!(!full_page.has_more);
    assert_eq!(full_page.continuation_token, None);
    let mut names: Vec<String> = full_page
        .entries
        .iter()
        .map(|entry| entry.name.clone())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "file-0.txt",
            "file-1.txt",
            "file-2.txt",
            "file-3.txt",
            "file-4.txt"
        ]
    );
}

#[tokio::test]
async fn upload_and_download_round_trip_real_bytes() {
    let (provider, fixture) = provider_and_fixture().await;
    let destination = location(&fixture, "uploaded.bin");
    let payload = b"the quick brown fox jumps over the lazy dog".to_vec();

    let mut writer = provider
        .open_write(
            &destination,
            WriteOptions {
                overwrite: false,
                ..Default::default()
            },
            cancellation(),
        )
        .await
        .expect("open_write must succeed");
    writer
        .write_all(&payload)
        .await
        .expect("write must succeed");
    writer.shutdown().await.expect("shutdown must succeed");

    // shutdown() already drains every pending SFTP write ack and the close ack
    // before returning, so the server has processed the write - but under a
    // loaded CI runner the written bytes can take a moment to become visible
    // to a bystander `std::fs::read` on this same file. Poll briefly rather
    // than assuming the very first read observes them.
    let mut on_disk = Vec::new();
    for _ in 0..100 {
        on_disk = std::fs::read(fixture.path("uploaded.bin")).unwrap();
        if on_disk == payload {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(on_disk, payload);

    let mut reader = provider
        .open_read(&entry_ref(destination), cancellation())
        .await
        .expect("open_read must succeed");
    let mut downloaded = Vec::new();
    reader
        .read_to_end(&mut downloaded)
        .await
        .expect("read must succeed");
    assert_eq!(downloaded, payload);
}

#[tokio::test]
async fn open_write_without_overwrite_refuses_an_existing_file() {
    let (provider, fixture) = provider_and_fixture().await;
    std::fs::write(fixture.path("exists.txt"), b"original").unwrap();
    let destination = location(&fixture, "exists.txt");

    let error = expect_err(
        provider
            .open_write(
                &destination,
                WriteOptions {
                    overwrite: false,
                    ..Default::default()
                },
                cancellation(),
            )
            .await,
        "must refuse to silently overwrite",
    );
    assert!(matches!(
        error,
        VfsError::AlreadyExists { .. } | VfsError::Io { .. }
    ));
    assert_eq!(
        std::fs::read(fixture.path("exists.txt")).unwrap(),
        b"original"
    );
}

#[tokio::test]
async fn rename_moves_a_file_within_the_same_connection() {
    let (provider, fixture) = provider_and_fixture().await;
    std::fs::write(fixture.path("old-name.txt"), b"content").unwrap();
    let source = entry_ref(location(&fixture, "old-name.txt"));
    let destination = location(&fixture, "new-name.txt");

    let renamed = provider
        .rename(&source, &destination, cancellation())
        .await
        .expect("rename must succeed");
    assert_eq!(renamed.location, destination);
    assert!(!fixture.path("old-name.txt").exists());
    assert_eq!(
        std::fs::read(fixture.path("new-name.txt")).unwrap(),
        b"content"
    );
}

#[tokio::test]
async fn remove_deletes_a_file() {
    let (provider, fixture) = provider_and_fixture().await;
    std::fs::write(fixture.path("doomed.txt"), b"x").unwrap();
    let entry = entry_ref(location(&fixture, "doomed.txt"));

    provider
        .remove(&entry, RemoveOptions::default(), cancellation())
        .await
        .expect("remove must succeed");
    assert!(!fixture.path("doomed.txt").exists());
}

#[tokio::test]
async fn remove_recursive_deletes_a_populated_directory_tree() {
    let (provider, fixture) = provider_and_fixture().await;
    std::fs::create_dir_all(fixture.path("tree/nested")).unwrap();
    std::fs::write(fixture.path("tree/file.txt"), b"x").unwrap();
    std::fs::write(fixture.path("tree/nested/inner.txt"), b"y").unwrap();
    let entry = entry_ref(location(&fixture, "tree"));

    provider
        .remove(
            &entry,
            RemoveOptions {
                recursive: true,
                use_trash: false,
            },
            cancellation(),
        )
        .await
        .expect("recursive remove must succeed");
    assert!(!fixture.path("tree").exists());
}

#[tokio::test]
async fn remove_non_recursive_on_a_non_empty_directory_fails_without_deleting_it() {
    let (provider, fixture) = provider_and_fixture().await;
    std::fs::create_dir_all(fixture.path("populated")).unwrap();
    std::fs::write(fixture.path("populated/child.txt"), b"x").unwrap();
    let entry = entry_ref(location(&fixture, "populated"));

    let result = provider
        .remove(&entry, RemoveOptions::default(), cancellation())
        .await;
    assert!(result.is_err());
    assert!(fixture.path("populated").exists());
    assert!(fixture.path("populated/child.txt").exists());
}

#[tokio::test]
async fn trash_removal_reports_unsupported() {
    let (provider, fixture) = provider_and_fixture().await;
    std::fs::write(fixture.path("trashme.txt"), b"x").unwrap();
    let entry = entry_ref(location(&fixture, "trashme.txt"));

    let error = provider
        .remove(
            &entry,
            RemoveOptions {
                recursive: false,
                use_trash: true,
            },
            cancellation(),
        )
        .await
        .expect_err("trash must be unsupported");
    assert!(matches!(
        error,
        VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::TRASH
        }
    ));
}

#[tokio::test]
async fn unicode_file_and_directory_names_round_trip() {
    let (provider, fixture) = provider_and_fixture().await;
    let root = root_location(&fixture);

    let directory = provider
        .create_directory(&root, "café \u{1F600}", cancellation())
        .await
        .expect("mkdir with a unicode name must succeed");
    assert_eq!(directory.location.name().unwrap(), "café \u{1F600}");

    let file_destination = directory.location.join("naïve résumé.txt").unwrap();
    let mut writer = provider
        .open_write(
            &file_destination,
            WriteOptions {
                overwrite: false,
                ..Default::default()
            },
            cancellation(),
        )
        .await
        .expect("open_write with a unicode name must succeed");
    writer.write_all(b"unicode payload").await.unwrap();
    writer.shutdown().await.unwrap();

    let page = provider
        .list(&directory.location, ListOptions::default(), cancellation())
        .await
        .expect("listing a unicode directory must succeed");
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].name, "naïve résumé.txt");

    let mut reader = provider
        .open_read(&entry_ref(file_destination), cancellation())
        .await
        .expect("reading a unicode-named file must succeed");
    let mut downloaded = Vec::new();
    reader.read_to_end(&mut downloaded).await.unwrap();
    assert_eq!(downloaded, b"unicode payload");
}

#[tokio::test]
async fn same_filesystem_is_true_within_one_connection_and_false_across_connections() {
    let (provider, fixture) = provider_and_fixture().await;
    let source = entry_ref(location(&fixture, "a.txt"));
    let same_connection_dir = root_location(&fixture);
    assert!(
        provider
            .same_filesystem(&source, &same_connection_dir, cancellation())
            .await
            .expect("same_filesystem must succeed")
    );

    let other_connection =
        Location::parse("sftp://22222222-2222-4222-8222-222222222222/tmp").unwrap();
    assert!(
        !provider
            .same_filesystem(&source, &other_connection, cancellation())
            .await
            .expect("same_filesystem across connections must succeed")
    );
}

#[tokio::test]
async fn commit_copy_publishes_a_remote_temporary_file_without_local_staging() {
    let (provider, fixture) = provider_and_fixture().await;
    let temporary = location(&fixture, ".fm-copy-test");
    let destination = location(&fixture, "published.txt");

    let mut writer = provider
        .open_write(
            &temporary,
            WriteOptions {
                overwrite: false,
                ..Default::default()
            },
            cancellation(),
        )
        .await
        .expect("open_write on the temporary must succeed");
    writer.write_all(b"staged remotely").await.unwrap();
    writer.shutdown().await.unwrap();
    // The temporary file is a REAL file on the fixture's remote root - not a
    // local file anywhere in this test process's own temp directory.
    assert!(fixture.path(".fm-copy-test").exists());

    let published = provider
        .commit_copy(
            &entry_ref(temporary.clone()),
            &temporary,
            &destination,
            fm_vfs::CopyCommitOptions::default(),
            cancellation(),
        )
        .await
        .expect("commit_copy must succeed");
    assert_eq!(published.location, destination);
    assert!(!fixture.path(".fm-copy-test").exists());
    assert_eq!(
        std::fs::read(fixture.path("published.txt")).unwrap(),
        b"staged remotely"
    );
}

#[tokio::test]
async fn commit_copy_without_overwrite_refuses_an_existing_destination() {
    let (provider, fixture) = provider_and_fixture().await;
    std::fs::write(fixture.path("final.txt"), b"already here").unwrap();
    let temporary = location(&fixture, ".fm-copy-conflict");
    std::fs::write(fixture.path(".fm-copy-conflict"), b"new content").unwrap();
    let destination = location(&fixture, "final.txt");

    let error = provider
        .commit_copy(
            &entry_ref(temporary.clone()),
            &temporary,
            &destination,
            fm_vfs::CopyCommitOptions::default(),
            cancellation(),
        )
        .await
        .expect_err("must refuse to overwrite");
    assert!(matches!(error, VfsError::AlreadyExists { .. }));
    assert_eq!(
        std::fs::read(fixture.path("final.txt")).unwrap(),
        b"already here"
    );
}

#[tokio::test]
async fn discard_copy_removes_the_temporary_and_tolerates_it_already_being_gone() {
    let (provider, fixture) = provider_and_fixture().await;
    let temporary = location(&fixture, ".fm-copy-abandoned");
    std::fs::write(fixture.path(".fm-copy-abandoned"), b"partial").unwrap();

    provider
        .discard_copy(&temporary, cancellation())
        .await
        .expect("discard_copy must succeed");
    assert!(!fixture.path(".fm-copy-abandoned").exists());

    // Calling it again (already gone) must not error.
    provider
        .discard_copy(&temporary, cancellation())
        .await
        .expect("discard_copy must tolerate an already-missing temporary");
}

#[tokio::test]
async fn cancellation_before_any_io_reports_cancelled_without_creating_anything() {
    let (provider, fixture) = provider_and_fixture().await;
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let destination = location(&fixture, "never-created.txt");

    let error = expect_err(
        provider
            .open_write(
                &destination,
                WriteOptions {
                    overwrite: false,
                    ..Default::default()
                },
                cancellation,
            )
            .await,
        "a pre-cancelled call must be rejected",
    );
    assert!(matches!(error, VfsError::Cancelled));
    assert!(!fixture.path("never-created.txt").exists());
}

#[tokio::test]
async fn a_dropped_session_reconnects_transparently_for_a_subsequent_operation() {
    let (provider, fixture, connections) = provider_fixture_and_connections().await;
    let root = root_location(&fixture);

    provider
        .list(&root, ListOptions::default(), cancellation())
        .await
        .expect("first list must succeed");

    // Simulate "the session died" the way a real dropped connection would
    // surface to the manager: invalidate the cached session directly. The
    // very next call must transparently redial and still succeed, rather
    // than requiring the caller to explicitly reconnect first (spec §6.8
    // "reconnect for browsing").
    connections.invalidate(CONNECTION_ID).await;

    provider
        .list(&root, ListOptions::default(), cancellation())
        .await
        .expect("a subsequent list must transparently reconnect and succeed");
}

/// Task 0504: a download that stalls past the request timeout continues on a new connection.
#[tokio::test]
async fn a_stalled_download_continues_with_the_right_bytes() {
    let (provider, fixture) = provider_and_fixture().await;
    let payload: Vec<u8> = (0..3 * 1024 * 1024 + 4099_u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    std::fs::write(fixture.path("large.bin"), &payload).unwrap();
    fixture.stall_read_once(1024 * 1024, std::time::Duration::from_secs(11));
    let mut reader = provider
        .open_read(&entry_ref(location(&fixture, "large.bin")), cancellation())
        .await
        .expect("open_read");
    let mut whole = Vec::new();
    reader.read_to_end(&mut whole).await.expect("read");

    assert_same_bytes(&whole, &payload);
}

#[cfg(unix)]
#[tokio::test]
async fn permissions_and_ownership_are_read_and_changed_through_setstat() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let (provider, fixture) = provider_and_fixture().await;
    std::fs::write(fixture.path("note.txt"), b"x").unwrap();
    let target = entry_ref(location(&fixture, "note.txt"));

    assert!(
        provider
            .capabilities()
            .contains(ProviderCapabilities::SET_PERMISSIONS)
    );
    let support = provider.attribute_support(&target.location).unwrap();
    assert!(support.mode && support.ownership && !support.windows_attributes);

    provider
        .change_attributes(
            &target,
            AttributeChange {
                mode: Some(0o4750),
                ..AttributeChange::default()
            },
            cancellation(),
        )
        .await
        .expect("chmod over SFTP");
    let mode = std::fs::metadata(fixture.path("note.txt"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o7777, 0o4750);

    let snapshot = provider
        .read_attributes(&target, cancellation())
        .await
        .unwrap();
    assert_eq!(snapshot.mode, Some(0o4750));
    let meta = std::fs::metadata(fixture.path("note.txt")).unwrap();
    assert_eq!(snapshot.uid, Some(meta.uid()));
    assert_eq!(snapshot.gid, Some(meta.gid()));

    // Handing the file to root must surface as a permission error for an unprivileged user.
    if meta.uid() != 0 {
        let error = provider
            .change_attributes(
                &target,
                AttributeChange {
                    uid: Some(0),
                    ..AttributeChange::default()
                },
                cancellation(),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, VfsError::PermissionDenied { .. }),
            "{error:?}"
        );
    }
}

#[tokio::test]
async fn windows_attributes_are_unsupported_over_sftp() {
    let (provider, fixture) = provider_and_fixture().await;
    std::fs::write(fixture.path("note.txt"), b"x").unwrap();
    let error = provider
        .change_attributes(
            &entry_ref(location(&fixture, "note.txt")),
            AttributeChange {
                hidden: Some(true),
                ..AttributeChange::default()
            },
            cancellation(),
        )
        .await
        .unwrap_err();
    assert!(matches!(error, VfsError::UnsupportedCapability { .. }));
}

/// Task 0303: offset reads start at the requested byte and honour an optional length.
#[tokio::test]
async fn read_range_returns_the_requested_slice() {
    let (provider, fixture) = provider_and_fixture().await;
    std::fs::write(fixture.path("range.txt"), b"0123456789").unwrap();
    let entry = entry_ref(location(&fixture, "range.txt"));

    let mut tail = provider
        .read_range(&entry, 4, None, cancellation())
        .await
        .expect("open at offset");
    let mut bytes = Vec::new();
    tail.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, b"456789");

    let mut middle = provider
        .read_range(&entry, 2, Some(3), cancellation())
        .await
        .expect("open a bounded slice");
    let mut bytes = Vec::new();
    middle.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, b"234");
}

/// Task 0303: writing at an offset continues a partial without truncating what is there.
#[tokio::test]
async fn open_write_at_continues_a_partial_without_truncating_it() {
    let (provider, fixture) = provider_and_fixture().await;
    std::fs::write(fixture.path(".fm-copy-partial"), b"ABCDE").unwrap();
    let partial = location(&fixture, ".fm-copy-partial");

    let mut writer = provider
        .open_write_at(&partial, 5, cancellation())
        .await
        .expect("open at the end of the partial");
    writer.write_all(b"FGHIJ").await.unwrap();
    writer.shutdown().await.unwrap();

    let mut on_disk = Vec::new();
    for _ in 0..50 {
        on_disk = std::fs::read(fixture.path(".fm-copy-partial")).unwrap();
        if on_disk.len() == 10 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(
        on_disk, b"ABCDEFGHIJ",
        "the existing prefix is untouched and the tail appended"
    );
}

/// Task 0303: a writer that could leave a hole or a stale tail, or whose partial is gone, is
/// refused.
#[tokio::test]
async fn open_write_at_refuses_a_missing_partial_and_an_offset_past_its_end() {
    let (provider, fixture) = provider_and_fixture().await;

    let missing = location(&fixture, ".fm-copy-missing");
    let error = expect_err(
        provider.open_write_at(&missing, 0, cancellation()).await,
        "a missing partial cannot be resumed",
    );
    assert!(matches!(error, VfsError::NotFound { .. }), "got {error:?}");
    assert!(
        !fixture.path(".fm-copy-missing").exists(),
        "resuming must never create the partial"
    );

    std::fs::write(fixture.path(".fm-copy-short"), b"abc").unwrap();
    let short = location(&fixture, ".fm-copy-short");
    let error = expect_err(
        provider.open_write_at(&short, 10, cancellation()).await,
        "an offset past the end would publish a hole",
    );
    assert!(matches!(error, VfsError::Io { .. }), "got {error:?}");
    assert_eq!(
        std::fs::read(fixture.path(".fm-copy-short")).unwrap(),
        b"abc"
    );

    std::fs::write(fixture.path(".fm-copy-long"), b"abcdefghij").unwrap();
    let long = location(&fixture, ".fm-copy-long");
    let error = expect_err(
        provider.open_write_at(&long, 4, cancellation()).await,
        "an offset before the end would keep a stale tail",
    );
    assert!(matches!(error, VfsError::Io { .. }), "got {error:?}");
    assert_eq!(
        std::fs::read(fixture.path(".fm-copy-long")).unwrap(),
        b"abcdefghij"
    );
}

/// Bytes that differ from place to place, so a block written at the wrong offset shows.
fn patterned(length: usize) -> Vec<u8> {
    (0..length as u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect()
}

/// Fails with both lengths and the first differing offset, which says more than the bytes would.
fn assert_same_bytes(actual: &[u8], expected: &[u8]) {
    let first_difference = actual.iter().zip(expected).position(|(a, b)| a != b);
    assert_eq!(
        (actual.len(), first_difference),
        (expected.len(), None),
        "(length, first differing offset)"
    );
}

/// Task 0504: a file of many blocks (and an odd tail) arrives complete and in order through the
/// pipelined reader, whole and from an offset.
#[tokio::test]
async fn a_large_download_arrives_complete_and_in_order() {
    let (provider, fixture) = provider_and_fixture().await;
    let payload: Vec<u8> = (0..3 * 1024 * 1024 + 4099_u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    std::fs::write(fixture.path("large.bin"), &payload).unwrap();
    let entry = entry_ref(location(&fixture, "large.bin"));

    let mut whole = Vec::new();
    provider
        .open_read(&entry, cancellation())
        .await
        .expect("open_read")
        .read_to_end(&mut whole)
        .await
        .expect("read");
    assert_same_bytes(&whole, &payload);

    let start = 1_000_003_u64;
    let mut slice = Vec::new();
    provider
        .read_range(&entry, start, Some(500_000), cancellation())
        .await
        .expect("read_range")
        .read_to_end(&mut slice)
        .await
        .expect("read");
    assert_same_bytes(&slice, &payload[start as usize..start as usize + 500_000]);

    let mut tail = Vec::new();
    provider
        .read_range(&entry, start, None, cancellation())
        .await
        .expect("read_range")
        .read_to_end(&mut tail)
        .await
        .expect("read");
    assert_same_bytes(&tail, &payload[start as usize..]);
}

#[tokio::test]
async fn reading_an_empty_file_yields_nothing() {
    let (provider, fixture) = provider_and_fixture().await;
    std::fs::write(fixture.path("empty.bin"), b"").unwrap();
    let mut data = Vec::new();
    provider
        .open_read(&entry_ref(location(&fixture, "empty.bin")), cancellation())
        .await
        .expect("open_read")
        .read_to_end(&mut data)
        .await
        .expect("read");
    assert!(data.is_empty());
}

/// Task 0493: many large writes in flight are all acknowledged. They once were not, because the
/// test server echoed the client's requests back into its replies (fixed in `fm_ssh::fixture`);
/// writes of 64 KiB or more were enough to garble the reply stream.
#[tokio::test]
async fn an_upload_of_a_mebibyte_in_large_writes_is_acknowledged() {
    let (provider, fixture) = provider_and_fixture().await;
    for (index, (count, size)) in [(4, 256 * 1024), (16, 64 * 1024), (4, 4 * 1024 * 1024)]
        .into_iter()
        .enumerate()
    {
        let name = format!("up{index}.bin");
        let payload = patterned(count * size);
        let mut writer = provider
            .open_write(
                &location(&fixture, &name),
                WriteOptions {
                    overwrite: false,
                    ..Default::default()
                },
                cancellation(),
            )
            .await
            .expect("open_write");
        for part in payload.chunks(size) {
            writer.write_all(part).await.expect("write");
        }
        tokio::time::timeout(std::time::Duration::from_secs(30), writer.flush())
            .await
            .expect("the acknowledgements all arrive")
            .expect("flush");
        writer.shutdown().await.expect("shutdown");
        assert_same_bytes(&std::fs::read(fixture.path(&name)).unwrap(), &payload);
    }
}

#[cfg(unix)]
mod server_side {
    use super::*;
    use fm_vfs::{HashAlgorithm, NativeHash};

    const HELLO_SHA256: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    fn expected_hash() -> NativeHash {
        NativeHash {
            algorithm: HashAlgorithm::Sha256,
            value: fm_vfs::decode_hex(HELLO_SHA256).expect("hex"),
        }
    }

    #[tokio::test]
    async fn the_server_computes_a_sha256_when_commands_are_allowed() {
        let (provider, fixture, _) = provider_with_commands(true).await;
        std::fs::write(fixture.path("hello.txt"), b"hello").expect("write");
        let hash = provider
            .native_hash(&location(&fixture, "hello.txt"), cancellation())
            .await
            .expect("hash");
        assert_eq!(hash, Some(expected_hash()));
    }

    #[tokio::test]
    async fn no_command_runs_when_the_connection_does_not_allow_them() {
        let (provider, fixture, _) = provider_with_commands(false).await;
        fixture.withhold_copy_data();
        std::fs::write(fixture.path("hello.txt"), b"hello").expect("write");
        assert_eq!(
            provider
                .native_hash(&location(&fixture, "hello.txt"), cancellation())
                .await
                .expect("hash"),
            None
        );
        let copied = provider
            .server_side_copy(
                &entry_ref(location(&fixture, "hello.txt")),
                &location(&fixture, "copy.txt"),
                cancellation(),
            )
            .await
            .expect("copy");
        assert!(!copied);
        assert!(!fixture.path("copy.txt").exists());
        let found = provider
            .search_names(
                &root_location(&fixture),
                "hello",
                ListOptions::default(),
                cancellation(),
            )
            .await
            .expect("search");
        assert!(found.is_none());
    }

    #[tokio::test]
    async fn a_missing_tool_makes_every_command_fall_back() {
        let (provider, fixture, _) = provider_with_commands(true).await;
        fixture.withhold_copy_data();
        std::fs::write(fixture.path("hello.txt"), b"hello").expect("write");
        fixture.lack_command("sha256sum");
        fixture.lack_command("shasum");
        fixture.lack_command("cp");
        fixture.lack_command("find");
        assert_eq!(
            provider
                .native_hash(&location(&fixture, "hello.txt"), cancellation())
                .await
                .expect("hash"),
            None
        );
        let copied = provider
            .server_side_copy(
                &entry_ref(location(&fixture, "hello.txt")),
                &location(&fixture, "copy.txt"),
                cancellation(),
            )
            .await
            .expect("copy");
        assert!(!copied);
        assert!(
            provider
                .search_names(
                    &root_location(&fixture),
                    "hello",
                    ListOptions::default(),
                    cancellation(),
                )
                .await
                .expect("search")
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_copy_within_the_server_runs_cp_and_keeps_hostile_names_inert() {
        let (provider, fixture, _) = provider_with_commands(true).await;
        fixture.withhold_copy_data();
        std::fs::write(fixture.path("it's; touch pwned #.txt"), b"hello").expect("write");
        let copied = provider
            .server_side_copy(
                &entry_ref(location(&fixture, "it%27s;%20touch%20pwned%20%23.txt")),
                &location(&fixture, "copy%20of%20it.txt"),
                cancellation(),
            )
            .await
            .expect("copy");
        assert!(copied);
        assert_eq!(
            std::fs::read(fixture.path("copy of it.txt")).expect("copy exists"),
            b"hello"
        );
        assert!(!fixture.path("pwned").exists(), "a file name never runs");
    }

    #[tokio::test]
    async fn copy_data_copies_without_any_command_permission() {
        let (provider, fixture, _) = provider_with_commands(false).await;
        std::fs::write(fixture.path("hello.txt"), b"hello").expect("write");
        let copied = provider
            .server_side_copy(
                &entry_ref(location(&fixture, "hello.txt")),
                &location(&fixture, "copy.txt"),
                cancellation(),
            )
            .await
            .expect("copy");
        assert!(copied);
        assert_eq!(
            std::fs::read(fixture.path("copy.txt")).expect("copy"),
            b"hello"
        );
        assert!(
            fixture.last_exec_command.lock().unwrap().is_none(),
            "no command ran"
        );
    }

    #[tokio::test]
    async fn grep_names_the_files_that_contain_the_text_and_du_sizes_a_folder() {
        let (provider, fixture, _) = provider_with_commands(true).await;
        std::fs::create_dir_all(fixture.path("a/b")).expect("dirs");
        std::fs::write(fixture.path("a/b/one.txt"), b"find the NEEDLE here").expect("write");
        std::fs::write(fixture.path("a/two.txt"), b"nothing").expect("write");
        std::fs::write(fixture.path("a/it's [x].txt"), b"a needle").expect("write");
        let root = root_location(&fixture);
        let ask = |case_sensitive: bool| {
            provider.search_contents(&root, "needle", case_sensitive, cancellation())
        };
        let mut found: Vec<_> = ask(false)
            .await
            .expect("grep")
            .expect("ran")
            .entries
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        found.sort();
        assert_eq!(found, ["it's [x].txt", "one.txt"]);
        let exact: Vec<_> = ask(true)
            .await
            .expect("grep")
            .expect("ran")
            .entries
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(exact, ["it's [x].txt"]);
        // Nothing matching is an answer (an empty page), not a failure.
        let none = provider
            .search_contents(
                &root_location(&fixture),
                "absent-text",
                true,
                cancellation(),
            )
            .await
            .expect("grep")
            .expect("ran");
        assert!(none.entries.is_empty());

        let size = provider
            .folder_size(&location(&fixture, "a"), cancellation())
            .await
            .expect("du")
            .expect("answer");
        assert!(size >= 1024, "du reports whole KiB blocks, got {size}");
    }

    #[tokio::test]
    async fn find_returns_matches_at_any_depth_ignoring_case() {
        let (provider, fixture, _) = provider_with_commands(true).await;
        std::fs::create_dir_all(fixture.path("a/b")).expect("dirs");
        std::fs::write(fixture.path("a/b/Report 2026.txt"), b"x").expect("write");
        std::fs::write(fixture.path("a/other.txt"), b"x").expect("write");
        std::fs::write(fixture.path("a/r[e]port*.txt"), b"x").expect("write");
        let page = provider
            .search_names(
                &root_location(&fixture),
                "REPORT 20",
                ListOptions::default(),
                cancellation(),
            )
            .await
            .expect("search")
            .expect("find ran");
        let names: Vec<_> = page
            .entries
            .iter()
            .map(|entry| entry.name.clone())
            .collect();
        assert_eq!(names, vec!["Report 2026.txt".to_owned()]);
        assert_eq!(
            page.entries[0].location.uri,
            format!("sftp://{CONNECTION_ID}/a/b/Report%202026.txt")
        );

        let literal = provider
            .search_names(
                &root_location(&fixture),
                "[e]port*",
                ListOptions::default(),
                cancellation(),
            )
            .await
            .expect("search")
            .expect("find ran");
        assert_eq!(literal.entries.len(), 1, "glob characters are literal");
    }
}

/// Task 0495: a connection that allows commands hashes on the server; one that does not leaves
/// the file to be streamed.
#[tokio::test]
async fn the_server_hashes_a_file_only_when_commands_are_allowed() {
    for allowed in [true, false] {
        let (provider, fixture, _connections) = provider_with_commands(allowed).await;
        std::fs::write(fixture.path("abc.txt"), b"abc").expect("fixture file");

        let digest = provider
            .compute_sha256_on_server(&location(&fixture, "abc.txt"), cancellation())
            .await
            .expect("asks");

        // SHA-256 of "abc" (FIPS 180-2). `None` also when the host has no hashing tool.
        const ABC: [u8; 4] = [0xba, 0x78, 0x16, 0xbf];
        match (allowed, digest) {
            (true, Some(digest)) => assert_eq!(&digest[..4], &ABC),
            #[cfg(windows)]
            (true, None) => {}
            (false, None) => {}
            (allowed, digest) => panic!("allowed: {allowed}, digest: {digest:?}"),
        }
    }
}
