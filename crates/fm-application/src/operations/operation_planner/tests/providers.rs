//! Instrumented test providers shared by the copy tests.

use super::*;

/// Fake destination provider that gates `open_write` on cancellation
/// instead of racing a poll loop against a real OS copy call (see
/// `cancelling_after_the_private_partial_exists_discards_it_and_reports_cancelled`).
pub(super) struct GatedDestinationProvider {
    /// Signals the partial destination's path once it exists on disk.
    pub(super) partial_ready: Mutex<Option<tokio::sync::oneshot::Sender<PathBuf>>>,
    /// Records whether `discard_copy` ran.
    pub(super) discard_called: AtomicBool,
    pub(super) available_bytes: Option<u64>,
}

#[async_trait]
impl FileSystemProvider for GatedDestinationProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("gated-destination-test-double")
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::WRITE
    }

    async fn inspect(
        &self,
        entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_domain::EntrySummary, fm_vfs::VfsError> {
        let path = entry.location.to_native_path().expect("native path");
        let metadata =
            tokio::fs::metadata(&path)
                .await
                .map_err(|error| fm_vfs::VfsError::NotFound {
                    location: error.to_string(),
                })?;
        Ok(fm_domain::EntrySummary {
            id: entry.id,
            location: entry.location.clone(),
            name: entry.location.name().unwrap_or_default(),
            kind: if metadata.is_dir() {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            size: Some(metadata.len()),
            modified_at: None,
            created_at: None,
            hidden: false,
            read_only: false,
            extension: None,
            mime_type: None,
            icon_key: None,
            metadata_revision: 0,
            git_status: None,
            availability: None,
            cloud_provider: None,
        })
    }

    async fn list(
        &self,
        _location: &Location,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::DirectoryPage, fm_vfs::VfsError> {
        unreachable!("this test never lists the destination")
    }

    async fn metadata(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_domain::EntryMetadata, fm_vfs::VfsError> {
        unreachable!("this test never reads destination metadata")
    }

    async fn create_directory(
        &self,
        _location: &Location,
        _name: &str,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test copies a file, not a directory")
    }

    async fn rename(
        &self,
        _source: &EntryRef,
        _destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test never renames on the destination")
    }

    async fn remove(
        &self,
        _entry: &EntryRef,
        _options: RemoveOptions,
        _cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        unreachable!("this test never removes an existing destination entry")
    }

    async fn open_read(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, fm_vfs::VfsError> {
        unreachable!("this provider is only ever used as a copy destination")
    }

    async fn open_write(
        &self,
        destination: &Location,
        _options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, fm_vfs::VfsError> {
        // Write a real private partial file before gating, so the test
        // can observe it on disk.
        let path = destination.to_native_path().expect("native temp path");
        tokio::fs::write(&path, b"private partial bytes")
            .await
            .expect("write private partial");
        if let Some(sender) = self
            .partial_ready
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            let _ = sender.send(path);
        }
        // Only cancellation resolves this call: no poll loop, no race.
        cancellation.cancelled().await;
        Err(fm_vfs::VfsError::Cancelled)
    }

    async fn available_space(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<Option<u64>, fm_vfs::VfsError> {
        Ok(self.available_bytes)
    }

    async fn discard_copy(
        &self,
        temporary: &Location,
        _cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        self.discard_called.store(true, Ordering::SeqCst);
        let path = temporary.to_native_path().expect("native temp path");
        let _ = tokio::fs::remove_file(&path).await;
        Ok(())
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, fm_vfs::VfsError> {
        unreachable!("this test never watches the destination")
    }
}

/// Fake destination provider recording the `expected_size` it was
/// called with, and panicking if the unknown-size `open_write` is ever
/// called instead - proving `copy_file` routes an already-known source
/// size through `open_write_sized` (task 0110).
pub(super) struct SizeRecordingDestinationProvider {
    pub(super) recorded_expected_size: Mutex<Option<u64>>,
}

#[async_trait]
impl FileSystemProvider for SizeRecordingDestinationProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("size-recording-test-double")
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::WRITE
    }

    async fn list(
        &self,
        _location: &Location,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::DirectoryPage, fm_vfs::VfsError> {
        unreachable!("this test never lists the destination")
    }

    async fn metadata(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_domain::EntryMetadata, fm_vfs::VfsError> {
        unreachable!("this test never reads destination metadata")
    }

    async fn create_directory(
        &self,
        _location: &Location,
        _name: &str,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test copies a file, not a directory")
    }

    async fn rename(
        &self,
        _source: &EntryRef,
        _destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test never renames on the destination")
    }

    async fn remove(
        &self,
        _entry: &EntryRef,
        _options: RemoveOptions,
        _cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        unreachable!("this test never removes an existing destination entry")
    }

    async fn open_read(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, fm_vfs::VfsError> {
        unreachable!("this provider is only ever used as a copy destination")
    }

    async fn open_write(
        &self,
        _destination: &Location,
        _options: WriteOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, fm_vfs::VfsError> {
        unreachable!(
            "copy_file must route an already-known source size through open_write_sized, never the unknown-size open_write"
        )
    }

    async fn open_write_sized(
        &self,
        _destination: &Location,
        _options: WriteOptions,
        expected_size: u64,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, fm_vfs::VfsError> {
        *self
            .recorded_expected_size
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(expected_size);
        Ok(Box::pin(tokio::io::sink()))
    }

    async fn commit_copy(
        &self,
        _source: &EntryRef,
        _temporary: &Location,
        destination: &Location,
        _options: CopyCommitOptions,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        Ok(EntryRef {
            id: EntryId::new(),
            location: destination.clone(),
        })
    }

    async fn discard_copy(
        &self,
        _temporary: &Location,
        _cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        Ok(())
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, fm_vfs::VfsError> {
        unreachable!("this test never watches the destination")
    }
}

/// Source provider that reports `EntrySummary`/reads bytes directly
/// from disk (so a size mutation between planning and execution is
/// genuinely observed) and counts every `file_size` call it receives.
pub(super) struct CountingSourceProvider {
    pub(super) file_size_calls: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl FileSystemProvider for CountingSourceProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("counting-source-test-double")
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::READ
    }

    async fn list(
        &self,
        _location: &Location,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::DirectoryPage, fm_vfs::VfsError> {
        unreachable!("this test copies a single file, never lists")
    }

    async fn metadata(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_domain::EntryMetadata, fm_vfs::VfsError> {
        unreachable!("this test never reads extended metadata")
    }

    async fn inspect(
        &self,
        entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_domain::EntrySummary, fm_vfs::VfsError> {
        let path = entry.location.to_native_path().expect("native path");
        let metadata = tokio::fs::metadata(&path)
            .await
            .map_err(|error| fm_vfs::VfsError::Io {
                message: error.to_string(),
            })?;
        Ok(fm_domain::EntrySummary {
            id: entry.id,
            location: entry.location.clone(),
            name: entry.location.name().unwrap_or_default(),
            kind: EntryKind::File,
            size: Some(metadata.len()),
            modified_at: None,
            created_at: None,
            hidden: false,
            read_only: false,
            extension: None,
            mime_type: None,
            icon_key: None,
            metadata_revision: 0,
            git_status: None,
            availability: None,
            cloud_provider: None,
        })
    }

    async fn file_size(
        &self,
        entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<u64, fm_vfs::VfsError> {
        self.file_size_calls.fetch_add(1, Ordering::SeqCst);
        let path = entry.location.to_native_path().expect("native path");
        let metadata = tokio::fs::metadata(&path)
            .await
            .map_err(|error| fm_vfs::VfsError::Io {
                message: error.to_string(),
            })?;
        Ok(metadata.len())
    }

    async fn create_directory(
        &self,
        _location: &Location,
        _name: &str,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test never creates a directory on the source")
    }

    async fn rename(
        &self,
        _source: &EntryRef,
        _destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test never renames the source")
    }

    async fn remove(
        &self,
        _entry: &EntryRef,
        _options: RemoveOptions,
        _cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        unreachable!("this test never removes the source")
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, fm_vfs::VfsError> {
        let path = entry.location.to_native_path().expect("native path");
        let file = tokio::fs::File::open(&path)
            .await
            .map_err(|error| fm_vfs::VfsError::Io {
                message: error.to_string(),
            })?;
        Ok(Box::pin(file))
    }

    async fn open_write(
        &self,
        _destination: &Location,
        _options: WriteOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, fm_vfs::VfsError> {
        unreachable!("this provider is only ever used as a copy source")
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, fm_vfs::VfsError> {
        unreachable!("this test never watches the source")
    }
}

/// Source provider whose first read serves the real bytes (the copy) and whose later
/// reads (the verification) serve something else, so a verified copy can be made to
/// mismatch. Task 0302.
pub(super) struct ChangingSourceProvider {
    pub(super) opens: std::sync::atomic::AtomicUsize,
    pub(super) later_reads: LaterReads,
}

#[derive(Clone, Copy)]
pub(super) enum LaterReads {
    FlippedLastByte,
    /// Access is refused from the second read on.
    Refused,
}

#[async_trait]
impl FileSystemProvider for ChangingSourceProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("changing-source-test-double")
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::READ
    }

    async fn list(
        &self,
        _location: &Location,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::DirectoryPage, fm_vfs::VfsError> {
        unreachable!("this test copies a single file, never lists")
    }

    async fn metadata(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_domain::EntryMetadata, fm_vfs::VfsError> {
        unreachable!("this test never reads extended metadata")
    }

    async fn inspect(
        &self,
        entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_domain::EntrySummary, fm_vfs::VfsError> {
        let path = entry.location.to_native_path().expect("native path");
        let metadata = tokio::fs::metadata(&path)
            .await
            .map_err(|error| fm_vfs::VfsError::Io {
                message: error.to_string(),
            })?;
        Ok(fm_domain::EntrySummary {
            id: entry.id,
            location: entry.location.clone(),
            name: entry.location.name().unwrap_or_default(),
            kind: EntryKind::File,
            size: Some(metadata.len()),
            modified_at: None,
            created_at: None,
            hidden: false,
            read_only: false,
            extension: None,
            mime_type: None,
            icon_key: None,
            metadata_revision: 0,
            git_status: None,
            availability: None,
            cloud_provider: None,
        })
    }

    async fn file_size(
        &self,
        entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<u64, fm_vfs::VfsError> {
        let path = entry.location.to_native_path().expect("native path");
        let metadata = tokio::fs::metadata(&path)
            .await
            .map_err(|error| fm_vfs::VfsError::Io {
                message: error.to_string(),
            })?;
        Ok(metadata.len())
    }

    async fn create_directory(
        &self,
        _location: &Location,
        _name: &str,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test never creates a directory on the source")
    }

    async fn rename(
        &self,
        _source: &EntryRef,
        _destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test never renames the source")
    }

    async fn remove(
        &self,
        _entry: &EntryRef,
        _options: RemoveOptions,
        _cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        unreachable!("this test never removes the source")
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, fm_vfs::VfsError> {
        if matches!(self.later_reads, LaterReads::Refused)
            && self.opens.load(std::sync::atomic::Ordering::SeqCst) > 0
        {
            return Err(fm_vfs::VfsError::PermissionDenied {
                location: entry.location.uri.clone(),
            });
        }
        let path = entry.location.to_native_path().expect("native path");
        let mut bytes = tokio::fs::read(&path)
            .await
            .map_err(|error| fm_vfs::VfsError::Io {
                message: error.to_string(),
            })?;
        if self.opens.fetch_add(1, Ordering::SeqCst) > 0 {
            match self.later_reads {
                LaterReads::Refused => {}
                LaterReads::FlippedLastByte => {
                    if let Some(last) = bytes.last_mut() {
                        *last ^= 0xFF;
                    }
                }
            }
        }
        Ok(Box::pin(std::io::Cursor::new(bytes)))
    }

    async fn open_write(
        &self,
        _destination: &Location,
        _options: WriteOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, fm_vfs::VfsError> {
        unreachable!("this provider is only ever used as a copy source")
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, fm_vfs::VfsError> {
        unreachable!("this test never watches the source")
    }
}

/// Source provider identical to [`CountingSourceProvider`] except it
/// never overrides `file_size` at all, inheriting
/// `FileSystemProvider::file_size`'s default
/// (`UnsupportedCapability`) - simulating a provider that genuinely
/// cannot report a size.
pub(super) struct NoFileSizeSourceProvider;

#[async_trait]
impl FileSystemProvider for NoFileSizeSourceProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("no-file-size-source-test-double")
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::READ
    }

    async fn list(
        &self,
        _location: &Location,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::DirectoryPage, fm_vfs::VfsError> {
        unreachable!("this test copies a single file, never lists")
    }

    async fn metadata(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_domain::EntryMetadata, fm_vfs::VfsError> {
        unreachable!("this test never reads extended metadata")
    }

    async fn inspect(
        &self,
        entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_domain::EntrySummary, fm_vfs::VfsError> {
        let path = entry.location.to_native_path().expect("native path");
        let metadata = tokio::fs::metadata(&path)
            .await
            .map_err(|error| fm_vfs::VfsError::Io {
                message: error.to_string(),
            })?;
        Ok(fm_domain::EntrySummary {
            id: entry.id,
            location: entry.location.clone(),
            name: entry.location.name().unwrap_or_default(),
            kind: EntryKind::File,
            size: Some(metadata.len()),
            modified_at: None,
            created_at: None,
            hidden: false,
            read_only: false,
            extension: None,
            mime_type: None,
            icon_key: None,
            metadata_revision: 0,
            git_status: None,
            availability: None,
            cloud_provider: None,
        })
    }

    // `file_size` deliberately not overridden - inherits the
    // `UnsupportedCapability` default.

    async fn create_directory(
        &self,
        _location: &Location,
        _name: &str,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test never creates a directory on the source")
    }

    async fn rename(
        &self,
        _source: &EntryRef,
        _destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test never renames the source")
    }

    async fn remove(
        &self,
        _entry: &EntryRef,
        _options: RemoveOptions,
        _cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        unreachable!("this test never removes the source")
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, fm_vfs::VfsError> {
        let path = entry.location.to_native_path().expect("native path");
        let file = tokio::fs::File::open(&path)
            .await
            .map_err(|error| fm_vfs::VfsError::Io {
                message: error.to_string(),
            })?;
        Ok(Box::pin(file))
    }

    async fn open_write(
        &self,
        _destination: &Location,
        _options: WriteOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, fm_vfs::VfsError> {
        unreachable!("this provider is only ever used as a copy source")
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, fm_vfs::VfsError> {
        unreachable!("this test never watches the source")
    }
}

/// Destination provider with a real `open_write` (counted) but an
/// `open_write_sized` that panics if ever called - proving `copy_file`
/// never routes through the sized path for a destination that has no
/// use for a declared size, or when a size could not be obtained.
pub(super) struct OpenWriteOnlyDestinationProvider {
    pub(super) open_write_calls: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl FileSystemProvider for OpenWriteOnlyDestinationProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("open-write-only-test-double")
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::WRITE
    }

    async fn list(
        &self,
        _location: &Location,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::DirectoryPage, fm_vfs::VfsError> {
        unreachable!("this test never lists the destination")
    }

    async fn metadata(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_domain::EntryMetadata, fm_vfs::VfsError> {
        unreachable!("this test never reads destination metadata")
    }

    async fn create_directory(
        &self,
        _location: &Location,
        _name: &str,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test copies a file, not a directory")
    }

    async fn rename(
        &self,
        _source: &EntryRef,
        _destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        unreachable!("this test never renames on the destination")
    }

    async fn remove(
        &self,
        _entry: &EntryRef,
        _options: RemoveOptions,
        _cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        unreachable!("this test never removes an existing destination entry")
    }

    async fn open_read(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, fm_vfs::VfsError> {
        unreachable!("this provider is only ever used as a copy destination")
    }

    async fn open_write(
        &self,
        _destination: &Location,
        _options: WriteOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, fm_vfs::VfsError> {
        self.open_write_calls.fetch_add(1, Ordering::SeqCst);
        Ok(Box::pin(tokio::io::sink()))
    }

    async fn open_write_sized(
        &self,
        _destination: &Location,
        _options: WriteOptions,
        _expected_size: u64,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, fm_vfs::VfsError> {
        unreachable!(
            "open_write_sized must never be called when the destination is not resumable, \
             or when file_size could not be obtained"
        )
    }

    async fn commit_copy(
        &self,
        _source: &EntryRef,
        _temporary: &Location,
        destination: &Location,
        _options: CopyCommitOptions,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        Ok(EntryRef {
            id: EntryId::new(),
            location: destination.clone(),
        })
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, fm_vfs::VfsError> {
        unreachable!("this test never watches the destination")
    }
}

/// What a [`ReadBackDestinationProvider`] does when its copy is read back.
#[derive(Clone, Copy)]
pub(super) enum ReadBack {
    /// Serves the bytes with the last one flipped, as a disk that stored them wrongly would.
    FlippedLastByte,
    /// Refuses to be read.
    Unsupported,
    /// Cannot be read back but reports a true SHA-256 of what it stored (task 0495).
    TrueHashOnly,
    /// Reports a SHA-256 that is not the copy's and serves its bytes with the last one flipped.
    WrongHashAndFlippedBytes,
    /// Reads back faithfully but refuses to be given a modification time (task 0494).
    RefusesModifiedTime,
}

/// A local destination whose read-back misbehaves, so verification of the copy (task 0495) can
/// be made to fail or to be impossible. Everything else is the real local provider.
pub(super) struct ReadBackDestinationProvider {
    pub(super) inner: fm_vfs_local::LocalFileSystemProvider,
    pub(super) mode: ReadBack,
}

#[async_trait]
impl FileSystemProvider for ReadBackDestinationProvider {
    fn id(&self) -> ProviderId {
        self.inner.id()
    }

    fn capabilities(&self) -> ProviderCapabilities {
        self.inner.capabilities()
    }

    async fn list(
        &self,
        location: &Location,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::DirectoryPage, fm_vfs::VfsError> {
        self.inner.list(location, options, cancellation).await
    }

    async fn metadata(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_domain::EntryMetadata, fm_vfs::VfsError> {
        self.inner.metadata(entry, cancellation).await
    }

    async fn inspect(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_domain::EntrySummary, fm_vfs::VfsError> {
        self.inner.inspect(entry, cancellation).await
    }

    async fn create_directory(
        &self,
        location: &Location,
        name: &str,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        self.inner
            .create_directory(location, name, cancellation)
            .await
    }

    async fn rename(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        self.inner.rename(source, destination, cancellation).await
    }

    async fn remove(
        &self,
        entry: &EntryRef,
        options: RemoveOptions,
        cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        self.inner.remove(entry, options, cancellation).await
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, fm_vfs::VfsError> {
        match self.mode {
            ReadBack::RefusesModifiedTime => self.inner.open_read(entry, cancellation).await,
            ReadBack::Unsupported | ReadBack::TrueHashOnly => {
                Err(fm_vfs::VfsError::UnsupportedCapability {
                    capability: ProviderCapabilities::READ,
                })
            }
            ReadBack::FlippedLastByte | ReadBack::WrongHashAndFlippedBytes => {
                let path = entry.location.to_native_path().expect("native path");
                let _ = cancellation;
                let mut bytes =
                    tokio::fs::read(&path)
                        .await
                        .map_err(|error| fm_vfs::VfsError::Io {
                            message: error.to_string(),
                        })?;
                if let Some(last) = bytes.last_mut() {
                    *last ^= 0xFF;
                }
                Ok(Box::pin(std::io::Cursor::new(bytes)))
            }
        }
    }

    fn native_hash_algorithms(&self) -> &'static [fm_vfs::HashAlgorithm] {
        match self.mode {
            ReadBack::TrueHashOnly | ReadBack::WrongHashAndFlippedBytes => {
                &[fm_vfs::HashAlgorithm::Sha256]
            }
            ReadBack::FlippedLastByte | ReadBack::Unsupported | ReadBack::RefusesModifiedTime => {
                &[]
            }
        }
    }

    async fn native_hash(
        &self,
        file: &Location,
        _cancellation: CancellationToken,
    ) -> Result<Option<fm_vfs::NativeHash>, fm_vfs::VfsError> {
        use sha2::Digest as _;
        let path = file.to_native_path().expect("native path");
        let mut bytes = tokio::fs::read(&path)
            .await
            .map_err(|error| fm_vfs::VfsError::Io {
                message: error.to_string(),
            })?;
        match self.mode {
            ReadBack::TrueHashOnly => {}
            ReadBack::WrongHashAndFlippedBytes => bytes.push(0),
            ReadBack::FlippedLastByte | ReadBack::Unsupported | ReadBack::RefusesModifiedTime => {
                return Ok(None);
            }
        }
        Ok(Some(fm_vfs::NativeHash {
            algorithm: fm_vfs::HashAlgorithm::Sha256,
            value: sha2::Sha256::digest(&bytes).to_vec(),
        }))
    }

    async fn set_modified_time(
        &self,
        entry: &EntryRef,
        _modified_unix_seconds: i64,
        _cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        match self.mode {
            ReadBack::RefusesModifiedTime => Err(fm_vfs::VfsError::PermissionDenied {
                location: entry.location.uri.clone(),
            }),
            _ => Err(fm_vfs::VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::SET_TIMESTAMPS,
            }),
        }
    }

    async fn open_write(
        &self,
        destination: &Location,
        options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, fm_vfs::VfsError> {
        self.inner
            .open_write(destination, options, cancellation)
            .await
    }

    async fn commit_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        destination: &Location,
        options: fm_vfs::CopyCommitOptions,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, fm_vfs::VfsError> {
        self.inner
            .commit_copy(source, temporary, destination, options, cancellation)
            .await
    }

    async fn discard_copy(
        &self,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        self.inner.discard_copy(temporary, cancellation).await
    }

    async fn available_space(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<u64>, fm_vfs::VfsError> {
        self.inner.available_space(location, cancellation).await
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, fm_vfs::VfsError> {
        unreachable!("this test never watches the destination")
    }
}
