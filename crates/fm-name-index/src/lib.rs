//! A name index over one folder tree (task 0441): names, parent links, size, modified time and
//! kind, never file contents. Built by walking, held in memory, saved as one file.
//!
//! It is only as current as its last [`NameIndex::build`] or [`NameIndex::refresh`], so it must
//! be fed changes before search results are taken from it.

mod search;
mod store;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use tokio_util::sync::CancellationToken;

/// Folders left out: the dependency and cache folders semantic indexing also skips, and `.git`.
pub const EXCLUDED_NAMES: [&str; 8] = [
    "node_modules",
    "vendor",
    ".venv",
    ".git",
    ".cache",
    "__pycache__",
    ".gradle",
    ".mypy_cache",
];

/// What kind of entry a name belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexedKind {
    /// A regular file, or anything that is neither a folder nor a link.
    File,
    /// A folder.
    Directory,
    /// A symbolic link; never followed.
    Link,
}

/// Why an index could not be built, saved or loaded.
#[derive(Debug, thiserror::Error)]
pub enum NameIndexError {
    /// The file system refused.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The saved file is not one of ours, or is damaged.
    #[error("the saved name index cannot be read: {0}")]
    Damaged(&'static str),
    /// The caller cancelled.
    #[error("indexing was cancelled")]
    Cancelled,
}

/// The position of an entry in the table.
type EntryIndex = u32;

#[derive(Debug, Clone)]
struct Entry {
    parent: EntryIndex,
    name: String,
    kind: IndexedKind,
    size: u64,
    /// Seconds since 1970.
    modified: i64,
    /// Set when the entry has gone; dropped for good when the index is next saved.
    removed: bool,
}

/// The index of everything below one folder.
#[derive(Debug)]
pub struct NameIndex {
    root: PathBuf,
    /// The root is entry 0; a parent always precedes its children.
    entries: Vec<Entry>,
    children: HashMap<EntryIndex, Vec<EntryIndex>>,
    /// Folders that could not be listed, so their contents are unknown.
    unreadable: usize,
}

impl NameIndex {
    /// Walks `root` and indexes everything below it, without following links.
    ///
    /// # Errors
    /// `root` cannot be listed, or the walk was cancelled.
    pub fn build(root: &Path, cancellation: &CancellationToken) -> Result<Self, NameIndexError> {
        fs::read_dir(root)?;
        let mut index = Self::empty(root.to_path_buf());
        index.walk(0, root.to_path_buf(), cancellation)?;
        Ok(index)
    }

    fn empty(root: PathBuf) -> Self {
        Self {
            root,
            entries: vec![Entry {
                parent: 0,
                name: String::new(),
                kind: IndexedKind::Directory,
                size: 0,
                modified: 0,
                removed: false,
            }],
            children: HashMap::new(),
            unreadable: 0,
        }
    }

    /// The folder this index covers.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// How many entries it holds, the root not counted.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries
            .iter()
            .skip(1)
            .filter(|entry| !entry.removed)
            .count()
    }

    /// Whether nothing is indexed below the root.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many folders could not be listed.
    #[must_use]
    pub fn unreadable(&self) -> usize {
        self.unreadable
    }

    /// Lists `directory` again after it changed: entries gone are dropped, new ones are added
    /// with everything below them, and the others take their current size and time. A folder the
    /// index does not hold is ignored.
    ///
    /// # Errors
    /// The walk of a new folder was cancelled.
    pub fn refresh(
        &mut self,
        directory: &Path,
        cancellation: &CancellationToken,
    ) -> Result<(), NameIndexError> {
        let Some(parent) = self.covered(directory) else {
            return Ok(());
        };
        let mut known: HashMap<String, EntryIndex> = self
            .children
            .get(&parent)
            .into_iter()
            .flatten()
            .filter_map(|&child| {
                let entry = &self.entries[child as usize];
                (!entry.removed).then(|| (entry.name.clone(), child))
            })
            .collect();
        for found in list(directory).unwrap_or_default() {
            match known.remove(&found.name) {
                Some(child) if self.entries[child as usize].kind == found.kind => {
                    let entry = &mut self.entries[child as usize];
                    entry.size = found.size;
                    entry.modified = found.modified;
                }
                replaced => {
                    if let Some(old) = replaced {
                        self.remove(old);
                    }
                    let path = directory.join(&found.name);
                    let descend = is_walked(&found);
                    let child = self.push(parent, found);
                    if descend {
                        self.walk(child, path, cancellation)?;
                    }
                }
            }
        }
        for gone in known.into_values() {
            self.remove(gone);
        }
        Ok(())
    }

    fn walk(
        &mut self,
        parent: EntryIndex,
        path: PathBuf,
        cancellation: &CancellationToken,
    ) -> Result<(), NameIndexError> {
        let mut pending = vec![(parent, path)];
        while let Some((parent, path)) = pending.pop() {
            if cancellation.is_cancelled() {
                return Err(NameIndexError::Cancelled);
            }
            let Ok(found) = list(&path) else {
                self.unreadable += 1;
                continue;
            };
            for found in found {
                let child_path = is_walked(&found).then(|| path.join(&found.name));
                let child = self.push(parent, found);
                pending.extend(child_path.map(|path| (child, path)));
            }
        }
        Ok(())
    }

    fn push(&mut self, parent: EntryIndex, found: Found) -> EntryIndex {
        // 4 billion entries do not fit in memory anyway.
        let index = EntryIndex::try_from(self.entries.len()).unwrap_or(EntryIndex::MAX);
        self.entries.push(Entry {
            parent,
            name: found.name,
            kind: found.kind,
            size: found.size,
            modified: found.modified,
            removed: false,
        });
        self.children.entry(parent).or_default().push(index);
        index
    }

    fn remove(&mut self, index: EntryIndex) {
        let mut pending = vec![index];
        while let Some(index) = pending.pop() {
            self.entries[index as usize].removed = true;
            pending.extend(self.children.remove(&index).unwrap_or_default());
        }
    }

    /// The entry for `path`, when the index holds what is in it: not inside an excluded folder.
    fn covered(&self, path: &Path) -> Option<EntryIndex> {
        let excluded = path
            .strip_prefix(&self.root)
            .ok()?
            .components()
            .any(|component| {
                EXCLUDED_NAMES
                    .iter()
                    .any(|name| component.as_os_str() == *name)
            });
        if excluded { None } else { self.find(path) }
    }

    /// The entry for `path`, when the index holds it.
    fn find(&self, path: &Path) -> Option<EntryIndex> {
        let mut current = 0;
        for component in path.strip_prefix(&self.root).ok()?.components() {
            let name = component.as_os_str().to_str()?;
            current = *self.children.get(&current)?.iter().find(|&&child| {
                let entry = &self.entries[child as usize];
                !entry.removed && entry.name == name
            })?;
        }
        Some(current)
    }
}

struct Found {
    name: String,
    kind: IndexedKind,
    size: u64,
    modified: i64,
}

/// Whether a walk goes into this entry.
fn is_walked(found: &Found) -> bool {
    found.kind == IndexedKind::Directory && !EXCLUDED_NAMES.contains(&found.name.as_str())
}

/// One folder's entries. A name that is not text is left out: nobody can type it.
fn list(directory: &Path) -> io::Result<Vec<Found>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let (Ok(name), Ok(metadata)) = (entry.file_name().into_string(), entry.metadata()) else {
            continue;
        };
        let kind = if metadata.is_symlink() {
            IndexedKind::Link
        } else if metadata.is_dir() {
            IndexedKind::Directory
        } else {
            IndexedKind::File
        };
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .and_then(|age| i64::try_from(age.as_secs()).ok())
            .unwrap_or(0);
        found.push(Found {
            name,
            kind,
            size: metadata.len(),
            modified,
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
