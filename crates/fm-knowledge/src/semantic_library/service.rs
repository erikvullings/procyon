use super::*;

impl SemanticLibraryService {
    /// Creates an inert capability that does no filesystem or network work.
    #[must_use]
    pub const fn unavailable() -> Self {
        Self {
            backend: SemanticLibraryBackend::Unavailable {
                authority: SemanticLibraryAuthority::Unavailable,
            },
        }
    }

    /// Creates an inert administrator-provisioned status capability.
    #[must_use]
    pub const fn administrator_provisioned_unconfigured() -> Self {
        Self {
            backend: SemanticLibraryBackend::Unavailable {
                authority: SemanticLibraryAuthority::AdministratorProvisioned,
            },
        }
    }

    /// Creates an explicitly rooted desktop-managed library.
    ///
    /// Construction is inert: no directories or policy files are created until
    /// the first successful mutation.
    ///
    /// # Errors
    ///
    /// Rejects an invalid model identity or resource profile.
    pub fn desktop_managed(
        configuration: SemanticLibraryConfiguration,
        estimator: Arc<dyn SemanticEnrolmentEstimator>,
    ) -> Result<Self, SemanticLibraryError> {
        Ok(Self {
            backend: SemanticLibraryBackend::Managed(Arc::new(build_managed(
                configuration,
                SemanticLibraryAuthority::DesktopManaged,
                false,
                false,
                estimator,
                None,
            )?)),
        })
    }

    /// Opens the desktop host's device-local library read-only from another
    /// process on the same device, such as an operator-attached `fm-server`.
    ///
    /// The desktop host keeps sole ownership: callers may only read status
    /// and query through the device principal
    /// ([`SemanticAccessContext::Host`]). Every user mutation is denied by the
    /// read-only capability set, and internal reconciliation commits — root
    /// availability, identity observation, reconciliation, and worker feed
    /// planning — are refused so the attached process never maintains the
    /// library behind the desktop host's back.
    ///
    /// # Errors
    ///
    /// Rejects an invalid model identity or resource profile.
    pub fn desktop_attached_read_only(
        configuration: SemanticLibraryConfiguration,
        estimator: Arc<dyn SemanticEnrolmentEstimator>,
    ) -> Result<Self, SemanticLibraryError> {
        let mut managed = build_managed(
            configuration,
            SemanticLibraryAuthority::DesktopManaged,
            true,
            false,
            estimator,
            None,
        )?;
        managed.attached = true;
        Ok(Self {
            backend: SemanticLibraryBackend::Managed(Arc::new(managed)),
        })
    }

    /// Creates a read-only, single-private server library owned by one
    /// administrator.
    ///
    /// The administrator identity is the library's access-control list, not the
    /// caller: every call still supplies its own [`SemanticAccessContext`].
    ///
    /// # Errors
    ///
    /// Rejects an invalid model identity or resource profile.
    pub fn server_single_private(
        configuration: SemanticLibraryConfiguration,
        administrator: SemanticServerIdentity,
        enrolment_policy: core::ServerEnrolmentPolicy,
        quotas: core::HardQuotas,
        estimator: Arc<dyn SemanticEnrolmentEstimator>,
    ) -> Result<Self, SemanticLibraryError> {
        Ok(Self {
            backend: SemanticLibraryBackend::Managed(Arc::new(build_managed(
                configuration,
                SemanticLibraryAuthority::AdministratorProvisioned,
                true,
                false,
                estimator,
                Some((administrator, enrolment_policy, quotas)),
            )?)),
        })
    }

    /// Creates the initial read-only server posture with local-only enrolment
    /// policy and default hard quotas.
    ///
    /// # Errors
    ///
    /// Rejects an invalid model identity or resource profile.
    pub fn server_single_private_read_only(
        configuration: SemanticLibraryConfiguration,
        administrator: SemanticServerIdentity,
        estimator: Arc<dyn SemanticEnrolmentEstimator>,
    ) -> Result<Self, SemanticLibraryError> {
        Self::server_single_private(
            configuration,
            administrator,
            core::ServerEnrolmentPolicy::local_only(),
            core::HardQuotas::default(),
            estimator,
        )
    }

    /// Creates the deterministic no-filesystem mock state machine.
    #[must_use]
    pub fn deterministic_mock() -> Self {
        let library = core::DeviceLibraryIdentity::new(
            core::LibraryId::from_uuid(Uuid::from_u128(0x179)),
            core::ModelIdentity::new(
                "mock-semantic-model",
                "mock-revision-1",
                384,
                "mock-embedding-space",
            )
            .expect("static model identity"),
        );
        let configuration = SemanticLibraryConfiguration::new(
            PathBuf::from("mock/config"),
            PathBuf::from("mock/semantic-data"),
            library,
            core::ResourceProfile {
                kind: core::ResourceProfileKind::Balanced,
                budgets: core::ResourceBudgets::default(),
            },
        );
        let estimate = SemanticEnrolmentEstimate {
            completeness: SemanticEstimateCompleteness::Partial,
            estimated_files: Some(42),
            estimated_source_bytes: Some(4_200),
            estimated_extracted_bytes: Some(1_200),
            estimated_vector_bytes: Some(800),
            skipped_reason_counts: core::EligibilityReasonCounts::from_decisions([
                core::EligibilityDecision::Skipped([core::EligibilityReason::Hidden].into()),
                core::EligibilityDecision::Skipped(
                    [core::EligibilityReason::UnsupportedMime].into(),
                ),
            ]),
            missing_model_download_bytes: Some(500),
            unavailable_reason: None,
            filesystem_identity: Some(SemanticRootIdentity::new("mock-volume", "mock-folder")),
        };
        Self {
            backend: SemanticLibraryBackend::Managed(Arc::new(
                build_managed(
                    configuration,
                    SemanticLibraryAuthority::DeterministicMock,
                    false,
                    true,
                    Arc::new(FixedSemanticEnrolmentEstimator::new(estimate)),
                    None,
                )
                .expect("static mock policy"),
            )),
        }
    }

    /// Replaces the cleanup executor that advances destructive categories.
    #[must_use]
    pub fn with_cleanup_executor(mut self, executor: Arc<dyn SemanticCleanupExecutor>) -> Self {
        if let SemanticLibraryBackend::Managed(managed) = &mut self.backend
            && let Some(managed) = Arc::get_mut(managed)
        {
            managed.cleanup = executor;
        }
        self
    }

    /// Adds an observer told about every confirmed exclusion.
    #[must_use]
    pub fn with_exclusion_observer(self, observer: Arc<dyn SemanticExclusionObserver>) -> Self {
        self.register_exclusion_observer(observer);
        self
    }

    /// Adds an observer told about every confirmed exclusion, to a library that is already
    /// shared (a desktop library is composed lazily and rebuilt when components change, so its
    /// observers are registered after composition). Registering the same observer again is a
    /// no-op.
    pub fn register_exclusion_observer(&self, observer: Arc<dyn SemanticExclusionObserver>) {
        if let SemanticLibraryBackend::Managed(managed) = &self.backend {
            let mut observers = managed
                .exclusion_observers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !observers.iter().any(|known| Arc::ptr_eq(known, &observer)) {
                observers.push(observer);
            }
        }
    }

    /// Replaces the observer consulted before every durable commit step.
    #[must_use]
    pub fn with_commit_observer(mut self, observer: Arc<dyn SemanticCommitObserver>) -> Self {
        if let SemanticLibraryBackend::Managed(managed) = &mut self.backend
            && let Some(managed) = Arc::get_mut(managed)
        {
            managed.commit_observer = observer;
        }
        self
    }

    /// Reports authority and the operations *this caller* may perform, without
    /// touching storage.
    ///
    /// The caller matters: one process serves one router over one service, so
    /// advertising the administrator's operation list to every principal would
    /// tell a denied server user that enrolment and destructive exclusion are
    /// available and only fail them at the next call. A principal the library's
    /// access-control list rejects therefore receives no operations at all.
    #[must_use]
    pub fn capabilities(&self, access: &SemanticAccessContext) -> SemanticLibraryCapabilities {
        match self.resolved_backend() {
            None => SemanticLibraryCapabilities {
                authority: self.unresolved_authority(),
                // An unconfigured administrator-provisioned server still
                // reports its status surface, but only to a principal that an
                // eventual library would accept: an anonymous caller is not
                // one.
                operations: if self.unresolved_authority()
                    == SemanticLibraryAuthority::AdministratorProvisioned
                    && matches!(access, SemanticAccessContext::Server(_))
                {
                    vec![
                        SemanticLibraryOperation::ViewStatus,
                        SemanticLibraryOperation::ViewFolderStatus,
                    ]
                } else {
                    Vec::new()
                },
            },
            Some(managed) => SemanticLibraryCapabilities {
                authority: managed.authority,
                operations: if managed.authorize(access).is_err() {
                    Vec::new()
                } else if managed.read_only {
                    vec![
                        SemanticLibraryOperation::ViewStatus,
                        SemanticLibraryOperation::ViewFolderStatus,
                    ]
                } else {
                    let mut operations = vec![
                        SemanticLibraryOperation::ViewStatus,
                        SemanticLibraryOperation::ViewFolderStatus,
                        SemanticLibraryOperation::PreviewEnrolment,
                        SemanticLibraryOperation::Enrol,
                        SemanticLibraryOperation::PlanExclusion,
                        SemanticLibraryOperation::ConfirmExclusion,
                        SemanticLibraryOperation::ResumeCleanup,
                        SemanticLibraryOperation::Pause,
                        SemanticLibraryOperation::Resume,
                        SemanticLibraryOperation::UpdateEligibilityOverrides,
                        SemanticLibraryOperation::UpdateRootWorkspaces,
                    ];
                    if managed
                        .initial_policy
                        .library()
                        .model()
                        .gemma_media()
                        .is_some()
                    {
                        operations.push(SemanticLibraryOperation::UpdateGemmaMedia);
                    }
                    operations
                },
            },
        }
    }

    /// Fails before any request location or storage is used when an operation
    /// is unavailable for the active authority and caller.
    ///
    /// # Errors
    ///
    /// Returns [`SemanticLibraryError::AuthorityDenied`].
    pub fn ensure_operation_allowed(
        &self,
        access: &SemanticAccessContext,
        operation: SemanticLibraryOperation,
    ) -> Result<(), SemanticLibraryError> {
        let capabilities = self.capabilities(access);
        if capabilities.supports(operation) {
            Ok(())
        } else {
            Err(SemanticLibraryError::AuthorityDenied {
                authority: capabilities.authority(),
                operation,
            })
        }
    }

    /// Returns a safe policy/catalog/state projection.
    ///
    /// # Errors
    ///
    /// Returns an authorization, lock, or persistence failure.
    pub fn status(
        &self,
        access: &SemanticAccessContext,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let Some(managed) = self.resolved_backend() else {
            return Ok(SemanticLibraryStatus::unavailable());
        };
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.data()?.clone();
        Ok(project_status(&data))
    }

    /// Returns effective consent and source availability for an active folder.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, lock, or persistence failure.
    pub fn folder_status(
        &self,
        access: &SemanticAccessContext,
        context: &SemanticFolderContext,
    ) -> Result<SemanticFolderStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::ViewFolderStatus)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.data()?;
        let consent = data
            .policy
            .consent_state(&context.location)
            .map_err(map_policy_error)?;
        Ok(project_folder_status(
            consent,
            &data.policy,
            &data.catalog,
            context.workspace_id,
        ))
    }

    /// Creates a bounded disclosure and opaque confirmation without changing
    /// durable consent.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, request-validation, lock, or
    /// persistence failure.
    pub fn preview_enrolment(
        &self,
        access: &SemanticAccessContext,
        context: SemanticFolderContext,
        recursive: bool,
    ) -> Result<SemanticEnrolmentPreview, SemanticLibraryError> {
        self.preview_enrolment_with_pdf_image_policy(access, context, recursive, false, None)
    }

    /// Creates a bounded enrolment disclosure with an additional, validated
    /// per-root PDF page-image choice.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, request-validation, lock, or
    /// persistence failure.
    pub fn preview_enrolment_with_pdf_image_policy(
        &self,
        access: &SemanticAccessContext,
        context: SemanticFolderContext,
        recursive: bool,
        pdf_images_enabled: bool,
        pdf_image_page_budget: Option<u32>,
    ) -> Result<SemanticEnrolmentPreview, SemanticLibraryError> {
        self.preview_enrolment_with_options(
            access,
            context,
            recursive,
            pdf_images_enabled,
            pdf_image_page_budget,
            None,
        )
    }

    /// Creates a bounded enrolment disclosure with every per-root choice: the
    /// PDF page-image policy and, for a single JSON Lines file, which keys to
    /// index. A mapping is only valid on a non-recursive root, which is how a
    /// file (not a folder) is enrolled.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, request-validation, lock, or
    /// persistence failure.
    pub fn preview_enrolment_with_options(
        &self,
        access: &SemanticAccessContext,
        context: SemanticFolderContext,
        recursive: bool,
        pdf_images_enabled: bool,
        pdf_image_page_budget: Option<u32>,
        jsonl_mapping: Option<core::JsonlRecordMapping>,
    ) -> Result<SemanticEnrolmentPreview, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::PreviewEnrolment)?;
        if jsonl_mapping.is_some() && recursive {
            return Err(SemanticLibraryError::InvalidRequest);
        }
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        if context.location.provider_id.as_str() != "local" {
            return Err(SemanticLibraryError::InvalidRequest);
        }
        let mut locked = managed.lock()?;
        let (existing_root, revision, budgets, gemma_images_allowed) = {
            let data = locked.data()?;
            data.policy
                .consent_state(&context.location)
                .map_err(map_policy_error)?;
            (
                data.policy
                    .roots()
                    .values()
                    .find(|root| root.location() == &context.location)
                    .cloned(),
                data.policy.revision(),
                data.policy.resource_profile().budgets,
                data.policy
                    .library()
                    .model()
                    .gemma_media()
                    .is_some_and(|media| media.images),
            )
        };
        let expected_budget = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            None
        } else {
            Some(core::CPU_PDF_IMAGE_PAGE_BUDGET)
        };
        if (pdf_images_enabled
            && (!gemma_images_allowed || pdf_image_page_budget != expected_budget))
            || (!pdf_images_enabled && pdf_image_page_budget.is_some())
        {
            return Err(SemanticLibraryError::InvalidRequest);
        }
        let deterministic = managed.deterministic;
        let root_id = match existing_root.as_ref() {
            Some(root) => root.id(),
            None => next_root_id(&mut locked.cache, deterministic),
        };
        let estimate = managed.estimator.estimate(&context.location, recursive);
        let filesystem_identity = estimate
            .filesystem_identity
            .as_ref()
            .map(|identity| {
                core::FilesystemIdentity::new(&identity.volume_id, &identity.file_id)
                    .map_err(map_policy_error)
            })
            .transpose()?;
        let root_was_all_workspaces = existing_root
            .as_ref()
            .is_some_and(core::EnrolledRoot::is_all_workspaces);
        let mut root = existing_root.unwrap_or_else(|| {
            core::EnrolledRoot::new(
                root_id,
                context.location.clone(),
                filesystem_identity,
                recursive,
            )
        });
        root.set_pdf_image_policy(pdf_images_enabled, pdf_image_page_budget)
            .map_err(map_policy_error)?;
        root.set_jsonl_mapping(jsonl_mapping.clone())
            .map_err(map_policy_error)?;
        if !root_was_all_workspaces {
            root.attach_workspace(context.workspace_id);
        }
        let confirmation_id = next_confirmation(&mut locked.cache, deterministic, "enrol");
        locked.cache.enrolment_confirmations.insert(
            confirmation_id.clone(),
            PendingEnrolment {
                revision,
                context: context.clone(),
                root,
                estimate: estimate.clone(),
            },
        );
        Ok(SemanticEnrolmentPreview {
            confirmation_id,
            policy_revision: revision,
            location: context.location,
            recursive,
            pdf_images_enabled,
            pdf_image_page_budget,
            jsonl_mapping,
            estimate: project_estimate(&estimate, budgets),
            normalized_excerpts_retained_locally: true,
        })
    }

    /// Confirms one live enrolment preview.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, stale-confirmation,
    /// lock, or persistence failure.
    pub fn confirm_enrolment(
        &self,
        access: &SemanticAccessContext,
        confirmation_id: &str,
        expected_revision: u64,
        context: &SemanticFolderContext,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::Enrol)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.checked_data(expected_revision)?.clone();
        let pending = locked
            .cache
            .enrolment_confirmations
            .get(confirmation_id)
            .cloned()
            .ok_or(SemanticLibraryError::StaleConfirmation)?;
        if pending.revision != expected_revision || pending.context != *context {
            return Err(SemanticLibraryError::StaleConfirmation);
        }
        let root_id = if let Some(existing) = next
            .policy
            .roots()
            .values()
            .find(|root| root.location() == &context.location)
            .map(core::EnrolledRoot::id)
        {
            let root = next
                .policy
                .root_mut(existing)
                .ok_or(SemanticLibraryError::NotFound)?;
            if !root.is_all_workspaces() {
                root.attach_workspace(context.workspace_id);
            }
            root.set_pdf_image_policy(
                pending.root.pdf_images_enabled(),
                pending.root.pdf_image_page_budget(),
            )
            .map_err(map_policy_error)?;
            root.set_jsonl_mapping(pending.root.jsonl_mapping().cloned())
                .map_err(map_policy_error)?;
            // A removed root keeps its record behind an exclusion on its own
            // location; adding it again must lift that, or the root stays
            // invisible and is never indexed.
            next.policy
                .restore_root(existing)
                .map_err(map_policy_error)?;
            existing
        } else {
            let root_id = pending.root.id();
            next.policy
                .enrol_root(pending.root)
                .map_err(map_policy_error)?;
            // A root the user just reviewed through a live preview is
            // reachable by construction; an already-enrolled root keeps
            // whatever availability its last identity proof established.
            next.catalog.mark_root_available(root_id);
            root_id
        };
        // The skip reasons are part of the disclosure the user consented to,
        // so they are written inside the same durable transaction rather than
        // cached in memory and lost on restart.
        next.state
            .set_eligibility_reason_counts(root_id, pending.estimate.skipped_reason_counts.clone());
        locked.commit(next, core::LibraryOperation::Enrolment)?;
        locked.status()
    }
}
