//! Wraps an executor so the companions of its sources travel with them (task 0432).
//!
//! The companions of a photo (its `.xmp` sidecars) are looked up when the job starts planning,
//! from the parent folders' listings through the VFS. They are then ordinary sources: the same
//! job, conflict policy, progress, history, undo and recycle bin handling as the photo itself.
//! Nothing about a particular operation kind is special-cased: the wrapped executor is rebuilt by
//! the planner from the request widened with the companions.
//!
//! Locks: `active` is a short `std::sync::Mutex` around an `Arc` swap, never held across `.await`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationExecutor,
    OperationPlan, OperationProgressReporter, OperationUndo, PauseToken, PlanItem,
};
use fm_transport_dto::{OperationKindDto, StartOperationRequestDto};
use fm_vfs::{EntryRef, ProviderRegistry};
use tokio_util::sync::CancellationToken;

use super::moves::FilingGuard;
use super::plan::OperationPlanner;
use crate::operations::companions::{self, Companion, ResolvedCompanions, Transfer};

/// What the operation does to its primaries, or `None` when companions never follow it.
#[must_use]
pub(crate) const fn transfer_of(kind: OperationKindDto) -> Option<Transfer> {
    match kind {
        OperationKindDto::Delete | OperationKindDto::Trash | OperationKindDto::Move => {
            Some(Transfer::Leaves)
        }
        OperationKindDto::Rename => Some(Transfer::Renames),
        OperationKindDto::Copy => Some(Transfer::Copies),
        _ => None,
    }
}

/// Whether a request could have companions at all (cheap, by name only).
#[must_use]
pub(crate) fn may_have_companions(request: &StartOperationRequestDto) -> bool {
    transfer_of(request.operation_type).is_some()
        && request.sources.iter().any(|source| {
            Location::from(source.clone())
                .name()
                .is_ok_and(|name| companions::has_rules(&name))
        })
}

/// The executor of `request` with its sources widened by their companions.
pub(crate) struct CompanionExecutor {
    initial: Arc<dyn OperationExecutor>,
    active: Mutex<Option<Arc<dyn OperationExecutor>>>,
    planner: OperationPlanner,
    providers: ProviderRegistry,
    request: StartOperationRequestDto,
    transfer: Transfer,
    resume_hints: Arc<HashMap<Location, Location>>,
    filing: Option<FilingGuard>,
}

impl CompanionExecutor {
    /// Wraps `initial`, the executor already planned for `request` as submitted.
    pub(crate) fn new(
        initial: Arc<dyn OperationExecutor>,
        planner: OperationPlanner,
        request: StartOperationRequestDto,
        transfer: Transfer,
        resume_hints: Arc<HashMap<Location, Location>>,
        filing: Option<FilingGuard>,
    ) -> Self {
        let providers = planner.providers.clone();
        Self {
            initial,
            active: Mutex::new(None),
            planner,
            providers,
            request,
            transfer,
            resume_hints,
            filing,
        }
    }

    fn current(&self) -> Arc<dyn OperationExecutor> {
        self.active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_else(|| Arc::clone(&self.initial))
    }
}

/// The request with the companions added: as sources, and for a rename also with the name each
/// companion takes.
fn widened(
    request: &StartOperationRequestDto,
    resolved: &ResolvedCompanions,
) -> StartOperationRequestDto {
    let mut widened = request.clone();
    if request.operation_type != OperationKindDto::Rename {
        widened.sources.extend(
            resolved
                .companions
                .iter()
                .map(|companion| companion.location.clone().into()),
        );
        return widened;
    }
    let pairs: Vec<(Location, Location)> = if request.destinations.is_empty() {
        request
            .sources
            .iter()
            .zip(request.destination.iter())
            .map(|(source, destination)| (source.clone().into(), destination.clone().into()))
            .collect()
    } else {
        request
            .sources
            .iter()
            .zip(request.destinations.iter())
            .map(|(source, destination)| (source.clone().into(), destination.clone().into()))
            .collect()
    };
    widened.destinations = pairs
        .iter()
        .map(|(_, destination)| destination.clone().into())
        .collect();
    for companion in &resolved.companions {
        if let Some(destination) = renamed_destination(companion, &pairs) {
            widened.sources.push(companion.location.clone().into());
            widened.destinations.push(destination.into());
        }
    }
    widened
}

/// Where a companion goes when its primary is renamed according to `pairs`.
fn renamed_destination(companion: &Companion, pairs: &[(Location, Location)]) -> Option<Location> {
    let (_, destination) = pairs
        .iter()
        .find(|(source, _)| source == &companion.primary)?;
    let new_primary = destination.name().ok()?;
    let current = companion.location.name().ok()?;
    let new_name = companions::renamed_companion_name(companion.naming, &current, &new_primary)?;
    destination.parent().ok()??.join(&new_name).ok()
}

#[async_trait]
impl OperationExecutor for CompanionExecutor {
    async fn prepare(
        &self,
        operation: &Operation,
        cancellation: &tokio_util::sync::CancellationToken,
    ) -> Result<Option<Vec<EntryRef>>, ExecutionError> {
        let sources: Vec<Location> = operation
            .sources
            .iter()
            .map(|source| source.location.clone())
            .collect();
        let resolved =
            match companions::resolve(&self.providers, self.transfer, &sources, cancellation).await
            {
                Ok(resolved) => resolved,
                Err(error) => {
                    // Leaving the sidecars where they are is the old behaviour; a listing that
                    // fails must not stop the photo itself from being handled.
                    tracing::warn!(%error, "could not look for companions; continuing without");
                    return Ok(None);
                }
            };
        let request = widened(&self.request, &resolved);
        if request.sources.len() == self.request.sources.len() {
            return Ok(None);
        }
        let executor = self
            .planner
            .plan_with_resume(
                request.operation_type,
                &request,
                Arc::clone(&self.resume_hints),
                self.filing.clone(),
            )
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        *self.active.lock().unwrap_or_else(PoisonError::into_inner) = Some(executor);
        let mut entries = operation.sources.clone();
        entries.extend(
            request.sources[self.request.sources.len()..]
                .iter()
                .map(|source| EntryRef {
                    id: EntryId::new(),
                    location: source.clone().into(),
                }),
        );
        Ok(Some(entries))
    }

    async fn plan(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        self.current().plan(operation, cancellation).await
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
        self.current()
            .execute(operation, item, resolution, progress, pause, cancellation)
            .await
    }

    fn parallel_item(&self, operation: &Operation, item: &PlanItem) -> bool {
        self.current().parallel_item(operation, item)
    }

    async fn expand(
        &self,
        operation: &Operation,
        item: &PlanItem,
        cancellation: &CancellationToken,
    ) -> Result<Vec<PlanItem>, ExecutionError> {
        self.current().expand(operation, item, cancellation).await
    }

    async fn cleanup_partial(&self, operation: &Operation) -> Result<(), ExecutionError> {
        self.current().cleanup_partial(operation).await
    }

    async fn finish(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<Vec<fm_operations::OperationEntryError>, ExecutionError> {
        self.current().finish(operation, cancellation).await
    }

    async fn undo_evidence(
        &self,
        operation: &Operation,
        cancellation: &CancellationToken,
    ) -> Result<OperationUndo, ExecutionError> {
        self.current().undo_evidence(operation, cancellation).await
    }

    fn requires_confirmation(&self) -> bool {
        self.current().requires_confirmation()
    }

    fn retry_safe(&self, operation: &Operation) -> bool {
        self.current().retry_safe(operation)
    }
}
