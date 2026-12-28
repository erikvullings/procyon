//! What the directory-tree sidebar remembers (task 0517): its mode and which folders are open.

use serde::{Deserialize, Serialize};

/// Most roots whose expansion is remembered; the oldest are forgotten.
pub const MAX_TREE_ROOTS: usize = 32;
/// Most expanded folders remembered for one root.
pub const MAX_TREE_EXPANDED: usize = 500;

/// The open folders of one tree root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeExpansion {
    /// The root's URI, or `all` for the all-locations tree.
    pub root: String,
    /// URIs of the expanded folders.
    pub uris: Vec<String>,
}

/// Directory-tree sidebar preferences.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DirectoryTreeSettings {
    /// Whether the tree lists favourites, volumes, connections and open archives.
    pub all_locations: bool,
    /// Remembered expansion, most recently changed last.
    pub expanded: Vec<TreeExpansion>,
}

impl DirectoryTreeSettings {
    /// Drops credentials from URIs and keeps the lists bounded.
    pub(crate) fn sanitize(&mut self) {
        // Names inside an encrypted folder are private, so nothing about it is kept.
        let encrypted = |uri: &str| uri.contains("vault://");
        self.expanded
            .retain(|expansion| !encrypted(&expansion.root));
        for expansion in &mut self.expanded {
            expansion.uris.retain(|uri| !encrypted(uri));
            expansion.root = super::sanitize_persisted_location(&expansion.root);
            expansion.uris.truncate(MAX_TREE_EXPANDED);
            for uri in &mut expansion.uris {
                *uri = super::sanitize_persisted_location(uri);
            }
        }
        self.expanded.retain(|expansion| !expansion.uris.is_empty());
        let excess = self.expanded.len().saturating_sub(MAX_TREE_ROOTS);
        self.expanded.drain(..excess);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_most_recent_roots_and_bounds_each() {
        let mut settings = DirectoryTreeSettings {
            all_locations: true,
            expanded: (0..MAX_TREE_ROOTS + 2)
                .map(|index| TreeExpansion {
                    root: format!("root-{index}"),
                    uris: vec!["a".to_owned(); MAX_TREE_EXPANDED + 1],
                })
                .collect(),
        };
        settings.expanded.push(TreeExpansion {
            root: "empty".to_owned(),
            uris: Vec::new(),
        });

        settings.sanitize();

        assert_eq!(settings.expanded.len(), MAX_TREE_ROOTS);
        assert_eq!(settings.expanded[0].root, "root-2");
        assert_eq!(settings.expanded[0].uris.len(), MAX_TREE_EXPANDED);
    }

    #[test]
    fn strips_credentials_from_remembered_locations() {
        let mut settings = DirectoryTreeSettings {
            all_locations: false,
            expanded: vec![TreeExpansion {
                root: "sftp://host/".to_owned(),
                uris: vec!["sftp://user:secret@host/dir".to_owned()],
            }],
        };

        settings.sanitize();

        assert!(!settings.expanded[0].uris[0].contains("secret"));
    }

    #[test]
    fn never_keeps_what_was_open_in_an_encrypted_folder() {
        let uris = [
            "vault://abc/diary",
            "archive://vault://abc/a.zip!/",
            "sftp://host/dir",
        ];
        let mut settings = DirectoryTreeSettings {
            all_locations: true,
            expanded: ["all", "vault://abc/"]
                .map(|root| TreeExpansion {
                    root: root.to_owned(),
                    uris: uris.map(str::to_owned).to_vec(),
                })
                .to_vec(),
        };

        settings.sanitize();

        assert_eq!(settings.expanded.len(), 1);
        assert_eq!(settings.expanded[0].root, "all");
        assert_eq!(settings.expanded[0].uris, ["sftp://host/dir"]);
    }
}
