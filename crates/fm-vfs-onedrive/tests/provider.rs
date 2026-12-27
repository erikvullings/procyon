//! Contract tests for [`fm_vfs_onedrive::OneDriveFileSystemProvider`], run
//! against the in-process Microsoft Graph fixture in
//! [`fm_vfs_onedrive::fixture`] (task 0110's acceptance criteria: "Tests
//! mock or safely fixture provider API behavior" - no real Microsoft call is
//! ever made).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fm_domain::{EntryId, Location, ProviderId};
use fm_vfs::{
    ChangeTracking, CopyCommitOptions, FileSystemProvider, ListOptions, ProviderCapabilities,
    ProviderChange, ProviderChangeStream, RemoveOptions, VfsError, WriteOptions,
};
use fm_vfs_onedrive::fixture::GraphFixture;
use fm_vfs_onedrive::{
    GraphConfig, OneDriveAccessToken, OneDriveConnectionResolver, OneDriveFileSystemProvider,
    RetryPolicy, SIMPLE_UPLOAD_THRESHOLD, UPLOAD_FRAGMENT_SIZE,
};
use futures::StreamExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

const CONNECTION_A: &str = "11111111-1111-4111-8111-111111111111";
const CONNECTION_B: &str = "22222222-2222-4222-8222-222222222222";

/// Resolves every connection id to a fixed token, or a distinct token per
/// connection id when seeded with more than one - either way, always
/// `Ok`, never touching a real credential store.
struct FixedResolver {
    tokens: std::collections::HashMap<String, String>,
    default_token: String,
}

impl FixedResolver {
    fn single(token: &str) -> Self {
        Self {
            tokens: std::collections::HashMap::new(),
            default_token: token.to_owned(),
        }
    }

    fn per_connection(pairs: &[(&str, &str)]) -> Self {
        Self {
            tokens: pairs
                .iter()
                .map(|(id, token)| ((*id).to_owned(), (*token).to_owned()))
                .collect(),
            default_token: "unused-default-token".to_owned(),
        }
    }
}

#[async_trait]
impl OneDriveConnectionResolver for FixedResolver {
    async fn resolve(&self, connection_id: &str) -> Result<OneDriveAccessToken, VfsError> {
        let token = self
            .tokens
            .get(connection_id)
            .cloned()
            .unwrap_or_else(|| self.default_token.clone());
        Ok(OneDriveAccessToken::new(token))
    }
}

fn test_config(fixture: &GraphFixture) -> GraphConfig {
    GraphConfig::new(
        url::Url::parse(&fixture.graph_base_url()).expect("valid fixture base URL"),
        RetryPolicy::for_tests(Duration::from_millis(5)),
        Duration::from_millis(15),
    )
}

fn provider_with(
    fixture: &GraphFixture,
    resolver: Arc<dyn OneDriveConnectionResolver>,
) -> OneDriveFileSystemProvider {
    OneDriveFileSystemProvider::with_config(resolver, test_config(fixture))
}

async fn provider(fixture: &GraphFixture) -> OneDriveFileSystemProvider {
    provider_with(
        fixture,
        Arc::new(FixedResolver::single("fixture-bearer-token")),
    )
}

async fn wait_for_watch_seed(fixture: &GraphFixture, stream: &mut ProviderChangeStream) {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            tokio::select! {
                change = stream.next() => {
                    panic!("the seed must not emit a provider change: {change:?}");
                }
                () = tokio::time::sleep(Duration::from_millis(1)) => {}
            }
            if fixture
                .requests()
                .await
                .iter()
                .any(|request| request.path.contains("/delta?cursor="))
            {
                return;
            }
        }
    })
    .await
    .expect("the watch must complete its seed request and begin polling");
}

fn root(connection_id: &str) -> Location {
    Location::parse(&format!("onedrive://{connection_id}/")).expect("valid onedrive root")
}

fn entry(location: Location) -> fm_vfs::EntryRef {
    fm_vfs::EntryRef {
        id: EntryId::new(),
        location,
    }
}

fn cancel() -> CancellationToken {
    CancellationToken::new()
}

#[tokio::test]
async fn provider_id_capabilities_and_change_tracking_are_reported_honestly() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;

    assert_eq!(provider.id(), ProviderId::new("onedrive"));
    let capabilities = provider.capabilities();
    assert!(capabilities.contains(ProviderCapabilities::LIST));
    assert!(capabilities.contains(ProviderCapabilities::READ));
    assert!(capabilities.contains(ProviderCapabilities::WRITE));
    assert!(capabilities.contains(ProviderCapabilities::CREATE_DIRECTORY));
    assert!(capabilities.contains(ProviderCapabilities::RENAME));
    assert!(capabilities.contains(ProviderCapabilities::MOVE));
    assert!(capabilities.contains(ProviderCapabilities::TRASH));
    assert!(capabilities.contains(ProviderCapabilities::WATCH));
    assert!(capabilities.contains(ProviderCapabilities::RANDOM_ACCESS));
    assert!(capabilities.contains(ProviderCapabilities::NATIVE_PREVIEW));
    // Never over-advertise: no true permanent delete, no native
    // server-side copy in this slice, no POSIX-style permissions/checksum.
    assert!(!capabilities.contains(ProviderCapabilities::DELETE));
    assert!(!capabilities.contains(ProviderCapabilities::SERVER_SIDE_COPY));
    assert!(!capabilities.contains(ProviderCapabilities::SET_PERMISSIONS));
    assert!(!capabilities.contains(ProviderCapabilities::CHECKSUM));

    assert_eq!(provider.change_tracking(), ChangeTracking::DeltaApi);
}

#[tokio::test]
async fn transfer_capabilities_use_the_exact_endpoint_format_and_distinguish_connections() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;

    let a = provider.transfer_capabilities(&root(CONNECTION_A)).unwrap();
    let b = provider.transfer_capabilities(&root(CONNECTION_B)).unwrap();

    assert_eq!(a.endpoint.as_str(), format!("onedrive:{CONNECTION_A}"));
    assert_eq!(b.endpoint.as_str(), format!("onedrive:{CONNECTION_B}"));
    assert!(!a.shares_endpoint_with(&b));
    assert!(a.sized_upload, "resumable upload is genuinely implemented");
    assert!(
        a.resumable_download,
        "ranged download is genuinely implemented"
    );
    assert!(a.random_read);
    assert!(
        a.server_side_copy,
        "Graph's async copy inside one connection"
    );
    assert!(a.server_side_move, "rename/move is a real same-drive PATCH");
    assert!(!a.random_write);
}

#[tokio::test]
async fn lists_a_single_page_of_children() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Documents").await;
    fixture.create_file("", "report.pdf", b"hello world").await;
    let provider = provider(&fixture).await;

    let page = provider
        .list(&root(CONNECTION_A), ListOptions::default(), cancel())
        .await
        .expect("list must succeed");

    assert_eq!(page.entries.len(), 2);
    assert!(!page.has_more);
    assert!(page.continuation_token.is_none());
    let names: Vec<_> = page
        .entries
        .iter()
        .map(|entry| entry.name.clone())
        .collect();
    assert!(names.contains(&"Documents".to_owned()));
    assert!(names.contains(&"report.pdf".to_owned()));
    let file = page
        .entries
        .iter()
        .find(|entry| entry.name == "report.pdf")
        .unwrap();
    assert_eq!(file.size, Some(11));
    assert_eq!(file.kind, fm_domain::EntryKind::File);
    let folder = page
        .entries
        .iter()
        .find(|entry| entry.name == "Documents")
        .unwrap();
    assert_eq!(folder.kind, fm_domain::EntryKind::Directory);
    assert_eq!(folder.size, None);
}

#[tokio::test]
async fn lists_nested_folders() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Documents").await;
    fixture.create_file("Documents", "notes.txt", b"abc").await;
    let provider = provider(&fixture).await;

    let documents = root(CONNECTION_A).join("Documents").unwrap();
    let page = provider
        .list(&documents, ListOptions::default(), cancel())
        .await
        .unwrap();

    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].name, "notes.txt");
    assert_eq!(
        page.entries[0].location.uri,
        format!("onedrive://{CONNECTION_A}/Documents/notes.txt")
    );
}

/// Task 0110: "first request honors page_size; continuation_token must be
/// the full opaque `@odata.nextLink`, called verbatim." Also exercises
/// "multi-page ... ordering with interleaved unsorted items, not only one
/// sorted page" by deliberately ordering children non-alphabetically.
#[tokio::test]
async fn pages_through_multiple_unsorted_interleaved_pages_by_following_the_opaque_next_link_verbatim()
 {
    let fixture = GraphFixture::start().await;
    for name in ["zeta", "alpha", "mu", "beta", "omega"] {
        fixture.create_file("", name, name.as_bytes()).await;
    }
    // Deliberately not alphabetical - a provider that silently re-sorts
    // would fail the ordering assertions below.
    fixture
        .set_children_order("", vec!["zeta", "alpha", "mu", "beta", "omega"])
        .await;
    let provider = provider(&fixture).await;

    let first = provider
        .list(
            &root(CONNECTION_A),
            ListOptions {
                page_size: 2,
                continuation_token: None,
            },
            cancel(),
        )
        .await
        .expect("first page must succeed");
    assert_eq!(names_of(&first.entries), vec!["zeta", "alpha"]);
    assert!(first.has_more);
    let token_after_first = first
        .continuation_token
        .clone()
        .expect("a next link must be present");
    assert!(
        token_after_first.contains("cursor_2"),
        "the fixture's opaque token: {token_after_first}"
    );

    let second = provider
        .list(
            &root(CONNECTION_A),
            ListOptions {
                page_size: 2,
                continuation_token: first.continuation_token,
            },
            cancel(),
        )
        .await
        .expect("second page must succeed");
    assert_eq!(names_of(&second.entries), vec!["mu", "beta"]);
    assert!(second.has_more);

    let third = provider
        .list(
            &root(CONNECTION_A),
            ListOptions {
                page_size: 2,
                continuation_token: second.continuation_token,
            },
            cancel(),
        )
        .await
        .expect("third page must succeed");
    assert_eq!(names_of(&third.entries), vec!["omega"]);
    assert!(!third.has_more);
    assert!(third.continuation_token.is_none());

    // The first request's $top must reflect the requested page_size.
    let requests = fixture.requests().await;
    let first_list_request = requests
        .iter()
        .find(|request| {
            request.path.contains("/children")
                && request.path.contains("$top=2")
                && !request.path.contains("skiptoken")
        })
        .expect("the first page request must carry $top=2");
    assert!(first_list_request.path.contains("$top=2"));
}

fn names_of(entries: &[fm_domain::EntrySummary]) -> Vec<String> {
    entries.iter().map(|entry| entry.name.clone()).collect()
}

#[tokio::test]
async fn rejects_a_continuation_token_that_is_not_same_origin_with_the_configured_graph_endpoint() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;

    let error = provider
        .list(
            &root(CONNECTION_A),
            ListOptions {
                page_size: 10,
                continuation_token: Some(
                    "http://evil.example.test/v1.0/me/drive/root/children".to_owned(),
                ),
            },
            cancel(),
        )
        .await
        .expect_err("a foreign continuation link must be rejected");
    assert!(matches!(error, VfsError::Io { .. }));
}

#[tokio::test]
async fn inspect_and_file_size_read_a_single_item_directly() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "report.pdf", b"hello world").await;
    let provider = provider(&fixture).await;

    let file_location = root(CONNECTION_A).join("report.pdf").unwrap();
    let summary = provider
        .inspect(&entry(file_location.clone()), cancel())
        .await
        .unwrap();
    assert_eq!(summary.name, "report.pdf");
    assert_eq!(summary.size, Some(11));

    let size = provider
        .file_size(&entry(file_location), cancel())
        .await
        .unwrap();
    assert_eq!(size, 11);
}

/// Task 0516: Graph's recursive folder size answers a disk-usage scan with one request.
#[tokio::test]
async fn folder_size_is_read_from_the_folder_item_itself() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "photos").await;
    fixture.create_folder("photos", "2026").await;
    fixture.create_file("photos", "a.jpg", b"12345").await;
    fixture
        .create_file("photos/2026", "b.jpg", b"1234567")
        .await;
    fixture
        .create_file("", "elsewhere.txt", b"not counted")
        .await;
    let provider = provider(&fixture).await;
    fixture.clear_requests().await;

    let size = provider
        .folder_size(&root(CONNECTION_A).join("photos").unwrap(), cancel())
        .await
        .unwrap();
    assert_eq!(size, Some(12));
    assert_eq!(
        fixture.requests().await.len(),
        1,
        "one Graph request, no listing"
    );

    // A file has no folder size to give.
    let file = provider
        .folder_size(&root(CONNECTION_A).join("elsewhere.txt").unwrap(), cancel())
        .await
        .unwrap();
    assert_eq!(file, None);
}

#[tokio::test]
async fn inspect_reports_not_found_for_a_missing_item() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;

    let missing = root(CONNECTION_A).join("missing.txt").unwrap();
    let error = provider
        .inspect(&entry(missing), cancel())
        .await
        .expect_err("must fail");
    assert!(matches!(error, VfsError::NotFound { .. }));
}

#[tokio::test]
async fn file_size_on_a_directory_reports_is_a_directory() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Documents").await;
    let provider = provider(&fixture).await;

    let documents = root(CONNECTION_A).join("Documents").unwrap();
    let error = provider
        .file_size(&entry(documents), cancel())
        .await
        .expect_err("must fail");
    assert!(matches!(error, VfsError::IsADirectory { .. }));
}

#[tokio::test]
async fn create_directory_succeeds_and_reports_already_exists_on_conflict() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;

    let created = provider
        .create_directory(&root(CONNECTION_A), "Documents", cancel())
        .await
        .unwrap();
    assert_eq!(
        created.location.uri,
        format!("onedrive://{CONNECTION_A}/Documents")
    );
    assert!(fixture.exists("Documents").await);

    let error = provider
        .create_directory(&root(CONNECTION_A), "Documents", cancel())
        .await
        .expect_err("a duplicate name must be rejected");
    assert!(matches!(error, VfsError::AlreadyExists { .. }));
}

#[tokio::test]
async fn rename_changes_the_name_within_the_same_directory() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "old.txt", b"content").await;
    let provider = provider(&fixture).await;

    let source = entry(root(CONNECTION_A).join("old.txt").unwrap());
    let destination = root(CONNECTION_A).join("new.txt").unwrap();
    let renamed = provider
        .rename(&source, &destination, cancel())
        .await
        .unwrap();

    assert_eq!(
        renamed.location.uri,
        format!("onedrive://{CONNECTION_A}/new.txt")
    );
    assert!(!fixture.exists("old.txt").await);
    assert_eq!(
        fixture.file_content("new.txt").await,
        Some(b"content".to_vec())
    );
}

#[tokio::test]
async fn rename_moves_across_directories_using_the_destination_parents_real_graph_id() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Source").await;
    fixture.create_folder("", "Target").await;
    fixture
        .create_file("Source", "report.pdf", b"content")
        .await;
    let provider = provider(&fixture).await;

    let source = entry(
        root(CONNECTION_A)
            .join("Source")
            .unwrap()
            .join("report.pdf")
            .unwrap(),
    );
    let destination = root(CONNECTION_A)
        .join("Target")
        .unwrap()
        .join("report.pdf")
        .unwrap();
    let moved = provider
        .rename(&source, &destination, cancel())
        .await
        .unwrap();

    assert_eq!(
        moved.location.uri,
        format!("onedrive://{CONNECTION_A}/Target/report.pdf")
    );
    assert!(!fixture.exists("Source/report.pdf").await);
    assert_eq!(
        fixture.file_content("Target/report.pdf").await,
        Some(b"content".to_vec())
    );

    // The PATCH body must reference the destination parent's real Graph
    // item id, not a bare name or path (task 0110).
    let requests = fixture.requests().await;
    let patch = requests
        .iter()
        .find(|request| request.method == "PATCH")
        .expect("a PATCH request must have been sent");
    let body: serde_json::Value = serde_json::from_slice(&patch.body).unwrap();
    assert_eq!(body["name"], serde_json::json!("report.pdf"));
    assert!(
        body["parentReference"]["id"]
            .as_str()
            .unwrap()
            .starts_with("01FIXTUREITEM")
    );
}

#[tokio::test]
async fn rename_across_two_different_connections_is_rejected() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "report.pdf", b"content").await;
    let provider = provider(&fixture).await;

    let source = entry(root(CONNECTION_A).join("report.pdf").unwrap());
    let destination = root(CONNECTION_B).join("report.pdf").unwrap();
    let error = provider
        .rename(&source, &destination, cancel())
        .await
        .expect_err("must fail");
    assert!(matches!(error, VfsError::InvalidLocation { .. }));
}

#[tokio::test]
async fn remove_without_trash_is_honestly_unsupported() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "report.pdf", b"content").await;
    let provider = provider(&fixture).await;

    let error = provider
        .remove(
            &entry(root(CONNECTION_A).join("report.pdf").unwrap()),
            RemoveOptions {
                recursive: false,
                use_trash: false,
            },
            cancel(),
        )
        .await
        .expect_err("permanent delete is not available");
    assert!(matches!(
        error,
        VfsError::UnsupportedCapability { capability } if capability == ProviderCapabilities::DELETE
    ));
    // Nothing was actually deleted.
    assert!(fixture.exists("report.pdf").await);
}

#[tokio::test]
async fn remove_with_trash_recycles_the_item_and_is_idempotent() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "report.pdf", b"content").await;
    let provider = provider(&fixture).await;

    let target = entry(root(CONNECTION_A).join("report.pdf").unwrap());
    provider
        .remove(
            &target,
            RemoveOptions {
                recursive: false,
                use_trash: true,
            },
            cancel(),
        )
        .await
        .expect("recycle-bin delete must succeed");
    assert!(!fixture.exists("report.pdf").await);

    // Removing an already-removed item is not an error (idempotent).
    provider
        .remove(
            &target,
            RemoveOptions {
                recursive: false,
                use_trash: true,
            },
            cancel(),
        )
        .await
        .expect("removing an already-removed item must succeed");
}

#[tokio::test]
async fn same_filesystem_is_true_only_for_the_same_connection() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;

    let source = entry(root(CONNECTION_A).join("a.txt").unwrap());
    assert!(
        provider
            .same_filesystem(&source, &root(CONNECTION_A), cancel())
            .await
            .unwrap()
    );
    assert!(
        !provider
            .same_filesystem(&source, &root(CONNECTION_B), cancel())
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn open_read_downloads_full_content_without_ever_sending_the_bearer_to_the_transfer_host() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "report.pdf", b"hello world").await;
    let provider = provider(&fixture).await;

    let mut reader = provider
        .open_read(
            &entry(root(CONNECTION_A).join("report.pdf").unwrap()),
            cancel(),
        )
        .await
        .expect("open_read must succeed");
    let mut buffer = Vec::new();
    reader
        .read_to_end(&mut buffer)
        .await
        .expect("read must succeed");
    assert_eq!(buffer, b"hello world");

    // The metadata request (Graph host) is authenticated; the transfer
    // host download request must **never** carry a bearer token at all
    // (task 0110's explicit, must-assert requirement).
    let transfer_requests = fixture.transfer_requests().await;
    let download = transfer_requests
        .iter()
        .find(|request| request.path.starts_with("/download/"))
        .expect("a download request must have been captured");
    assert!(
        !download.has_authorization_header(),
        "headers were: {:?}",
        download.headers
    );

    let graph_requests = fixture.requests().await;
    assert!(
        graph_requests
            .iter()
            .all(fm_vfs_onedrive::fixture::CapturedRequest::has_authorization_header)
    );
}

#[tokio::test]
async fn read_range_requests_a_byte_range_and_accepts_a_partial_response() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "report.pdf", b"0123456789").await;
    let provider = provider(&fixture).await;

    let mut reader = provider
        .read_range(
            &entry(root(CONNECTION_A).join("report.pdf").unwrap()),
            2,
            Some(3),
            cancel(),
        )
        .await
        .expect("read_range must succeed");
    let mut buffer = Vec::new();
    reader
        .read_to_end(&mut buffer)
        .await
        .expect("read must succeed");
    assert_eq!(buffer, b"234");

    let transfer_requests = fixture.transfer_requests().await;
    let download = transfer_requests
        .iter()
        .rev()
        .find(|request| request.path.starts_with("/download/"))
        .expect("a download request must have been captured");
    assert_eq!(download.headers.get("range"), Some(&"bytes=2-4".to_owned()));
    assert!(!download.has_authorization_header());
}

#[tokio::test]
async fn open_read_on_the_root_is_rejected_as_a_directory() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;

    let result = provider
        .open_read(&entry(root(CONNECTION_A)), cancel())
        .await;
    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("reading the root as a file must fail"),
    };
    assert!(matches!(error, VfsError::IsADirectory { .. }));
}

async fn write_all_and_shutdown(
    provider: &OneDriveFileSystemProvider,
    location: &Location,
    contents: &[u8],
    cancellation: CancellationToken,
) -> std::io::Result<()> {
    let mut writer = provider
        .open_write(location, WriteOptions::default(), cancellation)
        .await
        .expect("open_write must succeed");
    writer.write_all(contents).await?;
    writer.shutdown().await
}

#[tokio::test]
async fn open_write_uploads_a_small_payload_of_unknown_size() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let destination = root(CONNECTION_A).join("small.txt").unwrap();

    write_all_and_shutdown(&provider, &destination, b"hello onedrive", cancel())
        .await
        .expect("a small unknown-size upload must succeed");

    assert_eq!(
        fixture.file_content("small.txt").await,
        Some(b"hello onedrive".to_vec())
    );
    // A small write must go through the plain `/content` endpoint, never a
    // session, and must carry the bearer (it targets the Graph host).
    let requests = fixture.requests().await;
    let content_put = requests
        .iter()
        .find(|request| request.method == "PUT" && request.path.contains("/content"))
        .expect("a simple PUT must have been sent");
    assert!(content_put.has_authorization_header());
    assert!(
        !requests
            .iter()
            .any(|request| request.path.contains("createUploadSession"))
    );
}

#[tokio::test]
async fn open_write_refuses_a_payload_larger_than_the_unknown_size_bound_without_publishing_anything()
 {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let destination = root(CONNECTION_A).join("too-big.bin").unwrap();
    let payload = vec![0x42_u8; (SIMPLE_UPLOAD_THRESHOLD + 1) as usize];

    let result = write_all_and_shutdown(&provider, &destination, &payload, cancel()).await;

    assert!(
        result.is_err(),
        "an unknown-size write over the bound must fail, not silently truncate or succeed"
    );
    assert!(!fixture.exists("too-big.bin").await);
}

#[tokio::test]
async fn open_write_sized_below_the_threshold_uses_a_single_simple_upload() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let destination = root(CONNECTION_A).join("sized-small.txt").unwrap();
    let payload = b"a small, size-known payload";

    let mut writer = provider
        .open_write_sized(
            &destination,
            WriteOptions::default(),
            payload.len() as u64,
            cancel(),
        )
        .await
        .unwrap();
    writer.write_all(payload).await.unwrap();
    writer.shutdown().await.expect("shutdown must succeed");

    assert_eq!(
        fixture.file_content("sized-small.txt").await,
        Some(payload.to_vec())
    );
    let requests = fixture.requests().await;
    assert!(
        !requests
            .iter()
            .any(|request| request.path.contains("createUploadSession"))
    );
}

#[tokio::test]
async fn open_write_sized_above_the_threshold_drives_a_real_sequential_chunked_upload_session() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let destination = root(CONNECTION_A).join("large.bin").unwrap();

    let total_size = UPLOAD_FRAGMENT_SIZE * 2 + 12_345;
    let payload: Vec<u8> = (0..total_size).map(|index| (index % 251) as u8).collect();

    let mut writer = provider
        .open_write_sized(&destination, WriteOptions::default(), total_size, cancel())
        .await
        .unwrap();
    writer.write_all(&payload).await.unwrap();
    writer.shutdown().await.expect("shutdown must succeed");

    assert_eq!(fixture.file_content("large.bin").await, Some(payload));

    // One authenticated `createUploadSession`, then exactly 3 sequential,
    // bearer-free chunk PUTs (two full 320-KiB-multiple fragments, one
    // final short one) to the transfer host.
    let requests = fixture.requests().await;
    let session_creates: Vec<_> = requests
        .iter()
        .filter(|r| r.path.contains("createUploadSession"))
        .collect();
    assert_eq!(session_creates.len(), 1);
    assert!(session_creates[0].has_authorization_header());

    let transfer_requests = fixture.transfer_requests().await;
    let chunk_puts: Vec<_> = transfer_requests
        .iter()
        .filter(|request| request.method == "PUT" && request.path.starts_with("/upload-sessions/"))
        .collect();
    assert_eq!(
        chunk_puts.len(),
        3,
        "expected 2 full fragments + 1 short final fragment"
    );
    for chunk in &chunk_puts {
        assert!(
            !chunk.has_authorization_header(),
            "chunk PUTs must never carry the bearer token"
        );
        let content_range = chunk
            .headers
            .get("content-range")
            .expect("Content-Range must be present");
        assert!(
            content_range.ends_with(&format!("/{total_size}")),
            "declared total must be stable: {content_range}"
        );
    }
    let first_range = chunk_puts[0].headers.get("content-range").unwrap();
    assert_eq!(
        *first_range,
        format!("bytes 0-{}/{total_size}", UPLOAD_FRAGMENT_SIZE - 1)
    );
    let second_range = chunk_puts[1].headers.get("content-range").unwrap();
    assert_eq!(
        *second_range,
        format!(
            "bytes {}-{}/{total_size}",
            UPLOAD_FRAGMENT_SIZE,
            UPLOAD_FRAGMENT_SIZE * 2 - 1
        )
    );
    let third_range = chunk_puts[2].headers.get("content-range").unwrap();
    assert_eq!(
        *third_range,
        format!(
            "bytes {}-{}/{total_size}",
            UPLOAD_FRAGMENT_SIZE * 2,
            total_size - 1
        )
    );
}

#[tokio::test]
async fn open_write_sized_rejects_a_short_write_and_publishes_nothing() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let destination = root(CONNECTION_A).join("short.txt").unwrap();

    let mut writer = provider
        .open_write_sized(&destination, WriteOptions::default(), 1000, cancel())
        .await
        .unwrap();
    writer.write_all(b"only ten!!").await.unwrap();
    let result = writer.shutdown().await;

    assert!(
        result.is_err(),
        "shutdown must surface the size-contract violation, not a success-shaped failure"
    );
    assert!(!fixture.exists("short.txt").await);
}

#[tokio::test]
async fn open_write_sized_rejects_an_oversized_write_and_publishes_nothing() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let destination = root(CONNECTION_A).join("oversized.txt").unwrap();

    let mut writer = provider
        .open_write_sized(&destination, WriteOptions::default(), 4, cancel())
        .await
        .unwrap();
    let write_result = writer.write_all(b"way too many bytes").await;
    let final_result = match write_result {
        Ok(()) => writer.shutdown().await,
        Err(error) => Err(error),
    };

    assert!(
        final_result.is_err(),
        "writing past the declared size must surface an error somewhere"
    );
    assert!(!fixture.exists("oversized.txt").await);
}

#[tokio::test]
async fn cancelling_a_chunked_upload_mid_flight_deletes_the_session_and_publishes_nothing() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let destination = root(CONNECTION_A).join("cancelled.bin").unwrap();
    let total_size = UPLOAD_FRAGMENT_SIZE * 2;
    let cancellation = cancel();

    let mut writer = provider
        .open_write_sized(
            &destination,
            WriteOptions::default(),
            total_size,
            cancellation.clone(),
        )
        .await
        .unwrap();
    // Write less than one full fragment, so the background task is
    // guaranteed to still be waiting for more bytes when we cancel.
    writer.write_all(&vec![0x11_u8; 1024]).await.unwrap();

    // Wait for the upload session to actually exist before cancelling, so
    // this genuinely exercises the DELETE cleanup path rather than racing
    // cancellation against session creation (in which case there would be
    // nothing to delete yet - also correct, but not what this test covers).
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if fixture
                .requests()
                .await
                .iter()
                .any(|request| request.path.contains("createUploadSession"))
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .expect("a createUploadSession request must happen");

    cancellation.cancel();
    let result = writer.shutdown().await;

    assert!(
        result.is_err(),
        "a cancelled upload must surface as a failed shutdown"
    );
    assert!(!fixture.exists("cancelled.bin").await);
    let transfer_requests = fixture.transfer_requests().await;
    assert!(
        transfer_requests
            .iter()
            .any(|request| request.method == "DELETE"
                && request.path.starts_with("/upload-sessions/")),
        "cancellation must best-effort DELETE the upload session; captured: {transfer_requests:?}"
    );
}

/// Regression test for a real truncation bug: `drive_chunks`' final-chunk
/// branch used to return success immediately after the last expected byte
/// was accepted, without ever checking whether the caller had written
/// *more* than the declared `expected_size`. Any trailing bytes already
/// sitting in the duplex pipe were then silently dropped - a truncated
/// upload reported as a success. The fix must detect the excess **before**
/// the final chunk is ever sent, so the file is never completed/published
/// on the server at all once the size contract is violated.
#[tokio::test]
async fn writing_more_than_the_declared_size_in_a_chunked_session_fails_and_publishes_nothing() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let destination = root(CONNECTION_A).join("oversized-session.bin").unwrap();
    // The smallest size that still forces the session (chunked) path:
    // `UPLOAD_FRAGMENT_SIZE` is smaller than `SIMPLE_UPLOAD_THRESHOLD`, so
    // this always needs at least two fragments.
    let expected_size = SIMPLE_UPLOAD_THRESHOLD + 1;

    let mut writer = provider
        .open_write_sized(
            &destination,
            WriteOptions::default(),
            expected_size,
            cancel(),
        )
        .await
        .unwrap();
    let mut payload = vec![0x37_u8; expected_size as usize];
    payload.extend_from_slice(b"unexpected-trailing-bytes-beyond-the-declared-size");
    let write_result = writer.write_all(&payload).await;
    let final_result = match write_result {
        Ok(()) => writer.shutdown().await,
        Err(error) => Err(error),
    };

    assert!(
        final_result.is_err(),
        "writing past the declared size in the chunked/session path must surface an error, not silently truncate"
    );
    assert!(
        !fixture.exists("oversized-session.bin").await,
        "no destination must ever be published when the size contract was violated"
    );

    let transfer_requests = fixture.transfer_requests().await;
    let chunk_puts = transfer_requests
        .iter()
        .filter(|request| request.method == "PUT" && request.path.starts_with("/upload-sessions/"))
        .count();
    assert_eq!(
        chunk_puts, 1,
        "only the non-final chunk may have been sent; the final chunk must never be uploaded once \
         excess data is detected, or the file would already be complete on the server despite the \
         reported error - captured: {transfer_requests:?}"
    );
    assert!(
        transfer_requests
            .iter()
            .any(|request| request.method == "DELETE"
                && request.path.starts_with("/upload-sessions/")),
        "the incomplete session must be best-effort deleted; captured: {transfer_requests:?}"
    );
}

#[tokio::test]
async fn commit_copy_publishes_a_temporary_by_renaming_it_into_place() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let temporary = root(CONNECTION_A).join(".fm-copy-test").unwrap();
    write_all_and_shutdown(&provider, &temporary, b"copied content", cancel())
        .await
        .unwrap();

    let destination = root(CONNECTION_A).join("final.txt").unwrap();
    let published = provider
        .commit_copy(
            &entry(temporary.clone()),
            &temporary,
            &destination,
            CopyCommitOptions {
                overwrite: false,
                preserve_metadata: false,
            },
            cancel(),
        )
        .await
        .expect("commit_copy must succeed");

    assert_eq!(published.location.uri, destination.uri);
    assert_eq!(
        fixture.file_content("final.txt").await,
        Some(b"copied content".to_vec())
    );
    assert!(!fixture.exists(".fm-copy-test").await);
}

#[tokio::test]
async fn commit_copy_without_overwrite_reports_already_exists_and_leaves_both_files() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    fixture.create_file("", "final.txt", b"existing").await;
    let temporary = root(CONNECTION_A).join(".fm-copy-test").unwrap();
    write_all_and_shutdown(&provider, &temporary, b"copied content", cancel())
        .await
        .unwrap();

    let destination = root(CONNECTION_A).join("final.txt").unwrap();
    let error = provider
        .commit_copy(
            &entry(temporary.clone()),
            &temporary,
            &destination,
            CopyCommitOptions {
                overwrite: false,
                preserve_metadata: false,
            },
            cancel(),
        )
        .await
        .expect_err("must refuse to overwrite");

    assert!(matches!(error, VfsError::AlreadyExists { .. }));
    assert_eq!(
        fixture.file_content("final.txt").await,
        Some(b"existing".to_vec())
    );
    assert!(fixture.exists(".fm-copy-test").await);
}

#[tokio::test]
async fn commit_copy_with_overwrite_replaces_the_existing_destination() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    fixture.create_file("", "final.txt", b"stale").await;
    let temporary = root(CONNECTION_A).join(".fm-copy-test").unwrap();
    write_all_and_shutdown(&provider, &temporary, b"fresh content", cancel())
        .await
        .unwrap();

    let destination = root(CONNECTION_A).join("final.txt").unwrap();
    provider
        .commit_copy(
            &entry(temporary.clone()),
            &temporary,
            &destination,
            CopyCommitOptions {
                overwrite: true,
                preserve_metadata: false,
            },
            cancel(),
        )
        .await
        .expect("commit_copy with overwrite must succeed");

    assert_eq!(
        fixture.file_content("final.txt").await,
        Some(b"fresh content".to_vec())
    );
    assert!(!fixture.exists(".fm-copy-test").await);
}

#[tokio::test]
async fn discard_copy_removes_a_temporary_and_is_idempotent_when_already_gone() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let temporary = root(CONNECTION_A).join(".fm-copy-test").unwrap();
    write_all_and_shutdown(&provider, &temporary, b"scratch", cancel())
        .await
        .unwrap();

    provider
        .discard_copy(&temporary, cancel())
        .await
        .expect("discard_copy must succeed");
    assert!(!fixture.exists(".fm-copy-test").await);

    provider
        .discard_copy(&temporary, cancel())
        .await
        .expect("discarding an already-gone temporary must still succeed");
}

#[tokio::test]
async fn throttling_honors_retry_after_before_succeeding() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "report.pdf", b"hello").await;
    fixture.queue_throttle(429, Some(1)).await;
    let provider = provider(&fixture).await;

    let start = std::time::Instant::now();
    let page = provider
        .list(&root(CONNECTION_A), ListOptions::default(), cancel())
        .await
        .expect("the request must eventually succeed once Retry-After has elapsed");
    let elapsed = start.elapsed();

    assert_eq!(page.entries.len(), 1);
    assert!(
        elapsed >= Duration::from_millis(900),
        "elapsed: {elapsed:?}"
    );
    assert!(elapsed < Duration::from_secs(5), "elapsed: {elapsed:?}");
}

#[tokio::test]
async fn throttling_without_retry_after_falls_back_to_bounded_backoff() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "report.pdf", b"hello").await;
    fixture.queue_throttle(503, None).await;
    fixture.queue_throttle(503, None).await;
    let provider = provider(&fixture).await;

    let start = std::time::Instant::now();
    let page = provider
        .list(&root(CONNECTION_A), ListOptions::default(), cancel())
        .await
        .expect("the request must eventually succeed after the fallback backoff");
    let elapsed = start.elapsed();

    assert_eq!(page.entries.len(), 1);
    // `test_config`'s `RetryPolicy::for_tests(5ms)` backs off 5ms then
    // 10ms - two orders of magnitude under a second, proving the short
    // configured backoff was used rather than a production-scale one.
    assert!(elapsed < Duration::from_millis(500), "elapsed: {elapsed:?}");
}

#[tokio::test]
async fn throttling_exhausting_all_retries_reports_an_honest_failure() {
    let fixture = GraphFixture::start().await;
    for _ in 0..10 {
        fixture.queue_throttle(503, None).await;
    }
    let provider = provider(&fixture).await;

    let error = provider
        .list(&root(CONNECTION_A), ListOptions::default(), cancel())
        .await
        .expect_err("must eventually give up");
    assert!(matches!(error, VfsError::Io { .. }));
}

#[tokio::test]
async fn watch_does_not_emit_on_the_seed_tick_and_reports_a_coalesced_change_afterwards() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let cancellation = cancel();
    let mut stream = provider
        .watch(&root(CONNECTION_A), cancellation.clone())
        .await
        .expect("watch must succeed");

    wait_for_watch_seed(&fixture, &mut stream).await;

    fixture.create_file("", "new.txt", b"x").await;

    let first = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .expect("a real change must eventually be observed")
        .expect("the stream must not end here");
    assert!(matches!(first, Ok(ProviderChange::Changed)));

    cancellation.cancel();
}

/// Task 0110: "Tests must cover multi-page initial/next/delta ordering with
/// interleaved unsorted items, not only one sorted page" - applied to the
/// delta feed specifically (the earlier listing test already covers
/// `/children`).
#[tokio::test]
async fn watch_follows_multiple_interleaved_delta_pages_within_one_round() {
    let fixture = GraphFixture::start().await;
    let config = test_config(&fixture).with_delta_page_size(2);
    let provider =
        OneDriveFileSystemProvider::with_config(Arc::new(FixedResolver::single("token")), config);
    let cancellation = cancel();
    let mut stream = provider
        .watch(&root(CONNECTION_A), cancellation.clone())
        .await
        .expect("watch must succeed");

    wait_for_watch_seed(&fixture, &mut stream).await;

    // Five changes, deliberately interleaved across two different
    // folders (not one flat, alphabetically-sortable sequence), forced
    // into 3 pages by the `delta_page_size: 2` override above.
    fixture.create_folder("", "alpha").await;
    fixture.create_folder("", "zulu").await;
    fixture.create_file("zulu", "one.txt", b"1").await;
    fixture.create_file("alpha", "two.txt", b"2").await;
    fixture.create_file("zulu", "three.txt", b"3").await;

    let changed = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .expect("a coalesced change must be observed")
        .expect("the stream must not end here");
    assert!(matches!(changed, Ok(ProviderChange::Changed)));

    let requests = fixture.requests().await;
    let delta_requests: Vec<_> = requests
        .iter()
        .filter(|request| request.path.contains("/delta"))
        .collect();
    // The seed (`token=latest`) plus at least 3 pages (5 items at 2 per
    // page) proves the multi-page path was genuinely exercised, not just
    // a single lucky page.
    assert!(
        delta_requests.len() >= 4,
        "expected a seed + >=3 pages, got {}",
        delta_requests.len()
    );

    cancellation.cancel();
}

/// Task 0110 review: the opaque delta-link contract requires `$top` to be
/// established once, on the initial `token=latest` seed request, and every
/// subsequent `@odata.nextLink`/`@odata.deltaLink` to be followed exactly
/// as returned - never re-appended, reconstructed, or duplicated.
#[tokio::test]
async fn watch_puts_top_on_the_seed_request_and_never_appends_or_duplicates_it_afterwards() {
    let fixture = GraphFixture::start().await;
    let config = test_config(&fixture).with_delta_page_size(2);
    let provider =
        OneDriveFileSystemProvider::with_config(Arc::new(FixedResolver::single("token")), config);
    let cancellation = cancel();
    let mut stream = provider
        .watch(&root(CONNECTION_A), cancellation.clone())
        .await
        .expect("watch must succeed");

    wait_for_watch_seed(&fixture, &mut stream).await;

    // Five changes, forced into multiple pages by `delta_page_size: 2`, so
    // both the opening `@odata.nextLink` pagination *and* the final
    // `@odata.deltaLink` handed back for the *next* round are exercised.
    fixture.create_folder("", "alpha").await;
    fixture.create_folder("", "zulu").await;
    fixture.create_file("zulu", "one.txt", b"1").await;
    fixture.create_file("alpha", "two.txt", b"2").await;
    fixture.create_file("zulu", "three.txt", b"3").await;

    let first_round = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .expect("a coalesced change must be observed")
        .expect("the stream must not end here");
    assert!(matches!(first_round, Ok(ProviderChange::Changed)));

    // Force a *second* round with more changes than fit on one page so the
    // deltaLink handed back at the end of the first round is itself
    // exercised as a followed-verbatim starting point, not just the seed.
    fixture.create_file("alpha", "four.txt", b"4").await;
    fixture.create_file("zulu", "five.txt", b"5").await;
    fixture.create_file("alpha", "six.txt", b"6").await;
    let second_round = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .expect("a second coalesced change must be observed")
        .expect("the stream must not end here");
    assert!(matches!(second_round, Ok(ProviderChange::Changed)));

    let requests = fixture.requests().await;
    let seed_requests: Vec<_> = requests
        .iter()
        .filter(|request| request.path.contains("token=latest"))
        .collect();
    assert_eq!(
        seed_requests.len(),
        1,
        "exactly one seed request: {requests:#?}"
    );
    assert_eq!(
        top_occurrences(&seed_requests[0].path),
        1,
        "the seed request must carry exactly one $top: {}",
        seed_requests[0].path
    );
    assert!(
        seed_requests[0].path.contains("$top=2"),
        "the seed request must carry the configured page size: {}",
        seed_requests[0].path
    );

    let poll_requests: Vec<_> = requests
        .iter()
        .filter(|request| request.path.contains("/delta?cursor="))
        .collect();
    assert!(
        poll_requests.len() >= 5,
        "expected multiple pages across two rounds, got {}: {requests:#?}",
        poll_requests.len()
    );
    for request in &poll_requests {
        assert_eq!(
            top_occurrences(&request.path),
            1,
            "no duplicate or appended $top on a followed opaque link: {}",
            request.path
        );
        assert!(
            request.path.contains("$top=2"),
            "the page size must still flow through unchanged: {}",
            request.path
        );
    }

    cancellation.cancel();
}

fn top_occurrences(path: &str) -> usize {
    path.matches("$top=").count()
}

#[tokio::test]
async fn watch_treats_410_as_reset_required_and_recovers_with_a_fresh_seed() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let cancellation = cancel();
    let stream = provider
        .watch(&root(CONNECTION_A), cancellation.clone())
        .await
        .expect("watch must succeed");

    // Drive the stream from an independent background task: a `.next()`
    // call wrapped in a short test-side timeout would otherwise only
    // advance the underlying poll loop while actively awaited, starving it
    // (and racing it against `fixture.create_file` below) the moment this
    // test does anything else (like inspecting `fixture.requests()`).
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let driver = tokio::spawn(async move {
        let mut stream = stream;
        while let Some(item) = stream.next().await {
            if tx.send(item).is_err() {
                break;
            }
        }
    });

    // Race-free: forces the very first real (cursor-bearing) poll after
    // seeding to receive `410 Gone`, regardless of the opaque cursor's
    // actual text.
    fixture.expire_next_delta_poll().await;

    let reset = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("a reset must eventually be observed")
        .expect("the driver task must not have ended here");
    assert!(matches!(reset, Ok(ProviderChange::ResetRequired)));

    // The watch must keep going afterwards (a fresh reseed), not end. Wait
    // for the reseed's `token=latest` request to actually happen before
    // creating the file, so the reseed's baseline snapshot cannot possibly
    // already include it - otherwise no further change would ever be
    // observed for it. The background driver task above keeps the stream
    // progressing independently while this loop only observes it.
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let seed_requests = fixture
                .requests()
                .await
                .iter()
                .filter(|request| request.path.contains("token=latest"))
                .count();
            if seed_requests >= 2 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .expect("a reseed request must happen after the reset");

    fixture.create_file("", "after-reset.txt", b"x").await;
    let changed = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("a change after recovery must eventually be observed")
        .expect("the driver task must not have ended here");
    assert!(matches!(changed, Ok(ProviderChange::Changed)));

    cancellation.cancel();
    let _ = driver.await;
    cancellation.cancel();
}

#[tokio::test]
async fn watch_stops_polling_once_cancelled() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let cancellation = cancel();
    let mut stream = provider
        .watch(&root(CONNECTION_A), cancellation.clone())
        .await
        .expect("watch must succeed");

    // Prime one poll so the stream is definitely past the seed tick.
    let _ = tokio::time::timeout(Duration::from_millis(60), stream.next()).await;
    cancellation.cancel();

    let ended = tokio::time::timeout(Duration::from_secs(1), stream.next()).await;
    assert!(
        matches!(ended, Ok(None)),
        "a cancelled watch stream must end, not keep polling"
    );

    let count_at_cancel = fixture.requests().await.len();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let count_after_wait = fixture.requests().await.len();
    assert_eq!(
        count_at_cancel, count_after_wait,
        "no further requests must be made after cancellation"
    );
}

/// Task 0110 review: a permanent authorization failure (the resolver never
/// hands back a usable token, e.g. a revoked grant) must surface promptly
/// as an `Err` from the watch stream rather than being silently retried
/// forever with only a backoff sleep and no observable signal.
#[tokio::test]
async fn watch_surfaces_a_permanent_credential_failure_instead_of_retrying_silently_forever() {
    struct AlwaysFailingResolver;

    #[async_trait]
    impl OneDriveConnectionResolver for AlwaysFailingResolver {
        async fn resolve(&self, _connection_id: &str) -> Result<OneDriveAccessToken, VfsError> {
            Err(VfsError::CredentialRequired)
        }
    }

    let fixture = GraphFixture::start().await;
    let provider = OneDriveFileSystemProvider::with_config(
        Arc::new(AlwaysFailingResolver),
        test_config(&fixture),
    );
    let cancellation = cancel();
    let mut stream = provider
        .watch(&root(CONNECTION_A), cancellation.clone())
        .await
        .expect("watch must succeed");

    let first = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .expect(
            "a permanent credential failure must surface promptly, not be silently retried forever",
        )
        .expect("the stream must not end here");
    assert!(
        matches!(first, Err(VfsError::CredentialRequired)),
        "expected a surfaced CredentialRequired, got {first:?}"
    );

    // The resolver fails before any network call, so nothing was ever sent.
    assert!(fixture.requests().await.is_empty());

    cancellation.cancel();
}

/// A permanent failure encountered *mid-poll* (after a working cursor was
/// already established) must also surface as an `Err`, and the stream must
/// stay alive afterwards - a later, real change can still be observed once
/// whatever caused the permanent failure is resolved.
#[tokio::test]
async fn watch_surfaces_a_permanent_permission_error_mid_poll_without_ending_the_stream() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let cancellation = cancel();
    let mut stream = provider
        .watch(&root(CONNECTION_A), cancellation.clone())
        .await
        .expect("watch must succeed");

    // Wait until the seed is done and polling has begun, however loaded the machine is.
    wait_for_watch_seed(&fixture, &mut stream).await;

    // Simulate a revoked grant/conditional-access rejection on the very
    // next poll.
    fixture.queue_throttle(403, None).await;

    let permanent = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .expect("a permanent permission failure must surface promptly")
        .expect("the stream must not end here");
    assert!(
        matches!(permanent, Err(VfsError::PermissionDenied { .. })),
        "expected a surfaced PermissionDenied, got {permanent:?}"
    );

    // The watch must still be alive: a later, real change is still
    // observable once polling succeeds again.
    fixture
        .create_file("", "after-permission-error.txt", b"x")
        .await;
    let changed = tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .expect("a change after recovery must eventually be observed")
        .expect("the stream must not end here");
    assert!(matches!(changed, Ok(ProviderChange::Changed)));

    cancellation.cancel();
}

#[tokio::test]
async fn two_saved_connections_use_distinct_tokens_and_never_cross_contaminate() {
    let fixture = GraphFixture::start().await;
    let resolver = Arc::new(FixedResolver::per_connection(&[
        (CONNECTION_A, "token-for-a"),
        (CONNECTION_B, "token-for-b"),
    ]));
    let provider = provider_with(&fixture, resolver);

    provider
        .create_directory(&root(CONNECTION_A), "FromA", cancel())
        .await
        .unwrap();
    provider
        .create_directory(&root(CONNECTION_B), "FromB", cancel())
        .await
        .unwrap();

    assert!(fixture.exists("FromA").await);
    assert!(fixture.exists("FromB").await);
    assert_ne!(
        provider
            .transfer_capabilities(&root(CONNECTION_A))
            .unwrap()
            .endpoint,
        provider
            .transfer_capabilities(&root(CONNECTION_B))
            .unwrap()
            .endpoint,
    );
}

// ---- Provider-level reduced images (task 0424) ----

const JPEG_STUB: &[u8] = b"\xFF\xD8\xFF\xE0not-really-a-jpeg-but-bytes";

async fn fixture_with_photo() -> GraphFixture {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Pictures").await;
    fixture
        .create_file("Pictures", "beach.jpg", b"the-original-is-never-read")
        .await;
    fixture
        .set_thumbnail("Pictures/beach.jpg", JPEG_STUB, "image/jpeg", 1280, 853)
        .await;
    fixture
}

fn photo_entry() -> fm_vfs::EntryRef {
    entry(
        root(CONNECTION_A)
            .join("Pictures")
            .expect("valid folder name")
            .join("beach.jpg")
            .expect("valid file name"),
    )
}

#[tokio::test]
async fn read_preview_returns_the_graph_thumbnail_without_reading_the_original_or_leaking_the_bearer()
 {
    let fixture = fixture_with_photo().await;
    let provider = provider(&fixture).await;

    let preview = provider
        .read_preview(&photo_entry(), fm_vfs::PreviewRequest::new(1280), cancel())
        .await
        .expect("preview must succeed")
        .expect("the item has a thumbnail");

    assert_eq!(preview.bytes, JPEG_STUB);
    assert_eq!(preview.content_type, "image/jpeg");
    assert_eq!((preview.width, preview.height), (Some(1280), Some(853)));

    let graph = fixture.requests().await;
    assert!(
        graph
            .iter()
            .any(|request| request.path.contains("/thumbnails?select=c1280x1280")),
        "custom size requested: {graph:?}"
    );
    let transfers = fixture.transfer_requests().await;
    assert!(
        transfers
            .iter()
            .all(|request| request.path.starts_with("/thumbnail/")),
        "the original must never be downloaded: {transfers:?}"
    );
    assert_eq!(transfers.len(), 1);
    assert!(
        !transfers[0].has_authorization_header(),
        "the pre-authenticated thumbnail URL is a bearer secret and must not get our token"
    );
}

#[tokio::test]
async fn read_preview_clamps_the_requested_edge() {
    let fixture = fixture_with_photo().await;
    let provider = provider(&fixture).await;

    provider
        .read_preview(
            &photo_entry(),
            fm_vfs::PreviewRequest::new(100_000),
            cancel(),
        )
        .await
        .unwrap();

    assert!(
        fixture
            .requests()
            .await
            .iter()
            .any(|request| request.path.contains("select=c2048x2048"))
    );
}

#[tokio::test]
async fn read_preview_reports_none_for_an_item_without_a_thumbnail() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "notes.txt", b"plain text").await;
    let provider = provider(&fixture).await;

    let preview = provider
        .read_preview(
            &entry(root(CONNECTION_A).join("notes.txt").unwrap()),
            fm_vfs::PreviewRequest::new(512),
            cancel(),
        )
        .await
        .expect("a missing thumbnail is not an error");

    assert!(preview.is_none());
    assert!(fixture.transfer_requests().await.is_empty());
}

#[tokio::test]
async fn read_preview_reports_not_found_for_a_missing_item_and_is_a_directory_for_the_root() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;

    let missing = provider
        .read_preview(
            &entry(root(CONNECTION_A).join("gone.jpg").unwrap()),
            fm_vfs::PreviewRequest::new(512),
            cancel(),
        )
        .await
        .expect_err("missing item");
    assert!(matches!(missing, VfsError::NotFound { .. }));

    let directory = provider
        .read_preview(
            &entry(root(CONNECTION_A)),
            fm_vfs::PreviewRequest::new(512),
            cancel(),
        )
        .await
        .expect_err("root is a folder");
    assert!(matches!(directory, VfsError::IsADirectory { .. }));
}

#[tokio::test]
async fn read_preview_honours_graph_throttling() {
    let fixture = fixture_with_photo().await;
    fixture.queue_throttle(429, Some(1)).await;
    let provider = provider(&fixture).await;

    let start = std::time::Instant::now();
    let preview = provider
        .read_preview(&photo_entry(), fm_vfs::PreviewRequest::new(512), cancel())
        .await
        .expect("must succeed after Retry-After")
        .expect("thumbnail present");

    assert_eq!(preview.bytes, JPEG_STUB);
    assert!(start.elapsed() >= Duration::from_millis(900));
}

#[tokio::test]
async fn read_preview_refuses_a_thumbnail_over_the_byte_bound() {
    let fixture = fixture_with_photo().await;
    let provider = provider(&fixture).await;

    let error = provider
        .read_preview(
            &photo_entry(),
            fm_vfs::PreviewRequest::new(512).with_max_bytes(8),
            cancel(),
        )
        .await
        .expect_err("a thumbnail larger than the bound must fail");

    let VfsError::Io { message } = error else {
        panic!("expected Io, got {error:?}");
    };
    assert!(message.contains("too large"), "{message}");
}

#[tokio::test]
async fn read_preview_refuses_a_response_that_is_not_an_image() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "page.jpg", b"x").await;
    fixture
        .set_thumbnail("page.jpg", b"<html></html>", "text/html", 10, 10)
        .await;
    let provider = provider(&fixture).await;

    let error = provider
        .read_preview(
            &entry(root(CONNECTION_A).join("page.jpg").unwrap()),
            fm_vfs::PreviewRequest::new(512),
            cancel(),
        )
        .await
        .expect_err("non-image content type");

    assert!(matches!(error, VfsError::Io { .. }));
}

#[tokio::test]
async fn read_preview_is_cancellable() {
    let fixture = fixture_with_photo().await;
    let provider = provider(&fixture).await;
    let token = CancellationToken::new();
    token.cancel();

    let error = provider
        .read_preview(&photo_entry(), fm_vfs::PreviewRequest::new(512), token)
        .await
        .expect_err("cancelled before any request");

    assert!(matches!(error, VfsError::Cancelled));
    assert!(fixture.requests().await.is_empty());
}

#[tokio::test]
async fn list_revisions_pairs_the_item_id_with_a_ctag_that_changes_with_the_content() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Trip").await;
    let beach = fixture.create_file("Trip", "beach.jpg", b"one").await;
    let sidecar = fixture.create_file("Trip", "beach.jpg.xmp", b"x").await;
    let provider = provider(&fixture).await;
    let folder = Location::parse(&format!("onedrive://{CONNECTION_A}/Trip")).expect("folder");

    let before = provider
        .list_revisions(&folder, cancel())
        .await
        .expect("revisions")
        .expect("onedrive has revisions");
    assert!(fixture.update_file("Trip/beach.jpg", b"two").await);
    let after = provider
        .list_revisions(&folder, cancel())
        .await
        .expect("revisions")
        .expect("onedrive has revisions");

    let find = |revisions: &[fm_vfs::EntryRevision], name: &str| {
        revisions
            .iter()
            .find(|revision| revision.name == name)
            .map(|revision| revision.revision.clone())
            .expect("entry listed")
    };
    assert!(find(&before, "beach.jpg").starts_with(&format!("{beach}:")));
    assert!(find(&before, "beach.jpg.xmp").starts_with(&format!("{sidecar}:")));
    assert_ne!(find(&before, "beach.jpg"), find(&after, "beach.jpg"));
    assert_eq!(
        find(&before, "beach.jpg.xmp"),
        find(&after, "beach.jpg.xmp")
    );
}

#[tokio::test]
async fn photo_facet_reports_date_taken_camera_and_coordinates_or_nothing() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Trip").await;
    fixture.create_file("Trip", "beach.jpg", b"one").await;
    fixture.create_file("Trip", "plain.jpg", b"two").await;
    assert!(
        fixture
            .set_photo_facet(
                "Trip/beach.jpg",
                Some("2024-07-14T09:30:00Z"),
                Some((52.37, 4.89)),
            )
            .await
    );
    let provider = provider(&fixture).await;
    let entry = |name: &str| fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location: Location::parse(&format!("onedrive://{CONNECTION_A}/Trip/{name}"))
            .expect("location"),
    };

    let facet = provider
        .photo_facet(&entry("beach.jpg"), cancel())
        .await
        .expect("facet")
        .expect("beach has a facet");
    let none = provider
        .photo_facet(&entry("plain.jpg"), cancel())
        .await
        .expect("facet");

    assert_eq!(facet.taken_at.as_deref(), Some("2024-07-14T09:30:00Z"));
    assert_eq!(facet.camera.as_deref(), Some("Canon EOS R6"));
    assert_eq!(facet.latitude, Some(52.37));
    assert_eq!(facet.longitude, Some(4.89));
    assert_eq!(none, None);
}

#[tokio::test]
async fn description_is_set_on_personal_drives_and_refused_on_business_drives() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Trip").await;
    fixture.create_file("Trip", "beach.jpg", b"one").await;
    let provider = provider(&fixture).await;
    let location =
        Location::parse(&format!("onedrive://{CONNECTION_A}/Trip/beach.jpg")).expect("location");
    let entry = fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location: location.clone(),
    };

    assert_eq!(
        provider
            .item_description_support(&location, cancel())
            .await
            .expect("support"),
        fm_vfs::ItemDescriptionSupport::Supported
    );
    assert!(
        provider
            .set_item_description(&entry, "Beach at dusk", cancel())
            .await
            .expect("set")
    );
    // An existing description is never overwritten.
    assert!(
        !provider
            .set_item_description(&entry, "Replaced", cancel())
            .await
            .expect("set again")
    );
    assert_eq!(
        fixture.description_of("Trip/beach.jpg").await.as_deref(),
        Some("Beach at dusk")
    );

    fixture.set_drive_type("business").await;
    assert_eq!(
        provider
            .item_description_support(&location, cancel())
            .await
            .expect("support"),
        fm_vfs::ItemDescriptionSupport::NotForThisAccount
    );
    let refused = provider
        .set_item_description(&entry, "Other", cancel())
        .await;
    assert!(matches!(
        refused,
        Err(VfsError::UnsupportedCapability { .. })
    ));
    assert_eq!(
        fixture.description_of("Trip/beach.jpg").await.as_deref(),
        Some("Beach at dusk")
    );
}

#[tokio::test]
async fn list_revisions_follows_every_page() {
    let fixture = GraphFixture::start().await;
    for index in 0..205 {
        fixture
            .create_file("", &format!("photo-{index}.jpg"), b"x")
            .await;
    }
    let provider = provider(&fixture).await;
    let root = Location::parse(&format!("onedrive://{CONNECTION_A}/")).expect("root");

    let revisions = provider
        .list_revisions(&root, cancel())
        .await
        .expect("revisions")
        .expect("onedrive has revisions");

    assert_eq!(revisions.len(), 205);
}

fn ids(batch: &fm_vfs::ChangeBatch, deleted: bool) -> Vec<String> {
    let mut found: Vec<String> = batch
        .items
        .iter()
        .filter(|item| item.deleted == deleted)
        .map(|item| item.id.clone())
        .collect();
    found.sort();
    found
}

#[tokio::test]
async fn changes_since_reports_a_baseline_then_only_what_changed_after_it() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Trip").await;
    fixture.create_file("Trip", "old.jpg", b"1").await;
    let provider = provider(&fixture).await;
    let root = Location::parse(&format!("onedrive://{CONNECTION_A}/")).expect("root");

    let baseline = provider
        .changes_since(&root, None, cancel())
        .await
        .expect("baseline")
        .expect("onedrive has a change feed");
    assert!(baseline.items.is_empty() && !baseline.reset);
    let fresh = fixture.create_file("Trip", "new.jpg", b"2").await;
    let changed = provider
        .changes_since(&root, Some(&baseline.token), cancel())
        .await
        .expect("changes")
        .expect("feed");

    assert_eq!(ids(&changed, false), std::slice::from_ref(&fresh));
    let item = &changed.items[0];
    assert_eq!(item.name.as_deref(), Some("new.jpg"));
    assert!(item.parent_id.is_some() && !item.is_folder);
    // The next token starts after these changes.
    let none = provider
        .changes_since(&root, Some(&changed.token), cancel())
        .await
        .expect("changes")
        .expect("feed");
    assert!(none.items.is_empty());
}

#[tokio::test]
async fn changes_since_follows_pages_and_reports_deletions_whatever_the_order() {
    let fixture = GraphFixture::start().await;
    let mut config = test_config(&fixture);
    config.delta_page_size = 2;
    let provider = OneDriveFileSystemProvider::with_config(
        Arc::new(FixedResolver::single("fixture-bearer-token")),
        config,
    );
    let root = Location::parse(&format!("onedrive://{CONNECTION_A}/")).expect("root");
    let doomed = fixture.create_file("", "doomed.jpg", b"1").await;
    let baseline = provider
        .changes_since(&root, None, cancel())
        .await
        .expect("baseline")
        .expect("feed");
    fixture.reverse_delta_feed(true).await;
    let folder = fixture.create_folder("", "Album").await;
    let mut created = vec![folder];
    for index in 0..4 {
        created.push(
            fixture
                .create_file("Album", &format!("p{index}.jpg"), b"x")
                .await,
        );
    }
    assert!(fixture.delete_item("doomed.jpg").await);

    let changed = provider
        .changes_since(&root, Some(&baseline.token), cancel())
        .await
        .expect("changes")
        .expect("feed");

    created.sort();
    assert_eq!(ids(&changed, false), created);
    assert_eq!(ids(&changed, true), [doomed]);
    // Reversed: the children arrive before their folder.
    let position = |id: &str| changed.items.iter().position(|item| item.id == id);
    let album = changed
        .items
        .iter()
        .find(|item| item.is_folder)
        .expect("album");
    let child = changed
        .items
        .iter()
        .find(|item| item.name.as_deref() == Some("p0.jpg"))
        .expect("child");
    assert!(position(&child.id) < position(&album.id));
    assert_eq!(child.parent_id.as_deref(), Some(album.id.as_str()));
}

#[tokio::test]
async fn an_expired_token_is_reported_as_a_reset_with_a_fresh_baseline() {
    let fixture = GraphFixture::start().await;
    let provider = provider(&fixture).await;
    let root = Location::parse(&format!("onedrive://{CONNECTION_A}/")).expect("root");
    let baseline = provider
        .changes_since(&root, None, cancel())
        .await
        .expect("baseline")
        .expect("feed");
    fixture.expire_next_delta_poll().await;

    let reset = provider
        .changes_since(&root, Some(&baseline.token), cancel())
        .await
        .expect("changes")
        .expect("feed");

    assert!(reset.reset && reset.items.is_empty());
    assert!(!reset.token.is_empty());
}

/// Task 0507: a copy inside one drive runs in the cloud, the monitor is polled until it is done,
/// and the bytes never pass through the client.
#[tokio::test]
async fn server_side_copy_copies_a_file_and_a_folder_through_the_graph_monitor() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Album").await;
    fixture.create_file("Album", "a.txt", b"alpha").await;
    fixture.create_file("", "single.txt", b"single").await;
    let provider = provider(&fixture).await;
    fixture.clear_requests().await;

    let file = provider
        .server_side_copy(
            &entry(root(CONNECTION_A).join("single.txt").unwrap()),
            &root(CONNECTION_A).join(".procyon-copy-1").unwrap(),
            cancel(),
        )
        .await
        .unwrap();
    assert!(file);
    assert_eq!(
        fixture.file_content(".procyon-copy-1").await,
        Some(b"single".to_vec())
    );
    let folder = provider
        .server_side_copy(
            &entry(root(CONNECTION_A).join("Album").unwrap()),
            &root(CONNECTION_A).join(".procyon-copy-2").unwrap(),
            cancel(),
        )
        .await
        .unwrap();
    assert!(folder);
    assert_eq!(
        fixture.file_content(".procyon-copy-2/a.txt").await,
        Some(b"alpha".to_vec())
    );
    // Nothing was downloaded: only the Graph host and the monitor were asked.
    assert!(
        fixture
            .transfer_requests()
            .await
            .iter()
            .all(|request| request.path.starts_with("/monitor/")),
        "no content moved through the client"
    );
    // The monitor URL is pre-authorised: no bearer token is sent to it.
    assert!(
        fixture
            .transfer_requests()
            .await
            .iter()
            .all(|request| !request.has_authorization_header())
    );
}

/// Task 0507: the monitor's `percentageComplete` is reported as copied bytes.
#[tokio::test]
async fn server_side_copy_reports_the_monitors_progress() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "single.txt", b"0123456789").await;
    let provider = provider(&fixture).await;
    let control = std::sync::Arc::new(fm_vfs::CopyControl::default());

    let copied = provider
        .server_side_copy_controlled(
            &entry(root(CONNECTION_A).join("single.txt").unwrap()),
            &root(CONNECTION_A).join(".procyon-copy-1").unwrap(),
            cancel(),
            control.clone(),
        )
        .await
        .unwrap();

    assert!(copied);
    assert_eq!(control.take_new_bytes(), 10);
}

/// Task 0507: a copy Graph reports as failed leaves nothing behind and asks for the streaming
/// fallback.
#[tokio::test]
async fn a_failed_server_side_copy_falls_back_and_removes_what_it_left() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "single.txt", b"single").await;
    fixture.fail_next_copy().await;
    let provider = provider(&fixture).await;

    let copied = provider
        .server_side_copy(
            &entry(root(CONNECTION_A).join("single.txt").unwrap()),
            &root(CONNECTION_A).join(".procyon-copy-1").unwrap(),
            cancel(),
        )
        .await
        .unwrap();
    assert!(!copied, "the caller streams instead");
    assert!(!fixture.exists(".procyon-copy-1").await);
}

/// Task 0507: a cancelled copy stops polling.
#[tokio::test]
async fn a_cancelled_server_side_copy_stops() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "single.txt", b"single").await;
    let provider = provider(&fixture).await;
    let token = cancel();
    token.cancel();
    let error = provider
        .server_side_copy(
            &entry(root(CONNECTION_A).join("single.txt").unwrap()),
            &root(CONNECTION_A).join(".procyon-copy-1").unwrap(),
            token,
        )
        .await
        .unwrap_err();
    assert!(matches!(error, fm_vfs::VfsError::Cancelled));
}

#[tokio::test]
async fn a_copied_file_keeps_its_modification_time_to_the_second() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "photo.jpg", b"one").await;
    let provider = provider(&fixture).await;
    let location =
        Location::parse(&format!("onedrive://{CONNECTION_A}/photo.jpg")).expect("location");
    let entry = fm_vfs::EntryRef {
        id: fm_domain::EntryId::new(),
        location: location.clone(),
    };
    provider
        .set_modified_time(&entry, 1_700_000_123, cancel())
        .await
        .expect("sets the date");
    let summary = provider.inspect(&entry, cancel()).await.expect("inspects");
    assert_eq!(
        summary.modified_at.map(|time| time.timestamp()),
        Some(1_700_000_123)
    );
}

#[tokio::test]
async fn a_name_search_returns_items_at_any_depth_with_their_own_locations() {
    let fixture = GraphFixture::start().await;
    fixture.create_folder("", "Documents").await;
    fixture.create_folder("Documents", "Reports").await;
    fixture.create_file("", "report.pdf", b"a").await;
    fixture
        .create_file("Documents/Reports", "Q1 report.txt", b"b")
        .await;
    fixture.create_file("Documents", "notes.txt", b"c").await;
    let provider = provider(&fixture).await;

    let page = provider
        .search_names(
            &root(CONNECTION_A),
            "report",
            ListOptions {
                page_size: 2,
                continuation_token: None,
            },
            cancel(),
        )
        .await
        .expect("search must succeed")
        .expect("OneDrive searches by name");
    // The first of two pages.
    assert_eq!(page.entries.len(), 2);
    assert!(page.has_more);
    let second = provider
        .search_names(
            &root(CONNECTION_A),
            "report",
            ListOptions {
                page_size: 2,
                continuation_token: page.continuation_token.clone(),
            },
            cancel(),
        )
        .await
        .expect("second page")
        .expect("OneDrive searches by name");
    let mut uris: Vec<String> = page
        .entries
        .iter()
        .chain(second.entries.iter())
        .map(|entry| entry.location.uri.clone())
        .collect();
    uris.sort();
    assert_eq!(
        uris,
        [
            format!("onedrive://{CONNECTION_A}/Documents/Reports"),
            format!("onedrive://{CONNECTION_A}/Documents/Reports/Q1%20report.txt"),
            format!("onedrive://{CONNECTION_A}/report.pdf"),
        ]
    );

    let inside = provider
        .search_names(
            &root(CONNECTION_A).join("Documents").unwrap(),
            "o'",
            ListOptions::default(),
            cancel(),
        )
        .await
        .expect("a quote in the query is escaped")
        .expect("OneDrive searches by name");
    assert!(inside.entries.is_empty());
}

/// Task 0507: the version history lists the current version first, an earlier one reads back its
/// own bytes (through the redirect, without the bearer token) and a restore brings it back.
#[tokio::test]
async fn versions_are_listed_read_and_restored() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "report.txt", b"first").await;
    fixture.update_file("report.txt", b"second").await;
    fixture.update_file("report.txt", b"third").await;
    let provider = provider(&fixture).await;
    let file = root(CONNECTION_A).join("report.txt").unwrap();

    let versions = provider
        .list_versions(&file, cancel())
        .await
        .unwrap()
        .expect("OneDrive keeps a history");
    let ids: Vec<_> = versions.iter().map(|version| version.id.as_str()).collect();
    assert_eq!(ids, ["3.0", "2.0", "1.0"]);
    assert!(versions[0].current && !versions[1].current);
    assert_eq!(
        versions
            .iter()
            .map(|version| version.size)
            .collect::<Vec<_>>(),
        [5, 6, 5]
    );
    assert_eq!(versions[0].modified_by.as_deref(), Some("Fixture User"));

    fixture.clear_requests().await;
    let mut stream = provider
        .open_version(&file, "1.0", cancel())
        .await
        .unwrap()
        .expect("a version opens");
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, b"first");
    assert!(
        fixture
            .transfer_requests()
            .await
            .iter()
            .all(|request| !request.has_authorization_header()),
        "the redirect target is fetched without the bearer token"
    );

    assert!(
        provider
            .restore_version(&file, "1.0", cancel())
            .await
            .unwrap()
    );
    assert_eq!(
        fixture.file_content("report.txt").await,
        Some(b"first".to_vec())
    );
    // What the restore replaced stays in the history.
    let after = provider
        .list_versions(&file, cancel())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.len(), 4);

    let missing = provider.restore_version(&file, "9.0", cancel()).await;
    assert!(matches!(missing, Err(VfsError::NotFound { .. })));
}

/// Task 0507: a share link carries the type, scope and expiry asked for and comes back as the
/// item's `webUrl`; a tenant that forbids anonymous links reports a permission error.
#[tokio::test]
async fn share_links_carry_the_requested_type_scope_and_expiry() {
    use fm_vfs::{ShareLinkKind, ShareLinkRequest, ShareLinkScope};

    let fixture = GraphFixture::start().await;
    fixture.create_file("", "report.txt", b"x").await;
    let provider = provider(&fixture).await;
    let file = root(CONNECTION_A).join("report.txt").unwrap();
    let expires = chrono::DateTime::parse_from_rfc3339("2027-01-02T03:04:05Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    fixture.clear_requests().await;

    let url = provider
        .create_share_link(
            &file,
            &ShareLinkRequest {
                kind: ShareLinkKind::Edit,
                scope: ShareLinkScope::Organization,
                expires: Some(expires),
            },
            cancel(),
        )
        .await
        .unwrap()
        .expect("OneDrive has share links");
    assert!(
        url.starts_with("https://1drv.fixture.test/organization/edit/"),
        "{url}"
    );
    let sent = fixture
        .requests()
        .await
        .into_iter()
        .find(|request| request.path.ends_with("/createLink"))
        .expect("a createLink request");
    let body: serde_json::Value = serde_json::from_slice(&sent.body).unwrap();
    assert_eq!(body["type"], "edit");
    assert_eq!(body["scope"], "organization");
    assert_eq!(body["expirationDateTime"], "2027-01-02T03:04:05+00:00");

    fixture.forbid_anonymous_links().await;
    let refused = provider
        .create_share_link(
            &file,
            &ShareLinkRequest {
                kind: ShareLinkKind::View,
                scope: ShareLinkScope::Anonymous,
                expires: None,
            },
            cancel(),
        )
        .await;
    assert!(
        matches!(refused, Err(VfsError::PermissionDenied { .. })),
        "{refused:?}"
    );
}

/// A resolver that roots the connection at another drive, or at a folder inside it (task 0507).
struct ScopedResolver(fm_vfs_onedrive::OneDriveDriveScope);

#[async_trait::async_trait]
impl OneDriveConnectionResolver for ScopedResolver {
    async fn resolve(&self, _connection_id: &str) -> Result<OneDriveAccessToken, VfsError> {
        Ok(OneDriveAccessToken::new("test-token"))
    }

    async fn drive_scope(
        &self,
        _connection_id: &str,
    ) -> Result<fm_vfs_onedrive::OneDriveDriveScope, VfsError> {
        Ok(self.0.clone())
    }
}

/// Task 0507: a connection rooted at a SharePoint library addresses `drives/{id}/...`; one rooted
/// at a shared folder addresses `drives/{id}/items/{item}` and keeps nested paths below it. The
/// default drive keeps `me/drive`.
#[tokio::test]
async fn a_scoped_connection_addresses_its_own_drive_and_folder() {
    let fixture = GraphFixture::start().await;
    let shared_id = fixture.create_folder("", "shared").await;
    fixture.create_folder("shared", "inner").await;
    fixture
        .create_file("shared/inner", "deep.txt", b"deep")
        .await;
    fixture.create_file("", "top.txt", b"top").await;

    let library = |scope: fm_vfs_onedrive::OneDriveDriveScope| {
        provider_with(&fixture, Arc::new(ScopedResolver(scope)))
    };
    let names = |page: fm_vfs::DirectoryPage| {
        page.entries
            .into_iter()
            .map(|entry| entry.name)
            .collect::<Vec<_>>()
    };

    // A document library: the whole tree, addressed under drives/{id}.
    let provider = library(fm_vfs_onedrive::OneDriveDriveScope {
        drive_id: Some("b!lib".to_owned()),
        item_id: None,
    });
    fixture.clear_requests().await;
    let listing = provider
        .list(&root(CONNECTION_A), ListOptions::default(), cancel())
        .await
        .unwrap();
    assert!(names(listing).contains(&"top.txt".to_owned()));
    let paths: Vec<_> = fixture
        .requests()
        .await
        .into_iter()
        .map(|r| r.path)
        .collect();
    assert!(
        paths.iter().any(
            |path| path.contains("/drives/b!lib/root") || path.contains("/drives/b%21lib/root")
        ),
        "{paths:?}"
    );
    assert!(
        !paths.iter().any(|path| path.contains("/me/drive")),
        "{paths:?}"
    );

    // A shared folder: its children are the root, nested paths stay below it.
    let provider = library(fm_vfs_onedrive::OneDriveDriveScope {
        drive_id: Some("remote".to_owned()),
        item_id: Some(shared_id),
    });
    let listing = provider
        .list(&root(CONNECTION_A), ListOptions::default(), cancel())
        .await
        .unwrap();
    assert_eq!(names(listing), vec!["inner".to_owned()]);
    let inner = root(CONNECTION_A).join("inner").unwrap();
    let listing = provider
        .list(&inner, ListOptions::default(), cancel())
        .await
        .unwrap();
    assert_eq!(names(listing), vec!["deep.txt".to_owned()]);
}

/// Task 0500: a thumbnail's cache key needs the item's content tag.
#[tokio::test]
async fn identity_reports_the_content_tag_which_changes_with_the_content() {
    let fixture = GraphFixture::start().await;
    fixture.create_file("", "photo.jpg", b"first").await;
    let provider = provider(&fixture).await;
    let file = entry(root(CONNECTION_A).join("photo.jpg").unwrap());

    let before = provider.identity(&file, cancel()).await.unwrap();
    assert!(fixture.update_file("photo.jpg", b"other").await);
    let after = provider.identity(&file, cancel()).await.unwrap();

    assert_eq!(before.size, Some(5));
    assert!(before.revision.is_some());
    assert_ne!(before.revision, after.revision);
}
