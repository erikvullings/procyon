//! The `FileManagerService` capabilities for operations.

use super::*;

impl FileManagerService {
    /// Starts a semantic operation, deduplicating retries by idempotency key.
    pub fn start_operation(
        &self,
        request: StartOperationRequestDto,
        idempotency_key: Option<String>,
    ) -> Result<OperationDto, ApplicationError> {
        self.operations.start(request, idempotency_key)
    }

    /// The sidecars that would travel with `request.sources` (task 0432), for confirmations.
    pub async fn operation_companions(
        &self,
        request: fm_transport_dto::OperationCompanionsRequestDto,
    ) -> Result<fm_transport_dto::OperationCompanionsResponseDto, ApplicationError> {
        let sources: Vec<Location> = request.sources.into_iter().map(Into::into).collect();
        let resolved = self
            .operations
            .preview_companions(request.operation_type, &sources)
            .await?;
        Ok(fm_transport_dto::OperationCompanionsResponseDto {
            primary_count: u32::try_from(resolved.primary_count).unwrap_or(u32::MAX),
            companions: resolved
                .companions
                .into_iter()
                .map(|companion| fm_transport_dto::OperationCompanionDto {
                    location: companion.location.into(),
                    primary: companion.primary.into(),
                })
                .collect(),
        })
    }

    /// Lists transfers the previous process left queued or running, each with what is safe to
    /// do about it (task 0300). Re-checks the providers on every call.
    pub async fn list_interrupted_transfers(&self) -> InterruptedTransfersDto {
        self.transfer_recovery.list().await
    }

    /// The locations an interrupted transfer was asked to touch, read from its stored intent
    /// without probing any provider, so a host can authorise an action on it cheaply (task 0300).
    #[must_use]
    pub fn interrupted_transfer_locations(
        &self,
        id: &str,
    ) -> Option<(
        Vec<fm_transport_dto::LocationDto>,
        Option<fm_transport_dto::LocationDto>,
    )> {
        let id = parse_interrupted_id(id).ok()?;
        self.transfer_recovery
            .intent_locations(id)
            .map(|(sources, destination)| {
                (
                    sources.into_iter().map(Into::into).collect(),
                    destination.map(Into::into),
                )
            })
    }

    /// Runs an interrupted transfer's unfinished work again as a new operation (task 0300).
    ///
    /// With `resume`, copies continue from the partials that can be proven instead of starting
    /// over (task 0303).
    pub async fn restart_interrupted_transfer(
        &self,
        id: &str,
        resume: bool,
    ) -> Result<OperationDto, ApplicationError> {
        let id = parse_interrupted_id(id)?;
        self.transfer_recovery
            .restart(id, resume, |request, hints| {
                self.operations.start_resuming(request, None, hints)
            })
            .await
    }

    /// Acknowledges an interrupted transfer: removes its private partials and its record,
    /// leaving published files alone (task 0300).
    pub async fn discard_interrupted_transfer(&self, id: &str) -> Result<(), ApplicationError> {
        self.transfer_recovery
            .discard(parse_interrupted_id(id)?)
            .await
    }

    /// Lists active and retained historical operation snapshots.
    #[must_use]
    pub fn list_operations(&self) -> Vec<OperationDto> {
        self.operations.list()
    }

    /// Whether a semantic root reconciliation is currently in progress.
    #[must_use]
    pub fn is_semantic_indexing_active(&self) -> bool {
        self.semantic_indexing.is_reconciling()
    }

    /// Returns a bounded page of active and retained historical operations.
    #[must_use]
    pub fn list_operation_page(
        &self,
        offset: u64,
        limit: u16,
    ) -> fm_transport_dto::OperationPageDto {
        self.operations.page(offset, limit)
    }

    /// Gets one operation snapshot.
    pub fn get_operation(&self, id: OperationId) -> Result<OperationDto, ApplicationError> {
        self.operations.get(id)
    }

    /// Starts a guarded operation-engine job that reverses a completed operation.
    pub fn undo_operation(&self, id: OperationId) -> Result<OperationDto, ApplicationError> {
        self.operations.undo(id)
    }

    /// Requests cancellation of an operation.
    ///
    /// Searches, comparisons, checksum jobs and duplicate scans are not
    /// registered with the mutation [`Scheduler`], so an unknown id is
    /// retried against each read-only engine in turn (all share their
    /// `operation_id` with their own id, see [`Self::start_search`],
    /// [`Self::start_comparison`], [`Self::start_checksums`] and
    /// [`Self::start_duplicate_scan`]) before giving up.
    pub fn cancel_operation(&self, id: OperationId) -> Result<(), ApplicationError> {
        match self.operations.cancel(id) {
            Ok(()) => Ok(()),
            Err(SchedulerError::UnknownOperation(_)) => self
                .search_comparison
                .cancel_search(id.into_inner())
                .or_else(|_| {
                    self.search_comparison
                        .cancel_comparison(id.into_inner())
                        .map_err(|_| ())
                })
                .or_else(|()| {
                    self.checksums
                        .cancel_checksums(id.into_inner())
                        .map_err(|_| ())
                })
                .or_else(|()| {
                    self.checksums
                        .cancel_duplicate_scan(id.into_inner())
                        .map_err(|_| ())
                })
                // A pass through a remote archive (task 0499) is cancelled by its scan id.
                .or_else(|()| {
                    self.archive_provider
                        .cancel_scan(id.into_inner())
                        .then_some(())
                        .ok_or(())
                })
                .map_err(|()| ApplicationError::NotFound),
            Err(error) => Err(map_scheduler_error(error)),
        }
    }

    /// Forces move's copy/delete fallback for deterministic integration tests.
    #[doc(hidden)]
    pub fn force_cross_volume_moves_for_tests(&self, force: bool) {
        self.operations.force_cross_volume_moves_for_tests(force);
    }

    /// Pauses a running operation.
    pub fn pause_operation(&self, id: OperationId) -> Result<(), ApplicationError> {
        self.operations.pause(id)
    }

    /// Resumes a paused operation.
    pub fn resume_operation(&self, id: OperationId) -> Result<(), ApplicationError> {
        self.operations.resume(id)
    }

    /// Applies a reserved conflict decision through the shared operation service.
    pub fn resolve_operation_conflict(
        &self,
        id: OperationId,
        request: ResolveOperationConflictRequestDto,
    ) -> Result<(), ApplicationError> {
        if request.resolution == ConflictResolutionDto::CancelOperation {
            return self.cancel_operation(id);
        }
        self.operations.resolve_conflict(id, request)
    }

    /// Re-publishes unresolved conflicts when a transport reconnects.
    pub fn republish_pending_operation_conflicts(&self) {
        self.operations.republish_pending_conflicts();
    }
}
