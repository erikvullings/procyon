//! Contract tests for [`fm_vfs_dropbox::DropboxFileSystemProvider`] against the in-process
//! Dropbox fixture (task 0509): no real Dropbox call is ever made.

use std::sync::Arc;

use async_trait::async_trait;
use fm_domain::{EntryKind, Location};
use fm_vfs::{
    CopyCommitOptions, EntryRef, FileSystemProvider, ListOptions, RemoveOptions, VfsError,
    WriteOptions,
};
use fm_vfs_dropbox::fixture::DropboxFixture;
use fm_vfs_dropbox::{
    DropboxAccessToken, DropboxConfig, DropboxConnectionResolver, DropboxFileSystemProvider,
    UPLOAD_CHUNK_BYTES,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

const CONNECTION: &str = "33333333-3333-4333-8333-333333333333";

struct FixedResolver;

#[async_trait]
impl DropboxConnectionResolver for FixedResolver {
    async fn resolve(&self, connection_id: &str) -> Result<DropboxAccessToken, VfsError> {
        if connection_id == CONNECTION {
            Ok(DropboxAccessToken::new("test-token"))
        } else {
            Err(VfsError::NotFound {
                location: connection_id.to_owned(),
            })
        }
    }
}

fn provider(fixture: &DropboxFixture) -> DropboxFileSystemProvider {
    DropboxFileSystemProvider::with_config(
        Arc::new(FixedResolver),
        DropboxConfig::for_tests(fixture.base_url()),
    )
}

fn root() -> Location {
    Location::parse(&format!("dropbox://{CONNECTION}/")).expect("root location")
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

async fn names(provider: &DropboxFileSystemProvider, location: &Location) -> Vec<String> {
    let mut all = Vec::new();
    let mut token = None;
    loop {
        let page = provider
            .list(
                location,
                ListOptions {
                    page_size: 100,
                    continuation_token: token.take(),
                },
                cancel(),
            )
            .await
            .expect("list");
        all.extend(page.entries.into_iter().map(|entry| entry.name));
        if !page.has_more {
            break;
        }
        token = page.continuation_token;
    }
    all.sort();
    all
}

async fn read_all(provider: &DropboxFileSystemProvider, location: &Location) -> Vec<u8> {
    let mut stream = provider
        .open_read(&entry(location.clone()), cancel())
        .await
        .expect("open_read");
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.expect("read");
    bytes
}

async fn write_all(
    provider: &DropboxFileSystemProvider,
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
async fn a_folder_lists_files_folders_sizes_and_times() {
    let fixture = DropboxFixture::start().await;
    fixture.create_file("/Docs/a.txt", b"12345");
    fixture.create_folder("/Docs/Sub");
    let provider = provider(&fixture);

    let page = provider
        .list(&at("Docs"), ListOptions::default(), cancel())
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
    assert_eq!(names(&provider, &root()).await, ["Docs"]);
}

#[tokio::test]
async fn listing_pages_through_the_cursor() {
    let fixture = DropboxFixture::start().await;
    for index in 0..5 {
        fixture.create_file(&format!("/many/file-{index}.txt"), b"x");
    }
    fixture.set_page_limit(2);
    let provider = provider(&fixture);

    assert_eq!(names(&provider, &at("many")).await.len(), 5);
    let first = provider
        .list(&at("many"), ListOptions::default(), cancel())
        .await
        .expect("first page");
    assert!(first.has_more && first.continuation_token.is_some());
}

#[tokio::test]
async fn a_missing_folder_is_not_found_and_a_file_is_not_a_directory() {
    let fixture = DropboxFixture::start().await;
    fixture.create_file("/a.txt", b"x");
    let provider = provider(&fixture);

    let missing = provider
        .list(&at("nope"), ListOptions::default(), cancel())
        .await;
    assert!(
        matches!(missing, Err(VfsError::NotFound { .. })),
        "{missing:?}"
    );
    let not_dir = provider
        .list(&at("a.txt"), ListOptions::default(), cancel())
        .await;
    assert!(
        matches!(not_dir, Err(VfsError::NotADirectory { .. })),
        "{not_dir:?}"
    );
}

#[tokio::test]
async fn files_are_read_whole_and_by_range_with_unicode_names() {
    let fixture = DropboxFixture::start().await;
    fixture.create_file("/digits.txt", b"0123456789");
    fixture.create_file("/日本/café 😀.txt", b"unicode");
    let provider = provider(&fixture);

    assert_eq!(read_all(&provider, &at("digits.txt")).await, b"0123456789");
    assert_eq!(
        read_all(&provider, &at("日本/café 😀.txt")).await,
        b"unicode"
    );

    let target = entry(at("digits.txt"));
    for (offset, length, expected) in [
        (3, Some(4), &b"3456"[..]),
        (8, None, b"89"),
        (99, None, b""),
    ] {
        let mut stream = provider
            .read_range(&target, offset, length, cancel())
            .await
            .expect("read_range");
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).await.expect("read");
        assert_eq!(bytes, expected, "offset {offset}");
    }
    assert_eq!(
        provider.file_size(&target, cancel()).await.expect("size"),
        10
    );
}

#[tokio::test]
async fn a_directory_is_created_once() {
    let fixture = DropboxFixture::start().await;
    let provider = provider(&fixture);

    provider
        .create_directory(&root(), "Fresh", cancel())
        .await
        .expect("create_directory");
    assert!(fixture.exists("/Fresh"));
    let again = provider.create_directory(&root(), "Fresh", cancel()).await;
    assert!(
        matches!(again, Err(VfsError::AlreadyExists { .. })),
        "{again:?}"
    );
}

#[tokio::test]
async fn small_uploads_create_replace_and_refuse() {
    let fixture = DropboxFixture::start().await;
    let provider = provider(&fixture);
    let target = at("new.bin");

    write_all(&provider, &target, b"first", false, false)
        .await
        .expect("create");
    assert_eq!(
        fixture.content_of("/new.bin").as_deref(),
        Some(&b"first"[..])
    );
    let refused = write_all(&provider, &target, b"second", true, false).await;
    assert!(
        matches!(refused, Err(VfsError::AlreadyExists { .. })),
        "{refused:?}"
    );
    write_all(&provider, &target, b"second", true, true)
        .await
        .expect("replace");
    assert_eq!(
        fixture.content_of("/new.bin").as_deref(),
        Some(&b"second"[..])
    );
    write_all(&provider, &at("empty"), b"", true, false)
        .await
        .expect("empty");
    assert_eq!(fixture.content_of("/empty").as_deref(), Some(&b""[..]));
}

#[tokio::test]
async fn large_uploads_use_an_upload_session_whether_or_not_the_size_is_known() {
    let fixture = DropboxFixture::start().await;
    let provider = provider(&fixture);
    let content = noise(UPLOAD_CHUNK_BYTES * 2 + 4321);
    let exact = noise(UPLOAD_CHUNK_BYTES * 2);

    write_all(&provider, &at("sized.bin"), &content, true, false)
        .await
        .expect("sized");
    write_all(&provider, &at("unsized.bin"), &content, false, false)
        .await
        .expect("unsized");
    write_all(&provider, &at("exact.bin"), &exact, true, false)
        .await
        .expect("exact");
    write_all(&provider, &at("exact-unsized.bin"), &exact, false, false)
        .await
        .expect("exact, unsized");
    for name in ["sized.bin", "unsized.bin"] {
        assert!(
            fixture.content_of(&format!("/{name}")).as_deref() == Some(content.as_slice()),
            "{name}"
        );
    }
    for name in ["exact.bin", "exact-unsized.bin"] {
        assert!(
            fixture.content_of(&format!("/{name}")).as_deref() == Some(exact.as_slice()),
            "{name}"
        );
    }
    let endpoints: Vec<String> = fixture.requests().into_iter().map(|r| r.endpoint).collect();
    let starts = endpoints
        .iter()
        .filter(|e| *e == "files/upload_session/start")
        .count();
    let finishes = endpoints
        .iter()
        .filter(|e| *e == "files/upload_session/finish")
        .count();
    assert_eq!((starts, finishes), (4, 4), "{endpoints:?}");
}

#[tokio::test]
async fn a_sized_write_of_the_wrong_length_fails() {
    let fixture = DropboxFixture::start().await;
    let provider = provider(&fixture);

    let mut writer = provider
        .open_write_sized(
            &at("short.bin"),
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
async fn rename_and_move_carry_a_folder_tree() {
    let fixture = DropboxFixture::start().await;
    fixture.create_file("/From/old.txt", b"data");
    fixture.create_file("/Tree/inner/leaf.txt", b"leaf");
    fixture.create_file("/To/taken.txt", b"x");
    let provider = provider(&fixture);

    provider
        .rename(&entry(at("From/old.txt")), &at("To/moved.txt"), cancel())
        .await
        .expect("move");
    assert!(!fixture.exists("/From/old.txt"));
    assert_eq!(read_all(&provider, &at("To/moved.txt")).await, b"data");

    provider
        .rename(&entry(at("Tree")), &at("Moved"), cancel())
        .await
        .expect("move folder");
    assert_eq!(
        fixture.content_of("/Moved/inner/leaf.txt").as_deref(),
        Some(&b"leaf"[..])
    );
    assert!(!fixture.exists("/Tree"));

    let clash = provider
        .rename(&entry(at("To/moved.txt")), &at("To/taken.txt"), cancel())
        .await;
    assert!(
        matches!(clash, Err(VfsError::AlreadyExists { .. })),
        "{clash:?}"
    );
}

#[tokio::test]
async fn removal_keeps_the_item_recoverable_and_refuses_a_full_folder_unless_recursive() {
    let fixture = DropboxFixture::start().await;
    fixture.create_file("/Full/in.txt", b"x");
    fixture.create_file("/loose.txt", b"x");
    let provider = provider(&fixture);

    provider
        .remove(
            &entry(at("loose.txt")),
            RemoveOptions {
                recursive: false,
                use_trash: true,
            },
            cancel(),
        )
        .await
        .expect("remove");
    assert!(fixture.was_deleted("/loose.txt"));

    let permanent = provider
        .remove(
            &entry(at("Full")),
            RemoveOptions {
                recursive: true,
                use_trash: false,
            },
            cancel(),
        )
        .await;
    assert!(
        matches!(permanent, Err(VfsError::UnsupportedCapability { .. })),
        "{permanent:?}"
    );
    let refused = provider
        .remove(
            &entry(at("Full")),
            RemoveOptions {
                recursive: false,
                use_trash: true,
            },
            cancel(),
        )
        .await;
    assert!(refused.is_err());
    assert!(fixture.exists("/Full/in.txt"));

    provider
        .remove(
            &entry(at("Full")),
            RemoveOptions {
                recursive: true,
                use_trash: true,
            },
            cancel(),
        )
        .await
        .expect("recursive");
    assert!(!fixture.exists("/Full"));
    provider
        .remove(
            &entry(at("Full")),
            RemoveOptions {
                recursive: true,
                use_trash: true,
            },
            cancel(),
        )
        .await
        .expect("already gone");
}

#[tokio::test]
async fn a_server_side_copy_and_commit_replace_the_destination_only_when_allowed() {
    let fixture = DropboxFixture::start().await;
    fixture.create_file("/source.txt", b"payload");
    fixture.create_file("/target.txt", b"old");
    let provider = provider(&fixture);
    let source = entry(at("source.txt"));
    let temporary = at(".fm-copy-1");

    assert!(
        provider
            .server_side_copy(&source, &temporary, cancel())
            .await
            .expect("copy")
    );
    let refused = provider
        .commit_copy(
            &source,
            &temporary,
            &at("target.txt"),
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
            &source,
            &temporary,
            &at("target.txt"),
            CopyCommitOptions {
                overwrite: true,
                preserve_metadata: false,
            },
            cancel(),
        )
        .await
        .expect("commit");
    assert_eq!(
        fixture.content_of("/target.txt").as_deref(),
        Some(&b"payload"[..])
    );
    assert_eq!(
        fixture.content_of("/source.txt").as_deref(),
        Some(&b"payload"[..])
    );
    assert!(!fixture.exists("/.fm-copy-1"));

    provider
        .discard_copy(&at(".fm-copy-never-made"), cancel())
        .await
        .expect("discarding what never existed succeeds");
}

#[tokio::test]
async fn throttling_is_retried_and_every_call_carries_the_token() {
    let fixture = DropboxFixture::start().await;
    fixture.create_file("/a.txt", b"x");
    fixture.queue_throttle(429);
    fixture.queue_throttle(503);
    let provider = provider(&fixture);

    assert_eq!(names(&provider, &root()).await, ["a.txt"]);
    let requests = fixture.requests();
    assert_eq!(requests.len(), 3, "{requests:?}");
    assert!(
        requests.iter().all(|request| request.bearer),
        "{requests:?}"
    );
}

#[tokio::test]
async fn an_unknown_connection_and_a_foreign_location_are_rejected() {
    let fixture = DropboxFixture::start().await;
    let provider = provider(&fixture);

    let other =
        Location::parse("dropbox://44444444-4444-4444-8444-444444444444/").expect("location");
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
    let fixture = DropboxFixture::start().await;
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
    let fixture = DropboxFixture::start().await;
    let provider = provider(&fixture);
    let location = at("photo.jpg");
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
