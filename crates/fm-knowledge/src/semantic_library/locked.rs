use super::*;

/// A semantic library held under both locks.
pub(crate) struct LockedLibrary<'library> {
    pub(crate) managed: &'library ManagedSemanticLibrary,
    pub(crate) cache: MutexGuard<'library, LibraryCache>,
    pub(crate) session: Option<core::LibrarySession<'library>>,
}

impl LockedLibrary<'_> {
    /// Returns durable data, reloading whenever the cache is empty, a
    /// committed journal record is still waiting to be installed, or another
    /// process moved the durable revision.
    ///
    /// The pending-record probe comes first and is not an optimisation: a
    /// writer that died after making its intent durable left the installed
    /// documents — and therefore the installed revision — at their old values,
    /// so a cached reader that trusted the revision alone would keep serving a
    /// scope the user already revoked. Proving that nothing is pending is a
    /// directory scan, so the expensive full reload still only happens when the
    /// snapshot really is stale.
    pub(crate) fn data(&mut self) -> Result<&LibraryData, SemanticLibraryError> {
        self.load_data()?;
        if self.drain_pending_workspace_detachments().is_err() {
            // The failed commit discarded the cached snapshot. Reload it so
            // the caller still sees consistent durable state while the
            // detachment stays queued for the next operation.
            self.load_data()?;
        }
        self.cache
            .data
            .as_ref()
            .ok_or(SemanticLibraryError::StateUnavailable)
    }

    pub(crate) fn load_data(&mut self) -> Result<(), SemanticLibraryError> {
        if let Some(session) = &self.session {
            if session.has_pending_record().map_err(map_store_error)? {
                session.recover().map_err(map_store_error)?;
                // Whatever recovery installed was decided by another process,
                // so the cached snapshot and every confirmation minted from it
                // are worthless.
                self.cache.invalidate();
            }
            let durable = session.durable_revision().map_err(map_store_error)?;
            if self.cache.data.is_none() || self.cache.durable_revision != durable {
                if self.cache.data.is_some() {
                    // Another writer changed durable consent: every
                    // confirmation minted against the old snapshot is stale.
                    self.cache.clear_confirmations();
                }
                let loaded = match session.load() {
                    Ok(loaded) => LibraryData {
                        policy: loaded.policy,
                        catalog: loaded.catalog,
                        state: loaded.state,
                    },
                    Err(core::StoreError::PolicyMissing) => {
                        let library_id = self.managed.initial_policy.library().id();
                        LibraryData {
                            policy: self.managed.initial_policy.clone(),
                            catalog: core::SemanticCatalog::new(library_id),
                            state: core::SemanticLibraryState::new(library_id),
                        }
                    }
                    Err(error) => {
                        self.cache.invalidate();
                        return Err(map_store_error(error));
                    }
                };
                self.managed.ensure_configured_identity(&loaded.policy)?;
                self.cache.durable_revision =
                    session.durable_revision().map_err(map_store_error)?;
                self.cache.data = Some(loaded);
            }
        } else if self.cache.data.is_none() {
            let library_id = self.managed.initial_policy.library().id();
            self.cache.data = Some(LibraryData {
                policy: self.managed.initial_policy.clone(),
                catalog: core::SemanticCatalog::new(library_id),
                state: core::SemanticLibraryState::new(library_id),
            });
        }
        Ok(())
    }

    /// Retries workspace detachments whose durable commit failed earlier.
    ///
    /// Workspace deletion is authoritative in the workspace repository, and
    /// the semantic library is a second store: pretending the two commit
    /// atomically would be a lie. The repository deletion therefore happens
    /// first and stands on its own, while the semantic reference cleanup is
    /// idempotent and simply retried on the next locked operation until it
    /// lands. Nothing is queryable in the meantime because every semantic
    /// query path validates that the workspace still exists.
    pub(crate) fn drain_pending_workspace_detachments(
        &mut self,
    ) -> Result<(), SemanticLibraryError> {
        if self.cache.pending_workspace_detachments.is_empty() || self.cache.data.is_none() {
            return Ok(());
        }
        let pending: Vec<WorkspaceId> = self
            .cache
            .pending_workspace_detachments
            .iter()
            .copied()
            .collect();
        let Some(current) = self.cache.data.as_ref() else {
            return Ok(());
        };
        let mut next = current.clone();
        for workspace_id in &pending {
            next.policy.remove_workspace_reference(*workspace_id);
            next.catalog.remove_workspace_scopes(*workspace_id);
        }
        if next == *current {
            self.cache.pending_workspace_detachments.clear();
            return Ok(());
        }
        match self.commit(next, core::LibraryOperation::Enrolment) {
            Ok(()) => {
                self.cache.pending_workspace_detachments.clear();
                Ok(())
            }
            // Still unavailable: keep the retry queued rather than dropping
            // the obligation, and let the caller see its own failure.
            Err(error) => Err(error),
        }
    }

    /// Returns durable data only when it still matches the caller's optimistic
    /// revision, compared against what was just read from disk.
    pub(crate) fn checked_data(
        &mut self,
        expected_revision: u64,
    ) -> Result<&LibraryData, SemanticLibraryError> {
        let actual = self.data()?.policy.revision();
        if actual != expected_revision {
            return Err(SemanticLibraryError::StaleRevision {
                expected: expected_revision,
                actual,
            });
        }
        self.cache
            .data
            .as_ref()
            .ok_or(SemanticLibraryError::StateUnavailable)
    }

    /// Advances the durable revision, commits every participant, and refreshes
    /// the cache.
    ///
    /// Any failure — before, at, or after the commit point — discards the
    /// cached snapshot and every pending confirmation, so the next call reloads
    /// whatever deterministic recovery decided rather than trusting a snapshot
    /// that may never have landed.
    pub(crate) fn commit(
        &mut self,
        mut next: LibraryData,
        operation: core::LibraryOperation,
    ) -> Result<(), SemanticLibraryError> {
        if next.policy.advance_revision().is_err() {
            self.cache.invalidate();
            return Err(SemanticLibraryError::RevisionOverflow);
        }
        // Per-root runtime metadata is only meaningful while the policy still
        // has that root, and it travels in the same transaction as the policy
        // that decides it.
        next.state
            .retain_roots(|root_id| next.policy.root(root_id).is_some());
        let commit_observer = Arc::clone(&self.managed.commit_observer);
        let Some(session) = self.session.as_ref() else {
            self.cache.durable_revision = Some(next.policy.revision());
            self.cache.data = Some(next);
            self.cache.clear_confirmations();
            return Ok(());
        };
        let expected = self.cache.durable_revision;
        let outcome = (|| -> Result<(), SemanticLibraryError> {
            // The exclusive cross-process lock has been held since the session
            // was acquired, so this only guards against an in-process caller
            // that decided from a snapshot older than the last reload.
            let observed = session.durable_revision().map_err(map_store_error)?;
            if observed != expected {
                return Err(SemanticLibraryError::StaleRevision {
                    expected: expected.unwrap_or(0),
                    actual: observed.unwrap_or(0),
                });
            }
            let mut transaction = session
                .transaction(
                    operation,
                    Some(&next.policy),
                    Some(&next.catalog),
                    Some(&next.state),
                )
                .map_err(map_store_error)?;
            while let Some(step) = transaction.next_step() {
                if commit_observer.before_step(step).is_err() {
                    transaction.interrupt();
                    return Err(SemanticLibraryError::Persistence);
                }
                transaction.advance().map_err(map_store_error)?;
            }
            Ok(())
        })();
        match outcome {
            Ok(()) => {
                self.cache.durable_revision = Some(next.policy.revision());
                self.cache.data = Some(next);
                self.cache.clear_confirmations();
                Ok(())
            }
            Err(error) => {
                self.cache.invalidate();
                Err(error)
            }
        }
    }

    /// Advances every incomplete deletion category batch by batch, committing
    /// a durable checkpoint after each one.
    ///
    /// A category failure is persisted against the plan and stops the run:
    /// completed categories *and* the item progress of the failed one keep
    /// their durable checkpoints, so a resume — or a restart in the middle of
    /// a running plan — continues from the last checkpoint instead of
    /// repeating finished work or discarding the plan.
    ///
    /// Each batch is handed to the executor with a key derived from that
    /// durable checkpoint, so a retry after a crash between the external
    /// deletion and its checkpoint presents the identical key.
    pub(crate) fn advance_cleanup(
        &mut self,
        plan_id: core::DeletionPlanId,
    ) -> Result<SemanticCleanupState, SemanticLibraryError> {
        let plan_key = plan_id.to_string();
        for category in core::DeletionCategory::all() {
            let (complete, total_items, mut completed_items) = {
                let progress = self
                    .data()?
                    .catalog
                    .deletion_plan(plan_id)
                    .ok_or(SemanticLibraryError::NotFound)?
                    .progress(*category);
                (
                    progress.is_complete(),
                    progress.total_items(),
                    progress.completed_items(),
                )
            };
            if complete {
                continue;
            }
            let category_dto = map_deletion_category(*category);
            loop {
                let item_count = total_items
                    .saturating_sub(completed_items)
                    .min(CLEANUP_BATCH_ITEMS);
                let request = SemanticCleanupRequest::new(
                    &plan_key,
                    category_dto,
                    completed_items,
                    item_count,
                );
                if let Err(failure) = self.managed.cleanup.execute(&request) {
                    let mut next = self.data()?.clone();
                    next.catalog
                        .fail_deletion_category(plan_id, *category, failure.message())
                        .map_err(map_deletion_error)?;
                    self.commit(next, core::LibraryOperation::ExclusionCleanup)?;
                    return Ok(SemanticCleanupState::Failed);
                }
                let advanced = completed_items.saturating_add(item_count);
                let mut next = self.data()?.clone();
                if advanced >= total_items {
                    next.catalog
                        .complete_deletion_category(&mut next.policy, plan_id, *category)
                        .map_err(map_deletion_error)?;
                    self.commit(next, core::LibraryOperation::ExclusionCleanup)?;
                    break;
                }
                next.catalog
                    .checkpoint_deletion_category(plan_id, *category, advanced)
                    .map_err(map_deletion_error)?;
                self.commit(next, core::LibraryOperation::ExclusionCleanup)?;
                completed_items = advanced;
            }
        }
        Ok(SemanticCleanupState::Complete)
    }

    pub(crate) fn status(&mut self) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let data = self.data()?.clone();
        Ok(project_status(&data))
    }
}
