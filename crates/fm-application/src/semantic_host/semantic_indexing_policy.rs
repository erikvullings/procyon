//! Who feeds enrolled folders to the semantic worker (task 0413).
//!
//! Consent is recorded by the semantic library; indexing is a separate act. A host that owns its
//! semantic worker and models (the desktop app with managed components) wants indexing to follow
//! consent automatically: a newly included folder, a folder whose workspaces changed, an explicit
//! rescan, and every enrolled folder after the active model changes. A host that does not own a
//! worker (a browser server serving a library it merely reads, or a test) must not start any of
//! that. The policy is chosen once, when the service is built, so the host adapters stay plain
//! delegation and every host with the same configuration behaves the same.

use std::path::{Path, PathBuf};

use fm_knowledge::semantic_components::{SemanticComponentError, SemanticModelSelection};

/// Whether the service indexes enrolled folders on its own after consent or model changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SemanticIndexingPolicy {
    /// Consent is recorded only; nothing indexes until a trusted caller asks.
    #[default]
    Unmanaged,
    /// The host owns the worker and models, so indexing follows consent and model changes.
    Managed {
        /// File whose presence records a model change whose reindex has not finished, so a
        /// restart resumes it. `None` keeps nothing across restarts.
        reindex_pending_marker: Option<PathBuf>,
    },
}

impl SemanticIndexingPolicy {
    /// A managed policy that remembers an unfinished model-change reindex in `marker`.
    #[must_use]
    pub fn managed(marker: Option<PathBuf>) -> Self {
        Self::Managed {
            reindex_pending_marker: marker,
        }
    }

    /// Whether indexing follows consent and model changes.
    #[must_use]
    pub const fn is_managed(&self) -> bool {
        matches!(self, Self::Managed { .. })
    }

    /// The marker recording an unfinished model-change reindex, when one is kept.
    #[must_use]
    pub fn reindex_pending_marker(&self) -> Option<&Path> {
        match self {
            Self::Managed {
                reindex_pending_marker,
            } => reindex_pending_marker.as_deref(),
            Self::Unmanaged => None,
        }
    }
}

/// Whether a component install left a different model active than before it.
pub(crate) fn model_changed_after_install(
    previous: Option<&SemanticModelSelection>,
    active: Option<&SemanticModelSelection>,
) -> bool {
    active.is_some() && previous != active
}

/// Records that a model-change reindex is pending, so a restart resumes it.
pub(crate) fn persist_reindex_pending(marker: &Path) -> Result<(), SemanticComponentError> {
    let failed = |error: std::io::Error| SemanticComponentError::Filesystem {
        message: format!("semantic model reindex state could not be persisted: {error}"),
    };
    if let Some(parent) = marker.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    std::fs::write(marker, format!("{}\n", uuid::Uuid::new_v4())).map_err(failed)
}

#[cfg(test)]
mod tests {
    use fm_knowledge::semantic_components::{SemanticModelIdentity, SemanticProfile};

    use super::*;

    fn selection(revision: &str) -> SemanticModelSelection {
        SemanticModelSelection::new(
            SemanticProfile::EmbeddingGemma2,
            SemanticModelIdentity::new("fixture-model", revision),
        )
    }

    #[test]
    fn the_default_policy_indexes_nothing_on_its_own() {
        let policy = SemanticIndexingPolicy::default();
        assert!(!policy.is_managed());
        assert_eq!(policy.reindex_pending_marker(), None);
    }

    #[test]
    fn a_managed_policy_exposes_its_marker() {
        let policy = SemanticIndexingPolicy::managed(Some(PathBuf::from("pending")));
        assert!(policy.is_managed());
        assert_eq!(policy.reindex_pending_marker(), Some(Path::new("pending")));
    }

    #[test]
    fn only_a_newly_active_model_counts_as_a_change() {
        let first = selection("1");
        let second = selection("2");
        assert!(model_changed_after_install(None, Some(&first)));
        assert!(model_changed_after_install(Some(&first), Some(&second)));
        assert!(!model_changed_after_install(Some(&first), Some(&first)));
        assert!(!model_changed_after_install(Some(&first), None));
    }

    #[test]
    fn the_pending_marker_is_written_with_its_parent_directory() {
        let directory = tempfile::tempdir().expect("temp directory");
        let marker = directory.path().join("nested").join("reindex-pending");
        persist_reindex_pending(&marker).expect("persist");
        assert!(marker.is_file());
    }
}
