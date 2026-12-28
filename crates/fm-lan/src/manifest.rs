//! The list of what is offered, and which names are safe to write on any of the three systems.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::error::LanError;

/// The most files and folders in one offer.
pub(crate) const MAX_ENTRIES: usize = 100_000;
const MAX_DEPTH: usize = 64;
const MAX_NAME_BYTES: usize = 255;
/// How the folders holding arriving files are named.
pub(crate) const STAGING_PREFIX: &str = ".procyon-incoming-";

/// What an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EntryKind {
    /// A folder.
    Folder,
    /// A file of this many bytes.
    File {
        /// Its size.
        size: u64,
    },
}

/// One offered file or folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Names from the offered item down; never a path with separators.
    pub path: Vec<String>,
    /// File or folder.
    #[serde(flatten)]
    pub kind: EntryKind,
}

impl Entry {
    /// The path as shown to a person.
    #[must_use]
    pub fn display_path(&self) -> String {
        self.path.join("/")
    }
}

/// Everything offered, folders before what is in them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// The entries.
    pub entries: Vec<Entry>,
}

impl Manifest {
    /// The bytes of all files.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.entries
            .iter()
            .map(|entry| match entry.kind {
                EntryKind::File { size } => size,
                EntryKind::Folder => 0,
            })
            .fold(0, u64::saturating_add)
    }

    /// The names of the offered items themselves.
    #[must_use]
    pub fn top_names(&self) -> Vec<&str> {
        self.entries
            .iter()
            .filter(|entry| entry.path.len() == 1)
            .filter_map(|entry| entry.path.first().map(String::as_str))
            .collect()
    }

    /// Refuses a list that could write outside the chosen folder or twice to one place.
    pub(crate) fn validate(&self) -> Result<(), LanError> {
        if self.entries.is_empty() || self.entries.len() > MAX_ENTRIES {
            return Err(LanError::Manifest("between 1 and 100000 entries".into()));
        }
        // Compared without case, as macOS and Windows do.
        let mut seen: HashMap<String, EntryKind> = HashMap::with_capacity(self.entries.len());
        for entry in &self.entries {
            let safe = !entry.path.is_empty()
                && entry.path.len() <= MAX_DEPTH
                && entry.path.iter().all(|name| safe_name(name))
                // Partial files of other transfers live in folders with these names.
                && !entry
                    .path
                    .iter()
                    .any(|name| name.to_ascii_lowercase().starts_with(STAGING_PREFIX));
            if !safe {
                return Err(LanError::Manifest(entry.display_path()));
            }
            let key = entry.display_path().to_lowercase();
            if let Some((parent, _)) = key.rsplit_once('/')
                && seen.get(parent) != Some(&EntryKind::Folder)
            {
                return Err(LanError::Manifest(entry.display_path()));
            }
            if seen.insert(key, entry.kind).is_some() {
                return Err(LanError::Manifest(entry.display_path()));
            }
        }
        Ok(())
    }
}

/// Whether a name is one plain file name everywhere.
pub(crate) fn safe_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let device = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
        || (stem.len() == 4
            && stem.is_char_boundary(3)
            && ["COM", "LPT"]
                .iter()
                .any(|port| stem[..3].eq_ignore_ascii_case(port))
            && stem[3..].chars().all(|digit| digit.is_ascii_digit()));
    !(name.is_empty()
        || name.len() > MAX_NAME_BYTES
        || name == "."
        || name == ".."
        || name.ends_with('.')
        || name.ends_with(' ')
        || device
        || name
            .chars()
            .any(|c| c.is_control() || "/\\:*?\"<>|".contains(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &[&str]) -> Entry {
        Entry {
            path: path.iter().map(ToString::to_string).collect(),
            kind: EntryKind::File { size: 1 },
        }
    }

    fn folder(path: &[&str]) -> Entry {
        Entry {
            kind: EntryKind::Folder,
            ..file(path)
        }
    }

    fn check(entries: Vec<Entry>) -> Result<(), LanError> {
        Manifest { entries }.validate()
    }

    #[test]
    fn names_that_leave_the_folder_or_mean_a_device_are_refused() {
        for name in [
            "..",
            ".",
            "",
            "a/b",
            "a\\b",
            "C:",
            "con",
            "LPT1.txt",
            "trailing.",
            "space ",
            "a\0b",
        ] {
            assert!(check(vec![file(&[name])]).is_err(), "{name:?}");
        }
        assert!(check(vec![folder(&[".Procyon-incoming-0"])]).is_err());
        assert!(check(vec![file(&["console.txt"])]).is_ok());
        assert!(check(vec![file(&[".env"])]).is_ok());
    }

    #[test]
    fn entries_need_their_folder_first_and_may_not_repeat() {
        assert!(check(vec![folder(&["a"]), file(&["a", "b"])]).is_ok());
        assert!(check(vec![file(&["a", "b"])]).is_err());
        assert!(check(vec![file(&["a"]), file(&["a", "b"])]).is_err());
        assert!(check(vec![file(&["a"]), file(&["A"])]).is_err());
    }
}
