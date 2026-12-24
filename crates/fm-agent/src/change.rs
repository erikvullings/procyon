//! A file change a tool or the host made, as host-only metadata (task 0367). It travels beside a
//! result and never reaches the model: the model gets the short text, the person gets the diff.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};

use similar::{ChangeTag, TextDiff};

/// Most diff text kept; a longer diff is cut with a note.
const MAX_DIFF_BYTES: usize = 24 * 1024;

/// Identity of a file's text before and after a change.
pub fn fingerprint(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// One file that changed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileChange {
    /// The file relative to the working folder, as the model named it.
    pub path: String,
    /// Fingerprint of the text before; `None` for a file that was created.
    pub before: Option<u64>,
    /// Fingerprint of the text after.
    pub after: u64,
    /// The change as a unified diff.
    pub diff: String,
    /// Lines added.
    pub added: usize,
    /// Lines removed.
    pub removed: usize,
    /// Size of the text after the change, in bytes.
    pub after_len: usize,
    /// The text before the change, kept so a checkpoint can restore it (task 0397); `None` for a
    /// file that was created. Host-only, like the rest.
    pub before_text: Option<String>,
    /// The file was removed (`apply_patch`, `*** Delete File:`): `after` is then the fingerprint of
    /// the empty text and `after_len` is 0, and a rewind puts `before_text` back.
    pub deleted: bool,
}

impl FileChange {
    /// The change from `before` (`None` when the file is new) to `after`.
    pub fn between(path: &str, before: Option<&str>, after: &str) -> Self {
        let changes = TextDiff::from_lines(before.unwrap_or(""), after);
        let (mut added, mut removed) = (0, 0);
        for change in changes.iter_all_changes() {
            match change.tag() {
                ChangeTag::Insert => added += 1,
                ChangeTag::Delete => removed += 1,
                ChangeTag::Equal => {}
            }
        }
        let mut diff = changes
            .unified_diff()
            .context_radius(3)
            .header(path, path)
            .to_string();
        if diff.len() > MAX_DIFF_BYTES {
            diff = format!(
                "{}\n… (the rest of the diff is not shown)\n",
                crate::text::truncate_to_bytes(&diff, MAX_DIFF_BYTES)
            );
        }
        Self {
            path: path.to_owned(),
            before: before.map(fingerprint),
            after: fingerprint(after),
            diff,
            added,
            removed,
            after_len: after.len(),
            before_text: before.map(str::to_owned),
            deleted: false,
        }
    }

    /// The removal of a file that held `before`: every line is shown as removed.
    pub fn deletion(path: &str, before: &str) -> Self {
        Self {
            deleted: true,
            ..Self::between(path, Some(before), "")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_diff_counts_lines_and_keeps_context() {
        let change =
            FileChange::between("a.md", Some("one\ntwo\nthree\n"), "one\nTWO\nthree\nfour\n");
        assert_eq!((change.added, change.removed), (2, 1));
        assert!(
            change.diff.starts_with("--- a.md\n+++ a.md\n"),
            "{}",
            change.diff
        );
        assert!(change.diff.contains("-two\n+TWO\n"));
        assert_eq!(change.before, Some(fingerprint("one\ntwo\nthree\n")));
        assert_eq!(change.after, fingerprint("one\nTWO\nthree\nfour\n"));
    }

    #[test]
    fn a_deleted_file_shows_every_line_removed_and_keeps_its_text() {
        let change = FileChange::deletion("old.md", "one\ntwo\n");
        assert!(change.deleted);
        assert_eq!((change.added, change.removed, change.after_len), (0, 2, 0));
        assert!(change.diff.contains("-one\n-two\n"), "{}", change.diff);
        assert_eq!(change.before, Some(fingerprint("one\ntwo\n")));
        assert_eq!(change.before_text.as_deref(), Some("one\ntwo\n"));
        assert!(!FileChange::between("a", None, "x").deleted);
    }

    #[test]
    fn a_created_file_has_no_before() {
        let change = FileChange::between("new.md", None, "x\n");
        assert_eq!((change.before, change.added, change.removed), (None, 1, 0));
    }
}
