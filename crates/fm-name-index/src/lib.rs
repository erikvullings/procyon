//! Name indexes over chosen folders (task 0441): names, parent links, size, modified time and
//! kind, never file contents.
//!
//! [`NameIndexes`] builds them in the background, keeps them current and answers searches from
//! them; [`NameIndex`] is the table of one folder. On Windows an optional service
//! ([`ntfs_service`], task 0565) keeps the names of whole NTFS volumes.

mod follow;
mod list;
#[cfg(any(windows, test))]
mod ntfs;
mod search;
mod store;
mod table;

pub use follow::{FolderState, FolderStatus, NameIndexSettings, NameIndexes};
#[cfg(windows)]
pub use ntfs::{ServiceAccelerator, ntfs_service};
pub use table::{EXCLUDED_NAMES, IndexedKind, NameIndex, NameIndexError};
