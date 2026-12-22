//! Archive creation with options (task 0498): ZIP (Store/Deflate, AES-256), 7z (LZMA2, AES-256
//! with optional header encryption), tar (plain, gzip, xz, zstd) and split volumes.
//!
//! Everything is built under a temporary name beside the destination and published by rename once
//! complete, so a cancelled or failed run leaves nothing behind.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use fm_vfs::VfsError;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{
    ArchiveProgress, ProgressReader, TemporaryFileGuard, io_error, or_cancelled, seven_zip_error,
    zip_error,
};

/// Smallest volume size accepted for splitting (1 MiB).
pub const MIN_SPLIT_BYTES: u64 = 1024 * 1024;

/// Extensions that are already compressed: storing them saves time and gains nothing.
const ALREADY_COMPRESSED: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "heic", "mp4", "m4v", "mov", "mkv", "avi", "webm", "mp3",
    "aac", "m4a", "ogg", "flac", "opus", "zip", "7z", "rar", "gz", "bz2", "xz", "zst", "docx",
    "xlsx", "pptx", "odt", "ods", "odp", "epub", "jar", "apk", "dmg", "pdf",
];

/// How a tar stream is compressed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TarCodec {
    /// No compression (`.tar`).
    None,
    /// gzip (`.tar.gz`).
    Gzip,
    /// xz (`.tar.xz`).
    Xz,
    /// Zstandard (`.tar.zst`); the encoder has one speed setting.
    Zstd,
}

/// The kind of archive to create.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveKind {
    /// ZIP.
    Zip,
    /// 7z.
    SevenZip,
    /// A tar, plain or compressed.
    Tar(TarCodec),
}

/// Everything that shapes a new archive.
#[derive(Clone)]
pub struct ArchiveCreateOptions {
    /// Format.
    pub kind: ArchiveKind,
    /// Compression level 0 through 9; `None` means 6. Zstandard ignores it.
    pub level: Option<i64>,
    /// Store files whose type is already compressed (JPEG, MP4, ZIP, …) instead of compressing
    /// them again. Applies to ZIP.
    pub store_compressed: bool,
    /// Encrypts with AES-256 (ZIP and 7z). ZipCrypto is never used.
    pub password: Option<Zeroizing<String>>,
    /// Also encrypts the file names (7z only; needs a password).
    pub encrypt_names: bool,
    /// Splits the finished archive into volumes of this many bytes (`name.ext.001`, `.002`, …).
    pub split_bytes: Option<u64>,
}

impl std::fmt::Debug for ArchiveCreateOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArchiveCreateOptions")
            .field("kind", &self.kind)
            .field("level", &self.level)
            .field("store_compressed", &self.store_compressed)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("encrypt_names", &self.encrypt_names)
            .field("split_bytes", &self.split_bytes)
            .finish()
    }
}

impl ArchiveCreateOptions {
    /// Plain options for `kind`: default level, no password, no split.
    #[must_use]
    pub fn new(kind: ArchiveKind) -> Self {
        Self {
            kind,
            level: None,
            store_compressed: false,
            password: None,
            encrypt_names: false,
            split_bytes: None,
        }
    }

    fn validate(&self) -> Result<u32, VfsError> {
        let reject = |message: &str| {
            Err(VfsError::Io {
                message: message.to_owned(),
            })
        };
        let level = self.level.unwrap_or(6);
        if !(0..=9).contains(&level) {
            return reject("archive compression level must be between 0 and 9");
        }
        if self
            .password
            .as_ref()
            .is_some_and(|password| password.is_empty())
        {
            return reject("the archive password is empty");
        }
        if self.password.is_some() && matches!(self.kind, ArchiveKind::Tar(_)) {
            return reject("tar archives cannot be encrypted; use ZIP or 7z");
        }
        if self.encrypt_names && (self.kind != ArchiveKind::SevenZip || self.password.is_none()) {
            return reject("file names can only be encrypted in a password-protected 7z");
        }
        if self
            .split_bytes
            .is_some_and(|bytes| bytes < MIN_SPLIT_BYTES)
        {
            return reject("volumes must be at least 1 MiB");
        }
        Ok(u32::try_from(level).unwrap_or(6))
    }
}

/// One file or folder to put in the archive.
struct SourceEntry {
    path: PathBuf,
    name: String,
    metadata: std::fs::Metadata,
}

fn walk(
    source: &Path,
    name: &Path,
    cancellation: &CancellationToken,
    visit: &mut dyn FnMut(SourceEntry) -> Result<(), VfsError>,
) -> Result<(), VfsError> {
    if cancellation.is_cancelled() {
        return Err(VfsError::Cancelled);
    }
    let metadata = std::fs::symlink_metadata(source).map_err(|error| io_error(error, source))?;
    if metadata.file_type().is_symlink() {
        return Err(VfsError::Io {
            message: format!("refusing to archive symbolic link {}", source.display()),
        });
    }
    let is_dir = metadata.is_dir();
    if !(is_dir || metadata.is_file()) {
        return Ok(());
    }
    visit(SourceEntry {
        path: source.to_path_buf(),
        name: name.to_string_lossy().replace('\\', "/"),
        metadata,
    })?;
    if is_dir {
        let mut children = std::fs::read_dir(source)
            .map_err(|error| io_error(error, source))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| io_error(error, source))?;
        children.sort_by_key(std::fs::DirEntry::file_name);
        for child in children {
            walk(
                &child.path(),
                &name.join(child.file_name()),
                cancellation,
                visit,
            )?;
        }
    }
    Ok(())
}

fn walk_sources(
    sources: &[PathBuf],
    cancellation: &CancellationToken,
    visit: &mut dyn FnMut(SourceEntry) -> Result<(), VfsError>,
) -> Result<(), VfsError> {
    for source in sources {
        let name = source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| VfsError::InvalidLocation {
                location: source.display().to_string(),
            })?;
        walk(source, Path::new(name), cancellation, visit)?;
    }
    Ok(())
}

fn is_already_compressed(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ALREADY_COMPRESSED
                .iter()
                .any(|known| known.eq_ignore_ascii_case(extension))
        })
}

fn temporary_beside(destination: &Path) -> Result<PathBuf, VfsError> {
    let parent = destination
        .parent()
        .ok_or_else(|| VfsError::InvalidLocation {
            location: destination.display().to_string(),
        })?;
    Ok(parent.join(format!(".fm-archive-create-{}.tmp", Uuid::new_v4())))
}

/// The file name of volume `number` (1-based) of `destination`.
#[must_use]
pub fn volume_path(destination: &Path, number: u32) -> PathBuf {
    let mut name = destination.as_os_str().to_owned();
    name.push(format!(".{number:03}"));
    PathBuf::from(name)
}

/// Creates the archive `destination` from local `sources`.
pub fn create_archive(
    destination: &Path,
    sources: &[PathBuf],
    options: &ArchiveCreateOptions,
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    let result = create_inner(destination, sources, options, progress, cancellation);
    or_cancelled(result, cancellation)
}

fn create_inner(
    destination: &Path,
    sources: &[PathBuf],
    options: &ArchiveCreateOptions,
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    let level = options.validate()?;
    let first_target = if options.split_bytes.is_some() {
        volume_path(destination, 1)
    } else {
        destination.to_path_buf()
    };
    if first_target.exists() || destination.exists() {
        return Err(VfsError::AlreadyExists {
            location: destination.display().to_string(),
        });
    }
    let temporary = temporary_beside(destination)?;
    let mut guard = TemporaryFileGuard::new(temporary.clone());
    match options.kind {
        ArchiveKind::Zip => write_zip(&temporary, sources, options, level, progress, cancellation)?,
        ArchiveKind::SevenZip => {
            write_7z(&temporary, sources, options, level, progress, cancellation)?;
        }
        ArchiveKind::Tar(codec) => {
            write_tar(&temporary, sources, codec, level, progress, cancellation)?;
        }
    }
    if cancellation.is_cancelled() {
        return Err(VfsError::Cancelled);
    }
    match options.split_bytes {
        None => {
            std::fs::rename(&temporary, destination)
                .map_err(|error| io_error(error, destination))?;
            guard.disarm();
        }
        Some(bytes) => publish_volumes(&temporary, destination, bytes, cancellation)?,
    }
    Ok(())
}

fn write_zip(
    temporary: &Path,
    sources: &[PathBuf],
    options: &ArchiveCreateOptions,
    level: u32,
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    let file = File::create(temporary).map_err(|error| io_error(error, temporary))?;
    let mut writer = zip::ZipWriter::new(file);
    let base = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(i64::from(level)));
    walk_sources(sources, cancellation, &mut |entry| {
        if entry.metadata.is_dir() {
            writer
                .add_directory(format!("{}/", entry.name), base)
                .map_err(zip_error)?;
            return Ok(());
        }
        let mut file_options =
            if level == 0 || (options.store_compressed && is_already_compressed(&entry.name)) {
                base.compression_method(zip::CompressionMethod::Stored)
                    .compression_level(None)
            } else {
                base
            };
        if let Some(password) = &options.password {
            file_options = file_options.with_aes_encryption(zip::AesMode::Aes256, password);
        }
        writer
            .start_file(entry.name.clone(), file_options)
            .map_err(zip_error)?;
        let input = File::open(&entry.path).map_err(|error| io_error(error, &entry.path))?;
        let mut reader = ProgressReader::new(input, progress, cancellation);
        io::copy(&mut reader, &mut writer).map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?;
        progress.report_files(1);
        Ok(())
    })?;
    let file = writer.finish().map_err(zip_error)?;
    file.sync_all().map_err(|error| io_error(error, temporary))
}

fn write_7z(
    temporary: &Path,
    sources: &[PathBuf],
    options: &ArchiveCreateOptions,
    level: u32,
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
    let mut writer = sevenz_rust2::ArchiveWriter::create(temporary).map_err(seven_zip_error)?;
    let mut methods = Vec::new();
    if let Some(password) = &options.password {
        methods
            .push(AesEncoderOptions::new(sevenz_rust2::Password::from(password.as_str())).into());
    }
    methods.push(Lzma2Options::from_level(level).into());
    writer.set_content_methods(methods);
    writer.set_encrypt_header(options.encrypt_names);
    walk_sources(sources, cancellation, &mut |entry| {
        if entry.metadata.is_dir() {
            writer
                .push_archive_entry(
                    sevenz_rust2::ArchiveEntry::new_directory(&entry.name),
                    None::<&[u8]>,
                )
                .map_err(seven_zip_error)?;
        } else {
            let input = File::open(&entry.path).map_err(|error| io_error(error, &entry.path))?;
            let reader = ProgressReader::new(input, progress, cancellation);
            writer
                .push_archive_entry(
                    sevenz_rust2::ArchiveEntry::new_file(&entry.name),
                    Some(reader),
                )
                .map_err(seven_zip_error)?;
            progress.report_files(1);
        }
        Ok(())
    })?;
    if cancellation.is_cancelled() {
        return Err(VfsError::Cancelled);
    }
    let file = writer.finish().map_err(|error| VfsError::Io {
        message: error.to_string(),
    })?;
    file.sync_all().map_err(|error| io_error(error, temporary))
}

fn write_tar(
    temporary: &Path,
    sources: &[PathBuf],
    codec: TarCodec,
    level: u32,
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    let finish = |error: io::Error| io_error(error, temporary);
    match codec {
        TarCodec::None => {
            let file = File::create(temporary).map_err(finish)?;
            build_tar(file, sources, progress, cancellation)?
                .sync_all()
                .map_err(finish)
        }
        TarCodec::Gzip => {
            let file = File::create(temporary).map_err(finish)?;
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::new(level));
            build_tar(encoder, sources, progress, cancellation)?
                .finish()
                .map_err(finish)?
                .sync_all()
                .map_err(finish)
        }
        TarCodec::Xz => {
            let file = File::create(temporary).map_err(finish)?;
            let encoder = xz2::write::XzEncoder::new(file, level);
            build_tar(encoder, sources, progress, cancellation)?
                .finish()
                .map_err(finish)?
                .sync_all()
                .map_err(finish)
        }
        TarCodec::Zstd => {
            // Zstandard's encoder reads a finished stream, so the tar is built plain beside the
            // result and compressed from there.
            let plain = temporary.with_extension("tar.tmp");
            let _plain_guard = TemporaryFileGuard::new(plain.clone());
            let file = File::create(&plain).map_err(|error| io_error(error, &plain))?;
            build_tar(file, sources, progress, cancellation)?
                .sync_all()
                .map_err(|error| io_error(error, &plain))?;
            let input = File::open(&plain).map_err(|error| io_error(error, &plain))?;
            let output = File::create(temporary).map_err(finish)?;
            let mut buffered = io::BufWriter::new(output);
            ruzstd::encoding::compress(
                input,
                &mut buffered,
                ruzstd::encoding::CompressionLevel::Fastest,
            );
            buffered
                .into_inner()
                .map_err(|error| finish(error.into_error()))?
                .sync_all()
                .map_err(finish)
        }
    }
}

/// Writes the tar of `sources` into `sink` and hands the sink back for the caller to finish.
fn build_tar<W: Write>(
    sink: W,
    sources: &[PathBuf],
    progress: &dyn ArchiveProgress,
    cancellation: &CancellationToken,
) -> Result<W, VfsError> {
    let io_failure = |error: io::Error| VfsError::Io {
        message: error.to_string(),
    };
    let mut builder = tar::Builder::new(sink);
    walk_sources(sources, cancellation, &mut |entry| {
        let mut header = tar::Header::new_gnu();
        header.set_metadata(&entry.metadata);
        if entry.metadata.is_dir() {
            builder
                .append_data(&mut header, format!("{}/", entry.name), io::empty())
                .map_err(io_failure)?;
        } else {
            let input = File::open(&entry.path).map_err(|error| io_error(error, &entry.path))?;
            let reader = ProgressReader::new(input, progress, cancellation);
            builder
                .append_data(&mut header, &entry.name, reader)
                .map_err(io_failure)?;
            progress.report_files(1);
        }
        Ok(())
    })?;
    builder.into_inner().map_err(io_failure)
}

/// Cuts the finished archive into volumes and publishes them under `destination.001`, `.002`, …
fn publish_volumes(
    temporary: &Path,
    destination: &Path,
    volume_bytes: u64,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    let mut input = File::open(temporary).map_err(|error| io_error(error, temporary))?;
    let mut staged: Vec<TemporaryFileGuard> = Vec::new();
    let mut parts: Vec<PathBuf> = Vec::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        let part = temporary.with_extension(format!("part{}", parts.len() + 1));
        let mut guard = TemporaryFileGuard::new(part.clone());
        let mut output = File::create(&part).map_err(|error| io_error(error, &part))?;
        let mut written = 0_u64;
        while written < volume_bytes {
            let want = usize::try_from((volume_bytes - written).min(buffer.len() as u64))
                .unwrap_or(buffer.len());
            let read = input
                .read(&mut buffer[..want])
                .map_err(|error| io_error(error, temporary))?;
            if read == 0 {
                break;
            }
            output
                .write_all(&buffer[..read])
                .map_err(|error| io_error(error, &part))?;
            written += read as u64;
        }
        output.sync_all().map_err(|error| io_error(error, &part))?;
        if written == 0 {
            // An exact multiple of the volume size: no empty trailing volume.
            drop(output);
            let _ = std::fs::remove_file(&part);
            guard.disarm();
            break;
        }
        parts.push(part);
        staged.push(guard);
        if written < volume_bytes {
            break;
        }
    }
    for index in 0..parts.len() {
        let target = volume_path(destination, u32::try_from(index + 1).unwrap_or(u32::MAX));
        if target.exists() {
            return Err(VfsError::AlreadyExists {
                location: target.display().to_string(),
            });
        }
    }
    for (index, (part, guard)) in parts.iter().zip(staged.iter_mut()).enumerate() {
        let target = volume_path(destination, u32::try_from(index + 1).unwrap_or(u32::MAX));
        std::fs::rename(part, &target).map_err(|error| io_error(error, &target))?;
        guard.disarm();
    }
    let _ = std::fs::remove_file(temporary);
    Ok(())
}
