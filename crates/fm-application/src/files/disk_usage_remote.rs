//! Disk usage of a folder on a remote provider, by walking its listings (task 0516).
//!
//! The local scanner reads `lstat` data in parallel and counts allocated blocks; a remote
//! provider only offers listings. This walk sums the listed file sizes, under a listing budget so
//! a huge bucket cannot run for hours: directories that would exceed it are reported unread
//! rather than silently counted as empty. Remote bytes have no allocation figure, so physical
//! bytes equal logical bytes. Folders are listed concurrently, at most `PARALLEL_LISTINGS` at once.
//!
//! The one lock guards the running totals and is never held across an await.

use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use fm_domain::{EntryKind, Location};
use fm_events::{BackendEventPayload, EventAudience, EventBus};
use fm_transport_dto::{
    DiskUsageNodeDto, DiskUsageNodeKindDto, DiskUsageUnreadableEntryDto,
    DiskUsageUnreadableReasonDto, ScanDiskUsageRequestDto, ScanDiskUsageResponseDto,
};
use fm_vfs::{FileSystemProvider, ListOptions, VfsError};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::ApplicationError;
use crate::files::disk_usage::{
    aggregate_excess_children, event_tree, fit_child_totals, publish_complete,
};
use crate::files::disk_usage_cleanup::cleanup_candidates;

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

/// Listings in flight at once: enough to hide round trips without tripping provider throttling.
const PARALLEL_LISTINGS: usize = 8;

/// Totals the concurrent folder walks add to.
struct Progress {
    scanned_entries: u64,
    bytes_so_far: u64,
    unreadable: u64,
    unreadable_details: Vec<DiskUsageUnreadableEntryDto>,
    last_published: Instant,
}

struct Walk {
    provider: Arc<dyn FileSystemProvider>,
    cancellation: CancellationToken,
    listings_left: AtomicUsize,
    in_flight: Semaphore,
    progress: Mutex<Progress>,
    events: EventBus,
    audience: EventAudience,
    scan_id: uuid::Uuid,
    root: Location,
}

impl Walk {
    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn skip(&self, location: &Location, reason: DiskUsageUnreadableReasonDto) {
        let mut progress = self.progress();
        progress.unreadable += 1;
        if progress.unreadable_details.len() < MAX_UNREADABLE_DETAILS {
            progress
                .unreadable_details
                .push(DiskUsageUnreadableEntryDto {
                    location: location.clone().into(),
                    reason,
                });
        }
    }

    /// Takes one listing out of the budget; `false` when none is left.
    fn reserve_listing(&self) -> bool {
        self.listings_left
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                left.checked_sub(1)
            })
            .is_ok()
    }

    /// The provider's own total for a folder (task 0516, e.g. SFTP `du`), when it has one.
    /// A failure here only means the walk goes on without the hint.
    async fn hinted_size(&self, location: &Location) -> Option<u64> {
        let _permit = self.in_flight.acquire().await.ok()?;
        self.provider
            .folder_size(location, self.cancellation.clone())
            .await
            .ok()
            .flatten()
    }

    fn publish_progress(&self) {
        let (bytes, unreadable, scanned_entries) = {
            let mut progress = self.progress();
            if progress.last_published.elapsed() < PROGRESS_INTERVAL {
                return;
            }
            progress.last_published = Instant::now();
            (
                progress.bytes_so_far,
                progress.unreadable,
                progress.scanned_entries,
            )
        };
        let root = sized_directory(location_name(&self.root), self.root.clone(), bytes);
        self.events.publish(
            self.audience.clone(),
            BackendEventPayload::DiskUsageProgress {
                scan_id: self.scan_id,
                tree: event_tree(&root),
                unreadable_entries: unreadable,
                unreadable: Vec::new(),
                scanned_entries,
                cleanup_candidates: Vec::new(),
                shared_extents_measured: false,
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
    let walk = Walk {
        provider,
        cancellation,
        listings_left: AtomicUsize::new(listing_budget),
        in_flight: Semaphore::new(PARALLEL_LISTINGS),
        progress: Mutex::new(Progress {
            scanned_entries: 0,
            bytes_so_far: 0,
            unreadable: 0,
            unreadable_details: Vec::new(),
            last_published: Instant::now(),
        }),
        events: events.clone(),
        audience: audience.clone(),
        scan_id: request.scan_id,
        root: root.clone(),
    };
    // The root is always listed. An unlistable root is the caller's error; a folder deeper down
    // is only skipped.
    walk.reserve_listing();
    let mut root_node = walk_directory(&walk, root, 0, true)
        .await?
        .ok_or(ApplicationError::Internal)?;
    if walk.cancellation.is_cancelled() {
        return Err(ApplicationError::OperationCancelled);
    }
    let cleanup_candidates = cleanup_candidates(&root_node, &walk.cancellation)?;
    aggregate_excess_children(&mut root_node, &walk.cancellation)?;
    let mut progress = walk
        .progress
        .into_inner()
        .unwrap_or_else(|error| error.into_inner());
    progress
        .unreadable_details
        .sort_by(|left, right| left.location.uri.cmp(&right.location.uri));
    let response = ScanDiskUsageResponseDto {
        root: root_node,
        unreadable_entries: progress.unreadable,
        unreadable: progress.unreadable_details,
        scanned_entries: progress.scanned_entries,
        cleanup_candidates,
        shared_extents_measured: false,
    };
    publish_complete(&events, audience, request.scan_id, &response);
    Ok(response)
}

fn location_name(location: &Location) -> String {
    location.name().unwrap_or_else(|_| location.uri.clone())
}

type WalkFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Option<DiskUsageNodeDto>, ApplicationError>> + Send + 'a>>;

/// Sums one folder, whose listing the caller already reserved. `Ok(None)` when it could not be
/// listed and `is_root` is false (the walk records why and carries on).
fn walk_directory(walk: &Walk, location: Location, depth: u32, is_root: bool) -> WalkFuture<'_> {
    Box::pin(async move {
        if walk.cancellation.is_cancelled() {
            return Err(ApplicationError::OperationCancelled);
        }
        let entries = match list_all(walk, &location).await {
            Ok(entries) => entries,
            Err(VfsError::Cancelled) => return Err(ApplicationError::OperationCancelled),
            Err(error) if is_root => return Err(error.into()),
            Err(error) => {
                walk.skip(&location, unreadable_reason(&error));
                return Ok(None);
            }
        };
        let mut children = Vec::with_capacity(entries.len());
        let mut folders = Vec::new();
        for entry in entries {
            walk.progress().scanned_entries += 1;
            match entry.kind {
                EntryKind::Directory => {
                    folders.push(walk_child(walk, entry.name, entry.location, depth + 1));
                }
                EntryKind::File | EntryKind::Symlink => {
                    let (kind, bytes) = if entry.kind == EntryKind::File {
                        (DiskUsageNodeKindDto::File, entry.size.unwrap_or(0))
                    } else {
                        (DiskUsageNodeKindDto::Symlink, 0)
                    };
                    walk.progress().bytes_so_far += bytes;
                    children.push(DiskUsageNodeDto {
                        kind,
                        collapsed: false,
                        ..sized_directory(entry.name, entry.location, bytes)
                    });
                }
            }
            walk.publish_progress();
        }
        children.extend(futures::future::try_join_all(folders).await?);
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
            collapsed,
            children,
            ..sized_directory(location_name(&location), location, total)
        };
        fit_child_totals(&mut node);
        Ok(Some(node))
    })
}

/// The node of one sub-folder: walked, sized by the provider, or marked unread.
async fn walk_child(
    walk: &Walk,
    name: String,
    location: Location,
    depth: u32,
) -> Result<DiskUsageNodeDto, ApplicationError> {
    // A folder the response collapses anyway, or one the budget cannot afford, is sized by the
    // provider when it can answer without a walk (`du`).
    let too_deep = depth >= SCAN_DEPTH;
    let wants_hint =
        depth > RESPONSE_DEPTH || too_deep || walk.listings_left.load(Ordering::Relaxed) == 0;
    if wants_hint && let Some(bytes) = walk.hinted_size(&location).await {
        walk.progress().bytes_so_far += bytes;
        walk.publish_progress();
        return Ok(sized_directory(name, location, bytes));
    }
    if too_deep || !walk.reserve_listing() {
        // Not listed: the folder stays in the tree with no bytes and is marked.
        walk.skip(&location, DiskUsageUnreadableReasonDto::ScanLimit);
        return Ok(sized_directory(name, location, 0));
    }
    let node = walk_directory(walk, location.clone(), depth, false).await?;
    Ok(node.unwrap_or_else(|| sized_directory(name, location, 0)))
}

/// A folder known only by its total: collapsed, with no children.
fn sized_directory(name: String, location: Location, bytes: u64) -> DiskUsageNodeDto {
    DiskUsageNodeDto {
        name,
        location: location.into(),
        kind: DiskUsageNodeKindDto::Directory,
        logical_bytes: bytes,
        physical_bytes: bytes,
        shared_bytes: 0,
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
    walk: &Walk,
    location: &Location,
) -> Result<Vec<fm_domain::EntrySummary>, VfsError> {
    let _permit = walk
        .in_flight
        .acquire()
        .await
        .map_err(|_| VfsError::Cancelled)?;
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
    async fn regenerable_folders_are_suggested_on_any_provider() {
        let root = fixture();
        let modules = root.path().join("a/node_modules");
        std::fs::create_dir(&modules).expect("dirs");
        std::fs::File::create(modules.join("big"))
            .and_then(|file| file.set_len(60 * 1024 * 1024))
            .expect("sparse file");

        let response = scan(
            root.path(),
            DEFAULT_LISTING_BUDGET,
            CancellationToken::new(),
        )
        .await
        .expect("scan");

        let [candidate] = response.cleanup_candidates.as_slice() else {
            panic!("one candidate: {:?}", response.cleanup_candidates);
        };
        assert_eq!(
            candidate.location,
            child(child(&response.root, "a"), "node_modules").location
        );
        assert_eq!(candidate.logical_bytes, 60 * 1024 * 1024);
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
