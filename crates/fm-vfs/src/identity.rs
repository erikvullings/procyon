//! What identifies a file's content without reading it (task 0500).

use chrono::{DateTime, Utc};
use fm_domain::{EntryKind, EntrySummary};

/// The facts that change when a file's content does, as one cheap request answers them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileIdentity {
    /// Whether this is a file, a directory or a symlink.
    pub kind: EntryKind,
    /// Size in bytes, when known.
    pub size: Option<u64>,
    /// Last modification time, when reported.
    pub modified_at: Option<DateTime<Utc>>,
    /// The provider's content revision (`ETag`, `cTag`, content hash), when it keeps one.
    pub revision: Option<String>,
}

impl FileIdentity {
    /// The identity `summary` gives, with the provider's `revision`.
    #[must_use]
    pub fn new(summary: &EntrySummary, revision: Option<String>) -> Self {
        Self {
            kind: summary.kind,
            size: summary.size,
            modified_at: summary.modified_at,
            revision,
        }
    }
}
