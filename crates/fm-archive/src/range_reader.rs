//! Browsing an archive on a remote provider without downloading it (task 0499).
//!
//! [`RangeReader`] is a blocking `Read + Seek` over a provider's `read_range`, with a small
//! bounded block cache. A ZIP keeps its central directory at the end of the file, so listing one
//! reads the last block or two instead of the whole archive; reading one entry fetches only the
//! blocks that hold its local header and its stored or compressed bytes.
//!
//! The reader blocks the calling thread and must run on a blocking thread (`spawn_blocking`),
//! never directly on an async worker.

use crate::{RawEntry, list_zip_entries};
use fm_domain::EntryKind;
use fm_vfs::{EntryRef, FileSystemProvider, ProviderCapabilities, VfsError};
use std::{
    collections::VecDeque,
    io::{self, Read, Seek, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::{io::AsyncReadExt, runtime::Handle};
use tokio_util::sync::CancellationToken;

/// Bytes fetched per request.
const BLOCK_SIZE: u64 = 256 * 1024;
/// Blocks kept (16 MiB in all).
const CACHED_BLOCKS: usize = 64;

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

/// A seekable reader over a remote file, fetched in cached blocks.
pub struct RangeReader {
    provider: Arc<dyn FileSystemProvider>,
    entry: EntryRef,
    size: u64,
    position: u64,
    /// Most recently used last.
    blocks: VecDeque<(u64, Arc<Vec<u8>>)>,
    runtime: Handle,
    cancellation: CancellationToken,
    stats: Arc<RangeReadStats>,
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
            blocks: VecDeque::new(),
            runtime: Handle::current(),
            cancellation,
            stats: Arc::new(RangeReadStats::default()),
        })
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
        if let Some(at) = self.blocks.iter().position(|(cached, _)| *cached == index) {
            let hit = self.blocks.remove(at).expect("position is in range");
            let bytes = Arc::clone(&hit.1);
            self.blocks.push_back(hit);
            return Ok(bytes);
        }
        let offset = index * BLOCK_SIZE;
        let length = BLOCK_SIZE.min(self.size.saturating_sub(offset));
        let provider = Arc::clone(&self.provider);
        let entry = self.entry.clone();
        let cancellation = self.cancellation.clone();
        let bytes = self.runtime.block_on(async move {
            let mut stream = provider
                .read_range(&entry, offset, Some(length), cancellation)
                .await
                .map_err(|error| io::Error::other(error.to_string()))?;
            let mut bytes = Vec::with_capacity(usize::try_from(length).unwrap_or_default());
            (&mut stream).take(length).read_to_end(&mut bytes).await?;
            Ok::<_, io::Error>(bytes)
        })?;
        self.stats.requests.fetch_add(1, Ordering::Relaxed);
        self.stats
            .bytes
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        let bytes = Arc::new(bytes);
        if self.blocks.len() >= CACHED_BLOCKS {
            self.blocks.pop_front();
        }
        self.blocks.push_back((index, Arc::clone(&bytes)));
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

/// One child of a folder inside a remote ZIP.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteZipEntry {
    /// Name inside the folder.
    pub name: String,
    /// File or folder.
    pub kind: EntryKind,
    /// Uncompressed size of a file.
    pub size: Option<u64>,
}

/// Lists the children of `requested` (`""` for the root) of a ZIP on a remote provider, reading
/// only its directory structures. Blocking: call from `spawn_blocking`.
pub fn list_remote_zip(
    reader: RangeReader,
    requested: &str,
) -> Result<Vec<RemoteZipEntry>, VfsError> {
    Ok(list_remote_zip_raw(reader, requested)?
        .into_iter()
        .map(
            |RawEntry {
                 name, kind, size, ..
             }| RemoteZipEntry { name, kind, size },
        )
        .collect())
}

/// [`list_remote_zip`] with the modification times, for the archive provider.
pub(crate) fn list_remote_zip_raw(
    reader: RangeReader,
    requested: &str,
) -> Result<Vec<RawEntry>, VfsError> {
    let mut archive = zip::ZipArchive::new(reader).map_err(crate::zip_error)?;
    list_zip_entries(&mut archive, requested)
}

/// Reads one file of a remote ZIP into memory, fetching only the blocks that hold it; refuses
/// more than `limit` bytes. Blocking: call from `spawn_blocking`.
pub fn read_remote_zip_entry(
    reader: RangeReader,
    name: &str,
    limit: u64,
) -> Result<Vec<u8>, VfsError> {
    let mut archive = zip::ZipArchive::new(reader).map_err(crate::zip_error)?;
    let mut file = archive.by_name(name).map_err(crate::zip_error)?;
    if file.size() > limit {
        return Err(VfsError::ArchiveResourceLimit {
            kind: "uncompressedEntryBytes",
        });
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|error| VfsError::Io {
        message: error.to_string(),
    })?;
    Ok(bytes)
}

/// Where a file of a remote ZIP lies in the archive when it is stored without compression (or
/// encryption): its bytes can then be fetched straight from the provider. `None` for any other
/// entry, which has to be inflated through [`read_remote_zip_entry`]. Blocking.
pub(crate) fn stored_span(reader: RangeReader, name: &str) -> Result<Option<(u64, u64)>, VfsError> {
    let mut archive = zip::ZipArchive::new(reader).map_err(crate::zip_error)?;
    let file = archive.by_name(name).map_err(crate::zip_error)?;
    if file.compression() != zip::CompressionMethod::Stored || file.encrypted() {
        return Ok(None);
    }
    Ok(file.data_start().map(|start| (start, file.size())))
}
