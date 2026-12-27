//! Test double: the local filesystem where every file is a cloud placeholder, as in an iCloud
//! Drive or OneDrive folder whose contents were never downloaded. It counts reads, so a test can
//! prove that background work never fetched anything.

use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use fm_domain::{EntryMetadata, Location, ProviderId};
use fm_vfs::{
    DirectoryPage, EntryRef, FileSystemProvider, ListOptions, ProviderCapabilities,
    ProviderChangeStream, ProviderReadStream, ProviderWriteStream, RemoveOptions, VfsError,
    WriteOptions,
};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(crate) struct CloudPlaceholderProvider {
    inner: fm_vfs_local::LocalFileSystemProvider,
    reads: AtomicUsize,
    /// When not empty, only these files are placeholders, and a link to one is not.
    only: Vec<std::path::PathBuf>,
}

impl CloudPlaceholderProvider {
    /// A provider where just `path` is a placeholder, judged without following links as the
    /// local one does.
    #[cfg(unix)]
    pub(crate) fn only(path: std::path::PathBuf) -> Self {
        Self {
            only: vec![path],
            ..Self::default()
        }
    }

    /// How many times something opened a file, which on a real placeholder downloads it.
    pub(crate) fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl FileSystemProvider for CloudPlaceholderProvider {
    fn id(&self) -> ProviderId {
        self.inner.id()
    }
    fn schemes(&self) -> &'static [&'static str] {
        self.inner.schemes()
    }
    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        self.inner.validate_location(location)
    }
    fn capabilities(&self) -> ProviderCapabilities {
        self.inner.capabilities()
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
    ) -> Result<EntryMetadata, VfsError> {
        self.inner.metadata(entry, cancellation).await
    }
    async fn inspect(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<fm_domain::EntrySummary, VfsError> {
        self.inner.inspect(entry, cancellation).await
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
    async fn is_online_only(&self, location: &Location) -> bool {
        // Every file is a placeholder; folders are listed as usual.
        match location.to_native_path() {
            Ok(path) if !self.only.is_empty() => self.only.contains(&path),
            Ok(path) => tokio::fs::metadata(path)
                .await
                .is_ok_and(|metadata| metadata.is_file()),
            Err(_) => false,
        }
    }
    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.inner.open_read(entry, cancellation).await
    }
    async fn read_range(
        &self,
        entry: &EntryRef,
        offset: u64,
        length: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.inner
            .read_range(entry, offset, length, cancellation)
            .await
    }
    async fn open_write(
        &self,
        destination: &Location,
        options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        self.inner
            .open_write(destination, options, cancellation)
            .await
    }
    async fn watch(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<ProviderChangeStream, VfsError> {
        self.inner.watch(location, cancellation).await
    }
}
