//! Local filesystem implementation of the virtual filesystem provider.
//!
//! Directory entries are inspected without following symbolic links. macOS
//! Finder aliases are not detected yet and are treated as regular files.
//! macOS application bundles (`.app`) are reported as [`EntryKind::File`]
//! rather than [`EntryKind::Directory`] (specification §23), so they behave
//! as a single opaque item in listings; the underlying path is still a real
//! directory and can be listed by navigating into it directly.

mod attributes;
mod availability;
pub mod backups;
#[cfg(target_os = "macos")]
pub mod bulk_listing;
mod carry;
mod extended_attributes;
mod fast_copy;
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
mod filing;
#[cfg(windows)]
mod junction;
mod local_shadows;
mod online_only;
mod remove_tree;
#[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
pub use filing::{open_for_filing, rename_for_filing};
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod settle;
#[cfg(target_os = "linux")]
pub mod shared_extents;
pub mod snapshots;

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fm_domain::{
    EntryId, EntryKind, EntryMetadata, EntrySummary, FOLDER_LINK_ICON_KEY, Location, OwnershipInfo,
    PermissionsInfo, ProviderId,
};
use fm_vfs::{
    AttributeChange, AttributeSnapshot, AttributeSupport, CarryOptions, CopyCommitOptions,
    DirectoryPage, EntryRef, FileSystemProvider, ListOptions, MetadataLoss, ProviderCapabilities,
    ProviderChange, ProviderChangeStream, ProviderReadStream, ProviderWriteStream, RemoveOptions,
    RemoveReport, StreamTuning, TransferCapabilities, TransferEndpoint, VfsError, WriteOptions,
};
use futures::stream;
use notify::{Event, RecursiveMode, Watcher};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const WATCH_DEBOUNCE: Duration = Duration::from_millis(75);
/// Longest a continuous burst of file-system events may defer the change notification.
const WATCH_MAX_BURST: Duration = Duration::from_millis(500);
const WATCH_INPUT_CAPACITY: usize = 64;

/// Provider for the host's local filesystem.
#[derive(Debug, Default)]
pub struct LocalFileSystemProvider;

impl LocalFileSystemProvider {
    /// Creates a local filesystem provider.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

/// Whether `destination`, which exists, is `source` spelled with another case: the folder holds
/// one entry for them, not one of each name (as a case-sensitive disk would).
async fn is_case_alias(source: &Path, destination: &Path) -> bool {
    let (Some(parent), Some(from), Some(to)) =
        (source.parent(), source.file_name(), destination.file_name())
    else {
        return false;
    };
    if from == to
        || destination.parent() != Some(parent)
        || from.to_string_lossy().to_lowercase() != to.to_string_lossy().to_lowercase()
    {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let (Ok(source), Ok(destination)) = (
            tokio::fs::symlink_metadata(source).await,
            tokio::fs::symlink_metadata(destination).await,
        ) else {
            return false;
        };
        if (source.dev(), source.ino()) != (destination.dev(), destination.ino()) {
            return false;
        }
    }
    // Two hard links are one file under two entries, so the listing decides.
    let Ok(mut entries) = tokio::fs::read_dir(parent).await else {
        return false;
    };
    let (mut has_from, mut has_to) = (false, false);
    loop {
        match entries.next_entry().await {
            Ok(Some(entry)) => {
                let name = entry.file_name();
                has_from |= name == from;
                has_to |= name == to;
            }
            Ok(None) => return !(has_from && has_to),
            Err(_) => return false,
        }
    }
}

#[async_trait]
impl FileSystemProvider for LocalFileSystemProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("local")
    }

    fn schemes(&self) -> &'static [&'static str] {
        &["file"]
    }

    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        location
            .validate_local_uri()
            .map_err(|_| invalid_location(location))
    }

    fn capabilities(&self) -> ProviderCapabilities {
        let capabilities = ProviderCapabilities::LIST
            | ProviderCapabilities::WATCH
            | ProviderCapabilities::CREATE_DIRECTORY
            | ProviderCapabilities::RENAME
            | ProviderCapabilities::READ
            | ProviderCapabilities::WRITE
            | ProviderCapabilities::SERVER_SIDE_COPY
            | ProviderCapabilities::SET_TIMESTAMPS
            | ProviderCapabilities::SET_PERMISSIONS
            | ProviderCapabilities::RANDOM_ACCESS
            // Checksums are computed by streaming `open_read`, so any
            // provider that can read can checksum (task 0077, spec §6).
            | ProviderCapabilities::CHECKSUM
            | ProviderCapabilities::CREATE_SYMLINK;
        #[cfg(windows)]
        let capabilities = capabilities | ProviderCapabilities::CREATE_JUNCTION;
        capabilities | ProviderCapabilities::MOVE | ProviderCapabilities::DELETE
    }

    async fn list(
        &self,
        location: &Location,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        if options.page_size == 0 {
            return Err(VfsError::InvalidLocation {
                location: location.uri.clone(),
            });
        }
        let path = location
            .to_native_path()
            .map_err(|_| invalid_location(location))?;
        let offset = decode_token(options.continuation_token.as_deref(), location)?;
        let page_size = options.page_size;
        let owned_location = location.clone();
        tokio::task::spawn_blocking(move || {
            list_directory_page_sync(&path, &owned_location, offset, page_size)
        })
        .await
        .map_err(|_| VfsError::Cancelled)?
    }

    async fn metadata(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = entry
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&entry.location))?;
        let metadata = tokio::fs::symlink_metadata(path)
            .await
            .map_err(|error| map_io_error(error, &entry.location.uri))?;
        Ok(EntryMetadata {
            entry_id: entry.id,
            permissions: Some(permissions(&metadata)),
            ownership: ownership(&metadata),
            extended_attributes: BTreeMap::new(),
            checksums: BTreeMap::new(),
            image_dimensions: None,
            media: None,
            archive: None,
            plugin_fields: BTreeMap::new(),
        })
    }

    fn attribute_support(&self, location: &Location) -> Result<AttributeSupport, VfsError> {
        location
            .validate_local_uri()
            .map_err(|_| invalid_location(location))?;
        Ok(attributes::support())
    }

    async fn read_attributes(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<AttributeSnapshot, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = entry
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&entry.location))?;
        let uri = entry.location.uri.clone();
        tokio::task::spawn_blocking(move || attributes::read(&path, &uri))
            .await
            .map_err(|_| VfsError::Cancelled)?
    }

    async fn change_attributes(
        &self,
        entry: &EntryRef,
        change: AttributeChange,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = entry
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&entry.location))?;
        let uri = entry.location.uri.clone();
        tokio::task::spawn_blocking(move || attributes::apply(&path, &uri, change))
            .await
            .map_err(|_| VfsError::Cancelled)?
    }

    async fn inspect(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntrySummary, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = entry
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&entry.location))?;
        summarize_path(&path, &entry.location).await
    }

    async fn is_online_only(&self, location: &Location) -> bool {
        let Ok(path) = location.to_native_path() else {
            return false;
        };
        tokio::fs::symlink_metadata(path)
            .await
            .is_ok_and(|metadata| online_only::is_online_only(&metadata))
    }

    async fn file_size(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<u64, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = entry
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&entry.location))?;
        let metadata = tokio::fs::symlink_metadata(path)
            .await
            .map_err(|error| map_io_error(error, &entry.location.uri))?;
        if !metadata.is_file() {
            return Err(VfsError::IsADirectory {
                location: entry.location.uri.clone(),
            });
        }
        Ok(metadata.len())
    }

    async fn create_directory(
        &self,
        location: &Location,
        name: &str,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        validate_directory_name(name)?;
        let parent = location
            .to_native_path()
            .map_err(|_| invalid_location(location))?;
        let path = parent.join(name);
        tokio::fs::create_dir(&path)
            .await
            .map_err(|error| map_io_error(error, &location.uri))?;
        let child = location
            .join(name)
            .map_err(|_| invalid_location(location))?;
        let metadata = tokio::fs::symlink_metadata(&path)
            .await
            .map_err(|error| map_io_error(error, &child.uri))?;
        Ok(EntryRef {
            id: stable_entry_id(&metadata, &child),
            location: child,
        })
    }

    async fn rename(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let destination_name = destination
            .name()
            .map_err(|_| invalid_location(destination))?;
        validate_directory_name(&destination_name)?;
        let source_path = source
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&source.location))?;
        let destination_path = destination
            .to_native_path()
            .map_err(|_| invalid_location(destination))?;
        // Anything there, a dangling link included, is kept unless it is the source itself under
        // another spelling, which only a disk that folds case reports.
        let case_only = tokio::fs::symlink_metadata(&destination_path).await.is_ok();
        if case_only && !is_case_alias(&source_path, &destination_path).await {
            return Err(VfsError::AlreadyExists {
                location: destination.uri.clone(),
            });
        }
        if case_only {
            let parent = source_path
                .parent()
                .ok_or_else(|| invalid_location(&source.location))?;
            let temporary = parent.join(format!(".fm-rename-{}", Uuid::new_v4()));
            tokio::fs::rename(&source_path, &temporary)
                .await
                .map_err(|error| map_io_error(error, &source.location.uri))?;
            if let Err(error) = tokio::fs::rename(&temporary, &destination_path).await {
                let _ = tokio::fs::rename(&temporary, &source_path).await;
                return Err(map_io_error(error, &destination.uri));
            }
        } else {
            tokio::fs::rename(&source_path, &destination_path)
                .await
                .map_err(|error| map_io_error(error, &destination.uri))?;
        }
        Ok(EntryRef {
            id: source.id,
            location: destination.clone(),
        })
    }

    async fn remove(
        &self,
        entry: &EntryRef,
        options: RemoveOptions,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }

        if options.use_trash {
            return unsupported(ProviderCapabilities::TRASH);
        }
        let path = entry
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&entry.location))?;
        if !options.recursive {
            match tokio::fs::remove_file(&path).await {
                Ok(()) => return Ok(()),
                Err(file_error) => {
                    let metadata = tokio::fs::symlink_metadata(&path)
                        .await
                        .map_err(|error| map_io_error(error, &entry.location.uri))?;
                    if metadata.is_dir() || is_directory_link(&metadata) {
                        return tokio::fs::remove_dir(path)
                            .await
                            .map_err(|error| map_io_error(error, &entry.location.uri));
                    }
                    return Err(map_io_error(file_error, &entry.location.uri));
                }
            }
        }
        let metadata = tokio::fs::symlink_metadata(&path)
            .await
            .map_err(|error| map_io_error(error, &entry.location.uri))?;
        if is_directory_link(&metadata) {
            // Windows directory symlinks and junctions are removed as directories; this removes
            // only the link and never touches its target.
            tokio::fs::remove_dir(path)
                .await
                .map_err(|error| map_io_error(error, &entry.location.uri))
        } else if metadata.file_type().is_symlink() || metadata.is_file() {
            tokio::fs::remove_file(path)
                .await
                .map_err(|error| map_io_error(error, &entry.location.uri))
        } else if options.recursive {
            tokio::fs::remove_dir_all(path)
                .await
                .map_err(|error| map_io_error(error, &entry.location.uri))
        } else {
            tokio::fs::remove_dir(path)
                .await
                .map_err(|error| map_io_error(error, &entry.location.uri))
        }
    }

    async fn remove_tree(
        &self,
        entry: &EntryRef,
        override_read_only: bool,
        cancellation: CancellationToken,
        removed: Arc<AtomicU64>,
    ) -> Result<RemoveReport, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let root = entry
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&entry.location))?;
        let entry = entry.clone();
        tokio::task::spawn_blocking(move || {
            remove_tree::remove_tree(&entry, root, override_read_only, &cancellation, &removed)
        })
        .await
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = entry
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&entry.location))?;
        let file = tokio::fs::File::open(path)
            .await
            .map_err(|error| map_io_error(error, &entry.location.uri))?;
        Ok(Box::pin(file))
    }

    async fn open_read_for_verification(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = entry
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&entry.location))?;
        let uri = entry.location.uri.clone();
        let file = tokio::task::spawn_blocking(move || open_uncached(&path))
            .await
            .map_err(|error| VfsError::Io {
                message: error.to_string(),
            })?
            .map_err(|error| map_io_error(error, &uri))?;
        Ok(Box::pin(tokio::fs::File::from_std(file)))
    }

    async fn read_range(
        &self,
        entry: &EntryRef,
        offset: u64,
        length: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = entry
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&entry.location))?;
        let mut file = tokio::fs::File::open(path)
            .await
            .map_err(|error| map_io_error(error, &entry.location.uri))?;
        file.seek(std::io::SeekFrom::Start(offset))
            .await
            .map_err(|error| map_io_error(error, &entry.location.uri))?;
        Ok(match length {
            Some(length) => Box::pin(file.take(length)),
            None => Box::pin(file),
        })
    }

    /// The local filesystem can write at an offset, so a download from a remote source with
    /// `read_range` can continue an interrupted private partial (task 0303).
    fn transfer_capabilities(&self, location: &Location) -> Result<TransferCapabilities, VfsError> {
        let mut capabilities = TransferCapabilities::from_provider_capabilities(
            TransferEndpoint::new(self.id().to_string()),
            self.capabilities_for(location)?,
        );
        capabilities.random_write = true;
        capabilities.tuning = StreamTuning::LOCAL;
        Ok(capabilities)
    }

    async fn truncate(
        &self,
        file: &Location,
        len: u64,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = file.to_native_path().map_err(|_| invalid_location(file))?;
        let handle = tokio::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .await
            .map_err(|error| map_io_error(error, &file.uri))?;
        let current = handle
            .metadata()
            .await
            .map_err(|error| map_io_error(error, &file.uri))?
            .len();
        if current > len {
            handle
                .set_len(len)
                .await
                .map_err(|error| map_io_error(error, &file.uri))?;
        }
        Ok(())
    }

    async fn open_write_at(
        &self,
        partial: &Location,
        offset: u64,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = partial
            .to_native_path()
            .map_err(|_| invalid_location(partial))?;
        // No CREATE and no TRUNCATE: a missing partial is NotFound and what is there survives.
        let mut file = tokio::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .await
            .map_err(|error| map_io_error(error, &partial.uri))?;
        let existing = file
            .metadata()
            .await
            .map_err(|error| map_io_error(error, &partial.uri))?
            .len();
        if existing != offset {
            // Shorter would leave a hole, longer a stale tail: not what the caller proved.
            return Err(VfsError::Io {
                message: format!("partial is {existing} bytes, not the resume offset {offset}"),
            });
        }
        file.seek(std::io::SeekFrom::Start(offset))
            .await
            .map_err(|error| map_io_error(error, &partial.uri))?;
        Ok(Box::pin(file))
    }

    async fn open_write(
        &self,
        destination: &Location,
        options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = destination
            .to_native_path()
            .map_err(|_| invalid_location(destination))?;
        let file = tokio::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(options.overwrite)
            .create_new(!options.overwrite)
            .open(path)
            .await
            .map_err(|error| map_io_error(error, &destination.uri))?;
        Ok(Box::pin(file))
    }

    async fn commit_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        destination: &Location,
        options: CopyCommitOptions,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let temporary_path = temporary
            .to_native_path()
            .map_err(|_| invalid_location(temporary))?;
        let destination_path = destination
            .to_native_path()
            .map_err(|_| invalid_location(destination))?;
        if options.preserve_metadata {
            let source_path = source
                .location
                .to_native_path()
                .map_err(|_| invalid_location(&source.location))?;
            preserve_copy_metadata(&source_path, &temporary_path, &source.location.uri).await?;
        }
        let temporary_uri = temporary.uri.clone();
        let destination = destination.clone();
        tokio::task::spawn_blocking(move || {
            if cancellation.is_cancelled() {
                return Err(VfsError::Cancelled);
            }
            if options.overwrite {
                std::fs::rename(&temporary_path, &destination_path)
                    .map_err(|error| map_io_error(error, &destination.uri))?;
            } else if !rename_copy_exclusive(&temporary_path, &destination_path)
                .map_err(|error| map_io_error(error, &destination.uri))?
            {
                std::fs::hard_link(&temporary_path, &destination_path)
                    .map_err(|error| map_io_error(error, &destination.uri))?;
                std::fs::remove_file(&temporary_path)
                    .map_err(|error| map_io_error(error, &temporary_uri))?;
            }
            let metadata = std::fs::symlink_metadata(&destination_path)
                .map_err(|error| map_io_error(error, &destination.uri))?;
            Ok(EntryRef {
                id: stable_entry_id(&metadata, &destination),
                location: destination,
            })
        })
        .await
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?
    }

    async fn server_side_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        self.server_side_copy_controlled(
            source,
            temporary,
            cancellation,
            std::sync::Arc::new(fm_vfs::CopyControl::default()),
        )
        .await
    }

    async fn server_side_copy_controlled(
        &self,
        source: &EntryRef,
        temporary: &Location,
        cancellation: CancellationToken,
        control: std::sync::Arc<fm_vfs::CopyControl>,
    ) -> Result<bool, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let source_path = source
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&source.location))?;
        let temporary_path = temporary
            .to_native_path()
            .map_err(|_| invalid_location(temporary))?;
        // Files pasted from a remote-desktop client appear before their content has arrived.
        #[cfg(target_os = "macos")]
        if settle::needs_settling(&source_path) {
            settle::wait_until_quiet(&source_path, settle::QUIET_PERIOD, &cancellation).await?;
        }
        let temporary_uri = temporary.uri.clone();
        let source_uri = source.location.uri.clone();
        let token = cancellation.clone();
        tokio::task::spawn_blocking(move || {
            fast_copy::copy_file(&source_path, &temporary_path, &control, &token, true)
        })
        .await
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?
        .map_err(|error| {
            if error.kind() == io::ErrorKind::Interrupted {
                VfsError::Cancelled
            } else if error.kind() == io::ErrorKind::NotFound {
                map_io_error(error, &source_uri)
            } else {
                map_io_error(error, &temporary_uri)
            }
        })?;
        Ok(true)
    }

    async fn discard_copy(
        &self,
        temporary: &Location,
        _cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        let path = temporary
            .to_native_path()
            .map_err(|_| invalid_location(temporary))?;
        match tokio::fs::remove_file(path).await {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(map_io_error(error, &temporary.uri)),
        }
    }

    async fn copy_symlink(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let source_path = source
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&source.location))?;
        let destination_path = destination
            .to_native_path()
            .map_err(|_| invalid_location(destination))?;
        let target = tokio::fs::read_link(&source_path)
            .await
            .map_err(|error| map_io_error(error, &source.location.uri))?;
        let destination_clone = destination.clone();
        let symlink_path = destination_path.clone();
        tokio::task::spawn_blocking(move || create_symlink(&target, &symlink_path))
            .await
            .map_err(|error| VfsError::Io {
                message: error.to_string(),
            })?
            .map_err(|error| map_io_error(error, &destination_clone.uri))?;
        let metadata = tokio::fs::symlink_metadata(destination_path)
            .await
            .map_err(|error| map_io_error(error, &destination.uri))?;
        Ok(EntryRef {
            id: stable_entry_id(&metadata, destination),
            location: destination.clone(),
        })
    }

    async fn create_symlink(
        &self,
        link: &Location,
        target: &str,
        target_is_directory: bool,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        if target.is_empty() || target.contains('\0') {
            return Err(invalid_location(link));
        }
        let link_path = link.to_native_path().map_err(|_| invalid_location(link))?;
        let target = PathBuf::from(target);
        let path = link_path.clone();
        tokio::task::spawn_blocking(move || {
            create_typed_symlink(&target, &path, target_is_directory)
        })
        .await
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?
        .map_err(|error| map_io_error(error, &link.uri))?;
        let metadata = tokio::fs::symlink_metadata(&link_path)
            .await
            .map_err(|error| map_io_error(error, &link.uri))?;
        Ok(EntryRef {
            id: stable_entry_id(&metadata, link),
            location: link.clone(),
        })
    }

    #[cfg(windows)]
    async fn create_junction(
        &self,
        link: &Location,
        target: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let link_path = link.to_native_path().map_err(|_| invalid_location(link))?;
        let target_path = target
            .to_native_path()
            .map_err(|_| invalid_location(target))?;
        let path = link_path.clone();
        tokio::task::spawn_blocking(move || junction::create(&target_path, &path))
            .await
            .map_err(|error| VfsError::Io {
                message: error.to_string(),
            })?
            .map_err(|error| match error {
                junction::JunctionError::InvalidTarget => invalid_location(target),
                junction::JunctionError::Io(error) => map_io_error(error, &link.uri),
            })?;
        let metadata = tokio::fs::symlink_metadata(&link_path)
            .await
            .map_err(|error| map_io_error(error, &link.uri))?;
        Ok(EntryRef {
            id: stable_entry_id(&metadata, link),
            location: link.clone(),
        })
    }

    async fn resolve_symlink(
        &self,
        source: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntrySummary, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let source_path = source
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&source.location))?;
        let target_path = tokio::fs::canonicalize(source_path)
            .await
            .map_err(|error| map_io_error(error, &source.location.uri))?;
        let target_location = Location::from_native_path(&target_path)
            .map_err(|_| invalid_location(&source.location))?;
        let mut summary = summarize_path(&target_path, &target_location).await?;
        // A canonical path can still be a non-link reparse point on Windows (e.g. a OneDrive
        // folder); describe what the link resolves to, not how that final entry is stored.
        if summary.kind == EntryKind::Symlink
            && let Ok(followed) = tokio::fs::metadata(&target_path).await
        {
            if followed.is_dir() {
                summary.kind = EntryKind::Directory;
                summary.size = None;
            } else if followed.is_file() {
                summary.kind = EntryKind::File;
                summary.size = Some(followed.len());
            }
        }
        Ok(summary)
    }

    async fn preserve_metadata(
        &self,
        source: &EntryRef,
        destination: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let source_path = source
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&source.location))?;
        let destination_path = destination
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&destination.location))?;
        preserve_entry_metadata(&source_path, &destination_path, &source.location.uri).await
    }

    async fn carry_metadata(
        &self,
        source: &EntryRef,
        destination: &EntryRef,
        options: CarryOptions,
        cancellation: CancellationToken,
    ) -> Result<Vec<MetadataLoss>, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let source_path = source
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&source.location))?;
        let destination_path = destination
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&destination.location))?;
        tokio::task::spawn_blocking(move || carry::carry(&source_path, &destination_path, options))
            .await
            .map_err(|error| VfsError::Io {
                message: error.to_string(),
            })
    }

    async fn set_modified_time(
        &self,
        entry: &EntryRef,
        modified_unix_seconds: i64,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = entry
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&entry.location))?;
        let uri = entry.location.uri.clone();
        let at = u64::try_from(modified_unix_seconds)
            .map(|seconds| std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds))
            .or_else(|_| {
                Ok::<_, std::convert::Infallible>(
                    std::time::UNIX_EPOCH
                        - std::time::Duration::from_secs(modified_unix_seconds.unsigned_abs()),
                )
            })
            .map_err(|_| invalid_location(&entry.location))?;
        tokio::task::spawn_blocking(move || {
            open_for_metadata(&path)
                .and_then(|file| {
                    file.set_times(std::fs::FileTimes::new().set_modified(at).set_accessed(at))
                })
                .map_err(|error| map_io_error(error, &uri))
        })
        .await
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?
    }

    async fn make_durable(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = location
            .to_native_path()
            .map_err(|_| invalid_location(location))?;
        let uri = location.uri.clone();
        tokio::task::spawn_blocking(move || {
            sync_to_disk(&path).map_err(|error| map_io_error(error, &uri))
        })
        .await
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?
    }

    async fn same_filesystem(
        &self,
        source: &EntryRef,
        destination_directory: &Location,
        cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let source_path = source
            .location
            .to_native_path()
            .map_err(|_| invalid_location(&source.location))?;
        let destination_path = destination_directory
            .to_native_path()
            .map_err(|_| invalid_location(destination_directory))?;
        let source_metadata = tokio::fs::symlink_metadata(&source_path)
            .await
            .map_err(|error| map_io_error(error, &source.location.uri))?;
        let destination_metadata = tokio::fs::symlink_metadata(&destination_path)
            .await
            .map_err(|error| map_io_error(error, &destination_directory.uri))?;
        Ok(same_device(
            &source_metadata,
            &source_path,
            &destination_metadata,
            &destination_path,
        ))
    }

    async fn available_space(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<u64>, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = location
            .to_native_path()
            .map_err(|_| invalid_location(location))?;
        let uri = location.uri.clone();
        tokio::task::spawn_blocking(move || fs2::available_space(path).map(Some))
            .await
            .map_err(|_| VfsError::Cancelled)?
            .map_err(|error| map_io_error(error, &uri))
    }

    async fn watch(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<ProviderChangeStream, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let path = location
            .to_native_path()
            .map_err(|_| invalid_location(location))?;
        let (input_tx, mut input_rx) = mpsc::channel(WATCH_INPUT_CAPACITY);
        let (output_tx, output_rx) = mpsc::channel(8);
        let reset_required = Arc::new(AtomicBool::new(false));
        let callback_reset = Arc::clone(&reset_required);
        let handler = move |result: notify::Result<Event>| {
            let reset = result.as_ref().map_or(true, |event| event.need_rescan());
            if reset {
                callback_reset.store(true, Ordering::Release);
            }
            if input_tx.try_send(()).is_err() {
                callback_reset.store(true, Ordering::Release);
            }
        };
        // `RecommendedWatcher` selects the platform-native backend (FSEvents on macOS, inotify
        // on Linux, ReadDirectoryChangesW on Windows) - push-based and idle-cost-free, unlike
        // `PollWatcher`, which re-stats the directory on a fixed timer for as long as any pane
        // displays it regardless of whether anything changed. A watch is only ever acquired for
        // a location whose listing already succeeded (see `DirectoryService::list`'s `?` on the
        // initial `list_all`), so this never runs against a location the OS hasn't already
        // granted access to.
        let mut watcher = notify::RecommendedWatcher::new(handler, notify::Config::default())
            .map_err(|error| watch_error(error, location))?;
        watcher
            .watch(&path, RecursiveMode::NonRecursive)
            .map_err(|error| watch_error(error, location))?;

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = cancellation.cancelled() => break,
                    signal = input_rx.recv() => {
                        if signal.is_none() {
                            break;
                        }
                        // Trailing-edge debounce: keep waiting while events still arrive, up to a
                        // bound, so a long burst (a large copy into the watched folder) costs one
                        // relist per window instead of one per quiet gap.
                        let burst_started = tokio::time::Instant::now();
                        loop {
                            tokio::time::sleep(WATCH_DEBOUNCE).await;
                            let mut more = false;
                            while input_rx.try_recv().is_ok() {
                                more = true;
                            }
                            if !more || burst_started.elapsed() >= WATCH_MAX_BURST {
                                break;
                            }
                        }
                        let change = if reset_required.swap(false, Ordering::AcqRel) {
                            ProviderChange::ResetRequired
                        } else {
                            ProviderChange::Changed
                        };
                        if output_tx.send(Ok(change)).await.is_err() {
                            break;
                        }
                    }
                }
            }
            drop(watcher);
        });

        Ok(Box::pin(stream::unfold(output_rx, |mut receiver| async {
            receiver.recv().await.map(|change| (change, receiver))
        })))
    }
}

async fn preserve_copy_metadata(
    source: &Path,
    temporary: &Path,
    location: &str,
) -> Result<(), VfsError> {
    let source = source.to_owned();
    let temporary = temporary.to_owned();
    let location = location.to_owned();
    tokio::task::spawn_blocking(move || {
        let metadata =
            std::fs::metadata(&source).map_err(|error| map_io_error(error, &location))?;
        let destination_file =
            open_for_metadata(&temporary).map_err(|error| map_io_error(error, &location))?;
        destination_file
            .set_times(
                std::fs::FileTimes::new()
                    .set_accessed(
                        metadata
                            .accessed()
                            .map_err(|error| map_io_error(error, &location))?,
                    )
                    .set_modified(
                        metadata
                            .modified()
                            .map_err(|error| map_io_error(error, &location))?,
                    ),
            )
            .map_err(|error| map_io_error(error, &location))?;
        extended_attributes::copy_and_report(&source, &destination_file, &temporary);
        destination_file
            .set_permissions(metadata.permissions())
            .map_err(|error| map_io_error(error, &location))
    })
    .await
    .map_err(|error| VfsError::Io {
        message: error.to_string(),
    })?
}

/// Opens a path for reading, tolerating directories.
///
/// `std::fs::File::open` issues a `CreateFileW` without `FILE_FLAG_BACKUP_SEMANTICS` on
/// Windows, which the OS rejects with access-denied for directory paths (unlike Unix, where
/// `open()` on a directory succeeds). Setting that flag lets us obtain a directory handle to
/// read/set its metadata, matching the Unix behavior `preserve_entry_metadata` relies on.
/// `fsync` of a published file and, on Unix, of the folder that names it. A link has no data of
/// its own to flush.
fn sync_to_disk(path: &Path) -> io::Result<()> {
    let metadata = std::fs::symlink_metadata(path)?;
    if metadata.is_file() {
        // Windows flushes only through a handle that may write.
        let synced = std::fs::OpenOptions::new()
            .read(true)
            .write(cfg!(windows))
            .open(path);
        match synced {
            Ok(file) => file.sync_all()?,
            // A read-only file cannot be opened for writing; it keeps the system's write-back.
            Err(error) if cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied => {}
            Err(error) => return Err(error),
        }
    }
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        std::fs::File::open(parent)?.sync_all()?;
    }
    Ok(())
}

/// A handle to read and set the metadata of the entry at `path` itself. A symbolic link there is
/// refused, so nothing is applied through it to whatever it points at.
fn open_for_metadata(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
            FILE_WRITE_ATTRIBUTES,
        };
        // GENERIC_READ (from `.read(true)`) lacks FILE_WRITE_ATTRIBUTES, which
        // `File::set_times` needs; request it explicitly via `access_mode`.
        options
            .access_mode(FILE_GENERIC_READ | FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    if file.metadata()?.file_type().is_symlink() {
        return Err(io::Error::other("a symbolic link stands in its place"));
    }
    Ok(file)
}

async fn preserve_entry_metadata(
    source: &Path,
    destination: &Path,
    location: &str,
) -> Result<(), VfsError> {
    let source = source.to_owned();
    let destination = destination.to_owned();
    let location = location.to_owned();
    tokio::task::spawn_blocking(move || {
        let metadata =
            std::fs::metadata(&source).map_err(|error| map_io_error(error, &location))?;
        let destination_file =
            open_for_metadata(&destination).map_err(|error| map_io_error(error, &location))?;
        destination_file
            .set_times(
                std::fs::FileTimes::new()
                    .set_accessed(
                        metadata
                            .accessed()
                            .map_err(|error| map_io_error(error, &location))?,
                    )
                    .set_modified(
                        metadata
                            .modified()
                            .map_err(|error| map_io_error(error, &location))?,
                    ),
            )
            .map_err(|error| map_io_error(error, &location))?;
        extended_attributes::copy_and_report(&source, &destination_file, &destination);
        destination_file
            .set_permissions(metadata.permissions())
            .map_err(|error| map_io_error(error, &location))?;
        Ok(())
    })
    .await
    .map_err(|error| VfsError::Io {
        message: error.to_string(),
    })?
}

#[cfg(unix)]
fn create_symlink(target: &Path, destination: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, destination)
}

#[cfg(windows)]
fn create_symlink(target: &Path, destination: &Path) -> io::Result<()> {
    if target.is_dir() {
        std::os::windows::fs::symlink_dir(target, destination)
    } else {
        std::os::windows::fs::symlink_file(target, destination)
    }
}

#[cfg(unix)]
fn create_typed_symlink(target: &Path, link: &Path, _target_is_directory: bool) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn create_typed_symlink(target: &Path, link: &Path, target_is_directory: bool) -> io::Result<()> {
    if target_is_directory {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}

#[cfg(windows)]
fn is_directory_link(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::FileTypeExt;
    metadata.file_type().is_symlink_dir()
}

#[cfg(not(windows))]
fn is_directory_link(_metadata: &std::fs::Metadata) -> bool {
    false
}

/// Synchronous core of [`LocalFileSystemProvider::list`], run inside one
/// `spawn_blocking` call instead of one `tokio::fs` async call per directory
/// entry. Each `tokio::fs` call (`next_entry`/`symlink_metadata`/`file_type`)
/// is its own blocking-thread-pool round trip with real scheduling overhead;
/// for a directory with tens of thousands of entries, thousands of
/// sequential per-entry round trips dominated listing time far more than the
/// separate round-trip-count fix in `fm-application::directory::list_all`
/// (task 0156) — even after that fix reduced a 20,000-entry directory to one
/// provider call, the per-entry async overhead alone still took ~37s in
/// testing. Batching the whole page into one blocking call using plain
/// `std::fs` brings that down to native `read_dir` speed.
///
/// Trade-off: cancellation can't be observed mid-scan any more (this
/// function has no way to check a `CancellationToken`) — acceptable since a
/// page this size now completes in well under a second; the caller still
/// checks cancellation before starting.
fn list_directory_page_sync(
    path: &Path,
    parent: &Location,
    offset: usize,
    page_size: usize,
) -> Result<DirectoryPage, VfsError> {
    let uri = &parent.uri;
    let mut directory = std::fs::read_dir(path).map_err(|error| map_io_error(error, uri))?;
    for _ in 0..offset {
        match directory.next() {
            Some(entry) => {
                entry.map_err(|error| map_io_error(error, uri))?;
            }
            None => return Ok(empty_page()),
        }
    }

    let mut entries = Vec::with_capacity(page_size.min(4096));
    // Continuation offsets count directory positions, not returned entries: an entry that
    // vanished between `readdir` and `stat` still occupied its slot.
    let mut consumed = 0usize;
    while consumed < page_size {
        let Some(entry) = directory.next() else {
            break;
        };
        consumed += 1;
        if let Some(summary) =
            summarize_listed_entry(entry.map_err(|error| map_io_error(error, uri))?, parent)?
        {
            entries.push(summary);
        }
    }
    let has_more = match directory.next() {
        Some(Ok(_)) => true,
        Some(Err(error)) => return Err(map_io_error(error, uri)),
        None => false,
    };
    let continuation_token = has_more.then(|| (offset + consumed).to_string());
    Ok(DirectoryPage {
        entries,
        total_known_entries: None,
        has_more,
        continuation_token,
    })
}

/// Summarises an entry returned by `read_dir`, skipping one that disappeared before it could be
/// inspected. Temp-file-then-rename writers (browsers, editors, `jq > out`) make this race routine
/// in busy folders; failing the whole listing for it left panes stale or in error.
///
/// An entry that exists but cannot be inspected right now (locked by a writer, denied by an
/// antivirus or cloud filter) is still listed, with unknown size and times, rather than failing
/// the folder: Downloads would not open until a rescan because of exactly such an entry. It is
/// listed, not hidden, so a copy of the folder still reports that item's own failure instead of
/// silently leaving it out.
fn summarize_listed_entry(
    entry: std::fs::DirEntry,
    parent: &Location,
) -> Result<Option<EntrySummary>, VfsError> {
    match summarize_entry_sync(&entry, parent) {
        Ok(summary) => Ok(Some(summary)),
        Err(VfsError::NotFound { .. }) => Ok(None),
        Err(
            VfsError::Locked { .. }
            | VfsError::PermissionDenied { .. }
            | VfsError::PrivilegeRequired { .. }
            | VfsError::Io { .. },
        ) => Ok(unreadable_entry_summary(&entry, parent)),
        Err(error) => Err(error),
    }
}

/// A listing row for an entry whose metadata could not be read. `None` when even its type is
/// unavailable or it vanished meanwhile.
fn unreadable_entry_summary(entry: &std::fs::DirEntry, parent: &Location) -> Option<EntrySummary> {
    let name = entry.file_name().into_string().ok()?;
    let location = parent.join(&name).ok()?;
    let file_type = entry.file_type().ok()?;
    let kind = if file_type.is_symlink() {
        EntryKind::Symlink
    } else if file_type.is_dir() {
        EntryKind::Directory
    } else {
        EntryKind::File
    };
    Some(EntrySummary {
        id: EntryId::from(Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            format!("local:{}", location.uri).as_bytes(),
        )),
        extension: Path::new(&name)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_owned),
        hidden: name.starts_with('.'),
        location,
        name,
        kind,
        size: None,
        modified_at: None,
        created_at: None,
        read_only: false,
        mime_type: None,
        icon_key: None,
        metadata_revision: 0,
        git_status: None,
        availability: None,
        cloud_provider: None,
    })
}

fn summarize_entry_sync(
    entry: &std::fs::DirEntry,
    parent: &Location,
) -> Result<EntrySummary, VfsError> {
    let name = entry
        .file_name()
        .into_string()
        .map_err(|_| VfsError::InvalidLocation {
            location: parent.uri.clone(),
        })?;
    let location = parent.join(&name).map_err(|_| invalid_location(parent))?;
    let metadata = std::fs::symlink_metadata(entry.path())
        .map_err(|error| map_io_error(error, &location.uri))?;
    let file_type = metadata.file_type();
    let kind = if is_link(&file_type, &metadata) {
        EntryKind::Symlink
    } else if file_type.is_dir() {
        if is_macos_app_bundle_sync(&name, &entry.path()) {
            EntryKind::File
        } else {
            EntryKind::Directory
        }
    } else {
        EntryKind::File
    };
    Ok(EntrySummary {
        id: stable_entry_id(&metadata, &location),
        location,
        extension: Path::new(&name)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_owned),
        hidden: is_hidden(&name, &metadata),
        name,
        kind,
        size: (kind == EntryKind::File).then_some(metadata.len()),
        modified_at: metadata.modified().ok().map(DateTime::<Utc>::from),
        created_at: metadata.created().ok().map(DateTime::<Utc>::from),
        read_only: is_read_only(&metadata),
        mime_type: None,
        icon_key: folder_link_icon_key(kind, &entry.path()),
        metadata_revision: 0,
        git_status: None,
        availability: availability::availability_of(&entry.path(), &metadata),
        cloud_provider: availability::cloud_provider_of(&entry.path(), &metadata),
    })
}

/// Marks a symlink whose target is a folder, so listings can draw it as a folder with a link
/// badge. Costs one `stat` per link; a dangling or unreadable link is left as a plain link.
fn folder_link_icon_key(kind: EntryKind, path: &Path) -> Option<String> {
    (kind == EntryKind::Symlink && std::fs::metadata(path).is_ok_and(|target| target.is_dir()))
        .then(|| FOLDER_LINK_ICON_KEY.to_owned())
}

async fn summarize_path(path: &Path, location: &Location) -> Result<EntrySummary, VfsError> {
    let name = location.name().map_err(|_| invalid_location(location))?;
    let metadata = tokio::fs::symlink_metadata(path)
        .await
        .map_err(|error| map_io_error(error, &location.uri))?;
    let file_type = metadata.file_type();
    let kind = if is_link(&file_type, &metadata) {
        EntryKind::Symlink
    } else if file_type.is_dir() {
        if is_macos_app_bundle(&name, path).await {
            EntryKind::File
        } else {
            EntryKind::Directory
        }
    } else {
        EntryKind::File
    };
    Ok(EntrySummary {
        id: stable_entry_id(&metadata, location),
        location: location.clone(),
        extension: Path::new(&name)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_owned),
        hidden: is_hidden(&name, &metadata),
        name,
        kind,
        size: (kind == EntryKind::File).then_some(metadata.len()),
        modified_at: metadata.modified().ok().map(DateTime::<Utc>::from),
        created_at: metadata.created().ok().map(DateTime::<Utc>::from),
        read_only: is_read_only(&metadata),
        mime_type: None,
        icon_key: folder_link_icon_key(kind, path),
        metadata_revision: 0,
        git_status: None,
        availability: availability::availability_of(path, &metadata),
        cloud_provider: availability::cloud_provider_of(path, &metadata),
    })
}

fn stable_entry_id(_metadata: &std::fs::Metadata, _location: &Location) -> EntryId {
    #[cfg(unix)]
    let identity = {
        use std::os::unix::fs::MetadataExt;
        format!("local:{}:{}", _metadata.dev(), _metadata.ino())
    };
    #[cfg(windows)]
    let identity = match _location
        .to_native_path()
        .ok()
        .and_then(|path| windows_file_identity(&path))
    {
        Some((volume, index)) => format!("local:{volume}:{index}"),
        None => format!("local:{}", _location.uri),
    };
    #[cfg(not(any(unix, windows)))]
    let identity = format!("local:{}", _location.uri);

    EntryId::from(Uuid::new_v5(&Uuid::NAMESPACE_URL, identity.as_bytes()))
}

/// Returns the host filesystem's stable volume and entry identities for a local location.
///
/// The values are opaque provider metadata used to prove that an enrolled semantic root moved
/// rather than that an unrelated directory appeared at the same path.
#[must_use]
pub fn stable_filesystem_identity(location: &Location) -> Option<(String, String)> {
    let path = location.to_native_path().ok()?;
    #[cfg(not(windows))]
    let metadata = std::fs::metadata(&path).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some((metadata.dev().to_string(), metadata.ino().to_string()))
    }
    #[cfg(windows)]
    {
        windows_file_identity(&path).map(|(volume, file)| (volume.to_string(), file.to_string()))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = metadata;
        None
    }
}

#[cfg(unix)]
fn same_device(
    left: &std::fs::Metadata,
    _left_path: &Path,
    right: &std::fs::Metadata,
    _right_path: &Path,
) -> bool {
    use std::os::unix::fs::MetadataExt;
    left.dev() == right.dev()
}

#[cfg(windows)]
fn same_device(
    _left: &std::fs::Metadata,
    left_path: &Path,
    _right: &std::fs::Metadata,
    right_path: &Path,
) -> bool {
    match (
        windows_file_identity(left_path),
        windows_file_identity(right_path),
    ) {
        (Some((left_volume, _)), Some((right_volume, _))) => left_volume == right_volume,
        _ => false,
    }
}

#[cfg(not(any(unix, windows)))]
fn same_device(
    _left: &std::fs::Metadata,
    _left_path: &Path,
    _right: &std::fs::Metadata,
    _right_path: &Path,
) -> bool {
    false
}

/// Queries the volume serial number and file index for a path via the raw Win32 API,
/// since `std::os::windows::fs::MetadataExt::{volume_serial_number,file_index}` are
/// gated behind the unstable `windows_by_handle` feature (rust-lang/rust#63010).
#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_file_identity(path: &Path) -> Option<(u32, u64)> {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let identity = windows_handle_identity(handle);
        CloseHandle(handle);
        identity
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn windows_handle_identity(handle: std::os::windows::io::RawHandle) -> Option<(u32, u64)> {
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The caller holds a live file handle for the duration of this call.
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        return None;
    }
    let file_index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Some((info.dwVolumeSerialNumber, file_index))
}

fn watch_error(error: notify::Error, location: &Location) -> VfsError {
    VfsError::Io {
        message: format!("{}: {error}", location.uri),
    }
}

#[cfg(windows)]
fn is_link(file_type: &std::fs::FileType, metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    file_type.is_symlink() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link(file_type: &std::fs::FileType, _metadata: &std::fs::Metadata) -> bool {
    file_type.is_symlink()
}

/// Whether a directory is a macOS application bundle, shown as a single
/// opaque item rather than an enterable directory (specification §23).
///
/// A directory qualifies when its name ends in `.app` and it contains a
/// `Contents` subdirectory, matching Finder's own bundle heuristic closely
/// enough for listing purposes without needing `NSBundle` (kept as a plain
/// filesystem check here rather than routed through `fm-platform`: crate
/// layering places `fm-vfs-local` and `fm-platform-macos` in the same layer,
/// so `fm-vfs-local` may not depend on it).
#[cfg(target_os = "macos")]
async fn is_macos_app_bundle(name: &str, path: &Path) -> bool {
    name.to_ascii_lowercase().ends_with(".app")
        && tokio::fs::metadata(path.join("Contents"))
            .await
            .is_ok_and(|metadata| metadata.is_dir())
}

#[cfg(not(target_os = "macos"))]
async fn is_macos_app_bundle(_name: &str, _path: &Path) -> bool {
    false
}

/// Sync sibling of [`is_macos_app_bundle`] for use inside
/// [`list_directory_page_sync`]'s `spawn_blocking` closure.
#[cfg(target_os = "macos")]
fn is_macos_app_bundle_sync(name: &str, path: &Path) -> bool {
    name.to_ascii_lowercase().ends_with(".app")
        && std::fs::metadata(path.join("Contents")).is_ok_and(|metadata| metadata.is_dir())
}

#[cfg(not(target_os = "macos"))]
fn is_macos_app_bundle_sync(_name: &str, _path: &Path) -> bool {
    false
}

fn decode_token(token: Option<&str>, location: &Location) -> Result<usize, VfsError> {
    token.map_or(Ok(0), |value| {
        value.parse().map_err(|_| invalid_location(location))
    })
}

fn empty_page() -> DirectoryPage {
    DirectoryPage {
        entries: Vec::new(),
        total_known_entries: None,
        has_more: false,
        continuation_token: None,
    }
}

fn permissions(metadata: &std::fs::Metadata) -> PermissionsInfo {
    PermissionsInfo {
        readable: true,
        writable: !is_read_only(metadata),
        executable: executable(metadata),
        unix_mode: unix_mode(metadata),
    }
}

/// POSIX owner/group, reported as the raw numeric uid/gid (no `std`-only API resolves them to
/// names without an extra dependency, so this mirrors what `ls -n` shows).
#[cfg(unix)]
fn ownership(metadata: &std::fs::Metadata) -> Option<OwnershipInfo> {
    use std::os::unix::fs::MetadataExt;
    Some(OwnershipInfo {
        owner: Some(metadata.uid().to_string()),
        group: Some(metadata.gid().to_string()),
    })
}

#[cfg(not(unix))]
fn ownership(_metadata: &std::fs::Metadata) -> Option<OwnershipInfo> {
    None
}

/// Windows sets `FILE_ATTRIBUTE_READONLY` on directories to flag folder customisation rather than
/// write protection, so honouring it there would wrongly block renaming ordinary folders.
#[cfg(windows)]
fn is_read_only(metadata: &std::fs::Metadata) -> bool {
    !metadata.is_dir() && metadata.permissions().readonly()
}

#[cfg(not(windows))]
fn is_read_only(metadata: &std::fs::Metadata) -> bool {
    metadata.permissions().readonly()
}

#[cfg(unix)]
fn executable(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_metadata: &std::fs::Metadata) -> bool {
    false
}

#[cfg(unix)]
fn unix_mode(metadata: &std::fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(metadata.permissions().mode())
}

#[cfg(not(unix))]
fn unix_mode(_metadata: &std::fs::Metadata) -> Option<u32> {
    None
}

#[cfg(windows)]
fn is_hidden(name: &str, metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    // System entries are hidden by Explorer's own default too, so they follow
    // the hidden-file setting rather than always being listed (task 0060).
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
    name.starts_with('.')
        || metadata.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _metadata: &std::fs::Metadata) -> bool {
    name.starts_with('.')
}

fn invalid_location(location: &Location) -> VfsError {
    VfsError::InvalidLocation {
        location: location.uri.clone(),
    }
}

fn validate_directory_name(name: &str) -> Result<(), VfsError> {
    fm_domain::location::validate_name(name).map_err(|e| match e {
        fm_domain::LocationError::EmptySegment => VfsError::EmptyName,
        fm_domain::LocationError::InvalidName(msg) => {
            if msg.contains('/') || msg.contains('\\') || msg == "." || msg == ".." {
                VfsError::PathTraversalName
            } else {
                VfsError::InvalidNameCharacters
            }
        }
        fm_domain::LocationError::NullByte => VfsError::InvalidNameCharacters,
        fm_domain::LocationError::ReservedWindowsName(_) => VfsError::ReservedName,
        _ => VfsError::InvalidNameCharacters,
    })?;
    // Additional Windows-specific validation beyond what domain layer covers
    #[cfg(windows)]
    if name.chars().any(|c| "<>:\"|?*".contains(c)) {
        return Err(VfsError::InvalidNameCharacters);
    }
    Ok(())
}

// A single exclusive rename publishes the completed file and consumes its private name.
#[cfg(any(target_os = "linux", target_vendor = "apple"))]
fn rename_copy_exclusive(source: &Path, destination: &Path) -> std::io::Result<bool> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;
    match renameat_with(CWD, source, CWD, destination, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(true),
        Err(Errno::NOSYS | Errno::INVAL | Errno::NOTSUP) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn rename_copy_exclusive(_source: &Path, _destination: &Path) -> std::io::Result<bool> {
    Ok(false)
}

fn map_io_error(error: io::Error, location: &str) -> VfsError {
    if is_locked_error(&error) {
        return VfsError::Locked {
            location: location.to_owned(),
        };
    }
    if is_privilege_error(&error) {
        return VfsError::PrivilegeRequired {
            location: location.to_owned(),
        };
    }
    match error.kind() {
        io::ErrorKind::NotFound => VfsError::NotFound {
            location: location.to_owned(),
        },
        io::ErrorKind::PermissionDenied => VfsError::PermissionDenied {
            location: location.to_owned(),
        },
        io::ErrorKind::StorageFull => VfsError::InsufficientSpace {
            available: None,
            required: None,
        },
        io::ErrorKind::AlreadyExists => VfsError::AlreadyExists {
            location: location.to_owned(),
        },
        io::ErrorKind::NotADirectory => VfsError::NotADirectory {
            location: location.to_owned(),
        },
        _ => VfsError::Io {
            message: error.to_string(),
        },
    }
}

#[cfg(all(test, windows))]
mod windows_error_tests {
    use super::map_io_error;
    use fm_vfs::VfsError;
    use std::io;

    #[test]
    fn sharing_violation_maps_to_locked_error() {
        let error = map_io_error(io::Error::from_raw_os_error(32), "file:///locked.txt");
        assert!(matches!(error, VfsError::Locked { .. }));
        assert_eq!(error.code(), "locked");
    }
}

/// Windows reports a file another process holds open without sharing as
/// `ERROR_SHARING_VIOLATION`/`ERROR_LOCK_VIOLATION`, which `io::ErrorKind`
/// still flattens into `Uncategorized` (task 0060).
#[cfg(windows)]
fn is_locked_error(error: &io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    const ERROR_LOCK_VIOLATION: i32 = 33;
    matches!(
        error.raw_os_error(),
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
    )
}

#[cfg(not(windows))]
fn is_locked_error(_error: &io::Error) -> bool {
    false
}

/// `ERROR_PRIVILEGE_NOT_HELD`: Windows symbolic links need Developer Mode or
/// `SeCreateSymbolicLinkPrivilege`.
#[cfg(windows)]
fn is_privilege_error(error: &io::Error) -> bool {
    const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;
    error.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD)
}

#[cfg(not(windows))]
fn is_privilege_error(_error: &io::Error) -> bool {
    false
}

fn unsupported<T>(capability: ProviderCapabilities) -> Result<T, VfsError> {
    Err(VfsError::UnsupportedCapability { capability })
}

#[cfg(test)]
mod listing_race_tests {
    use super::*;

    #[test]
    fn an_entry_that_vanishes_before_it_is_inspected_does_not_fail_the_listing() {
        let root = tempfile::tempdir().expect("temp dir");
        std::fs::write(root.path().join("stays.txt"), b"x").expect("fixture");
        std::fs::write(root.path().join("vanishes.tmp"), b"x").expect("fixture");
        let parent = Location::from_native_path(root.path()).expect("location");
        // `read_dir` has already yielded both entries when the temp file is renamed away.
        let entries: Vec<_> = std::fs::read_dir(root.path())
            .expect("read_dir")
            .collect::<Result<_, _>>()
            .expect("entries");
        std::fs::remove_file(root.path().join("vanishes.tmp")).expect("remove");

        let summaries: Vec<_> = entries
            .into_iter()
            .filter_map(|entry| {
                summarize_listed_entry(entry, &parent).expect("must tolerate ENOENT")
            })
            .collect();

        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].name, "stays.txt");
    }

    #[test]
    fn an_entry_that_cannot_be_inspected_is_listed_with_unknown_metadata() {
        let root = tempfile::tempdir().expect("temp dir");
        std::fs::write(root.path().join("locked.bin"), b"x").expect("fixture");
        std::fs::create_dir(root.path().join("folder")).expect("fixture");
        let parent = Location::from_native_path(root.path()).expect("location");

        let mut rows: Vec<_> = std::fs::read_dir(root.path())
            .expect("read_dir")
            .map(|entry| {
                unreadable_entry_summary(&entry.expect("entry"), &parent).expect("degraded row")
            })
            .collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));

        assert_eq!(rows[0].name, "folder");
        assert_eq!(rows[0].kind, EntryKind::Directory);
        assert_eq!(rows[1].name, "locked.bin");
        assert_eq!(rows[1].kind, EntryKind::File);
        assert_eq!((rows[1].size, rows[1].modified_at), (None, None));
        assert_ne!(rows[0].id, rows[1].id);
    }

    #[test]
    fn continuation_offsets_count_skipped_entries() {
        let root = tempfile::tempdir().expect("temp dir");
        for index in 0..10 {
            std::fs::write(root.path().join(format!("f{index}")), b"x").expect("fixture");
        }
        let parent = Location::from_native_path(root.path()).expect("location");
        let first = list_directory_page_sync(root.path(), &parent, 0, 4).expect("page");
        let token = first.continuation_token.expect("more pages");
        assert_eq!(token, "4");
        let rest = list_directory_page_sync(root.path(), &parent, 4, 100).expect("page");
        assert_eq!(first.entries.len() + rest.entries.len(), 10);
    }
}

/// Opens `path` so reading it comes from the disk and not from the page cache the write filled
/// (task 0495). Best effort: a platform or filesystem that refuses the hint still reads the file.
///
/// - macOS: `F_NOCACHE` on the descriptor, after `fsync` so the data is on the disk to be read.
/// - Linux: `fsync`, then `posix_fadvise(DONTNEED)` drops the now clean cached pages.
/// - Elsewhere (Windows): only the `fsync`; `FILE_FLAG_NO_BUFFERING` needs sector-aligned buffers,
///   which a generic reader cannot give.
fn open_uncached(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    let file = std::fs::File::open(path)?;
    // Reading needs no write handle, but flushing does on some systems: a failed flush only
    // means the cache is not bypassed.
    if let Ok(writable) = std::fs::OpenOptions::new().write(true).open(path) {
        let _ = writable.sync_all();
    }
    #[cfg(target_vendor = "apple")]
    {
        let _ = rustix::fs::fcntl_nocache(&file, true);
    }
    #[cfg(target_os = "linux")]
    {
        let _ = rustix::fs::fadvise(&file, 0, None, rustix::fs::Advice::DontNeed);
    }
    Ok(file)
}

#[cfg(test)]
mod uncached_read_tests {
    use super::*;

    #[tokio::test]
    async fn reading_a_copy_back_for_verification_returns_its_bytes() {
        let root = tempfile::tempdir().expect("temp dir");
        let path = root.path().join("copy.bin");
        let content: Vec<u8> = (0..300_000_u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(&path, &content).expect("fixture");
        let provider = LocalFileSystemProvider::new();
        let entry = EntryRef {
            id: EntryId::new(),
            location: Location::from_native_path(&path).expect("location"),
        };
        let mut reader = provider
            .open_read_for_verification(&entry, CancellationToken::new())
            .await
            .expect("opens");
        let mut read = Vec::new();
        reader.read_to_end(&mut read).await.expect("reads");
        assert_eq!(read, content);
    }

    #[tokio::test]
    async fn a_missing_copy_is_not_found_when_read_back() {
        let root = tempfile::tempdir().expect("temp dir");
        let entry = EntryRef {
            id: EntryId::new(),
            location: Location::from_native_path(&root.path().join("gone")).expect("location"),
        };
        let error = LocalFileSystemProvider::new()
            .open_read_for_verification(&entry, CancellationToken::new())
            .await
            .err()
            .expect("fails");
        assert!(matches!(error, VfsError::NotFound { .. }));
    }
}
