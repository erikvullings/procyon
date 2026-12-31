//! Looking names up.

use std::path::{Path, PathBuf};

use tokio_util::sync::CancellationToken;

use crate::{EntryIndex, NameIndex, NameIndexError};

impl NameIndex {
    /// The paths below `under` whose name holds `needle`, or `None` when the index cannot answer
    /// for that folder: it lies outside the root, or inside an excluded folder.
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
        let Some(scope) = self.covered(under) else {
            return Ok(None);
        };
        let lowered = needle.to_lowercase();
        // A parent precedes its children, so one pass knows what lies below the scope.
        let mut inside = vec![false; self.entries.len()];
        inside[scope as usize] = true;
        let mut matches = Vec::new();
        for (index, entry) in self.entries.iter().enumerate().skip(1) {
            if index % 4096 == 0 && cancellation.is_cancelled() {
                return Err(NameIndexError::Cancelled);
            }
            if entry.removed || !inside[entry.parent as usize] {
                continue;
            }
            inside[index] = true;
            let hit = if case_sensitive {
                entry.name.contains(needle)
            } else {
                entry.name.to_lowercase().contains(&lowered)
            };
            if hit {
                matches.push(self.path_of(index as EntryIndex));
            }
        }
        Ok(Some(matches))
    }

    fn path_of(&self, mut index: EntryIndex) -> PathBuf {
        let mut names = Vec::new();
        while index != 0 {
            let entry = &self.entries[index as usize];
            names.push(entry.name.as_str());
            index = entry.parent;
        }
        let mut path = self.root.clone();
        path.extend(names.into_iter().rev());
        path
    }
}
