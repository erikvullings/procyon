//! "Download now" for cloud placeholders (task 0164, phase 2).
//!
//! macOS materialises an online-only File Provider item when its content is read, so requesting
//! the bytes is the only download action the OS exposes safely to another process. Keeping an item
//! downloaded or freeing its local space needs provider-private Finder actions, so they are not
//! offered. Entries that are already local are not read at all.

use fm_domain::{CloudProvider, EntryAvailability, EntryKind, Location};
use std::sync::Arc;

use fm_platform::PlatformAdapter;
use fm_transport_dto::HydrationOutcomeDto;
use fm_vfs::{EntryRef, ProviderRegistry, VfsError};
use tokio::io::AsyncRead;
use tokio_util::sync::CancellationToken;

use crate::ApplicationError;

/// Whether a file with `availability` needs its content read to download it. A placeholder
/// already downloading is read too: the read waits for the same download. `None` (not reported)
/// counts as local, so an unknown provider is never read speculatively.
#[must_use]
pub(crate) fn needs_download(availability: Option<EntryAvailability>) -> bool {
    matches!(
        availability,
        Some(EntryAvailability::OnlineOnly | EntryAvailability::Downloading)
    )
}

/// Whether a file's availability lets its local copy be freed (task 0164, phase 3).
#[must_use]
pub(crate) fn can_free_local_copy(availability: Option<EntryAvailability>) -> bool {
    availability == Some(EntryAvailability::LocalEvictable)
}

/// Inspects `location` and checks it is a file that `keep` can act on: a folder never qualifies.
async fn file_summary(
    providers: &ProviderRegistry,
    location: &Location,
) -> Result<fm_domain::EntrySummary, ApplicationError> {
    let provider = providers.resolve(location)?;
    let entry = EntryRef {
        id: fm_domain::EntryId::new(),
        location: location.clone(),
    };
    let summary = provider
        .inspect(&entry, CancellationToken::new())
        .await
        .map_err(ApplicationError::from)?;
    if summary.kind != EntryKind::File {
        return Err(ApplicationError::InvalidRequest(
            "only a file can be kept or freed; a folder has no single copy".to_owned(),
        ));
    }
    Ok(summary)
}

/// The native path of `location`, for the platform adapter.
fn native_path(location: &Location) -> Result<std::path::PathBuf, ApplicationError> {
    location
        .to_native_path()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
}

/// Frees the local copy of a cloud file, keeping it in the cloud (task 0164, phases 3 and 4).
/// An iCloud file is evicted; a OneDrive file is made online-only. Anything else, or a file
/// whose content is not on this device, is rejected before the platform is asked.
pub(crate) async fn free_local_copy(
    providers: &ProviderRegistry,
    platform: Arc<dyn PlatformAdapter>,
    location: &Location,
) -> Result<(), ApplicationError> {
    let summary = file_summary(providers, location).await?;
    if !can_free_local_copy(summary.availability) {
        return Err(ApplicationError::InvalidRequest(
            "only a cloud file whose content is on this device can free local space".to_owned(),
        ));
    }
    let path = native_path(location)?;
    match summary.cloud_provider {
        Some(CloudProvider::ICloud) => {
            run_platform(platform, move |platform| platform.evict_local_copy(&path)).await
        }
        Some(CloudProvider::OneDrive) => {
            run_platform(platform, move |platform| {
                platform.set_onedrive_pinned(&path, false)
            })
            .await
        }
        None => Err(ApplicationError::InvalidRequest(
            "only an iCloud Drive or OneDrive file can free local space".to_owned(),
        )),
    }
}

/// Runs a platform call off the async runtime: OneDrive's calls wait for the file to change state,
/// which can take a while.
async fn run_platform<F>(
    platform: Arc<dyn PlatformAdapter>,
    call: F,
) -> Result<(), ApplicationError>
where
    F: FnOnce(&dyn PlatformAdapter) -> Result<(), fm_platform::PlatformError> + Send + 'static,
{
    tokio::task::spawn_blocking(move || call(platform.as_ref()))
        .await
        .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))?
        .map_err(crate::settings::platform_mapping::platform_failure)
}

/// Keeps a OneDrive file on this device (task 0164, phase 4). Pinning a placeholder downloads it.
pub(crate) async fn keep_downloaded(
    providers: &ProviderRegistry,
    platform: Arc<dyn PlatformAdapter>,
    location: &Location,
) -> Result<(), ApplicationError> {
    let summary = file_summary(providers, location).await?;
    if summary.cloud_provider != Some(CloudProvider::OneDrive) {
        return Err(ApplicationError::InvalidRequest(
            "only a OneDrive file can be kept downloaded".to_owned(),
        ));
    }
    let path = native_path(location)?;
    run_platform(platform, move |platform| {
        platform.set_onedrive_pinned(&path, true)
    })
    .await
}

/// Reads `reader` to its end, discarding the bytes, and stops early when `cancellation` fires.
/// Returns the number of bytes read.
pub(crate) async fn drain_cancellable<R>(
    reader: &mut R,
    cancellation: &CancellationToken,
) -> Result<u64, VfsError>
where
    R: AsyncRead + Unpin,
{
    let mut sink = tokio::io::sink();
    tokio::select! {
        biased;
        () = cancellation.cancelled() => Err(VfsError::Cancelled),
        copied = tokio::io::copy(reader, &mut sink) => {
            copied.map_err(|error| VfsError::Io { message: error.to_string() })
        }
    }
}

/// Downloads an online-only file by reading it through its provider. Local files and entries
/// whose availability is not reported are left alone.
pub(crate) async fn hydrate(
    providers: &ProviderRegistry,
    location: &Location,
    cancellation: CancellationToken,
) -> Result<HydrationOutcomeDto, ApplicationError> {
    let provider = providers.resolve(location)?;
    let entry = EntryRef {
        id: fm_domain::EntryId::new(),
        location: location.clone(),
    };
    let summary = provider
        .inspect(&entry, cancellation.clone())
        .await
        .map_err(ApplicationError::from)?;
    if summary.kind == EntryKind::Directory {
        return Err(ApplicationError::InvalidRequest(
            "only files can be downloaded; a folder has no single content to read".to_owned(),
        ));
    }
    if !needs_download(summary.availability) {
        return Ok(HydrationOutcomeDto::AlreadyLocal);
    }
    let mut reader = provider
        .open_read(&entry, cancellation.clone())
        .await
        .map_err(ApplicationError::from)?;
    let bytes = drain_cancellable(&mut reader, &cancellation)
        .await
        .map_err(ApplicationError::from)?;
    Ok(HydrationOutcomeDto::Downloaded { bytes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn a_downloading_placeholder_is_read_like_an_online_only_one() {
        assert!(needs_download(Some(EntryAvailability::Downloading)));
        assert!(needs_download(Some(EntryAvailability::OnlineOnly)));
        assert!(!needs_download(Some(EntryAvailability::LocalEvictable)));
        assert!(!needs_download(Some(EntryAvailability::Local)));
        assert!(!needs_download(None));
    }

    #[derive(Default)]
    struct RecordingPlatform {
        evicted: Mutex<Vec<std::path::PathBuf>>,
    }

    impl PlatformAdapter for RecordingPlatform {
        fn capabilities(&self) -> fm_platform::PlatformCapabilities {
            fm_platform::PlatformCapabilities::FREE_LOCAL_SPACE
        }

        fn evict_local_copy(
            &self,
            path: &std::path::Path,
        ) -> Result<(), fm_platform::PlatformError> {
            self.evicted.lock().expect("lock").push(path.to_path_buf());
            Ok(())
        }
    }

    fn providers() -> ProviderRegistry {
        let mut providers = ProviderRegistry::new();
        providers.register(std::sync::Arc::new(fm_vfs_local::LocalFileSystemProvider));
        providers
    }

    #[test]
    fn only_local_icloud_files_can_free_their_copy() {
        assert!(can_free_local_copy(Some(EntryAvailability::LocalEvictable)));
        assert!(!can_free_local_copy(Some(EntryAvailability::Local)));
        assert!(!can_free_local_copy(Some(EntryAvailability::OnlineOnly)));
        assert!(!can_free_local_copy(None));
        assert!(!can_free_local_copy(Some(EntryAvailability::Downloading)));
    }

    #[tokio::test]
    async fn a_file_outside_icloud_drive_is_rejected_before_the_platform_is_asked() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("plain.txt");
        std::fs::write(&file, b"local").expect("write file");
        let location = Location::from_native_path(&file).expect("location");
        let platform = Arc::new(RecordingPlatform::default());

        let result = free_local_copy(&providers(), platform.clone(), &location).await;

        assert!(matches!(result, Err(ApplicationError::InvalidRequest(_))));
        assert!(platform.evicted.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn keep_downloaded_rejects_a_file_outside_onedrive_before_the_platform_is_asked() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("plain.txt");
        std::fs::write(&file, b"local").expect("write file");
        let location = Location::from_native_path(&file).expect("location");
        let platform = Arc::new(RecordingPlatform::default());

        let result = keep_downloaded(&providers(), platform.clone(), &location).await;

        assert!(matches!(result, Err(ApplicationError::InvalidRequest(_))));
        assert!(platform.evicted.lock().expect("lock").is_empty());
    }

    #[tokio::test]
    async fn a_folder_is_rejected_before_the_platform_is_asked() {
        let dir = tempfile::tempdir().expect("temp dir");
        let location = Location::from_native_path(dir.path()).expect("location");
        let platform = Arc::new(RecordingPlatform::default());

        assert!(matches!(
            free_local_copy(&providers(), platform.clone(), &location).await,
            Err(ApplicationError::InvalidRequest(_))
        ));
        assert!(platform.evicted.lock().expect("lock").is_empty());
    }

    #[test]
    fn only_online_only_entries_are_downloaded() {
        assert!(needs_download(Some(EntryAvailability::OnlineOnly)));
        assert!(!needs_download(Some(EntryAvailability::Local)));
        assert!(!needs_download(None));
    }

    #[tokio::test]
    async fn drain_reads_every_byte_of_the_stream_and_counts_them() {
        let mut reader: &[u8] = &[7u8; 10_000];
        let bytes = drain_cancellable(&mut reader, &CancellationToken::new())
            .await
            .expect("drain completes");
        assert_eq!(bytes, 10_000);
    }

    #[tokio::test]
    async fn drain_stops_with_cancelled_when_the_token_fires_during_a_stalled_read() {
        // A stream that never yields models a placeholder still materialising.
        let (_writer, mut reader) = tokio::io::duplex(64);
        let token = CancellationToken::new();
        let canceller = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            canceller.cancel();
        });
        let result = drain_cancellable(&mut reader, &token).await;
        assert!(matches!(result, Err(VfsError::Cancelled)));
    }

    #[tokio::test]
    async fn drain_with_an_already_cancelled_token_reads_nothing() {
        let token = CancellationToken::new();
        token.cancel();
        let mut reader: &[u8] = &[1u8; 4];
        assert!(matches!(
            drain_cancellable(&mut reader, &token).await,
            Err(VfsError::Cancelled)
        ));
    }
}
