//! Virtual filesystem provider for archive files (task 0076).
//!
//! Archive paths use `archive:///absolute/file.zip!/inner/path`. Codec work is delegated to
//! permissively licensed libraries; this crate owns provider semantics and safety policy only.

mod containers;
mod operation_tar;
mod range_reader;
pub use operation_tar::{OperationTarReader, StagedLocalCopy};
pub use range_reader::{BlockCache, list_remote_archive, read_remote_archive};
pub use range_reader::{
    RangeReadStats, RangeReader, RemoteZipEntry, list_remote_zip, read_remote_zip_entry,
};
use range_reader::{RemoteFormat, detect_remote_format, list_remote, read_remote, stored_span};

use std::{
    collections::{BTreeMap, HashMap},
    fs::{File, OpenOptions},
    io::{Cursor, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
    time::UNIX_EPOCH,
};

use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};
use fm_domain::{
    ArchiveInfo, EntryId, EntryKind, EntryMetadata, EntrySummary, Location, ProviderId,
};
use fm_vfs::{
    CopyCommitOptions, DirectoryPage, EntryRef, FileSystemProvider, ListOptions,
    ProviderCapabilities, ProviderChangeStream, ProviderReadStream, ProviderWriteStream,
    RemoveOptions, VfsError, WriteOptions,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;

mod volumes;
use volumes::{VolumeKind, VolumeReader, VolumeSet, Volumes, classify};

const ARCHIVE_PREFIX: &str = "archive://";
const FILE_PREFIX: &str = "file://";
const ZIP_MAGIC: &[u8] = b"PK";
const SEVEN_Z_MAGIC: &[u8] = b"7z\xBC\xAF\x27\x1C";
const GZIP_MAGIC: &[u8] = b"\x1f\x8b";
const BZIP2_MAGIC: &[u8] = b"BZh";
const XZ_MAGIC: &[u8] = b"\xfd7zXZ\0";
const ZSTD_MAGIC: &[u8] = b"\x28\xb5\x2f\xfd";
const LZ4_MAGIC: &[u8] = b"\x04\x22\x4d\x18";
const RAR4_MAGIC: &[u8] = b"Rar!\x1a\x07\0";
const RAR5_MAGIC: &[u8] = b"Rar!\x1a\x07\x01\0";
const CACHE_ROOT_NAME: &str = "procyon-archive-cache";
const CACHE_SESSION_PREFIX: &str = "session-";
const CACHE_MAX_BYTES: u64 = 512 * 1024 * 1024;
const CACHE_MAX_ENTRIES: usize = 512;

/// The part a local file plays in a split or multi-volume archive set (task 0448).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VolumeRole {
    /// Not part of a set: an ordinary file or single-file archive.
    Standalone,
    /// The enterable entry point of a set made of `parts` files.
    FirstPart {
        /// Number of files in the set.
        parts: usize,
    },
    /// A later part: shown as a member of the set, opened through `first`.
    FollowingPart {
        /// The part to open instead.
        first: PathBuf,
    },
}

/// Classifies `path` against its sibling files. A set with a missing part reports
/// [`VfsError::NotFound`] naming the part.
pub fn volume_role(path: &Path) -> Result<VolumeRole, VfsError> {
    Ok(match classify(path)? {
        Volumes::Single => VolumeRole::Standalone,
        Volumes::Set(set) => VolumeRole::FirstPart {
            parts: set.parts().len(),
        },
        Volumes::Member { first } => VolumeRole::FollowingPart { first },
    })
}

/// How a directory listing should present a local file with respect to volume sets (task 0448).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ListingRole {
    /// An ordinary file: listed as is.
    Standalone,
    /// The one entry that stands for a whole set; `parts` are all its files, in order.
    Leader {
        /// Every file of the set, leader included.
        parts: Vec<PathBuf>,
    },
    /// A part folded into its set's leader: left out of the listing.
    Folded,
}

/// Decides how a listing shows `path`. For a spanned ZIP the `.zip` leads (it is the archive people
/// open) and every `.zNN` folds; for the other kinds the first part leads. A set with a missing part
/// stays [`ListingRole::Standalone`], so its files remain visible and openable to see the error.
#[must_use]
pub fn listing_role(path: &Path) -> ListingRole {
    match classify(path) {
        Ok(Volumes::Single) | Err(_) => ListingRole::Standalone,
        Ok(Volumes::Member { .. }) => ListingRole::Folded,
        Ok(Volumes::Set(set)) => {
            let leader = if set.kind() == VolumeKind::SpannedZip {
                set.parts().last()
            } else {
                set.parts().first()
            };
            if leader.is_some_and(|leader| leader == path) {
                ListingRole::Leader {
                    parts: set.parts().to_vec(),
                }
            } else {
                ListingRole::Folded
            }
        }
    }
}

/// Resource policy applied before an archive entry is expanded.
#[derive(Clone, Copy, Debug)]
pub struct ArchiveLimits {
    /// Largest permitted expanded entry.
    pub max_uncompressed_entry_bytes: u64,
    /// Largest permitted expansion ratio (`uncompressed / compressed`).
    pub max_expansion_ratio: u64,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_uncompressed_entry_bytes: 8 * 1024 * 1024 * 1024,
            max_expansion_ratio: 1_000,
        }
    }
}

/// Provider that exposes supported archive entries as virtual directories.
#[derive(Debug)]
pub struct ArchiveFileSystemProvider {
    tar_listing: Arc<Mutex<Option<TarListing>>>,
    staged_writes: Mutex<HashMap<String, PathBuf>>,
    passwords: Mutex<HashMap<PathBuf, Zeroizing<String>>>,
    extraction_cache: Arc<Mutex<Option<SessionExtractionCache>>>,
    /// Working copies of archives nested one level deep that are being edited, keyed by the
    /// nested archive's root URI (`archive://outer.zip!/dir/inner.zip!`).
    nested_edits: Mutex<HashMap<String, NestedEdit>>,
    edit_directory: Option<tempfile::TempDir>,
    limits: ArchiveLimits,
    remote_source: RemoteArchiveSource,
    /// Blocks of remote archives, shared by every list and read of this provider (task 0499).
    block_cache: Arc<BlockCache>,
}

/// An editable temporary copy of a ZIP stored inside another ZIP. Changes accumulate here and
/// only replace the entry in the outer archive when the caller commits them.
#[derive(Debug)]
struct NestedEdit {
    working: PathBuf,
    outer_path: PathBuf,
    /// Entry path of the nested archive inside the outer archive.
    container: String,
    /// The outer archive as it was when the copy was taken; a commit refuses to overwrite a
    /// changed outer archive.
    outer_fingerprint: FileFingerprint,
    dirty: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileFingerprint {
    len: u64,
    modified_nanos: u128,
}

impl FileFingerprint {
    fn of(path: &Path) -> Result<Self, VfsError> {
        let metadata = std::fs::metadata(path).map_err(|error| io_error(error, path))?;
        let modified = metadata
            .modified()
            .map_err(|error| io_error(error, path))?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        Ok(Self {
            len: metadata.len(),
            modified_nanos: modified,
        })
    }
}

/// A nested archive with changes that have not been written back to its containing archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingArchiveEdit {
    /// Root location of the nested archive (`archive://outer.zip!/inner.zip!`).
    pub root: Location,
    /// File name of the nested archive.
    pub name: String,
}

/// Content-derived archive details that do not require walking the virtual directory tree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArchiveSummaryMetadata {
    /// Canonical content-derived format label (`zip`, `7z`, `tar.gz`, and so on).
    pub format: &'static str,
    /// Sum of packed entry payloads, or the compressed stream size for compressed tar families.
    pub compressed_size: Option<u64>,
}

impl Default for ArchiveFileSystemProvider {
    fn default() -> Self {
        Self::with_limits(ArchiveLimits::default())
    }
}

impl ArchiveFileSystemProvider {
    /// Creates an archive provider with an empty backend-session credential cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Detects the archive format from content and returns its packed payload size when the
    /// underlying format exposes that value without extracting entries.
    pub async fn summary_metadata(
        &self,
        location: &Location,
    ) -> Result<ArchiveSummaryMetadata, VfsError> {
        let parsed = self.resolve(location).await?;
        let password = self.password_for(&parsed.archive_path);
        tokio::task::spawn_blocking(move || {
            summary_metadata_for_path(
                &parsed.archive_path,
                parsed.window,
                password.as_ref().map(|value| value.as_str()),
            )
        })
        .await
        .map_err(join_error)?
    }

    /// Creates a provider with explicit decompression-bomb limits.
    #[must_use]
    pub fn with_limits(limits: ArchiveLimits) -> Self {
        Self {
            tar_listing: Arc::default(),
            staged_writes: Mutex::new(HashMap::new()),
            passwords: Mutex::new(HashMap::new()),
            extraction_cache: Arc::new(Mutex::new(SessionExtractionCache::new().ok())),
            nested_edits: Mutex::new(HashMap::new()),
            edit_directory: tempfile::Builder::new()
                .prefix("procyon-archive-edit-")
                .tempdir()
                .ok(),
            limits,
            remote_source: RemoteArchiveSource::default(),
            block_cache: Arc::new(BlockCache::new(128)),
        }
    }

    /// Lets this provider browse ZIP archives stored on other providers through ranged reads
    /// (task 0499). Without it, such locations are unsupported.
    #[must_use]
    pub fn with_remote_source(mut self, source: RemoteArchiveSource) -> Self {
        self.remote_source = source;
        self
    }

    /// A reader over the remote archive file of `parsed`, and the entry it reads.
    async fn remote_reader(
        &self,
        remote: &Location,
        cancellation: CancellationToken,
    ) -> Result<RangeReader, VfsError> {
        let provider = self.remote_source.provider(remote)?;
        let entry = EntryRef {
            id: stable_id(remote),
            location: remote.clone(),
        };
        let size = provider.file_size(&entry, cancellation.clone()).await?;
        Ok(RangeReader::new(provider, entry, size, cancellation)?
            .with_cache(Arc::clone(&self.block_cache)))
    }

    /// A stream of `length` bytes from `offset` of one file of a remote ZIP. A stored entry is
    /// fetched straight from the provider, so nothing is held in memory; any other entry is
    /// inflated into memory first (bounded by [`REMOTE_ENTRY_LIMIT`]).
    async fn remote_entry_stream(
        &self,
        remote: &Location,
        inner: String,
        offset: u64,
        length: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        if inner.is_empty() {
            return Err(VfsError::IsADirectory {
                location: remote.uri.clone(),
            });
        }
        let reader = self.remote_reader(remote, cancellation.clone()).await?;
        let provider = reader.provider();
        let entry = reader.entry().clone();
        let name = inner.clone();
        let span = tokio::task::spawn_blocking(move || {
            let mut reader = reader;
            if detect_remote_format(&mut reader)? == RemoteFormat::Zip {
                stored_span(reader, &name)
            } else {
                Ok(None)
            }
        })
        .await
        .map_err(join_error)??;
        if let Some((start, size)) = span {
            let available = size.saturating_sub(offset);
            let wanted = length.map_or(available, |length| length.min(available));
            return provider
                .read_range(
                    &entry,
                    start.saturating_add(offset),
                    Some(wanted),
                    cancellation,
                )
                .await;
        }
        let bytes = self.read_remote_entry(remote, inner, cancellation).await?;
        let begin = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        let end = length
            .and_then(|length| usize::try_from(length).ok())
            .map_or(bytes.len(), |length| {
                begin.saturating_add(length).min(bytes.len())
            });
        Ok(Box::pin(Cursor::new(bytes[begin..end].to_vec())))
    }

    /// Reads one file of a remote ZIP into memory, fetching only the blocks that hold it.
    async fn read_remote_entry(
        &self,
        remote: &Location,
        inner: String,
        cancellation: CancellationToken,
    ) -> Result<Vec<u8>, VfsError> {
        if inner.is_empty() {
            return Err(VfsError::IsADirectory {
                location: remote.uri.clone(),
            });
        }
        let reader = self.remote_reader(remote, cancellation).await?;
        let limits = ArchiveLimits {
            max_uncompressed_entry_bytes: self
                .limits
                .max_uncompressed_entry_bytes
                .min(REMOTE_ENTRY_LIMIT),
            ..self.limits
        };
        tokio::task::spawn_blocking(move || read_remote(reader, &inner, limits))
            .await
            .map_err(join_error)?
    }

    /// Caches an archive password in owned, zeroizing memory for this provider session.
    pub fn cache_password(&self, location: &Location, password: String) -> Result<(), VfsError> {
        let archive_path = ParsedArchiveLocation::parse(location)?.archive_path;
        self.passwords
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(archive_path, Zeroizing::new(password));
        Ok(())
    }

    /// Parses a read location and, for archives inside archives, expands each level into the
    /// session cache so `archive_path` is always a real local file.
    async fn resolve(&self, location: &Location) -> Result<ParsedArchiveLocation, VfsError> {
        let mut parsed = ParsedArchiveLocation::parse(location)?;
        if parsed.remote.is_some() {
            // Remote archives are served by the ranged ZIP paths, never as a local file.
            return unsupported(ProviderCapabilities::WRITE);
        }
        if parsed.nested.is_empty() {
            // Reject a later part of a split set (and a set with a missing part) up front.
            volume_set(&parsed.archive_path)?;
            return Ok(parsed);
        }
        if parsed.nested.len() == 1
            && let Some(working) = self.edit_working_copy(location)
        {
            // Show the pending changes rather than the stale copy inside the outer archive.
            parsed.archive_path = working;
            parsed.nested.clear();
            return Ok(parsed);
        }
        let depth = parsed.nested.len();
        let cache = self.extraction_cache.clone();
        let limits = self.limits;
        let mut password = self.password_for(&parsed.archive_path);
        tokio::task::spawn_blocking(move || {
            for container in std::mem::take(&mut parsed.nested) {
                let password = password.take();
                let password = password.as_ref().map(|value| value.as_str());
                let (path, window) = open_nested(
                    &cache,
                    &parsed.archive_path,
                    parsed.window,
                    &container,
                    limits,
                    password,
                )?;
                parsed.archive_path = path;
                parsed.window = window;
            }
            parsed.read_only = depth > 1
                || archive_format(&parsed.archive_path, parsed.window)? != ArchiveFormat::Zip;
            Ok(parsed)
        })
        .await
        .map_err(join_error)?
    }

    fn edit_working_copy(&self, location: &Location) -> Option<PathBuf> {
        let key = nested_root_key(location)?;
        self.nested_edits
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&key)
            .map(|edit| edit.working.clone())
    }

    /// Parses a mutation target. A location inside an archive nested one level deep is redirected
    /// to an editable working copy of that archive, returned with its edit key so the caller can
    /// mark it changed once the mutation succeeded.
    async fn writable_target(
        &self,
        location: &Location,
    ) -> Result<(ParsedArchiveLocation, Option<String>), VfsError> {
        let mut parsed = ParsedArchiveLocation::parse(location)?;
        match parsed.nested.len() {
            0 => Ok((parsed, None)),
            1 => {
                let key = nested_root_key(location).ok_or_else(|| invalid(location))?;
                parsed.archive_path = self.ensure_edit(&key, &parsed).await?;
                parsed.nested.clear();
                Ok((parsed, Some(key)))
            }
            _ => unsupported(ProviderCapabilities::WRITE),
        }
    }

    async fn ensure_edit(
        &self,
        key: &str,
        parsed: &ParsedArchiveLocation,
    ) -> Result<PathBuf, VfsError> {
        if let Some(edit) = self
            .nested_edits
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(key)
        {
            return Ok(edit.working.clone());
        }
        let directory = self
            .edit_directory
            .as_ref()
            .map(|directory| directory.path().to_path_buf())
            .ok_or_else(|| VfsError::Io {
                message: "the archive edit directory is unavailable".into(),
            })?;
        let outer_path = parsed.archive_path.clone();
        let container = parsed.nested[0].clone();
        let password = self.password_for(&outer_path);
        let limits = self.limits;
        let (working, outer_fingerprint) = tokio::task::spawn_blocking(move || {
            require_zip_mutation(&outer_path, ProviderCapabilities::WRITE)?;
            let outer_fingerprint = FileFingerprint::of(&outer_path)?;
            let working = directory.join(format!("{}.zip", Uuid::new_v4()));
            extract_zip_entry_to_file(
                &outer_path,
                None,
                &container,
                limits,
                password.as_ref().map(|value| value.as_str()),
                &working,
            )?;
            if detect_format(&working)? != ArchiveFormat::Zip {
                let _ = std::fs::remove_file(&working);
                return unsupported(ProviderCapabilities::WRITE);
            }
            Ok::<_, VfsError>((working, outer_fingerprint))
        })
        .await
        .map_err(join_error)??;
        let mut edits = self
            .nested_edits
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(existing) = edits.get(key) {
            // A concurrent mutation created the copy first; keep that one.
            let _ = std::fs::remove_file(&working);
            return Ok(existing.working.clone());
        }
        edits.insert(
            key.to_owned(),
            NestedEdit {
                working: working.clone(),
                outer_path: parsed.archive_path.clone(),
                container: parsed.nested[0].clone(),
                outer_fingerprint,
                dirty: false,
            },
        );
        Ok(working)
    }

    fn mark_edited(&self, key: Option<String>) {
        let Some(key) = key else { return };
        if let Some(edit) = self
            .nested_edits
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get_mut(&key)
        {
            edit.dirty = true;
        }
    }

    /// Nested archives whose changes have not been written back yet.
    #[must_use]
    pub fn pending_edits(&self) -> Vec<PendingArchiveEdit> {
        let edits = self
            .nested_edits
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut pending: Vec<PendingArchiveEdit> = edits
            .iter()
            .filter(|(_, edit)| edit.dirty)
            .map(|(key, edit)| PendingArchiveEdit {
                root: Location::new(ProviderId::new("archive"), key.clone()),
                name: edit
                    .container
                    .rsplit('/')
                    .next()
                    .unwrap_or(&edit.container)
                    .to_owned(),
            })
            .collect();
        pending.sort_by(|left, right| left.root.uri.cmp(&right.root.uri));
        pending
    }

    /// Writes a nested archive's changes into its containing archive, replacing the entry.
    ///
    /// Fails without touching either archive when the containing archive changed since the
    /// nested copy was taken; the pending changes are then kept so they can be discarded.
    pub async fn commit_edit(&self, root: &Location) -> Result<(), VfsError> {
        let key = root.uri.clone();
        let (working, outer_path, container, fingerprint) = {
            let edits = self
                .nested_edits
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let edit = edits.get(&key).ok_or_else(|| VfsError::NotFound {
                location: key.clone(),
            })?;
            (
                edit.working.clone(),
                edit.outer_path.clone(),
                edit.container.clone(),
                edit.outer_fingerprint,
            )
        };
        tokio::task::spawn_blocking(move || {
            if FileFingerprint::of(&outer_path)? != fingerprint {
                return Err(VfsError::Io {
                    message: "the containing archive changed while the nested archive was open; \
                              the changes were not written back"
                        .into(),
                });
            }
            rewrite_zip(
                &outer_path,
                Rewrite::AddFile {
                    inner: &container,
                    staging: &working,
                    overwrite: true,
                    // The nested archive is already compressed; storing it keeps it readable in
                    // place afterwards.
                    method: zip::CompressionMethod::Stored,
                },
                &CancellationToken::new(),
            )
        })
        .await
        .map_err(join_error)??;
        self.nested_edits
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&key);
        Ok(())
    }

    /// Throws away a nested archive's pending changes.
    pub fn discard_edit(&self, root: &Location) {
        let removed = self
            .nested_edits
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&root.uri);
        if let Some(edit) = removed {
            let _ = std::fs::remove_file(edit.working);
        }
    }

    fn password_for(&self, archive_path: &Path) -> Option<Zeroizing<String>> {
        self.passwords
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(archive_path)
            .map(|password| Zeroizing::new(password.to_string()))
    }
}

/// Where an archive being created reports how far it is, and where a paused job waits (task 0498).
pub trait ArchiveProgress: Send + Sync {
    /// Adds source bytes read since the last call (batched to roughly 4 MiB).
    fn report_bytes(&self, bytes: u64);
    /// Adds files fully written.
    fn report_files(&self, _files: u64) {}
    /// Called between chunks; blocks while the job is paused.
    fn checkpoint(&self) {}
}

/// Ignores progress.
pub struct NoProgress;

impl ArchiveProgress for NoProgress {
    fn report_bytes(&self, _bytes: u64) {}
}

/// Bytes gathered before they are reported.
const PROGRESS_BATCH_BYTES: u64 = 4 * 1024 * 1024;

/// A source file read that reports progress, honours a pause and stops on cancellation, so a
/// 5 GB file neither hides behind one long call nor is read into memory whole.
struct ProgressReader<'a, R> {
    inner: R,
    progress: &'a dyn ArchiveProgress,
    cancellation: &'a CancellationToken,
    pending: u64,
}

impl<'a, R: Read> ProgressReader<'a, R> {
    fn new(
        inner: R,
        progress: &'a dyn ArchiveProgress,
        cancellation: &'a CancellationToken,
    ) -> Self {
        Self {
            inner,
            progress,
            cancellation,
            pending: 0,
        }
    }

    fn flush(&mut self) {
        if self.pending > 0 {
            self.progress.report_bytes(self.pending);
            self.pending = 0;
        }
    }
}

impl<R: Read> Read for ProgressReader<'_, R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        self.progress.checkpoint();
        if self.cancellation.is_cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        let count = self.inner.read(out)?;
        self.pending += count as u64;
        if count == 0 || self.pending >= PROGRESS_BATCH_BYTES {
            self.flush();
        }
        Ok(count)
    }
}

impl<R> Drop for ProgressReader<'_, R> {
    fn drop(&mut self) {
        if self.pending > 0 {
            self.progress.report_bytes(self.pending);
        }
    }
}

/// A cancelled job surfaces as `Cancelled`, whatever error the interrupted read produced.
fn or_cancelled<T>(
    result: Result<T, VfsError>,
    cancellation: &CancellationToken,
) -> Result<T, VfsError> {
    match result {
        Err(_) if cancellation.is_cancelled() => Err(VfsError::Cancelled),
        other => other,
    }
}

/// Creates a ZIP archive from local filesystem entries.
///
/// The archive is written to a sibling temporary file and renamed only after
/// `finish` and `sync_all` succeed.  Callers retain ownership of the selected
/// paths; this helper never removes them.
pub fn create_zip_archive(
    destination: &Path,
    sources: &[PathBuf],
    compression_level: Option<i64>,
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    let result = create_zip_archive_inner(
        destination,
        sources,
        compression_level,
        progress,
        cancellation,
    );
    or_cancelled(result, cancellation)
}

fn create_zip_archive_inner(
    destination: &Path,
    sources: &[PathBuf],
    compression_level: Option<i64>,
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    if destination.exists() {
        return Err(VfsError::AlreadyExists {
            location: destination.display().to_string(),
        });
    }
    let parent = destination
        .parent()
        .ok_or_else(|| VfsError::InvalidLocation {
            location: destination.display().to_string(),
        })?;
    let temporary = parent.join(format!(".fm-archive-create-{}.tmp", Uuid::new_v4()));
    let mut guard = TemporaryFileGuard::new(temporary.clone());
    let file = File::create(&temporary).map_err(|error| io_error(error, &temporary))?;
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(compression_level);
    let mut writer = zip::ZipWriter::new(file);
    for source in sources {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let name = source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| VfsError::InvalidLocation {
                location: source.display().to_string(),
            })?;
        append_zip_path(
            &mut writer,
            source,
            Path::new(name),
            options,
            progress,
            cancellation,
        )?;
    }
    let file = writer.finish().map_err(zip_error)?;
    file.sync_all()
        .map_err(|error| io_error(error, &temporary))?;
    if cancellation.is_cancelled() {
        return Err(VfsError::Cancelled);
    }
    std::fs::rename(&temporary, destination).map_err(|error| io_error(error, destination))?;
    guard.disarm();
    Ok(())
}

/// Creates a 7z archive from local filesystem entries using the maintained
/// `sevenz-rust2` backend.  Like ZIP creation, publication is transactional.
pub fn create_7z_archive(
    destination: &Path,
    sources: &[PathBuf],
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    let result = create_7z_archive_inner(destination, sources, progress, cancellation);
    or_cancelled(result, cancellation)
}

fn create_7z_archive_inner(
    destination: &Path,
    sources: &[PathBuf],
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    if destination.exists() {
        return Err(VfsError::AlreadyExists {
            location: destination.display().to_string(),
        });
    }
    let parent = destination
        .parent()
        .ok_or_else(|| VfsError::InvalidLocation {
            location: destination.display().to_string(),
        })?;
    let temporary = parent.join(format!(".fm-archive-create-{}.tmp", Uuid::new_v4()));
    let mut guard = TemporaryFileGuard::new(temporary.clone());
    let mut writer = sevenz_rust2::ArchiveWriter::create(&temporary).map_err(seven_zip_error)?;
    for source in sources {
        let name = source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| VfsError::InvalidLocation {
                location: source.display().to_string(),
            })?;
        append_7z_path(&mut writer, source, Path::new(name), progress, cancellation)?;
    }
    if cancellation.is_cancelled() {
        return Err(VfsError::Cancelled);
    }
    let file = writer.finish().map_err(|error| VfsError::Io {
        message: error.to_string(),
    })?;
    file.sync_all()
        .map_err(|error| io_error(error, &temporary))?;
    drop(file);
    std::fs::rename(&temporary, destination).map_err(|error| io_error(error, destination))?;
    guard.disarm();
    Ok(())
}

fn append_7z_path(
    writer: &mut sevenz_rust2::ArchiveWriter<File>,
    source: &Path,
    name: &Path,
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    if cancellation.is_cancelled() {
        return Err(VfsError::Cancelled);
    }
    let entry_name = name.to_string_lossy().replace('\\', "/");
    let metadata = std::fs::symlink_metadata(source).map_err(|error| io_error(error, source))?;
    if metadata.file_type().is_symlink() {
        return Err(VfsError::Io {
            message: format!("refusing to archive symbolic link {}", source.display()),
        });
    }
    if metadata.is_dir() {
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_directory(&entry_name),
                None::<&[u8]>,
            )
            .map_err(seven_zip_error)?;
        for child in std::fs::read_dir(source).map_err(|error| io_error(error, source))? {
            let child = child.map_err(|error| io_error(error, source))?;
            append_7z_path(
                writer,
                &child.path(),
                &name.join(child.file_name()),
                progress,
                cancellation,
            )?;
        }
    } else if metadata.is_file() {
        let input = File::open(source).map_err(|error| io_error(error, source))?;
        let reader = ProgressReader::new(input, progress, cancellation);
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file(&entry_name),
                Some(reader),
            )
            .map_err(seven_zip_error)?;
        progress.report_files(1);
    }
    Ok(())
}

fn append_zip_path(
    writer: &mut zip::ZipWriter<File>,
    source: &Path,
    name: &Path,
    options: zip::write::SimpleFileOptions,
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    if cancellation.is_cancelled() {
        return Err(VfsError::Cancelled);
    }
    let entry_name = name.to_string_lossy().replace('\\', "/");
    let metadata = std::fs::symlink_metadata(source).map_err(|error| io_error(error, source))?;
    if metadata.file_type().is_symlink() {
        return Err(VfsError::Io {
            message: format!("refusing to archive symbolic link {}", source.display()),
        });
    }
    if metadata.is_dir() {
        writer
            .add_directory(format!("{entry_name}/"), options)
            .map_err(zip_error)?;
        for child in std::fs::read_dir(source).map_err(|error| io_error(error, source))? {
            let child = child.map_err(|error| io_error(error, source))?;
            append_zip_path(
                writer,
                &child.path(),
                &name.join(child.file_name()),
                options,
                progress,
                cancellation,
            )?;
        }
    } else if metadata.is_file() {
        writer.start_file(entry_name, options).map_err(zip_error)?;
        let input = File::open(source).map_err(|error| io_error(error, source))?;
        let mut reader = ProgressReader::new(input, progress, cancellation);
        std::io::copy(&mut reader, writer).map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?;
        progress.report_files(1);
    }
    Ok(())
}

#[async_trait]
impl FileSystemProvider for ArchiveFileSystemProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new("archive")
    }

    fn schemes(&self) -> &'static [&'static str] {
        &["archive"]
    }

    fn validate_location(&self, location: &Location) -> Result<(), VfsError> {
        ParsedArchiveLocation::parse(location).map(|_| ())
    }

    fn capabilities(&self) -> ProviderCapabilities {
        // The scheme-level baseline is intentionally read-only. Callers with a location use
        // `capabilities_for`, which adds mutation only for ZIP.
        // `CHECKSUM` rides along with `READ`: a checksum is just a streamed
        // read of the decompressed entry (task 0077, spec §6).
        // `RANDOM_ACCESS`: stored ZIP entries are read in place and every other entry is extracted
        // once into the bounded session cache, so a byte range never re-expands the whole entry
        // (task 0269).
        ProviderCapabilities::LIST
            | ProviderCapabilities::READ
            | ProviderCapabilities::CHECKSUM
            | ProviderCapabilities::RANDOM_ACCESS
    }

    fn capabilities_for(&self, location: &Location) -> Result<ProviderCapabilities, VfsError> {
        let parsed = ParsedArchiveLocation::parse(location)?;
        let mut capabilities = self.capabilities();
        if parsed.remote.is_some() {
            return Ok(capabilities);
        }
        // Archives nested one level deep are edited through a working copy that is written back
        // on request; deeper levels stay read-only.
        if parsed.nested.len() <= 1 && is_editable_zip(&parsed.archive_path)? {
            capabilities |= ProviderCapabilities::WRITE
                | ProviderCapabilities::CREATE_DIRECTORY
                | ProviderCapabilities::DELETE;
        }
        Ok(capabilities)
    }

    async fn list(
        &self,
        location: &Location,
        options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        check_request(location, options.page_size, &cancellation)?;
        if let Some(remote) = ParsedArchiveLocation::parse(location)?.remote {
            let requested = ParsedArchiveLocation::parse(location)?.inner;
            let reader = self.remote_reader(&remote, cancellation.clone()).await?;
            let entries = tokio::task::spawn_blocking(move || list_remote(reader, &requested))
                .await
                .map_err(join_error)??;
            return paginate(entries, options, location, false);
        }
        let parsed = self.resolve(location).await?;
        let requested = parsed.inner.clone();
        let archive_path = parsed.archive_path.clone();
        let read_only = parsed.read_only;
        let window = parsed.window;
        let password = self.password_for(&archive_path);
        let cache = Arc::clone(&self.tar_listing);
        let (entries, writable) = tokio::task::spawn_blocking(move || {
            let entries = if let ArchiveFormat::Tar(compression) =
                archive_format(&archive_path, window)?
                && compression != TarCompression::None
            {
                let key = CacheKey::new(&archive_path, window, "")?;
                let mut cached = cache.lock().unwrap_or_else(|error| error.into_inner());
                if !cached.as_ref().is_some_and(|listing| listing.key == key) {
                    let entries = scan_tar(&archive_path, compression)?;
                    if entries.len() > 100_000 {
                        return Ok((collect_children(entries, &requested)?, false));
                    }
                    if CacheKey::new(&archive_path, window, "")? != key {
                        return Err(VfsError::Io {
                            message: "Archive changed while listing".into(),
                        });
                    }
                    *cached = Some(TarListing { key, entries });
                }
                collect_children(
                    cached
                        .iter()
                        .flat_map(|listing| listing.entries.iter().cloned()),
                    &requested,
                )?
            } else {
                list_archive(
                    &archive_path,
                    window,
                    &requested,
                    password.as_ref().map(|value| value.as_str()),
                )?
            };
            Ok::<_, VfsError>((entries, !read_only && is_editable_zip(&archive_path)?))
        })
        .await
        .map_err(join_error)??;
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        paginate(entries, options, location, writable)
    }

    async fn metadata(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        let summary = self.inspect(entry, cancellation).await?;
        let archive = if summary.kind == EntryKind::File
            && ParsedArchiveLocation::parse(&entry.location)?
                .remote
                .is_none()
        {
            let parsed = self.resolve(&entry.location).await?;
            tokio::task::spawn_blocking(move || {
                zip_entry_archive_info(&parsed.archive_path, parsed.window, &parsed.inner)
            })
            .await
            .map_err(join_error)??
        } else {
            None
        };
        Ok(EntryMetadata {
            entry_id: summary.id,
            permissions: None,
            ownership: None,
            extended_attributes: BTreeMap::new(),
            checksums: BTreeMap::new(),
            image_dimensions: None,
            media: None,
            archive,
            plugin_fields: BTreeMap::new(),
        })
    }

    async fn inspect(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntrySummary, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        if let Some(remote) = ParsedArchiveLocation::parse(&entry.location)?.remote
            && ParsedArchiveLocation::parse(&entry.location)?
                .inner
                .is_empty()
        {
            let name = remote.name().map_err(|_| invalid(&entry.location))?;
            return Ok(EntrySummary {
                id: stable_id(&entry.location),
                location: entry.location.clone(),
                name,
                kind: EntryKind::Directory,
                size: None,
                modified_at: None,
                created_at: None,
                hidden: false,
                read_only: true,
                extension: None,
                mime_type: None,
                icon_key: None,
                metadata_revision: 0,
                git_status: None,
                availability: None,
                cloud_provider: None,
            });
        }
        let parsed = self.resolve(&entry.location).await?;
        if parsed.inner.is_empty() {
            // The archive root has no parent listing to find itself in. Describe it directly so
            // callers (e.g. the pane's writability check) see a real directory instead of an error.
            let archive_path = parsed.archive_path;
            let read_only = parsed.read_only;
            // A nested archive's cached copy has a generated name; show the entry's own name.
            let name = if read_only {
                entry.location.name().ok()
            } else {
                archive_path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            }
            .ok_or_else(|| invalid(&entry.location))?;
            let writable = tokio::task::spawn_blocking(move || {
                is_editable_zip(&archive_path).map(|editable| !read_only && editable)
            })
            .await
            .map_err(join_error)??;
            return Ok(EntrySummary {
                id: stable_id(&entry.location),
                location: entry.location.clone(),
                name,
                kind: EntryKind::Directory,
                size: None,
                modified_at: None,
                created_at: None,
                hidden: false,
                read_only: !writable,
                extension: None,
                mime_type: None,
                icon_key: None,
                metadata_revision: 0,
                git_status: None,
                availability: None,
                cloud_provider: None,
            });
        }
        let parent = entry
            .location
            .parent()
            .map_err(|_| invalid(&entry.location))?
            .ok_or_else(|| VfsError::IsADirectory {
                location: entry.location.uri.clone(),
            })?;
        let name = entry
            .location
            .name()
            .map_err(|_| invalid(&entry.location))?;
        self.list(
            &parent,
            ListOptions {
                page_size: usize::MAX,
                continuation_token: None,
            },
            cancellation,
        )
        .await?
        .entries
        .into_iter()
        .find(|candidate| candidate.name == name)
        .ok_or_else(|| VfsError::NotFound {
            location: entry.location.uri.clone(),
        })
    }

    async fn file_size(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<u64, VfsError> {
        let summary = self.inspect(entry, cancellation).await?;
        summary.size.ok_or_else(|| VfsError::IsADirectory {
            location: entry.location.uri.clone(),
        })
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
        let destination = location.join(name).map_err(|_| invalid(location))?;
        let (parsed, edit_key) = self.writable_target(&destination).await?;
        let archive_path = parsed.archive_path;
        let inner = format!("{}/", parsed.inner);
        let rewrite_cancellation = cancellation.clone();
        tokio::task::spawn_blocking(move || {
            require_zip_mutation(&archive_path, ProviderCapabilities::CREATE_DIRECTORY)?;
            rewrite_zip(
                &archive_path,
                Rewrite::AddDirectory(&inner),
                &rewrite_cancellation,
            )
        })
        .await
        .map_err(join_error)??;
        self.mark_edited(edit_key);
        Ok(EntryRef {
            id: stable_id(&destination),
            location: destination,
        })
    }

    async fn rename(
        &self,
        _source: &EntryRef,
        _destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        unsupported(ProviderCapabilities::RENAME)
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
        let (parsed, edit_key) = self.writable_target(&entry.location).await?;
        if parsed.inner.is_empty() {
            return Err(invalid(&entry.location));
        }
        let archive_path = parsed.archive_path;
        let inner = parsed.inner;
        let rewrite_cancellation = cancellation.clone();
        tokio::task::spawn_blocking(move || {
            require_zip_mutation(&archive_path, ProviderCapabilities::DELETE)?;
            rewrite_zip(
                &archive_path,
                Rewrite::Remove {
                    inner: &inner,
                    recursive: options.recursive,
                },
                &rewrite_cancellation,
            )
        })
        .await
        .map_err(join_error)??;
        self.mark_edited(edit_key);
        Ok(())
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let parsed = ParsedArchiveLocation::parse(&entry.location)?;
        if let Some(remote) = parsed.remote {
            return self
                .remote_entry_stream(&remote, parsed.inner, 0, None, cancellation)
                .await;
        }
        let parsed = self.resolve(&entry.location).await?;
        if parsed.inner.is_empty() {
            return Err(VfsError::IsADirectory {
                location: entry.location.uri.clone(),
            });
        }
        let archive_path = parsed.archive_path;
        let window = parsed.window;
        let inner = parsed.inner;
        let password = self.password_for(&archive_path);
        let limits = self.limits;
        let extraction_cache = self.extraction_cache.clone();
        let bytes = tokio::task::spawn_blocking(move || {
            if archive_format(&archive_path, window)? == ArchiveFormat::Rar {
                read_cached_rar_entry(
                    &extraction_cache,
                    &archive_path,
                    &inner,
                    limits,
                    password.as_ref().map(|value| value.as_str()),
                )
            } else {
                read_archive_entry(
                    &archive_path,
                    window,
                    &inner,
                    limits,
                    password.as_ref().map(|value| value.as_str()),
                )
            }
        })
        .await
        .map_err(join_error)??;
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        Ok(Box::pin(Cursor::new(bytes)))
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
        let parsed = ParsedArchiveLocation::parse(&entry.location)?;
        if let Some(remote) = parsed.remote {
            return self
                .remote_entry_stream(&remote, parsed.inner, offset, length, cancellation)
                .await;
        }
        let parsed = self.resolve(&entry.location).await?;
        if parsed.inner.is_empty() {
            return Err(VfsError::IsADirectory {
                location: entry.location.uri.clone(),
            });
        }
        let password = self.password_for(&parsed.archive_path);
        let limits = self.limits;
        let extraction_cache = self.extraction_cache.clone();
        let source = tokio::task::spawn_blocking(move || {
            locate_range_source(
                &extraction_cache,
                &parsed.archive_path,
                parsed.window,
                &parsed.inner,
                limits,
                password.as_ref().map(|value| value.as_str()),
            )
        })
        .await
        .map_err(join_error)??;
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let available = source.length.saturating_sub(offset);
        let wanted = length.map_or(available, |length| length.min(available));
        let mut file = tokio::fs::File::open(&source.path)
            .await
            .map_err(|error| io_error(error, &source.path))?;
        tokio::io::AsyncSeekExt::seek(
            &mut file,
            std::io::SeekFrom::Start(source.start.saturating_add(offset)),
        )
        .await
        .map_err(|error| io_error(error, &source.path))?;
        Ok(Box::pin(tokio::io::AsyncReadExt::take(file, wanted)))
    }

    async fn open_write(
        &self,
        destination: &Location,
        _options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let (parsed, _) = self.writable_target(destination).await?;
        let archive_path = parsed.archive_path.clone();
        tokio::task::spawn_blocking(move || {
            require_zip_mutation(&archive_path, ProviderCapabilities::WRITE)
        })
        .await
        .map_err(join_error)??;
        let parent = parsed
            .archive_path
            .parent()
            .ok_or_else(|| invalid(destination))?;
        let staging = parent.join(format!(".fm-archive-entry-{}.tmp", Uuid::new_v4()));
        let file = tokio::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&staging)
            .await
            .map_err(|error| io_error(error, &staging))?;
        self.staged_writes
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(destination.uri.clone(), staging);
        Ok(Box::pin(file))
    }

    async fn commit_copy(
        &self,
        _source: &EntryRef,
        temporary: &Location,
        destination: &Location,
        options: CopyCommitOptions,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let staging = self
            .staged_writes
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&temporary.uri)
            .ok_or_else(|| invalid(temporary))?;
        let (parsed, edit_key) = self.writable_target(destination).await?;
        let archive_path = parsed.archive_path;
        let inner = parsed.inner;
        let staging_for_worker = staging.clone();
        let rewrite_cancellation = cancellation.clone();
        let result = tokio::task::spawn_blocking(move || {
            require_zip_mutation(&archive_path, ProviderCapabilities::WRITE)?;
            rewrite_zip(
                &archive_path,
                Rewrite::AddFile {
                    inner: &inner,
                    staging: &staging_for_worker,
                    overwrite: options.overwrite,
                    method: zip::CompressionMethod::Deflated,
                },
                &rewrite_cancellation,
            )
        })
        .await
        .map_err(join_error)?;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&staging).await;
        }
        result?;
        self.mark_edited(edit_key);
        Ok(EntryRef {
            id: stable_id(destination),
            location: destination.clone(),
        })
    }

    async fn discard_copy(
        &self,
        temporary: &Location,
        _cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        let staging = self
            .staged_writes
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&temporary.uri);
        if let Some(staging) = staging {
            match tokio::fs::remove_file(&staging).await {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(io_error(error, &staging)),
            }
        }
        Ok(())
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<ProviderChangeStream, VfsError> {
        unsupported(ProviderCapabilities::WATCH)
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct CacheKey {
    archive_path: PathBuf,
    window: Option<ByteWindow>,
    /// Size and modification time of the archive file, or of every part of a volume set (task
    /// 0448), so a change to any part invalidates the cached expansion.
    versions: Vec<(u64, u128)>,
    inner: String,
}

impl CacheKey {
    fn new(archive_path: &Path, window: Option<ByteWindow>, inner: &str) -> Result<Self, VfsError> {
        let files = match volume_set(archive_path) {
            Ok(Some(set)) if window.is_none() => set.parts().to_vec(),
            _ => vec![archive_path.to_path_buf()],
        };
        let versions = files
            .iter()
            .map(|file| {
                let metadata = std::fs::metadata(file).map_err(|error| io_error(error, file))?;
                let modified = metadata
                    .modified()
                    .map_err(|error| io_error(error, file))?
                    .duration_since(UNIX_EPOCH)
                    .map_err(|_| VfsError::Io {
                        message: format!(
                            "archive modification time is invalid: {}",
                            file.display()
                        ),
                    })?;
                Ok((metadata.len(), modified.as_nanos()))
            })
            .collect::<Result<Vec<_>, VfsError>>()?;
        Ok(Self {
            archive_path: archive_path.to_path_buf(),
            window,
            versions,
            inner: inner.to_owned(),
        })
    }
}

#[derive(Debug)]
struct CachedEntry {
    path: PathBuf,
    size: u64,
    last_used: u64,
}

#[derive(Debug)]
struct SessionExtractionCache {
    _lock: File,
    directory: tempfile::TempDir,
    entries: HashMap<CacheKey, CachedEntry>,
    total_bytes: u64,
    clock: u64,
}

impl SessionExtractionCache {
    fn new() -> std::io::Result<Self> {
        let root = std::env::temp_dir().join(CACHE_ROOT_NAME);
        Self::new_in(&root)
    }

    fn new_in(root: &Path) -> std::io::Result<Self> {
        create_private_directory(root)?;
        cleanup_abandoned_cache_sessions(root);
        let directory = tempfile::Builder::new()
            .prefix(CACHE_SESSION_PREFIX)
            .tempdir_in(root)?;
        set_private_permissions(directory.path())?;
        let lock_path = directory.path().join("session.lock");
        let lock = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(lock_path)?;
        fs2::FileExt::lock_exclusive(&lock)?;
        Ok(Self {
            _lock: lock,
            directory,
            entries: HashMap::new(),
            total_bytes: 0,
            clock: 0,
        })
    }

    fn read(&mut self, key: &CacheKey) -> Option<Vec<u8>> {
        let entry = self.entries.get_mut(key)?;
        match std::fs::read(&entry.path) {
            Ok(bytes) => {
                self.clock = self.clock.saturating_add(1);
                entry.last_used = self.clock;
                Some(bytes)
            }
            Err(_) => {
                let removed = self.entries.remove(key)?;
                self.total_bytes = self.total_bytes.saturating_sub(removed.size);
                None
            }
        }
    }

    /// Path and size of a cached entry, refreshing its place in the eviction order.
    fn lookup(&mut self, key: &CacheKey) -> Option<(PathBuf, u64)> {
        let entry = self.entries.get_mut(key)?;
        if !entry.path.is_file() {
            let removed = self.entries.remove(key)?;
            self.total_bytes = self.total_bytes.saturating_sub(removed.size);
            return None;
        }
        self.clock = self.clock.saturating_add(1);
        entry.last_used = self.clock;
        Some((entry.path.clone(), entry.size))
    }

    /// A fresh path inside the private cache directory for a file that is about to be written.
    fn staging_path(&self) -> PathBuf {
        self.directory.path().join(Uuid::new_v4().to_string())
    }

    /// Registers an already written staging file, evicting older entries as needed. Returns the
    /// registered path, or `None` (deleting the file) when it is larger than the whole cache.
    fn adopt(&mut self, key: CacheKey, path: PathBuf, size: u64) -> Option<PathBuf> {
        if size > CACHE_MAX_BYTES {
            let _ = std::fs::remove_file(path);
            return None;
        }
        if let Some(previous) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(previous.size);
            let _ = std::fs::remove_file(previous.path);
        }
        while self.entries.len() >= CACHE_MAX_ENTRIES
            || self.total_bytes.saturating_add(size) > CACHE_MAX_BYTES
        {
            let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest_key) {
                self.total_bytes = self.total_bytes.saturating_sub(entry.size);
                let _ = std::fs::remove_file(entry.path);
            }
        }
        self.clock = self.clock.saturating_add(1);
        self.total_bytes = self.total_bytes.saturating_add(size);
        self.entries.insert(
            key,
            CachedEntry {
                path: path.clone(),
                size,
                last_used: self.clock,
            },
        );
        Some(path)
    }

    fn insert(&mut self, key: CacheKey, bytes: &[u8]) -> std::io::Result<()> {
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        if size > CACHE_MAX_BYTES {
            return Ok(());
        }
        if let Some(previous) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(previous.size);
            let _ = std::fs::remove_file(previous.path);
        }
        while self.entries.len() >= CACHE_MAX_ENTRIES
            || self.total_bytes.saturating_add(size) > CACHE_MAX_BYTES
        {
            let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some(entry) = self.entries.remove(&oldest_key) {
                self.total_bytes = self.total_bytes.saturating_sub(entry.size);
                let _ = std::fs::remove_file(entry.path);
            }
        }
        self.clock = self.clock.saturating_add(1);
        let path = self.directory.path().join(Uuid::new_v4().to_string());
        std::fs::write(&path, bytes)?;
        self.total_bytes = self.total_bytes.saturating_add(size);
        self.entries.insert(
            key,
            CachedEntry {
                path,
                size,
                last_used: self.clock,
            },
        );
        Ok(())
    }
}

/// Where the bytes of an archive entry can be read at arbitrary offsets.
struct RangeSource {
    /// File holding the bytes: the archive itself (stored ZIP entries) or a cached extraction.
    path: PathBuf,
    /// Offset of the entry's first byte inside `path`.
    start: u64,
    /// Number of bytes in the entry.
    length: u64,
}

/// Finds or creates a seekable copy of an entry (task 0269).
///
/// An unencrypted `Stored` ZIP entry is already contiguous inside the archive, so it is read in
/// place. Anything else is expanded once into the session cache (bounded by [`CACHE_MAX_BYTES`])
/// and every later range is served from that file; an entry too large for the cache reports
/// [`VfsError::ArchiveResourceLimit`] instead of expanding without bound.
fn locate_range_source(
    cache: &Mutex<Option<SessionExtractionCache>>,
    archive_path: &Path,
    window: Option<ByteWindow>,
    inner: &str,
    limits: ArchiveLimits,
    password: Option<&str>,
) -> Result<RangeSource, VfsError> {
    if archive_format(archive_path, window)? == ArchiveFormat::Zip
        && let Some(source) = stored_zip_source(archive_path, window, inner)?
    {
        return Ok(source);
    }
    materialize_entry(cache, archive_path, window, inner, limits, password)
}

/// Opens the archive stored as `container` inside `archive_path`: in place when it is an
/// uncompressed ZIP (no copy, no cache), otherwise through a cached extraction.
fn open_nested(
    cache: &Mutex<Option<SessionExtractionCache>>,
    archive_path: &Path,
    window: Option<ByteWindow>,
    container: &str,
    limits: ArchiveLimits,
    password: Option<&str>,
) -> Result<(PathBuf, Option<ByteWindow>), VfsError> {
    if archive_format(archive_path, window)? == ArchiveFormat::Zip
        && let Some(source) = stored_zip_source(archive_path, window, container)?
        && holds_zip(&source)?
    {
        let window = ByteWindow {
            start: source.start,
            len: source.length,
        };
        return Ok((source.path, Some(window)));
    }
    let source = materialize_entry(cache, archive_path, window, container, limits, password)?;
    Ok((source.path, None))
}

/// Whether the bytes at `source` start with a ZIP signature.
fn holds_zip(source: &RangeSource) -> Result<bool, VfsError> {
    let mut file = File::open(&source.path).map_err(|error| io_error(error, &source.path))?;
    file.seek(SeekFrom::Start(source.start))
        .map_err(|error| io_error(error, &source.path))?;
    let mut magic = [0_u8; 4];
    if source.length < 4 || file.read_exact(&mut magic).is_err() {
        return Ok(false);
    }
    Ok(magic.starts_with(ZIP_MAGIC))
}

/// Expands an entry into the session cache (or reuses the earlier expansion) so it is a
/// standalone seekable file; nested archives are opened through it.
fn materialize_entry(
    cache: &Mutex<Option<SessionExtractionCache>>,
    archive_path: &Path,
    window: Option<ByteWindow>,
    inner: &str,
    limits: ArchiveLimits,
    password: Option<&str>,
) -> Result<RangeSource, VfsError> {
    let format = archive_format(archive_path, window)?;
    let key = CacheKey::new(archive_path, window, inner)?;
    if let Some((path, length)) = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_mut()
        .and_then(|cache| cache.lookup(&key))
    {
        return Ok(RangeSource {
            path,
            start: 0,
            length,
        });
    }
    let staging = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_ref()
        .map(SessionExtractionCache::staging_path)
        .ok_or_else(|| VfsError::Io {
            message: "the archive extraction cache is unavailable".into(),
        })?;
    let length = if format == ArchiveFormat::Zip {
        extract_zip_entry_to_file(archive_path, window, inner, limits, password, &staging)?
    } else {
        let bytes = read_archive_entry(archive_path, window, inner, limits, password)?;
        std::fs::write(&staging, &bytes).map_err(|error| io_error(error, &staging))?;
        u64::try_from(bytes.len()).unwrap_or(u64::MAX)
    };
    let adopted = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_mut()
        .and_then(|cache| cache.adopt(key, staging.clone(), length));
    match adopted {
        Some(path) => Ok(RangeSource {
            path,
            start: 0,
            length,
        }),
        None => {
            let _ = std::fs::remove_file(&staging);
            Err(VfsError::ArchiveResourceLimit {
                kind: "seekableEntryBytes",
            })
        }
    }
}

/// A contiguous byte range of a local file that holds a complete ZIP archive, e.g. an
/// uncompressed (`Stored`) archive nested inside another ZIP, readable without copying it out.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct ByteWindow {
    start: u64,
    len: u64,
}

/// `Read + Seek` over a [`ByteWindow`] of a file.
struct WindowReader {
    file: File,
    window: ByteWindow,
    position: u64,
}

impl Read for WindowReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let remaining = self.window.len.saturating_sub(self.position);
        let wanted = usize::try_from(remaining).map_or(buffer.len(), |left| left.min(buffer.len()));
        if wanted == 0 {
            return Ok(0);
        }
        self.file
            .seek(SeekFrom::Start(self.window.start + self.position))?;
        let count = self.file.read(&mut buffer[..wanted])?;
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for WindowReader {
    fn seek(&mut self, target: SeekFrom) -> std::io::Result<u64> {
        let next = match target {
            SeekFrom::Start(offset) => i128::from(offset),
            SeekFrom::End(delta) => i128::from(self.window.len) + i128::from(delta),
            SeekFrom::Current(delta) => i128::from(self.position) + i128::from(delta),
        };
        self.position = u64::try_from(next).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "seek before the start of the archive",
            )
        })?;
        Ok(self.position)
    }
}

/// The input of a ZIP reader: a whole file or a window inside one.
enum ArchiveInput {
    File(File),
    Window(WindowReader),
    Volumes(VolumeReader),
}

impl Read for ArchiveInput {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::File(file) => file.read(buffer),
            Self::Window(window) => window.read(buffer),
            Self::Volumes(volumes) => volumes.read(buffer),
        }
    }
}

impl Seek for ArchiveInput {
    fn seek(&mut self, target: SeekFrom) -> std::io::Result<u64> {
        match self {
            Self::File(file) => file.seek(target),
            Self::Window(window) => window.seek(target),
            Self::Volumes(volumes) => volumes.seek(target),
        }
    }
}

/// Opens the bytes of an archive: the whole file, a window inside one, or all parts of a split
/// set as one stream (task 0448).
fn open_archive_input(
    archive_path: &Path,
    window: Option<ByteWindow>,
) -> Result<ArchiveInput, VfsError> {
    if window.is_none()
        && let Some(set) = volume_set(archive_path)?
    {
        return set.reader().map(ArchiveInput::Volumes);
    }
    let file = File::open(archive_path).map_err(|error| io_error(error, archive_path))?;
    Ok(match window {
        Some(window) => ArchiveInput::Window(WindowReader {
            file,
            window,
            position: 0,
        }),
        None => ArchiveInput::File(file),
    })
}

/// The volume set `archive_path` opens, if it is the entry point of one. A later part of a set
/// is not enterable and reports the part to open instead.
fn volume_set(archive_path: &Path) -> Result<Option<VolumeSet>, VfsError> {
    match classify(archive_path)? {
        Volumes::Single => Ok(None),
        Volumes::Set(set) => Ok(Some(set)),
        Volumes::Member { first } => Err(VfsError::Io {
            message: format!(
                "open the first part of this multi-volume archive: {}",
                first.display()
            ),
        }),
    }
}

fn open_zip_archive(
    archive_path: &Path,
    window: Option<ByteWindow>,
) -> Result<zip::ZipArchive<ArchiveInput>, VfsError> {
    zip::ZipArchive::new(open_archive_input(archive_path, window)?).map_err(zip_error)
}

/// Format of a whole archive file, or `Zip` for a [`ByteWindow`] (only ZIPs are read in place).
fn archive_format(
    archive_path: &Path,
    window: Option<ByteWindow>,
) -> Result<ArchiveFormat, VfsError> {
    match window {
        Some(_) => Ok(ArchiveFormat::Zip),
        None => detect_format(archive_path),
    }
}

/// The in-place location of an unencrypted `Stored` ZIP entry, if it is one.
fn stored_zip_source(
    archive_path: &Path,
    window: Option<ByteWindow>,
    inner: &str,
) -> Result<Option<RangeSource>, VfsError> {
    if window.is_none() && volume_set(archive_path)?.is_some() {
        // Entry bytes may straddle parts, so there is no single file to read them from.
        return Ok(None);
    }
    let mut archive = open_zip_archive(archive_path, window)?;
    let index = archive
        .index_for_name(inner)
        .ok_or_else(|| VfsError::NotFound {
            location: inner.to_owned(),
        })?;
    let item = archive.by_index_raw(index).map_err(zip_error)?;
    if item.is_dir() {
        return Err(VfsError::IsADirectory {
            location: inner.to_owned(),
        });
    }
    if item.encrypted() || item.compression() != zip::CompressionMethod::Stored {
        return Ok(None);
    }
    let Some(start) = item.data_start() else {
        return Ok(None);
    };
    Ok(Some(RangeSource {
        path: archive_path.to_path_buf(),
        start: window.map_or(0, |window| window.start) + start,
        length: item.size(),
    }))
}

/// Expands one ZIP entry straight into `destination` without holding it in memory.
fn extract_zip_entry_to_file(
    archive_path: &Path,
    window: Option<ByteWindow>,
    inner: &str,
    limits: ArchiveLimits,
    password: Option<&str>,
    destination: &Path,
) -> Result<u64, VfsError> {
    let mut archive = open_zip_archive(archive_path, window)?;
    let mut item = match password {
        Some(password) => archive.by_name_decrypt(inner, password.as_bytes()),
        None => archive.by_name(inner),
    }
    .map_err(|error| match error {
        zip::result::ZipError::FileNotFound => VfsError::NotFound {
            location: inner.to_owned(),
        },
        zip::result::ZipError::UnsupportedArchive(message)
            if message == zip::result::ZipError::PASSWORD_REQUIRED =>
        {
            VfsError::CredentialRequired
        }
        zip::result::ZipError::InvalidPassword if password.is_none() => {
            VfsError::CredentialRequired
        }
        zip::result::ZipError::InvalidPassword => VfsError::InvalidCredential,
        other => zip_error(other),
    })?;
    if item.is_dir() {
        return Err(VfsError::IsADirectory {
            location: inner.to_owned(),
        });
    }
    check_limits(item.size(), item.compressed_size(), limits)?;
    if item.size() > CACHE_MAX_BYTES {
        return Err(VfsError::ArchiveResourceLimit {
            kind: "seekableEntryBytes",
        });
    }
    let mut output = File::create(destination).map_err(|error| io_error(error, destination))?;
    // Bound the copy by the declared size so a lying header cannot fill the disk.
    let copied = std::io::copy(&mut item.by_ref().take(CACHE_MAX_BYTES + 1), &mut output).map_err(
        |error| VfsError::Io {
            message: error.to_string(),
        },
    )?;
    if copied > CACHE_MAX_BYTES {
        let _ = std::fs::remove_file(destination);
        return Err(VfsError::ArchiveResourceLimit {
            kind: "seekableEntryBytes",
        });
    }
    Ok(copied)
}

fn read_cached_rar_entry(
    cache: &Mutex<Option<SessionExtractionCache>>,
    archive_path: &Path,
    inner: &str,
    limits: ArchiveLimits,
    password: Option<&str>,
) -> Result<Vec<u8>, VfsError> {
    let key = CacheKey::new(archive_path, None, inner)?;
    if let Some(bytes) = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_mut()
        .and_then(|cache| cache.read(&key))
    {
        return Ok(bytes);
    }
    let bytes = read_rar_entry(archive_path, inner, limits, password)?;
    if let Some(cache) = cache
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_mut()
    {
        let _ = cache.insert(key, &bytes);
    }
    Ok(bytes)
}

fn cleanup_abandoned_cache_sessions(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(CACHE_SESSION_PREFIX)
            || !path.is_dir()
        {
            continue;
        }
        let Ok(lock) = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path.join("session.lock"))
        else {
            continue;
        };
        if fs2::FileExt::try_lock_exclusive(&lock).is_ok() {
            drop(lock);
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

fn create_private_directory(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    set_private_permissions(path)
}

#[cfg(unix)]
fn set_private_permissions(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn set_private_permissions(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Root URI of the archive a location lies in, when that archive is nested: everything up to the
/// last `!`, e.g. `archive://a.zip!/dir/b.zip!` for `archive://a.zip!/dir/b.zip!/file.txt`.
fn nested_root_key(location: &Location) -> Option<String> {
    let (prefix, _) = location.uri.rsplit_once('!')?;
    prefix.contains('!').then(|| format!("{prefix}!"))
}

#[derive(Debug)]
struct ParsedArchiveLocation {
    archive_path: PathBuf,
    /// Entry paths of the archives nested inside `archive_path`, outermost first. Empty for an
    /// archive on the local filesystem; [`ArchiveFileSystemProvider::resolve`] empties it by
    /// expanding each level.
    nested: Vec<String>,
    /// Set by `resolve` when `archive_path` is a cached copy of a nested archive.
    read_only: bool,
    /// When set, the archive is this byte range of `archive_path` rather than the whole file.
    window: Option<ByteWindow>,
    inner: String,
    /// Set when the archive file is on another provider (`archive://<encoded uri>!/...`);
    /// `archive_path` is then empty and only the ranged ZIP paths apply (task 0499).
    remote: Option<Location>,
}

/// Finds the provider that holds a remote archive file.
#[derive(Clone, Default)]
pub struct RemoteArchiveSource(Option<ProviderResolver>);

type ProviderResolver =
    Arc<dyn Fn(&Location) -> Result<Arc<dyn FileSystemProvider>, VfsError> + Send + Sync>;

impl std::fmt::Debug for RemoteArchiveSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(if self.0.is_some() {
            "RemoteArchiveSource(set)"
        } else {
            "RemoteArchiveSource(none)"
        })
    }
}

impl RemoteArchiveSource {
    /// Resolves archive files on other providers through `resolver`.
    #[must_use]
    pub fn new(
        resolver: impl Fn(&Location) -> Result<Arc<dyn FileSystemProvider>, VfsError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self(Some(Arc::new(resolver)))
    }

    fn provider(&self, remote: &Location) -> Result<Arc<dyn FileSystemProvider>, VfsError> {
        match &self.0 {
            Some(resolver) => resolver(remote),
            None => unsupported(ProviderCapabilities::RANDOM_ACCESS),
        }
    }
}

/// The root location of the archive stored at `remote` on another provider: the remote URI,
/// percent-encoded, is the first layer (`archive://sftp%3A%2F%2Fhost%2Fa.zip!/`).
#[must_use]
pub fn remote_archive_root(remote: &Location) -> Location {
    let mut encoded = String::with_capacity(remote.uri.len() * 2);
    for byte in remote.uri.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    Location::new(
        ProviderId::new("archive"),
        format!("{ARCHIVE_PREFIX}{encoded}!/"),
    )
}

/// Largest entry read through ranged requests into memory.
const REMOTE_ENTRY_LIMIT: u64 = 256 * 1024 * 1024;

impl ParsedArchiveLocation {
    fn parse(location: &Location) -> Result<Self, VfsError> {
        if location.provider_id.as_str() != "archive" {
            return Err(invalid(location));
        }
        let remainder = location
            .uri
            .strip_prefix(ARCHIVE_PREFIX)
            .ok_or_else(|| invalid(location))?;
        if remainder.contains(['?', '#']) {
            return Err(invalid(location));
        }
        let mut layers = remainder.split('!');
        let outer = layers.next().unwrap_or_default();
        let mut layers: Vec<&str> = layers.collect();
        let inner = layers.pop().ok_or_else(|| invalid(location))?;
        if outer.is_empty() {
            return Err(invalid(location));
        }
        if !outer.starts_with('/')
            && let Ok(decoded) = percent_decode_segment(outer)
            && decoded.contains("://")
        {
            if !layers.is_empty() {
                // Archives nested in a remote archive are not browsable without a download.
                return Err(invalid(location));
            }
            let remote = Location::parse(&decoded).map_err(|_| invalid(location))?;
            let inner = if inner.is_empty() {
                ""
            } else {
                inner.strip_prefix('/').ok_or_else(|| invalid(location))?
            };
            return Ok(Self {
                archive_path: PathBuf::new(),
                nested: Vec::new(),
                read_only: true,
                window: None,
                inner: decode_archive_inner_path(inner).map_err(|_| invalid(location))?,
                remote: Some(remote),
            });
        }
        let local = Location::parse(&format!("{FILE_PREFIX}{outer}"))
            .and_then(|location| {
                location.validate_local_uri()?;
                Ok(location)
            })
            .map_err(|_| invalid(location))?;
        let archive_path = local.to_native_path().map_err(|_| invalid(location))?;
        if archive_path.parent().is_none() {
            return Err(invalid(location));
        }
        let inner = if inner.is_empty() {
            ""
        } else {
            inner.strip_prefix('/').ok_or_else(|| invalid(location))?
        };
        let nested = layers
            .into_iter()
            .map(|layer| {
                let path = layer.strip_prefix('/').ok_or_else(|| invalid(location))?;
                match decode_archive_inner_path(path) {
                    Ok(decoded) if !decoded.is_empty() => Ok(decoded),
                    _ => Err(invalid(location)),
                }
            })
            .collect::<Result<Vec<_>, VfsError>>()?;
        let inner = decode_archive_inner_path(inner).map_err(|_| invalid(location))?;
        Ok(Self {
            archive_path,
            nested,
            read_only: false,
            window: None,
            inner,
            remote: None,
        })
    }
}

fn decode_archive_inner_path(inner: &str) -> Result<String, ()> {
    if inner.is_empty() {
        return Ok(String::new());
    }
    inner
        .split('/')
        .map(|segment| {
            let decoded = percent_decode_segment(segment)?;
            fm_domain::location::validate_name(&decoded).map_err(|_| ())?;
            Ok(decoded)
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|segments| segments.join("/"))
}

fn percent_decode_segment(segment: &str) -> Result<String, ()> {
    let bytes = segment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return Err(());
            }
            let high = hex_nibble(bytes[index + 1]).ok_or(())?;
            let low = hex_nibble(bytes[index + 2]).ok_or(())?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| ())
}

fn hex_nibble(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

fn zip_datetime_to_utc(timestamp: Option<zip::DateTime>) -> Option<DateTime<Utc>> {
    let timestamp = timestamp?;
    Utc.with_ymd_and_hms(
        i32::from(timestamp.year()),
        u32::from(timestamp.month()),
        u32::from(timestamp.day()),
        u32::from(timestamp.hour()),
        u32::from(timestamp.minute()),
        u32::from(timestamp.second()),
    )
    .single()
}

fn unix_seconds_to_utc(seconds: u64) -> Option<DateTime<Utc>> {
    i64::try_from(seconds)
        .ok()
        .and_then(|value| DateTime::from_timestamp(value, 0))
}

fn list_zip(
    archive_path: &Path,
    window: Option<ByteWindow>,
    requested: &str,
) -> Result<Vec<RawEntry>, VfsError> {
    let mut archive = open_zip_archive(archive_path, window)?;
    list_zip_entries(&mut archive, requested)
}

/// The children of `requested` in a ZIP read from any seekable source (a local file, a window,
/// or a remote range reader).
fn list_zip_entries<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    requested: &str,
) -> Result<Vec<RawEntry>, VfsError> {
    let prefix = if requested.is_empty() {
        String::new()
    } else {
        format!("{requested}/")
    };
    let mut children: HashMap<String, RawEntry> = HashMap::new();
    for index in 0..archive.len() {
        let item = archive.by_index_raw(index).map_err(zip_error)?;
        let path = safe_entry_path(&item)?;
        let Some(remainder) = path.strip_prefix(&prefix) else {
            continue;
        };
        if remainder.is_empty() {
            continue;
        }
        let mut parts = remainder.split('/');
        let name = parts.next().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let has_descendants = parts.next().is_some();
        let is_directory = has_descendants || item.is_dir();
        let candidate = RawEntry {
            name: name.to_owned(),
            kind: if is_directory {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            size: (!is_directory).then_some(item.size()),
            modified_at: (!is_directory)
                .then(|| zip_datetime_to_utc(item.last_modified()))
                .flatten(),
        };
        match children.get(name) {
            Some(existing) if existing.kind != candidate.kind => {
                return Err(VfsError::Io {
                    message: "archive contains conflicting duplicate entry names".into(),
                });
            }
            Some(_) => {}
            None => {
                children.insert(name.to_owned(), candidate);
            }
        }
    }
    let mut values: Vec<_> = children.into_values().collect();
    values.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(values)
}

/// Looks up a single file entry's compressed size and compression method within a ZIP archive.
///
/// Returns `Ok(None)` when `archive_path` isn't a ZIP file, or when `inner_path` can't be found
/// (for example a directory entry, which ZIP doesn't record per-entry compression for) — this is
/// best-effort metadata, not required for an entry to be browsable.
fn zip_entry_archive_info(
    archive_path: &Path,
    window: Option<ByteWindow>,
    inner_path: &str,
) -> Result<Option<ArchiveInfo>, VfsError> {
    if archive_format(archive_path, window)? != ArchiveFormat::Zip {
        return Ok(None);
    }
    let mut archive = open_zip_archive(archive_path, window)?;
    for index in 0..archive.len() {
        let item = archive.by_index_raw(index).map_err(zip_error)?;
        if item.is_dir() {
            continue;
        }
        if safe_entry_path(&item)? == inner_path {
            return Ok(Some(ArchiveInfo {
                entry_count: None,
                uncompressed_size: Some(item.size()),
                compressed_size: Some(item.compressed_size()),
                compression_method: Some(format!("{:?}", item.compression())),
            }));
        }
    }
    Ok(None)
}

/// Opens a RAR archive, or every volume of a multi-volume set in order (task 0448).
fn open_rar(archive_path: &Path, password: Option<&str>) -> Result<Vec<rars::Archive>, VfsError> {
    let paths = match volume_set(archive_path)? {
        Some(set) if set.kind() == VolumeKind::Rar => set.parts().to_vec(),
        _ => vec![archive_path.to_path_buf()],
    };
    paths
        .iter()
        .map(|path| {
            rars::ArchiveReader::read_path_with_options(
                path,
                rars::ArchiveReadOptions::with_optional_password(password.map(str::as_bytes)),
            )
            .map_err(rar_error)
        })
        .collect()
}

/// The logical members of opened RAR volumes (members split across volumes appear once).
fn rar_members(archives: &[rars::Archive]) -> Result<Vec<rars::ArchiveMember>, VfsError> {
    rars::volume_members(archives).map_err(rar_error)
}

/// Opens the 7z archive at `archive_path`, which may be a split set.
fn open_seven_zip(
    archive_path: &Path,
    password: Option<&str>,
) -> Result<sevenz_rust2::Archive, VfsError> {
    let password = password
        .map(sevenz_rust2::Password::from)
        .unwrap_or_else(sevenz_rust2::Password::empty);
    let mut input = open_archive_input(archive_path, None)?;
    sevenz_rust2::Archive::read(&mut input, &password).map_err(seven_zip_error)
}

fn list_rar(
    archive_path: &Path,
    requested: &str,
    password: Option<&str>,
) -> Result<Vec<RawEntry>, VfsError> {
    let archives = open_rar(archive_path, password)?;
    let prefix = if requested.is_empty() {
        String::new()
    } else {
        format!("{requested}/")
    };
    let mut children: HashMap<String, RawEntry> = HashMap::new();
    for member in rar_members(&archives)? {
        let name = std::str::from_utf8(member.meta.name_bytes()).map_err(|_| VfsError::Io {
            message: "RAR entry name is not valid UTF-8".into(),
        })?;
        let path = safe_stored_path(name, member.meta.is_directory)?;
        let Some(remainder) = path.strip_prefix(&prefix) else {
            continue;
        };
        if remainder.is_empty() {
            continue;
        }
        let mut parts = remainder.split('/');
        let child_name = parts.next().unwrap_or_default();
        if child_name.is_empty() {
            continue;
        }
        let is_directory = parts.next().is_some() || member.meta.is_directory;
        let candidate = RawEntry {
            name: child_name.to_owned(),
            kind: if is_directory {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            size: (!is_directory).then_some(member.meta.unpacked_size),
            modified_at: None,
        };
        match children.get(child_name) {
            Some(existing) if existing.kind != candidate.kind => {
                return Err(VfsError::Io {
                    message: "archive contains conflicting duplicate entry names".into(),
                });
            }
            Some(_) => {}
            None => {
                children.insert(child_name.to_owned(), candidate);
            }
        }
    }
    let mut values: Vec<_> = children.into_values().collect();
    values.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(values)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ArchiveFormat {
    Zip,
    SevenZip,
    /// One compressed file that is not a tar (`notes.txt.gz`, `dump.sql.xz`): listed as a single
    /// entry named like the file without its suffix.
    Single(TarCompression),
    Tar(TarCompression),
    Rar,
    /// A read-only container: ar/`.deb`, cpio, RPM, CAB or an ISO image.
    Container(containers::ContainerKind),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TarCompression {
    None,
    Gzip,
    Bzip2,
    Xz,
    /// Zstandard, decoded by the pure-Rust `ruzstd`.
    Zstd,
    /// The LZ4 frame format.
    Lz4,
    /// The legacy `.lzma` (LZMA-alone) container.
    Lzma,
}

/// A bzip2 or xz file is a tar when its first decompressed block holds the `ustar` header, else
/// one compressed file (task 0497: `notes.txt.bz2` is not an archive of files).
fn compressed_format(
    archive_path: &Path,
    compression: TarCompression,
) -> Result<ArchiveFormat, VfsError> {
    let mut head = Vec::with_capacity(262);
    tar_reader(archive_path, compression)?
        .take(262)
        .read_to_end(&mut head)
        .map_err(|error| io_error(error, archive_path))?;
    Ok(if head.len() >= 262 && &head[257..262] == b"ustar" {
        ArchiveFormat::Tar(compression)
    } else {
        ArchiveFormat::Single(compression)
    })
}

/// `.lzma` files have no magic number: they start with a properties byte (`0x5D` for the usual
/// settings), so the suffix decides and the header is only a sanity check.
fn is_lzma_alone(archive_path: &Path, head: &[u8]) -> bool {
    head.len() >= 13
        && head[0] == 0x5D
        && archive_path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().ends_with(".lzma"))
}

fn detect_format(archive_path: &Path) -> Result<ArchiveFormat, VfsError> {
    // The last disk of a spanned ZIP starts mid-entry, so its own bytes carry no signature.
    if let Ok(Volumes::Set(set)) = classify(archive_path) {
        match set.kind() {
            VolumeKind::SpannedZip => return Ok(ArchiveFormat::Zip),
            VolumeKind::Rar => return Ok(ArchiveFormat::Rar),
            VolumeKind::Bytes => {}
        }
    }
    let mut file = File::open(archive_path).map_err(|error| io_error(error, archive_path))?;
    let mut magic = [0_u8; 512];
    let count = file
        .read(&mut magic)
        .map_err(|error| io_error(error, archive_path))?;
    if magic[..count].starts_with(SEVEN_Z_MAGIC) {
        Ok(ArchiveFormat::SevenZip)
    } else if magic[..count].starts_with(ZIP_MAGIC) {
        Ok(ArchiveFormat::Zip)
    } else if magic[..count].starts_with(GZIP_MAGIC) {
        let file = File::open(archive_path).map_err(|error| io_error(error, archive_path))?;
        let mut decoder = flate2::read::GzDecoder::new(file).take(262);
        let mut decompressed_magic = Vec::with_capacity(262);
        decoder
            .read_to_end(&mut decompressed_magic)
            .map_err(|error| io_error(error, archive_path))?;
        if decompressed_magic.len() >= 262 && &decompressed_magic[257..262] == b"ustar" {
            Ok(ArchiveFormat::Tar(TarCompression::Gzip))
        } else {
            Ok(ArchiveFormat::Single(TarCompression::Gzip))
        }
    } else if magic[..count].starts_with(BZIP2_MAGIC) {
        compressed_format(archive_path, TarCompression::Bzip2)
    } else if magic[..count].starts_with(XZ_MAGIC) {
        compressed_format(archive_path, TarCompression::Xz)
    } else if magic[..count].starts_with(ZSTD_MAGIC) {
        compressed_format(archive_path, TarCompression::Zstd)
    } else if magic[..count].starts_with(LZ4_MAGIC) {
        compressed_format(archive_path, TarCompression::Lz4)
    } else if is_lzma_alone(archive_path, &magic[..count]) {
        compressed_format(archive_path, TarCompression::Lzma)
    } else if magic[..count].starts_with(RAR4_MAGIC) || magic[..count].starts_with(RAR5_MAGIC) {
        Ok(ArchiveFormat::Rar)
    } else if let Some(kind) = containers::detect(archive_path, &magic[..count]) {
        Ok(ArchiveFormat::Container(kind))
    } else if count >= 262 && &magic[257..262] == b"ustar" {
        Ok(ArchiveFormat::Tar(TarCompression::None))
    } else if File::open(archive_path)
        .map_err(|error| io_error(error, archive_path))
        .and_then(|file| zip::ZipArchive::new(file).map_err(zip_error))
        .is_ok()
    {
        Ok(ArchiveFormat::Zip)
    } else if rars::ArchiveReader::read_path(archive_path).is_ok() {
        Ok(ArchiveFormat::Rar)
    } else {
        Err(VfsError::Io {
            message: "unsupported or unrecognized archive format".into(),
        })
    }
}

fn summary_metadata_for_path(
    archive_path: &Path,
    window: Option<ByteWindow>,
    password: Option<&str>,
) -> Result<ArchiveSummaryMetadata, VfsError> {
    let format = archive_format(archive_path, window)?;
    let (label, compressed_size) = match format {
        ArchiveFormat::Zip => {
            let mut archive = open_zip_archive(archive_path, window)?;
            let mut packed = 0_u64;
            for index in 0..archive.len() {
                let entry = archive.by_index_raw(index).map_err(zip_error)?;
                if !entry.is_dir() {
                    packed = packed.saturating_add(entry.compressed_size());
                }
            }
            ("zip", Some(packed))
        }
        ArchiveFormat::SevenZip => {
            let archive = open_seven_zip(archive_path, password)?;
            let packed = archive
                .files
                .iter()
                .filter(|entry| !entry.is_directory)
                .fold(0_u64, |total, entry| {
                    total.saturating_add(entry.compressed_size)
                });
            ("7z", Some(packed))
        }
        ArchiveFormat::Rar => {
            let archives = open_rar(archive_path, password)?;
            let packed = rar_members(&archives)?
                .iter()
                .filter(|member| !member.meta.is_directory)
                .fold(0_u64, |total, member| {
                    total.saturating_add(member.meta.packed_size)
                });
            ("rar", Some(packed))
        }
        ArchiveFormat::Single(compression) => (
            match compression {
                TarCompression::Bzip2 => "bzip2",
                TarCompression::Xz => "xz",
                TarCompression::Zstd => "zstd",
                TarCompression::Lz4 => "lz4",
                TarCompression::Lzma => "lzma",
                TarCompression::Gzip | TarCompression::None => "gzip",
            },
            Some(
                std::fs::metadata(archive_path)
                    .map_err(|error| io_error(error, archive_path))?
                    .len(),
            ),
        ),
        ArchiveFormat::Container(kind) => {
            (containers::label(kind), Some(archive_size(archive_path)?))
        }
        ArchiveFormat::Tar(TarCompression::None) => ("tar", None),
        ArchiveFormat::Tar(compression) => {
            let label = match compression {
                TarCompression::Gzip => "tar.gz",
                TarCompression::Bzip2 => "tar.bz2",
                TarCompression::Xz => "tar.xz",
                TarCompression::Zstd => "tar.zst",
                TarCompression::Lz4 => "tar.lz4",
                TarCompression::Lzma => "tar.lzma",
                TarCompression::None => unreachable!("plain tar handled above"),
            };
            (label, Some(archive_size(archive_path)?))
        }
    };
    Ok(ArchiveSummaryMetadata {
        format: label,
        compressed_size,
    })
}

/// A single-file ZIP: the only kind rewritten in place. Split and spanned sets stay read-only.
fn is_editable_zip(archive_path: &Path) -> Result<bool, VfsError> {
    Ok(detect_format(archive_path)? == ArchiveFormat::Zip
        && matches!(classify(archive_path), Ok(Volumes::Single)))
}

/// Size of the archive on disk: the file, or every part of a volume set.
fn archive_size(archive_path: &Path) -> Result<u64, VfsError> {
    let files = match volume_set(archive_path)? {
        Some(set) => set.parts().to_vec(),
        None => vec![archive_path.to_path_buf()],
    };
    files.iter().try_fold(0_u64, |total, file| {
        let length = std::fs::metadata(file)
            .map_err(|error| io_error(error, file))?
            .len();
        Ok(total.saturating_add(length))
    })
}

fn require_zip_mutation(
    archive_path: &Path,
    capability: ProviderCapabilities,
) -> Result<(), VfsError> {
    if is_editable_zip(archive_path)? {
        Ok(())
    } else {
        unsupported(capability)
    }
}

fn list_archive(
    archive_path: &Path,
    window: Option<ByteWindow>,
    requested: &str,
    password: Option<&str>,
) -> Result<Vec<RawEntry>, VfsError> {
    match archive_format(archive_path, window)? {
        ArchiveFormat::Zip => list_zip(archive_path, window, requested),
        ArchiveFormat::SevenZip => list_seven_zip(archive_path, requested, password),
        ArchiveFormat::Single(compression) => list_single(archive_path, requested, compression),
        ArchiveFormat::Tar(compression) => list_tar(archive_path, requested, compression),
        ArchiveFormat::Rar => list_rar(archive_path, requested, password),
        ArchiveFormat::Container(kind) => {
            collect_children(containers::scan(archive_path, kind)?, requested)
        }
    }
}

/// The name a single compressed file has inside: the file name without its compression suffix.
fn single_entry_name(archive_path: &Path, compression: TarCompression) -> Result<String, VfsError> {
    let suffix = match compression {
        TarCompression::Bzip2 => ".bz2",
        TarCompression::Xz => ".xz",
        TarCompression::Zstd => ".zst",
        TarCompression::Lz4 => ".lz4",
        TarCompression::Lzma => ".lzma",
        TarCompression::Gzip | TarCompression::None => ".gz",
    };
    let file_name = archive_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| VfsError::Io {
            message: "archive filename is not valid Unicode".into(),
        })?;
    let name = file_name
        .get(..file_name.len().saturating_sub(suffix.len()))
        .filter(|_| file_name.to_ascii_lowercase().ends_with(suffix))
        .filter(|name| !name.is_empty())
        .unwrap_or("content");
    safe_stored_path(name, false)
}

/// The size gzip records in its trailer (modulo 4 GiB); bzip2 and xz do not say, so `None`.
fn single_uncompressed_size(
    archive_path: &Path,
    compression: TarCompression,
) -> Result<Option<u64>, VfsError> {
    if compression != TarCompression::Gzip {
        return Ok(None);
    }
    let mut file = File::open(archive_path).map_err(|error| io_error(error, archive_path))?;
    file.seek(SeekFrom::End(-4))
        .map_err(|error| io_error(error, archive_path))?;
    let mut trailer = [0_u8; 4];
    file.read_exact(&mut trailer)
        .map_err(|error| io_error(error, archive_path))?;
    Ok(Some(u64::from(u32::from_le_bytes(trailer))))
}

fn list_single(
    archive_path: &Path,
    requested: &str,
    compression: TarCompression,
) -> Result<Vec<RawEntry>, VfsError> {
    if !requested.is_empty() {
        return Ok(Vec::new());
    }
    Ok(vec![RawEntry {
        name: single_entry_name(archive_path, compression)?,
        kind: EntryKind::File,
        size: single_uncompressed_size(archive_path, compression)?,
        modified_at: None,
    }])
}

fn tar_reader(archive_path: &Path, compression: TarCompression) -> Result<Box<dyn Read>, VfsError> {
    // A split tar (`.tar.gz.001`, ...) reads through the concatenated parts.
    let file = open_archive_input(archive_path, None)?;
    decode_stream(file, compression)
}

/// Wraps `file` in the decoder of `compression`.
fn decode_stream<R: Read + 'static>(
    file: R,
    compression: TarCompression,
) -> Result<Box<dyn Read>, VfsError> {
    Ok(match compression {
        TarCompression::None => Box::new(file),
        TarCompression::Gzip => Box::new(flate2::read::GzDecoder::new(file)),
        TarCompression::Bzip2 => Box::new(bzip2::read::BzDecoder::new(file)),
        TarCompression::Xz => Box::new(xz2::read::XzDecoder::new(file)),
        TarCompression::Zstd => Box::new(ruzstd::decoding::StreamingDecoder::new(file).map_err(
            |error| VfsError::Io {
                message: format!("invalid zstd stream: {error}"),
            },
        )?),
        TarCompression::Lz4 => Box::new(lz4_flex::frame::FrameDecoder::new(file)),
        TarCompression::Lzma => {
            let stream =
                xz2::stream::Stream::new_lzma_decoder(u64::MAX).map_err(|error| VfsError::Io {
                    message: format!("cannot start the lzma decoder: {error}"),
                })?;
            Box::new(xz2::read::XzDecoder::new_stream(file, stream))
        }
    })
}

type TarEntry = (String, bool, u64, Option<DateTime<Utc>>);

#[derive(Debug)]
struct TarListing {
    key: CacheKey,
    entries: Vec<TarEntry>,
}

fn list_tar(
    archive_path: &Path,
    requested: &str,
    compression: TarCompression,
) -> Result<Vec<RawEntry>, VfsError> {
    collect_children(scan_tar(archive_path, compression)?, requested)
}

fn scan_tar(archive_path: &Path, compression: TarCompression) -> Result<Vec<TarEntry>, VfsError> {
    scan_tar_reader(tar_reader(archive_path, compression)?, archive_path)
}

/// Lists every entry of a tar stream; `archive_path` only names it in errors.
fn scan_tar_reader(reader: Box<dyn Read>, archive_path: &Path) -> Result<Vec<TarEntry>, VfsError> {
    let mut archive = tar::Archive::new(reader);
    archive
        .entries()
        .map_err(|error| io_error(error, archive_path))?
        .map(|entry| {
            let entry = entry.map_err(|error| io_error(error, archive_path))?;
            let entry_type = entry.header().entry_type();
            if !(entry_type.is_file() || entry_type.is_dir()) {
                return Err(unsafe_entry_error());
            }
            let path = entry
                .path()
                .map_err(|error| io_error(error, archive_path))?;
            let name = safe_stored_path(&path.to_string_lossy(), entry_type.is_dir())?;
            Ok((
                name,
                entry_type.is_dir(),
                entry
                    .header()
                    .size()
                    .map_err(|error| io_error(error, archive_path))?,
                entry.header().mtime().ok().and_then(unix_seconds_to_utc),
            ))
        })
        .collect()
}

fn list_seven_zip(
    archive_path: &Path,
    requested: &str,
    password: Option<&str>,
) -> Result<Vec<RawEntry>, VfsError> {
    let archive = open_seven_zip(archive_path, password)?;
    let entries = archive
        .files
        .iter()
        .map(|entry| {
            let name = safe_stored_path(&entry.name, entry.is_directory)?;
            Ok((name, entry.is_directory, entry.size, None))
        })
        .collect::<Result<Vec<_>, VfsError>>()?;
    collect_children(entries, requested)
}

fn collect_children(
    entries: impl IntoIterator<Item = (String, bool, u64, Option<DateTime<Utc>>)>,
    requested: &str,
) -> Result<Vec<RawEntry>, VfsError> {
    let prefix = if requested.is_empty() {
        String::new()
    } else {
        format!("{requested}/")
    };
    let mut children: HashMap<String, RawEntry> = HashMap::new();
    for (path, stored_directory, size, modified_at) in entries {
        let Some(remainder) = path.strip_prefix(&prefix) else {
            continue;
        };
        if remainder.is_empty() {
            continue;
        }
        let mut parts = remainder.split('/');
        let name = parts.next().unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        let is_directory = parts.next().is_some() || stored_directory;
        let candidate = RawEntry {
            name: name.to_owned(),
            kind: if is_directory {
                EntryKind::Directory
            } else {
                EntryKind::File
            },
            size: (!is_directory).then_some(size),
            modified_at: (!is_directory).then_some(modified_at).flatten(),
        };
        match children.get(name) {
            Some(existing) if existing.kind != candidate.kind => {
                return Err(VfsError::Io {
                    message: "archive contains conflicting duplicate entry names".into(),
                });
            }
            Some(_) => {}
            None => {
                children.insert(name.to_owned(), candidate);
            }
        }
    }
    let mut values: Vec<_> = children.into_values().collect();
    values.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(values)
}

fn read_archive_entry(
    archive_path: &Path,
    window: Option<ByteWindow>,
    inner: &str,
    limits: ArchiveLimits,
    password: Option<&str>,
) -> Result<Vec<u8>, VfsError> {
    match archive_format(archive_path, window)? {
        ArchiveFormat::Zip => read_zip_entry(archive_path, window, inner, limits, password),
        ArchiveFormat::SevenZip => {
            let password = password
                .map(sevenz_rust2::Password::from)
                .unwrap_or_else(sevenz_rust2::Password::empty);
            let mut reader =
                sevenz_rust2::ArchiveReader::new(open_archive_input(archive_path, None)?, password)
                    .map_err(seven_zip_error)?;
            let archive = reader.archive();
            let index = archive
                .files
                .iter()
                .position(|entry| entry.name == inner)
                .ok_or_else(|| VfsError::NotFound {
                    location: inner.to_owned(),
                })?;
            let entry = &archive.files[index];
            check_limits(entry.size, entry.compressed_size, limits)?;
            let encrypted = archive.is_file_encrypted(index);
            reader.read_file(inner).map_err(|error| {
                // AES-CBC has no key check: a wrong password decrypts to noise, which the
                // decompressor or the CRC then rejects. Only encrypted names are checked on open.
                if encrypted && !matches!(error, sevenz_rust2::Error::PasswordRequired) {
                    VfsError::InvalidCredential
                } else {
                    seven_zip_error(error)
                }
            })
        }
        ArchiveFormat::Single(compression) => {
            read_single_entry(archive_path, inner, limits, compression)
        }
        ArchiveFormat::Tar(compression) => read_tar_entry(archive_path, inner, limits, compression),
        ArchiveFormat::Rar => read_rar_entry(archive_path, inner, limits, password),
        ArchiveFormat::Container(kind) => containers::read(
            archive_path,
            kind,
            inner,
            limits.max_uncompressed_entry_bytes,
        ),
    }
}

#[derive(Clone)]
struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for SharedBuffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn read_rar_entry(
    archive_path: &Path,
    inner: &str,
    limits: ArchiveLimits,
    password: Option<&str>,
) -> Result<Vec<u8>, VfsError> {
    let archives = open_rar(archive_path, password)?;
    let mut found = false;
    for member in rar_members(&archives)? {
        let name = std::str::from_utf8(member.meta.name_bytes()).map_err(|_| VfsError::Io {
            message: "RAR entry name is not valid UTF-8".into(),
        })?;
        let path = safe_stored_path(name, member.meta.is_directory)?;
        check_limits(member.meta.unpacked_size, member.meta.packed_size, limits)?;
        if path == inner {
            if member.meta.is_directory {
                return Err(VfsError::IsADirectory {
                    location: inner.to_owned(),
                });
            }
            found = true;
        }
    }
    if !found {
        return Err(VfsError::NotFound {
            location: inner.to_owned(),
        });
    }

    let output = Arc::new(Mutex::new(Vec::new()));
    let selected = output.clone();
    let mut selected_complete = false;
    let result = rars::extract_volumes_to(&archives, password.map(str::as_bytes), |meta| {
        if selected_complete {
            return Err(rars::Error::Cancelled);
        }
        let name = String::from_utf8_lossy(meta.name_bytes()).replace('\\', "/");
        if name.trim_end_matches('/') == inner {
            selected_complete = true;
            Ok(Box::new(SharedBuffer(selected.clone())))
        } else {
            Ok(Box::new(std::io::sink()))
        }
    });
    if let Err(error) = result
        && !(selected_complete && rar_cancelled(&error))
    {
        return Err(rar_error(error));
    }
    let bytes = output
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    Ok(bytes)
}

fn read_single_entry(
    archive_path: &Path,
    inner: &str,
    limits: ArchiveLimits,
    compression: TarCompression,
) -> Result<Vec<u8>, VfsError> {
    if inner != single_entry_name(archive_path, compression)? {
        return Err(VfsError::NotFound {
            location: inner.to_owned(),
        });
    }
    let compressed = std::fs::metadata(archive_path)
        .map_err(|error| io_error(error, archive_path))?
        .len();
    let limit = limits.max_uncompressed_entry_bytes.saturating_add(1);
    let mut decoder = tar_reader(archive_path, compression)?.take(limit);
    let mut bytes = Vec::new();
    decoder
        .read_to_end(&mut bytes)
        .map_err(|error| io_error(error, archive_path))?;
    let uncompressed = u64::try_from(bytes.len()).map_err(|_| VfsError::ArchiveResourceLimit {
        kind: "uncompressedEntryBytes",
    })?;
    check_limits(uncompressed, compressed, limits)?;
    Ok(bytes)
}

fn read_tar_entry(
    archive_path: &Path,
    inner: &str,
    limits: ArchiveLimits,
    compression: TarCompression,
) -> Result<Vec<u8>, VfsError> {
    read_tar_entry_from(
        tar_reader(archive_path, compression)?,
        archive_path,
        inner,
        limits,
    )
}

/// Reads one file of a tar stream; `archive_path` only names it in errors.
fn read_tar_entry_from(
    reader: Box<dyn Read>,
    archive_path: &Path,
    inner: &str,
    limits: ArchiveLimits,
) -> Result<Vec<u8>, VfsError> {
    let mut archive = tar::Archive::new(reader);
    for entry in archive
        .entries()
        .map_err(|error| io_error(error, archive_path))?
    {
        let mut entry = entry.map_err(|error| io_error(error, archive_path))?;
        let entry_type = entry.header().entry_type();
        if !(entry_type.is_file() || entry_type.is_dir()) {
            return Err(unsafe_entry_error());
        }
        let path = entry
            .path()
            .map_err(|error| io_error(error, archive_path))?;
        let name = safe_stored_path(&path.to_string_lossy(), entry_type.is_dir())?;
        if name != inner {
            continue;
        }
        if entry_type.is_dir() {
            return Err(VfsError::IsADirectory {
                location: inner.to_owned(),
            });
        }
        let size = entry
            .header()
            .size()
            .map_err(|error| io_error(error, archive_path))?;
        if size > limits.max_uncompressed_entry_bytes {
            return Err(VfsError::ArchiveResourceLimit {
                kind: "uncompressedEntryBytes",
            });
        }
        let capacity = usize::try_from(size).map_err(|_| VfsError::ArchiveResourceLimit {
            kind: "uncompressedEntryBytes",
        })?;
        let mut bytes = Vec::with_capacity(capacity);
        entry
            .read_to_end(&mut bytes)
            .map_err(|error| io_error(error, archive_path))?;
        return Ok(bytes);
    }
    Err(VfsError::NotFound {
        location: inner.to_owned(),
    })
}

fn read_zip_entry(
    archive_path: &Path,
    window: Option<ByteWindow>,
    inner: &str,
    limits: ArchiveLimits,
    password: Option<&str>,
) -> Result<Vec<u8>, VfsError> {
    let mut archive = open_zip_archive(archive_path, window)?;
    let mut item = match password {
        Some(password) => archive.by_name_decrypt(inner, password.as_bytes()),
        None => archive.by_name(inner),
    }
    .map_err(|error| match error {
        zip::result::ZipError::FileNotFound => VfsError::NotFound {
            location: inner.to_owned(),
        },
        zip::result::ZipError::UnsupportedArchive(message)
            if message == zip::result::ZipError::PASSWORD_REQUIRED =>
        {
            VfsError::CredentialRequired
        }
        zip::result::ZipError::InvalidPassword if password.is_none() => {
            VfsError::CredentialRequired
        }
        zip::result::ZipError::InvalidPassword => VfsError::InvalidCredential,
        other => zip_error(other),
    })?;
    if item.is_dir() {
        return Err(VfsError::IsADirectory {
            location: inner.to_owned(),
        });
    }
    check_limits(item.size(), item.compressed_size(), limits)?;
    let capacity = usize::try_from(item.size()).map_err(|_| VfsError::Io {
        message: "archive entry is too large".into(),
    })?;
    let mut bytes = Vec::with_capacity(capacity);
    item.read_to_end(&mut bytes).map_err(|error| VfsError::Io {
        message: error.to_string(),
    })?;
    Ok(bytes)
}

fn check_limits(uncompressed: u64, compressed: u64, limits: ArchiveLimits) -> Result<(), VfsError> {
    if uncompressed > limits.max_uncompressed_entry_bytes {
        return Err(VfsError::ArchiveResourceLimit {
            kind: "uncompressedEntryBytes",
        });
    }
    if uncompressed > 0
        && (compressed == 0 || uncompressed / compressed.max(1) > limits.max_expansion_ratio)
    {
        return Err(VfsError::ArchiveResourceLimit {
            kind: "expansionRatio",
        });
    }
    Ok(())
}

fn safe_entry_path<R: Read>(entry: &zip::read::ZipFile<'_, R>) -> Result<String, VfsError> {
    let path = entry.enclosed_name().ok_or_else(unsafe_entry_error)?;
    if path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(unsafe_entry_error());
    }
    let mut text = path.to_string_lossy().replace('\\', "/");
    if entry.is_dir() {
        text = text.trim_end_matches('/').to_owned();
    }
    Ok(text)
}

fn safe_stored_path(name: &str, is_directory: bool) -> Result<String, VfsError> {
    let normalized = name.replace('\\', "/");
    let path = Path::new(&normalized);
    if normalized.starts_with('/')
        || path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(unsafe_entry_error());
    }
    Ok(if is_directory {
        normalized.trim_end_matches('/').to_owned()
    } else {
        normalized
    })
}

fn unsafe_entry_error() -> VfsError {
    VfsError::UnsafeArchiveEntry
}

#[derive(Debug)]
struct RawEntry {
    name: String,
    kind: EntryKind,
    size: Option<u64>,
    modified_at: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy)]
enum Rewrite<'a> {
    AddFile {
        inner: &'a str,
        staging: &'a Path,
        overwrite: bool,
        method: zip::CompressionMethod,
    },
    AddDirectory(&'a str),
    Remove {
        inner: &'a str,
        recursive: bool,
    },
}

fn rewrite_zip(
    archive_path: &Path,
    rewrite: Rewrite<'_>,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    let source_file = File::open(archive_path).map_err(|error| io_error(error, archive_path))?;
    let mut source = zip::ZipArchive::new(source_file).map_err(zip_error)?;
    let parent = archive_path
        .parent()
        .ok_or_else(|| VfsError::InvalidLocation {
            location: archive_path.display().to_string(),
        })?;
    let replacement = parent.join(format!(".fm-archive-rewrite-{}.tmp", Uuid::new_v4()));
    let mut replacement_guard = TemporaryFileGuard::new(replacement.clone());
    let replacement_file =
        File::create(&replacement).map_err(|error| io_error(error, &replacement))?;
    let mut writer = zip::ZipWriter::new(replacement_file);
    let mut matched = false;
    let remove_prefix = match &rewrite {
        Rewrite::Remove { inner, .. } => Some(format!("{}/", inner.trim_end_matches('/'))),
        _ => None,
    };
    for index in 0..source.len() {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let item = source.by_index_raw(index).map_err(zip_error)?;
        let name = safe_entry_path(&item)?;
        let skip = match &rewrite {
            Rewrite::AddFile {
                inner, overwrite, ..
            } if name == *inner => {
                if !overwrite {
                    return Err(VfsError::AlreadyExists {
                        location: (*inner).to_owned(),
                    });
                }
                matched = true;
                true
            }
            Rewrite::AddDirectory(inner)
                if name.trim_end_matches('/') == inner.trim_end_matches('/') =>
            {
                return Err(VfsError::AlreadyExists {
                    location: (*inner).to_owned(),
                });
            }
            Rewrite::Remove { inner, recursive } => {
                let exact = name.trim_end_matches('/') == inner.trim_end_matches('/');
                let descendant = remove_prefix
                    .as_ref()
                    .is_some_and(|prefix| name.starts_with(prefix));
                if descendant && !recursive {
                    return Err(VfsError::Io {
                        message: "archive directory is not empty".into(),
                    });
                }
                matched |= exact || descendant;
                exact || descendant
            }
            _ => false,
        };
        if !skip {
            writer.raw_copy_file(item).map_err(zip_error)?;
        }
    }
    match rewrite {
        Rewrite::AddFile {
            inner,
            staging,
            method,
            ..
        } => {
            if cancellation.is_cancelled() {
                return Err(VfsError::Cancelled);
            }
            writer
                .start_file(
                    inner,
                    zip::write::SimpleFileOptions::default().compression_method(method),
                )
                .map_err(zip_error)?;
            let mut input = File::open(staging).map_err(|error| io_error(error, staging))?;
            std::io::copy(&mut input, &mut writer).map_err(|error| VfsError::Io {
                message: error.to_string(),
            })?;
        }
        Rewrite::AddDirectory(inner) => {
            writer
                .add_directory(inner, zip::write::SimpleFileOptions::default())
                .map_err(zip_error)?;
        }
        Rewrite::Remove { inner, .. } if !matched => {
            return Err(VfsError::NotFound {
                location: inner.to_owned(),
            });
        }
        Rewrite::Remove { .. } => {}
    }
    let replacement_file = writer.finish().map_err(zip_error)?;
    replacement_file
        .sync_all()
        .map_err(|error| io_error(error, &replacement))?;
    if cancellation.is_cancelled() {
        return Err(VfsError::Cancelled);
    }
    std::fs::rename(&replacement, archive_path).map_err(|error| {
        let _ = std::fs::remove_file(&replacement);
        io_error(error, archive_path)
    })?;
    replacement_guard.disarm();
    if let Rewrite::AddFile { staging, .. } = rewrite {
        let _ = std::fs::remove_file(staging);
    }
    Ok(())
}

struct TemporaryFileGuard {
    path: PathBuf,
    armed: bool,
}

impl TemporaryFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TemporaryFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn paginate(
    entries: Vec<RawEntry>,
    options: ListOptions,
    location: &Location,
    writable: bool,
) -> Result<DirectoryPage, VfsError> {
    let offset = match options.continuation_token {
        Some(token) => token.parse::<usize>().map_err(|_| invalid(location))?,
        None => 0,
    };
    if offset > entries.len() {
        return Err(invalid(location));
    }
    let total = entries.len();
    let page: Vec<_> = entries
        .into_iter()
        .skip(offset)
        .take(options.page_size)
        .map(|entry| {
            let child = location.join(&entry.name).map_err(|_| invalid(location))?;
            let extension = (entry.kind == EntryKind::File)
                .then(|| extension(&entry.name))
                .flatten();
            Ok(EntrySummary {
                id: stable_id(&child),
                location: child,
                name: entry.name,
                kind: entry.kind,
                size: entry.size,
                modified_at: entry.modified_at,
                created_at: None,
                hidden: false,
                read_only: !writable,
                extension,
                mime_type: None,
                icon_key: None,
                metadata_revision: 0,
                git_status: None,
                availability: None,
                cloud_provider: None,
            })
        })
        .collect::<Result<_, VfsError>>()?;
    let next = offset + page.len();
    Ok(DirectoryPage {
        entries: page,
        total_known_entries: Some(total as u64),
        has_more: next < total,
        continuation_token: (next < total).then(|| next.to_string()),
    })
}

fn stable_id(location: &Location) -> EntryId {
    EntryId::from(Uuid::new_v5(&Uuid::NAMESPACE_URL, location.uri.as_bytes()))
}

fn extension(name: &str) -> Option<String> {
    Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_owned)
}

fn check_request(
    location: &Location,
    page_size: usize,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    if cancellation.is_cancelled() {
        return Err(VfsError::Cancelled);
    }
    if page_size == 0 {
        return Err(invalid(location));
    }
    Ok(())
}

fn unsupported<T>(capability: ProviderCapabilities) -> Result<T, VfsError> {
    Err(VfsError::UnsupportedCapability { capability })
}

fn invalid(location: &Location) -> VfsError {
    VfsError::InvalidLocation {
        location: location.uri.clone(),
    }
}
fn join_error(error: tokio::task::JoinError) -> VfsError {
    VfsError::Io {
        message: format!("archive worker failed: {error}"),
    }
}
fn zip_error(error: zip::result::ZipError) -> VfsError {
    VfsError::Io {
        message: format!("invalid ZIP archive: {error}"),
    }
}
fn seven_zip_error(error: sevenz_rust2::Error) -> VfsError {
    match error {
        sevenz_rust2::Error::PasswordRequired => VfsError::CredentialRequired,
        sevenz_rust2::Error::MaybeBadPassword(_) => VfsError::InvalidCredential,
        other => VfsError::Io {
            message: format!("invalid 7z archive: {other}"),
        },
    }
}
fn rar_error(error: rars::Error) -> VfsError {
    match error {
        rars::Error::NeedPassword => VfsError::CredentialRequired,
        rars::Error::WrongPasswordOrCorruptData => VfsError::InvalidCredential,
        rars::Error::AtArchiveOffset { source, .. } | rars::Error::AtEntry { source, .. } => {
            rar_error(*source)
        }
        other => VfsError::Io {
            message: format!("invalid RAR archive: {other}"),
        },
    }
}

fn rar_cancelled(error: &rars::Error) -> bool {
    match error {
        rars::Error::Cancelled => true,
        rars::Error::AtArchiveOffset { source, .. } | rars::Error::AtEntry { source, .. } => {
            rar_cancelled(source)
        }
        _ => false,
    }
}
fn io_error(error: std::io::Error, path: &Path) -> VfsError {
    match error.kind() {
        std::io::ErrorKind::NotFound => VfsError::NotFound {
            location: path.display().to_string(),
        },
        std::io::ErrorKind::PermissionDenied => VfsError::PermissionDenied {
            location: path.display().to_string(),
        },
        _ => VfsError::Io {
            message: error.to_string(),
        },
    }
}

#[cfg(test)]
mod unit_tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn session_cache_reuses_entries_and_invalidates_changed_archives() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let cache_root = directory.path().join("cache");
        let archive_path = directory.path().join("comic.rar");
        std::fs::write(&archive_path, b"first archive").expect("write archive fixture");
        let first_key = CacheKey::new(&archive_path, None, "001.jpg").expect("first fingerprint");
        let mut cache = SessionExtractionCache::new_in(&cache_root).expect("create cache");

        cache
            .insert(first_key.clone(), b"page one")
            .expect("cache page");
        assert_eq!(cache.read(&first_key), Some(b"page one".to_vec()));

        std::fs::write(&archive_path, b"changed archive contents").expect("change archive fixture");
        let changed_key =
            CacheKey::new(&archive_path, None, "001.jpg").expect("changed fingerprint");
        assert_ne!(changed_key, first_key);
        assert_eq!(cache.read(&changed_key), None);
    }

    #[test]
    fn startup_cleanup_removes_only_abandoned_sessions() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let cache_root = directory.path().join("cache");
        let active = SessionExtractionCache::new_in(&cache_root).expect("create active cache");
        let active_path = active.directory.path().to_path_buf();
        let abandoned = cache_root.join(format!("{CACHE_SESSION_PREFIX}abandoned"));
        create_private_directory(&abandoned).expect("create abandoned cache");
        File::create(abandoned.join("session.lock")).expect("create abandoned lock");
        std::fs::write(abandoned.join("plaintext"), b"cached page")
            .expect("write abandoned cache entry");

        let second = SessionExtractionCache::new_in(&cache_root).expect("create second cache");

        assert!(active_path.exists(), "locked active cache must remain");
        assert!(
            !abandoned.exists(),
            "unlocked crashed cache must be removed"
        );
        drop(second);
        drop(active);
        assert!(
            !active_path.exists(),
            "normal shutdown removes session cache"
        );
    }

    #[test]
    fn cancelled_rewrite_preserves_archive_and_removes_temporary_file() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let archive_path = directory.path().join("sample.zip");
        let file = File::create(&archive_path).expect("create ZIP");
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("first.txt", zip::write::SimpleFileOptions::default())
            .expect("start entry");
        writer.write_all(b"first").expect("write entry");
        writer
            .start_file("second.txt", zip::write::SimpleFileOptions::default())
            .expect("start entry");
        writer.write_all(b"second").expect("write entry");
        writer.finish().expect("finish ZIP");
        let before = std::fs::read(&archive_path).expect("read original ZIP");
        let cancellation = CancellationToken::new();
        cancellation.cancel();

        let result = rewrite_zip(
            &archive_path,
            Rewrite::Remove {
                inner: "first.txt",
                recursive: false,
            },
            &cancellation,
        );

        assert!(matches!(result, Err(VfsError::Cancelled)));
        assert_eq!(
            std::fs::read(&archive_path).expect("read preserved ZIP"),
            before
        );
        let leftovers = std::fs::read_dir(directory.path())
            .expect("list temporary directory")
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".fm-archive-rewrite-")
            })
            .count();
        assert_eq!(leftovers, 0);
    }
}
