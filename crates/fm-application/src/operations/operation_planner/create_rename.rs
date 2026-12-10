//! Create-directory, create-file and (group) rename executors.
//!
//! Locks: `RenameExecutor` owns `source_fingerprint`/`destination_fingerprint`, written after the
//! rename and read when building undo evidence.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fm_domain::{EntryId, EntryKind, Location};
use fm_operations::{
    ConflictResolution, EntryFingerprint, ExecutionError, ExecutionOutcome, Operation,
    OperationExecutor, OperationPlan, OperationProgressReporter, OperationUndo, PauseToken,
    PlanItem, UndoAction, UndoPlan,
};
use fm_vfs::{EntryRef, FileSystemProvider, WriteOptions};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use super::errors::copy_stream_error;
use super::fingerprint::fingerprint;

pub(super) struct CreateDirectoryExecutor {
    pub(super) organizer: bool,
    pub(super) provider: Arc<dyn FileSystemProvider>,
    pub(super) parent: Location,
    pub(super) name: String,
    pub(super) create_intermediates: bool,
}

pub(super) struct CreateFileExecutor {
    pub(super) provider: Arc<dyn FileSystemProvider>,
    pub(super) parent: Location,
    pub(super) name: String,
    /// Bytes written into the new file (empty for a plain "new file", task 0264 otherwise).
    pub(super) content: Vec<u8>,
}

pub(super) struct RenameExecutor {
    pub(super) provider: Arc<dyn FileSystemProvider>,
    pub(super) source: Location,
    pub(super) destination: Location,
    pub(super) source_fingerprint: Mutex<Option<EntryFingerprint>>,
    pub(super) destination_fingerprint: Mutex<Option<EntryFingerprint>>,
}

/// Batch rename (task 0072 multi-rename): one [`RenameExecutor`] per source/destination pair,
/// executed as a single cancellable operation. Never falls back to copy+delete.
pub(super) struct RenameGroupExecutor {
    pub(super) renames: Vec<RenameExecutor>,
}

#[async_trait]
impl OperationExecutor for RenameExecutor {
    async fn plan(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let entry = operation
            .sources
            .first()
            .cloned()
            .ok_or_else(|| ExecutionError::Failed("rename source is missing".into()))?;
        *self
            .source_fingerprint
            .lock()
            .unwrap_or_else(|error| error.into_inner()) =
            Some(fingerprint(&self.provider, &self.source, cancellation).await?);
        Ok(OperationPlan::new(vec![PlanItem::new(entry, 0)]))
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
        let source = EntryRef {
            id: item.entry.id,
            location: self.source.clone(),
        };
        let destination = self
            .provider
            .rename(&source, &self.destination, cancellation.clone())
            .await?;
        *self
            .destination_fingerprint
            .lock()
            .unwrap_or_else(|error| error.into_inner()) =
            Some(fingerprint(&self.provider, &destination.location, cancellation).await?);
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
        let destination = self
            .destination_fingerprint
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let original_fingerprint = self
            .source_fingerprint
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        Ok(match (original_fingerprint, destination) {
            (Some(original_fingerprint), Some(current)) => OperationUndo::available(UndoPlan {
                actions: vec![UndoAction::MoveBack {
                    original: self.source.clone(),
                    original_fingerprint,
                    current,
                }],
            }),
            _ => OperationUndo::unavailable(
                fm_operations::codes::undo::NOTHING_TO_UNDO,
                "The renamed entry was not completed, so there is nothing safe to undo.",
            ),
        })
    }
}

#[async_trait]
impl OperationExecutor for RenameGroupExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        // Without what each source looked like before, a batch rename leaves no undo evidence.
        for executor in &self.renames {
            *executor
                .source_fingerprint
                .lock()
                .unwrap_or_else(|error| error.into_inner()) =
                Some(fingerprint(&executor.provider, &executor.source, cancellation).await?);
        }
        Ok(OperationPlan::new(
            self.renames
                .iter()
                .map(|executor| {
                    PlanItem::new(
                        EntryRef {
                            id: EntryId::new(),
                            location: executor.source.clone(),
                        },
                        0,
                    )
                })
                .collect(),
        ))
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
        for executor in &self.renames {
            if executor.source == item.entry.location {
                return executor
                    .execute(operation, item, resolution, progress, pause, cancellation)
                    .await;
            }
        }
        Err(ExecutionError::Failed(
            "rename plan entry is missing".into(),
        ))
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }

    async fn undo_evidence(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        let mut actions = Vec::new();
        for executor in &self.renames {
            let evidence = executor.undo_evidence(operation, cancellation).await?;
            let Some(plan) = evidence.plan else {
                return Ok(evidence);
            };
            actions.extend(plan.actions);
        }
        Ok(OperationUndo::available(UndoPlan { actions }))
    }
}

#[async_trait]
impl OperationExecutor for CreateDirectoryExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        Ok(OperationPlan::new(vec![PlanItem::new(
            EntryRef {
                id: EntryId::new(),
                location: self.parent.clone(),
            },
            0,
        )]))
    }

    async fn execute(
        &self,
        _operation: &Operation,
        _item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        _progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        if self.organizer && self.parent.provider_id.as_str() == "local" {
            crate::files::watched_folders::check_local_root(&self.parent)
                .await
                .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        }
        if !self.create_intermediates {
            self.provider
                .create_directory(&self.parent, &self.name, cancellation.clone())
                .await?;
            return Ok(ExecutionOutcome::Completed);
        }
        let mut parent = self.parent.clone();
        let components = self.name.split(['/', '\\']).collect::<Vec<_>>();
        for (index, component) in components.iter().enumerate() {
            match self
                .provider
                .create_directory(&parent, component, cancellation.clone())
                .await
            {
                Ok(created) => parent = created.location,
                Err(fm_vfs::VfsError::AlreadyExists { .. }) if index + 1 < components.len() => {
                    let location = parent
                        .join(component)
                        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                    let existing = self
                        .provider
                        .inspect(
                            &EntryRef {
                                id: EntryId::new(),
                                location,
                            },
                            cancellation.clone(),
                        )
                        .await?;
                    if existing.kind != EntryKind::Directory {
                        return Err(ExecutionError::from(fm_operations::CodedFailure::new(
                            fm_operations::codes::failure::PATH_COMPONENT_NOT_DIRECTORY,
                            "an intermediate path component is not a directory",
                        )));
                    }
                    parent = existing.location;
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(ExecutionOutcome::Completed)
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }
}

#[async_trait]
impl OperationExecutor for CreateFileExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        Ok(OperationPlan::new(vec![PlanItem::new(
            EntryRef {
                id: EntryId::new(),
                location: self.parent.clone(),
            },
            0,
        )]))
    }

    async fn execute(
        &self,
        _operation: &Operation,
        _item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        _progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let destination = self
            .parent
            .join(&self.name)
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        // Creating a file is opening a writer (which refuses to overwrite an existing entry),
        // optionally writing the initial bytes, and shutting it down - the same streaming
        // primitive `copy_file` uses, so no dedicated provider capability/method is needed.
        let mut writer = self
            .provider
            .open_write(&destination, WriteOptions::default(), cancellation.clone())
            .await?;
        if !self.content.is_empty() {
            writer
                .write_all(&self.content)
                .await
                .map_err(copy_stream_error)?;
        }
        writer.shutdown().await.map_err(copy_stream_error)?;
        drop(writer);
        Ok(ExecutionOutcome::Completed)
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }
}
