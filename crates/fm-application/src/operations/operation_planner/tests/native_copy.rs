//! A provider that copies by itself, natively (as the local disk) or "on the server", for the
//! verification tests of task 0495.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

pub(super) struct NativeCopyProvider {
    inner: fm_vfs_local::LocalFileSystemProvider,
    /// The copy is made server-side: no digest, but both files can be hashed.
    server_side: bool,
    /// What is stored (server side) or read back (local) differs from the source.
    corrupt: bool,
    /// The server only has hashes it stored earlier, the same for every file.
    stale_hashes: bool,
    /// Whether the last native copy was told to leave the extra streams behind.
    dropped_streams: std::sync::atomic::AtomicBool,
    plain_reads: AtomicUsize,
    verification_reads: AtomicUsize,
}

impl NativeCopyProvider {
    pub(super) fn new(corrupt: bool) -> Self {
        Self {
            inner: fm_vfs_local::LocalFileSystemProvider::new(),
            server_side: false,
            corrupt,
            stale_hashes: false,
            dropped_streams: std::sync::atomic::AtomicBool::new(false),
            plain_reads: AtomicUsize::new(0),
            verification_reads: AtomicUsize::new(0),
        }
    }

    pub(super) fn server_side(corrupt: bool) -> Self {
        Self {
            server_side: true,
            ..Self::new(corrupt)
        }
    }

    /// A server-side copy that went wrong while both files carry the same stored hash.
    pub(super) fn stale_stored_hashes() -> Self {
        Self {
            stale_hashes: true,
            ..Self::server_side(true)
        }
    }

    pub(super) fn dropped_streams(&self) -> bool {
        self.dropped_streams.load(Ordering::SeqCst)
    }

    pub(super) fn plain_reads(&self) -> usize {
        self.plain_reads.load(Ordering::SeqCst)
    }

    pub(super) fn verification_reads(&self) -> usize {
        self.verification_reads.load(Ordering::SeqCst)
    }
}

fn flip_last(mut bytes: Vec<u8>) -> Vec<u8> {
    if let Some(last) = bytes.last_mut() {
        *last ^= 0xFF;
    }
    bytes
}

fn read(location: &Location) -> Result<Vec<u8>, fm_vfs::VfsError> {
    std::fs::read(location.to_native_path().expect("native path")).map_err(|error| {
        fm_vfs::VfsError::Io {
            message: error.to_string(),
        }
    })
}

#[async_trait]
impl FileSystemProvider for NativeCopyProvider {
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
        self.plain_reads.fetch_add(1, Ordering::SeqCst);
        self.inner.open_read(entry, cancellation).await
    }

    async fn open_read_for_verification(
        &self,
        entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, fm_vfs::VfsError> {
        self.verification_reads.fetch_add(1, Ordering::SeqCst);
        let mut bytes = read(&entry.location)?;
        if self.corrupt && !self.server_side {
            bytes = flip_last(bytes);
        }
        Ok(Box::pin(std::io::Cursor::new(bytes)))
    }

    async fn server_side_copy_controlled(
        &self,
        source: &EntryRef,
        temporary: &Location,
        _cancellation: CancellationToken,
        control: Arc<fm_vfs::CopyControl>,
    ) -> Result<bool, fm_vfs::VfsError> {
        self.dropped_streams
            .store(control.drops_alternate_streams(), Ordering::SeqCst);
        let mut bytes = read(&source.location)?;
        // A local chunked copy hashes what it reads; the real local provider would clone here
        // where the temp directory's filesystem can, and a clone has no digest.
        if !self.server_side && control.wants_digest() {
            control.set_digest(fm_vfs::CopyDigest {
                blake3: *blake3::hash(&bytes).as_bytes(),
                bytes: bytes.len() as u64,
            });
        }
        if self.server_side && self.corrupt {
            bytes = flip_last(bytes);
        }
        std::fs::write(temporary.to_native_path().expect("native path"), bytes).map_err(
            |error| fm_vfs::VfsError::Io {
                message: error.to_string(),
            },
        )?;
        Ok(true)
    }

    async fn native_hash(
        &self,
        file: &Location,
        _cancellation: CancellationToken,
    ) -> Result<Option<fm_vfs::NativeHash>, fm_vfs::VfsError> {
        use sha2::Digest as _;
        if !self.server_side {
            return Ok(None);
        }
        let hashed = if self.stale_hashes {
            b"recorded at upload".to_vec()
        } else {
            read(file)?
        };
        Ok(Some(fm_vfs::NativeHash {
            algorithm: fm_vfs::HashAlgorithm::Sha256,
            value: sha2::Sha256::digest(hashed).to_vec(),
        }))
    }

    async fn compute_sha256_on_server(
        &self,
        file: &Location,
        _cancellation: CancellationToken,
    ) -> Result<Option<Vec<u8>>, fm_vfs::VfsError> {
        use sha2::Digest as _;
        if !self.server_side || self.stale_hashes {
            return Ok(None);
        }
        Ok(Some(sha2::Sha256::digest(read(file)?).to_vec()))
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

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, fm_vfs::VfsError> {
        unreachable!("this test never watches")
    }
}
