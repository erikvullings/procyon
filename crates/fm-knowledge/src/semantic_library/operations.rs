use super::*;

impl SemanticLibraryService {
    /// Creates an authoritative destructive exclusion inventory.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, consent-state, stale-revision,
    /// lock, or persistence failure.
    pub fn plan_exclusion(
        &self,
        access: &SemanticAccessContext,
        context: SemanticFolderContext,
        expected_revision: u64,
    ) -> Result<SemanticExclusionPlan, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::PlanExclusion)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.checked_data(expected_revision)?;
        let root_id = match data
            .policy
            .consent_state(&context.location)
            .map_err(map_policy_error)?
        {
            core::ConsentState::IncludedHere { root_id }
            | core::ConsentState::InheritedFromParent { root_id } => root_id,
            core::ConsentState::Excluded { .. } => {
                return Err(SemanticLibraryError::AlreadyExcluded);
            }
            core::ConsentState::NotIncluded => return Err(SemanticLibraryError::NotEnrolled),
        };
        let mut candidate = data.clone();
        let deterministic = managed.deterministic;
        let exclusion_id = next_exclusion_id(&mut locked.cache, deterministic);
        apply_exclusion(&mut candidate, root_id, exclusion_id, &context.location)?;
        let plan_id = candidate
            .catalog
            .begin_exclusion_cleanup(&mut candidate.policy, root_id, exclusion_id)
            .map_err(map_deletion_error)?;
        let categories = cleanup_categories(
            candidate
                .catalog
                .deletion_plan(plan_id)
                .ok_or(SemanticLibraryError::NotFound)?,
        );
        let confirmation_id = next_confirmation(&mut locked.cache, deterministic, "exclude");
        locked.cache.exclusion_confirmations.insert(
            confirmation_id.clone(),
            PendingExclusion {
                revision: expected_revision,
                context: context.clone(),
                root_id,
                exclusion_id,
            },
        );
        Ok(SemanticExclusionPlan {
            confirmation_id,
            policy_revision: expected_revision,
            root_id: root_id.to_string(),
            location: context.location,
            categories,
        })
    }

    /// Confirms an exclusion, durably revoking consent and persisting its
    /// authoritative plan before any deletion runs, then advances the plan
    /// category by category.
    ///
    /// Consent revocation and the plan commit together, so a failure while
    /// deleting leaves the scope revoked and the remaining work resumable
    /// instead of discarding either.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, stale-confirmation,
    /// lock, or persistence failure. A cleanup category failure is *not* an
    /// error: it is reported as a resumable failed plan.
    pub fn confirm_exclusion(
        &self,
        access: &SemanticAccessContext,
        confirmation_id: &str,
        expected_revision: u64,
        context: &SemanticFolderContext,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::ConfirmExclusion)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.checked_data(expected_revision)?.clone();
        let pending = locked
            .cache
            .exclusion_confirmations
            .get(confirmation_id)
            .cloned()
            .ok_or(SemanticLibraryError::StaleConfirmation)?;
        if pending.revision != expected_revision || pending.context != *context {
            return Err(SemanticLibraryError::StaleConfirmation);
        }
        apply_exclusion(
            &mut next,
            pending.root_id,
            pending.exclusion_id,
            &context.location,
        )?;
        let plan_id = next
            .catalog
            .begin_exclusion_cleanup(&mut next.policy, pending.root_id, pending.exclusion_id)
            .map_err(map_deletion_error)?;
        locked.commit(next, core::LibraryOperation::ScopeRevocation)?;
        let observers: Vec<_> = locked
            .managed
            .exclusion_observers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        for observer in observers {
            observer.excluded(&context.location);
        }
        locked.advance_cleanup(plan_id)?;
        locked.status()
    }

    /// Resumes an incomplete or failed cleanup using its durable plan.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, not-found, lock,
    /// or persistence failure.
    pub fn resume_cleanup(
        &self,
        access: &SemanticAccessContext,
        plan_id: core::DeletionPlanId,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::ResumeCleanup)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.checked_data(expected_revision)?;
        let status = data
            .catalog
            .deletion_plan(plan_id)
            .ok_or(SemanticLibraryError::NotFound)?
            .status();
        if status == core::DeletionPlanStatus::Failed {
            let mut next = data.clone();
            next.catalog
                .resume_deletion(plan_id)
                .map_err(map_deletion_error)?;
            locked.commit(next, core::LibraryOperation::ExclusionCleanup)?;
        }
        locked.advance_cleanup(plan_id)?;
        locked.status()
    }

    /// Pauses ingestion without changing consent or indexed generations.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, lock, or
    /// persistence failure.
    pub fn pause(
        &self,
        access: &SemanticAccessContext,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.set_paused(access, expected_revision, true)
    }

    /// Resumes explicitly paused ingestion.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, lock, or
    /// persistence failure.
    pub fn resume(
        &self,
        access: &SemanticAccessContext,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.set_paused(access, expected_revision, false)
    }

    pub(crate) fn set_paused(
        &self,
        access: &SemanticAccessContext,
        expected_revision: u64,
        paused: bool,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(
            access,
            if paused {
                SemanticLibraryOperation::Pause
            } else {
                SemanticLibraryOperation::Resume
            },
        )?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.checked_data(expected_revision)?.clone();
        if paused {
            next.state.pause();
        } else {
            next.state.resume();
        }
        locked.commit(next, core::LibraryOperation::RuntimeState)?;
        locked.status()
    }

    /// Replaces fixed reason-based per-root eligibility overrides.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, unsafe-override, workspace,
    /// not-found, stale-revision, lock, or persistence failure.
    pub fn update_eligibility_overrides(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        workspace_id: WorkspaceId,
        expected_revision: u64,
        overrides: BTreeMap<core::EligibilityReason, core::EligibilityOverride>,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(
            access,
            SemanticLibraryOperation::UpdateEligibilityOverrides,
        )?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        if overrides.iter().any(|(reason, action)| {
            *action == core::EligibilityOverride::Include && !is_safely_overridable(*reason)
        }) {
            return Err(SemanticLibraryError::UnsafeEligibilityOverride);
        }
        let mut locked = managed.lock()?;
        let mut next = locked.checked_data(expected_revision)?.clone();
        let root = next
            .policy
            .root_mut(root_id)
            .ok_or(SemanticLibraryError::NotFound)?;
        if !root.applies_to(workspace_id) {
            return Err(SemanticLibraryError::WorkspaceRequired);
        }
        root.set_eligibility_overrides(overrides);
        locked.commit(next, core::LibraryOperation::Enrolment)?;
        locked.status()
    }

    /// Replaces the workspaces a root is available in; an empty set means every workspace.
    ///
    /// Scopes of workspaces that lose the root are dropped immediately, so their
    /// queries stop seeing it before any cleanup runs.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, not-found, stale-revision, lock, or
    /// persistence failure.
    pub fn update_root_workspaces(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        workspaces: Vec<WorkspaceId>,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::UpdateRootWorkspaces)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.checked_data(expected_revision)?.clone();
        let root = next
            .policy
            .root_mut(root_id)
            .ok_or(SemanticLibraryError::NotFound)?;
        let previous: Vec<WorkspaceId> = root.workspace_references().to_vec();
        root.set_workspace_references(workspaces);
        let was_all = previous.is_empty();
        let now: Vec<WorkspaceId> = root.workspace_references().to_vec();
        if !was_all {
            for removed in previous
                .iter()
                .filter(|id| !now.is_empty() && !now.contains(id))
            {
                next.catalog.remove_root_workspace_scopes(root_id, *removed);
            }
        }
        locked.commit(next, core::LibraryOperation::Enrolment)?;
        locked.status()
    }

    /// Updates optional Gemma media consent at an optimistic policy revision.
    ///
    /// Removals require explicit confirmation. The durable policy is committed
    /// before returning, so every subsequent feed uses the new permissions.
    pub fn update_gemma_media(
        &self,
        access: &SemanticAccessContext,
        media: core::GemmaMediaSelection,
        expected_revision: u64,
        confirm_removal: bool,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::UpdateGemmaMedia)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.checked_data(expected_revision)?.clone();
        if next.policy.library().model().gemma_media().is_none() {
            return Err(SemanticLibraryError::InvalidRequest);
        }
        if !next
            .policy
            .set_gemma_media(media, confirm_removal)
            .map_err(|error| match error {
                core::PolicyError::MediaRemovalRequiresConfirmation => {
                    SemanticLibraryError::RemovalRequiresConfirmation
                }
                _ => SemanticLibraryError::InvalidRequest,
            })?
        {
            return locked.status();
        }
        locked.commit(next, core::LibraryOperation::Enrolment)?;
        locked.status()
    }

    /// Detaches an *already deleted* workspace while retaining global root
    /// consent and deduplicated content.
    ///
    /// This must only be called after the authoritative workspace repository
    /// has actually deleted the workspace. It is deliberately idempotent and
    /// self-healing: a failure queues the detachment and the next locked
    /// operation retries it, because the two stores cannot commit atomically
    /// and pretending otherwise would either revoke references for a workspace
    /// that survived or leave the obligation forgotten.
    ///
    /// If the process ends before a queued retry lands, the surviving scope is
    /// inert rather than dangerous: it names a workspace the repository no
    /// longer has, and every semantic call resolves its workspace before doing
    /// anything, so the scope can never be queried, fed, or previewed. It also
    /// holds no content of its own — occurrences are deduplicated and shared —
    /// so nothing extra is retained by it.
    ///
    /// Only a host-managed device-local library is mutated. A read-only
    /// administrator-provisioned server library is skipped entirely — no lock
    /// is taken and no path beneath its roots is touched — because workspace
    /// deletion is a desktop concern and a server user must never reach
    /// administrator-owned semantic storage through it.
    ///
    /// # Errors
    ///
    /// Returns a lock or persistence failure from the desktop mutation. The
    /// detachment stays queued for retry in that case.
    pub fn detach_workspace(&self, workspace_id: WorkspaceId) -> Result<(), SemanticLibraryError> {
        let Some(managed) = self.resolved_backend() else {
            return Ok(());
        };
        if managed.read_only || managed.server_access.is_some() {
            return Ok(());
        }
        managed.authorize(&SemanticAccessContext::Host)?;
        let mut locked = match managed.lock() {
            Ok(locked) => locked,
            Err(error) => {
                managed.queue_workspace_detachment(workspace_id);
                return Err(error);
            }
        };
        locked
            .cache
            .pending_workspace_detachments
            .insert(workspace_id);
        locked.load_data()?;
        // Draining the queue — including this workspace — under the lock means
        // success here is durable, and failure leaves the obligation queued for
        // the next locked operation instead of dropping it.
        locked.drain_pending_workspace_detachments()
    }

    /// Returns workspaces whose semantic detachment is still owed after a
    /// failed commit.
    #[must_use]
    pub fn pending_workspace_detachments(&self) -> HashSet<WorkspaceId> {
        self.resolved_backend()
            .map_or_else(HashSet::new, |managed| {
                managed
                    .cache
                    .lock()
                    .map(|cache| cache.pending_workspace_detachments.clone())
                    .unwrap_or_default()
            })
    }

    /// Records that an enrolled provider root is temporarily unreachable.
    ///
    /// This is an internal reconciliation input, not a user mutation. Consent
    /// and all indexed evidence remain intact.
    ///
    /// # Errors
    ///
    /// Returns a not-found, lock, or persistence failure.
    pub fn mark_root_unavailable(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        reason: core::RootUnavailabilityReason,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let managed = self.maintainable_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.data()?.clone();
        if next.policy.root(root_id).is_none() {
            return Err(SemanticLibraryError::NotFound);
        }
        if matches!(
            next.catalog.root_availability(root_id),
            core::RootAvailability::TemporarilyUnavailable { .. }
        ) {
            return locked.status();
        }
        next.catalog
            .mark_root_unavailable(root_id, root_unavailability_message(reason));
        locked.commit(next, core::LibraryOperation::Reconciliation)?;
        locked.status()
    }

    /// Returns the enrolled root whose consent covers a provider location.
    ///
    /// Watchers and reconciliation schedulers use this to translate an
    /// observed provider event into the stable root identity the library
    /// speaks, without giving them the policy document.
    ///
    /// # Errors
    ///
    /// Returns a lock or persistence failure.
    pub fn root_for_location(
        &self,
        access: &SemanticAccessContext,
        location: &Location,
    ) -> Result<Option<core::RootId>, SemanticLibraryError> {
        let Some(managed) = self.resolved_backend() else {
            return Ok(None);
        };
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.data()?;
        Ok(match data.policy.consent_state(location) {
            Ok(
                core::ConsentState::IncludedHere { root_id }
                | core::ConsentState::InheritedFromParent { root_id }
                | core::ConsentState::Excluded { root_id, .. },
            ) => Some(root_id),
            _ => None,
        })
    }

    /// Returns the enrolled root whose own location is exactly this one.
    ///
    /// Unlike [`Self::root_for_location`] this never resolves a descendant, so
    /// a caller can distinguish "this enrolled source itself is unreachable"
    /// from "one folder inside it could not be read".
    ///
    /// # Errors
    ///
    /// Returns an authorization, lock, or persistence failure.
    pub fn enrolled_root_at(
        &self,
        access: &SemanticAccessContext,
        location: &Location,
    ) -> Result<Option<core::RootId>, SemanticLibraryError> {
        let Some(managed) = self.resolved_backend() else {
            return Ok(None);
        };
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        Ok(locked
            .data()?
            .policy
            .roots()
            .values()
            .find(|root| root.location() == location)
            .map(core::EnrolledRoot::id))
    }

    /// Applies provider observations, following a move — and restoring
    /// availability — only when stable same-provider/same-volume identity
    /// proves it.
    ///
    /// This is the only way an unavailable root becomes available again: there
    /// is deliberately no "mark available" counterpart to
    /// [`Self::mark_root_unavailable`], because a path that merely exists
    /// again is not evidence. A quarantined root — one whose path was reused
    /// by a different filesystem object, or that appeared on another volume or
    /// through another provider — stays quarantined until an observation
    /// carries the enrolled `(volume, file)` identity, and a root that never
    /// had a stable identity is never restored automatically at all.
    ///
    /// Callers must therefore obtain identities from a provider capability
    /// that exposes a verified stable entry and volume identity. A directory
    /// listing alone does not, which is why nothing in the listing path calls
    /// this.
    ///
    /// # Errors
    ///
    /// Returns an invalid-request, lock, or persistence failure.
    pub fn observe_root_identity(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        observations: &[core::ObservedRootIdentity],
    ) -> Result<core::RootMoveResolution, SemanticLibraryError> {
        let managed = self.maintainable_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.data()?.clone();
        let resolution = next
            .catalog
            .reconcile_root_location(&mut next.policy, root_id, observations)
            .map_err(|_| SemanticLibraryError::InvalidRequest)?;
        locked.commit(next, core::LibraryOperation::Reconciliation)?;
        Ok(resolution)
    }

    /// Commits one complete, successful enumeration of a root.
    ///
    /// Only this call may remove documents that were merely absent: pause,
    /// unavailability, and a partial crawl never do.
    ///
    /// # Errors
    ///
    /// Returns an invalid-request (paused, unavailable, unknown root), lock,
    /// or persistence failure.
    pub fn complete_reconciliation(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        observed_occurrences: &BTreeSet<core::OccurrenceId>,
    ) -> Result<u64, SemanticLibraryError> {
        self.complete_reconciliation_preserving(
            access,
            root_id,
            observed_occurrences,
            &[],
            &BTreeMap::new(),
        )
    }

    /// Commits an enumeration that could not read some entries, retaining
    /// every occurrence at or below a `preserved` location.
    ///
    /// # Errors
    ///
    /// As [`Self::complete_reconciliation`].
    pub fn complete_reconciliation_preserving(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        observed_occurrences: &BTreeSet<core::OccurrenceId>,
        preserved: &[Location],
        skipped: &BTreeMap<core::EligibilityReason, u64>,
    ) -> Result<u64, SemanticLibraryError> {
        let managed = self.maintainable_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.data()?.clone();
        let generation = next
            .catalog
            .complete_reconciliation_preserving(
                &next.policy,
                &next.state,
                root_id,
                observed_occurrences,
                preserved,
            )
            .map_err(|_| SemanticLibraryError::InvalidRequest)?;
        next.state
            .record_indexed_generation(root_id, generation)
            .map_err(|_| SemanticLibraryError::InvalidRequest)?;
        next.state.set_eligibility_reason_counts(
            root_id,
            core::EligibilityReasonCounts::from_counts(
                skipped.iter().map(|(reason, count)| (*reason, *count)),
            ),
        );
        locked.commit(next, core::LibraryOperation::Reconciliation)?;
        Ok(generation)
    }
}
