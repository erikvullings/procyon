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
    ArchiveLimits, RawEntry, SharedBuffer, TarCompression, TarEntry, check_limits,
    collect_children, copy_rar_entry, decode_stream, list_zip_entries, rar_children, rar_error,
    safe_stored_path, scan_tar_reader, seven_zip_error,
};
use chrono::{DateTime, Utc};
use fm_domain::EntryKind;
use fm_vfs::{EntryRef, FileSystemProvider, ProviderCapabilities, VfsError};
use std::{
    collections::VecDeque,
    io::{self, Read, Seek, SeekFrom, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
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

/// Called with the bytes read so far and the size of a remote file that has to be read in full.
pub type ScanProgress = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// How far a full pass moves between two progress reports.
const PROGRESS_STEP: u64 = 1024 * 1024;

/// The whole listing of a remote tar, kept so that opening its folders does not read it again.
pub(crate) type RemoteTarEntries = Arc<Vec<TarEntry>>;

/// How long a remote tar listing is trusted.
const TAR_LISTING_TTL: Duration = Duration::from_secs(300);

/// A remote file as it was when listed: a change to any part makes a new one.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct FileVersion {
    uri: String,
    size: u64,
    modified: Option<DateTime<Utc>>,
}

struct KeptListing {
    version: FileVersion,
    listed_at: Instant,
    entries: RemoteTarEntries,
}

/// The listing of the remote tar listed last.
#[derive(Default)]
pub(crate) struct RemoteTarListing(Mutex<Option<KeptListing>>);

impl std::fmt::Debug for RemoteTarListing {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("RemoteTarListing")
    }
}

impl RemoteTarListing {
    fn get(&self, version: &FileVersion) -> Option<RemoteTarEntries> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .filter(|kept| kept.version == *version && kept.listed_at.elapsed() < TAR_LISTING_TTL)
            .map(|kept| Arc::clone(&kept.entries))
    }

    fn keep(&self, version: FileVersion, entries: RemoteTarEntries) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(KeptListing {
            version,
            listed_at: Instant::now(),
            entries,
        });
    }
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
    progress: Option<ScanProgress>,
    /// Set for a full pass; only then is progress reported. Shared, so a decoder that owns the
    /// reader can still be told that the pass has begun.
    scanning: Arc<AtomicBool>,
    modified: Option<DateTime<Utc>>,
    reported: Option<u64>,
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
            progress: None,
            scanning: Arc::default(),
            modified: None,
            reported: None,
        })
    }

    /// When the file was last changed, so that a kept listing is not used for a newer file.
    #[must_use]
    pub fn with_modified(mut self, modified: Option<DateTime<Utc>>) -> Self {
        self.modified = modified;
        self
    }

    fn version(&self) -> FileVersion {
        FileVersion {
            uri: self.entry.location.uri.clone(),
            size: self.size,
            modified: self.modified,
        }
    }

    fn start_scan(&self) {
        self.scanning.store(true, Ordering::Relaxed);
    }

    /// Reports how far a listing that has to read the whole file has come.
    #[must_use]
    pub fn with_progress(mut self, progress: ScanProgress) -> Self {
        self.progress = Some(progress);
        self
    }

    fn report_progress(&mut self) {
        if !self.scanning.load(Ordering::Relaxed) {
            return;
        }
        let due = self.reported.is_none_or(|reported| {
            self.position >= reported.saturating_add(PROGRESS_STEP)
                || (self.position >= self.size && reported < self.size)
        });
        if due && let Some(progress) = &self.progress {
            progress(self.position.min(self.size), self.size);
            self.reported = Some(self.position);
        }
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
            progress: self.progress.clone(),
            scanning: Arc::clone(&self.scanning),
            modified: self.modified,
            reported: None,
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
        self.report_progress();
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
fn stored_span(reader: RangeReader, name: &str) -> Result<Option<(u64, u64)>, VfsError> {
    let mut archive = zip::ZipArchive::new(reader).map_err(crate::zip_error)?;
    let file = archive.by_name(name).map_err(crate::zip_error)?;
    if file.compression() != zip::CompressionMethod::Stored || file.encrypted() {
        return Ok(None);
    }
    Ok(file.data_start().map(|start| (start, file.size())))
}

/// What kind of archive a remote file is, as far as it can be browsed without downloading it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RemoteFormat {
    /// Directory at the end: a few blocks list it.
    Zip,
    /// Header at the end (unencrypted header only).
    SevenZip,
    /// Directory records near the start of the image.
    Iso,
    /// A tar, plain or compressed: listed by streaming through the whole file without storing it.
    Tar(TarCompression),
    /// File headers spread through the archive, found by seeking from one to the next.
    Rar,
}

const SEVEN_Z_MAGIC: &[u8] = b"7z\xBC\xAF\x27\x1C";

fn read_at(reader: &mut RangeReader, offset: u64, length: usize) -> io::Result<Vec<u8>> {
    reader.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::with_capacity(length);
    reader
        .by_ref()
        .take(length as u64)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn browse_unsupported() -> VfsError {
    VfsError::Io {
        message: "this archive format cannot be browsed on the server; copy it to a local folder \
                  first"
            .into(),
    }
}

/// Works out what `reader` holds from its first block (plus, for compressed files, the start of
/// the decompressed stream).
pub(crate) fn detect_remote_format(reader: &mut RangeReader) -> Result<RemoteFormat, VfsError> {
    let format = sniff_remote_format(reader);
    // Whoever reads next starts at the beginning, as with a freshly opened file.
    reader.position = 0;
    format
}

fn sniff_remote_format(reader: &mut RangeReader) -> Result<RemoteFormat, VfsError> {
    let io = |error: io::Error| VfsError::Io {
        message: error.to_string(),
    };
    let head = read_at(reader, 0, 512).map_err(io)?;
    if head.starts_with(SEVEN_Z_MAGIC) {
        return Ok(RemoteFormat::SevenZip);
    }
    if head.starts_with(b"Rar!\x1a\x07") {
        return Ok(RemoteFormat::Rar);
    }
    if head.starts_with(b"PK") {
        return Ok(RemoteFormat::Zip);
    }
    if reader.size > 32_774 && read_at(reader, 32_769, 5).map_err(io)? == b"CD001" {
        return Ok(RemoteFormat::Iso);
    }
    let compression = if head.starts_with(b"\x1f\x8b") {
        Some(TarCompression::Gzip)
    } else if head.starts_with(b"BZh") {
        Some(TarCompression::Bzip2)
    } else if head.starts_with(b"\xfd7zXZ\0") {
        Some(TarCompression::Xz)
    } else if head.starts_with(b"\x28\xb5\x2f\xfd") {
        Some(TarCompression::Zstd)
    } else if head.starts_with(b"\x04\x22\x4d\x18") {
        Some(TarCompression::Lz4)
    } else if head.len() >= 262 && &head[257..262] == b"ustar" {
        return Ok(RemoteFormat::Tar(TarCompression::None));
    } else {
        None
    };
    let Some(compression) = compression else {
        return Err(browse_unsupported());
    };
    let mut start = Vec::with_capacity(262);
    decode_stream(reader.duplicate(), compression)?
        .take(262)
        .read_to_end(&mut start)
        .map_err(io)?;
    if start.len() >= 262 && &start[257..262] == b"ustar" {
        Ok(RemoteFormat::Tar(compression))
    } else {
        Err(browse_unsupported())
    }
}

/// Lists the children of `requested` of whatever archive `reader` holds. Blocking.
pub(crate) fn list_remote(
    reader: RangeReader,
    requested: &str,
    tar_listing: &RemoteTarListing,
) -> Result<Vec<RawEntry>, VfsError> {
    let mut reader = reader;
    let version = reader.version();
    if let Some(entries) = tar_listing.get(&version) {
        return collect_children(entries.as_ref().clone(), requested);
    }
    match detect_remote_format(&mut reader)? {
        RemoteFormat::Rar => rar_children(&open_remote_rar(reader)?, requested),
        RemoteFormat::Zip => list_remote_zip_raw(reader, requested),
        RemoteFormat::SevenZip => {
            let archive = sevenz_rust2::ArchiveReader::new(reader, sevenz_rust2::Password::empty())
                .map_err(seven_zip_error)?;
            let entries = archive
                .archive()
                .files
                .iter()
                .map(|entry| {
                    Ok((
                        safe_stored_path(&entry.name, entry.is_directory)?,
                        entry.is_directory,
                        entry.size,
                        None,
                    ))
                })
                .collect::<Result<Vec<_>, VfsError>>()?;
            collect_children(entries, requested)
        }
        RemoteFormat::Iso => collect_children(crate::containers::list_iso(&mut reader)?, requested),
        RemoteFormat::Tar(compression) => {
            reader.start_scan();
            let stream = decode_stream(reader, compression)?;
            let entries = Arc::new(scan_tar_reader(
                stream,
                std::path::Path::new("remote archive"),
            )?);
            tar_listing.keep(version, Arc::clone(&entries));
            collect_children(entries.as_ref().clone(), requested)
        }
    }
}

/// A multi-volume set is not followed: its other parts are other files on the server.
fn open_remote_rar(reader: RangeReader) -> Result<Vec<rars::Archive>, VfsError> {
    Ok(vec![
        rars::ArchiveReader::read_reader(reader).map_err(rar_error)?,
    ])
}

fn copy_error(error: io::Error) -> VfsError {
    VfsError::Io {
        message: error.to_string(),
    }
}

/// Passwords are remembered per local archive file, so asking for one would ask forever.
pub(crate) fn without_password_prompt(error: VfsError) -> VfsError {
    match error {
        VfsError::CredentialRequired | VfsError::InvalidCredential => VfsError::Io {
            message: "password-protected archives cannot be browsed on the server; copy it to a \
                      local folder first"
                .into(),
        },
        other => other,
    }
}

/// Writes one file of whatever archive `reader` holds to `out`, refusing an entry over
/// `limits.max_uncompressed_entry_bytes`. Blocking.
pub(crate) fn copy_remote(
    mut reader: RangeReader,
    inner: &str,
    limits: ArchiveLimits,
    out: impl Write + Clone + 'static,
) -> Result<(), VfsError> {
    let mut out = out;
    let limit = limits.max_uncompressed_entry_bytes;
    let too_large = || VfsError::ArchiveResourceLimit {
        kind: "uncompressedEntryBytes",
    };
    let not_found = || VfsError::NotFound {
        location: inner.to_owned(),
    };
    match detect_remote_format(&mut reader)? {
        RemoteFormat::Zip => {
            let mut archive = zip::ZipArchive::new(reader).map_err(crate::zip_error)?;
            let mut file = archive.by_name(inner).map_err(crate::zip_error)?;
            if file.size() > limit {
                return Err(too_large());
            }
            check_limits(file.size(), file.compressed_size(), limits)?;
            io::copy(&mut file, &mut out).map_err(copy_error)?;
        }
        RemoteFormat::SevenZip => {
            let password = sevenz_rust2::Password::empty();
            let archive =
                sevenz_rust2::Archive::read(&mut reader, &password).map_err(seven_zip_error)?;
            let index = archive
                .files
                .iter()
                .position(|entry| entry.name == inner)
                .ok_or_else(not_found)?;
            if archive.files[index].size > limit {
                return Err(too_large());
            }
            // Only the block holding the file is decoded; an empty file has none.
            if let Some(block) = archive.stream_map.file_block_index[index] {
                // A solid block has to be decoded from its start.
                if archive.stream_map.block_first_file_index[block] < index {
                    reader.start_scan();
                }
                let mut failed = None;
                sevenz_rust2::BlockDecoder::new(1, block, &archive, &password, &mut reader)
                    .for_each_entries(&mut |entry, data| {
                        if entry.name != inner {
                            io::copy(data, &mut io::sink())?;
                            return Ok(true);
                        }
                        failed = io::copy(data, &mut out).err();
                        Ok(false)
                    })
                    .map_err(seven_zip_error)?;
                if let Some(error) = failed {
                    return Err(copy_error(error));
                }
            }
        }
        RemoteFormat::Iso => {
            let (start, size) = crate::containers::iso_span(&mut reader, inner)?;
            if size > limit {
                return Err(too_large());
            }
            reader.seek(SeekFrom::Start(start)).map_err(copy_error)?;
            io::copy(&mut reader.take(size), &mut out).map_err(copy_error)?;
        }
        RemoteFormat::Tar(compression) => {
            reader.start_scan();
            let stream = decode_stream(reader, compression)?;
            crate::copy_tar_entry_from(
                stream,
                std::path::Path::new("remote archive"),
                inner,
                limits,
                &mut out,
            )?;
        }
        RemoteFormat::Rar => {
            let scanning = Arc::clone(&reader.scanning);
            let archives = open_remote_rar(reader)?;
            // Reaching a file of a solid archive means decoding everything before it.
            if archives.iter().any(rars::Archive::is_solid) {
                scanning.store(true, Ordering::Relaxed);
            }
            copy_rar_entry(&archives, inner, limits, None, out)?;
        }
    }
    Ok(())
}

/// Where a file lies in the archive when its bytes are there as they are (a stored ZIP entry or
/// any ISO file), so they can be fetched straight from the provider. Blocking.
pub(crate) fn direct_span(
    mut reader: RangeReader,
    name: &str,
) -> Result<Option<(u64, u64)>, VfsError> {
    match detect_remote_format(&mut reader)? {
        RemoteFormat::Zip => stored_span(reader, name),
        RemoteFormat::Iso => crate::containers::iso_span(&mut reader, name).map(Some),
        _ => Ok(None),
    }
}

/// One child of a folder inside a remote archive, whatever its format.
pub fn list_remote_archive(
    reader: RangeReader,
    requested: &str,
) -> Result<Vec<RemoteZipEntry>, VfsError> {
    Ok(
        list_remote(reader, requested, &RemoteTarListing::default())?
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
        reader,
        inner,
        ArchiveLimits {
            max_uncompressed_entry_bytes: limit,
            ..ArchiveLimits::default()
        },
        out.clone(),
    )?;
    Ok(out.take())
}
