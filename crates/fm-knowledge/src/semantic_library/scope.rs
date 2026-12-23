use super::*;

impl SemanticLibraryService {
    /// Returns provider-neutral worker feed decisions plus the curated
    /// eligibility verdict for each offered candidate.
    ///
    /// The curated [`core::EligibilityPolicy`] is applied here — not in a
    /// scheduler — so exactly one implementation decides what may be ingested,
    /// and skip reasons stay visible. Locations never leave the host: the
    /// decisions carry only opaque identifiers.
    ///
    /// The tenant stamped onto every decision is derived from the
    /// already-authorized [`SemanticAccessContext`], never from a caller-chosen
    /// argument: a second, independent tenant parameter would let an
    /// authorized principal label another tenant's worker traffic.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, not-found, lock, or persistence
    /// failure.
    pub fn worker_feed_plan(
        &self,
        access: &SemanticAccessContext,
        candidates: &[SemanticFeedCandidate],
    ) -> Result<SemanticWorkerFeedPlan, SemanticLibraryError> {
        self.worker_feed_plan_with_pdf_limit(
            access,
            candidates,
            crate::semantic_indexing::MAX_SOURCE_BYTES,
            crate::semantic_indexing::MAX_SOURCE_BYTES,
            FeedDecisionScope::All,
        )
    }

    pub(crate) fn worker_feed_plan_with_pdf_limit(
        &self,
        access: &SemanticAccessContext,
        candidates: &[SemanticFeedCandidate],
        max_pdf_source_bytes: u64,
        max_source_bytes: u64,
        feed_scope: FeedDecisionScope,
    ) -> Result<SemanticWorkerFeedPlan, SemanticLibraryError> {
        if !(crate::semantic_indexing::MAX_SOURCE_BYTES
            ..=fm_semantic_protocol::MAX_PDF_INGESTION_BYTES)
            .contains(&max_pdf_source_bytes)
        {
            return Err(SemanticLibraryError::InvalidRequest);
        }
        let managed = self.maintainable_backend()?;
        managed.authorize(access)?;
        let tenant = managed.tenant_for(access)?;
        let mut locked = managed.lock()?;
        let data = locked.data()?;
        let mut policy = core::EligibilityPolicy::curated_defaults();
        if let Some(media) = data.policy.gemma_media() {
            policy = policy.with_gemma_media(media);
        }
        let budgets = data.policy.resource_profile().budgets;
        let usage = core::ResourceUsage::measure(&data.catalog);
        let mut eligible = Vec::new();
        let mut decisions = Vec::new();
        for candidate in candidates {
            let mut candidate_budgets = budgets;
            match candidate.candidate.mime_type.as_deref() {
                // Streamed in bounded windows: only the cumulative budgets
                // limit it, not the per-document memory ceiling.
                Some("application/x-ndjson") => {
                    candidate_budgets.max_source_bytes_per_document =
                        candidate_budgets.max_total_source_bytes;
                }
                Some("application/pdf") => {
                    candidate_budgets.max_source_bytes_per_document = candidate_budgets
                        .max_source_bytes_per_document
                        .min(max_pdf_source_bytes);
                }
                _ => {
                    candidate_budgets.max_source_bytes_per_document = candidate_budgets
                        .max_source_bytes_per_document
                        .min(max_source_bytes);
                }
            }
            let root = data
                .policy
                .root(candidate.root_id)
                .ok_or(SemanticLibraryError::NotFound)?;
            let consented = matches!(
                data.policy.consent_state(&candidate.candidate.location),
                Ok(core::ConsentState::IncludedHere { .. }
                    | core::ConsentState::InheritedFromParent { .. })
            );
            if !consented {
                decisions.push(core::EligibilityDecision::Skipped(
                    [core::EligibilityReason::ExplicitlyExcluded].into(),
                ));
                continue;
            }
            let decision = policy
                .evaluate(
                    root.location(),
                    &candidate.candidate,
                    &candidate_budgets,
                    usage,
                    root.eligibility_overrides(),
                )
                .map_err(|_| SemanticLibraryError::InvalidRequest)?;
            if decision == core::EligibilityDecision::Eligible {
                eligible.push(candidate.candidate.location.clone());
            }
            decisions.push(decision);
        }
        let paused = data.state.is_paused();
        let worker_decisions = if paused {
            Vec::new()
        } else {
            match feed_scope {
                FeedDecisionScope::None => Vec::new(),
                FeedDecisionScope::Occurrence(occurrence_id) => data
                    .catalog
                    .worker_feed_decision_for(&data.policy, &data.state, tenant, occurrence_id)
                    .map_err(|_| SemanticLibraryError::InvalidRequest)?
                    .into_iter()
                    .collect(),
                FeedDecisionScope::All => data
                    .catalog
                    .worker_feed_decisions(&data.policy, &data.state, tenant)
                    .map_err(|_| SemanticLibraryError::InvalidRequest)?,
            }
        };
        Ok(SemanticWorkerFeedPlan {
            paused,
            pdf_images_consented: data.policy.gemma_media().is_some_and(|media| media.images),
            decisions: worker_decisions,
            eligible_locations: eligible,
            skipped_reason_counts: reason_counts(&core::EligibilityReasonCounts::from_decisions(
                decisions,
            )),
        })
    }

    /// Records one host-read file in the authoritative catalog.
    ///
    /// The caller supplies every workspace attached to the enrolled root so
    /// the physical occurrence retains all authorization scopes. Content and
    /// locations remain host-side; only a later worker feed decision may
    /// authorize streaming the bytes.
    pub fn record_indexing_observation(
        &self,
        access: &SemanticAccessContext,
        observation: SemanticIndexingObservation,
    ) -> Result<core::OccurrenceId, SemanticLibraryError> {
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        if observation.workspace_ids.is_empty() {
            return Err(SemanticLibraryError::WorkspaceRequired);
        }
        let mut locked = managed.lock()?;
        let mut next = locked.data()?.clone();
        let observations = observation
            .workspace_ids
            .iter()
            .copied()
            .map(|workspace_id| {
                let candidate = core::CatalogObservation::new(
                    observation.entry_id,
                    observation.location.clone(),
                    observation.content_fingerprint.clone(),
                    core::OccurrenceScope::new(workspace_id, observation.root_id),
                    core::DocumentArtifacts::default(),
                    core::DocumentMeasurement::new(observation.source_bytes, 0, 0),
                );
                if observation.streamed_source {
                    candidate.with_streamed_source()
                } else {
                    candidate
                }
            });
        let result = match (&managed.server_access, access) {
            (Some(server), SemanticAccessContext::Server(identity)) => {
                let server_access = core::AccessContext::new(
                    identity.tenant_id.clone(),
                    server.library_id,
                    identity.user_id.clone(),
                );
                next.catalog.ingest_for_tenant(
                    &next.policy,
                    &next.state,
                    &server.policy,
                    &server_access,
                    observations,
                )
            }
            _ => next
                .catalog
                .upsert_observations(&next.policy, &next.state, observations),
        };
        result.map_err(|_| SemanticLibraryError::InvalidRequest)?;
        let occurrence_id = next
            .catalog
            .occurrence_at(observation.entry_id, &observation.location)
            .map(core::OccurrenceRecord::id)
            .ok_or(SemanticLibraryError::InvalidRequest)?;
        // Re-observing an unchanged file changes nothing, and persisting the whole catalog for
        // that would dominate a scan of an unchanged library.
        if locked.data()?.catalog == next.catalog {
            return Ok(occurrence_id);
        }
        locked.commit(next, core::LibraryOperation::Reconciliation)?;
        Ok(occurrence_id)
    }

    /// How many files the root held at its last scan: the expectation a running scan measures
    /// its progress against.
    pub(crate) fn known_root_files(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
    ) -> Result<u64, SemanticLibraryError> {
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let count = locked.data()?.catalog.root_occurrence_count(root_id);
        Ok(u64::try_from(count).unwrap_or(u64::MAX))
    }

    /// The occurrence already recorded for this entry when the worker has confirmed its content
    /// for every one of `scopes`: the content that was indexed, which a still-matching file
    /// stamp lets the host skip reading again.
    pub(crate) fn indexed_occurrence(
        &self,
        access: &SemanticAccessContext,
        entry_id: fm_domain::EntryId,
        location: &Location,
        scopes: &[core::OccurrenceScope],
    ) -> Result<Option<core::OccurrenceId>, SemanticLibraryError> {
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.data()?;
        Ok(data
            .catalog
            .occurrence_at(entry_id, location)
            .filter(|occurrence| {
                scopes
                    .iter()
                    .all(|scope| occurrence.is_completed_in(*scope))
            })
            .map(core::OccurrenceRecord::id))
    }

    /// Persists a scope-bound receipt after the worker confirms ingestion.
    pub(crate) fn confirm_indexed_observation(
        &self,
        access: &SemanticAccessContext,
        occurrence_id: core::OccurrenceId,
        fingerprint: &core::ContentFingerprint,
        scope: core::OccurrenceScope,
    ) -> Result<(), SemanticLibraryError> {
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.data()?.clone();
        if next
            .catalog
            .authorized_occurrence(&next.policy, scope.workspace_id(), occurrence_id)
            .map_err(|_| SemanticLibraryError::InvalidRequest)?
            .is_none()
            || !next
                .catalog
                .confirm_indexed(occurrence_id, fingerprint, scope)
        {
            return Err(SemanticLibraryError::InvalidRequest);
        }
        // Confirming what is already confirmed is not a change worth a durable write.
        if locked.data()?.catalog == next.catalog {
            return Ok(());
        }
        locked.commit(next, core::LibraryOperation::Reconciliation)?;
        Ok(())
    }

    /// Resolves one path-free worker source against the current host catalog.
    ///
    /// Authorization and consent are rechecked at activation time so a stale
    /// derived index cannot disclose or open a revoked occurrence.
    pub fn resolve_occurrence(
        &self,
        access: &SemanticAccessContext,
        workspace_id: WorkspaceId,
        source_id: &str,
    ) -> Result<Option<ResolvedSemanticOccurrence>, SemanticLibraryError> {
        let occurrence_id = match core::OccurrenceId::from_str(source_id) {
            Ok(value) => value,
            Err(_) => return Ok(None),
        };
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.data()?;
        let mut authorized_root_id = None;
        let occurrence = if matches!(access, SemanticAccessContext::Host) {
            let candidate = data
                .catalog
                .occurrences()
                .find(|candidate| candidate.id() == occurrence_id);
            let mut authorized = None;
            if let Some(candidate) = candidate {
                for scope in candidate.scopes() {
                    if let Some(occurrence) = data
                        .catalog
                        .authorized_occurrence(&data.policy, scope.workspace_id(), occurrence_id)
                        .map_err(|_| SemanticLibraryError::InvalidRequest)?
                    {
                        authorized_root_id = Some(scope.root_id());
                        authorized = Some(occurrence);
                        break;
                    }
                }
            }
            authorized
        } else {
            data.catalog
                .authorized_occurrence(&data.policy, workspace_id, occurrence_id)
                .map_err(|_| SemanticLibraryError::InvalidRequest)?
        };
        let Some(occurrence) = occurrence else {
            return Ok(None);
        };
        let root_id = if matches!(access, SemanticAccessContext::Host) {
            authorized_root_id.ok_or(SemanticLibraryError::NotFound)?
        } else {
            occurrence
                .scopes()
                .iter()
                .find(|scope| scope.workspace_id() == workspace_id)
                .map(|scope| scope.root_id())
                .ok_or(SemanticLibraryError::NotFound)?
        };
        Ok(Some(ResolvedSemanticOccurrence {
            entry_id: occurrence.entry_id(),
            location: occurrence.location().clone(),
            root_id,
            available: data.catalog.source_availability(occurrence_id)
                == Some(core::SourceAvailability::Available),
        }))
    }

    /// Resolves one exact host-authorized entry to its opaque worker scope.
    pub fn resolve_summary_document(
        &self,
        access: &SemanticAccessContext,
        workspace_id: WorkspaceId,
        entry_id: fm_domain::EntryId,
        location: &Location,
    ) -> Result<Option<ResolvedSummaryDocument>, SemanticLibraryError> {
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.data()?;
        let Some(candidate) = data.catalog.occurrence_at(entry_id, location) else {
            return Ok(None);
        };
        let Some(occurrence) = data
            .catalog
            .authorized_occurrence(&data.policy, workspace_id, candidate.id())
            .map_err(|_| SemanticLibraryError::InvalidRequest)?
        else {
            return Ok(None);
        };
        if data.catalog.source_availability(occurrence.id())
            != Some(core::SourceAvailability::Available)
        {
            return Ok(None);
        }
        let tenant_id = semantic_worker_tenant(access, workspace_id)?;
        Ok(Some(ResolvedSummaryDocument {
            tenant_id,
            library_id: data.policy.library().id().to_string(),
            document_id: occurrence.document_id().to_string(),
        }))
    }

    /// Resolves a user-visible Ask scope into current worker authorization.
    pub fn resolve_rag_scope(
        &self,
        access: &SemanticAccessContext,
        workspace_id: WorkspaceId,
        selection: &RagScopeSelection,
        question: String,
        policy: RagRetrievalPolicy,
    ) -> Result<ResolvedRagScope, SemanticLibraryError> {
        let sources = self.resolve_scope_sources(access, workspace_id, selection, true)?;
        Ok(ResolvedRagScope {
            retrieval: RagRetrievalRequest {
                question,
                filters: QueryFilters {
                    tenant_id: sources.tenant_id,
                    library_id: Some(sources.library_id),
                    include_unavailable: true,
                    ..QueryFilters::default()
                },
                additional_tenant_ids: sources.additional_tenant_ids,
                source_restriction: RagSourceRestriction {
                    allowed_source_ids: sources.allowed_source_ids,
                },
                current_hashes: HashMap::new(),
                policy,
            },
            titles: sources.titles,
            eligible: sources.eligible,
            unavailable: sources.unavailable,
        })
    }

    /// Resolves a user-visible Structured Knowledge scope into current
    /// authorization.
    ///
    /// Knowledge search stays within the requested workspace, including an
    /// explicit whole-library selection; roots in other workspaces remain
    /// available to those workspaces without joining this search.
    pub fn resolve_knowledge_scope(
        &self,
        access: &SemanticAccessContext,
        workspace_id: WorkspaceId,
        selection: &RagScopeSelection,
    ) -> Result<ResolvedKnowledgeScope, SemanticLibraryError> {
        let sources = self.resolve_scope_sources(access, workspace_id, selection, false)?;
        let media = self.status(access)?.gemma_media;
        Ok(ResolvedKnowledgeScope {
            filters: QueryFilters {
                tenant_id: sources.tenant_id,
                library_id: Some(sources.library_id),
                // A desktop tenant *is* the workspace, so naming the workspace
                // explicitly narrows nothing but keeps the exact scope on the
                // wire. A server tenant spans workspaces and its worker rows
                // are written per ingesting workspace, so a workspace filter
                // there could hide evidence that is authorized through a later
                // co-enrolment; the exact source restriction covers that case.
                workspace_id: matches!(access, SemanticAccessContext::Host)
                    .then(|| workspace_id.to_string()),
                include_unavailable: true,
                ..QueryFilters::default()
            },
            additional_tenant_ids: sources.additional_tenant_ids,
            // Whole-library and enrolled-root scopes are exactly representable
            // by worker filters. Folder, semantic-result, and selected-file
            // scopes are not, so they are described by their exact authorized
            // source identities instead.
            filters_are_exact: matches!(
                selection,
                RagScopeSelection::EntireLibrary | RagScopeSelection::EnrolledRoots(_)
            ),
            allowed_source_ids: sources.allowed_source_ids,
            sources_by_root: sources.sources_by_root,
            unavailable_source_ids: sources.unavailable_source_ids,
            fingerprints: sources.fingerprints,
            titles: sources.titles,
            eligible: sources.eligible,
            media,
        })
    }

    /// Enumerates the exact authorized occurrences of one visible scope.
    pub(crate) fn resolve_scope_sources(
        &self,
        access: &SemanticAccessContext,
        workspace_id: WorkspaceId,
        selection: &RagScopeSelection,
        cross_workspace: bool,
    ) -> Result<ResolvedScopeSources, SemanticLibraryError> {
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.data()?;
        let host_entire_library = cross_workspace
            && matches!(access, SemanticAccessContext::Host)
            && matches!(selection, RagScopeSelection::EntireLibrary);
        let requested_results = match selection {
            RagScopeSelection::SemanticResults(ids) => Some(ids.iter().collect::<HashSet<_>>()),
            _ => None,
        };
        let requested_roots = match selection {
            RagScopeSelection::EnrolledRoots(ids) => {
                Some(ids.iter().copied().collect::<HashSet<_>>())
            }
            _ => None,
        };
        if let RagScopeSelection::CurrentFolder(folder) = selection {
            let authorized = data.policy.roots().values().any(|root| {
                root.applies_to(workspace_id)
                    && root.location().provider_id == folder.provider_id
                    && (root.location() == folder
                        || (root.recursive()
                            && location_is_within_uri(&folder.uri, &root.location().uri)))
            });
            if !authorized {
                return Err(SemanticLibraryError::InvalidRequest);
            }
        }
        if let Some(root_ids) = &requested_roots
            && root_ids.iter().any(|root_id| {
                data.policy
                    .root(*root_id)
                    .is_none_or(|root| !root.applies_to(workspace_id))
            })
        {
            return Err(SemanticLibraryError::InvalidRequest);
        }
        let mut matched_selected = match selection {
            RagScopeSelection::SelectedFiles(targets) => vec![false; targets.len()],
            _ => Vec::new(),
        };
        let mut allowed_source_ids = BTreeSet::new();
        let mut sources_by_root: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut unavailable_source_ids = BTreeSet::new();
        let mut fingerprints = HashMap::new();
        let mut tenant_ids = BTreeSet::new();
        let mut titles = HashMap::new();
        let mut unavailable = 0u64;
        for candidate in data.catalog.occurrences() {
            let occurrence = if host_entire_library {
                let mut authorized = None;
                for scope in candidate.scopes() {
                    if let Some(occurrence) = data
                        .catalog
                        .authorized_occurrence(&data.policy, scope.workspace_id(), candidate.id())
                        .map_err(|_| SemanticLibraryError::InvalidRequest)?
                    {
                        authorized = Some(occurrence);
                        break;
                    }
                }
                authorized
            } else {
                data.catalog
                    .authorized_occurrence(&data.policy, workspace_id, candidate.id())
                    .map_err(|_| SemanticLibraryError::InvalidRequest)?
            };
            let Some(occurrence) = occurrence else {
                continue;
            };
            let selected = match selection {
                RagScopeSelection::EntireLibrary => true,
                RagScopeSelection::SelectedFiles(targets) => {
                    let mut matched = false;
                    for (index, (entry, location)) in targets.iter().enumerate() {
                        if occurrence.entry_id() == *entry && occurrence.location() == location {
                            matched_selected[index] = true;
                            matched = true;
                        }
                    }
                    matched
                }
                RagScopeSelection::CurrentFolder(folder) => {
                    occurrence.location().provider_id == folder.provider_id
                        && location_is_within_uri(&occurrence.location().uri, &folder.uri)
                }
                RagScopeSelection::SemanticResults(_) => requested_results
                    .as_ref()
                    .is_some_and(|ids| ids.contains(&occurrence.id().to_string())),
                RagScopeSelection::EnrolledRoots(_) => occurrence.scopes().iter().any(|scope| {
                    scope.workspace_id() == workspace_id
                        && requested_roots
                            .as_ref()
                            .is_some_and(|ids| ids.contains(&scope.root_id()))
                }),
            };
            if !selected {
                continue;
            }
            let source_id = occurrence.id().to_string();
            if data.catalog.source_availability(occurrence.id())
                != Some(core::SourceAvailability::Available)
            {
                unavailable = unavailable.saturating_add(1);
                unavailable_source_ids.insert(source_id.clone());
            }
            if let Some(document) = data.catalog.document(occurrence.document_id()) {
                fingerprints.insert(
                    source_id.clone(),
                    document.content_fingerprint().as_str().to_owned(),
                );
            }
            for scope in occurrence.scopes() {
                let requested_root = requested_roots
                    .as_ref()
                    .is_none_or(|root_ids| root_ids.contains(&scope.root_id()));
                if requested_root && (scope.workspace_id() == workspace_id || host_entire_library) {
                    sources_by_root
                        .entry(scope.root_id().to_string())
                        .or_default()
                        .insert(source_id.clone());
                }
            }
            let title = occurrence
                .location()
                .uri
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .filter(|value| !value.is_empty())
                .unwrap_or("Indexed document")
                .to_owned();
            titles.insert(source_id.clone(), title);
            allowed_source_ids.insert(source_id);
            if host_entire_library {
                tenant_ids.extend(
                    occurrence
                        .scopes()
                        .iter()
                        .map(|scope| scope.workspace_id().to_string()),
                );
            }
        }
        if matched_selected.iter().any(|matched| !matched)
            || requested_results
                .as_ref()
                .is_some_and(|requested| requested.len() != allowed_source_ids.len())
        {
            return Err(SemanticLibraryError::InvalidRequest);
        }
        let eligible = u64::try_from(allowed_source_ids.len())
            .map_err(|_| SemanticLibraryError::InvalidRequest)?;
        if !host_entire_library {
            tenant_ids.insert(semantic_worker_tenant(access, workspace_id)?);
        }
        if tenant_ids.is_empty() {
            tenant_ids.insert(semantic_worker_tenant(access, workspace_id)?);
        }
        let tenant_id = tenant_ids
            .pop_first()
            .ok_or(SemanticLibraryError::InvalidRequest)?;
        Ok(ResolvedScopeSources {
            tenant_id,
            additional_tenant_ids: tenant_ids,
            library_id: data.policy.library().id().to_string(),
            allowed_source_ids,
            sources_by_root,
            unavailable_source_ids,
            fingerprints,
            titles,
            eligible,
            unavailable,
        })
    }

    pub(crate) fn unresolved_authority(&self) -> SemanticLibraryAuthority {
        match &self.backend {
            SemanticLibraryBackend::Unavailable { authority } => *authority,
            SemanticLibraryBackend::Managed(managed) => managed.authority,
        }
    }

    /// Resolves the managed backend of this service instance.
    ///
    /// Deferred desktop composition happens one level up, in
    /// [`SemanticLibraryComposition`], which re-reads authoritative component
    /// state on every operation and replaces this whole service when its roots
    /// or model identity change. A service instance is therefore permanently
    /// bound to exactly one library.
    pub(crate) fn resolved_backend(&self) -> Option<Arc<ManagedSemanticLibrary>> {
        match &self.backend {
            SemanticLibraryBackend::Unavailable { .. } => None,
            SemanticLibraryBackend::Managed(managed) => Some(Arc::clone(managed)),
        }
    }

    pub(crate) fn managed_backend(
        &self,
    ) -> Result<Arc<ManagedSemanticLibrary>, SemanticLibraryError> {
        self.resolved_backend()
            .ok_or(SemanticLibraryError::Unavailable)
    }

    /// Resolves a backend this process may maintain with internal
    /// reconciliation commits; an attached library is maintained only by the
    /// host process that owns it.
    pub(crate) fn maintainable_backend(
        &self,
    ) -> Result<Arc<ManagedSemanticLibrary>, SemanticLibraryError> {
        let managed = self.managed_backend()?;
        if managed.attached {
            return Err(SemanticLibraryError::AccessDenied);
        }
        Ok(managed)
    }
}
