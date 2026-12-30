//! [`FilingGuard`] and the move executor: in-place rename, or copy-then-delete.
//!
//! Locks: `MoveExecutor` owns `fallback` (whether copy-then-delete ran) and the
//! `source_fingerprint`/`destination_fingerprint` undo evidence; the inner copy keeps its own.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fm_domain::{EntryId, EntryKind, Location};
use fm_operations::{
    ConflictResolution, EntryFingerprint, ExecutionError, ExecutionOutcome, Operation,
    OperationEntryError, OperationExecutor, OperationPlan, OperationProgressReporter,
    OperationUndo, PauseToken, PlanItem, UndoAction, UndoPlan, codes::entry_error,
};
use fm_transport_dto::SymlinkPolicyDto;
use fm_vfs::{EntryRef, FileSystemProvider, ListOptions, ProviderCapabilities, RemoveOptions};
use tokio_util::sync::CancellationToken;

use super::conflicts::{conflict_error, effective_resolution, resolution_by_comparison};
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
    /// Fallback mode: source directories whose copy was published, in plan order. Removed
    /// bottom-up at `finish`, and only when empty (task 0491).
    pub(super) published_directories: Mutex<Vec<EntryRef>>,
    /// Fallback mode: some source item was kept because it was not published (skipped, failed
    /// verification) or could not be removed; the move is then not undoable as a whole.
    pub(super) left_behind: AtomicBool,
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

    /// Removes one source item after its copy was published (task 0491). Files and links go at
    /// once; directories wait until `finish`, when their children have been handled. A provider
    /// that can only trash (OneDrive) trashes instead of deleting.
    async fn remove_published_source(
        &self,
        item: &PlanItem,
        cancellation: &CancellationToken,
    ) -> Result<(), ExecutionError> {
        let is_directory = self
            .copy
            .planned
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&item.entry.location.uri)
            .is_some_and(|planned| planned.kind == EntryKind::Directory);
        if is_directory {
            self.published_directories
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(item.entry.clone());
            return Ok(());
        }
        self.remove_source_entry(&item.entry, cancellation).await
    }

    /// Size and modification time of a source file, to notice a change during its copy. `None`
    /// for anything else: a directory's time changes as its children are moved out.
    async fn revision(
        &self,
        entry: &EntryRef,
        cancellation: &CancellationToken,
    ) -> Option<(Option<u64>, Option<chrono::DateTime<chrono::Utc>>)> {
        self.source_provider
            .inspect(entry, cancellation.clone())
            .await
            .ok()
            .filter(|summary| summary.kind == EntryKind::File)
            .map(|summary| (summary.size, summary.modified_at))
    }

    async fn remove_source_entry(
        &self,
        entry: &EntryRef,
        cancellation: &CancellationToken,
    ) -> Result<(), ExecutionError> {
        let capabilities = self.source_provider.capabilities_for(&entry.location)?;
        let use_trash = !capabilities.contains(ProviderCapabilities::DELETE)
            && capabilities.contains(ProviderCapabilities::TRASH);
        self.source_provider
            .remove(
                entry,
                RemoveOptions {
                    recursive: false,
                    use_trash,
                },
                cancellation.clone(),
            )
            .await?;
        Ok(())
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

/// Whether `warning` says the copy lacks something the source still has, in which case the move
/// keeps the source. A metadata warning is reworded to say so.
fn keeps_source(warning: &mut OperationEntryError) -> bool {
    match warning.code.as_deref() {
        Some(entry_error::METADATA_NOT_KEPT) => {
            warning.code = Some(entry_error::METADATA_NOT_KEPT_SOURCE_KEPT.into());
            warning.message.push_str(". The source was not removed.");
            true
        }
        Some(entry_error::MODIFIED_TIME_NOT_KEPT) => {
            warning.code = Some(entry_error::MODIFIED_TIME_NOT_KEPT_SOURCE_KEPT.into());
            warning.message.push_str(". The source was not removed.");
            true
        }
        Some(entry_error::SOURCE_KEPT_UNVERIFIED) => true,
        _ => false,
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
        // A followed link would plan files outside the moved tree, and a move removes what it
        // copied (task 0491).
        if !same_filesystem && self.copy.symlink_policy == SymlinkPolicyDto::CopyTarget {
            return Err(ExecutionError::Failed(
                "A move to another volume cannot follow symbolic links.".into(),
            ));
        }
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
            let before = self.revision(&item.entry, cancellation).await;
            let outcome = self
                .copy
                .execute(operation, item, resolution, progress, pause, cancellation)
                .await;
            return match outcome {
                Ok(
                    outcome @ (ExecutionOutcome::Completed
                    | ExecutionOutcome::CompletedWithWarnings(_)),
                ) => {
                    // The copy exists. A source that then cannot be removed stays as a
                    // duplicate, reported as a warning, not as a failed item.
                    let mut outcome = outcome;
                    if let ExecutionOutcome::CompletedWithWarnings(warnings) = &mut outcome {
                        // Removing the source would lose what the copy lacks.
                        let mut kept = false;
                        for warning in warnings {
                            kept |= keeps_source(warning);
                        }
                        if kept {
                            self.left_behind.store(true, Ordering::Release);
                            return Ok(outcome);
                        }
                    }
                    let removed = if before == self.revision(&item.entry, cancellation).await {
                        self.remove_published_source(item, cancellation).await
                    } else {
                        Err(ExecutionError::Failed(
                            "the source changed while it was copied, so it was kept".into(),
                        ))
                    };
                    match removed {
                        Ok(()) => Ok(outcome),
                        Err(error) => {
                            self.left_behind.store(true, Ordering::Release);
                            Ok(ExecutionOutcome::CompletedWithWarnings(vec![
                                super::errors::execution_entry_error(item.entry.clone(), &error),
                            ]))
                        }
                    }
                }
                other => {
                    // Skipped or failed: nothing was published, so the source stays.
                    self.left_behind.store(true, Ordering::Release);
                    other
                }
            };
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
            let resolution =
                resolution_by_comparison(operation.conflict_policy, resolution, &source, &existing);
            let effective = effective_resolution(operation.conflict_policy, resolution);
            if matches!(
                effective,
                Some(ConflictResolution::Overwrite | ConflictResolution::RenameExisting)
            ) {
                self.copy
                    .aliases
                    .ensure_distinct(
                        self.source_provider.as_ref(),
                        &item.entry,
                        self.destination_provider.as_ref(),
                        &destination,
                        cancellation,
                    )
                    .await?;
            }
            match effective {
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
                Some(ConflictResolution::RenameExisting) => {
                    self.copy
                        .rename_existing(&destination_entry, cancellation)
                        .await?;
                    self.copy.replaced_existing.store(true, Ordering::Release);
                }
                Some(ConflictResolution::Resume) => {
                    return Err(ExecutionError::Failed(
                        "resuming a file is only available for copy".into(),
                    ));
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
    ) -> Result<Vec<OperationEntryError>, ExecutionError> {
        if !*self.fallback.lock().unwrap_or_else(|e| e.into_inner()) {
            return Ok(Vec::new());
        }
        let mut warnings = self.copy.finish(operation, cancellation).await?;
        // A folder whose metadata its copy lacks stays, and with it the folders around it.
        let kept: Vec<Location> = warnings
            .iter_mut()
            .filter_map(|warning| keeps_source(warning).then(|| warning.entry.location.clone()))
            .collect();
        if !kept.is_empty() {
            self.left_behind.store(true, Ordering::Release);
        }
        if cancellation.is_cancelled() {
            return Ok(warnings);
        }
        // Task 0491: files were removed one by one as they were published. What is left is the
        // directories, removed bottom-up and only while empty, so anything not published stays.
        let directories = std::mem::take(
            &mut *self
                .published_directories
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        for directory in directories.iter().rev() {
            if cancellation.is_cancelled() {
                return Ok(warnings);
            }
            // Only an empty directory goes: trashing one (trash-only providers) would take
            // unpublished children with it, and deleting a non-empty one must never happen.
            if kept.contains(&directory.location) {
                continue;
            }
            let empty = self
                .source_provider
                .list(
                    &directory.location,
                    ListOptions {
                        page_size: 1,
                        continuation_token: None,
                    },
                    cancellation.clone(),
                )
                .await
                .is_ok_and(|page| page.entries.is_empty());
            if !empty
                || self
                    .remove_source_entry(directory, cancellation)
                    .await
                    .is_err()
            {
                self.left_behind.store(true, Ordering::Release);
            }
        }
        Ok(warnings)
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
        if self.left_behind.load(Ordering::Acquire) {
            return Ok(OperationUndo::unavailable(
                fm_operations::codes::undo::NOTHING_TO_UNDO,
                "Some items stayed at the source, so the move cannot be undone as a whole.",
            ));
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
