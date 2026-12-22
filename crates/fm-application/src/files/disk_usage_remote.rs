//! Disk usage of a folder on a remote provider, by walking its listings (task 0516).
//!
//! The local scanner reads `lstat` data in parallel and counts allocated blocks; a remote
//! provider only offers listings. This walk sums the listed file sizes, under a listing budget so
//! a huge bucket cannot run for hours: directories that would exceed it are reported unread
//! rather than silently counted as empty. Remote bytes have no allocation figure, so physical
//! bytes equal logical bytes.
//!
//! Owns no locks.

use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};

use fm_domain::{EntryKind, Location};
use fm_events::{BackendEventPayload, EventAudience, EventBus};
use fm_transport_dto::{
    DiskUsageNodeDto, DiskUsageNodeKindDto, DiskUsageUnreadableEntryDto,
    DiskUsageUnreadableReasonDto, ScanDiskUsageRequestDto, ScanDiskUsageResponseDto,
};
use fm_vfs::{FileSystemProvider, ListOptions, VfsError};
use tokio_util::sync::CancellationToken;

use crate::ApplicationError;
use crate::files::disk_usage::{aggregate_excess_children, event_tree, fit_child_totals};

/// Directory listings the tests give a remote scan (the `remoteScanListingBudget` setting's default).
#[cfg(test)]
pub(crate) const DEFAULT_LISTING_BUDGET: usize = 20_000;
/// Nesting kept in the response; deeper folders are summed and collapsed.
const RESPONSE_DEPTH: u32 = 5;
/// Nesting walked at all.
const SCAN_DEPTH: u32 = 12;
const PAGE_SIZE: usize = 1_000;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(500);
/// Unreadable entries listed individually; the count stays exact.
const MAX_UNREADABLE_DETAILS: usize = 500;

struct Walk {
    provider: Arc<dyn FileSystemProvider>,
    cancellation: CancellationToken,
    listings_left: usize,
    scanned_entries: u64,
    bytes_so_far: u64,
    unreadable: u64,
    unreadable_details: Vec<DiskUsageUnreadableEntryDto>,
    events: EventBus,
    audience: EventAudience,
    scan_id: uuid::Uuid,
    root: Location,
    last_progress: Instant,
}

impl Walk {
    fn skip(&mut self, location: &Location, reason: DiskUsageUnreadableReasonDto) {
        self.unreadable += 1;
        if self.unreadable_details.len() < MAX_UNREADABLE_DETAILS {
            self.unreadable_details.push(DiskUsageUnreadableEntryDto {
                location: location.clone().into(),
                reason,
            });
        }
    }

    /// The provider's own total for a folder (task 0516, e.g. SFTP `du`), when it has one.
    /// A failure here only means the walk goes on without the hint.
    async fn hinted_size(&self, location: &Location) -> Option<u64> {
        self.provider
            .folder_size(location, self.cancellation.clone())
            .await
            .ok()
            .flatten()
    }

    fn publish_progress(&mut self) {
        if self.last_progress.elapsed() < PROGRESS_INTERVAL {
            return;
        }
        self.last_progress = Instant::now();
        let root = DiskUsageNodeDto {
            name: location_name(&self.root),
            location: self.root.clone().into(),
            kind: DiskUsageNodeKindDto::Directory,
            logical_bytes: self.bytes_so_far,
            physical_bytes: self.bytes_so_far,
            collapsed: true,
            children: Vec::new(),
        };
        self.events.publish(
            self.audience.clone(),
            BackendEventPayload::DiskUsageProgress {
                scan_id: self.scan_id,
                tree: event_tree(&root),
                unreadable_entries: self.unreadable,
                unreadable: Vec::new(),
                scanned_entries: self.scanned_entries,
                cleanup_candidates: Vec::new(),
                is_complete: false,
            },
        );
    }
}

/// Scans a folder on any provider by listing it.
pub(crate) async fn scan_remote_tree(
    provider: Arc<dyn FileSystemProvider>,
    request: ScanDiskUsageRequestDto,
    events: EventBus,
    cancellation: CancellationToken,
    listing_budget: usize,
) -> Result<ScanDiskUsageResponseDto, ApplicationError> {
    let root: Location = request.location.clone().into();
    let audience = EventAudience::Workspace(request.workspace_id.into());
    let mut walk = Walk {
        provider,
        cancellation,
        listings_left: listing_budget,
        scanned_entries: 0,
        bytes_so_far: 0,
        unreadable: 0,
        unreadable_details: Vec::new(),
        events: events.clone(),
        audience: audience.clone(),
        scan_id: request.scan_id,
        root: root.clone(),
        last_progress: Instant::now(),
    };
    // An unlistable root is the caller's error; a folder deeper down is only skipped.
    let mut root_node = walk_directory(&mut walk, root, 0, true)
        .await?
        .ok_or(ApplicationError::Internal)?;
    if walk.cancellation.is_cancelled() {
        return Err(ApplicationError::OperationCancelled);
    }
    aggregate_excess_children(&mut root_node, &walk.cancellation)?;
    let response = ScanDiskUsageResponseDto {
        root: root_node,
        unreadable_entries: walk.unreadable,
        unreadable: walk.unreadable_details,
        scanned_entries: walk.scanned_entries,
        cleanup_candidates: Vec::new(),
    };
    events.publish(
        audience,
        BackendEventPayload::DiskUsageProgress {
            scan_id: request.scan_id,
            tree: event_tree(&response.root),
            unreadable_entries: response.unreadable_entries,
            unreadable: Vec::new(),
            scanned_entries: response.scanned_entries,
            cleanup_candidates: Vec::new(),
            is_complete: true,
        },
    );
    Ok(response)
}

fn location_name(location: &Location) -> String {
    location.name().unwrap_or_else(|_| location.uri.clone())
}

type WalkFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Option<DiskUsageNodeDto>, ApplicationError>> + Send + 'a>>;

/// Sums one folder. `Ok(None)` when it could not be listed and `is_root` is false (the walk
/// records why and carries on).
fn walk_directory<'a>(
    walk: &'a mut Walk,
    location: Location,
    depth: u32,
    is_root: bool,
) -> WalkFuture<'a> {
    Box::pin(async move {
        if walk.cancellation.is_cancelled() {
            return Err(ApplicationError::OperationCancelled);
        }
        let entries = match list_all(walk, &location).await {
            Ok(entries) => entries,
            Err(error) if is_root => return Err(error.into()),
            Err(error) => {
                walk.skip(&location, unreadable_reason(&error));
                return Ok(None);
            }
        };
        let mut children = Vec::with_capacity(entries.len());
        for entry in entries {
            walk.scanned_entries += 1;
            match entry.kind {
                EntryKind::Directory => {
                    // A folder the response collapses anyway, or one the budget cannot afford,
                    // is sized by the provider when it can answer without a walk (`du`).
                    let collapsed_anyway = depth + 1 > RESPONSE_DEPTH;
                    let unaffordable = depth + 1 >= SCAN_DEPTH || walk.listings_left == 0;
                    if (collapsed_anyway || unaffordable)
                        && let Some(bytes) = walk.hinted_size(&entry.location).await
                    {
                        walk.bytes_so_far += bytes;
                        children.push(sized_directory(entry.name, entry.location, bytes));
                        walk.publish_progress();
                        continue;
                    }
                    if unaffordable {
                        // Not listed: the folder stays in the tree with no bytes and is marked.
                        walk.skip(&entry.location, DiskUsageUnreadableReasonDto::ScanLimit);
                        children.push(unread_directory(entry.name, entry.location));
                        continue;
                    }
                    let node =
                        walk_directory(walk, entry.location.clone(), depth + 1, false).await?;
                    match node {
                        Some(node) => children.push(node),
                        None => children.push(unread_directory(entry.name, entry.location)),
                    }
                }
                EntryKind::File | EntryKind::Symlink => {
                    let bytes = if entry.kind == EntryKind::File {
                        entry.size.unwrap_or(0)
                    } else {
                        0
                    };
                    walk.bytes_so_far += bytes;
                    children.push(DiskUsageNodeDto {
                        name: entry.name,
                        location: entry.location.into(),
                        kind: if entry.kind == EntryKind::File {
                            DiskUsageNodeKindDto::File
                        } else {
                            DiskUsageNodeKindDto::Symlink
                        },
                        logical_bytes: bytes,
                        physical_bytes: bytes,
                        collapsed: false,
                        children: Vec::new(),
                    });
                }
            }
            walk.publish_progress();
        }
        children.sort_unstable_by(|left, right| left.name.cmp(&right.name));
        let total = children
            .iter()
            .map(|child| child.logical_bytes)
            .sum::<u64>();
        let collapsed = depth >= RESPONSE_DEPTH;
        if collapsed {
            children.clear();
        }
        let mut node = DiskUsageNodeDto {
            name: location_name(&location),
            location: location.into(),
            kind: DiskUsageNodeKindDto::Directory,
            logical_bytes: total,
            physical_bytes: total,
            collapsed,
            children,
        };
        fit_child_totals(&mut node);
        Ok(Some(node))
    })
}

/// A folder known only by its total: collapsed, with no children.
fn sized_directory(name: String, location: Location, bytes: u64) -> DiskUsageNodeDto {
    DiskUsageNodeDto {
        logical_bytes: bytes,
        physical_bytes: bytes,
        ..unread_directory(name, location)
    }
}

fn unread_directory(name: String, location: Location) -> DiskUsageNodeDto {
    DiskUsageNodeDto {
        name,
        location: location.into(),
        kind: DiskUsageNodeKindDto::Directory,
        logical_bytes: 0,
        physical_bytes: 0,
        collapsed: true,
        children: Vec::new(),
    }
}

fn unreadable_reason(error: &VfsError) -> DiskUsageUnreadableReasonDto {
    match error {
        VfsError::PermissionDenied { .. } => DiskUsageUnreadableReasonDto::PermissionDenied,
        VfsError::NotFound { .. } => DiskUsageUnreadableReasonDto::Disappeared,
        _ => DiskUsageUnreadableReasonDto::IoError,
    }
}

async fn list_all(
    walk: &mut Walk,
    location: &Location,
) -> Result<Vec<fm_domain::EntrySummary>, VfsError> {
    walk.listings_left = walk.listings_left.saturating_sub(1);
    let mut entries = Vec::new();
    let mut token = None;
    loop {
        let page = walk
            .provider
            .list(
                location,
                ListOptions {
                    page_size: PAGE_SIZE,
                    continuation_token: token.take(),
                },
                walk.cancellation.clone(),
            )
            .await?;
        entries.extend(page.entries);
        match page.continuation_token {
            Some(next) if page.has_more => token = Some(next),
            _ => return Ok(entries),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_vfs_local::LocalFileSystemProvider;

    fn request(root: &std::path::Path) -> ScanDiskUsageRequestDto {
        ScanDiskUsageRequestDto {
            workspace_id: uuid::Uuid::new_v4(),
            scan_id: uuid::Uuid::new_v4(),
            location: Location::from_native_path(root)
                .expect("root location")
                .into(),
            expand_root: false,
        }
    }

    fn fixture() -> tempfile::TempDir {
        let root = tempfile::tempdir().expect("root");
        std::fs::create_dir_all(root.path().join("a/b")).expect("dirs");
        std::fs::create_dir_all(root.path().join("c")).expect("dirs");
        std::fs::write(root.path().join("top.bin"), vec![0_u8; 100]).expect("file");
        std::fs::write(root.path().join("a/one.bin"), vec![0_u8; 1_000]).expect("file");
        std::fs::write(root.path().join("a/b/two.bin"), vec![0_u8; 10_000]).expect("file");
        root
    }

    async fn scan(
        root: &std::path::Path,
        budget: usize,
        cancellation: CancellationToken,
    ) -> Result<ScanDiskUsageResponseDto, ApplicationError> {
        scan_remote_tree(
            Arc::new(LocalFileSystemProvider),
            request(root),
            EventBus::new(16),
            cancellation,
            budget,
        )
        .await
    }

    /// Lists through the local provider, but answers `folder_size` for every folder.
    struct DuProvider(u64);

    #[async_trait::async_trait]
    impl FileSystemProvider for DuProvider {
        fn id(&self) -> fm_domain::ProviderId {
            fm_domain::ProviderId::new("du-test-double")
        }
        fn capabilities(&self) -> fm_vfs::ProviderCapabilities {
            fm_vfs::ProviderCapabilities::READ
        }
        async fn list(
            &self,
            location: &Location,
            options: ListOptions,
            cancellation: CancellationToken,
        ) -> Result<fm_vfs::DirectoryPage, VfsError> {
            LocalFileSystemProvider
                .list(location, options, cancellation)
                .await
        }
        async fn folder_size(
            &self,
            _location: &Location,
            _cancellation: CancellationToken,
        ) -> Result<Option<u64>, VfsError> {
            Ok(Some(self.0))
        }
        async fn metadata(
            &self,
            _: &fm_vfs::EntryRef,
            _: CancellationToken,
        ) -> Result<fm_domain::EntryMetadata, VfsError> {
            unreachable!()
        }
        async fn inspect(
            &self,
            _: &fm_vfs::EntryRef,
            _: CancellationToken,
        ) -> Result<fm_domain::EntrySummary, VfsError> {
            unreachable!()
        }
        async fn create_directory(
            &self,
            _: &Location,
            _: &str,
            _: CancellationToken,
        ) -> Result<fm_vfs::EntryRef, VfsError> {
            unreachable!()
        }
        async fn rename(
            &self,
            _: &fm_vfs::EntryRef,
            _: &Location,
            _: CancellationToken,
        ) -> Result<fm_vfs::EntryRef, VfsError> {
            unreachable!()
        }
        async fn remove(
            &self,
            _: &fm_vfs::EntryRef,
            _: fm_vfs::RemoveOptions,
            _: CancellationToken,
        ) -> Result<(), VfsError> {
            unreachable!()
        }
        async fn open_read(
            &self,
            _: &fm_vfs::EntryRef,
            _: CancellationToken,
        ) -> Result<fm_vfs::ProviderReadStream, VfsError> {
            unreachable!()
        }
        async fn open_write(
            &self,
            _: &Location,
            _: fm_vfs::WriteOptions,
            _: CancellationToken,
        ) -> Result<fm_vfs::ProviderWriteStream, VfsError> {
            unreachable!()
        }
        async fn watch(
            &self,
            _: &Location,
            _: CancellationToken,
        ) -> Result<fm_vfs::ProviderChangeStream, VfsError> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn folders_the_budget_cannot_afford_use_the_providers_own_size() {
        let root = fixture();
        let response = scan_remote_tree(
            Arc::new(DuProvider(7_777)),
            request(root.path()),
            EventBus::new(16),
            CancellationToken::new(),
            1,
        )
        .await
        .expect("scan");
        // The root is listed; `a` and `c` are sized by the provider instead of reported unread.
        assert_eq!(response.unreadable_entries, 0);
        assert_eq!(child(&response.root, "a").logical_bytes, 7_777);
        assert!(child(&response.root, "a").collapsed);
        assert_eq!(response.root.logical_bytes, 100 + 7_777 * 2);
    }

    fn child<'a>(node: &'a DiskUsageNodeDto, name: &str) -> &'a DiskUsageNodeDto {
        node.children
            .iter()
            .find(|child| child.name == name)
            .expect("child present")
    }

    #[tokio::test]
    async fn folder_totals_are_the_sum_of_the_listed_file_sizes() {
        let root = fixture();
        let response = scan(
            root.path(),
            DEFAULT_LISTING_BUDGET,
            CancellationToken::new(),
        )
        .await
        .expect("scan");

        assert_eq!(response.root.logical_bytes, 11_100);
        assert_eq!(child(&response.root, "a").logical_bytes, 11_000);
        assert_eq!(child(child(&response.root, "a"), "b").logical_bytes, 10_000);
        assert_eq!(child(&response.root, "c").logical_bytes, 0);
        assert_eq!(child(&response.root, "top.bin").logical_bytes, 100);
        assert_eq!(response.unreadable_entries, 0);
        assert_eq!(response.scanned_entries, 6);
    }

    #[tokio::test]
    async fn a_listing_budget_reports_the_rest_as_unread_instead_of_empty() {
        let root = fixture();
        // One listing: the root only.
        let response = scan(root.path(), 1, CancellationToken::new())
            .await
            .expect("scan");

        assert_eq!(
            response.root.logical_bytes, 100,
            "only the root's own files"
        );
        assert_eq!(response.unreadable_entries, 2, "a and c were not listed");
        let a = child(&response.root, "a");
        assert!(a.collapsed && a.children.is_empty());
        assert!(
            response
                .unreadable
                .iter()
                .all(|entry| entry.reason == DiskUsageUnreadableReasonDto::ScanLimit),
            "the budget is named as the reason, not an I/O error: {:?}",
            response.unreadable
        );
    }

    #[tokio::test]
    async fn a_cancelled_scan_stops() {
        let root = fixture();
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let result = scan(root.path(), DEFAULT_LISTING_BUDGET, cancellation).await;
        assert!(matches!(result, Err(ApplicationError::OperationCancelled)));
    }

    #[tokio::test]
    async fn an_unlistable_root_is_an_error_not_an_empty_result() {
        let root = fixture();
        let result = scan(
            &root.path().join("missing"),
            DEFAULT_LISTING_BUDGET,
            CancellationToken::new(),
        )
        .await;
        assert!(result.is_err());
    }
}
