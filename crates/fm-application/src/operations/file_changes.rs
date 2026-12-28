//! What a completed operation did to the files, as events for capabilities that keep derived
//! data keyed by location (task 0432).
//!
//! The operations layer knows nothing about those capabilities. It derives [`FileChange`]s from a
//! finished operation and hands them to the [`FileChangeSink`]s registered on a
//! [`FileChangeHub`]; the photo index is one sink. Sinks never depend on the service that hosts
//! them, and a missing or failing sink never affects the operation.

use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use fm_domain::{Location, OperationId};
use fm_operations::{Operation, OperationKind, OperationState, UndoAction};

/// One effect of a completed operation on a location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileChange {
    /// The entry (and, for a folder, everything below it) no longer exists at `location`.
    Removed(Location),
    /// The entry that was at `from` is now at `to`, same content. For a folder it covers
    /// everything below it.
    Relocated { from: Location, to: Location },
    /// Annotations were written to the photo's sidecar or file (task 0428): the change keys the
    /// listing now has, and the fields written, so an index can take them over instead of
    /// seeing a foreign change.
    AnnotationsWritten(AnnotationsWritten),
}

/// What a photo annotation write-back produced (see [`FileChange::AnnotationsWritten`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AnnotationsWritten {
    /// The photo.
    pub(crate) photo: Location,
    /// The photo's change key after the write.
    pub(crate) photo_key: String,
    /// The sidecar found next to the photo after the write.
    pub(crate) sidecar: Option<Location>,
    /// The sidecar's change key after the write.
    pub(crate) sidecar_key: Option<String>,
    /// The fields written, by index field name.
    pub(crate) fields: Vec<String>,
    /// Where they were written (`sidecar`, `embedded`, `providerDescription`).
    pub(crate) target: String,
}

/// Receives the changes of completed operations.
#[async_trait]
pub(crate) trait FileChangeSink: Send + Sync {
    /// Applies `changes`. Must be idempotent: a change may be offered again.
    async fn apply(&self, changes: &[FileChange]);
}

/// The registered sinks. Registering under a name that exists replaces that sink, so a host can
/// re-register after reconfiguring.
#[derive(Default)]
pub(crate) struct FileChangeHub {
    sinks: Mutex<Vec<(&'static str, Arc<dyn FileChangeSink>)>>,
}

impl FileChangeHub {
    /// Registers (or replaces) the sink called `name`.
    pub(crate) fn register(&self, name: &'static str, sink: Arc<dyn FileChangeSink>) {
        let mut sinks = self.sinks.lock().unwrap_or_else(PoisonError::into_inner);
        match sinks.iter_mut().find(|(existing, _)| *existing == name) {
            Some(slot) => slot.1 = sink,
            None => sinks.push((name, sink)),
        }
    }

    fn sinks(&self) -> Vec<Arc<dyn FileChangeSink>> {
        self.sinks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(_, sink)| Arc::clone(sink))
            .collect()
    }

    /// Whether anything listens.
    pub(crate) fn is_empty(&self) -> bool {
        self.sinks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }

    /// Offers `changes` to every sink, in registration order.
    pub(crate) async fn publish(&self, changes: &[FileChange]) {
        if changes.is_empty() {
            return;
        }
        for sink in self.sinks() {
            sink.apply(changes).await;
        }
    }
}

/// The effects `operation` had, once it completed. Operations that did not complete change
/// nothing here: their partial effects are picked up by the next scan of the derived data.
///
/// `original` is the operation an undo reverses (looked up by the caller from history).
#[must_use]
pub(crate) fn changes_of(operation: &Operation, original: Option<&Operation>) -> Vec<FileChange> {
    if !matches!(
        operation.state,
        OperationState::Completed | OperationState::CompletedWithWarnings
    ) {
        return Vec::new();
    }
    match operation.kind {
        OperationKind::Move | OperationKind::Rename => relocations(operation, false),
        OperationKind::Delete | OperationKind::MoveToArchive => operation
            .sources
            .iter()
            .filter(|source| {
                !operation
                    .errors
                    .iter()
                    .any(|error| error.entry.location == source.location)
            })
            .map(|source| FileChange::Removed(source.location.clone()))
            .collect(),
        OperationKind::Trash => trashed(operation),
        OperationKind::Undo => original.map_or_else(Vec::new, undone),
        _ => Vec::new(),
    }
}

/// `MoveBack` actions of a move or rename say where each entry came from and where it is now.
/// With `reverse`, the same actions are read as the undo of that move: back to where it came from.
fn relocations(operation: &Operation, reverse: bool) -> Vec<FileChange> {
    let actions = operation
        .undo
        .plan
        .iter()
        .flat_map(|plan| plan.actions.iter());
    actions
        .filter_map(|action| {
            let (original, current) = match action {
                UndoAction::MoveBack {
                    original, current, ..
                }
                | UndoAction::RestoreNoteRename {
                    original, current, ..
                } => (original, &current.entry.location),
                UndoAction::CrossProviderMoveBack {
                    original,
                    current_root,
                    ..
                } => (original, &current_root.entry.location),
                _ => return None,
            };
            Some(if reverse {
                FileChange::Relocated {
                    from: current.clone(),
                    to: original.clone(),
                }
            } else {
                FileChange::Relocated {
                    from: original.clone(),
                    to: current.clone(),
                }
            })
        })
        .collect()
}

fn trashed(operation: &Operation) -> Vec<FileChange> {
    let originals: Vec<FileChange> = operation
        .undo
        .plan
        .iter()
        .flat_map(|plan| plan.actions.iter())
        .filter_map(|action| match action {
            UndoAction::RestoreTrash { original, .. } => {
                Some(FileChange::Removed(original.clone()))
            }
            _ => None,
        })
        .collect();
    if originals.is_empty() && operation.undo.plan.is_none() {
        // No evidence recorded: trust the sources minus the failures.
        return operation
            .sources
            .iter()
            .filter(|source| {
                !operation
                    .errors
                    .iter()
                    .any(|error| error.entry.location == source.location)
            })
            .map(|source| FileChange::Removed(source.location.clone()))
            .collect();
    }
    originals
}

/// What undoing `original` did: a move goes back, a copy's output is removed again. Restoring
/// deleted or trashed files is not a change to follow; the next scan finds those photos again.
fn undone(original: &Operation) -> Vec<FileChange> {
    match original.kind {
        OperationKind::Move | OperationKind::Rename => relocations(original, true),
        OperationKind::Copy | OperationKind::Duplicate => original
            .undo
            .plan
            .iter()
            .flat_map(|plan| plan.actions.iter())
            .filter_map(|action| match action {
                UndoAction::RemoveCreated { entries } => Some(
                    entries
                        .iter()
                        .map(|entry| FileChange::Removed(entry.entry.location.clone())),
                ),
                _ => None,
            })
            .flatten()
            .collect(),
        _ => Vec::new(),
    }
}

/// The id of the operation `operation` undoes, if it is an undo.
#[must_use]
pub(crate) fn undo_target(operation: &Operation) -> Option<OperationId> {
    (operation.kind == OperationKind::Undo)
        .then_some(operation.undo_of)
        .flatten()
}

#[cfg(test)]
mod tests {
    use fm_domain::{EntryId, EntryKind, ProviderId};
    use fm_operations::{
        ConflictPolicy, EntryFingerprint, OperationEntryError, OperationUndo, UndoPlan,
    };
    use fm_vfs::EntryRef;

    use super::*;

    fn at(uri: &str) -> Location {
        Location::new(ProviderId::new("local"), uri.to_owned())
    }

    fn entry(uri: &str) -> EntryRef {
        EntryRef {
            id: EntryId::new(),
            location: at(uri),
        }
    }

    fn fingerprint(uri: &str) -> EntryFingerprint {
        EntryFingerprint {
            entry: entry(uri),
            stable_id: true,
            kind: EntryKind::File,
            size: Some(1),
            modified_at: None,
            content_hash: None,
        }
    }

    fn completed(kind: OperationKind, sources: &[&str]) -> Operation {
        let mut operation = Operation::new(
            kind,
            sources.iter().map(|uri| entry(uri)).collect(),
            None,
            ConflictPolicy::Ask,
        );
        operation.state = OperationState::Completed;
        operation
    }

    #[test]
    fn a_completed_move_relocates_each_entry_the_undo_plan_names() {
        let mut operation = completed(OperationKind::Move, &["file:///a/x.jpg"]);
        operation.undo = OperationUndo::available(UndoPlan {
            actions: vec![UndoAction::MoveBack {
                original: at("file:///a/x.jpg"),
                original_fingerprint: fingerprint("file:///a/x.jpg"),
                current: fingerprint("file:///b/x.jpg"),
            }],
        });

        assert_eq!(
            changes_of(&operation, None),
            [FileChange::Relocated {
                from: at("file:///a/x.jpg"),
                to: at("file:///b/x.jpg")
            }]
        );
    }

    #[test]
    fn undoing_a_move_relocates_back() {
        let mut original = completed(OperationKind::Move, &["file:///a/x.jpg"]);
        original.undo = OperationUndo::available(UndoPlan {
            actions: vec![UndoAction::MoveBack {
                original: at("file:///a/x.jpg"),
                original_fingerprint: fingerprint("file:///a/x.jpg"),
                current: fingerprint("file:///b/x.jpg"),
            }],
        });
        let undo = completed(OperationKind::Undo, &["file:///a/x.jpg"]);

        assert_eq!(
            changes_of(&undo, Some(&original)),
            [FileChange::Relocated {
                from: at("file:///b/x.jpg"),
                to: at("file:///a/x.jpg")
            }]
        );
    }

    #[test]
    fn a_delete_removes_every_source_that_did_not_fail() {
        let mut operation = completed(
            OperationKind::Delete,
            &["file:///a/x.jpg", "file:///a/y.jpg"],
        );
        operation.state = OperationState::CompletedWithWarnings;
        operation.errors.push(OperationEntryError::new(
            entry("file:///a/y.jpg"),
            "permission denied",
        ));

        assert_eq!(
            changes_of(&operation, None),
            [FileChange::Removed(at("file:///a/x.jpg"))]
        );
    }

    #[test]
    fn a_trash_removes_the_originals_it_recorded() {
        let mut operation = completed(OperationKind::Trash, &["file:///a/x.jpg"]);
        operation.undo = OperationUndo::available(UndoPlan {
            actions: vec![UndoAction::RestoreTrash {
                original: at("file:///a/x.jpg"),
                trashed: fingerprint("file:///trash/x.jpg"),
            }],
        });

        assert_eq!(
            changes_of(&operation, None),
            [FileChange::Removed(at("file:///a/x.jpg"))]
        );
    }

    #[test]
    fn failed_cancelled_and_copy_operations_change_nothing() {
        let mut failed = completed(OperationKind::Delete, &["file:///a/x.jpg"]);
        failed.state = OperationState::Failed;
        let copy = completed(OperationKind::Copy, &["file:///a/x.jpg"]);

        assert!(changes_of(&failed, None).is_empty());
        assert!(changes_of(&copy, None).is_empty());
    }

    #[test]
    fn undoing_a_copy_removes_what_it_created() {
        let mut original = completed(OperationKind::Copy, &["file:///a/x.jpg"]);
        original.undo = OperationUndo::available(UndoPlan {
            actions: vec![UndoAction::RemoveCreated {
                entries: vec![fingerprint("file:///b/x.jpg")],
            }],
        });
        let undo = completed(OperationKind::Undo, &["file:///a/x.jpg"]);

        assert_eq!(
            changes_of(&undo, Some(&original)),
            [FileChange::Removed(at("file:///b/x.jpg"))]
        );
    }

    struct Recorder(Mutex<Vec<FileChange>>);

    #[async_trait]
    impl FileChangeSink for Recorder {
        async fn apply(&self, changes: &[FileChange]) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend_from_slice(changes);
        }
    }

    #[tokio::test]
    async fn a_sink_registered_twice_under_one_name_is_replaced() {
        let hub = FileChangeHub::default();
        let first = Arc::new(Recorder(Mutex::default()));
        let second = Arc::new(Recorder(Mutex::default()));
        hub.register("photos", Arc::clone(&first) as Arc<dyn FileChangeSink>);
        hub.register("photos", Arc::clone(&second) as Arc<dyn FileChangeSink>);

        hub.publish(&[FileChange::Removed(at("file:///a"))]).await;

        assert!(first.0.lock().unwrap().is_empty());
        assert_eq!(second.0.lock().unwrap().len(), 1);
    }
}
