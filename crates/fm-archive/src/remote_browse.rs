//! Listing and reading whatever archive lies on a server, through ranged reads (task 0499).
//!
//! Everything here blocks and must run on a blocking thread.

use crate::{
    ArchiveLimits, ArchiveSummaryMetadata, RawEntry, TarCompression, TarEntry, check_limits,
    collect_children, copy_rar_entry, decode_stream, list_zip_entries,
    range_reader::{FileVersion, RangeReader},
    rar_children, rar_error, safe_stored_path,
    scan::Pass,
    scan_tar_reader, seven_zip_error, tar_label,
    volumes::{PartRead, VolumeSet},
    zip_entry_error,
};
use fm_vfs::VfsError;
use std::{
    io::{self, Read, Seek, SeekFrom, Write},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

/// How long a remote tar listing is trusted.
const TAR_LISTING_TTL: Duration = Duration::from_secs(300);

const SEVEN_Z_MAGIC: &[u8] = b"7z\xBC\xAF\x27\x1C";

/// The file or files on the server that make up one archive.
pub(crate) enum RemoteParts {
    One(RangeReader),
    /// A split set read as one stream (ZIP, 7z).
    Split(VolumeSet<RangeReader>),
    /// The volumes of a RAR set, in order.
    RarVolumes(Vec<RangeReader>),
}

/// An archive on a server, ready to be listed or read once.
pub(crate) struct RemoteArchive {
    pub parts: RemoteParts,
    pub password: Option<Zeroizing<String>>,
    pub pass: Arc<Pass>,
}

impl RemoteArchive {
    pub(crate) fn new(
        parts: RemoteParts,
        password: Option<Zeroizing<String>>,
        pass: Arc<Pass>,
    ) -> Self {
        Self {
            parts,
            password,
            pass,
        }
    }

    /// The state of every file, so a change to any of them is noticed.
    pub(crate) fn versions(&self) -> Vec<FileVersion> {
        match &self.parts {
            RemoteParts::One(reader) => vec![reader.version()],
            RemoteParts::Split(set) => set.parts().iter().map(RangeReader::version).collect(),
            RemoteParts::RarVolumes(readers) => readers.iter().map(RangeReader::version).collect(),
        }
    }

    fn password(&self) -> Option<&str> {
        self.password.as_ref().map(|password| password.as_str())
    }

    /// The archive as one seekable stream from the start. RAR volumes are no such stream.
    fn input(&self) -> Result<Metered, VfsError> {
        match &self.parts {
            RemoteParts::One(reader) => Ok(Metered::new(
                Box::new(reader.duplicate()),
                0,
                reader.size(),
                Arc::clone(&self.pass),
            )),
            RemoteParts::Split(set) => {
                let reader = set.reader()?;
                let size = reader.total();
                Ok(Metered::new(
                    Box::new(reader),
                    0,
                    size,
                    Arc::clone(&self.pass),
                ))
            }
            RemoteParts::RarVolumes(_) => Err(browse_unsupported()),
        }
    }

    /// The RAR volumes, opened; progress runs over all of them together.
    fn open_rar(&self) -> Result<Vec<rars::Archive>, VfsError> {
        let readers: Vec<&RangeReader> = match &self.parts {
            RemoteParts::One(reader) => vec![reader],
            RemoteParts::RarVolumes(readers) => readers.iter().collect(),
            RemoteParts::Split(_) => return Err(browse_unsupported()),
        };
        let total = readers.iter().map(|reader| reader.size()).sum();
        let mut base = 0;
        readers
            .into_iter()
            .map(|reader| {
                let input = Metered::new(
                    Box::new(reader.duplicate()),
                    base,
                    total,
                    Arc::clone(&self.pass),
                );
                base += reader.size();
                rars::ArchiveReader::read_reader_with_options(
                    input,
                    rars::ArchiveReadOptions::with_optional_password(
                        self.password().map(str::as_bytes),
                    ),
                )
                .map_err(rar_error)
            })
            .collect()
    }
}

/// A part of a remote archive that tells the running pass how far it has been read.
struct Metered {
    inner: Box<dyn PartRead>,
    /// Where this part starts within the whole.
    base: u64,
    total: u64,
    position: u64,
    pass: Arc<Pass>,
}

impl Metered {
    fn new(inner: Box<dyn PartRead>, base: u64, total: u64, pass: Arc<Pass>) -> Self {
        Self {
            inner,
            base,
            total,
            position: 0,
            pass,
        }
    }
}

impl Read for Metered {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(out)?;
        self.position += count as u64;
        if count > 0 {
            self.pass.advance(self.base + self.position, self.total);
        }
        Ok(count)
    }
}

impl Seek for Metered {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        self.position = self.inner.seek(target)?;
        Ok(self.position)
    }
}

/// The whole listing of a remote tar, kept so that opening its folders does not read it again.
type RemoteTarEntries = Arc<Vec<TarEntry>>;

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
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|kept| kept.version == *version && kept.listed_at.elapsed() < TAR_LISTING_TTL)
            .map(|kept| Arc::clone(&kept.entries))
    }

    fn keep(&self, version: FileVersion, entries: RemoteTarEntries) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(KeptListing {
            version,
            listed_at: Instant::now(),
            entries,
        });
    }
}

/// What kind of archive a remote file is, as far as it can be browsed without downloading it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RemoteFormat {
    /// Directory at the end: a few blocks list it.
    Zip,
    /// Header at the end.
    SevenZip,
    /// Directory records near the start of the image.
    Iso,
    /// A tar, plain or compressed: listed by streaming through the whole file without storing it.
    Tar(TarCompression),
    /// File headers spread through the archive, found by seeking from one to the next.
    Rar,
}

fn read_at(input: &mut Metered, offset: u64, length: usize) -> io::Result<Vec<u8>> {
    input.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::with_capacity(length);
    input.by_ref().take(length as u64).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn browse_unsupported() -> VfsError {
    VfsError::Io {
        message: "this archive format cannot be browsed on the server; copy it to a local folder \
                  first"
            .into(),
    }
}

/// Works out what `archive` holds from its first block (plus, for compressed files, the start of
/// the decompressed stream).
fn detect(archive: &RemoteArchive) -> Result<RemoteFormat, VfsError> {
    if matches!(archive.parts, RemoteParts::RarVolumes(_)) {
        return Ok(RemoteFormat::Rar);
    }
    let io = |error: io::Error| VfsError::Io {
        message: error.to_string(),
    };
    let mut input = archive.input()?;
    let head = read_at(&mut input, 0, 512).map_err(io)?;
    if head.starts_with(SEVEN_Z_MAGIC) {
        return Ok(RemoteFormat::SevenZip);
    }
    if head.starts_with(b"Rar!\x1a\x07") {
        return Ok(RemoteFormat::Rar);
    }
    if head.starts_with(b"PK") {
        return Ok(RemoteFormat::Zip);
    }
    if input.total > 32_774 && read_at(&mut input, 32_769, 5).map_err(io)? == b"CD001" {
        return Ok(RemoteFormat::Iso);
    }
    let compression = if head.starts_with(b"\x1f\x8b") {
        TarCompression::Gzip
    } else if head.starts_with(b"BZh") {
        TarCompression::Bzip2
    } else if head.starts_with(b"\xfd7zXZ\0") {
        TarCompression::Xz
    } else if head.starts_with(b"\x28\xb5\x2f\xfd") {
        TarCompression::Zstd
    } else if head.starts_with(b"\x04\x22\x4d\x18") {
        TarCompression::Lz4
    } else if head.len() >= 262 && &head[257..262] == b"ustar" {
        return Ok(RemoteFormat::Tar(TarCompression::None));
    } else {
        // A spanned ZIP starts with its marker or a local header; both begin with `PK`.
        return Err(browse_unsupported());
    };
    let mut start = Vec::with_capacity(262);
    decode_stream(archive.input()?, compression)?
        .take(262)
        .read_to_end(&mut start)
        .map_err(io)?;
    if start.len() >= 262 && &start[257..262] == b"ustar" {
        Ok(RemoteFormat::Tar(compression))
    } else {
        Err(browse_unsupported())
    }
}

fn seven_zip_password(archive: &RemoteArchive) -> sevenz_rust2::Password {
    archive
        .password()
        .map_or_else(sevenz_rust2::Password::empty, sevenz_rust2::Password::from)
}

/// The format of an archive on a server, and the size of the file that holds it. Summing the
/// packed entries, as for a local file, would mean reading far more of it.
pub(crate) fn summarize_remote(
    archive: &RemoteArchive,
) -> Result<ArchiveSummaryMetadata, VfsError> {
    let format = archive.pass.outcome(detect(archive))?;
    let format = match format {
        RemoteFormat::Zip => "zip",
        RemoteFormat::SevenZip => "7z",
        RemoteFormat::Rar => "rar",
        RemoteFormat::Iso => "iso",
        RemoteFormat::Tar(compression) => tar_label(compression),
    };
    let compressed_size = match format {
        "tar" => None,
        _ => Some(archive.input()?.total),
    };
    Ok(ArchiveSummaryMetadata {
        format,
        compressed_size,
    })
}

/// Lists the children of `requested` of whatever `archive` holds.
pub(crate) fn list_remote(
    archive: &RemoteArchive,
    requested: &str,
    tar_listing: &RemoteTarListing,
) -> Result<Vec<RawEntry>, VfsError> {
    archive
        .pass
        .outcome(list_entries(archive, requested, tar_listing))
}

fn list_entries(
    archive: &RemoteArchive,
    requested: &str,
    tar_listing: &RemoteTarListing,
) -> Result<Vec<RawEntry>, VfsError> {
    let version = match &archive.parts {
        RemoteParts::One(reader) => Some(reader.version()),
        _ => None,
    };
    if let Some(entries) = version
        .as_ref()
        .and_then(|version| tar_listing.get(version))
    {
        return collect_children(entries.as_ref().clone(), requested);
    }
    match detect(archive)? {
        RemoteFormat::Rar => rar_children(&archive.open_rar()?, requested),
        RemoteFormat::Zip => {
            let mut zip = zip::ZipArchive::new(archive.input()?).map_err(crate::zip_error)?;
            list_zip_entries(&mut zip, requested)
        }
        RemoteFormat::SevenZip => {
            let reader =
                sevenz_rust2::ArchiveReader::new(archive.input()?, seven_zip_password(archive))
                    .map_err(seven_zip_error)?;
            let entries = reader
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
        RemoteFormat::Iso => collect_children(
            crate::containers::list_iso(&mut archive.input()?)?,
            requested,
        ),
        RemoteFormat::Tar(compression) => {
            archive.pass.start();
            let stream = decode_stream(archive.input()?, compression)?;
            let entries = Arc::new(scan_tar_reader(
                stream,
                std::path::Path::new("remote archive"),
            )?);
            if let Some(version) = version {
                tar_listing.keep(version, Arc::clone(&entries));
            }
            collect_children(entries.as_ref().clone(), requested)
        }
    }
}

fn copy_error(error: io::Error) -> VfsError {
    VfsError::Io {
        message: error.to_string(),
    }
}

/// Writes one file of whatever `archive` holds to `out`, refusing an entry over
/// `limits.max_uncompressed_entry_bytes`.
pub(crate) fn copy_remote(
    archive: &RemoteArchive,
    inner: &str,
    limits: ArchiveLimits,
    out: impl Write + Clone + 'static,
) -> Result<(), VfsError> {
    archive
        .pass
        .outcome(copy_entry(archive, inner, limits, out))
}

fn copy_entry(
    archive: &RemoteArchive,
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
    match detect(archive)? {
        RemoteFormat::Zip => {
            let mut zip = zip::ZipArchive::new(archive.input()?).map_err(crate::zip_error)?;
            let password = archive.password();
            let mut file = match password {
                Some(password) => zip.by_name_decrypt(inner, password.as_bytes()),
                None => zip.by_name(inner),
            }
            .map_err(|error| zip_entry_error(error, inner, password.is_some()))?;
            if file.size() > limit {
                return Err(too_large());
            }
            check_limits(file.size(), file.compressed_size(), limits)?;
            io::copy(&mut file, &mut out).map_err(copy_error)?;
        }
        RemoteFormat::SevenZip => {
            let password = seven_zip_password(archive);
            let mut input = archive.input()?;
            let header =
                sevenz_rust2::Archive::read(&mut input, &password).map_err(seven_zip_error)?;
            let index = header
                .files
                .iter()
                .position(|entry| entry.name == inner)
                .ok_or_else(not_found)?;
            if header.files[index].size > limit {
                return Err(too_large());
            }
            // Only the block holding the file is decoded; an empty file has none.
            if let Some(block) = header.stream_map.file_block_index[index] {
                // A solid block has to be decoded from its start.
                if header.stream_map.block_first_file_index[block] < index {
                    archive.pass.start();
                }
                let mut failed = None;
                sevenz_rust2::BlockDecoder::new(1, block, &header, &password, &mut input)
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
            let mut input = archive.input()?;
            let (start, size) = crate::containers::iso_span(&mut input, inner)?;
            if size > limit {
                return Err(too_large());
            }
            input.seek(SeekFrom::Start(start)).map_err(copy_error)?;
            io::copy(&mut input.take(size), &mut out).map_err(copy_error)?;
        }
        RemoteFormat::Tar(compression) => {
            archive.pass.start();
            let stream = decode_stream(archive.input()?, compression)?;
            crate::copy_tar_entry_from(
                stream,
                std::path::Path::new("remote archive"),
                inner,
                limits,
                &mut out,
            )?;
        }
        RemoteFormat::Rar => {
            let volumes = archive.open_rar()?;
            // Reaching a file of a solid archive means decoding everything before it.
            if volumes.iter().any(rars::Archive::is_solid) {
                archive.pass.start();
            }
            copy_rar_entry(&volumes, inner, limits, archive.password(), out)?;
        }
    }
    Ok(())
}

/// Where a file lies in the archive when its bytes are there as they are (a stored ZIP entry or
/// any ISO file of a single-file archive), so they can be fetched straight from the provider.
pub(crate) fn direct_span(
    archive: &RemoteArchive,
    name: &str,
) -> Result<Option<(u64, u64)>, VfsError> {
    if !matches!(archive.parts, RemoteParts::One(_)) {
        return Ok(None);
    }
    match detect(archive)? {
        RemoteFormat::Zip => {
            let mut zip = zip::ZipArchive::new(archive.input()?).map_err(crate::zip_error)?;
            // An encrypted entry cannot be opened without its password, and is not stored as is.
            let Ok(file) = zip.by_name(name) else {
                return Ok(None);
            };
            if file.compression() != zip::CompressionMethod::Stored || file.encrypted() {
                return Ok(None);
            }
            Ok(file.data_start().map(|start| (start, file.size())))
        }
        RemoteFormat::Iso => crate::containers::iso_span(&mut archive.input()?, name).map(Some),
        _ => Ok(None),
    }
}
