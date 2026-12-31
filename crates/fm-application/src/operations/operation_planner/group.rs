//! Multi-source copy, move and duplicate executors.
//!
//! Locks: copy and move groups own `stale_sources` (sources that changed since planning); the
//! grouped executors keep their own locks.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use fm_domain::EntryId;
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationExecutor,
    OperationPlan, OperationProgressReporter, OperationUndo, PauseToken, PlanItem, UndoPlan,
};
use fm_vfs::EntryRef;
use tokio_util::sync::CancellationToken;

use super::capacity::verify_capacity;
use super::copy::CopyExecutor;
use super::moves::MoveExecutor;

pub(super) struct CopyGroupExecutor {
    pub(super) copies: Vec<CopyExecutor>,
    pub(super) stale_sources: Mutex<HashMap<String, EntryRef>>,
}

pub(super) struct MoveGroupExecutor {
    pub(super) moves: Vec<MoveExecutor>,
    pub(super) stale_sources: Mutex<HashMap<String, EntryRef>>,
}

pub(super) struct DuplicateExecutor {
    pub(super) copies: Vec<CopyExecutor>,
}

#[async_trait]
impl OperationExecutor for CopyGroupExecutor {
    /// Task 0301: a failed copy item only ever wrote a private `.fm-copy-*` partial, which
    /// `cleanup_partial` discards, and nothing is published until the final rename, so running
    /// the item again after a transient failure is safe.
    fn retry_safe(&self, _operation: &Operation) -> bool {
        true
    }

    fn parallel_item(&self, operation: &Operation, item: &PlanItem) -> bool {
        self.copies
            .iter()
            .any(|copy| copy.parallel_item(operation, item))
    }

    async fn plan(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let mut items = Vec::new();
        let mut unknown_totals = false;
        for executor in &self.copies {
            match executor.plan(operation, cancellation).await {
                Ok(plan) => {
                    unknown_totals |= plan.total_items.is_none();
                    items.extend(plan.items);
                }
                Err(ExecutionError::Provider(fm_vfs::VfsError::NotFound { .. })) => {
                    let source = executor.source_override.clone().ok_or_else(|| {
                        ExecutionError::Failed("copy source is missing from its plan".into())
                    })?;
                    let entry = EntryRef {
                        id: EntryId::new(),
                        location: source,
                    };
                    self.stale_sources
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(entry.location.uri.clone(), entry.clone());
                    items.push(PlanItem::new(entry, 0));
                }
                Err(error) => return Err(error),
            }
        }
        let mut plan = OperationPlan::new(items);
        if unknown_totals {
            plan.total_items = None;
            plan.total_bytes = None;
        }
        // One preflight over every source together: each might fit alone while the sum does not.
        let copies: Vec<&CopyExecutor> = self.copies.iter().collect();
        verify_capacity(&copies, operation, &plan, cancellation).await?;
        Ok(plan)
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
        if self
            .stale_sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&item.entry.location.uri)
        {
            return Err(ExecutionError::warning(
                fm_operations::OperationEntryError::new(
                    item.entry.clone(),
                    "Source no longer exists; skipped.",
                )
                .with_code(fm_operations::codes::entry_error::SOURCE_MISSING),
            ));
        }
        for executor in &self.copies {
            if executor
                .planned
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(&item.entry.location.uri)
            {
                return executor
                    .execute(operation, item, resolution, progress, pause, cancellation)
                    .await;
            }
        }
        Err(ExecutionError::Failed("copy plan entry is missing".into()))
    }

    async fn expand(
        &self,
        operation: &Operation,
        item: &PlanItem,
        cancellation: &CancellationToken,
    ) -> Result<Vec<PlanItem>, ExecutionError> {
        for copy in &self.copies {
            if copy
                .planned
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .contains_key(&item.entry.location.uri)
            {
                return copy.expand(operation, item, cancellation).await;
            }
        }
        Ok(Vec::new())
    }

    async fn cleanup_partial(&self, operation: &Operation) -> Result<(), ExecutionError> {
        for executor in &self.copies {
            executor.cleanup_partial(operation).await?;
        }
        Ok(())
    }

    async fn finish(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<Vec<fm_operations::OperationEntryError>, ExecutionError> {
        let mut warnings = Vec::new();
        for executor in &self.copies {
            warnings.extend(executor.finish(operation, cancellation).await?);
        }
        Ok(warnings)
    }

    async fn undo_evidence(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        copy_group_undo_evidence(&self.copies, operation, cancellation).await
    }
}

#[async_trait]
impl OperationExecutor for MoveGroupExecutor {
    async fn plan(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let mut items = Vec::new();
        let mut unknown_totals = false;
        for executor in &self.moves {
            match executor.plan(operation, cancellation).await {
                Ok(plan) => {
                    unknown_totals |= plan.total_items.is_none();
                    items.extend(plan.items);
                }
                Err(ExecutionError::Provider(fm_vfs::VfsError::NotFound { .. })) => {
                    let entry = EntryRef {
                        id: EntryId::new(),
                        location: executor.source.clone(),
                    };
                    self.stale_sources
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(entry.location.uri.clone(), entry.clone());
                    items.push(PlanItem::new(entry, 0));
                }
                Err(error) => return Err(error),
            }
        }
        let mut plan = OperationPlan::new(items);
        if unknown_totals {
            plan.total_items = None;
            plan.total_bytes = None;
        }
        // Same-volume moves are renames and contribute no bytes; only moves that fell back to
        // copy-then-delete need room on the destination.
        let copies: Vec<&CopyExecutor> = self
            .moves
            .iter()
            .filter(|executor| *executor.fallback.lock().unwrap_or_else(|e| e.into_inner()))
            .map(|executor| &executor.copy)
            .collect();
        verify_capacity(&copies, operation, &plan, cancellation).await?;
        Ok(plan)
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
        if self
            .stale_sources
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&item.entry.location.uri)
        {
            return Err(ExecutionError::warning(
                fm_operations::OperationEntryError::new(
                    item.entry.clone(),
                    "Source no longer exists; skipped.",
                )
                .with_code(fm_operations::codes::entry_error::SOURCE_MISSING),
            ));
        }
        for executor in &self.moves {
            if item.entry.location == executor.source
                || executor
                    .copy
                    .planned
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .contains_key(&item.entry.location.uri)
            {
                return executor
                    .execute(operation, item, resolution, progress, pause, cancellation)
                    .await;
            }
        }
        Err(ExecutionError::Failed("move plan entry is missing".into()))
    }

    async fn expand(
        &self,
        operation: &Operation,
        item: &PlanItem,
        cancellation: &CancellationToken,
    ) -> Result<Vec<PlanItem>, ExecutionError> {
        for executor in &self.moves {
            if executor
                .copy
                .planned
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .contains_key(&item.entry.location.uri)
            {
                return executor.expand(operation, item, cancellation).await;
            }
        }
        Ok(Vec::new())
    }

    async fn cleanup_partial(&self, operation: &Operation) -> Result<(), ExecutionError> {
        for executor in &self.moves {
            executor.cleanup_partial(operation).await?;
        }
        Ok(())
    }

    async fn finish(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<Vec<fm_operations::OperationEntryError>, ExecutionError> {
        let mut warnings = Vec::new();
        for executor in &self.moves {
            warnings.extend(executor.finish(operation, cancellation).await?);
        }
        Ok(warnings)
    }

    async fn undo_evidence(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        let mut actions = Vec::new();
        for executor in &self.moves {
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
impl OperationExecutor for DuplicateExecutor {
    /// Task 0301: a failed copy item only ever wrote a private `.fm-copy-*` partial, which
    /// `cleanup_partial` discards, and nothing is published until the final rename, so running
    /// the item again after a transient failure is safe.
    fn retry_safe(&self, _operation: &Operation) -> bool {
        true
    }

    fn parallel_item(&self, operation: &Operation, item: &PlanItem) -> bool {
        self.copies
            .iter()
            .any(|copy| copy.parallel_item(operation, item))
    }

    async fn plan(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        let mut items = Vec::new();
        let mut unknown_totals = false;
        for copy in &self.copies {
            let source_location = copy
                .source_override
                .as_ref()
                .ok_or_else(|| ExecutionError::Failed("duplicate source is missing".into()))?;
            let source_name = source_location
                .name()
                .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            let is_directory = copy
                .source_provider
                .inspect(
                    &EntryRef {
                        id: EntryId::new(),
                        location: source_location.clone(),
                    },
                    cancellation.clone(),
                )
                .await?
                .kind
                == fm_domain::EntryKind::Directory;
            let mut index = 1_u32;
            loop {
                let candidate = fm_operations::duplicate_name(&source_name, is_directory, index);
                let destination = copy
                    .destination_directory
                    .join(&candidate)
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                let probe = EntryRef {
                    id: EntryId::new(),
                    location: destination,
                };
                match copy
                    .destination_provider
                    .inspect(&probe, cancellation.clone())
                    .await
                {
                    Err(fm_vfs::VfsError::NotFound { .. }) => {
                        *copy.root_name.lock().unwrap_or_else(|e| e.into_inner()) = Some(candidate);
                        break;
                    }
                    Ok(_) => index = index.saturating_add(1),
                    Err(error) => return Err(error.into()),
                }
            }
            let plan = copy.plan(operation, cancellation).await?;
            unknown_totals |= plan.total_items.is_none();
            items.extend(plan.items);
        }
        let mut plan = OperationPlan::new(items);
        if unknown_totals {
            plan.total_items = None;
            plan.total_bytes = None;
        }
        Ok(plan)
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
        for copy in &self.copies {
            if copy
                .planned
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(&item.entry.location.uri)
            {
                return copy
                    .execute(operation, item, resolution, progress, pause, cancellation)
                    .await;
            }
        }
        Err(ExecutionError::Failed(
            "duplicate plan entry is missing".into(),
        ))
    }

    async fn expand(
        &self,
        operation: &Operation,
        item: &PlanItem,
        cancellation: &CancellationToken,
    ) -> Result<Vec<PlanItem>, ExecutionError> {
        for copy in &self.copies {
            if copy
                .planned
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .contains_key(&item.entry.location.uri)
            {
                return copy.expand(operation, item, cancellation).await;
            }
        }
        Ok(Vec::new())
    }

    async fn cleanup_partial(&self, operation: &Operation) -> Result<(), ExecutionError> {
        for copy in &self.copies {
            copy.cleanup_partial(operation).await?;
        }
        Ok(())
    }

    async fn finish(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<Vec<fm_operations::OperationEntryError>, ExecutionError> {
        let mut warnings = Vec::new();
        for copy in &self.copies {
            warnings.extend(copy.finish(operation, cancellation).await?);
        }
        Ok(warnings)
    }

    async fn undo_evidence(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        copy_group_undo_evidence(&self.copies, operation, cancellation).await
    }
}

pub(super) async fn copy_group_undo_evidence(
    copies: &[CopyExecutor],
    operation: &Operation,
    cancellation: &CancellationToken,
) -> Result<OperationUndo, ExecutionError> {
    let mut actions = Vec::new();
    for copy in copies {
        let evidence = copy.undo_evidence(operation, cancellation).await?;
        match evidence.plan {
            Some(plan) => actions.extend(plan.actions),
            None if evidence.unavailable_reason.as_deref()
                == Some("The copy created no entries to undo.") => {}
            None => return Ok(evidence),
        }
    }
    Ok(if actions.is_empty() {
        OperationUndo::unavailable(
            fm_operations::codes::undo::NOTHING_TO_UNDO,
            "The operation created no entries to undo.",
        )
    } else {
        OperationUndo::available(UndoPlan { actions })
    })
}
