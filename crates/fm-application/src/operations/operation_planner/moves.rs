//! [`FilingGuard`] and the move executor: in-place rename, or copy-then-delete.
//!
//! Locks: `MoveExecutor` owns `fallback` (whether copy-then-delete ran) and the
//! `source_fingerprint`/`destination_fingerprint` undo evidence; the inner copy keeps its own.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fm_domain::{EntryId, EntryKind, Location};
use fm_operations::{
    ConflictResolution, EntryFingerprint, ExecutionError, ExecutionOutcome, Operation,
    OperationExecutor, OperationPlan, OperationProgressReporter, OperationUndo, PauseToken,
    PlanItem, UndoAction, UndoPlan,
};
use fm_vfs::{EntryRef, FileSystemProvider, RemoveOptions};
use tokio_util::sync::CancellationToken;

use super::conflicts::{conflict_error, effective_resolution};
use super::copy::CopyExecutor;
use super::fingerprint::fingerprint;
use super::transfer_plan::{MoveStrategy, TransferPlan};

/// The file version and destination identity approved for a standing move.
#[derive(Clone)]
pub(crate) enum FilingGuard {
    CreateDirectory,
    Move {
        source_id: EntryId,
        size: Option<u64>,
        modified: Option<chrono::DateTime<chrono::Utc>>,
        destination_id: EntryId,
    },
}

pub(super) struct MoveExecutor {
    pub(super) filing: Option<FilingGuard>,
    pub(super) source: Location,
    pub(super) source_provider: Arc<dyn FileSystemProvider>,
    pub(super) destination_provider: Arc<dyn FileSystemProvider>,
    pub(super) destination_directory: Location,
    pub(super) copy: CopyExecutor,
    pub(super) fallback: Mutex<bool>,
    pub(super) force_fallback: bool,
    pub(super) transfer: TransferPlan,
    pub(super) source_fingerprint: Mutex<Option<EntryFingerprint>>,
    pub(super) destination_fingerprint: Mutex<Option<EntryFingerprint>>,
}

impl MoveExecutor {
    async fn rename_item(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: &CancellationToken,
    ) -> Result<EntryRef, ExecutionError> {
        #[cfg(any(target_os = "linux", target_vendor = "apple", windows))]
        if let Some(FilingGuard::Move {
            source_id,
            size,
            modified,
            destination_id,
        }) = &self.filing
            && source.location.provider_id.as_str() == "local"
        {
            if cancellation.is_cancelled() {
                return Err(fm_vfs::VfsError::Cancelled.into());
            }
            let source = EntryRef {
                id: *source_id,
                location: source.location.clone(),
            };
            let (destination, directory_id, size, modified) =
                (destination.clone(), *destination_id, *size, *modified);
            return tokio::task::spawn_blocking(move || {
                fm_vfs_local::rename_for_filing(&source, &destination, directory_id, size, modified)
            })
            .await
            .map_err(|error| ExecutionError::Failed(error.to_string()))?
            .map_err(Into::into);
        }
        if self.filing.is_some() {
            return Ok(self
                .source_provider
                .rename_exclusive(source, destination, cancellation.clone())
                .await?);
        }
        Ok(self
            .source_provider
            .rename(source, destination, cancellation.clone())
            .await?)
    }

    async fn verify_filing(&self, cancellation: &CancellationToken) -> Result<(), ExecutionError> {
        let Some(FilingGuard::Move {
            source_id,
            size,
            modified,
            destination_id,
        }) = &self.filing
        else {
            return Ok(());
        };
        if self.source.provider_id.as_str() == "local" {
            let parent = self
                .source
                .parent()
                .map_err(|error| ExecutionError::Failed(error.to_string()))?
                .ok_or_else(|| ExecutionError::Failed("The filing source has no parent.".into()))?;
            for directory in [&parent, &self.destination_directory] {
                crate::files::watched_folders::check_local_root(directory)
                    .await
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            }
        }
        let source = self
            .source_provider
            .inspect(
                &EntryRef {
                    location: self.source.clone(),
                    id: *source_id,
                },
                cancellation.clone(),
            )
            .await?;
        let destination = self
            .destination_provider
            .inspect(
                &EntryRef {
                    location: self.destination_directory.clone(),
                    id: *destination_id,
                },
                cancellation.clone(),
            )
            .await?;
        if source.kind != EntryKind::File
            || source.id != *source_id
            || source.size != *size
            || source.modified_at != *modified
            || destination.kind != EntryKind::Directory
            || destination.id != *destination_id
        {
            return Err(ExecutionError::Failed(
                "The file or filing destination changed.".into(),
            ));
        }
        Ok(())
    }
}

#[async_trait]
impl OperationExecutor for MoveExecutor {
    async fn plan(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        self.verify_filing(cancellation).await?;
        let source = EntryRef {
            id: EntryId::new(),
            location: self.source.clone(),
        };
        *self
            .source_fingerprint
            .lock()
            .unwrap_or_else(|error| error.into_inner()) =
            Some(fingerprint(&self.source_provider, &self.source, cancellation).await?);
        let name = source
            .location
            .name()
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        let destination = self
            .destination_directory
            .join(&name)
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        // Same-entry and descendant checks only apply within one provider namespace.
        // Cross-provider moves are disjoint by construction and use the copy-then-delete path.
        if source.location.provider_id == destination.provider_id {
            fm_operations::validate_paths(&source.location, &destination, cfg!(not(windows)))
                .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        }
        // Task 0108: the planner already decided, from both sides'
        // `TransferCapabilities`, whether a server-native rename is even
        // conceivable — crucially this is *endpoint* identity, so two
        // different SFTP/FTP connections of the same provider type never
        // qualify. `same_filesystem` then remains the final authority, which
        // is what preserves the local provider's cross-volume semantics
        // unchanged (a local rename still fails across devices).
        let same_filesystem = !self.force_fallback
            && self.transfer.move_strategy == MoveStrategy::ServerSideMove
            && self
                .source_provider
                .same_filesystem(&source, &self.destination_directory, cancellation.clone())
                .await?;
        if self.filing.is_some() && !same_filesystem {
            return Err(ExecutionError::Failed(
                "Automatic filing requires a destination on the same filesystem.".into(),
            ));
        }
        *self.fallback.lock().unwrap_or_else(|e| e.into_inner()) = !same_filesystem;
        if same_filesystem {
            Ok(OperationPlan::new(vec![PlanItem::new(source, 0)]))
        } else {
            self.copy.plan(operation, cancellation).await
        }
    }

    async fn execute(
        &self,
        operation: &Operation,
        item: &PlanItem,
        resolution: Option<ConflictResolution>,
        progress: &dyn OperationProgressReporter,
        pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        self.verify_filing(cancellation).await?;
        if *self.fallback.lock().unwrap_or_else(|e| e.into_inner()) {
            return self
                .copy
                .execute(operation, item, resolution, progress, pause, cancellation)
                .await;
        }
        let name = item
            .entry
            .location
            .name()
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        let mut destination = self
            .destination_directory
            .join(&name)
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        let destination_entry = EntryRef {
            id: EntryId::new(),
            location: destination.clone(),
        };
        if let Ok(existing) = self
            .destination_provider
            .inspect(&destination_entry, cancellation.clone())
            .await
        {
            if self.filing.is_some() {
                return Err(ExecutionError::Failed(
                    "A file with this name already exists at the filing destination.".into(),
                ));
            }
            let source = self
                .source_provider
                .inspect(&item.entry, cancellation.clone())
                .await?;
            if source.kind != existing.kind {
                return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                    fm_operations::codes::failure::KIND_MISMATCH,
                    "a file and directory cannot replace one another",
                )));
            }
            match effective_resolution(operation.conflict_policy, resolution) {
                None => return Err(conflict_error(&source, &existing)),
                Some(ConflictResolution::Skip) => return Ok(ExecutionOutcome::Skipped),
                Some(ConflictResolution::Overwrite) => {
                    self.copy.replaced_existing.store(true, Ordering::Release);
                    self.destination_provider
                        .remove(
                            &destination_entry,
                            RemoveOptions {
                                recursive: existing.kind == EntryKind::Directory,
                                use_trash: false,
                            },
                            cancellation.clone(),
                        )
                        .await?;
                }
                Some(ConflictResolution::RenameNew) => {
                    destination = self
                        .copy
                        .next_copy_destination(&destination, cancellation)
                        .await?;
                }
            }
        }
        let moved = self
            .rename_item(&item.entry, &destination, cancellation)
            .await?;
        *self
            .destination_fingerprint
            .lock()
            .unwrap_or_else(|error| error.into_inner()) =
            Some(fingerprint(&self.destination_provider, &moved.location, cancellation).await?);
        Ok(ExecutionOutcome::Completed)
    }

    async fn expand(
        &self,
        operation: &Operation,
        item: &PlanItem,
        cancellation: &CancellationToken,
    ) -> Result<Vec<PlanItem>, ExecutionError> {
        if *self
            .fallback
            .lock()
            .unwrap_or_else(|error| error.into_inner())
        {
            self.copy.expand(operation, item, cancellation).await
        } else {
            Ok(Vec::new())
        }
    }

    async fn cleanup_partial(&self, operation: &Operation) -> Result<(), ExecutionError> {
        self.copy.cleanup_partial(operation).await
    }

    async fn finish(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<(), ExecutionError> {
        if !*self.fallback.lock().unwrap_or_else(|e| e.into_inner()) {
            return Ok(());
        }
        self.copy.finish(operation, cancellation).await?;
        if cancellation.is_cancelled() {
            return Ok(());
        }
        let source = EntryRef {
            id: EntryId::new(),
            location: self.source.clone(),
        };
        let Some(destination) = self
            .copy
            .completed_root_destination
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        else {
            return Ok(());
        };
        self.destination_provider
            .inspect(
                &EntryRef {
                    id: EntryId::new(),
                    location: destination,
                },
                cancellation.clone(),
            )
            .await?;
        self.source_provider
            .remove(
                &source,
                RemoveOptions {
                    recursive: true,
                    use_trash: false,
                },
                cancellation.clone(),
            )
            .await?;
        Ok(())
    }

    async fn undo_evidence(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        let original_fingerprint = self
            .source_fingerprint
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let Some(original_fingerprint) = original_fingerprint else {
            return Ok(OperationUndo::unavailable(
                fm_operations::codes::undo::MOVE_EVIDENCE_MISSING,
                "The move did not retain its original source fingerprint.",
            ));
        };
        if !*self
            .fallback
            .lock()
            .unwrap_or_else(|error| error.into_inner())
        {
            let current = self
                .destination_fingerprint
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            return Ok(match current {
                Some(current) => OperationUndo::available(UndoPlan {
                    actions: vec![UndoAction::MoveBack {
                        original: self.source.clone(),
                        original_fingerprint,
                        current,
                    }],
                }),
                None => OperationUndo::unavailable(
                    fm_operations::codes::undo::NOTHING_TO_UNDO,
                    "The move destination was not completed, so there is nothing safe to undo.",
                ),
            });
        }
        let copy_evidence = self.copy.undo_evidence(operation, cancellation).await?;
        let Some(copy_plan) = copy_evidence.plan else {
            return Ok(copy_evidence);
        };
        let current_entries = copy_plan
            .actions
            .into_iter()
            .flat_map(|action| match action {
                UndoAction::RemoveCreated { entries } => entries,
                _ => Vec::new(),
            })
            .collect::<Vec<_>>();
        let current_root_location = self
            .copy
            .completed_root_destination
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
            .ok_or_else(|| ExecutionError::Failed("move destination evidence is missing".into()))?;
        if self.source.name().ok() != current_root_location.name().ok() {
            return Ok(OperationUndo::unavailable(
                fm_operations::codes::undo::COLLISION_RENAMED,
                "A collision changed the moved entry name, so cross-provider undo is unavailable.",
            ));
        }
        let current_root = current_entries
            .iter()
            .find(|entry| entry.entry.location == current_root_location)
            .cloned()
            .ok_or_else(|| ExecutionError::Failed("move root fingerprint is missing".into()))?;
        Ok(OperationUndo::available(UndoPlan {
            actions: vec![UndoAction::CrossProviderMoveBack {
                original: self.source.clone(),
                original_fingerprint,
                current_root,
                current_entries,
            }],
        }))
    }
}
