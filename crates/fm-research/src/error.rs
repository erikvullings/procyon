//! Why a collection could not be read or updated.

use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

/// Why a collection could not be read or updated.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ResearchError {
    /// Another run is updating the same folder.
    #[error("{} is being updated by another run", .0.display())]
    Busy(PathBuf),
    /// The folder holds no `collection.json`.
    #[error("{} is not a research collection: it has no collection.json", .0.display())]
    NotACollection(PathBuf),
    /// A new collection would replace the one that is there.
    #[error("{} already is a research collection", .0.display())]
    AlreadyExists(PathBuf),
    /// A state file cannot be understood, perhaps because a newer version wrote it.
    #[error("{} cannot be used: {reason}", .path.display())]
    BadState {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// A file is a symbolic link, which is never written through.
    #[error("{} is a symbolic link; it is not written to", .0.display())]
    SymbolicLink(PathBuf),
    /// A setting cannot be used.
    #[error("{0}")]
    BadSetting(String),
    /// A file could not be read or written.
    #[error("{}: {source}", .path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// What went wrong.
        source: io::Error,
    },
}

impl ResearchError {
    /// Adds the path to an I/O error.
    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> Self + '_ {
        move |source| Self::Io {
            path: path.to_owned(),
            source,
        }
    }
}
