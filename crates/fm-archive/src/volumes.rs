//! Split and multi-volume archive sets (task 0448).
//!
//! One deep module owns everything about archives stored in several files: recognising a part
//! from its name ([`classify`]), collecting the whole set and naming a missing part, and exposing
//! the set as a single seekable byte stream ([`VolumeReader`]). The format code in `lib.rs` only
//! asks "is this path a set?" and then reads from the stream (ZIP, 7z) or hands the parts to the
//! RAR volume API.
//!
//! Supported naming schemes:
//! - byte splits `name.7z.001`, `name.zip.001`, `name.001`, ... (any format readable from a
//!   seekable stream: ZIP and 7z);
//! - spanned ZIP `name.z01`, `name.z02`, ..., `name.zip` (the last disk holds the central
//!   directory; it is rewritten in memory into a single-disk directory);
//! - multi-volume RAR `name.part1.rar` (zero padding allowed) or `name.rar` + `name.r00`, ...

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use fm_vfs::VfsError;

use crate::io_error;

/// How far past a gap the scan looks for later parts to prove a part is missing.
const GAP_PROBE: u32 = 16;
const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const EOCD_LEN: usize = 22;
const MAX_EOCD_SEARCH: u64 = 65_535 + EOCD_LEN as u64;

/// Which naming scheme (and therefore which reading strategy) a set follows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum VolumeKind {
    /// One archive cut into byte ranges; the concatenation is the archive.
    Bytes,
    /// A ZIP written across disks (`.z01` ... `.zip`).
    SpannedZip,
    /// Multi-volume RAR, read through the `rars` volume API.
    Rar,
}

/// All parts of one archive, in order.
#[derive(Clone, Debug)]
pub(crate) struct VolumeSet {
    kind: VolumeKind,
    parts: Vec<PathBuf>,
}

/// What a path is relative to volume sets.
#[derive(Debug)]
pub(crate) enum Volumes {
    /// An ordinary single-file archive (or not an archive at all).
    Single,
    /// The entry point of a complete set.
    Set(VolumeSet),
    /// A later part: only `first` is enterable.
    Member { first: PathBuf },
}

impl VolumeSet {
    pub(crate) fn kind(&self) -> VolumeKind {
        self.kind
    }

    pub(crate) fn parts(&self) -> &[PathBuf] {
        &self.parts
    }

    /// Opens the set as one seekable stream. Not meaningful for [`VolumeKind::Rar`].
    pub(crate) fn reader(&self) -> Result<VolumeReader, VfsError> {
        match self.kind {
            VolumeKind::Bytes => {
                let segments = self
                    .parts
                    .iter()
                    .map(|part| {
                        let len = std::fs::metadata(part)
                            .map_err(|error| io_error(error, part))?
                            .len();
                        Ok(Segment::File {
                            path: part.clone(),
                            len,
                        })
                    })
                    .collect::<Result<Vec<_>, VfsError>>()?;
                Ok(VolumeReader::new(segments))
            }
            VolumeKind::SpannedZip => spanned_zip_reader(&self.parts),
            VolumeKind::Rar => Err(VfsError::Io {
                message: "RAR volumes are read through the RAR volume API".into(),
            }),
        }
    }
}

/// The typed error for a part that should exist beside the others: not-found naming its path.
fn missing(dir: &Path, file: &str) -> VfsError {
    VfsError::NotFound {
        location: dir.join(file).display().to_string(),
    }
}

/// Naming scheme of a part family.
#[derive(Clone, Copy)]
enum Naming {
    /// `stem.001` (stem includes the inner extension, e.g. `a.7z`), numbered from 1.
    Bytes { width: usize },
    /// `stem.z01`, ..., closed by `stem.zip`.
    SpannedZip,
    /// `stem.part1.rar`, numbered from 1.
    RarPart { width: usize },
    /// `stem.rar`, `stem.r00`, ...: number 0 is the `.rar`.
    RarOld,
}

struct Scheme<'a> {
    dir: &'a Path,
    stem: &'a str,
    upper: bool,
    naming: Naming,
}

impl Scheme<'_> {
    fn ext(&self, text: &str) -> String {
        if self.upper {
            text.to_ascii_uppercase()
        } else {
            text.to_owned()
        }
    }

    fn first(&self) -> u32 {
        match self.naming {
            Naming::RarOld => 0,
            _ => 1,
        }
    }

    fn kind(&self) -> VolumeKind {
        match self.naming {
            Naming::Bytes { .. } => VolumeKind::Bytes,
            Naming::SpannedZip => VolumeKind::SpannedZip,
            Naming::RarPart { .. } | Naming::RarOld => VolumeKind::Rar,
        }
    }

    fn name_for(&self, number: u32) -> String {
        let stem = self.stem;
        match self.naming {
            Naming::Bytes { width } => format!("{stem}.{number:0width$}"),
            Naming::SpannedZip => format!("{stem}.{}", self.ext(&format!("z{number:02}"))),
            Naming::RarPart { width } => {
                format!("{stem}.part{number:0width$}.{}", self.ext("rar"))
            }
            Naming::RarOld if number == 0 => format!("{stem}.{}", self.ext("rar")),
            Naming::RarOld => format!("{stem}.{}", self.ext(&format!("r{:02}", number - 1))),
        }
    }

    fn exists(&self, number: u32) -> bool {
        self.dir.join(self.name_for(number)).is_file()
    }

    /// Resolves the part numbered `entered`: the set for the first part, [`Volumes::Member`] for
    /// the others and [`Volumes::Single`] when nothing else of the family exists.
    fn resolve(&self, entered: u32) -> Result<Volumes, VfsError> {
        let first = self.first();
        let mut parts = Vec::new();
        let mut next = first;
        while self.exists(next) {
            parts.push(self.dir.join(self.name_for(next)));
            next += 1;
        }
        let beyond_gap = (next + 1..next + 1 + GAP_PROBE).any(|later| self.exists(later));
        if beyond_gap {
            return Err(missing(self.dir, &self.name_for(next)));
        }
        if parts.is_empty() {
            return Ok(Volumes::Single);
        }
        match self.naming {
            Naming::SpannedZip => {
                let trailer = format!("{}.{}", self.stem, self.ext("zip"));
                let path = self.dir.join(&trailer);
                if !path.is_file() {
                    return Err(missing(self.dir, &trailer));
                }
                parts.push(path);
            }
            Naming::RarPart { .. } | Naming::RarOld if parts.len() == 1 => {
                return Ok(Volumes::Single);
            }
            _ => {}
        }
        if entered > first {
            return Ok(Volumes::Member {
                first: self.dir.join(self.name_for(first)),
            });
        }
        Ok(Volumes::Set(VolumeSet {
            kind: self.kind(),
            parts,
        }))
    }
}

/// Classifies `path` by name, probing its siblings for the rest of a set.
///
/// A set with a missing part reports [`VfsError::NotFound`] naming that part's path.
pub(crate) fn classify(path: &Path) -> Result<Volumes, VfsError> {
    let (Some(dir), Some(name)) = (
        path.parent(),
        path.file_name().and_then(std::ffi::OsStr::to_str),
    ) else {
        return Ok(Volumes::Single);
    };
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return Ok(Volumes::Single);
    };
    let upper = !extension
        .chars()
        .any(|character| character.is_ascii_lowercase());
    let extension = extension.to_ascii_lowercase();
    let numbered =
        |digits: &str| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    let parse = |digits: &str| digits.parse::<u32>().unwrap_or(u32::MAX);
    let scheme = |stem, naming| Scheme {
        dir,
        stem,
        upper,
        naming,
    };

    // name.7z.001
    if extension.len() >= 3 && numbered(&extension) {
        let naming = Naming::Bytes {
            width: extension.len(),
        };
        return scheme(stem, naming).resolve(parse(&extension));
    }
    // name.z01 ... name.zip
    if let Some(digits) = extension.strip_prefix('z')
        && digits.len() >= 2
        && numbered(digits)
    {
        return scheme(stem, Naming::SpannedZip).resolve(parse(digits));
    }
    if extension == "zip" {
        return scheme(stem, Naming::SpannedZip).resolve(1);
    }
    if extension == "rar" {
        // name.part1.rar
        if let Some((base, digits)) = stem.rsplit_once('.')
            && let Some(digits) = digits.to_ascii_lowercase().strip_prefix("part")
            && numbered(digits)
        {
            let naming = Naming::RarPart {
                width: digits.len(),
            };
            return scheme(base, naming).resolve(parse(digits));
        }
        // name.rar + name.r00
        return scheme(stem, Naming::RarOld).resolve(0);
    }
    // name.r00 (volume 2 of an old-style set)
    if let Some(digits) = extension.strip_prefix('r')
        && digits.len() == 2
        && numbered(digits)
    {
        return scheme(stem, Naming::RarOld).resolve(parse(digits) + 1);
    }
    Ok(Volumes::Single)
}

/// One byte range of the concatenated stream.
enum Segment {
    /// The first `len` bytes of a file.
    File { path: PathBuf, len: u64 },
    /// Bytes held in memory (a rewritten ZIP central directory).
    Memory(Vec<u8>),
}

impl Segment {
    fn len(&self) -> u64 {
        match self {
            Self::File { len, .. } => *len,
            Self::Memory(bytes) => bytes.len() as u64,
        }
    }
}

/// A seekable reader over the concatenation of several segments.
pub(crate) struct VolumeReader {
    segments: Vec<(u64, Segment)>,
    total: u64,
    position: u64,
    open: Option<(usize, File)>,
}

impl VolumeReader {
    fn new(segments: Vec<Segment>) -> Self {
        let mut total = 0;
        let segments = segments
            .into_iter()
            .map(|segment| {
                let start = total;
                total += segment.len();
                (start, segment)
            })
            .collect();
        Self {
            segments,
            total,
            position: 0,
            open: None,
        }
    }
}

impl Read for VolumeReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if buffer.is_empty() || self.position >= self.total {
            return Ok(0);
        }
        let index = self
            .segments
            .partition_point(|(start, _)| *start <= self.position)
            .saturating_sub(1);
        let (start, segment) = &self.segments[index];
        let offset = self.position - start;
        let available = usize::try_from(segment.len() - offset).unwrap_or(usize::MAX);
        let wanted = buffer.len().min(available);
        let count = match segment {
            Segment::Memory(bytes) => {
                let from = usize::try_from(offset).unwrap_or(usize::MAX);
                buffer[..wanted].copy_from_slice(&bytes[from..from + wanted]);
                wanted
            }
            Segment::File { path, .. } => {
                if self.open.as_ref().is_none_or(|(open, _)| *open != index) {
                    self.open = Some((index, File::open(path)?));
                }
                let Some((_, file)) = self.open.as_mut() else {
                    return Ok(0);
                };
                file.seek(SeekFrom::Start(offset))?;
                file.read(&mut buffer[..wanted])?
            }
        };
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for VolumeReader {
    fn seek(&mut self, target: SeekFrom) -> std::io::Result<u64> {
        let next = match target {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::End(delta) => self.total.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        }
        .ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "seek before the start")
        })?;
        self.position = next;
        Ok(next)
    }
}

fn unsupported_zip(message: &str) -> VfsError {
    VfsError::Io {
        message: format!("unsupported spanned ZIP: {message}"),
    }
}

fn le16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Builds a single-disk view of a spanned ZIP: every disk but the last verbatim, the last disk up
/// to its central directory, then a central directory whose offsets are absolute in the
/// concatenation. The `zip` crate then reads it like any ordinary archive.
fn spanned_zip_reader(parts: &[PathBuf]) -> Result<VolumeReader, VfsError> {
    let last_path = parts.last().ok_or_else(|| unsupported_zip("no parts"))?;
    let sizes = parts
        .iter()
        .map(|part| {
            std::fs::metadata(part)
                .map(|metadata| metadata.len())
                .map_err(|error| io_error(error, part))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let last_size = *sizes.last().unwrap_or(&0);
    let mut last = File::open(last_path).map_err(|error| io_error(error, last_path))?;
    let tail_len = last_size.min(MAX_EOCD_SEARCH);
    let mut tail = vec![0_u8; usize::try_from(tail_len).unwrap_or(0)];
    last.seek(SeekFrom::Start(last_size - tail_len))
        .and_then(|_| last.read_exact(&mut tail))
        .map_err(|error| io_error(error, last_path))?;
    let eocd = (0..=tail.len().saturating_sub(EOCD_LEN))
        .rev()
        .find(|&at| tail.len() >= at + EOCD_LEN && le32(&tail, at) == EOCD_SIGNATURE)
        .ok_or_else(|| unsupported_zip("no end of central directory"))?;
    let disk_number = usize::from(le16(&tail, eocd + 4));
    let directory_disk = usize::from(le16(&tail, eocd + 6));
    let entries = le16(&tail, eocd + 10);
    let directory_size = le32(&tail, eocd + 12);
    let directory_offset = le32(&tail, eocd + 16);
    if disk_number == 0xFFFF
        || entries == 0xFFFF
        || directory_size == u32::MAX
        || directory_offset == u32::MAX
    {
        return Err(unsupported_zip("ZIP64 sets are not supported"));
    }
    if directory_disk != disk_number {
        return Err(unsupported_zip("the central directory spans disks"));
    }
    let found_disks = parts.len() - 1;
    if found_disks < disk_number {
        let stem = last_path
            .file_stem()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or_default();
        let dir = last_path.parent().unwrap_or(Path::new(""));
        return Err(missing(dir, &format!("{stem}.z{:02}", found_disks + 1)));
    }
    if found_disks > disk_number {
        return Err(unsupported_zip("more parts than the archive declares"));
    }
    let directory_end = u64::from(directory_offset) + u64::from(directory_size);
    if directory_end > last_size {
        return Err(unsupported_zip(
            "central directory is outside the last part",
        ));
    }
    let mut directory = vec![0_u8; directory_size as usize];
    last.seek(SeekFrom::Start(u64::from(directory_offset)))
        .and_then(|_| last.read_exact(&mut directory))
        .map_err(|error| io_error(error, last_path))?;

    let mut starts = Vec::with_capacity(sizes.len());
    let mut sum = 0_u64;
    for size in &sizes {
        starts.push(sum);
        sum += size;
    }
    let mut at = 0;
    while at < directory.len() {
        if directory.len() < at + 46 || le32(&directory, at) != CENTRAL_SIGNATURE {
            return Err(unsupported_zip("malformed central directory"));
        }
        let disk = usize::from(le16(&directory, at + 34));
        let local = u64::from(le32(&directory, at + 42));
        let base = starts
            .get(disk)
            .ok_or_else(|| unsupported_zip("entry on an unknown disk"))?;
        let absolute = u32::try_from(base + local)
            .map_err(|_| unsupported_zip("offsets beyond 4 GiB need ZIP64"))?;
        directory[at + 34..at + 36].copy_from_slice(&0_u16.to_le_bytes());
        directory[at + 42..at + 46].copy_from_slice(&absolute.to_le_bytes());
        let name = usize::from(le16(&directory, at + 28));
        let extra = usize::from(le16(&directory, at + 30));
        let comment = usize::from(le16(&directory, at + 32));
        at += 46 + name + extra + comment;
    }
    let new_directory_offset = u32::try_from(starts[found_disks] + u64::from(directory_offset))
        .map_err(|_| unsupported_zip("offsets beyond 4 GiB need ZIP64"))?;
    let mut end = Vec::with_capacity(EOCD_LEN);
    end.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
    end.extend_from_slice(&0_u16.to_le_bytes());
    end.extend_from_slice(&0_u16.to_le_bytes());
    end.extend_from_slice(&entries.to_le_bytes());
    end.extend_from_slice(&entries.to_le_bytes());
    end.extend_from_slice(&directory_size.to_le_bytes());
    end.extend_from_slice(&new_directory_offset.to_le_bytes());
    end.extend_from_slice(&0_u16.to_le_bytes());
    directory.extend_from_slice(&end);

    let mut segments: Vec<Segment> = parts[..found_disks]
        .iter()
        .zip(&sizes)
        .map(|(path, len)| Segment::File {
            path: path.clone(),
            len: *len,
        })
        .collect();
    segments.push(Segment::File {
        path: last_path.clone(),
        len: u64::from(directory_offset),
    });
    segments.push(Segment::Memory(directory));
    Ok(VolumeReader::new(segments))
}
