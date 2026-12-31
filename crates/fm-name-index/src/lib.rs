//! Name indexes over chosen folders (task 0441): names, parent links, size, modified time and
//! kind, never file contents.
//!
//! [`NameIndexes`] builds them in the background, keeps them current and answers searches from
//! them; [`NameIndex`] is the table of one folder.

mod follow;
mod list;
mod search;
mod store;
mod table;

pub use follow::{FolderState, FolderStatus, NameIndexSettings, NameIndexes};
pub use table::{EXCLUDED_NAMES, IndexedKind, NameIndex, NameIndexError};
