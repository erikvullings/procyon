//! The files of a collection folder: listing, scanning, appending and replacing them.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::ResearchError;
use crate::known::{Head, KnownItems};
use crate::lines::{MAX_LINE_BYTES, next_line};

/// Bytes read at a time while scanning.
pub(crate) const READ_BYTES: usize = 256 * 1024;

/// How a file ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    /// Empty, or after a newline.
    Complete,
    /// After a whole record whose newline is missing.
    MissingNewline,
    /// In a record that was not written to its end, which starts at this byte.
    Broken { start: u64 },
}

/// The JSON Lines files directly in `folder`, sorted by name. Symbolic links are left out.
pub(crate) fn record_files(folder: &Path) -> Result<Vec<PathBuf>, ResearchError> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder).map_err(ResearchError::io(folder))? {
        let entry = entry.map_err(ResearchError::io(folder))?;
        let path = entry.path();
        let is_file = entry
            .file_type()
            .map_err(ResearchError::io(&path))?
            .is_file();
        let named = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("jsonl"));
        if is_file && named {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// Adds the items of `path` to `known`.
pub(crate) fn scan(path: &Path, known: &mut KnownItems) -> Result<(), ResearchError> {
    let file = File::open(path).map_err(ResearchError::io(path))?;
    let mut reader = BufReader::with_capacity(READ_BYTES, file);
    let mut buffer = Vec::new();
    while let Some(line) =
        next_line(&mut reader, &mut buffer, MAX_LINE_BYTES).map_err(ResearchError::io(path))?
    {
        if !line.too_long
            && let Some(head) = Head::parse(&buffer)
        {
            known.add_line(&head);
        }
    }
    Ok(())
}

/// Appends whole lines to `path`, creating it when needed. An unfinished last record is completed
/// or removed first; `true` when that was needed. After a failure the file has its old length.
pub(crate) fn append(path: &Path, lines: &[u8]) -> Result<bool, ResearchError> {
    refuse_link(path)?;
    let io = |source| ResearchError::io(path)(source);
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(io)?;
    let ending = ending(&mut file).map_err(io)?;
    if let Ending::Broken { start } = ending {
        file.set_len(start).map_err(io)?;
    }
    let end = file.seek(SeekFrom::End(0)).map_err(io)?;
    let written = (|| {
        if ending == Ending::MissingNewline {
            file.write_all(b"\n")?;
        }
        file.write_all(lines)?;
        file.sync_data()
    })();
    if let Err(error) = written {
        // A full disk, say. What stays behind would be repaired next time anyway.
        let _ = file.set_len(end);
        return Err(io(error));
    }
    Ok(ending != Ending::Complete)
}

/// How `file` ends, looking only at its last line.
fn ending(file: &mut File) -> io::Result<Ending> {
    let len = file.seek(SeekFrom::End(0))?;
    let mut start = len;
    let mut block = Vec::new();
    // Backwards to the last newline.
    while start > 0 {
        let size = start.min(READ_BYTES as u64);
        file.seek(SeekFrom::Start(start - size))?;
        block.resize(usize::try_from(size).unwrap_or(READ_BYTES), 0);
        io::Read::read_exact(file, &mut block)?;
        if let Some(newline) = block.iter().rposition(|byte| *byte == b'\n') {
            start = start - size + newline as u64 + 1;
            break;
        }
        start -= size;
    }
    if start == len {
        return Ok(Ending::Complete);
    }
    file.seek(SeekFrom::Start(start))?;
    let tail = BufReader::new(io::Read::by_ref(file));
    Ok(
        match serde_json::from_reader::<_, serde::de::IgnoredAny>(tail) {
            Ok(_) => Ending::MissingNewline,
            Err(error) if error.is_io() => return Err(error.into()),
            Err(_) => Ending::Broken { start },
        },
    )
}

/// Refuses a path that is a symbolic link.
pub(crate) fn refuse_link(path: &Path) -> Result<(), ResearchError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_symlink() => Err(ResearchError::SymbolicLink(path.to_owned())),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(ResearchError::io(path)(error)),
    }
}

/// Reads a JSON state file; `None` when there is none.
pub(crate) fn read_state<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, ResearchError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(ResearchError::io(path)(error)),
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| ResearchError::BadState {
            path: path.to_owned(),
            reason: error.to_string(),
        })
}

/// Replaces a JSON state file in one step.
pub(crate) fn write_state(path: &Path, state: &impl Serialize) -> Result<(), ResearchError> {
    refuse_link(path)?;
    let mut text =
        serde_json::to_string_pretty(state).map_err(|error| ResearchError::BadState {
            path: path.to_owned(),
            reason: error.to_string(),
        })?;
    text.push('\n');
    let mut file = temporary(path)?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.as_file().sync_all())
        .map_err(ResearchError::io(path))?;
    persist(file, path)
}

/// A temporary file next to `path`.
pub(crate) fn temporary(path: &Path) -> Result<tempfile::NamedTempFile, ResearchError> {
    let folder = path.parent().unwrap_or(Path::new("."));
    tempfile::Builder::new()
        .prefix(".research-")
        .suffix(".tmp")
        .tempfile_in(folder)
        .map_err(ResearchError::io(folder))
}

/// Puts a temporary file in the place of `path`, with the permissions a new file gets.
pub(crate) fn persist(file: tempfile::NamedTempFile, path: &Path) -> Result<(), ResearchError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // Temporary files are private; keep the mode of the file that is replaced.
        let mode = fs::metadata(path).map_or(0o644, |old| old.permissions().mode() & 0o777);
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(mode))
            .map_err(ResearchError::io(path))?;
    }
    file.persist(path)
        .map(drop)
        .map_err(|error| ResearchError::io(path)(error.error))
}
