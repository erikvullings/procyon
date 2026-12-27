//! Contract tests for [`fm_vfs_gdrive::GoogleDriveFileSystemProvider`] against the in-process
//! Drive fixture (task 0509): no real Google call is ever made.

use std::sync::Arc;

use async_trait::async_trait;
use fm_domain::{EntryKind, Location};
use fm_vfs::{
    CopyCommitOptions, EntryRef, FileSystemProvider, ListOptions, RemoveOptions, VfsError,
    WriteOptions,
};
use fm_vfs_gdrive::fixture::DriveFixture;
use fm_vfs_gdrive::{
    DriveAccessToken, DriveConfig, DriveConnectionResolver, ExportPreference,
    GoogleDriveFileSystemProvider, UPLOAD_CHUNK_BYTES,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

const CONNECTION: &str = "11111111-1111-4111-8111-111111111111";

struct FixedResolver(ExportPreference);

#[async_trait]
impl DriveConnectionResolver for FixedResolver {
    async fn resolve(&self, connection_id: &str) -> Result<DriveAccessToken, VfsError> {
        if connection_id == CONNECTION {
            Ok(DriveAccessToken::new("test-token"))
        } else {
            Err(VfsError::NotFound {
                location: connection_id.to_owned(),
            })
        }
    }

    async fn export_preference(&self, _: &str) -> Result<ExportPreference, VfsError> {
        Ok(self.0)
    }
}

fn provider(fixture: &DriveFixture) -> GoogleDriveFileSystemProvider {
    provider_exporting(fixture, ExportPreference::Office)
}

fn provider_exporting(
    fixture: &DriveFixture,
    preference: ExportPreference,
) -> GoogleDriveFileSystemProvider {
    GoogleDriveFileSystemProvider::with_config(
        Arc::new(FixedResolver(preference)),
        DriveConfig::for_tests(fixture.base_url()),
    )
}

fn root() -> Location {
    Location::parse(&format!("gdrive://{CONNECTION}/")).expect("root location")
}

fn at(path: &str) -> Location {
    path.split('/').fold(root(), |location, segment| {
        location.join(segment).expect("segment")
    })
}

fn entry(location: Location) -> EntryRef {
    EntryRef {
        id: fm_domain::EntryId::new(),
        location,
    }
}

fn cancel() -> CancellationToken {
    CancellationToken::new()
}

async fn names(provider: &GoogleDriveFileSystemProvider, location: &Location) -> Vec<String> {
    let page = provider
        .list(location, ListOptions::default(), cancel())
        .await
        .expect("list");
    let mut names: Vec<_> = page.entries.into_iter().map(|entry| entry.name).collect();
    names.sort();
    names
}

async fn read_all(provider: &GoogleDriveFileSystemProvider, location: &Location) -> Vec<u8> {
    let mut stream = provider
        .open_read(&entry(location.clone()), cancel())
        .await
        .expect("open_read");
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.expect("read");
    bytes
}

async fn write_all(
    provider: &GoogleDriveFileSystemProvider,
    location: &Location,
    bytes: &[u8],
    sized: bool,
    overwrite: bool,
) -> Result<(), VfsError> {
    let options = WriteOptions {
        overwrite,
        ..Default::default()
    };
    let mut writer = if sized {
        provider
            .open_write_sized(location, options, bytes.len() as u64, cancel())
            .await?
    } else {
        provider.open_write(location, options, cancel()).await?
    };
    writer.write_all(bytes).await.expect("write");
    writer.shutdown().await.map_err(|error| VfsError::Io {
        message: error.to_string(),
    })
}

#[tokio::test]
async fn the_root_lists_my_drive_shared_with_me_and_shared_drives() {
    let fixture = DriveFixture::start().await;
    fixture.create_shared_drive("Team");
    let provider = provider(&fixture);

    assert_eq!(
        names(&provider, &root()).await,
        ["My Drive", "Shared with me", "Team"]
    );
}

#[tokio::test]
async fn a_folder_lists_files_folders_sizes_and_times() {
    let fixture = DriveFixture::start().await;
    let docs = fixture.create_folder("root", "Docs");
    fixture.create_file(&docs, "a.txt", b"12345");
    fixture.create_folder(&docs, "Sub");
    let provider = provider(&fixture);

    let page = provider
        .list(&at("My Drive/Docs"), ListOptions::default(), cancel())
        .await
        .expect("list");
    let a = page
        .entries
        .iter()
        .find(|entry| entry.name == "a.txt")
        .expect("a.txt");
    assert_eq!(a.kind, EntryKind::File);
    assert_eq!(a.size, Some(5));
    assert!(a.modified_at.is_some());
    let sub = page
        .entries
        .iter()
        .find(|entry| entry.name == "Sub")
        .expect("Sub");
    assert_eq!(sub.kind, EntryKind::Directory);
    assert_eq!(sub.size, None);
}

#[tokio::test]
async fn listing_reads_every_page() {
    let fixture = DriveFixture::start().await;
    for index in 0..5 {
        fixture.create_file("root", &format!("file-{index}.txt"), b"x");
    }
    fixture.set_page_limit(2);
    let provider = provider(&fixture);

    assert_eq!(names(&provider, &at("My Drive")).await.len(), 5);
}

#[tokio::test]
async fn duplicate_names_are_numbered_and_each_path_reaches_one_file() {
    let fixture = DriveFixture::start().await;
    let first = fixture.create_file("root", "report.pdf", b"first");
    let second = fixture.create_file("root", "report.pdf", b"second");
    let provider = provider(&fixture);

    assert_eq!(
        names(&provider, &at("My Drive")).await,
        ["report (2).pdf", "report.pdf"]
    );
    assert_eq!(
        read_all(&provider, &at("My Drive/report.pdf")).await,
        b"first"
    );
    assert_eq!(
        read_all(&provider, &at("My Drive/report (2).pdf")).await,
        b"second"
    );
    assert_ne!(first, second);
}

#[tokio::test]
async fn google_documents_are_shown_with_an_extension_and_exported_on_read() {
    let fixture = DriveFixture::start().await;
    fixture.create_native("root", "Plan", "application/vnd.google-apps.document");
    let office = provider(&fixture);
    assert_eq!(names(&office, &at("My Drive")).await, ["Plan.docx"]);
    let summary = office
        .inspect(&entry(at("My Drive/Plan.docx")), cancel())
        .await
        .expect("inspect");
    assert!(summary.read_only);
    assert_eq!(summary.size, None);
    let bytes = read_all(&office, &at("My Drive/Plan.docx")).await;
    assert!(
        String::from_utf8_lossy(&bytes).contains("wordprocessingml.document"),
        "{bytes:?}"
    );
    assert_eq!(
        office
            .file_size(&entry(at("My Drive/Plan.docx")), cancel())
            .await
            .expect("size"),
        bytes.len() as u64
    );

    let pdf = provider_exporting(&fixture, ExportPreference::Pdf);
    assert_eq!(names(&pdf, &at("My Drive")).await, ["Plan.pdf"]);
    assert!(
        read_all(&pdf, &at("My Drive/Plan.pdf"))
            .await
            .starts_with(b"EXPORT[application/pdf]")
    );
}

#[tokio::test]
async fn a_range_of_a_file_is_read_without_the_rest() {
    let fixture = DriveFixture::start().await;
    fixture.create_file("root", "digits.txt", b"0123456789");
    let provider = provider(&fixture);
    let target = entry(at("My Drive/digits.txt"));

    let mut slice = provider
        .read_range(&target, 3, Some(4), cancel())
        .await
        .expect("read_range");
    let mut bytes = Vec::new();
    slice.read_to_end(&mut bytes).await.expect("read");
    assert_eq!(bytes, b"3456");

    let mut tail = provider
        .read_range(&target, 8, None, cancel())
        .await
        .expect("read_range");
    let mut bytes = Vec::new();
    tail.read_to_end(&mut bytes).await.expect("read");
    assert_eq!(bytes, b"89");

    let mut beyond = provider
        .read_range(&target, 99, None, cancel())
        .await
        .expect("read_range");
    let mut bytes = Vec::new();
    beyond.read_to_end(&mut bytes).await.expect("read");
    assert!(bytes.is_empty());
}

#[tokio::test]
async fn shared_with_me_and_shared_drives_are_browsable() {
    let fixture = DriveFixture::start().await;
    fixture.share_with_me("from-a-friend.txt", b"hello");
    let drive = fixture.create_shared_drive("Team");
    fixture.create_file(&drive, "budget.txt", b"team money");
    let provider = provider(&fixture);

    assert_eq!(
        names(&provider, &at("Shared with me")).await,
        ["from-a-friend.txt"]
    );
    assert_eq!(
        read_all(&provider, &at("Shared with me/from-a-friend.txt")).await,
        b"hello"
    );
    assert_eq!(names(&provider, &at("Team")).await, ["budget.txt"]);
    assert_eq!(
        read_all(&provider, &at("Team/budget.txt")).await,
        b"team money"
    );
}

#[tokio::test]
async fn a_missing_path_is_not_found_and_a_file_is_not_a_directory() {
    let fixture = DriveFixture::start().await;
    fixture.create_file("root", "a.txt", b"x");
    let provider = provider(&fixture);

    let missing = provider
        .list(&at("My Drive/nope"), ListOptions::default(), cancel())
        .await;
    assert!(
        matches!(missing, Err(VfsError::NotFound { .. })),
        "{missing:?}"
    );
    let not_dir = provider
        .list(&at("My Drive/a.txt"), ListOptions::default(), cancel())
        .await;
    assert!(
        matches!(not_dir, Err(VfsError::NotADirectory { .. })),
        "{not_dir:?}"
    );
}

#[tokio::test]
async fn a_directory_is_created_once() {
    let fixture = DriveFixture::start().await;
    let provider = provider(&fixture);

    let created = provider
        .create_directory(&at("My Drive"), "Fresh", cancel())
        .await
        .expect("create_directory");
    assert_eq!(created.location, at("My Drive/Fresh"));
    assert_eq!(names(&provider, &at("My Drive")).await, ["Fresh"]);
    let again = provider
        .create_directory(&at("My Drive"), "Fresh", cancel())
        .await;
    assert!(
        matches!(again, Err(VfsError::AlreadyExists { .. })),
        "{again:?}"
    );
    let in_root = provider.create_directory(&root(), "Nope", cancel()).await;
    assert!(in_root.is_err());
}

#[tokio::test]
async fn uploads_create_replace_and_verify() {
    let fixture = DriveFixture::start().await;
    let provider = provider(&fixture);
    let target = at("My Drive/new.bin");

    write_all(&provider, &target, b"first", false, false)
        .await
        .expect("create");
    let id = fixture.child_id("root", "new.bin").expect("stored");
    assert_eq!(fixture.content_of(&id).as_deref(), Some(&b"first"[..]));

    let refused = write_all(&provider, &target, b"second", true, false).await;
    assert!(
        matches!(refused, Err(VfsError::AlreadyExists { .. })),
        "{refused:?}"
    );

    write_all(&provider, &target, b"second", true, true)
        .await
        .expect("replace");
    assert_eq!(fixture.content_of(&id).as_deref(), Some(&b"second"[..]));
    assert_eq!(
        fixture.child_id("root", "new.bin").as_deref(),
        Some(id.as_str()),
        "replaced in place"
    );

    write_all(&provider, &at("My Drive/empty"), b"", true, false)
        .await
        .expect("empty");
    let empty = fixture.child_id("root", "empty").expect("empty stored");
    assert_eq!(fixture.content_of(&empty).as_deref(), Some(&b""[..]));
}

fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

#[tokio::test]
async fn a_large_upload_goes_up_in_chunks_whether_or_not_the_size_is_known() {
    let fixture = DriveFixture::start().await;
    let provider = provider(&fixture);
    let content = noise(UPLOAD_CHUNK_BYTES * 2 + 12_345);

    write_all(
        &provider,
        &at("My Drive/unsized.bin"),
        &content,
        false,
        false,
    )
    .await
    .expect("unsized");
    write_all(&provider, &at("My Drive/sized.bin"), &content, true, false)
        .await
        .expect("sized");
    for name in ["unsized.bin", "sized.bin"] {
        let id = fixture.child_id("root", name).expect("stored");
        assert!(
            fixture.content_of(&id).as_deref() == Some(content.as_slice()),
            "{name}"
        );
    }
    let session_puts = fixture
        .requests()
        .iter()
        .filter(|request| request.path.starts_with("/upload/session/"))
        .count();
    assert_eq!(session_puts, 6, "three chunks per file");
}

#[tokio::test]
async fn a_size_that_is_an_exact_multiple_of_the_chunk_finishes_cleanly() {
    let fixture = DriveFixture::start().await;
    let provider = provider(&fixture);
    let content = noise(UPLOAD_CHUNK_BYTES * 2);

    write_all(&provider, &at("My Drive/exact.bin"), &content, true, false)
        .await
        .expect("exact size");
    write_all(
        &provider,
        &at("My Drive/exact-unsized.bin"),
        &content,
        false,
        false,
    )
    .await
    .expect("exact, unsized");
    for name in ["exact.bin", "exact-unsized.bin"] {
        let id = fixture.child_id("root", name).expect("stored");
        assert!(
            fixture.content_of(&id).as_deref() == Some(content.as_slice()),
            "{name}"
        );
    }
}

#[tokio::test]
async fn a_sized_write_of_the_wrong_length_fails() {
    let fixture = DriveFixture::start().await;
    let provider = provider(&fixture);
    let target = at("My Drive/short.bin");

    let mut writer = provider
        .open_write_sized(
            &target,
            WriteOptions {
                overwrite: false,
                ..Default::default()
            },
            10,
            cancel(),
        )
        .await
        .expect("open_write_sized");
    writer.write_all(b"only 4").await.expect("write");
    assert!(
        writer.shutdown().await.is_err(),
        "fewer bytes than declared"
    );
}

#[tokio::test]
async fn rename_and_move_keep_the_file() {
    let fixture = DriveFixture::start().await;
    let from = fixture.create_folder("root", "From");
    let to = fixture.create_folder("root", "To");
    let id = fixture.create_file(&from, "old.txt", b"data");
    fixture.create_file(&to, "taken.txt", b"x");
    let provider = provider(&fixture);

    provider
        .rename(
            &entry(at("My Drive/From/old.txt")),
            &at("My Drive/From/new.txt"),
            cancel(),
        )
        .await
        .expect("rename");
    assert_eq!(fixture.name_of(&id).as_deref(), Some("new.txt"));
    assert_eq!(fixture.parents_of(&id), std::slice::from_ref(&from));

    provider
        .rename(
            &entry(at("My Drive/From/new.txt")),
            &at("My Drive/To/moved.txt"),
            cancel(),
        )
        .await
        .expect("move");
    assert_eq!(fixture.parents_of(&id), [to]);
    assert_eq!(
        read_all(&provider, &at("My Drive/To/moved.txt")).await,
        b"data"
    );

    let clash = provider
        .rename(
            &entry(at("My Drive/To/moved.txt")),
            &at("My Drive/To/taken.txt"),
            cancel(),
        )
        .await;
    assert!(
        matches!(clash, Err(VfsError::AlreadyExists { .. })),
        "{clash:?}"
    );
}

#[tokio::test]
async fn removal_trashes_or_deletes_and_refuses_a_full_folder_unless_recursive() {
    let fixture = DriveFixture::start().await;
    let folder = fixture.create_folder("root", "Full");
    let inside = fixture.create_file(&folder, "in.txt", b"x");
    let loose = fixture.create_file("root", "loose.txt", b"x");
    let gone = fixture.create_file("root", "gone.txt", b"x");
    let provider = provider(&fixture);

    provider
        .remove(
            &entry(at("My Drive/loose.txt")),
            RemoveOptions {
                recursive: false,
                use_trash: true,
            },
            cancel(),
        )
        .await
        .expect("trash");
    assert!(fixture.is_trashed(&loose));
    assert_eq!(
        names(&provider, &at("My Drive")).await,
        ["Full", "gone.txt"]
    );

    provider
        .remove(
            &entry(at("My Drive/gone.txt")),
            RemoveOptions {
                recursive: false,
                use_trash: false,
            },
            cancel(),
        )
        .await
        .expect("delete");
    assert!(!fixture.exists(&gone));

    let refused = provider
        .remove(
            &entry(at("My Drive/Full")),
            RemoveOptions {
                recursive: false,
                use_trash: true,
            },
            cancel(),
        )
        .await;
    assert!(refused.is_err());
    assert!(!fixture.is_trashed(&folder));
    provider
        .remove(
            &entry(at("My Drive/Full")),
            RemoveOptions {
                recursive: true,
                use_trash: true,
            },
            cancel(),
        )
        .await
        .expect("recursive");
    assert!(fixture.is_trashed(&folder));
    assert!(
        !fixture.is_trashed(&inside),
        "Drive trashes the folder; its children follow it"
    );

    // A path that is already gone is removed.
    provider
        .remove(
            &entry(at("My Drive/loose.txt")),
            RemoveOptions {
                recursive: false,
                use_trash: true,
            },
            cancel(),
        )
        .await
        .expect("already gone");
}

#[tokio::test]
async fn md5_comes_from_the_drive_listing() {
    let fixture = DriveFixture::start().await;
    fixture.create_file("root", "a.txt", b"hello");
    let provider = provider(&fixture);

    let hash = provider
        .native_hash(&at("My Drive/a.txt"), cancel())
        .await
        .expect("native_hash")
        .expect("md5");
    assert_eq!(hash.algorithm, fm_vfs::HashAlgorithm::Md5);
    assert_eq!(
        hash.value,
        fm_vfs::decode_hex("5d41402abc4b2a76b9719d911017c592").expect("hex")
    );
    let metadata = provider
        .metadata(&entry(at("My Drive/a.txt")), cancel())
        .await
        .expect("metadata");
    assert_eq!(
        metadata.checksums.get("md5").map(String::as_str),
        Some("5d41402abc4b2a76b9719d911017c592")
    );
}

#[tokio::test]
async fn a_copy_is_committed_over_an_existing_file_only_when_allowed() {
    let fixture = DriveFixture::start().await;
    let old = fixture.create_file("root", "target.txt", b"old");
    let provider = provider(&fixture);
    let temporary = at("My Drive/.fm-copy-1");
    write_all(&provider, &temporary, b"new", true, false)
        .await
        .expect("temporary");

    let refused = provider
        .commit_copy(
            &entry(at("My Drive/source")),
            &temporary,
            &at("My Drive/target.txt"),
            CopyCommitOptions {
                overwrite: false,
                preserve_metadata: false,
            },
            cancel(),
        )
        .await;
    assert!(
        matches!(refused, Err(VfsError::AlreadyExists { .. })),
        "{refused:?}"
    );

    provider
        .commit_copy(
            &entry(at("My Drive/source")),
            &temporary,
            &at("My Drive/target.txt"),
            CopyCommitOptions {
                overwrite: true,
                preserve_metadata: false,
            },
            cancel(),
        )
        .await
        .expect("commit");
    assert_eq!(
        read_all(&provider, &at("My Drive/target.txt")).await,
        b"new"
    );
    assert!(
        fixture.is_trashed(&old),
        "the replaced file stays recoverable"
    );

    let leftover = write_all(&provider, &at("My Drive/.fm-copy-2"), b"x", true, false).await;
    leftover.expect("second temporary");
    provider
        .discard_copy(&at("My Drive/.fm-copy-2"), cancel())
        .await
        .expect("discard");
    provider
        .discard_copy(&at("My Drive/.fm-copy-never-made"), cancel())
        .await
        .expect("discarding what never existed succeeds");
}

#[tokio::test]
async fn throttling_is_retried_and_every_api_call_carries_the_token() {
    let fixture = DriveFixture::start().await;
    fixture.create_file("root", "a.txt", b"x");
    fixture.queue_throttle(429);
    fixture.queue_throttle(503);
    let provider = provider(&fixture);

    assert_eq!(names(&provider, &at("My Drive")).await, ["a.txt"]);
    let requests = fixture.requests();
    let drive_calls = requests
        .iter()
        .filter(|request| request.path == "/drive/v3/drives")
        .count();
    assert_eq!(
        drive_calls, 3,
        "two throttled attempts were repeated: {requests:?}"
    );
    assert!(
        requests.iter().all(|request| request.bearer),
        "{requests:?}"
    );
}

#[tokio::test]
async fn an_unknown_connection_and_a_foreign_location_are_rejected() {
    let fixture = DriveFixture::start().await;
    let provider = provider(&fixture);

    let other =
        Location::parse("gdrive://22222222-2222-4222-8222-222222222222/").expect("location");
    let unknown = provider
        .list(&other, ListOptions::default(), cancel())
        .await;
    assert!(
        matches!(unknown, Err(VfsError::NotFound { .. })),
        "{unknown:?}"
    );

    let local = Location::parse("file:///tmp").expect("location");
    assert!(provider.validate_location(&local).is_err());
    assert!(provider.validate_location(&root()).is_ok());
}

#[tokio::test]
async fn a_cancelled_call_does_nothing() {
    let fixture = DriveFixture::start().await;
    let provider = provider(&fixture);
    let token = CancellationToken::new();
    token.cancel();

    let result = provider.list(&root(), ListOptions::default(), token).await;
    assert!(matches!(result, Err(VfsError::Cancelled)), "{result:?}");
    assert!(fixture.requests().is_empty());
}

/// Task 0500: a thumbnail's cache key needs the file's content hash.
#[tokio::test]
async fn identity_reports_the_content_hash_which_changes_with_the_content() {
    let fixture = DriveFixture::start().await;
    let provider = provider(&fixture);
    let location = at("My Drive/photo.jpg");
    write_all(&provider, &location, b"first", true, false)
        .await
        .expect("write");
    let file = entry(location.clone());

    let before = provider.identity(&file, cancel()).await.expect("identity");
    write_all(&provider, &location, b"other", true, true)
        .await
        .expect("overwrite");
    let after = provider.identity(&file, cancel()).await.expect("identity");

    assert_eq!(before.size, Some(5));
    assert!(before.revision.is_some());
    assert_ne!(before.revision, after.revision);
}
