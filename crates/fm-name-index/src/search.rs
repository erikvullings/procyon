//! Looking names up.

use std::path::{Path, PathBuf};

use tokio_util::sync::CancellationToken;

use crate::table::{EntryIndex, NameIndex, NameIndexError, REMOVED, UNKNOWN};

impl NameIndex {
    /// The paths below `under` whose name holds `needle`, or `None` when the index cannot answer
    /// for that folder in full: it lies outside the root or inside an excluded folder, or holds
    /// a folder whose contents are unknown.
    ///
    /// # Errors
    /// The search was cancelled.
    pub fn search(
        &self,
        under: &Path,
        needle: &str,
        case_sensitive: bool,
        cancellation: &CancellationToken,
    ) -> Result<Option<Vec<PathBuf>>, NameIndexError> {
        let Some(scope) = self
            .covered(under)
            .filter(|&scope| !self.entries[scope as usize].is(UNKNOWN))
        else {
            return Ok(None);
        };
        let matcher = Matcher::new(needle, case_sensitive);
        // A parent precedes its children, so one pass knows what lies below the scope.
        let mut inside = vec![false; self.entries.len()];
        inside[scope as usize] = true;
        let mut matches = Vec::new();
        for (index, entry) in self.entries.iter().enumerate().skip(1) {
            if index % 4096 == 0 && cancellation.is_cancelled() {
                return Err(NameIndexError::Cancelled);
            }
            if entry.is(REMOVED) || !inside[entry.parent as usize] {
                continue;
            }
            if entry.is(UNKNOWN) {
                return Ok(None);
            }
            inside[index] = true;
            if matcher.matches(self.name(entry)) {
                matches.push(self.path_of(index as EntryIndex));
            }
        }
        Ok(Some(matches))
    }
}

/// Substring matching that does not allocate for names in ASCII, which most are.
pub(crate) struct Matcher<'a> {
    needle: &'a str,
    lowered: String,
    case_sensitive: bool,
}

impl<'a> Matcher<'a> {
    pub(crate) fn new(needle: &'a str, case_sensitive: bool) -> Self {
        Self {
            needle,
            lowered: needle.to_lowercase(),
            case_sensitive,
        }
    }

    pub(crate) fn matches(&self, name: &str) -> bool {
        if self.case_sensitive {
            name.contains(self.needle)
        } else if name.is_ascii() {
            let needle = self.lowered.as_bytes();
            needle.is_empty()
                || name
                    .as_bytes()
                    .windows(needle.len())
                    .any(|window| window.eq_ignore_ascii_case(needle))
        } else {
            name.to_lowercase().contains(&self.lowered)
        }
    }
}
