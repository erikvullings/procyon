//! Read-only container formats beyond ZIP/7z/RAR/tar (task 0497): Unix `ar` (`.deb`, `.a`), cpio
//! `newc` (`.cpio`), RPM packages (their cpio payload), Windows cabinets and ISO 9660 images
//! (Joliet and Rock Ridge names) and e-mail files (their attachments, task 0520).
//!
//! Every format is reduced to the same two operations: [`scan`] lists every file and directory
//! with a safe stored path, [`read`] returns one file's bytes under the caller's size limit.
//! Nothing is written, and nothing is extracted to a path the container names.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use chrono::{DateTime, Utc};
use fm_vfs::VfsError;

use super::{TarCompression, decode_stream, io_error, mail, safe_stored_path, unix_seconds_to_utc};

const AR_MAGIC: &[u8] = b"!<arch>\n";
const CPIO_NEWC_MAGIC: &[u8] = b"070701";
const CPIO_CRC_MAGIC: &[u8] = b"070702";
const RPM_MAGIC: &[u8] = b"\xed\xab\xee\xdb";
const CAB_MAGIC: &[u8] = b"MSCF";
const ISO_SECTOR: u64 = 2048;
/// Most entries one container may list.
const MAX_ENTRIES: usize = 1_000_000;
/// Deepest directory nesting walked in an ISO image.
const MAX_ISO_DEPTH: usize = 64;

/// Which container a file is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ContainerKind {
    Ar,
    Cpio,
    Rpm,
    Cab,
    Iso,
    /// A macOS disk image, attached read-only for the duration of one operation.
    Dmg,
    /// An e-mail file (`.eml`, `.msg`): its attachments are the entries.
    Mail,
}

/// One listed entry: a safe stored path and what is known about it.
pub(crate) type Listed = (String, bool, u64, Option<DateTime<Utc>>);

/// The container `head` (the first bytes of `path`) announces, if any.
pub(crate) fn detect(path: &Path, head: &[u8]) -> Option<ContainerKind> {
    if head.starts_with(AR_MAGIC) {
        Some(ContainerKind::Ar)
    } else if head.starts_with(CPIO_NEWC_MAGIC) || head.starts_with(CPIO_CRC_MAGIC) {
        Some(ContainerKind::Cpio)
    } else if head.starts_with(RPM_MAGIC) {
        Some(ContainerKind::Rpm)
    } else if head.starts_with(CAB_MAGIC) {
        Some(ContainerKind::Cab)
    } else if cfg!(target_os = "macos")
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("dmg"))
    {
        Some(ContainerKind::Dmg)
    } else if is_mail(path, head) {
        Some(ContainerKind::Mail)
    } else if is_iso(path) {
        Some(ContainerKind::Iso)
    } else {
        None
    }
}

/// The label shown for a container in archive summaries.
pub(crate) fn label(kind: ContainerKind) -> &'static str {
    match kind {
        ContainerKind::Ar => "ar",
        ContainerKind::Cpio => "cpio",
        ContainerKind::Rpm => "rpm",
        ContainerKind::Cab => "cab",
        ContainerKind::Iso => "iso",
        ContainerKind::Dmg => "dmg",
        ContainerKind::Mail => "mail",
    }
}

/// Lists every entry of the container at `path`.
pub(crate) fn scan(path: &Path, kind: ContainerKind) -> Result<Vec<Listed>, VfsError> {
    let mut listed = Vec::new();
    match kind {
        ContainerKind::Ar | ContainerKind::Cpio | ContainerKind::Rpm => {
            stream_members(path, kind, &mut |member, _| {
                if listed.len() >= MAX_ENTRIES {
                    return Err(entry_limit());
                }
                listed.push((member.name, member.is_dir, member.size, member.modified));
                Ok(Visit::Next)
            })?;
        }
        ContainerKind::Cab => {
            let cabinet = open_cab(path)?;
            for folder in cabinet.folder_entries() {
                for file in folder.file_entries() {
                    if listed.len() >= MAX_ENTRIES {
                        return Err(entry_limit());
                    }
                    let name = safe_stored_path(file.name(), false)?;
                    listed.push((name, false, u64::from(file.uncompressed_size()), None));
                }
            }
        }
        ContainerKind::Iso => {
            for entry in iso_entries(path)? {
                listed.push((entry.name, entry.is_dir, entry.size, entry.modified));
            }
        }
        ContainerKind::Dmg => {
            with_mounted_image(path, |mount| walk_mounted(mount, mount, &mut listed, 0))?
        }
        ContainerKind::Mail => {
            let message = read_mail_file(path)?;
            let modified = message.date;
            for attachment in &message.attachments {
                let size = attachment.data.len() as u64;
                listed.push((attachment.name.clone(), false, size, modified));
            }
        }
    }
    Ok(listed)
}

/// Reads the file `inner` (a stored path) of the container at `path`, refusing more than
/// `max_bytes`.
pub(crate) fn read(
    path: &Path,
    kind: ContainerKind,
    inner: &str,
    max_bytes: u64,
) -> Result<Vec<u8>, VfsError> {
    let not_found = || VfsError::NotFound {
        location: inner.to_owned(),
    };
    match kind {
        ContainerKind::Mail => {
            let message = read_mail_file(path)?;
            let attachment = message
                .attachments
                .iter()
                .find(|attachment| attachment.name == inner)
                .ok_or_else(not_found)?;
            if attachment.data.len() as u64 > max_bytes {
                return Err(VfsError::ArchiveResourceLimit {
                    kind: "uncompressedEntryBytes",
                });
            }
            Ok(attachment.data.clone())
        }
        ContainerKind::Ar | ContainerKind::Cpio | ContainerKind::Rpm => {
            let mut found = None;
            stream_members(path, kind, &mut |member, data| {
                if member.name != inner {
                    return Ok(Visit::Next);
                }
                if member.is_dir {
                    return Err(VfsError::IsADirectory {
                        location: inner.to_owned(),
                    });
                }
                found = Some(read_limited(data, member.size, max_bytes, path)?);
                Ok(Visit::Stop)
            })?;
            found.ok_or_else(not_found)
        }
        ContainerKind::Cab => {
            let mut cabinet = open_cab(path)?;
            let mut original = None;
            for folder in cabinet.folder_entries() {
                for file in folder.file_entries() {
                    if safe_stored_path(file.name(), false)? == inner {
                        original =
                            Some((file.name().to_owned(), u64::from(file.uncompressed_size())));
                    }
                }
            }
            let (name, size) = original.ok_or_else(not_found)?;
            let mut reader = cabinet
                .read_file(&name)
                .map_err(|error| io_error(error, path))?;
            read_limited(&mut reader, size, max_bytes, path)
        }
        ContainerKind::Dmg => with_mounted_image(path, |mount| {
            let mut target = mount.to_path_buf();
            for part in inner.split('/') {
                if part.is_empty() || part == ".." || part == "." {
                    return Err(VfsError::UnsafeArchiveEntry);
                }
                target.push(part);
            }
            let metadata =
                std::fs::symlink_metadata(&target).map_err(|error| io_error(error, path))?;
            if metadata.file_type().is_symlink() {
                return Err(VfsError::UnsafeArchiveEntry);
            }
            if metadata.is_dir() {
                return Err(VfsError::IsADirectory {
                    location: inner.to_owned(),
                });
            }
            let mut file = File::open(&target).map_err(|error| io_error(error, path))?;
            read_limited(&mut file, metadata.len(), max_bytes, path)
        }),
        ContainerKind::Iso => {
            let entry = iso_entries(path)?
                .into_iter()
                .find(|entry| entry.name == inner)
                .ok_or_else(not_found)?;
            if entry.is_dir {
                return Err(VfsError::IsADirectory {
                    location: inner.to_owned(),
                });
            }
            let mut file = File::open(path).map_err(|error| io_error(error, path))?;
            file.seek(SeekFrom::Start(entry.lba * ISO_SECTOR))
                .map_err(|error| io_error(error, path))?;
            read_limited(&mut file, entry.size, max_bytes, path)
        }
    }
}

/// An `.eml` is told by its name alone (it has no signature); an `.msg` also by the compound
/// file signature, which Office documents share.
fn is_mail(path: &Path, head: &[u8]) -> bool {
    path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("eml")
            || (extension.eq_ignore_ascii_case("msg") && head.starts_with(mail::MSG_MAGIC))
    })
}

/// The last message parsed, with its file's path, modification time and size: copying out a
/// message's attachments reads them one by one. One message of at most `MAX_MAIL_BYTES` is kept.
type ParsedMail = (PathBuf, SystemTime, u64, Arc<mail::MailMessage>);
static LAST_MAIL: Mutex<Option<ParsedMail>> = Mutex::new(None);

fn read_mail_file(path: &Path) -> Result<Arc<mail::MailMessage>, VfsError> {
    let metadata = std::fs::metadata(path).map_err(|error| io_error(error, path))?;
    let modified = metadata.modified().map_err(|error| io_error(error, path))?;
    let last = || LAST_MAIL.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((cached, at, size, message)) = last().as_ref()
        && cached == path
        && (*at, *size) == (modified, metadata.len())
    {
        return Ok(Arc::clone(message));
    }
    let message = Arc::new(parse_mail_file(path)?);
    *last() = Some((
        path.to_owned(),
        modified,
        metadata.len(),
        Arc::clone(&message),
    ));
    Ok(message)
}

fn parse_mail_file(path: &Path) -> Result<mail::MailMessage, VfsError> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|error| io_error(error, path))?
        .take(mail::MAX_MAIL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| io_error(error, path))?;
    mail::read_mail(&bytes).map_err(|error| match error {
        mail::MailError::TooLarge => VfsError::ArchiveResourceLimit {
            kind: "uncompressedEntryBytes",
        },
        mail::MailError::NotMail => VfsError::Io {
            message: error.to_string(),
        },
    })
}

fn entry_limit() -> VfsError {
    VfsError::ArchiveResourceLimit { kind: "entryCount" }
}

/// Reads exactly `size` bytes (the entry's declared size) unless it exceeds `max_bytes`.
fn read_limited(
    reader: &mut dyn Read,
    size: u64,
    max_bytes: u64,
    path: &Path,
) -> Result<Vec<u8>, VfsError> {
    if size > max_bytes {
        return Err(VfsError::ArchiveResourceLimit {
            kind: "uncompressedEntryBytes",
        });
    }
    let capacity = usize::try_from(size).map_err(|_| VfsError::ArchiveResourceLimit {
        kind: "uncompressedEntryBytes",
    })?;
    let mut bytes = Vec::with_capacity(capacity.min(64 * 1024 * 1024));
    reader
        .take(size)
        .read_to_end(&mut bytes)
        .map_err(|error| io_error(error, path))?;
    if bytes.len() as u64 != size {
        return Err(VfsError::Io {
            message: "archive entry is shorter than its header says".into(),
        });
    }
    Ok(bytes)
}

// ---------------------------------------------------------------------------------------------
// Streaming containers: ar, cpio, RPM
// ---------------------------------------------------------------------------------------------

/// One member met while streaming through a container.
struct Member {
    name: String,
    is_dir: bool,
    size: u64,
    modified: Option<DateTime<Utc>>,
}

enum Visit {
    Next,
    Stop,
}

type Visitor<'a> = dyn FnMut(Member, &mut dyn Read) -> Result<Visit, VfsError> + 'a;

fn stream_members(
    path: &Path,
    kind: ContainerKind,
    visitor: &mut Visitor<'_>,
) -> Result<(), VfsError> {
    let mut file = File::open(path).map_err(|error| io_error(error, path))?;
    match kind {
        ContainerKind::Ar => walk_ar(&mut file, path, visitor),
        ContainerKind::Cpio => walk_cpio(&mut file, path, visitor),
        ContainerKind::Rpm => {
            let payload = rpm_payload_offset(&mut file, path)?;
            file.seek(SeekFrom::Start(payload))
                .map_err(|error| io_error(error, path))?;
            let mut magic = [0_u8; 6];
            let read = read_up_to(&mut file, &mut magic).map_err(|error| io_error(error, path))?;
            file.seek(SeekFrom::Start(payload))
                .map_err(|error| io_error(error, path))?;
            let compression = payload_compression(&magic[..read]);
            let mut reader = decode_stream(file, compression)?;
            walk_cpio(&mut reader, path, visitor)
        }
        ContainerKind::Cab | ContainerKind::Iso | ContainerKind::Dmg | ContainerKind::Mail => {
            Ok(())
        }
    }
}

fn payload_compression(magic: &[u8]) -> TarCompression {
    if magic.starts_with(b"\x1f\x8b") {
        TarCompression::Gzip
    } else if magic.starts_with(b"BZh") {
        TarCompression::Bzip2
    } else if magic.starts_with(b"\xfd7zXZ\0") {
        TarCompression::Xz
    } else if magic.starts_with(b"\x28\xb5\x2f\xfd") {
        TarCompression::Zstd
    } else if magic.starts_with(b"\x5d\0\0") {
        TarCompression::Lzma
    } else {
        TarCompression::None
    }
}

fn read_up_to(reader: &mut dyn Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        let read = reader.read(&mut buffer[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}

/// Discards what the visitor left unread of a member, plus its padding.
fn skip(reader: &mut dyn Read, count: u64, path: &Path) -> Result<(), VfsError> {
    let copied = io::copy(&mut reader.take(count), &mut io::sink())
        .map_err(|error| io_error(error, path))?;
    if copied == count {
        Ok(())
    } else {
        Err(VfsError::Io {
            message: "archive ends inside an entry".into(),
        })
    }
}

fn walk_ar(reader: &mut dyn Read, path: &Path, visitor: &mut Visitor<'_>) -> Result<(), VfsError> {
    let mut magic = [0_u8; 8];
    reader
        .read_exact(&mut magic)
        .map_err(|error| io_error(error, path))?;
    if magic != AR_MAGIC {
        return Err(VfsError::Io {
            message: "not an ar archive".into(),
        });
    }
    let mut long_names: Vec<u8> = Vec::new();
    let mut seen = 0_usize;
    loop {
        let mut header = [0_u8; 60];
        let read = read_up_to(reader, &mut header).map_err(|error| io_error(error, path))?;
        if read == 0 {
            return Ok(());
        }
        if read < 60 || &header[58..60] != b"`\n" {
            return Err(VfsError::Io {
                message: "corrupt ar member header".into(),
            });
        }
        let field = |range: std::ops::Range<usize>| {
            String::from_utf8_lossy(&header[range]).trim().to_owned()
        };
        let size: u64 = field(48..58).parse().map_err(|_| VfsError::Io {
            message: "corrupt ar member size".into(),
        })?;
        let modified = field(16..28)
            .parse::<u64>()
            .ok()
            .and_then(unix_seconds_to_utc);
        let raw_name = field(0..16);
        let padded = size + (size & 1);

        // The GNU symbol table and long-name table are bookkeeping, not files.
        if raw_name == "/" || raw_name == "__.SYMDEF" || raw_name == "__.SYMDEF SORTED" {
            skip(reader, padded, path)?;
            continue;
        }
        if raw_name == "//" {
            long_names = vec![0_u8; usize::try_from(size).map_err(|_| entry_limit())?];
            reader
                .read_exact(&mut long_names)
                .map_err(|error| io_error(error, path))?;
            skip(reader, padded - size, path)?;
            continue;
        }

        let mut data_size = size;
        let mut name = raw_name.trim_end_matches('/').to_owned();
        if let Some(rest) = raw_name.strip_prefix("#1/") {
            // BSD: the name sits at the start of the data.
            let length: u64 = rest.parse().map_err(|_| VfsError::Io {
                message: "corrupt ar long name".into(),
            })?;
            if length > size || length > 4096 {
                return Err(VfsError::Io {
                    message: "corrupt ar long name".into(),
                });
            }
            let mut prefix = vec![0_u8; length as usize];
            reader
                .read_exact(&mut prefix)
                .map_err(|error| io_error(error, path))?;
            data_size = size - length;
            name = String::from_utf8_lossy(&prefix)
                .trim_end_matches('\0')
                .to_owned();
        } else if let Some(rest) = raw_name.strip_prefix('/') {
            // GNU: `/offset` into the long-name table, each name ended by `/\n`.
            let offset: usize = rest.parse().map_err(|_| VfsError::Io {
                message: "corrupt ar long name".into(),
            })?;
            let tail = long_names.get(offset..).unwrap_or_default();
            let end = tail
                .iter()
                .position(|byte| *byte == b'\n')
                .unwrap_or(tail.len());
            name = String::from_utf8_lossy(&tail[..end])
                .trim_end_matches('/')
                .to_owned();
        }

        seen += 1;
        if seen > MAX_ENTRIES {
            return Err(entry_limit());
        }
        let stored = safe_stored_path(&name, false)?;
        let mut data = reader.take(data_size);
        let flow = visitor(
            Member {
                name: stored,
                is_dir: false,
                size: data_size,
                modified,
            },
            &mut data,
        )?;
        let left = data.limit();
        skip(reader, left + (size & 1), path)?;
        if matches!(flow, Visit::Stop) {
            return Ok(());
        }
    }
}

fn hex_field(bytes: &[u8]) -> Result<u64, VfsError> {
    std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| u64::from_str_radix(text, 16).ok())
        .ok_or_else(|| VfsError::Io {
            message: "corrupt cpio header".into(),
        })
}

fn walk_cpio(
    reader: &mut dyn Read,
    path: &Path,
    visitor: &mut Visitor<'_>,
) -> Result<(), VfsError> {
    let mut seen = 0_usize;
    loop {
        let mut header = [0_u8; 110];
        reader
            .read_exact(&mut header)
            .map_err(|error| io_error(error, path))?;
        if !(header.starts_with(CPIO_NEWC_MAGIC) || header.starts_with(CPIO_CRC_MAGIC)) {
            return Err(VfsError::Io {
                message: "unsupported cpio variant (only newc is read)".into(),
            });
        }
        let field = |index: usize| hex_field(&header[6 + index * 8..14 + index * 8]);
        let mode = field(1)?;
        let modified = unix_seconds_to_utc(field(5)?);
        let size = field(6)?;
        let name_size = usize::try_from(field(11)?).map_err(|_| entry_limit())?;
        if name_size == 0 || name_size > 4096 {
            return Err(VfsError::Io {
                message: "corrupt cpio name length".into(),
            });
        }
        let mut name = vec![0_u8; name_size];
        reader
            .read_exact(&mut name)
            .map_err(|error| io_error(error, path))?;
        skip(reader, ((4 - (110 + name_size) % 4) % 4) as u64, path)?;
        let name = String::from_utf8_lossy(&name[..name_size - 1]).into_owned();
        if name == "TRAILER!!!" {
            return Ok(());
        }
        let padding = (4 - size % 4) % 4;
        let file_type = mode & 0o170_000;
        let is_dir = file_type == 0o040_000;
        let name = name.trim_start_matches("./");
        // Symlinks, devices and sockets are not files to browse; a package holds many.
        if !(is_dir || file_type == 0o100_000) || name.is_empty() || name == "." {
            skip(reader, size + padding, path)?;
            continue;
        }
        seen += 1;
        if seen > MAX_ENTRIES {
            return Err(entry_limit());
        }
        let stored = safe_stored_path(name, is_dir)?;
        let mut data = reader.take(size);
        let flow = visitor(
            Member {
                name: stored,
                is_dir,
                size,
                modified,
            },
            &mut data,
        )?;
        let left = data.limit();
        skip(reader, left + padding, path)?;
        if matches!(flow, Visit::Stop) {
            return Ok(());
        }
    }
}

/// Where an RPM's payload starts: after the lead, the signature header (padded to 8 bytes) and the
/// metadata header.
fn rpm_payload_offset(file: &mut File, path: &Path) -> Result<u64, VfsError> {
    let corrupt = || VfsError::Io {
        message: "corrupt rpm header".into(),
    };
    let mut offset = 96_u64;
    for header_index in 0..2 {
        file.seek(SeekFrom::Start(offset))
            .map_err(|error| io_error(error, path))?;
        let mut head = [0_u8; 16];
        file.read_exact(&mut head)
            .map_err(|error| io_error(error, path))?;
        if head[..3] != [0x8e, 0xad, 0xe8] {
            return Err(corrupt());
        }
        let count = u64::from(u32::from_be_bytes([head[8], head[9], head[10], head[11]]));
        let data = u64::from(u32::from_be_bytes([head[12], head[13], head[14], head[15]]));
        offset += 16 + count * 16 + data;
        if header_index == 0 {
            offset = offset.div_ceil(8) * 8;
        }
    }
    Ok(offset)
}

// ---------------------------------------------------------------------------------------------
// CAB
// ---------------------------------------------------------------------------------------------

fn open_cab(path: &Path) -> Result<cab::Cabinet<File>, VfsError> {
    let file = File::open(path).map_err(|error| io_error(error, path))?;
    cab::Cabinet::new(file).map_err(|error| io_error(error, path))
}

// ---------------------------------------------------------------------------------------------
// ISO 9660
// ---------------------------------------------------------------------------------------------

/// Whether the file carries the `CD001` volume descriptor at sector 16.
fn is_iso(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut descriptor = [0_u8; 6];
    file.seek(SeekFrom::Start(16 * ISO_SECTOR)).is_ok()
        && file.read_exact(&mut descriptor).is_ok()
        && &descriptor[1..6] == b"CD001"
}

fn io_failure(error: io::Error) -> VfsError {
    VfsError::Io {
        message: error.to_string(),
    }
}

/// Lists an ISO image read through any seekable source (a local file or a ranged remote reader).
pub(crate) fn list_iso<R: Read + Seek>(source: &mut R) -> Result<Vec<Listed>, VfsError> {
    Ok(iso_entries_from(source)?
        .into_iter()
        .map(|entry| (entry.name, entry.is_dir, entry.size, entry.modified))
        .collect())
}

/// Where the bytes of one file of an ISO image lie: they are stored as they are.
pub(crate) fn iso_span<R: Read + Seek>(
    source: &mut R,
    inner: &str,
) -> Result<(u64, u64), VfsError> {
    let entry = iso_entries_from(source)?
        .into_iter()
        .find(|entry| entry.name == inner)
        .ok_or_else(|| VfsError::NotFound {
            location: inner.to_owned(),
        })?;
    if entry.is_dir {
        return Err(VfsError::IsADirectory {
            location: inner.to_owned(),
        });
    }
    Ok((entry.lba * ISO_SECTOR, entry.size))
}

fn iso_entries(path: &Path) -> Result<Vec<IsoEntry>, VfsError> {
    let mut file = File::open(path).map_err(|error| io_error(error, path))?;
    iso_entries_from(&mut file)
}

struct IsoEntry {
    name: String,
    is_dir: bool,
    lba: u64,
    size: u64,
    modified: Option<DateTime<Utc>>,
}

/// Every file and directory of the image. Joliet names win over Rock Ridge, which wins over the
/// plain ISO names.
fn iso_entries_from<R: Read + Seek>(file: &mut R) -> Result<Vec<IsoEntry>, VfsError> {
    let mut primary: Option<[u8; 34]> = None;
    let mut joliet: Option<[u8; 34]> = None;
    for sector in 16..16 + 64_u64 {
        let mut descriptor = [0_u8; 2048];
        file.seek(SeekFrom::Start(sector * ISO_SECTOR))
            .map_err(io_failure)?;
        if file.read_exact(&mut descriptor).is_err() || &descriptor[1..6] != b"CD001" {
            break;
        }
        let root: [u8; 34] = descriptor[156..190].try_into().expect("34 bytes");
        match descriptor[0] {
            1 => primary = Some(root),
            2 if matches!(&descriptor[88..91], b"%/@" | b"%/C" | b"%/E") => joliet = Some(root),
            255 => break,
            _ => {}
        }
    }
    let (root, is_joliet) = match (joliet, primary) {
        (Some(root), _) => (root, true),
        (None, Some(root)) => (root, false),
        (None, None) => {
            return Err(VfsError::Io {
                message: "no ISO 9660 volume descriptor".into(),
            });
        }
    };
    let mut entries = Vec::new();
    let mut visited = HashSet::new();
    let root_lba = u64::from(u32::from_le_bytes([root[2], root[3], root[4], root[5]]));
    let root_size = u64::from(u32::from_le_bytes([root[10], root[11], root[12], root[13]]));
    walk_iso_directory(
        file,
        (root_lba, root_size),
        "",
        is_joliet,
        0,
        &mut visited,
        &mut entries,
    )?;
    Ok(entries)
}

#[allow(clippy::too_many_arguments)]
fn walk_iso_directory<R: Read + Seek>(
    file: &mut R,
    (lba, size): (u64, u64),
    prefix: &str,
    is_joliet: bool,
    depth: usize,
    visited: &mut HashSet<u64>,
    entries: &mut Vec<IsoEntry>,
) -> Result<(), VfsError> {
    if depth > MAX_ISO_DEPTH || !visited.insert(lba) {
        // A directory that contains itself (or sits too deep) is a malformed or hostile image.
        return Err(VfsError::Io {
            message: "ISO directory loop or nesting too deep".into(),
        });
    }
    if size > 256 * 1024 * 1024 {
        return Err(entry_limit());
    }
    let mut data = vec![0_u8; usize::try_from(size).map_err(|_| entry_limit())?];
    file.seek(SeekFrom::Start(lba * ISO_SECTOR))
        .map_err(io_failure)?;
    file.read_exact(&mut data).map_err(io_failure)?;

    let mut offset = 0_usize;
    while offset < data.len() {
        let length = usize::from(data[offset]);
        if length == 0 {
            // Records never straddle a sector: skip to the next one.
            offset = (offset / 2048 + 1) * 2048;
            continue;
        }
        let record = data
            .get(offset..offset + length)
            .filter(|record| record.len() >= 34)
            .ok_or_else(|| VfsError::Io {
                message: "corrupt ISO directory record".into(),
            })?;
        offset += length;
        let name_length = usize::from(record[32]);
        let raw_name = record
            .get(33..33 + name_length)
            .ok_or_else(|| VfsError::Io {
                message: "corrupt ISO directory record".into(),
            })?;
        if raw_name == [0] || raw_name == [1] {
            continue;
        }
        let entry_lba = u64::from(u32::from_le_bytes([
            record[2], record[3], record[4], record[5],
        ]));
        let entry_size = u64::from(u32::from_le_bytes([
            record[10], record[11], record[12], record[13],
        ]));
        let is_dir = record[25] & 0b10 != 0;
        let name = if is_joliet {
            let units: Vec<u16> = raw_name
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect();
            let text = String::from_utf16_lossy(&units);
            strip_version(&text).to_owned()
        } else if let Some(name) =
            rock_ridge_name(&record[33 + name_length + (name_length + 1) % 2..])
        {
            name
        } else {
            strip_version(&String::from_utf8_lossy(raw_name)).to_owned()
        };
        let modified = iso_time(&record[18..25]);
        let stored = safe_stored_path(&format!("{prefix}{name}"), is_dir)?;
        if entries.len() >= MAX_ENTRIES {
            return Err(entry_limit());
        }
        entries.push(IsoEntry {
            name: stored.clone(),
            is_dir,
            lba: entry_lba,
            size: entry_size,
            modified,
        });
        if is_dir {
            walk_iso_directory(
                file,
                (entry_lba, entry_size),
                &format!("{stored}/"),
                is_joliet,
                depth + 1,
                visited,
                entries,
            )?;
        }
    }
    Ok(())
}

/// `README.TXT;1` is `README.TXT`; a trailing dot of a name without extension goes too.
fn strip_version(name: &str) -> &str {
    let name = name.split_once(';').map_or(name, |(base, _)| base);
    name.strip_suffix('.').unwrap_or(name)
}

/// The alternate name (`NM` entry) of a Rock Ridge system-use area, when it is complete.
fn rock_ridge_name(mut area: &[u8]) -> Option<String> {
    let mut name = Vec::new();
    while area.len() >= 4 {
        let length = usize::from(area[2]);
        if length < 4 || length > area.len() {
            break;
        }
        if &area[..2] == b"NM" && length > 5 {
            name.extend_from_slice(&area[5..length]);
        }
        area = &area[length..];
    }
    (!name.is_empty()).then(|| String::from_utf8_lossy(&name).into_owned())
}

fn iso_time(bytes: &[u8]) -> Option<DateTime<Utc>> {
    use chrono::TimeZone;
    Utc.with_ymd_and_hms(
        1900 + i32::from(bytes[0]),
        u32::from(bytes[1]),
        u32::from(bytes[2]),
        u32::from(bytes[3]),
        u32::from(bytes[4]),
        u32::from(bytes[5]),
    )
    .single()
}

// ---------------------------------------------------------------------------------------------
// macOS disk images
// ---------------------------------------------------------------------------------------------

/// Detaches a mounted image when dropped, so a failed listing or read never leaves it mounted.
struct Mounted {
    mount_point: std::path::PathBuf,
}

impl Drop for Mounted {
    fn drop(&mut self) {
        let detach = |force: bool| {
            let mut command = std::process::Command::new("hdiutil");
            command.arg("detach").arg(&self.mount_point);
            if force {
                command.arg("-force");
            }
            command
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        };
        if !detach(false) {
            detach(true);
        }
    }
}

/// Attaches `image` read-only and hidden from the Finder, runs `action` on its mount point and
/// detaches again. The image is never opened for writing and nothing is extracted to disk.
fn with_mounted_image<T>(
    image: &Path,
    action: impl FnOnce(&Path) -> Result<T, VfsError>,
) -> Result<T, VfsError> {
    if !cfg!(target_os = "macos") {
        return Err(VfsError::Io {
            message: "disk images (.dmg) can only be opened on macOS".into(),
        });
    }
    let output = std::process::Command::new("hdiutil")
        .args([
            "attach",
            "-readonly",
            "-nobrowse",
            "-noautoopen",
            "-noverify",
            "-plist",
        ])
        .arg(image)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| io_error(error, image))?;
    if !output.status.success() {
        return Err(VfsError::Io {
            message: format!(
                "hdiutil could not attach the image: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        });
    }
    let plist = String::from_utf8_lossy(&output.stdout);
    let mount_point = plist
        .split("<key>mount-point</key>")
        .nth(1)
        .and_then(|rest| rest.split_once("<string>"))
        .and_then(|(_, rest)| rest.split_once("</string>"))
        .map(|(value, _)| value.replace("&amp;", "&"))
        .ok_or_else(|| VfsError::Io {
            message: "the image has no volume to browse".into(),
        })?;
    let mounted = Mounted {
        mount_point: std::path::PathBuf::from(mount_point),
    };
    action(&mounted.mount_point)
}

fn walk_mounted(
    root: &Path,
    directory: &Path,
    listed: &mut Vec<Listed>,
    depth: usize,
) -> Result<(), VfsError> {
    if depth > MAX_ISO_DEPTH {
        return Err(VfsError::Io {
            message: "disk image nesting too deep".into(),
        });
    }
    for item in std::fs::read_dir(directory).map_err(|error| io_error(error, directory))? {
        let item = item.map_err(|error| io_error(error, directory))?;
        let name = item.file_name().to_string_lossy().into_owned();
        // Volume bookkeeping the system keeps on every volume.
        if matches!(
            name.as_str(),
            ".Spotlight-V100" | ".fseventsd" | ".Trashes" | ".DS_Store"
        ) {
            continue;
        }
        let file_type = item
            .file_type()
            .map_err(|error| io_error(error, directory))?;
        // Symlinks could point out of the volume.
        if file_type.is_symlink() {
            continue;
        }
        let metadata = item
            .metadata()
            .map_err(|error| io_error(error, directory))?;
        let relative = item
            .path()
            .strip_prefix(root)
            .map_err(|_| VfsError::UnsafeArchiveEntry)?
            .to_string_lossy()
            .into_owned();
        if listed.len() >= MAX_ENTRIES {
            return Err(entry_limit());
        }
        let stored = safe_stored_path(&relative, file_type.is_dir())?;
        let modified = metadata.modified().ok().map(DateTime::<Utc>::from);
        listed.push((stored, file_type.is_dir(), metadata.len(), modified));
        if file_type.is_dir() {
            walk_mounted(root, &item.path(), listed, depth + 1)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_parsed_once_until_its_file_changes() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("a.eml");
        std::fs::write(&path, "Subject: one\r\n\r\nbody").expect("write");
        let first = read_mail_file(&path).expect("mail");
        assert!(std::sync::Arc::ptr_eq(
            &first,
            &read_mail_file(&path).expect("mail")
        ));
        std::fs::write(&path, "Subject: three\r\n\r\nbody").expect("write");
        let changed = read_mail_file(&path).expect("mail");
        assert_eq!(changed.subject.as_deref(), Some("three"));
    }
}
