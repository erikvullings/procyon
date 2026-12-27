//! Browsing an archive on a remote provider without downloading it (task 0499).
//!
//! [`RangeReader`] is a blocking `Read + Seek` over a provider's `read_range`, with a small
//! bounded block cache. A ZIP keeps its central directory at the end of the file, so listing one
//! reads the last block or two instead of the whole archive; reading one entry fetches only the
//! blocks that hold its local header and its stored or compressed bytes.
//!
//! The reader blocks the calling thread and must run on a blocking thread (`spawn_blocking`),
//! never directly on an async worker.

use crate::{
    ArchiveLimits, RawEntry, SharedBuffer,
    remote_browse::{RemoteArchive, RemoteParts, RemoteTarListing, copy_remote, list_remote},
    scan::Scans,
    volumes::{Part, PartRead},
};
use chrono::{DateTime, Utc};
use fm_domain::EntryKind;
use fm_vfs::{EntryRef, FileSystemProvider, ProviderCapabilities, VfsError};
use std::{
    collections::VecDeque,
    io::{self, Read, Seek, SeekFrom},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{io::AsyncReadExt, runtime::Handle};
use tokio_util::sync::CancellationToken;

/// Bytes fetched per request.
const BLOCK_SIZE: u64 = 256 * 1024;
/// Blocks kept (16 MiB in all).
const CACHED_BLOCKS: usize = 64;

/// How long a cached block is trusted: a remote file may change under a long-lived cache.
const BLOCK_TTL: Duration = Duration::from_secs(60);

type BlockKey = (FileVersion, u64);
type CachedBlock = (BlockKey, Instant, Arc<Vec<u8>>);

/// A bounded block cache shared by every reader of a provider, so listing a remote archive and
/// then opening one of its entries (or another archive nested the same way) does not fetch the
/// same bytes twice. Blocks expire after a minute and are keyed by URI and size.
#[derive(Debug)]
pub struct BlockCache {
    capacity: usize,
    blocks: Mutex<VecDeque<CachedBlock>>,
}

impl BlockCache {
    /// A cache holding at most `capacity` blocks of 256 KiB.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            blocks: Mutex::new(VecDeque::new()),
        }
    }

    fn get(&self, key: &BlockKey) -> Option<Arc<Vec<u8>>> {
        let mut blocks = self
            .blocks
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        blocks.retain(|(_, stored, _)| stored.elapsed() < BLOCK_TTL);
        let at = blocks.iter().position(|(cached, _, _)| cached == key)?;
        let hit = blocks.remove(at)?;
        let bytes = Arc::clone(&hit.2);
        blocks.push_back(hit);
        Some(bytes)
    }

    fn insert(&self, key: BlockKey, bytes: Arc<Vec<u8>>) {
        let mut blocks = self
            .blocks
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        blocks.retain(|(cached, _, _)| cached != &key);
        if blocks.len() >= self.capacity {
            blocks.pop_front();
        }
        blocks.push_back((key, Instant::now(), bytes));
    }
}

/// Counts what a reader asked the provider for, so callers (and tests) can see that a listing
/// did not download the archive.
#[derive(Debug, Default)]
pub struct RangeReadStats {
    requests: AtomicU64,
    bytes: AtomicU64,
}

impl RangeReadStats {
    /// Number of `read_range` calls made.
    #[must_use]
    pub fn requests(&self) -> u64 {
        self.requests.load(Ordering::Relaxed)
    }

    /// Bytes received from the provider.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }
}

/// A remote file as it was when opened: a change to any part makes a new one.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct FileVersion {
    pub uri: String,
    pub size: u64,
    pub modified: Option<DateTime<Utc>>,
}

/// A seekable reader over a remote file, fetched in cached blocks.
pub struct RangeReader {
    provider: Arc<dyn FileSystemProvider>,
    entry: EntryRef,
    size: u64,
    position: u64,
    cache: Arc<BlockCache>,
    runtime: Handle,
    cancellation: CancellationToken,
    stats: Arc<RangeReadStats>,
    modified: Option<DateTime<Utc>>,
}

impl RangeReader {
    /// Opens a reader over `entry` of `size` bytes. Fails when the provider cannot read ranges.
    ///
    /// Must be called from within a Tokio runtime (it remembers the handle to block on).
    pub fn new(
        provider: Arc<dyn FileSystemProvider>,
        entry: EntryRef,
        size: u64,
        cancellation: CancellationToken,
    ) -> Result<Self, VfsError> {
        let capabilities = provider.capabilities_for(&entry.location)?;
        if !capabilities.contains(ProviderCapabilities::RANDOM_ACCESS) {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::RANDOM_ACCESS,
            });
        }
        Ok(Self {
            provider,
            entry,
            size,
            position: 0,
            cache: Arc::new(BlockCache::new(CACHED_BLOCKS)),
            runtime: Handle::current(),
            cancellation,
            stats: Arc::new(RangeReadStats::default()),
            modified: None,
        })
    }

    /// When the file was last changed, so that a kept listing is not used for a newer file.
    #[must_use]
    pub fn with_modified(mut self, modified: Option<DateTime<Utc>>) -> Self {
        self.modified = modified;
        self
    }

    pub(crate) fn version(&self) -> FileVersion {
        FileVersion {
            uri: self.entry.location.uri.clone(),
            size: self.size,
            modified: self.modified,
        }
    }

    pub(crate) fn size(&self) -> u64 {
        self.size
    }

    /// Reads through `cache`, which several readers (and calls) share.
    #[must_use]
    pub fn with_cache(mut self, cache: Arc<BlockCache>) -> Self {
        self.cache = cache;
        self
    }

    /// Another reader over the same file, sharing this one's cache and statistics.
    pub(crate) fn duplicate(&self) -> Self {
        Self {
            provider: Arc::clone(&self.provider),
            entry: self.entry.clone(),
            size: self.size,
            position: 0,
            cache: Arc::clone(&self.cache),
            runtime: self.runtime.clone(),
            cancellation: self.cancellation.clone(),
            stats: Arc::clone(&self.stats),
            modified: self.modified,
        }
    }

    /// The provider this reader fetches from.
    pub(crate) fn provider(&self) -> Arc<dyn FileSystemProvider> {
        Arc::clone(&self.provider)
    }

    /// The remote file this reader reads.
    pub(crate) fn entry(&self) -> &EntryRef {
        &self.entry
    }

    /// What this reader has fetched so far.
    #[must_use]
    pub fn stats(&self) -> Arc<RangeReadStats> {
        Arc::clone(&self.stats)
    }

    fn block(&mut self, index: u64) -> io::Result<Arc<Vec<u8>>> {
        let key = (self.version(), index);
        if let Some(bytes) = self.cache.get(&key) {
            return Ok(bytes);
        }
        let offset = index * BLOCK_SIZE;
        let length = BLOCK_SIZE.min(self.size.saturating_sub(offset));
        let provider = Arc::clone(&self.provider);
        let entry = self.entry.clone();
        let cancellation = self.cancellation.clone();
        let stop = cancellation.clone();
        let fetch = async move {
            let mut stream = provider
                .read_range(&entry, offset, Some(length), cancellation)
                .await
                .map_err(|error| io::Error::other(error.to_string()))?;
            let mut bytes = Vec::with_capacity(usize::try_from(length).unwrap_or_default());
            (&mut stream).take(length).read_to_end(&mut bytes).await?;
            Ok::<_, io::Error>(bytes)
        };
        // A request that is already waiting on the network is dropped, not waited for.
        let bytes = self.runtime.block_on(async move {
            tokio::select! {
                () = stop.cancelled() => Err(io::Error::other("cancelled")),
                bytes = fetch => bytes,
            }
        })?;
        self.stats.requests.fetch_add(1, Ordering::Relaxed);
        self.stats
            .bytes
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        let bytes = Arc::new(bytes);
        self.cache.insert(key, Arc::clone(&bytes));
        Ok(bytes)
    }
}

impl Read for RangeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.cancellation.is_cancelled() {
            // Not `Interrupted`: `read_exact` retries that kind forever.
            return Err(io::Error::other("cancelled"));
        }
        if out.is_empty() || self.position >= self.size {
            return Ok(0);
        }
        let block = self.block(self.position / BLOCK_SIZE)?;
        let within = usize::try_from(self.position % BLOCK_SIZE).unwrap_or_default();
        let available = block.get(within..).unwrap_or_default();
        let count = available.len().min(out.len());
        if count == 0 {
            // The provider returned fewer bytes than the size it reported.
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "remote file is shorter than reported",
            ));
        }
        out[..count].copy_from_slice(&available[..count]);
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for RangeReader {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        let next = match target {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.size.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek before the start"))?;
        self.position = next;
        Ok(next)
    }
}

impl Clone for RangeReader {
    fn clone(&self) -> Self {
        self.duplicate()
    }
}

impl Part for RangeReader {
    fn size(&self) -> Result<u64, VfsError> {
        Ok(self.size)
    }

    fn open(&self) -> io::Result<Box<dyn PartRead>> {
        Ok(Box::new(self.duplicate()))
    }

    fn label(&self) -> String {
        self.entry.location.uri.clone()
    }
}

/// One child of a folder inside a remote archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteZipEntry {
    /// Name inside the folder.
    pub name: String,
    /// File or folder.
    pub kind: EntryKind,
    /// Uncompressed size of a file.
    pub size: Option<u64>,
}

fn single(reader: RangeReader) -> RemoteArchive {
    let location = reader.entry().location.clone();
    let (pass, _) = Scans::default().begin(&location, &reader.cancellation);
    RemoteArchive::new(RemoteParts::One(reader), None, pass)
}

/// Lists the children of `requested` (`""` for the root) of the archive in one remote file,
/// reading only what its format needs. Blocking: call from `spawn_blocking`.
pub fn list_remote_archive(
    reader: RangeReader,
    requested: &str,
) -> Result<Vec<RemoteZipEntry>, VfsError> {
    Ok(
        list_remote(&single(reader), requested, &RemoteTarListing::default())?
            .into_iter()
            .map(
                |RawEntry {
                     name, kind, size, ..
                 }| RemoteZipEntry { name, kind, size },
            )
            .collect(),
    )
}

/// Reads one file of a remote archive (ZIP, 7z, ISO, RAR or tar, plain or compressed) into
/// memory, refusing more than `limit` bytes. Blocking: call from `spawn_blocking`.
pub fn read_remote_archive(
    reader: RangeReader,
    inner: &str,
    limit: u64,
) -> Result<Vec<u8>, VfsError> {
    let out = SharedBuffer::default();
    copy_remote(
        &single(reader),
        inner,
        ArchiveLimits {
            max_uncompressed_entry_bytes: limit,
            ..ArchiveLimits::default()
        },
        out.clone(),
    )?;
    Ok(out.take())
}
