//! A provider whose server can hash is asked for the digest instead of streaming the file
//! (task 0495).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use fm_checksum::{ChecksumAlgorithm, hash_entry};
use fm_domain::{EntryId, EntryMetadata, EntrySummary, Location, ProviderId};
use fm_vfs::{
    DirectoryPage, EntryRef, FileSystemProvider, ListOptions, ProviderCapabilities,
    ProviderChangeStream, ProviderReadStream, ProviderRegistry, ProviderWriteStream, RemoveOptions,
    VfsError, WriteOptions,
};
use fm_vfs_local::LocalFileSystemProvider;
use tokio_util::sync::CancellationToken;

struct ServerHashing {
    inner: LocalFileSystemProvider,
    /// What the server answers; `None` as a server without the tool.
    digest: Option<Vec<u8>>,
    reads: Arc<AtomicUsize>,
}

#[async_trait]
impl FileSystemProvider for ServerHashing {
    fn id(&self) -> ProviderId {
        self.inner.id()
    }
    fn capabilities(&self) -> ProviderCapabilities {
        self.inner.capabilities()
    }
    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        self.inner.validate_location(location)
    }
    async fn list(
        &self,
        location: &Location,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        self.inner.list(location, options, cancellation).await
    }
    async fn inspect(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntrySummary, VfsError> {
        self.inner.inspect(entry, cancellation).await
    }
    async fn metadata(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        self.inner.metadata(entry, cancellation).await
    }
    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.inner.open_read(entry, cancellation).await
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
    async fn watch(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<ProviderChangeStream, VfsError> {
        self.inner.watch(location, cancellation).await
    }
    async fn compute_sha256_on_server(
        &self,
        _file: &Location,
        _cancellation: CancellationToken,
    ) -> Result<Option<Vec<u8>>, VfsError> {
        Ok(self.digest.clone())
    }
}

#[tokio::test]
async fn a_server_hash_replaces_the_transfer_and_its_absence_streams_the_file() {
    let root = tempfile::tempdir().expect("temp dir");
    let path = root.path().join("abc.txt");
    std::fs::write(&path, b"abc").expect("fixture");
    let entry = EntryRef {
        id: EntryId::new(),
        location: Location::from_native_path(&path).expect("location"),
    };
    // SHA-256 of "abc" (FIPS 180-2), which streaming has to arrive at.
    let real = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let server = vec![7_u8; 32];
    for (digest, algorithms, expected, reads) in [
        (
            Some(server.clone()),
            vec![ChecksumAlgorithm::Sha256],
            "07".repeat(32),
            0,
        ),
        (None, vec![ChecksumAlgorithm::Sha256], real.to_owned(), 1),
        // More than the server can say: everything comes from one read of the file.
        (
            Some(server),
            vec![ChecksumAlgorithm::Sha256, ChecksumAlgorithm::Md5],
            real.to_owned(),
            1,
        ),
    ] {
        let counter = Arc::new(AtomicUsize::new(0));
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(ServerHashing {
            inner: LocalFileSystemProvider::new(),
            digest,
            reads: Arc::clone(&counter),
        }));

        let set = hash_entry(&providers, &entry, &algorithms, &CancellationToken::new())
            .await
            .expect("hashes");

        assert_eq!(set.get(ChecksumAlgorithm::Sha256), Some(expected.as_str()));
        assert_eq!(set.bytes_hashed(), 3);
        assert_eq!(counter.load(Ordering::SeqCst), reads);
    }
}
