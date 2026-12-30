//! A move removes its source only when the copy is known to hold everything (task 0494).

use super::*;
use fm_vfs::{CarryOptions, DirectoryPage, MetadataLoss, VfsError};
use fm_vfs_local::LocalFileSystemProvider;

/// The local provider with one thing it cannot do.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    /// Nothing carries the metadata of an entry whose name starts with `tagged`.
    Metadata,
    /// Entries state no size, and only `SIZE` (`file_size`) may answer.
    NoStatSize,
    /// Nothing states a size at all.
    NoSize,
    /// A written copy cannot be read back to verify it.
    NoReadBack,
    /// The destination refuses the modification time.
    Mtime,
}

struct Faulty {
    inner: LocalFileSystemProvider,
    fault: Fault,
}

#[async_trait]
impl FileSystemProvider for Faulty {
    fn id(&self) -> ProviderId {
        self.inner.id()
    }

    fn schemes(&self) -> &'static [&'static str] {
        self.inner.schemes()
    }

    fn capabilities(&self) -> ProviderCapabilities {
        let mut capabilities = self.inner.capabilities();
        // As on a remote server, publishing does not carry the source's times.
        if self.fault == Fault::Mtime {
            capabilities.remove(ProviderCapabilities::SET_TIMESTAMPS);
        }
        capabilities
    }

    async fn set_modified_time(
        &self,
        entry: &EntryRef,
        modified_unix_seconds: i64,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        if self.fault == Fault::Mtime
            && entry
                .location
                .name()
                .is_ok_and(|name| name.starts_with("tagged"))
        {
            return Err(VfsError::PermissionDenied {
                location: entry.location.uri.clone(),
            });
        }
        self.inner
            .set_modified_time(entry, modified_unix_seconds, cancellation)
            .await
    }

    fn transfer_capabilities(&self, location: &Location) -> Result<TransferCapabilities, VfsError> {
        let mut capabilities = self.inner.transfer_capabilities(location)?;
        // Stream the bytes, as between volumes.
        capabilities.server_side_copy = false;
        Ok(capabilities)
    }

    async fn list(
        &self,
        location: &Location,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        self.inner.list(location, options, cancellation).await
    }

    async fn metadata(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_domain::EntryMetadata, VfsError> {
        self.inner.metadata(entry, cancellation).await
    }

    async fn inspect(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_domain::EntrySummary, VfsError> {
        let mut summary = self.inner.inspect(entry, cancellation).await?;
        if matches!(self.fault, Fault::NoSize | Fault::NoStatSize) {
            summary.size = None;
        }
        Ok(summary)
    }

    async fn file_size(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<u64, VfsError> {
        if self.fault == Fault::NoSize {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::READ,
            });
        }
        self.inner.file_size(entry, cancellation).await
    }

    async fn create_directory(
        &self,
        location: &Location,
        name: &str,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        self.inner
            .create_directory(location, name, cancellation)
            .await
    }

    async fn rename(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        self.inner.rename(source, destination, cancellation).await
    }

    async fn remove(
        &self,
        entry: &EntryRef,
        options: RemoveOptions,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        self.inner.remove(entry, options, cancellation).await
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, VfsError> {
        self.inner.open_read(entry, cancellation).await
    }

    async fn open_read_for_verification(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, VfsError> {
        if self.fault == Fault::NoReadBack {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::READ,
            });
        }
        self.inner
            .open_read_for_verification(entry, cancellation)
            .await
    }

    async fn open_write(
        &self,
        destination: &Location,
        options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, VfsError> {
        self.inner
            .open_write(destination, options, cancellation)
            .await
    }

    async fn commit_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        destination: &Location,
        options: CopyCommitOptions,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        self.inner
            .commit_copy(source, temporary, destination, options, cancellation)
            .await
    }

    async fn discard_copy(
        &self,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        self.inner.discard_copy(temporary, cancellation).await
    }

    async fn preserve_metadata(
        &self,
        source: &EntryRef,
        destination: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        self.inner
            .preserve_metadata(source, destination, cancellation)
            .await
    }

    async fn carry_metadata(
        &self,
        source: &EntryRef,
        _destination: &EntryRef,
        _options: CarryOptions,
        _cancellation: CancellationToken,
    ) -> Result<Vec<MetadataLoss>, VfsError> {
        let lost = self.fault == Fault::Metadata
            && source
                .location
                .name()
                .is_ok_and(|name| name.starts_with("tagged"));
        Ok(if lost {
            vec![MetadataLoss {
                item: "attribute tag".into(),
                reason: "refused".into(),
            }]
        } else {
            Vec::new()
        })
    }

    async fn watch(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, VfsError> {
        self.inner.watch(location, cancellation).await
    }
}

/// Moves `source` into `destination` across "volumes" and returns the warning codes.
async fn move_with(fault: Fault, source: &Path, destination: &Path) -> Vec<String> {
    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(Faulty {
        inner: LocalFileSystemProvider::new(),
        fault,
    }));
    let planner = OperationPlanner::new(
        providers,
        Arc::new(NoTrashPlatform),
        Arc::new(Mutex::new(Settings::default())),
        PathBuf::from("audit.jsonl"),
        Arc::new(AtomicBool::new(true)),
    );
    let source = Location::from_native_path(source).unwrap();
    let destination = Location::from_native_path(destination).unwrap();
    let mut request = empty_request();
    request.operation_type = OperationKindDto::Move;
    request.sources = vec![source.clone().into()];
    request.destination = Some(destination.clone().into());
    let executor = planner.plan(OperationKindDto::Move, &request).unwrap();
    let operation = Operation::new(
        fm_operations::OperationKind::Move,
        vec![EntryRef {
            id: EntryId::new(),
            location: source,
        }],
        Some(destination),
        fm_operations::ConflictPolicy::Ask,
    )
    .with_verification(fault == Fault::NoReadBack);
    let cancellation = CancellationToken::new();
    let pause = PauseToken::default();
    let reporter = JournalingReporter::default();
    let mut items = executor
        .plan(&operation, &cancellation)
        .await
        .unwrap()
        .items;
    let mut warnings = Vec::new();
    let mut index = 0;
    while index < items.len() {
        let item = items[index].clone();
        let outcome = executor
            .execute(&operation, &item, None, &reporter, &pause, &cancellation)
            .await
            .unwrap();
        if let ExecutionOutcome::CompletedWithWarnings(found) = outcome {
            warnings.extend(found);
        }
        items.extend(
            executor
                .expand(&operation, &item, &cancellation)
                .await
                .unwrap(),
        );
        index += 1;
    }
    warnings.extend(executor.finish(&operation, &cancellation).await.unwrap());
    warnings
        .into_iter()
        .filter_map(|warning| warning.code)
        .collect()
}

fn folders() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let destination = root.path().join("destination");
    std::fs::create_dir(&source).unwrap();
    std::fs::create_dir(&destination).unwrap();
    (root, source, destination)
}

#[tokio::test]
async fn a_file_whose_metadata_could_not_be_kept_stays_at_the_source() {
    let (_root, source, destination) = folders();
    std::fs::write(source.join("tagged.txt"), b"tagged").unwrap();
    std::fs::write(source.join("plain.txt"), b"plain").unwrap();

    let codes = move_with(Fault::Metadata, &source, &destination).await;

    assert_eq!(codes, ["metadataNotKeptSourceKept"]);
    assert_eq!(std::fs::read(source.join("tagged.txt")).unwrap(), b"tagged");
    assert!(!source.join("plain.txt").exists());
    assert!(destination.join("source/tagged.txt").exists());
}

#[tokio::test]
async fn a_file_whose_modification_time_was_refused_stays_at_the_source() {
    let (_root, source, destination) = folders();
    std::fs::write(source.join("tagged.txt"), b"tagged").unwrap();
    std::fs::write(source.join("plain.txt"), b"plain").unwrap();

    let codes = move_with(Fault::Mtime, &source, &destination).await;

    assert_eq!(codes, ["modifiedTimeNotKeptSourceKept"]);
    assert_eq!(std::fs::read(source.join("tagged.txt")).unwrap(), b"tagged");
    assert!(!source.join("plain.txt").exists());
    assert!(destination.join("source/tagged.txt").exists());
}

#[tokio::test]
async fn a_folder_whose_modification_time_was_refused_stays_at_the_source() {
    let (_root, source, destination) = folders();
    let tagged = source.join("tagged");
    std::fs::create_dir(&tagged).unwrap();
    std::fs::write(tagged.join("a.txt"), b"a").unwrap();

    let codes = move_with(Fault::Mtime, &source, &destination).await;

    assert_eq!(codes, ["modifiedTimeNotKeptSourceKept"]);
    assert!(tagged.is_dir(), "the folder and its parents stay");
}

#[tokio::test]
async fn a_folder_whose_metadata_could_not_be_kept_stays_at_the_source() {
    let (_root, source, destination) = folders();
    let tagged = source.join("tagged");
    std::fs::create_dir(&tagged).unwrap();
    std::fs::write(tagged.join("a.txt"), b"a").unwrap();

    let codes = move_with(Fault::Metadata, &source, &destination).await;

    assert_eq!(codes, ["metadataNotKeptSourceKept"]);
    assert!(tagged.is_dir(), "the folder and its parents stay");
    assert!(destination.join("source/tagged/a.txt").exists());
}

#[tokio::test]
async fn a_file_that_cannot_be_checked_for_completeness_stays_at_the_source() {
    let (_root, source, destination) = folders();
    std::fs::write(source.join("a.txt"), b"a").unwrap();

    let codes = move_with(Fault::NoSize, &source, &destination).await;

    assert_eq!(codes, ["sourceKeptUnverified"]);
    assert!(source.join("a.txt").exists());
    assert!(destination.join("source/a.txt").exists());
}

#[tokio::test]
async fn the_size_command_settles_completeness_where_the_listing_states_no_size() {
    let (_root, source, destination) = folders();
    std::fs::write(source.join("a.txt"), b"a").unwrap();

    let codes = move_with(Fault::NoStatSize, &source, &destination).await;

    assert_eq!(codes, Vec::<String>::new());
    assert!(!source.exists());
}

/// Task 0495: a verified move that could not verify a copy keeps that file's source.
#[tokio::test]
async fn a_verified_move_keeps_the_source_of_a_copy_it_could_not_verify() {
    let (_root, source, destination) = folders();
    std::fs::write(source.join("a.txt"), b"a").unwrap();

    let codes = move_with(Fault::NoReadBack, &source, &destination).await;

    assert_eq!(codes, ["sourceKeptUnverified"]);
    assert!(source.join("a.txt").exists());
    assert!(destination.join("source/a.txt").exists());
}
