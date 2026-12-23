//! What the archive provider does for an archive on another provider (task 0499): finding its
//! files, reading entries and keeping what has been decoded.

use crate::{
    ArchiveFileSystemProvider, ArchiveIdentity, CACHE_MAX_BYTES, CacheKey,
    range_reader::RangeReader,
    remote_browse::{RemoteArchive, RemoteParts, copy_remote, direct_span},
    remote_stream::stream_entry,
    volumes::{Folder, SetHint, VolumeKind, Volumes, classify_in, set_hint},
};
use fm_domain::Location;
use fm_vfs::{EntryRef, FileSystemProvider, ListOptions, ProviderReadStream, VfsError};
use std::{
    collections::HashMap,
    fs::File,
    io::Write,
    path::PathBuf,
    sync::{Arc, PoisonError},
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::sync::CancellationToken;

/// How many entries of a server folder are asked for at a time.
const PAGE: usize = 1_000;

/// The files of one folder on a server, as candidates for the parts of a set.
struct RemoteFolder<'a> {
    files: HashMap<String, RemoteFile>,
    open: &'a dyn Fn(&RemoteFile) -> Option<RangeReader>,
}

struct RemoteFile {
    location: Location,
    size: u64,
    modified: Option<chrono::DateTime<chrono::Utc>>,
}

impl Folder for RemoteFolder<'_> {
    type Part = RangeReader;

    fn find(&self, name: &str) -> Option<RangeReader> {
        self.files.get(name).and_then(|file| (self.open)(file))
    }

    fn label(&self, name: &str) -> String {
        name.to_owned()
    }
}

/// A file the decoder can write to from wherever it keeps its writer.
#[derive(Clone)]
struct SharedFile(Arc<File>);

impl Write for SharedFile {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        (&*self.0).write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        (&*self.0).flush()
    }
}

fn entry_ref(location: &Location) -> EntryRef {
    EntryRef {
        id: crate::stable_id(location),
        location: location.clone(),
    }
}

async fn file_stream(
    path: PathBuf,
    offset: u64,
    length: Option<u64>,
) -> Result<ProviderReadStream, VfsError> {
    let io = |error: std::io::Error| crate::io_error(error, &path);
    let mut file = tokio::fs::File::open(&path).await.map_err(io)?;
    file.seek(std::io::SeekFrom::Start(offset))
        .await
        .map_err(io)?;
    Ok(Box::pin(file.take(length.unwrap_or(u64::MAX))))
}

impl ArchiveFileSystemProvider {
    fn range_reader(
        &self,
        provider: &Arc<dyn FileSystemProvider>,
        file: &RemoteFile,
        cancellation: &CancellationToken,
    ) -> Result<RangeReader, VfsError> {
        Ok(RangeReader::new(
            Arc::clone(provider),
            entry_ref(&file.location),
            file.size,
            cancellation.clone(),
        )
        .map_err(|error| match error {
            VfsError::UnsupportedCapability { .. } => VfsError::Io {
                message: "this server cannot read parts of a file; copy the archive to a local \
                          folder first"
                    .into(),
            },
            other => other,
        })?
        .with_modified(file.modified)
        .with_cache(Arc::clone(&self.block_cache)))
    }

    async fn remote_file(
        provider: &Arc<dyn FileSystemProvider>,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<RemoteFile, VfsError> {
        let entry = entry_ref(location);
        let size = provider.file_size(&entry, cancellation.clone()).await?;
        // Unknown for a provider that cannot say; the size still tells most changes apart.
        let modified = provider
            .inspect(&entry, cancellation.clone())
            .await
            .ok()
            .and_then(|found| found.modified_at);
        Ok(RemoteFile {
            location: location.clone(),
            size,
            modified,
        })
    }

    async fn folder_files(
        provider: &Arc<dyn FileSystemProvider>,
        folder: &Location,
        cancellation: &CancellationToken,
    ) -> Result<HashMap<String, RemoteFile>, VfsError> {
        let mut files = HashMap::new();
        let mut continuation_token = None;
        loop {
            let page = provider
                .list(
                    folder,
                    ListOptions {
                        page_size: PAGE,
                        continuation_token,
                    },
                    cancellation.clone(),
                )
                .await?;
            for entry in page.entries {
                if let Some(size) = entry.size {
                    files.insert(
                        entry.name,
                        RemoteFile {
                            location: entry.location,
                            size,
                            modified: entry.modified_at,
                        },
                    );
                }
            }
            continuation_token = page.continuation_token;
            if continuation_token.is_none() {
                return Ok(files);
            }
        }
    }

    /// Whether `name` next to `remote` is a file.
    async fn sibling_exists(
        provider: &Arc<dyn FileSystemProvider>,
        folder: &Location,
        name: &str,
        cancellation: &CancellationToken,
    ) -> bool {
        match folder.join(name) {
            Ok(location) => provider
                .file_size(&entry_ref(&location), cancellation.clone())
                .await
                .is_ok(),
            Err(_) => false,
        }
    }

    /// The file or files that make up the archive at `remote`; passes through it are reported as
    /// concerning `listed`.
    pub(crate) async fn remote_archive(
        &self,
        remote: &Location,
        listed: &Location,
        cancellation: &CancellationToken,
    ) -> Result<RemoteArchive, VfsError> {
        let provider = self.remote_source.provider(remote)?;
        let (pass, token) = self.scans.begin(listed, cancellation);
        let password = self.password_of(&ArchiveIdentity::Remote(remote.uri.clone()));
        let name = remote.name().map_err(|_| crate::invalid(remote))?;
        let folder = remote
            .parent()
            .map_err(|_| crate::invalid(remote))?
            .ok_or_else(|| crate::invalid(remote))?;
        let may_be_a_set = match set_hint(&name) {
            SetHint::Never => false,
            SetHint::Certain => true,
            SetHint::IfPresent(sibling) => {
                Self::sibling_exists(&provider, &folder, &sibling, &token).await
            }
        };
        if may_be_a_set {
            let files = Self::folder_files(&provider, &folder, &token).await?;
            let open = |file: &RemoteFile| self.range_reader(&provider, file, &token).ok();
            match classify_in(&RemoteFolder { files, open: &open }, &name)? {
                Volumes::Single => {}
                Volumes::Member { first } => {
                    let first = first.entry().location.name().unwrap_or_default();
                    return Err(VfsError::Io {
                        message: format!(
                            "open the first part of this multi-volume archive: {first}"
                        ),
                    });
                }
                Volumes::Set(set) => {
                    let parts = if set.kind() == VolumeKind::Rar {
                        RemoteParts::RarVolumes(set.parts().to_vec())
                    } else {
                        RemoteParts::Split(set)
                    };
                    return Ok(RemoteArchive::new(parts, password, pass));
                }
            }
        }
        let file = Self::remote_file(&provider, remote, &token).await?;
        let reader = self.range_reader(&provider, &file, &token)?;
        Ok(RemoteArchive::new(RemoteParts::One(reader), password, pass))
    }

    fn cache_key(archive: &RemoteArchive, remote: &Location, inner: &str) -> CacheKey {
        CacheKey {
            archive_path: PathBuf::from(&remote.uri),
            window: None,
            versions: archive
                .versions()
                .into_iter()
                .map(|version| {
                    let modified = version
                        .modified
                        .and_then(|time| time.timestamp_nanos_opt())
                        .unwrap_or_default();
                    (version.size, u128::from(modified.unsigned_abs()))
                })
                .collect(),
            inner: inner.to_owned(),
        }
    }

    fn cached(&self, key: &CacheKey) -> Option<PathBuf> {
        self.extraction_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            .and_then(|cache| cache.lookup(key))
            .map(|(path, _)| path)
    }

    /// Decodes `inner` into the session cache, so it can be read in any order afterwards.
    async fn expand(
        &self,
        archive: RemoteArchive,
        key: CacheKey,
        inner: &str,
    ) -> Result<PathBuf, VfsError> {
        let unavailable = || VfsError::Io {
            message: "the archive cache is not available".into(),
        };
        let staging = self
            .extraction_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|cache| cache.staging_path())
            .ok_or_else(unavailable)?;
        let mut limits = self.limits;
        limits.max_uncompressed_entry_bytes =
            limits.max_uncompressed_entry_bytes.min(CACHE_MAX_BYTES);
        let inner = inner.to_owned();
        let destination = staging.clone();
        let written = tokio::task::spawn_blocking(move || {
            let file =
                File::create(&destination).map_err(|error| crate::io_error(error, &destination))?;
            copy_remote(&archive, &inner, limits, SharedFile(Arc::new(file)))?;
            std::fs::metadata(&destination)
                .map(|metadata| metadata.len())
                .map_err(|error| crate::io_error(error, &destination))
        })
        .await
        .map_err(crate::join_error)?;
        let size = match written {
            Ok(size) => size,
            Err(error) => {
                let _ = std::fs::remove_file(&staging);
                return Err(error);
            }
        };
        self.extraction_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            .and_then(|cache| cache.adopt(key, staging, size))
            .ok_or(VfsError::ArchiveResourceLimit {
                kind: "seekableEntryBytes",
            })
    }

    /// The local copy of `inner` of the archive at `remote`, such as an archive nested in it.
    pub(crate) async fn materialize_remote(
        &self,
        remote: &Location,
        listed: &Location,
        inner: &str,
        cancellation: &CancellationToken,
    ) -> Result<PathBuf, VfsError> {
        let archive = self.remote_archive(remote, listed, cancellation).await?;
        let key = Self::cache_key(&archive, remote, inner);
        match self.cached(&key) {
            Some(path) => Ok(path),
            None => self.expand(archive, key, inner).await,
        }
    }

    /// A stream of `length` bytes from `offset` of one file of a remote archive. Bytes stored as
    /// they are come straight from the provider. A read from the start is decoded as it goes; a
    /// read from further on decodes the file once into the session cache, so that the next one
    /// does not start over.
    pub(crate) async fn remote_entry_stream(
        &self,
        remote: &Location,
        listed: &Location,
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
        let archive = self.remote_archive(remote, listed, &cancellation).await?;
        let key = Self::cache_key(&archive, remote, &inner);
        if let Some(path) = self.cached(&key) {
            return file_stream(path, offset, length).await;
        }
        let single = match &archive.parts {
            RemoteParts::One(reader) => Some((reader.provider(), reader.entry().clone())),
            _ => None,
        };
        let name = inner.clone();
        let (archive, span) = tokio::task::spawn_blocking(move || {
            direct_span(&archive, &name).map(|span| (archive, span))
        })
        .await
        .map_err(crate::join_error)??;
        if let (Some((provider, entry)), Some((start, size))) = (single, span) {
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
        let archive = if offset > 0 {
            match self.expand(archive, key, &inner).await {
                Ok(path) => return file_stream(path, offset, length).await,
                // Too large to keep: decode and drop what comes before the offset.
                Err(VfsError::ArchiveResourceLimit { .. }) => {
                    self.remote_archive(remote, listed, &cancellation).await?
                }
                Err(error) => return Err(error),
            }
        } else {
            archive
        };
        let limits = self.limits;
        stream_entry(offset, length, move |sink| {
            copy_remote(&archive, &inner, limits, sink)
        })
        .await
    }

    /// Stops a pass reported through the scan observer. Returns whether it was running.
    #[must_use]
    pub fn cancel_scan(&self, scan_id: uuid::Uuid) -> bool {
        self.scans.cancel(scan_id)
    }
}
