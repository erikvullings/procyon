//! Undo executors, including undo guarded by a filing redo.
//!
//! Owns no locks.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_operations::{
    ConflictResolution, EntryFingerprint, ExecutionError, ExecutionOutcome, Operation,
    OperationExecutor, OperationPlan, OperationProgressReporter, OperationUndo, PauseToken,
    PlanItem, UndoAction, UndoPlan,
};
use fm_platform::PlatformAdapter;
use fm_vfs::{EntryRef, ProviderRegistry, RemoveOptions};
use tokio_util::sync::CancellationToken;

use super::create_rename::{RenameExecutor, RenameGroupExecutor};
use super::fingerprint::fingerprint_matches;

pub(super) struct UndoExecutor {
    pub(super) providers: ProviderRegistry,
    pub(super) platform: Arc<dyn PlatformAdapter>,
    pub(super) plan: UndoPlan,
}

/// Undo of a batch rename whose steps depend on one another: a chain (`1 -> 2 -> 3`), a swap or
/// cycle, or a case-only rename (task 0524). The renames are put back as a group of their own, so
/// they run in an order where no step meets an occupied name, through temporary names where needed,
/// and all or nothing.
pub(super) struct GroupUndoExecutor {
    pub(super) guard: UndoExecutor,
    pub(super) group: RenameGroupExecutor,
}

impl GroupUndoExecutor {
    /// Builds the group undo for `plan`, or `None` when its actions are not renames that depend on
    /// one another (the plain undo handles those one by one).
    pub(super) fn for_plan(
        providers: &ProviderRegistry,
        platform: &Arc<dyn PlatformAdapter>,
        plan: &UndoPlan,
    ) -> Option<Self> {
        let moves: Vec<(&Location, &EntryFingerprint)> = plan
            .actions
            .iter()
            .filter_map(|action| match action {
                UndoAction::MoveBack {
                    original, current, ..
                } => Some((original, current)),
                _ => None,
            })
            .collect();
        if moves.is_empty() || moves.len() != plan.actions.len() {
            return None;
        }
        let interlocked = moves.iter().any(|(original, current)| {
            original.uri.to_lowercase() == current.entry.location.uri.to_lowercase()
                || moves.iter().any(|(_, other)| {
                    other.entry.location != current.entry.location
                        && other.entry.location == **original
                })
        });
        if !interlocked {
            return None;
        }
        let renames = moves
            .iter()
            .map(|(original, current)| {
                Some(RenameExecutor {
                    provider: providers.resolve(&current.entry.location).ok()?,
                    source: current.entry.location.clone(),
                    destination: (*original).clone(),
                    source_fingerprint: Mutex::new(None),
                    destination_fingerprint: Mutex::new(None),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            guard: UndoExecutor {
                providers: providers.clone(),
                platform: Arc::clone(platform),
                plan: plan.clone(),
            },
            group: RenameGroupExecutor::new(renames, false),
        })
    }
}

#[async_trait]
impl OperationExecutor for GroupUndoExecutor {
    async fn plan(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let current: Vec<&Location> = self
            .guard
            .plan
            .actions
            .iter()
            .filter_map(|action| match action {
                UndoAction::MoveBack { current, .. } => Some(&current.entry.location),
                _ => None,
            })
            .collect();
        for action in &self.guard.plan.actions {
            let UndoAction::MoveBack {
                original,
                current: fingerprint,
                ..
            } = action
            else {
                continue;
            };
            self.guard
                .verify_fingerprint(fingerprint, cancellation)
                .await?;
            // A name another rename of the batch frees is fine; any other occupied name is a
            // later change that undo must not overwrite.
            let own_spelling =
                original.uri.to_lowercase() == fingerprint.entry.location.uri.to_lowercase();
            if !own_spelling && !current.contains(&original) {
                self.guard
                    .verify_original_absent(original, cancellation)
                    .await?;
            }
        }
        self.group.plan(operation, cancellation).await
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
        self.group
            .execute(operation, item, resolution, progress, pause, cancellation)
            .await
    }

    async fn cleanup_partial(&self, operation: &Operation) -> Result<(), ExecutionError> {
        self.group.cleanup_partial(operation).await
    }

    async fn undo_evidence(
        &self,
        _operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        Ok(OperationUndo::unavailable(
            fm_operations::codes::undo::UNDO_OF_UNDO,
            "Undo operations cannot themselves be undone.",
        ))
    }
}

pub(super) struct GuardedUndoExecutor {
    pub(super) guard: UndoExecutor,
    pub(super) inner: Arc<dyn OperationExecutor>,
}

#[async_trait]
impl OperationExecutor for UndoExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let mut items = Vec::with_capacity(self.plan.actions.len());
        for action in &self.plan.actions {
            match action {
                UndoAction::MoveBack {
                    original, current, ..
                } => {
                    self.verify_fingerprint(current, cancellation).await?;
                    let original_provider = self.providers.resolve(original)?;
                    let original_entry = EntryRef {
                        id: EntryId::new(),
                        location: original.clone(),
                    };
                    match original_provider
                        .inspect(&original_entry, cancellation.clone())
                        .await
                    {
                        Err(fm_vfs::VfsError::NotFound { .. }) => {}
                        Ok(_) => {
                            return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                                fm_operations::codes::failure::UNDO_PATH_OCCUPIED,
                                "The original path is occupied, so undo would overwrite a later change.",
                            )));
                        }
                        Err(error) => return Err(error.into()),
                    }
                    items.push(PlanItem::new(current.entry.clone(), 0));
                }
                UndoAction::RemoveCreated { entries } => {
                    for entry in entries {
                        self.verify_fingerprint(entry, cancellation).await?;
                    }
                    items.extend(
                        entries
                            .iter()
                            .rev()
                            .map(|entry| PlanItem::new(entry.entry.clone(), 0)),
                    );
                }
                UndoAction::CrossProviderMoveBack {
                    original,
                    current_entries,
                    ..
                } => {
                    for entry in current_entries {
                        self.verify_fingerprint(entry, cancellation).await?;
                    }
                    self.verify_original_absent(original, cancellation).await?;
                    items.extend(
                        current_entries
                            .iter()
                            .map(|entry| PlanItem::new(entry.entry.clone(), 0)),
                    );
                }
                UndoAction::RestoreTrash { original, trashed } => {
                    self.verify_fingerprint(trashed, cancellation).await?;
                    self.verify_original_absent(original, cancellation).await?;
                    items.push(PlanItem::new(trashed.entry.clone(), 0));
                }
                UndoAction::RestoreNoteRename {
                    original,
                    current,
                    rewrites,
                } => {
                    self.verify_note_rename(original, current, rewrites, cancellation)
                        .await?;
                    items.push(PlanItem::new(current.entry.clone(), 0));
                }
                UndoAction::RestoreAttributes { entry, .. } => {
                    items.push(PlanItem::new(entry.clone(), 0));
                }
                UndoAction::RestoreXmpProperties {
                    entry,
                    written,
                    previous,
                    created,
                } => {
                    crate::photos::culling_executor::restore_properties(
                        &self.providers,
                        entry,
                        written,
                        previous,
                        *created,
                        false,
                        cancellation,
                    )
                    .await?;
                    items.push(PlanItem::new(entry.clone(), 0));
                }
                UndoAction::TruncateBack { current, .. } => {
                    self.verify_fingerprint(current, cancellation).await?;
                    items.push(PlanItem::new(current.entry.clone(), 0));
                }
                UndoAction::RestoreRenamed { created, moved, .. } => {
                    self.verify_fingerprint(created, cancellation).await?;
                    self.verify_fingerprint(moved, cancellation).await?;
                    items.push(PlanItem::new(created.entry.clone(), 0));
                }
                UndoAction::RestoreContent { current, backup } => {
                    crate::media::image_metadata_edit::verify_restorable(
                        &self.providers,
                        current,
                        backup,
                        cancellation,
                    )
                    .await?;
                    items.push(PlanItem::new(current.entry.clone(), 0));
                }
            }
        }
        Ok(OperationPlan::new(items))
    }

    async fn execute(
        &self,
        _operation: &Operation,
        item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        _progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let action = self
            .plan
            .actions
            .iter()
            .find(|action| match action {
                UndoAction::MoveBack { current, .. }
                | UndoAction::RestoreNoteRename { current, .. } => {
                    current.entry.location == item.entry.location
                }
                UndoAction::RemoveCreated { entries } => entries
                    .iter()
                    .any(|entry| entry.entry.location == item.entry.location),
                UndoAction::CrossProviderMoveBack {
                    current_entries, ..
                } => current_entries
                    .iter()
                    .any(|entry| entry.entry.location == item.entry.location),
                UndoAction::RestoreTrash { trashed, .. } => {
                    trashed.entry.location == item.entry.location
                }
                UndoAction::RestoreContent { current, .. }
                | UndoAction::TruncateBack { current, .. } => {
                    current.entry.location == item.entry.location
                }
                UndoAction::RestoreRenamed { created, .. } => {
                    created.entry.location == item.entry.location
                }
                UndoAction::RestoreAttributes { entry, .. }
                | UndoAction::RestoreXmpProperties { entry, .. } => {
                    entry.location == item.entry.location
                }
            })
            .ok_or_else(|| ExecutionError::Failed("Undo plan entry is missing.".into()))?;
        match action {
            UndoAction::MoveBack {
                original, current, ..
            } => {
                self.verify_fingerprint(current, cancellation).await?;
                self.verify_original_absent(original, cancellation).await?;
                let provider = self.providers.resolve(&current.entry.location)?;
                provider
                    .rename(&current.entry, original, cancellation.clone())
                    .await?;
            }
            UndoAction::RemoveCreated { entries } => {
                let fingerprint = entries
                    .iter()
                    .find(|entry| entry.entry.location == item.entry.location)
                    .ok_or_else(|| ExecutionError::Failed("Undo fingerprint is missing.".into()))?;
                self.verify_fingerprint(fingerprint, cancellation).await?;
                let provider = self.providers.resolve(&fingerprint.entry.location)?;
                provider
                    .remove(
                        &fingerprint.entry,
                        RemoveOptions {
                            recursive: false,
                            use_trash: false,
                        },
                        cancellation.clone(),
                    )
                    .await?;
            }
            UndoAction::RestoreNoteRename {
                original,
                current,
                rewrites,
            } => {
                self.verify_note_rename(original, current, rewrites, cancellation)
                    .await?;
                crate::agent::notes::rename_executor::undo_note_rename(
                    &self.providers,
                    original,
                    &current.entry,
                    rewrites,
                    cancellation,
                )
                .await?;
            }
            UndoAction::CrossProviderMoveBack { .. } => {
                unreachable!("cross-provider undo uses the guarded move executor")
            }
            UndoAction::RestoreAttributes {
                entry,
                restore,
                applied,
            } => {
                crate::operations::attribute_change::restore_attributes(
                    &self.providers,
                    entry,
                    *restore,
                    *applied,
                    cancellation,
                )
                .await?;
            }
            UndoAction::RestoreXmpProperties {
                entry,
                written,
                previous,
                created,
            } => {
                crate::photos::culling_executor::restore_properties(
                    &self.providers,
                    entry,
                    written,
                    previous,
                    *created,
                    true,
                    cancellation,
                )
                .await?;
            }
            UndoAction::RestoreRenamed {
                created,
                moved,
                original,
            } => {
                self.verify_fingerprint(created, cancellation).await?;
                self.verify_fingerprint(moved, cancellation).await?;
                let provider = self.providers.resolve(&created.entry.location)?;
                provider
                    .remove(
                        &created.entry,
                        RemoveOptions {
                            recursive: false,
                            use_trash: false,
                        },
                        cancellation.clone(),
                    )
                    .await?;
                provider
                    .rename(&moved.entry, original, cancellation.clone())
                    .await?;
            }
            UndoAction::TruncateBack {
                current,
                original_len,
            } => {
                self.verify_fingerprint(current, cancellation).await?;
                let provider = self.providers.resolve(&current.entry.location)?;
                provider
                    .truncate(&current.entry.location, *original_len, cancellation.clone())
                    .await?;
            }
            UndoAction::RestoreContent { current, backup } => {
                crate::media::image_metadata_edit::restore_content(
                    &self.providers,
                    current,
                    backup,
                    cancellation,
                )
                .await?;
            }
            UndoAction::RestoreTrash { original, trashed } => {
                self.verify_fingerprint(trashed, cancellation).await?;
                self.verify_original_absent(original, cancellation).await?;
                let trashed_path = trashed
                    .entry
                    .location
                    .to_native_path()
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                let original_path = original
                    .to_native_path()
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                self.platform
                    .restore_from_trash(&trashed_path, &original_path)
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            }
        }
        Ok(ExecutionOutcome::Completed)
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }

    async fn undo_evidence(
        &self,
        _operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        Ok(OperationUndo::unavailable(
            fm_operations::codes::undo::UNDO_OF_UNDO,
            "Undo operations cannot themselves be undone.",
        ))
    }
}

impl UndoExecutor {
    async fn verify_fingerprint(
        &self,
        expected: &EntryFingerprint,
        cancellation: &CancellationToken,
    ) -> Result<(), ExecutionError> {
        let provider = self.providers.resolve(&expected.entry.location)?;
        let actual = provider
            .inspect(&expected.entry, cancellation.clone())
            .await
            .map_err(|error| match error {
                fm_vfs::VfsError::NotFound { .. } => {
                    ExecutionError::from(fm_operations::CodedFailure::new(
                        fm_operations::codes::failure::UNDO_OUTPUT_MISSING,
                        "The operation output is missing, so it cannot be undone safely.",
                    ))
                }
                error => error.into(),
            })?;
        if !fingerprint_matches(expected, &actual) {
            return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                fm_operations::codes::failure::UNDO_OUTPUT_CHANGED,
                "The operation output changed after completion, so it cannot be undone safely.",
            )));
        }
        if let Some(expected_hash) = &expected.content_hash {
            let reader = provider
                .open_read(
                    &EntryRef {
                        id: actual.id,
                        location: actual.location.clone(),
                    },
                    cancellation.clone(),
                )
                .await?;
            let hashes = fm_checksum::hash_stream(
                reader,
                &[fm_checksum::ChecksumAlgorithm::Blake3],
                cancellation,
            )
            .await
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            if hashes.get(fm_checksum::ChecksumAlgorithm::Blake3) != Some(expected_hash.as_str()) {
                return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                    fm_operations::codes::failure::UNDO_OUTPUT_CHANGED,
                    "The operation output content changed after completion, so it cannot be undone safely.",
                )));
            }
        }
        Ok(())
    }

    /// Nothing is put back unless every note is as the rename left it, or already holds the text
    /// from before it (an earlier undo that stopped half way).
    async fn verify_note_rename(
        &self,
        original: &Location,
        current: &EntryFingerprint,
        rewrites: &[fm_operations::RewrittenFile],
        cancellation: &CancellationToken,
    ) -> Result<(), ExecutionError> {
        if rewrites
            .iter()
            .all(|rewrite| rewrite.current.entry.location != current.entry.location)
        {
            self.verify_fingerprint(current, cancellation).await?;
        }
        for rewrite in rewrites {
            if self.holds_backup(rewrite, cancellation).await {
                continue;
            }
            self.verify_fingerprint(&rewrite.current, cancellation)
                .await?;
            crate::media::image_metadata_edit::verify_restorable(
                &self.providers,
                &rewrite.current,
                &rewrite.backup,
                cancellation,
            )
            .await?;
        }
        let provider = self.providers.resolve(original)?;
        if crate::agent::notes::name_taken(&provider, &current.entry.location, original).await {
            return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                fm_operations::codes::failure::UNDO_PATH_OCCUPIED,
                "The original path is occupied, so undo would overwrite a later change.",
            )));
        }
        Ok(())
    }

    async fn holds_backup(
        &self,
        rewrite: &fm_operations::RewrittenFile,
        cancellation: &CancellationToken,
    ) -> bool {
        let Ok(provider) = self.providers.resolve(&rewrite.backup) else {
            return false;
        };
        let read = async |entry: &EntryRef| {
            crate::media::image_metadata_edit::read_all(&provider, entry, cancellation).await
        };
        let backup = EntryRef {
            id: EntryId::new(),
            location: rewrite.backup.clone(),
        };
        matches!(
            (read(&backup).await, read(&rewrite.current.entry).await),
            (Ok(before), Ok(now)) if before == now
        )
    }

    async fn verify_original_absent(
        &self,
        original: &Location,
        cancellation: &CancellationToken,
    ) -> Result<(), ExecutionError> {
        let provider = self.providers.resolve(original)?;
        let entry = EntryRef {
            id: EntryId::new(),
            location: original.clone(),
        };
        match provider.inspect(&entry, cancellation.clone()).await {
            Err(fm_vfs::VfsError::NotFound { .. }) => Ok(()),
            Ok(_) => Err(ExecutionError::from(fm_operations::CodedFailure::new(
                fm_operations::codes::failure::UNDO_PATH_OCCUPIED,
                "The original path is occupied, so undo would overwrite a later change.",
            ))),
            Err(error) => Err(error.into()),
        }
    }
}

#[async_trait]
impl OperationExecutor for GuardedUndoExecutor {
    async fn plan(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        self.guard.plan(operation, cancellation).await?;
        self.inner.plan(operation, cancellation).await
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
        if let Some(expected) = self
            .guard
            .plan
            .actions
            .iter()
            .find_map(|action| match action {
                UndoAction::CrossProviderMoveBack {
                    current_entries, ..
                } => current_entries
                    .iter()
                    .find(|entry| entry.entry.location == item.entry.location),
                _ => None,
            })
        {
            self.guard
                .verify_fingerprint(expected, cancellation)
                .await?;
        }
        if resolution.is_some() {
            return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                fm_operations::codes::failure::UNDO_PATH_OCCUPIED,
                "Undo cannot overwrite or rename around an occupied original path.",
            )));
        }
        if let Some(original) = self
            .guard
            .plan
            .actions
            .iter()
            .find_map(|action| match action {
                UndoAction::CrossProviderMoveBack {
                    original,
                    current_root,
                    ..
                } if current_root.entry.location == item.entry.location => Some(original),
                _ => None,
            })
        {
            self.guard
                .verify_original_absent(original, cancellation)
                .await?;
        }
        match self
            .inner
            .execute(operation, item, resolution, progress, pause, cancellation)
            .await
        {
            Err(ExecutionError::Conflict(_)) => {
                Err(ExecutionError::from(fm_operations::CodedFailure::new(
                    fm_operations::codes::failure::UNDO_PATH_OCCUPIED,
                    "The original path became occupied, so undo was stopped without overwriting it.",
                )))
            }
            result => result,
        }
    }

    async fn cleanup_partial(&self, operation: &Operation) -> Result<(), ExecutionError> {
        self.inner.cleanup_partial(operation).await
    }

    async fn finish(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<Vec<fm_operations::OperationEntryError>, ExecutionError> {
        self.inner.finish(operation, cancellation).await
    }

    async fn undo_evidence(
        &self,
        _operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        Ok(OperationUndo::unavailable(
            fm_operations::codes::undo::UNDO_OF_UNDO,
            "Undo operations cannot themselves be undone.",
        ))
    }
}
