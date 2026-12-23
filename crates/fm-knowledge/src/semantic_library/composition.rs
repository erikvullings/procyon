use super::*;

/// Backend-authoritative inputs a desktop library is composed from.
///
/// Composition is only allowed to be cached while every one of these is
/// unchanged. Uninstalling components, moving the semantic-data root, or
/// migrating to another embedding model all change the library that *should*
/// exist, and a service cached across such a change would keep writing consent
/// and catalog records to the previous root or under the previous embedding
/// identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopCompositionKey {
    data_root: PathBuf,
    model_id: String,
    model_revision: String,
}

/// How a host composes its semantic-library capability.
///
/// Server and mock hosts are fixed at construction. A desktop host is
/// deliberately *not*: a device-local library needs a semantic-data root and an
/// exact embedding identity, and both only become known when the managed
/// components of task 0178 report an installed, activated model. Component
/// state is therefore re-read on every use and the composed service is keyed on
/// it, so installing, uninstalling, moving, or migrating components turns the
/// capability on, off, or over without a restart — and construction itself
/// stays completely inert.
pub enum SemanticLibraryComposition {
    /// A library supplied ready-made, as hosts and tests do.
    Fixed(Arc<SemanticLibraryService>),
    /// A desktop library composed from managed components once they report a data root.
    DesktopManagedComponents {
        /// Where the component settings live.
        configuration_directory: PathBuf,
        /// The composition last built, with the inputs it was built from.
        resolved: tokio::sync::Mutex<Option<(DesktopCompositionKey, Arc<SemanticLibraryService>)>>,
    },
    /// The desktop host's library, opened read-only by another process from
    /// the desktop profile's durable component state (no catalog, worker
    /// launch, or component authority is needed or granted).
    AttachedDesktop {
        /// The desktop profile the attached host shares.
        profile_directory: PathBuf,
        /// Folders the attached host may read.
        accessible_roots: Vec<PathBuf>,
        /// The composition last built, with the inputs it was built from.
        resolved: tokio::sync::Mutex<Option<(DesktopCompositionKey, Arc<SemanticLibraryService>)>>,
    },
}

/// Choices permanently bound to a separately initialized Gemma library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GemmaLibrarySetup {
    /// Fixed vector width.
    pub dimensions: u32,
    /// Fixed media permissions.
    pub media: core::GemmaMediaSelection,
    /// Default page-image device selected by the signed worker target.
    pub image_device: &'static str,
    /// Default CPU page-image budget; absent for the Metal target.
    pub pdf_image_page_budget: Option<u32>,
}

impl SemanticLibraryComposition {
    /// Reports whether a separate Gemma library can be set up.
    pub async fn gemma_setup(
        &self,
        components: &crate::semantic_components::SemanticComponentService,
    ) -> Result<Option<GemmaLibrarySetup>, SemanticLibraryError> {
        let Self::DesktopManagedComponents {
            configuration_directory,
            ..
        } = self
        else {
            return Ok(None);
        };
        let status = components
            .status()
            .await
            .map_err(|_| SemanticLibraryError::Unavailable)?;
        let data_root = status
            .data_root()
            .ok_or(SemanticLibraryError::Unavailable)?;
        let coordinator = core::SemanticLibraryCoordinator::new(
            configuration_directory.join("semantic-library-gemma"),
            data_root.join("library-gemma"),
        );
        let policy = match coordinator.load() {
            Ok(loaded) => Some(loaded.policy),
            Err(core::StoreError::PolicyMissing) => None,
            Err(error) => {
                tracing::error!(%error, "Gemma library choices could not be read");
                return Err(SemanticLibraryError::Persistence);
            }
        };
        policy
            .map(|policy| {
                let model = policy.library().model();
                Ok(GemmaLibrarySetup {
                    dimensions: model.dimensions(),
                    media: policy
                        .gemma_media()
                        .ok_or(SemanticLibraryError::IncompatibleLibraryIdentity)?,
                    image_device: if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
                        "metal"
                    } else {
                        "cpu"
                    },
                    pdf_image_page_budget: if cfg!(all(
                        target_os = "macos",
                        target_arch = "aarch64"
                    )) {
                        None
                    } else {
                        Some(core::CPU_PDF_IMAGE_PAGE_BUDGET)
                    },
                })
            })
            .transpose()
    }

    /// Starts an empty Gemma library after the person confirmed a fresh index.
    pub async fn initialize_gemma(
        &self,
        components: &crate::semantic_components::SemanticComponentService,
        dimensions: u32,
        media: core::GemmaMediaSelection,
    ) -> Result<(), SemanticLibraryError> {
        let Self::DesktopManagedComponents {
            configuration_directory,
            ..
        } = self
        else {
            return Err(SemanticLibraryError::Unavailable);
        };
        let model = core::ModelIdentity::embeddinggemma_2(dimensions, media)
            .map_err(|_| SemanticLibraryError::InvalidRequest)?;
        let profiles = components
            .catalog_profiles()
            .await
            .map_err(|_| SemanticLibraryError::Unavailable)?;
        if !profiles.iter().any(|profile| {
            profile.profile == crate::semantic_components::SemanticProfile::EmbeddingGemma2
                && profile.resolved_model.model_id() == "google-embeddinggemma-2"
                && profile.resolved_model.revision() == model.revision()
        }) {
            return Err(SemanticLibraryError::Unavailable);
        }
        let status = components
            .status()
            .await
            .map_err(|_| SemanticLibraryError::Unavailable)?;
        let data_root = status
            .data_root()
            .ok_or(SemanticLibraryError::Unavailable)?;
        let config = configuration_directory.join("semantic-library-gemma");
        let id = Uuid::new_v5(
            &Uuid::NAMESPACE_OID,
            format!("procyon-device-semantic-library-gemma:{}", config.display()).as_bytes(),
        );
        let library_id = core::LibraryId::from_uuid(id);
        let identity = core::DeviceLibraryIdentity::new(library_id, model);
        let policy = core::SemanticLibraryPolicy::new(
            identity.clone(),
            core::ResourceProfile {
                kind: core::ResourceProfileKind::Balanced,
                budgets: core::ResourceBudgets::default(),
            },
        )
        .map_err(|_| SemanticLibraryError::InvalidRequest)?;
        let coordinator =
            core::SemanticLibraryCoordinator::new(config, data_root.join("library-gemma"));
        let session = coordinator
            .lock()
            .map_err(|_| SemanticLibraryError::Persistence)?;
        match session.load() {
            Ok(existing) => {
                return if existing.policy.library() == &identity {
                    Ok(())
                } else {
                    Err(SemanticLibraryError::IncompatibleLibraryIdentity)
                };
            }
            Err(core::StoreError::PolicyMissing) => {}
            Err(error) => {
                tracing::error!(%error, "Gemma library state could not be read");
                return Err(SemanticLibraryError::Persistence);
            }
        }
        match session.initialize(&policy) {
            Ok(()) => Ok(()),
            Err(core::StoreError::AlreadyInitialized) => {
                Err(SemanticLibraryError::IncompatibleLibraryIdentity)
            }
            Err(error) => {
                tracing::error!(%error, "Gemma library initialization failed");
                Err(SemanticLibraryError::Persistence)
            }
        }
    }

    /// Builds the composition for a host runtime and its settings directory.
    pub fn new(
        runtime: fm_transport_dto::RuntimeKindDto,
        configuration_directory: impl Into<PathBuf>,
    ) -> Self {
        match runtime {
            fm_transport_dto::RuntimeKindDto::Mock => {
                Self::fixed(SemanticLibraryService::deterministic_mock())
            }
            // Server libraries are administrator provisioned: until an
            // administrator supplies roots and an identity there is nothing to
            // report but the authority itself.
            fm_transport_dto::RuntimeKindDto::BrowserServer => {
                Self::fixed(SemanticLibraryService::administrator_provisioned_unconfigured())
            }
            fm_transport_dto::RuntimeKindDto::Tauri => Self::DesktopManagedComponents {
                configuration_directory: configuration_directory.into(),
                resolved: tokio::sync::Mutex::new(None),
            },
        }
    }

    /// Wraps a ready-made library service.
    pub fn fixed(service: SemanticLibraryService) -> Self {
        Self::Fixed(Arc::new(service))
    }

    /// Whether this host is read-only attached to a desktop app's library.
    pub const fn is_attached_desktop(&self) -> bool {
        matches!(self, Self::AttachedDesktop { .. })
    }

    /// Composes the library of a host attached to a running desktop app.
    pub fn attached_desktop(
        profile_directory: impl Into<PathBuf>,
        accessible_roots: Vec<PathBuf>,
    ) -> Self {
        Self::AttachedDesktop {
            profile_directory: profile_directory.into(),
            accessible_roots,
            resolved: tokio::sync::Mutex::new(None),
        }
    }

    /// Resolves the library to use now, rebuilding it when the components changed.
    pub async fn resolve(
        &self,
        components: &crate::semantic_components::SemanticComponentService,
    ) -> Arc<SemanticLibraryService> {
        match self {
            Self::Fixed(service) => Arc::clone(service),
            Self::DesktopManagedComponents {
                configuration_directory,
                resolved,
            } => {
                let mut resolved = resolved.lock().await;
                // Reading component status is a pure read of durable state,
                // so re-evaluating it per operation costs no writes and cannot
                // create or activate anything by itself.
                let key = desktop_composition_key(components).await;
                let Some(key) = key else {
                    // Components were uninstalled, disabled, or never
                    // installed: drop any composed service so the capability
                    // reports itself unavailable instead of continuing to
                    // write to a root that is no longer managed.
                    *resolved = None;
                    return Arc::new(SemanticLibraryService::unavailable());
                };
                if let Some((cached_key, service)) = resolved.as_ref()
                    && *cached_key == key
                {
                    return Arc::clone(service);
                }
                let service = Arc::new(
                    desktop_library_from_components(components, configuration_directory)
                        .await
                        .unwrap_or_else(SemanticLibraryService::unavailable),
                );
                if matches!(
                    service.unresolved_authority(),
                    SemanticLibraryAuthority::Unavailable
                ) {
                    *resolved = None;
                } else {
                    *resolved = Some((key, Arc::clone(&service)));
                }
                service
            }
            Self::AttachedDesktop {
                profile_directory,
                accessible_roots,
                resolved,
            } => {
                let mut resolved = resolved.lock().await;
                let Some(key) = attached_desktop_composition_key(profile_directory) else {
                    *resolved = None;
                    return Arc::new(SemanticLibraryService::unavailable());
                };
                let service = match resolved.as_ref() {
                    Some((cached_key, service)) if *cached_key == key => Arc::clone(service),
                    _ => match attached_desktop_library(&key, profile_directory) {
                        Some(service) => {
                            let service = Arc::new(service);
                            *resolved = Some((key, Arc::clone(&service)));
                            service
                        }
                        None => {
                            *resolved = None;
                            return Arc::new(SemanticLibraryService::unavailable());
                        }
                    },
                };
                // Re-checked on every use because the desktop may enrol more
                // roots at any time: the library is exposed only while all of
                // it lies inside this host's accessible roots.
                if attached_roots_are_accessible(&service, accessible_roots) {
                    service
                } else {
                    tracing::warn!(
                        "attached desktop semantic library has roots outside the accessible roots; \
                         reporting it unavailable"
                    );
                    Arc::new(SemanticLibraryService::unavailable())
                }
            }
        }
    }
}

/// Reads the desktop profile's durable component state without recovering,
/// installing, or activating anything.
///
/// The desktop host shares one directory for configuration and app data, so
/// the profile directory is both the component-state parent and the default
/// semantic-data root parent.
fn attached_desktop_composition_key(
    profile_directory: &std::path::Path,
) -> Option<DesktopCompositionKey> {
    let state = fm_semantic_components::SemanticStateStore::new(
        profile_directory.join("semantic-components"),
    )
    .read_without_recovery(profile_directory)
    .map_err(|error| {
        tracing::debug!(%error, "attached desktop semantic component state is unavailable");
    })
    .ok()??;
    let active = state.active_model()?;
    Some(DesktopCompositionKey {
        data_root: state.data_root().path().to_path_buf(),
        model_id: active.identity().model_id().as_str().to_owned(),
        model_revision: active.identity().revision().as_str().to_owned(),
    })
}

/// Returns the desktop worker runtime directory below the profile's configured
/// semantic-data root, defaulting like the desktop host when no component
/// state has been persisted yet.
pub fn attached_desktop_runtime_directory(profile_directory: &std::path::Path) -> PathBuf {
    attached_desktop_composition_key(profile_directory).map_or_else(
        || {
            fm_semantic_components::SemanticDataRoot::from_app_data(profile_directory)
                .path()
                .join("worker-runtime")
        },
        |key| key.data_root.join("worker-runtime"),
    )
}

/// Whether every enrolled root of an attached library is a local folder inside
/// one of the host's canonical accessible roots. An empty allowlist means the
/// host is unrestricted, exactly as for its file routes.
fn attached_roots_are_accessible(
    service: &SemanticLibraryService,
    accessible_roots: &[PathBuf],
) -> bool {
    if accessible_roots.is_empty() {
        return true;
    }
    let Ok(status) = service.status(&SemanticAccessContext::Host) else {
        return false;
    };
    status.roots.iter().all(|root| {
        // A root that cannot be resolved (missing, renamed, or unreadable)
        // cannot be proven inside the allowlist, so it fails closed.
        root.location
            .to_native_path()
            .ok()
            .and_then(|path| path.canonicalize().ok())
            .is_some_and(|path| {
                accessible_roots
                    .iter()
                    .any(|allowed| path.starts_with(allowed))
            })
    })
}

/// Opens the desktop's persisted library for the active model read-only.
///
/// Only an existing, consented policy whose embedding identity matches the
/// desktop's active model is opened; nothing is created or migrated.
fn attached_desktop_library(
    key: &DesktopCompositionKey,
    profile_directory: &std::path::Path,
) -> Option<SemanticLibraryService> {
    let (configuration_directory, semantic_data_root) = if key.model_id == "google-embeddinggemma-2"
    {
        (
            profile_directory.join("semantic-library-gemma"),
            key.data_root.join("library-gemma"),
        )
    } else {
        (
            profile_directory.to_path_buf(),
            key.data_root.join("library"),
        )
    };
    // Loading an absent library creates its directories; an attached host
    // must not create anything before the desktop has persisted consent.
    if !std::fs::symlink_metadata(configuration_directory.join(core::POLICY_FILE_NAME))
        .is_ok_and(|metadata| metadata.is_file())
    {
        return None;
    }
    let policy =
        core::SemanticLibraryCoordinator::new(&configuration_directory, &semantic_data_root)
            .load()
            .ok()?
            .policy;
    let model = policy.library().model();
    if model.model_id() != key.model_id || model.revision() != key.model_revision {
        return None;
    }
    SemanticLibraryService::desktop_attached_read_only(
        SemanticLibraryConfiguration::new(
            configuration_directory,
            semantic_data_root,
            policy.library().clone(),
            policy.resource_profile().clone(),
        ),
        Arc::new(LocalSemanticEnrolmentEstimator),
    )
    .ok()
}

/// Returns the authoritative composition inputs, or `None` when no desktop
/// library may exist right now.
async fn desktop_composition_key(
    components: &crate::semantic_components::SemanticComponentService,
) -> Option<DesktopCompositionKey> {
    use crate::semantic_components::SemanticComponentLifecycle;

    let status = components.status().await.ok()?;
    if !matches!(
        status.lifecycle(),
        SemanticComponentLifecycle::InstalledEnabled
            | SemanticComponentLifecycle::Paused
            | SemanticComponentLifecycle::Migrating { .. }
    ) {
        return None;
    }
    let active = status.active_model()?;
    Some(DesktopCompositionKey {
        data_root: status.data_root()?.to_path_buf(),
        model_id: active.identity().model_id().to_owned(),
        model_revision: active.identity().revision().to_owned(),
    })
}

/// Derives a desktop library from installed managed components.
///
/// Every input is backend-authoritative: the semantic-data root and active
/// model come from durable component status, and the embedding dimensions and
/// space come from the signed catalog metadata for that exact revision. If any
/// of them is missing the capability stays unavailable — an invented root or a
/// guessed embedding space would silently produce an unqueryable library.
async fn desktop_library_from_components(
    components: &crate::semantic_components::SemanticComponentService,
    configuration_directory: &std::path::Path,
) -> Option<SemanticLibraryService> {
    let key = desktop_composition_key(components).await?;
    if key.model_id == "google-embeddinggemma-2" {
        return desktop_gemma_library_from_policy(&key, configuration_directory);
    }
    let profiles = components.catalog_profiles().await.ok()?;
    let metadata = profiles
        .iter()
        .map(|profile| &profile.metadata)
        .find(|metadata| {
            metadata.identity.model_id() == key.model_id
                && metadata.identity.revision() == key.model_revision
        })?;
    let semantic_data_root = key.data_root.join("library");
    let model = core::ModelIdentity::new(
        metadata.identity.model_id(),
        metadata.identity.revision(),
        metadata.dimensions,
        format!(
            "{}@{}",
            metadata.identity.model_id(),
            metadata.identity.revision()
        ),
    )
    .ok()?;
    let coordinator =
        core::SemanticLibraryCoordinator::new(configuration_directory, &semantic_data_root);
    let session = coordinator.lock().ok()?;
    let mut persisted_policy = session.migrate_model_if_present(model).ok()?;
    if let Some(policy) = persisted_policy.as_mut() {
        let missing: Vec<_> = policy
            .roots()
            .values()
            .filter(|root| root.filesystem_identity().is_none())
            .map(|root| (root.id(), root.location().clone()))
            .collect();
        let mut changed = false;
        for (root_id, location) in missing {
            let Some((volume, file)) = fm_vfs_local::stable_filesystem_identity(&location) else {
                tracing::warn!(
                    %root_id,
                    "stable filesystem identity is unavailable for an enrolled local root"
                );
                continue;
            };
            let identity = core::FilesystemIdentity::new(volume, file).ok()?;
            changed |= policy
                .backfill_root_filesystem_identity(root_id, identity)
                .ok()?;
        }

        if changed {
            session
                .transaction(
                    core::LibraryOperation::Reconciliation,
                    Some(policy),
                    None,
                    None,
                )
                .ok()?
                .commit()
                .ok()?;
            tracing::info!("backfilled stable filesystem identity for legacy semantic roots");
        }
    }
    drop(session);
    // Before consent is persisted, derive an inert but stable identity from
    // this app profile rather than from the replaceable embedding model.
    let library_id = persisted_policy.map_or_else(
        || {
            Uuid::new_v5(
                &Uuid::NAMESPACE_OID,
                format!(
                    "procyon-device-semantic-library:{}",
                    configuration_directory.display()
                )
                .as_bytes(),
            )
        },
        |policy| policy.library().id().into_uuid(),
    );
    SemanticLibraryService::desktop_managed(
        SemanticLibraryConfiguration::balanced(
            configuration_directory,
            semantic_data_root,
            library_id,
            metadata.identity.model_id(),
            metadata.identity.revision(),
            metadata.dimensions,
            format!(
                "{}@{}",
                metadata.identity.model_id(),
                metadata.identity.revision()
            ),
        )
        .ok()?,
        Arc::new(LocalSemanticEnrolmentEstimator),
    )
    .ok()
}

fn desktop_gemma_library_from_policy(
    key: &DesktopCompositionKey,
    configuration_directory: &std::path::Path,
) -> Option<SemanticLibraryService> {
    let config = configuration_directory.join("semantic-library-gemma");
    let data = key.data_root.join("library-gemma");
    let coordinator = core::SemanticLibraryCoordinator::new(&config, &data);
    let policy = coordinator.load().ok()?.policy;
    let model = policy.library().model();
    if model.model_id() != key.model_id
        || model.revision() != key.model_revision
        || model.gemma_media().is_none()
    {
        return None;
    }
    SemanticLibraryService::desktop_managed(
        SemanticLibraryConfiguration::new(
            config,
            data,
            policy.library().clone(),
            policy.resource_profile().clone(),
        ),
        Arc::new(LocalSemanticEnrolmentEstimator),
    )
    .ok()
}
