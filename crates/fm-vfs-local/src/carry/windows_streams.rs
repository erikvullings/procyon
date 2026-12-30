//! NTFS alternate data streams. `std` reads and writes one through `path:name`; only listing
//! them needs a system call.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use fm_vfs::MetadataLoss;
use windows_sys::Win32::Foundation::{ERROR_HANDLE_EOF, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_OPEN_REPARSE_POINT, FindClose, FindFirstStreamW, FindNextStreamW,
    FindStreamInfoStandard, WIN32_FIND_STREAM_DATA,
};

use super::loss;

/// The stream Windows marks downloaded files with; carried whatever the options, like the
/// quarantine flag on macOS.
const MARK_OF_THE_WEB: &str = "Zone.Identifier";

/// The names of the streams of `path` besides its content.
fn names(path: &Path) -> io::Result<Vec<OsString>> {
    // The verbatim form also reaches paths past `MAX_PATH`.
    let full = std::fs::canonicalize(path)?;
    let wide: Vec<u16> = full.as_os_str().encode_wide().chain([0]).collect();
    let mut data = WIN32_FIND_STREAM_DATA {
        StreamSize: 0,
        cStreamName: [0; 296],
    };
    // SAFETY: `wide` is NUL-terminated and outlives the call; `data` is the structure that
    // `FindStreamInfoStandard` fills.
    let handle = unsafe {
        FindFirstStreamW(
            wide.as_ptr(),
            FindStreamInfoStandard,
            (&raw mut data).cast(),
            0,
        )
    };
    let finished = |error: io::Error| {
        if error.raw_os_error() == i32::try_from(ERROR_HANDLE_EOF).ok() {
            Ok(())
        } else {
            Err(error)
        }
    };
    let mut found = Vec::new();
    if handle == INVALID_HANDLE_VALUE {
        // A folder without streams, or a filesystem that has none at all.
        finished(io::Error::last_os_error()).or_else(|error| {
            if error.kind() == io::ErrorKind::InvalidInput {
                Ok(())
            } else {
                Err(error)
            }
        })?;
        return Ok(found);
    }
    let result = loop {
        let name = &data.cStreamName;
        let length = name
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(name.len());
        // `:name:$DATA`; the content itself is `::$DATA`.
        let full_name = OsString::from_wide(&name[..length]);
        if let Some(name) = full_name
            .to_string_lossy()
            .strip_prefix(':')
            .and_then(|rest| rest.strip_suffix(":$DATA"))
            && !name.is_empty()
        {
            found.push(OsString::from(name));
        }
        // SAFETY: `handle` is the open search and `data` the structure it fills.
        if unsafe { FindNextStreamW(handle, (&raw mut data).cast()) } == 0 {
            break finished(io::Error::last_os_error());
        }
    };
    // SAFETY: `handle` was returned by `FindFirstStreamW` and is closed exactly once.
    unsafe { FindClose(handle) };
    result.map(|()| found)
}

fn stream_path(path: &Path, name: &OsString) -> PathBuf {
    let mut full = path.as_os_str().to_owned();
    full.push(":");
    full.push(name);
    PathBuf::from(full)
}

/// Creates a stream on the entry itself: a link that stands there is refused, not followed.
fn create_on_entry(path: &Path) -> io::Result<File> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if file.metadata()?.file_type().is_symlink() {
        return Err(io::Error::other("a symbolic link stands in its place"));
    }
    Ok(file)
}

/// Removes every stream but the mark-of-the-web, after a copy that brought them all.
pub(crate) fn strip_extra(path: &Path) -> io::Result<()> {
    for name in names(path)? {
        if !name.eq_ignore_ascii_case(MARK_OF_THE_WEB) {
            std::fs::remove_file(stream_path(path, &name))?;
        }
    }
    Ok(())
}

/// Copies the mark-of-the-web and, with `all`, every other stream.
pub(super) fn copy(source: &Path, destination: &Path, all: bool) -> Vec<MetadataLoss> {
    let names = match names(source) {
        Ok(names) => names,
        Err(error) => return vec![loss("alternate data streams", &error)],
    };
    names
        .into_iter()
        .filter(|name| all || name.eq_ignore_ascii_case(MARK_OF_THE_WEB))
        .filter_map(|name| {
            let copied = File::open(stream_path(source, &name)).and_then(|mut from| {
                let mut to = create_on_entry(&stream_path(destination, &name))?;
                io::copy(&mut from, &mut to)
            });
            copied
                .err()
                .map(|error| loss(format!("stream {}", name.to_string_lossy()), &error))
        })
        .collect()
}
