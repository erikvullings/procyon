use super::locked::LockedLibrary;
use super::*;

pub(crate) fn build_managed(
    configuration: SemanticLibraryConfiguration,
    authority: SemanticLibraryAuthority,
    read_only: bool,
    deterministic: bool,
    estimator: Arc<dyn SemanticEnrolmentEstimator>,
    server: Option<(
        SemanticServerIdentity,
        core::ServerEnrolmentPolicy,
        core::HardQuotas,
    )>,
) -> Result<ManagedSemanticLibrary, SemanticLibraryError> {
    let policy = core::SemanticLibraryPolicy::new(
        configuration.library.clone(),
        configuration.resource_profile,
    )
    .map_err(map_policy_error)?;
    let library_id = policy.library().id();
    let server_access = server.map(|(administrator, enrolment_policy, quotas)| ServerAccess {
        policy: core::ServerPolicy::single_private(
            administrator.tenant_id,
            library_id,
            administrator.user_id,
            enrolment_policy,
            quotas,
        ),
        library_id,
    });
    let initial_data = deterministic.then(|| LibraryData {
        policy: policy.clone(),
        catalog: core::SemanticCatalog::new(library_id),
        state: core::SemanticLibraryState::new(library_id),
    });
    let durable_revision = initial_data.as_ref().map(|data| data.policy.revision());
    Ok(ManagedSemanticLibrary {
        authority,
        read_only,
        attached: false,
        deterministic,
        coordinator: (!deterministic).then(|| {
            core::SemanticLibraryCoordinator::new(
                configuration.configuration_directory,
                configuration.semantic_data_root,
            )
        }),
        initial_policy: policy,
        estimator,
        cleanup: Arc::new(CatalogSemanticCleanupExecutor),
        exclusion_observers: Mutex::new(Vec::new()),
        commit_observer: Arc::new(PermissiveSemanticCommitObserver),
        server_access,
        cache: Mutex::new(LibraryCache {
            data: initial_data,
            durable_revision,
            next_id: 1,
            enrolment_confirmations: BTreeMap::new(),
            exclusion_confirmations: BTreeMap::new(),
            pending_workspace_detachments: HashSet::new(),
        }),
    })
}

impl ManagedSemanticLibrary {
    /// Authorizes exactly one call from the caller-supplied context.
    ///
    /// A server-provisioned library only accepts an authenticated server
    /// principal that its own policy authorizes; a device-local library only
    /// accepts the host user. A context of the wrong kind is denied rather
    /// than upgraded, so a server request can never borrow desktop authority.
    pub(crate) fn authorize(
        &self,
        access: &SemanticAccessContext,
    ) -> Result<(), SemanticLibraryError> {
        match (&self.server_access, access) {
            (Some(server), SemanticAccessContext::Server(identity)) => server
                .policy
                .authorize(&core::AccessContext::new(
                    identity.tenant_id.clone(),
                    server.library_id,
                    identity.user_id.clone(),
                ))
                .map(|_| ())
                .map_err(|_| SemanticLibraryError::AccessDenied),
            (None, SemanticAccessContext::Host) => Ok(()),
            // The deterministic mock is an in-memory fixture with no tenant
            // isolation and no filesystem: it serves whichever authenticated
            // principal its host supplies, so the browser and desktop mock
            // runtimes behave identically. An anonymous caller is still denied.
            (None, SemanticAccessContext::Server(_)) if self.deterministic => Ok(()),
            _ => Err(SemanticLibraryError::AccessDenied),
        }
    }

    /// Rejects durable state that belongs to a different library or model than
    /// the one this service was configured with.
    ///
    /// A semantic-data root or configuration directory can be restored from a
    /// backup, copied between profiles, or left behind by a model migration.
    /// Adopting whatever policy is found there would silently expose another
    /// library's enrolled roots — and, on a server, roots the access-control
    /// list was never written for — so the mismatch is a typed failure and the
    /// old library is neither projected nor mutated.
    pub(crate) fn ensure_configured_identity(
        &self,
        policy: &core::SemanticLibraryPolicy,
    ) -> Result<(), SemanticLibraryError> {
        let configured = self.initial_policy.library();
        if policy.library() != configured {
            return Err(SemanticLibraryError::IncompatibleLibraryIdentity);
        }
        if self
            .server_access
            .as_ref()
            .is_some_and(|server| server.library_id != policy.library().id())
        {
            return Err(SemanticLibraryError::IncompatibleLibraryIdentity);
        }
        Ok(())
    }

    /// Returns the tenant every worker decision is stamped with, derived only
    /// from the already-authorized caller.
    ///
    /// A device-local library has no tenant administration, so it uses one
    /// fixed opaque device tenant rather than accepting a caller-supplied one.
    pub(crate) fn tenant_for(
        &self,
        access: &SemanticAccessContext,
    ) -> Result<core::TenantId, SemanticLibraryError> {
        match access {
            SemanticAccessContext::Server(identity) => Ok(identity.tenant_id.clone()),
            SemanticAccessContext::Host => {
                core::TenantId::new(DEVICE_LOCAL_TENANT_ID).map_err(|_| {
                    // The constant is validated by its own unit test.
                    SemanticLibraryError::InvalidRequest
                })
            }
            SemanticAccessContext::Anonymous => Err(SemanticLibraryError::AccessDenied),
        }
    }

    /// Records a detachment obligation for a workspace that no longer exists.
    pub(crate) fn queue_workspace_detachment(&self, workspace_id: WorkspaceId) {
        if let Ok(mut cache) = self.cache.lock() {
            cache.pending_workspace_detachments.insert(workspace_id);
        }
    }

    /// Takes the in-process cache lock and then the cross-process library lock.
    ///
    /// The order is fixed everywhere, and the returned value owns both, so a
    /// mutation can recover, reload, check, mutate, commit, and refresh its
    /// cache without any window for another thread or process.
    pub(crate) fn lock(&self) -> Result<LockedLibrary<'_>, SemanticLibraryError> {
        let cache = self
            .cache
            .lock()
            .map_err(|_| SemanticLibraryError::StateUnavailable)?;
        let session = match &self.coordinator {
            Some(coordinator) => Some(coordinator.lock().map_err(map_store_error)?),
            None => None,
        };
        Ok(LockedLibrary {
            managed: self,
            cache,
            session,
        })
    }
}
