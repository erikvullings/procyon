//! Test double: the local filesystem, counting every byte read from a file, so a test can prove
//! how much a thumbnail fetched. It can also pretend to have no random access, to report a
//! revision, or to stall on a read.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::task::{Context, Poll};

use async_trait::async_trait;
use fm_domain::{EntryMetadata, Location, ProviderId};
use fm_vfs::{
    DirectoryPage, EntryRef, FileIdentity, FileSystemProvider, ListOptions, ProviderCapabilities,
    ProviderChangeStream, ProviderReadStream, ProviderWriteStream, RemoveOptions, VfsError,
    WriteOptions,
};
use tokio::io::{AsyncRead, ReadBuf};
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(crate) struct CountingProvider {
    inner: fm_vfs_local::LocalFileSystemProvider,
    bytes: Arc<AtomicU64>,
    pub(crate) no_random_access: AtomicBool,
    pub(crate) revision: Mutex<Option<String>>,
    /// Ranged reads never answer.
    pub(crate) stall: AtomicBool,
}

impl CountingProvider {
    /// Bytes read from files since the last call.
    pub(crate) fn take_bytes(&self) -> u64 {
        self.bytes.swap(0, Ordering::SeqCst)
    }

    fn counting(&self, stream: ProviderReadStream) -> ProviderReadStream {
        Box::pin(Counted {
            stream,
            bytes: Arc::clone(&self.bytes),
        })
    }
}

struct Counted {
    stream: ProviderReadStream,
    bytes: Arc<AtomicU64>,
}

impl AsyncRead for Counted {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buffer.filled().len();
        let polled = self.stream.as_mut().poll_read(context, buffer);
        let read = buffer.filled().len() - before;
        self.bytes.fetch_add(read as u64, Ordering::SeqCst);
        polled
    }
}

#[async_trait]
impl FileSystemProvider for CountingProvider {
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
        let mut capabilities = self.inner.capabilities();
        if self.no_random_access.load(Ordering::SeqCst) {
            capabilities.remove(ProviderCapabilities::RANDOM_ACCESS);
        }
        capabilities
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
    async fn identity(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<FileIdentity, VfsError> {
        let mut identity = self.inner.identity(entry, cancellation).await?;
        identity.revision = self.revision.lock().expect("revision").clone();
        Ok(identity)
    }
    async fn file_size(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<u64, VfsError> {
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
    ) -> Result<ProviderReadStream, VfsError> {
        let stream = self.inner.open_read(entry, cancellation).await?;
        Ok(self.counting(stream))
    }
    async fn read_range(
        &self,
        entry: &EntryRef,
        offset: u64,
        length: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        if self.stall.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
        if self.no_random_access.load(Ordering::SeqCst) {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::RANDOM_ACCESS,
            });
        }
        let stream = self
            .inner
            .read_range(entry, offset, length, cancellation)
            .await?;
        Ok(self.counting(stream))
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
