//! Create-directory, create-file and (group) rename executors.
//!
//! Locks: `RenameExecutor` owns `source_fingerprint`/`destination_fingerprint`, written after the
//! rename and read when building undo evidence.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fm_domain::{EntryId, EntryKind, Location};
use fm_operations::{
    ConflictResolution, EntryFingerprint, ExecutionError, ExecutionOutcome, Operation,
    OperationEntryError, OperationExecutor, OperationPlan, OperationProgressReporter,
    OperationUndo, PauseToken, PlanItem, UndoAction, UndoPlan,
};
use fm_vfs::{EntryRef, FileSystemProvider, WriteOptions};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use super::errors::copy_stream_error;
use super::fingerprint::fingerprint;
use super::rename_plan::{
    NameRules, RenameProblem, RenameRequest, RenameStep, StepKind, plan_batch,
};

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
///
/// Task 0524: the batch is validated and ordered before anything runs (chains tail first, cycles
/// and case-only renames through a temporary name), and it is all or nothing: when a step fails the
/// completed ones are undone in reverse order.
pub(super) struct RenameGroupExecutor {
    pub(super) renames: Vec<RenameExecutor>,
    pub(super) run: Mutex<GroupRun>,
    /// Keep the renames that succeeded when another fails (task 0524's "allow partial").
    allow_partial: bool,
}

impl RenameGroupExecutor {
    pub(super) fn new(renames: Vec<RenameExecutor>, allow_partial: bool) -> Self {
        Self {
            renames,
            run: Mutex::new(GroupRun::default()),
            allow_partial,
        }
    }
}

/// What a batch has done so far; reset by every `plan`.
#[derive(Default)]
pub(super) struct GroupRun {
    /// The step behind each plan item.
    steps: HashMap<EntryId, RenameStep>,
    /// Temporary names in use, by rename index.
    temporaries: HashMap<usize, Location>,
    /// Completed provider renames as `(index, from, to)`, for rolling back.
    completed: Vec<(usize, Location, Location)>,
    /// A step failed and the completed ones were rolled back: later steps do not run.
    rolled_back: bool,
}

impl RenameGroupExecutor {
    fn name_rules(&self) -> NameRules {
        NameRules {
            windows: cfg!(windows)
                && self
                    .renames
                    .first()
                    .is_some_and(|rename| rename.source.provider_id.as_str() == "local"),
        }
    }

    /// Checks the batch against the names that exist outside it and orders it.
    async fn plan_steps(
        &self,
        cancellation: &CancellationToken,
    ) -> Result<Vec<RenameStep>, ExecutionError> {
        let requests = self
            .renames
            .iter()
            .map(|rename| {
                Ok(RenameRequest {
                    source: rename.source.uri.clone(),
                    target: rename.destination.uri.clone(),
                    target_name: rename
                        .destination
                        .name()
                        .map_err(|error| ExecutionError::Failed(error.to_string()))?,
                })
            })
            .collect::<Result<Vec<_>, ExecutionError>>()?;
        let steps = plan_batch(&requests, self.name_rules()).map_err(|problems| {
            ExecutionError::Failed(describe_problems(&self.renames, &problems))
        })?;
        // A target that exists and is not itself being renamed away would be overwritten.
        let sources: HashSet<&str> = requests.iter().map(|r| r.source.as_str()).collect();
        for (rename, request) in self.renames.iter().zip(&requests) {
            let same_name = request.source.to_lowercase() == request.target.to_lowercase();
            if request.source == request.target
                || same_name
                || sources.contains(request.target.as_str())
            {
                continue;
            }
            let entry = EntryRef {
                id: EntryId::new(),
                location: rename.destination.clone(),
            };
            match rename.provider.inspect(&entry, cancellation.clone()).await {
                Err(fm_vfs::VfsError::NotFound { .. }) => {}
                Ok(_) => {
                    return Err(ExecutionError::Failed(format!(
                        "\"{}\" already exists, so the rename would overwrite it",
                        request.target_name
                    )));
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(steps)
    }

    /// Undoes the completed renames, newest first, best effort; later steps then refuse to run.
    async fn roll_back(&self) {
        let completed = {
            let mut run = self.run.lock().unwrap_or_else(|error| error.into_inner());
            run.rolled_back = true;
            std::mem::take(&mut run.completed)
        };
        for (index, from, to) in completed.into_iter().rev() {
            let entry = EntryRef {
                id: EntryId::new(),
                location: to,
            };
            let _ = self.renames[index]
                .provider
                .rename(&entry, &from, CancellationToken::new())
                .await;
        }
    }
}

/// A readable sentence for the problems of a batch.
fn describe_problems(renames: &[RenameExecutor], problems: &[RenameProblem]) -> String {
    let name_of = |index: usize| {
        renames[index]
            .destination
            .name()
            .unwrap_or_else(|_| renames[index].destination.uri.clone())
    };
    problems
        .iter()
        .map(|problem| match problem {
            RenameProblem::DuplicateTarget { index, other } => format!(
                "items {} and {} would both be named \"{}\"",
                other + 1,
                index + 1,
                name_of(*index)
            ),
            RenameProblem::InvalidName { index, reason } => {
                format!("\"{}\" is not a valid name ({reason:?})", name_of(*index))
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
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
        let steps = self.plan_steps(cancellation).await?;
        let mut run = GroupRun::default();
        let mut items = Vec::with_capacity(steps.len());
        for step in steps {
            let id = EntryId::new();
            run.steps.insert(id, step);
            items.push(PlanItem::new(
                EntryRef {
                    id,
                    location: self.renames[step.index].source.clone(),
                },
                0,
            ));
        }
        *self.run.lock().unwrap_or_else(|error| error.into_inner()) = run;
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
        let (step, from, to) = {
            let run = self.run.lock().unwrap_or_else(|error| error.into_inner());
            if run.rolled_back {
                return Err(ExecutionError::Failed(
                    "an earlier rename failed and the batch was rolled back".into(),
                ));
            }
            let step = *run
                .steps
                .get(&item.entry.id)
                .ok_or_else(|| ExecutionError::Failed("rename plan entry is missing".into()))?;
            let rename = &self.renames[step.index];
            let temporary = run.temporaries.get(&step.index).cloned();
            let (from, to) = match step.kind {
                StepKind::Direct => (rename.source.clone(), Some(rename.destination.clone())),
                StepKind::ToTemp => (rename.source.clone(), None),
                StepKind::FromTemp => (
                    temporary.ok_or_else(|| {
                        ExecutionError::Failed("temporary rename name is missing".into())
                    })?,
                    Some(rename.destination.clone()),
                ),
            };
            (step, from, to)
        };
        let rename = &self.renames[step.index];
        let to = match to {
            Some(to) => to,
            None => {
                let parent =
                    rename.source.parent().ok().flatten().ok_or_else(|| {
                        ExecutionError::Failed("rename source has no folder".into())
                    })?;
                parent
                    .join(&format!(".procyon-rename-{}", EntryId::new()))
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?
            }
        };
        let source = EntryRef {
            id: item.entry.id,
            location: from.clone(),
        };
        let renamed = match rename
            .provider
            .rename(&source, &to, cancellation.clone())
            .await
        {
            Ok(renamed) => renamed,
            Err(error) => {
                if self.allow_partial {
                    // Never leave a file under a temporary name.
                    if step.kind == StepKind::FromTemp {
                        let _ = rename
                            .provider
                            .rename(&source, &rename.source, CancellationToken::new())
                            .await;
                    }
                    // The batch goes on and the failure is reported with the finished renames.
                    let name = rename
                        .source
                        .name()
                        .unwrap_or_else(|_| rename.source.uri.clone());
                    return Ok(ExecutionOutcome::CompletedWithWarnings(vec![
                        OperationEntryError::new(
                            item.entry.clone(),
                            format!("{name} was not renamed: {error}."),
                        )
                        .with_param("name", name)
                        .with_param("detail", error.to_string()),
                    ]));
                }
                self.roll_back().await;
                return Err(error.into());
            }
        };
        {
            let mut run = self.run.lock().unwrap_or_else(|error| error.into_inner());
            run.completed.push((step.index, from, to.clone()));
            if step.kind == StepKind::ToTemp {
                run.temporaries.insert(step.index, to);
            }
        }
        if step.kind != StepKind::ToTemp {
            // Evidence for undo; a failure here must not undo a rename that happened.
            if let Ok(fingerprint) =
                fingerprint(&rename.provider, &renamed.location, cancellation).await
            {
                *rename
                    .destination_fingerprint
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) = Some(fingerprint);
            }
        }
        Ok(ExecutionOutcome::Completed)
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
            // An unchanged name did nothing, so there is nothing to undo for it.
            if executor.source == executor.destination {
                continue;
            }
            // A rename the partial batch could not do has nothing to undo.
            if self.allow_partial
                && executor
                    .destination_fingerprint
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .is_none()
            {
                continue;
            }
            let evidence = executor.undo_evidence(operation, cancellation).await?;
            let Some(plan) = evidence.plan else {
                return Ok(evidence);
            };
            actions.extend(plan.actions);
        }
        if actions.is_empty() {
            return Ok(OperationUndo::unavailable(
                fm_operations::codes::undo::NOTHING_TO_UNDO,
                "No rename was completed, so there is nothing to undo.",
            ));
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
