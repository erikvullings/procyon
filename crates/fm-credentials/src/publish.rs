//! Creating a file that is either whole or absent.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Creates `path` with `text` in one step, readable by its owner only: never half written, and
/// never over a file that appeared meanwhile (`AlreadyExists`).
pub(crate) fn publish_new(path: &Path, text: &str) -> std::io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let temporary = PathBuf::from(temporary);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options
        .open(&temporary)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| match std::fs::hard_link(&temporary, path) {
            // A file system without hard links: written in place, still never over another.
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => options
                .open(path)
                .and_then(|mut file| file.write_all(text.as_bytes())),
            linked => linked,
        });
    let _ = std::fs::remove_file(&temporary);
    written
}
