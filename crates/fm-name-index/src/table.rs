//! The table of one indexed folder.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tokio_util::sync::CancellationToken;

use crate::list::{Found, list, modified_of};

/// Folders always left out: the dependency and cache folders semantic indexing also skips, and
/// `.git`.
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
pub(crate) type EntryIndex = u32;

/// The entry has gone; dropped for good when the index is next saved.
pub(crate) const REMOVED: u8 = 1;
/// A folder left out on purpose.
pub(crate) const EXCLUDED: u8 = 2;
/// A folder whose contents are not fully known, so nothing above it can be answered in full.
pub(crate) const UNKNOWN: u8 = 4;

/// 32 bytes an entry; the names share one buffer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Entry {
    pub(crate) parent: EntryIndex,
    name_at: u32,
    name_len: u16,
    pub(crate) kind: IndexedKind,
    pub(crate) flags: u8,
    pub(crate) size: u64,
    /// Nanoseconds since 1970. For a folder: as it was before its contents were listed, so a
    /// later change shows as a difference.
    pub(crate) modified: i64,
}

impl Entry {
    pub(crate) fn is(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    fn is_listed_folder(&self) -> bool {
        self.kind == IndexedKind::Directory && !self.is(REMOVED | EXCLUDED)
    }
}

/// The index of everything below one folder.
#[derive(Debug)]
pub struct NameIndex {
    pub(crate) root: PathBuf,
    /// Folder names left out besides [`EXCLUDED_NAMES`].
    pub(crate) excluded: Vec<String>,
    /// The root is entry 0; a parent always precedes its children.
    pub(crate) entries: Vec<Entry>,
    names: String,
    children: HashMap<EntryIndex, Vec<EntryIndex>>,
    /// Entries still in the table though gone.
    removed: usize,
}

impl NameIndex {
    /// Walks `root` and indexes everything below it, without following links, leaving out
    /// [`EXCLUDED_NAMES`] and `excluded`.
    ///
    /// # Errors
    /// `root` cannot be listed, or the walk was cancelled.
    pub fn build(
        root: &Path,
        excluded: &[String],
        cancellation: &CancellationToken,
    ) -> Result<Self, NameIndexError> {
        let modified = modified_of(&fs::metadata(root)?);
        fs::read_dir(root)?;
        let mut index = Self::empty(root.to_path_buf(), excluded.to_vec());
        index.entries[0].modified = modified;
        index.walk(0, root.to_path_buf(), cancellation)?;
        Ok(index)
    }

    pub(crate) fn empty(root: PathBuf, excluded: Vec<String>) -> Self {
        Self {
            root,
            excluded,
            entries: vec![Entry {
                parent: 0,
                name_at: 0,
                name_len: 0,
                kind: IndexedKind::Directory,
                flags: 0,
                size: 0,
                modified: 0,
            }],
            names: String::new(),
            children: HashMap::new(),
            removed: 0,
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
        self.entries.len() - 1 - self.removed
    }

    /// Whether nothing is indexed below the root.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn name(&self, entry: &Entry) -> &str {
        let at = entry.name_at as usize;
        &self.names[at..at + usize::from(entry.name_len)]
    }

    /// Appends an entry below `parent`, or `None` when the table is full or the name too long.
    pub(crate) fn add(
        &mut self,
        parent: EntryIndex,
        name: &str,
        kind: IndexedKind,
        flags: u8,
        size: u64,
        modified: i64,
    ) -> Option<EntryIndex> {
        let index = EntryIndex::try_from(self.entries.len()).ok()?;
        let name_at = u32::try_from(self.names.len()).ok()?;
        let name_len = u16::try_from(name.len()).ok()?;
        self.names.push_str(name);
        self.entries.push(Entry {
            parent,
            name_at,
            name_len,
            kind,
            flags,
            size,
            modified,
        });
        self.children.entry(parent).or_default().push(index);
        Some(index)
    }

    /// Lists `directory` again after it changed: entries gone are dropped, new ones are added
    /// with everything below them, and the others take their current size and time. A folder the
    /// index does not cover is ignored.
    ///
    /// # Errors
    /// The walk of a new folder was cancelled.
    pub fn refresh(
        &mut self,
        directory: &Path,
        cancellation: &CancellationToken,
    ) -> Result<(), NameIndexError> {
        match self.covered(directory) {
            Some(index) => self.relist(index, directory, cancellation),
            None => Ok(()),
        }
    }

    /// Brings a loaded index up to date: every folder whose modified time differs is listed
    /// again. Adding, removing or renaming an entry changes its folder's time, so the names are
    /// then right; the size and time of a file changed in place are not looked at.
    ///
    /// # Errors
    /// Cancelled.
    pub fn catch_up(&mut self, cancellation: &CancellationToken) -> Result<(), NameIndexError> {
        let mut index = 0;
        // Folders found on the way are appended and walked at once.
        let known = self.entries.len();
        while index < known {
            if cancellation.is_cancelled() {
                return Err(NameIndexError::Cancelled);
            }
            let entry = self.entries[index];
            if entry.is_listed_folder() {
                let at = index as EntryIndex;
                let path = self.path_of(at);
                if let Ok(metadata) = fs::symlink_metadata(&path)
                    && metadata.is_dir()
                    && modified_of(&metadata) != entry.modified
                {
                    self.relist(at, &path, cancellation)?;
                }
            }
            index += 1;
        }
        Ok(())
    }

    fn relist(
        &mut self,
        parent: EntryIndex,
        directory: &Path,
        cancellation: &CancellationToken,
    ) -> Result<(), NameIndexError> {
        // Gone meanwhile: listing its parent again drops it.
        let Ok(metadata) = fs::symlink_metadata(directory) else {
            return Ok(());
        };
        let listed = match list(directory) {
            Ok(listed) => listed,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                if error.kind() == io::ErrorKind::PermissionDenied {
                    // A walk finds nothing here now either.
                    for child in self.children.get(&parent).cloned().unwrap_or_default() {
                        self.remove(child);
                    }
                    self.entries[parent as usize].modified = 0;
                } else {
                    self.mark_incomplete(parent);
                }
                return Ok(());
            }
        };
        let entry = &mut self.entries[parent as usize];
        entry.modified = modified_of(&metadata);
        entry.flags &= !UNKNOWN;
        if !listed.complete {
            self.mark_incomplete(parent);
        }
        let mut known: HashMap<String, EntryIndex> = self
            .children
            .get(&parent)
            .into_iter()
            .flatten()
            .map(|&child| (child, &self.entries[child as usize]))
            .filter(|(_, entry)| !entry.is(REMOVED))
            .map(|(child, entry)| (self.name(entry).to_owned(), child))
            .collect();
        for found in listed.found {
            match known.remove(&found.name) {
                // A folder that was mounted on, or came down from the cloud, is walked anew.
                Some(child)
                    if self.entries[child as usize].kind == found.kind
                        && self.entries[child as usize].flags & EXCLUDED
                            == self.flags_for(&found) & EXCLUDED =>
                {
                    // A folder keeps its time until it is listed itself.
                    if found.kind != IndexedKind::Directory {
                        let entry = &mut self.entries[child as usize];
                        entry.size = found.size;
                        entry.modified = found.modified;
                    }
                }
                replaced => {
                    if let Some(old) = replaced {
                        self.remove(old);
                    }
                    let path = directory.join(&found.name);
                    if let Some(child) = self.push(parent, &found)
                        && self.entries[child as usize].is_listed_folder()
                        && !found.closed
                    {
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
            let listed = match list(&path) {
                Ok(listed) => listed,
                // Unreadable: a walking search would find nothing here either. Looked at again
                // at the next start.
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound
                    ) =>
                {
                    self.entries[parent as usize].modified = 0;
                    continue;
                }
                Err(_) => {
                    self.mark_incomplete(parent);
                    continue;
                }
            };
            if !listed.complete {
                self.mark_incomplete(parent);
            }
            for found in listed.found {
                let Some(child) = self.push(parent, &found) else {
                    continue;
                };
                if self.entries[child as usize].is_listed_folder() && !found.closed {
                    pending.push((child, path.join(&found.name)));
                }
            }
        }
        Ok(())
    }

    fn mark_incomplete(&mut self, folder: EntryIndex) {
        let entry = &mut self.entries[folder as usize];
        entry.flags |= UNKNOWN;
        entry.modified = 0;
    }

    fn flags_for(&self, found: &Found) -> u8 {
        let directory = found.kind == IndexedKind::Directory;
        if directory && self.excludes(&found.name) {
            EXCLUDED
        } else if directory && found.closed {
            UNKNOWN | EXCLUDED
        } else {
            0
        }
    }

    fn push(&mut self, parent: EntryIndex, found: &Found) -> Option<EntryIndex> {
        let flags = self.flags_for(found);
        self.add(
            parent,
            &found.name,
            found.kind,
            flags,
            found.size,
            found.modified,
        )
    }

    fn excludes(&self, name: &str) -> bool {
        EXCLUDED_NAMES.contains(&name) || self.excluded.iter().any(|excluded| excluded == name)
    }

    /// Drops the folder at `path` with everything below it, so that listing its parent again
    /// walks it anew: after a rename, the same name may stand for another folder.
    pub(crate) fn forget(&mut self, path: &Path) {
        let found = path
            .parent()
            .and_then(|parent| self.covered(parent))
            .zip(path.file_name().and_then(|name| name.to_str()))
            .and_then(|(parent, name)| self.child(parent, name));
        if let Some(found) = found
            && self.entries[found as usize].kind == IndexedKind::Directory
        {
            self.remove(found);
        }
    }

    fn child(&self, parent: EntryIndex, name: &str) -> Option<EntryIndex> {
        self.children.get(&parent)?.iter().copied().find(|&child| {
            let entry = &self.entries[child as usize];
            !entry.is(REMOVED) && self.name(entry) == name
        })
    }

    /// Rebuilds the table once most of it is gone entries. Positions change.
    pub(crate) fn compact_if_sparse(&mut self) {
        if self.removed < 10_000 || self.removed < self.entries.len() / 2 {
            return;
        }
        let mut compact = Self::empty(self.root.clone(), self.excluded.clone());
        compact.entries[0] = self.entries[0];
        let mut positions = vec![0; self.entries.len()];
        for (index, entry) in self.entries.iter().enumerate().skip(1) {
            if !entry.is(REMOVED)
                && let Some(position) = compact.add(
                    positions[entry.parent as usize],
                    self.name(entry),
                    entry.kind,
                    entry.flags,
                    entry.size,
                    entry.modified,
                )
            {
                positions[index] = position;
            }
        }
        *self = compact;
    }

    fn remove(&mut self, index: EntryIndex) {
        let parent = self.entries[index as usize].parent;
        if let Some(siblings) = self.children.get_mut(&parent) {
            siblings.retain(|&sibling| sibling != index);
        }
        let mut pending = vec![index];
        while let Some(index) = pending.pop() {
            let entry = &mut self.entries[index as usize];
            self.removed += usize::from(!entry.is(REMOVED));
            entry.flags |= REMOVED;
            pending.extend(self.children.remove(&index).unwrap_or_default());
        }
    }

    /// The folder entry for `path`, when the index holds what is in it.
    pub(crate) fn covered(&self, path: &Path) -> Option<EntryIndex> {
        let mut current = 0;
        for component in path.strip_prefix(&self.root).ok()?.components() {
            let name = component.as_os_str().to_str()?;
            current = self.child(current, name)?;
            if !self.entries[current as usize].is_listed_folder() {
                return None;
            }
        }
        Some(current)
    }

    pub(crate) fn path_of(&self, mut index: EntryIndex) -> PathBuf {
        let mut names = Vec::new();
        while index != 0 {
            let entry = &self.entries[index as usize];
            names.push(self.name(entry));
            index = entry.parent;
        }
        let mut path = self.root.clone();
        path.extend(names.into_iter().rev());
        path
    }
}

#[cfg(test)]
mod tests;
