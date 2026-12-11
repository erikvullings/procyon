use super::*;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::sync::{MappedMutexGuard, Mutex as AsyncMutex, MutexGuard};

/// Private payload spool shared by the copy executors of one operation.
#[derive(Default)]
pub struct OperationTarReader {
    archives: AsyncMutex<HashMap<PathBuf, Option<Spool>>>,
}

/// Evidence captured from the bytes and descriptor of a successful private write.
pub struct StagedLocalCopy {
    /// Number of bytes written.
    pub size: u64,
    /// Modification time of the private file before publication.
    pub modified_at: Option<DateTime<Utc>>,
    /// BLAKE3 digest of the bytes written.
    pub content_hash: String,
}

struct Spool {
    file: tempfile::NamedTempFile,
    small_reader: Arc<Mutex<File>>,
    files: HashMap<String, StagedEntry>,
    fingerprint: FileFingerprint,
    total: u64,
}

#[derive(Clone, Copy)]
struct StagedEntry {
    offset: u64,
    size: u64,
    modified: Option<i64>,
}

const MAX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;

impl OperationTarReader {
    /// Returns the size and modification time recorded during the sequential pass.
    pub async fn revision(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Option<(u64, Option<i64>)>, VfsError> {
        Ok(self
            .lookup(location, cancellation)
            .await?
            .map(|entry| (entry.size, entry.modified)))
    }

    /// Opens a staged entry, or returns None for formats or sizes outside the fast path.
    pub async fn open(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Option<ProviderReadStream>, VfsError> {
        let Some((spool, entry)) = self.lookup_with_spool(location, cancellation).await? else {
            return Ok(None);
        };
        let path = spool.file.path();
        let mut file = tokio::fs::File::open(path)
            .await
            .map_err(|error| io_error(error, path))?;
        file.seek(SeekFrom::Start(entry.offset))
            .await
            .map_err(|error| io_error(error, path))?;
        Ok(Some(Box::pin(file.take(entry.size))))
    }

    /// Stages a small member into an operation-owned local partial in one blocking job.
    /// The caller still owns conflict resolution, journaling and final publication.
    pub async fn stage_small_local_copy(
        &self,
        source: &Location,
        partial: &Path,
        cancellation: &CancellationToken,
    ) -> Result<Option<StagedLocalCopy>, VfsError> {
        const SMALL_COPY_BYTES: u64 = 128 * 1024;
        let Some((spool, entry)) = self.lookup_with_spool(source, cancellation).await? else {
            return Ok(None);
        };
        if entry.size > SMALL_COPY_BYTES {
            return Ok(None);
        }
        let source_path = spool.file.path().to_owned();
        let small_reader = Arc::clone(&spool.small_reader);
        let partial = partial.to_owned();
        let cancellation = cancellation.clone();
        let result = tokio::task::spawn_blocking(move || {
            if cancellation.is_cancelled() {
                return Err(VfsError::Cancelled);
            }
            let mut bytes = vec![0; entry.size as usize];
            {
                let mut reader = small_reader
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                reader
                    .seek(SeekFrom::Start(entry.offset))
                    .map_err(|error| io_error(error, &source_path))?;
                reader
                    .read_exact(&mut bytes)
                    .map_err(|error| io_error(error, &source_path))?;
            }
            if cancellation.is_cancelled() {
                return Err(VfsError::Cancelled);
            }
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&partial)
                .map_err(|error| io_error(error, &partial))?;
            output
                .write_all(&bytes)
                .map_err(|error| io_error(error, &partial))?;
            let metadata = output
                .metadata()
                .map_err(|error| io_error(error, &partial))?;
            Ok(Some(StagedLocalCopy {
                size: entry.size,
                modified_at: metadata.modified().ok().map(DateTime::<Utc>::from),
                content_hash: blake3::hash(&bytes).to_hex().to_string(),
            }))
        })
        .await
        .map_err(join_error)?;
        drop(spool);
        result
    }

    async fn lookup(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Option<StagedEntry>, VfsError> {
        Ok(self
            .lookup_with_spool(location, cancellation)
            .await?
            .map(|(_, entry)| entry))
    }

    async fn lookup_with_spool(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Option<(MappedMutexGuard<'_, Spool>, StagedEntry)>, VfsError> {
        let parsed = ParsedArchiveLocation::parse(location)?;
        if !parsed.nested.is_empty() {
            return Ok(None);
        }
        let mut archives = self.archives.lock().await;
        if cancellation.is_cancelled() {
            archives.clear();
            return Err(VfsError::Cancelled);
        }
        if !archives.contains_key(&parsed.archive_path) {
            let path = parsed.archive_path.clone();
            let token = cancellation.clone();
            // The budget is shared across all archives in this operation.
            let remaining = MAX_BYTES
                .saturating_sub(archives.values().flatten().map(|spool| spool.total).sum());
            let spool = tokio::task::spawn_blocking(move || stage(&path, remaining, &token))
                .await
                .map_err(join_error)??;
            archives.insert(parsed.archive_path.clone(), spool);
        }
        if cancellation.is_cancelled() {
            archives.clear();
            return Err(VfsError::Cancelled);
        }
        let Some(spool) = archives.get(&parsed.archive_path).and_then(Option::as_ref) else {
            return Ok(None);
        };
        if FileFingerprint::of(&parsed.archive_path)? != spool.fingerprint {
            return Err(VfsError::Io {
                message: "Archive changed during extraction".into(),
            });
        }
        let entry = *spool
            .files
            .get(&parsed.inner)
            .ok_or_else(|| VfsError::NotFound {
                location: location.uri.clone(),
            })?;
        let spool = MutexGuard::map(archives, |archives| {
            archives
                .get_mut(&parsed.archive_path)
                .and_then(Option::as_mut)
                .expect("staged archive is still locked")
        });
        Ok(Some((spool, entry)))
    }
}

fn stage(path: &Path, budget: u64, token: &CancellationToken) -> Result<Option<Spool>, VfsError> {
    let ArchiveFormat::Tar(compression) = detect_format(path)? else {
        return Ok(None);
    };
    if matches!(compression, TarCompression::None) {
        return Ok(None);
    }
    let fingerprint = FileFingerprint::of(path)?;
    let mut file = tempfile::NamedTempFile::new().map_err(|error| io_error(error, path))?;
    let mut files = HashMap::new();
    let mut total = 0;
    let mut archive = tar::Archive::new(tar_reader(path, compression)?);
    let mut buffer = vec![0; 128 * 1024];
    for entry in archive.entries().map_err(|error| io_error(error, path))? {
        if token.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let mut entry = entry.map_err(|error| io_error(error, path))?;
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir()) {
            return Err(unsafe_entry_error());
        }
        let name = safe_stored_path(
            &entry
                .path()
                .map_err(|error| io_error(error, path))?
                .to_string_lossy(),
            kind.is_dir(),
        )?;
        if kind.is_dir() || files.contains_key(&name) {
            continue;
        }
        let size = entry.size();
        if size > budget - total || files.len() == MAX_ENTRIES {
            return Ok(None);
        }
        let mut left = size;
        while left > 0 {
            if token.is_cancelled() {
                return Err(VfsError::Cancelled);
            }
            let count = left.min(buffer.len() as u64) as usize;
            entry
                .read_exact(&mut buffer[..count])
                .map_err(|error| io_error(error, path))?;
            file.write_all(&buffer[..count])
                .map_err(|error| io_error(error, path))?;
            left -= count as u64;
        }
        files.insert(
            name,
            StagedEntry {
                offset: total,
                size,
                modified: entry
                    .header()
                    .mtime()
                    .ok()
                    .and_then(unix_seconds_to_utc)
                    .map(|time| time.timestamp_millis()),
            },
        );
        total += size;
    }
    if token.is_cancelled() {
        return Err(VfsError::Cancelled);
    }
    if FileFingerprint::of(path)? != fingerprint {
        return Err(VfsError::Io {
            message: "Archive changed during extraction".into(),
        });
    }
    let small_reader = Arc::new(Mutex::new(
        file.reopen().map_err(|error| io_error(error, path))?,
    ));
    Ok(Some(Spool {
        file,
        small_reader,
        files,
        fingerprint,
        total,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(path: &Path, unsafe_path: bool) {
        let gzip =
            flate2::write::GzEncoder::new(File::create(path).unwrap(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gzip);
        for (name, data) in [("second", b"two"), ("first", b"one")] {
            let mut header = tar::Header::new_ustar();
            header.set_path(name).unwrap();
            if unsafe_path {
                header.as_mut_bytes()[..100].fill(0);
                header.as_mut_bytes()[..9].copy_from_slice(b"../escape");
            }
            header.set_size(3);
            header.set_cksum();
            tar.append(&header, &data[..]).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn stages_out_of_order_entries_and_releases_storage() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("archive.tar.gz");
        fixture(&archive, false);
        let token = CancellationToken::new();
        assert!(stage(&archive, 5, &token).unwrap().is_none());
        let spool = stage(&archive, 6, &token).unwrap().unwrap();
        let staged = spool.file.path().to_owned();
        std::fs::remove_file(archive).unwrap();
        for (name, expected) in [("first", b"one"), ("second", b"two")] {
            let mut file = File::open(&staged).unwrap();
            file.seek(SeekFrom::Start(spool.files[name].offset))
                .unwrap();
            let mut actual = [0; 3];
            file.read_exact(&mut actual).unwrap();
            assert_eq!(&actual, expected);
        }
        drop(spool);
        assert!(!staged.exists());
    }

    #[tokio::test]
    async fn cancellation_releases_a_previously_staged_archive() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("archive.tar.gz");
        fixture(&archive, false);
        let file = Location::from_native_path(&archive).unwrap();
        let location = Location::parse(&format!("archive://{}!/first", &file.uri[7..])).unwrap();
        let reader = OperationTarReader::default();
        let token = CancellationToken::new();
        drop(reader.open(&location, &token).await.unwrap().unwrap());
        let staged = reader.archives.lock().await[&archive]
            .as_ref()
            .unwrap()
            .file
            .path()
            .to_owned();
        token.cancel();
        assert!(matches!(
            reader.open(&location, &token).await,
            Err(VfsError::Cancelled)
        ));
        assert!(!staged.exists());
    }

    #[test]
    fn rejects_traversal_and_honors_cancellation() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("archive.tar.gz");
        fixture(&archive, true);
        let token = CancellationToken::new();
        assert!(stage(&archive, 6, &token).is_err());
        fixture(&archive, false);
        token.cancel();
        assert!(matches!(
            stage(&archive, 6, &token),
            Err(VfsError::Cancelled)
        ));
    }
}
