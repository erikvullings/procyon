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

/// The bytes of one part.
pub(crate) trait PartRead: Read + Seek + Send {}
impl<T: Read + Seek + Send> PartRead for T {}

/// One file of a set, wherever it is stored.
pub(crate) trait Part: Clone {
    fn size(&self) -> Result<u64, VfsError>;
    fn open(&self) -> std::io::Result<Box<dyn PartRead>>;
    /// The part's path, for messages.
    fn label(&self) -> String;
}

impl Part for PathBuf {
    fn size(&self) -> Result<u64, VfsError> {
        std::fs::metadata(self)
            .map(|metadata| metadata.len())
            .map_err(|error| io_error(error, self))
    }

    fn open(&self) -> std::io::Result<Box<dyn PartRead>> {
        Ok(Box::new(File::open(self)?))
    }

    fn label(&self) -> String {
        self.display().to_string()
    }
}

/// The folder holding the parts of a set: a local one, or one on a server.
pub(crate) trait Folder {
    type Part: Part;
    fn find(&self, name: &str) -> Option<Self::Part>;
    /// How the file `name` of this folder reads in a message.
    fn label(&self, name: &str) -> String;
}

struct LocalFolder<'a>(&'a Path);

impl Folder for LocalFolder<'_> {
    type Part = PathBuf;

    fn find(&self, name: &str) -> Option<PathBuf> {
        let path = self.0.join(name);
        path.is_file().then_some(path)
    }

    fn label(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }
}

/// All parts of one archive, in order.
#[derive(Clone, Debug)]
pub(crate) struct VolumeSet<P = PathBuf> {
    kind: VolumeKind,
    parts: Vec<P>,
}

/// What a path is relative to volume sets.
#[derive(Debug)]
pub(crate) enum Volumes<P = PathBuf> {
    /// An ordinary single-file archive (or not an archive at all).
    Single,
    /// The entry point of a complete set.
    Set(VolumeSet<P>),
    /// A later part: only `first` is enterable.
    Member { first: P },
}

impl<P: Part> VolumeSet<P> {
    pub(crate) fn kind(&self) -> VolumeKind {
        self.kind
    }

    pub(crate) fn parts(&self) -> &[P] {
        &self.parts
    }

    /// Opens the set as one seekable stream. Not meaningful for [`VolumeKind::Rar`].
    pub(crate) fn reader(&self) -> Result<VolumeReader<P>, VfsError> {
        match self.kind {
            VolumeKind::Bytes => {
                let segments = self
                    .parts
                    .iter()
                    .map(|part| {
                        Ok(Segment::Part {
                            part: part.clone(),
                            len: part.size()?,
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
fn missing(location: String) -> VfsError {
    VfsError::NotFound { location }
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

struct Scheme<'a, F> {
    folder: &'a F,
    stem: &'a str,
    upper: bool,
    naming: Naming,
}

impl<F: Folder> Scheme<'_, F> {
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

    fn find(&self, number: u32) -> Option<F::Part> {
        self.folder.find(&self.name_for(number))
    }

    fn missing(&self, name: &str) -> VfsError {
        missing(self.folder.label(name))
    }

    /// Resolves the part numbered `entered`: the set for the first part, [`Volumes::Member`] for
    /// the others and [`Volumes::Single`] when nothing else of the family exists.
    fn resolve(&self, entered: u32) -> Result<Volumes<F::Part>, VfsError> {
        let first = self.first();
        let mut parts = Vec::new();
        let mut next = first;
        while let Some(part) = self.find(next) {
            parts.push(part);
            next += 1;
        }
        let beyond_gap = (next + 1..next + 1 + GAP_PROBE).any(|later| self.find(later).is_some());
        if beyond_gap {
            return Err(self.missing(&self.name_for(next)));
        }
        if parts.is_empty() {
            return Ok(Volumes::Single);
        }
        match self.naming {
            Naming::SpannedZip => {
                let trailer = format!("{}.{}", self.stem, self.ext("zip"));
                let last = self
                    .folder
                    .find(&trailer)
                    .ok_or_else(|| self.missing(&trailer))?;
                parts.push(last);
            }
            Naming::RarPart { .. } | Naming::RarOld if parts.len() == 1 => {
                return Ok(Volumes::Single);
            }
            _ => {}
        }
        if entered > first {
            return Ok(Volumes::Member {
                first: parts.swap_remove(0),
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
    classify_in(&LocalFolder(dir), name)
}

/// What has to be looked at before [`classify_in`] is worth the cost of reading a folder.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum SetHint {
    /// The name cannot belong to a set.
    Never,
    /// The name only makes sense as a part of a set.
    Certain,
    /// A set only if this neighbour exists too.
    IfPresent(String),
}

/// How likely the file `name` is part of a set, judged from the name alone.
pub(crate) fn set_hint(name: &str) -> SetHint {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return SetHint::Never;
    };
    let lower = extension.to_ascii_lowercase();
    let numbered =
        |digits: &str| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    let same_case = |text: &str| {
        if extension.chars().any(|c| c.is_ascii_lowercase()) {
            text.to_owned()
        } else {
            text.to_ascii_uppercase()
        }
    };
    if lower.len() >= 3 && numbered(&lower) {
        return SetHint::Certain;
    }
    if lower
        .strip_prefix(['z', 'r'])
        .is_some_and(|digits| digits.len() >= 2 && numbered(digits))
    {
        return SetHint::Certain;
    }
    if lower == "zip" {
        return SetHint::IfPresent(format!("{stem}.{}", same_case("z01")));
    }
    if lower == "rar" {
        if let Some((_, part)) = stem.rsplit_once('.')
            && part
                .to_ascii_lowercase()
                .strip_prefix("part")
                .is_some_and(numbered)
        {
            return SetHint::Certain;
        }
        return SetHint::IfPresent(format!("{stem}.{}", same_case("r00")));
    }
    SetHint::Never
}

/// [`classify`] for the file `name` of any folder.
pub(crate) fn classify_in<F: Folder>(folder: &F, name: &str) -> Result<Volumes<F::Part>, VfsError> {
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
        folder,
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
enum Segment<P> {
    /// The first `len` bytes of a part.
    Part { part: P, len: u64 },
    /// Bytes held in memory (a rewritten ZIP central directory).
    Memory(Vec<u8>),
}

impl<P> Segment<P> {
    fn len(&self) -> u64 {
        match self {
            Self::Part { len, .. } => *len,
            Self::Memory(bytes) => bytes.len() as u64,
        }
    }
}

/// A seekable reader over the concatenation of several segments.
pub(crate) struct VolumeReader<P = PathBuf> {
    segments: Vec<(u64, Segment<P>)>,
    total: u64,
    position: u64,
    open: Option<(usize, Box<dyn PartRead>)>,
}

impl<P> VolumeReader<P> {
    /// Length of the whole stream.
    pub(crate) fn total(&self) -> u64 {
        self.total
    }

    fn new(segments: Vec<Segment<P>>) -> Self {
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

impl<P: Part> Read for VolumeReader<P> {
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
            Segment::Part { part, .. } => {
                if self.open.as_ref().is_none_or(|(open, _)| *open != index) {
                    self.open = Some((index, part.open()?));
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

impl<P> Seek for VolumeReader<P> {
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
fn spanned_zip_reader<P: Part>(parts: &[P]) -> Result<VolumeReader<P>, VfsError> {
    let last_part = parts.last().ok_or_else(|| unsupported_zip("no parts"))?;
    let sizes = parts
        .iter()
        .map(Part::size)
        .collect::<Result<Vec<_>, _>>()?;
    let read_error = |error: std::io::Error| VfsError::Io {
        message: format!("{}: {error}", last_part.label()),
    };
    let last_size = *sizes.last().unwrap_or(&0);
    let mut last = last_part.open().map_err(read_error)?;
    let tail_len = last_size.min(MAX_EOCD_SEARCH);
    let mut tail = vec![0_u8; usize::try_from(tail_len).unwrap_or(0)];
    last.seek(SeekFrom::Start(last_size - tail_len))
        .and_then(|_| last.read_exact(&mut tail))
        .map_err(read_error)?;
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
        let label = last_part.label();
        let stem = label
            .rsplit_once('.')
            .map_or(label.as_str(), |(stem, _)| stem);
        return Err(missing(format!("{stem}.z{:02}", found_disks + 1)));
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
        .map_err(read_error)?;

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

    let mut segments: Vec<Segment<P>> = parts[..found_disks]
        .iter()
        .zip(&sizes)
        .map(|(part, len)| Segment::Part {
            part: part.clone(),
            len: *len,
        })
        .collect();
    segments.push(Segment::Part {
        part: last_part.clone(),
        len: u64::from(directory_offset),
    });
    segments.push(Segment::Memory(directory));
    Ok(VolumeReader::new(segments))
}
