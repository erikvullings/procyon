use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use fm_semantic_components as core;
use uuid::Uuid;

use super::helpers::*;
use super::*;

/// Failure returned by a host-owned enrolment data remover.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("enrolment-derived data removal failed: {message}")]
pub struct SemanticIndexRemovalError {
    message: String,
}

impl SemanticIndexRemovalError {
    /// Creates an index-removal diagnostic.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

/// Host boundary that deletes all data described by an immutable deletion plan.
pub trait SemanticIndexRemover: Send + Sync {
    /// Removes every planned category, including saved-conversation evidence.
    ///
    /// # Errors
    ///
    /// Returns a host diagnostic when deletion could not complete.
    fn remove(
        &self,
        plan: &core::EnrolmentDeletionPlan,
    ) -> Result<core::EnrolmentDeletionCounts, SemanticIndexRemovalError>;
}

/// Host boundary that inventories every enrolment-derived record before deletion.
pub trait SemanticIndexInventory: Send + Sync {
    /// Returns authoritative counts, including saved-conversation evidence.
    ///
    /// # Errors
    ///
    /// Returns a host diagnostic when inventory cannot be read consistently.
    fn counts(
        &self,
        enrolment_id: &core::EnrolmentId,
    ) -> Result<core::EnrolmentDeletionCounts, SemanticIndexRemovalError>;
}

/// Managed desktop policy and signed artifact selection.
pub struct ManagedSemanticComponentConfiguration {
    /// Signed worker/runtime base artifacts; the selected model is always
    /// derived from the requested profile in the trusted catalog.
    pub runtime_and_worker_artifacts: Vec<core::ArtifactId>,
    /// Platform, protocol, and installed-runtime compatibility context.
    pub environment: core::InstallEnvironment,
    /// Distribution policy controlling executable downloads.
    pub distribution: DesktopSemanticDistribution,
    /// Bytes that must remain free beyond installed-size estimates.
    pub minimum_free_space_reserve_bytes: u64,
    /// Configuration root containing the separately initialized Gemma library.
    pub gemma_library_configuration_directory: PathBuf,
}

/// Injected host adapters used by the synchronous component engine.
pub struct ManagedSemanticComponentAdapters {
    /// Catalog-ID-only artifact source.
    pub artifact_source: Arc<dyn core::ArtifactSource>,
    /// Free-space probe checked before downloads.
    pub free_space: Arc<dyn core::FreeSpaceProbe>,
    /// Worker/runtime activation validation.
    pub activation: Arc<dyn core::ActivationProbe>,
    /// Indexing pause controller used for explicit pauses and data moves.
    pub indexing: Arc<dyn core::IndexingController>,
    /// Worker shutdown boundary required before uninstalling executable components.
    pub quiescer: Arc<dyn core::ComponentQuiescer>,
    /// Authoritative enrolment inventory. Removal is unavailable without it.
    pub index_inventory: Option<Arc<dyn SemanticIndexInventory>>,
    /// Enrolment data removal implementation. Removal is unavailable without it.
    pub index_remover: Option<Arc<dyn SemanticIndexRemover>>,
}

struct PendingManagedOffer {
    offer: core::InstallationOffer,
    total_download_bytes: u64,
}

struct PendingIndexRemoval {
    enrolment_id: core::EnrolmentId,
    expected: core::EnrolmentDeletionCounts,
}

type IndexAdapters = (
    Arc<dyn SemanticIndexInventory>,
    Arc<dyn SemanticIndexRemover>,
);

/// Desktop-managed adapter over the signed component lifecycle engine.
pub struct ManagedSemanticComponentCapability {
    manager: core::ComponentManager,
    catalog: Arc<core::TrustedCatalog>,
    configuration: ManagedSemanticComponentConfiguration,
    adapters: ManagedSemanticComponentAdapters,
    offers: Mutex<BTreeMap<InstallationOfferId, PendingManagedOffer>>,
    index_removal_plans: Mutex<BTreeMap<SemanticIndexRemovalPlanId, PendingIndexRemoval>>,
    migration_plans: Mutex<BTreeMap<SemanticModelMigrationId, core::ModelMigrationPlan>>,
    lifecycle: Mutex<SemanticComponentLifecycle>,
    mutation: tokio::sync::Mutex<()>,
    paused: tokio::sync::Mutex<Option<Box<dyn core::IndexingPauseGuard>>>,
}

impl ManagedSemanticComponentCapability {
    /// Creates a managed adapter without loading state or initializing data directories.
    #[must_use]
    pub fn new(
        manager: core::ComponentManager,
        catalog: Arc<core::TrustedCatalog>,
        configuration: ManagedSemanticComponentConfiguration,
        adapters: ManagedSemanticComponentAdapters,
    ) -> Self {
        Self {
            manager,
            catalog,
            configuration,
            adapters,
            offers: Mutex::new(BTreeMap::new()),
            index_removal_plans: Mutex::new(BTreeMap::new()),
            migration_plans: Mutex::new(BTreeMap::new()),
            lifecycle: Mutex::new(SemanticComponentLifecycle::Absent),
            mutation: tokio::sync::Mutex::new(()),
            paused: tokio::sync::Mutex::new(None),
        }
    }

    fn executable_download_is_prohibited(&self) -> bool {
        self.configuration.distribution == DesktopSemanticDistribution::MacAppStore
            && self
                .configuration
                .runtime_and_worker_artifacts
                .iter()
                .filter_map(|artifact_id| self.catalog.artifact(artifact_id))
                .any(|artifact| {
                    matches!(
                        artifact.kind(),
                        core::ArtifactKind::Worker | core::ArtifactKind::Runtime
                    )
                })
    }

    fn set_lifecycle(&self, lifecycle: SemanticComponentLifecycle) {
        *self
            .lifecycle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = lifecycle;
    }

    async fn set_lifecycle_after_component_mutation(&self, lifecycle: SemanticComponentLifecycle) {
        self.set_lifecycle(lifecycle_after_component_mutation(&self.paused, lifecycle).await);
    }

    fn retain_migration_plan(&self, plan: core::ModelMigrationPlan) -> SemanticModelMigrationPlan {
        let mapped = map_model_migration_plan(&plan);
        let id = mapped.id.clone();
        let mut plans = self
            .migration_plans
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        plans.clear();
        plans.insert(id, plan);
        mapped
    }

    fn index_adapters(&self) -> Result<IndexAdapters, SemanticComponentError> {
        let denied = || SemanticComponentError::AuthorityDenied {
            authority: SemanticComponentAuthority::DesktopManaged,
            operation: SemanticComponentOperation::RemoveIndex,
        };
        Ok((
            Arc::clone(self.adapters.index_inventory.as_ref().ok_or_else(denied)?),
            Arc::clone(self.adapters.index_remover.as_ref().ok_or_else(denied)?),
        ))
    }

    async fn remove_authoritative_index(
        &self,
        enrolment: core::EnrolmentId,
        confirmed: core::EnrolmentDeletionCounts,
        inventory: Arc<dyn SemanticIndexInventory>,
        remover: Arc<dyn SemanticIndexRemover>,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        let indexing = Arc::clone(&self.adapters.indexing);
        let manager = self.manager.clone();
        let result = run_component_blocking(move || {
            manager.run_serialized_lifecycle(|| {
                let authoritative = inventory.counts(&enrolment).map_err(|error| {
                    SemanticComponentError::IndexRemoval {
                        message: error.to_string(),
                    }
                })?;
                if authoritative != confirmed {
                    return Err(SemanticComponentError::IndexRemoval {
                        message: "confirmation no longer matches authoritative enrolment inventory"
                            .to_owned(),
                    });
                }
                let plan = core::EnrolmentDeletionPlan::new(enrolment, authoritative);
                let _pause =
                    indexing
                        .pause()
                        .map_err(|error| SemanticComponentError::Indexing {
                            message: error.to_string(),
                        })?;
                let deleted = remover.remove(&plan).map_err(|error| {
                    SemanticComponentError::IndexRemoval {
                        message: error.to_string(),
                    }
                })?;
                plan.complete(deleted)
                    .map_err(|error| SemanticComponentError::IndexRemoval {
                        message: error.to_string(),
                    })
            })
        })
        .await?;
        Ok(SemanticIndexRemovalReceipt {
            enrolment_id: result.enrolment_id().as_str().to_owned(),
            deleted: from_core_counts(result.deleted()),
            conversation_evidence_deleted: result.conversation_evidence_deleted(),
        })
    }
}

#[async_trait]
impl SemanticComponentCapability for ManagedSemanticComponentCapability {
    async fn capabilities(&self) -> SemanticComponentCapabilities {
        SemanticComponentCapabilities::desktop_managed(
            self.configuration.distribution,
            self.adapters.index_inventory.is_some() && self.adapters.index_remover.is_some(),
        )
    }

    async fn status(&self) -> Result<SemanticComponentStatus, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let manager = self.manager.clone();
        let catalog = Arc::clone(&self.catalog);
        let (state, report, trusted_artifact_ids) = run_component_blocking(move || {
            let (state, report) = manager.state_and_status().map_err(map_status_error)?;
            let mut trusted_artifact_ids = BTreeSet::new();
            for component in state.installed_components() {
                let Some(artifact) = catalog.artifact(component.artifact_id()) else {
                    // Retain stale entries for explicit removal, but never verify or activate them.
                    continue;
                };
                manager
                    .verified_installed_payload_memoized(artifact)
                    .map_err(map_install_error)?
                    .ok_or_else(|| SemanticComponentError::ArtifactVerificationFailed {
                        artifact_id: artifact.id().as_str().to_owned(),
                    })?;
                trusted_artifact_ids.insert(artifact.id().as_str().to_owned());
            }
            Ok((state, report, trusted_artifact_ids))
        })
        .await?;
        let observed = self
            .lifecycle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        Ok(map_managed_status(
            &state,
            &report,
            &trusted_artifact_ids,
            observed,
        ))
    }

    async fn catalog_profiles(&self) -> Result<Vec<SemanticModelProfile>, SemanticComponentError> {
        SemanticProfile::all()
            .iter()
            .copied()
            .filter(|profile| self.catalog.resolve_profile(*profile).is_some())
            .map(|profile| map_catalog_profile(&self.catalog, profile))
            .collect()
    }

    async fn installation_offer(
        &self,
        profile: SemanticProfile,
    ) -> Result<SemanticInstallationOffer, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        if self.executable_download_is_prohibited() {
            return Err(SemanticComponentError::ExecutableDownloadProhibited);
        }
        let manager = self.manager.clone();
        let catalog = Arc::clone(&self.catalog);
        let artifact_ids = self
            .catalog
            .installation_artifacts(profile, &self.configuration.runtime_and_worker_artifacts)
            .map_err(map_catalog_error)?;
        let target = self.configuration.environment.target().clone();
        let protocol_version = self.configuration.environment.protocol_version();
        let reserve = self.configuration.minimum_free_space_reserve_bytes;
        let core_offer = run_component_blocking(move || {
            let state = manager.state().map_err(map_install_error)?;
            catalog
                .installation_offer(
                    profile,
                    &artifact_ids,
                    &target,
                    protocol_version,
                    state.data_root().path(),
                    reserve,
                )
                .map_err(map_catalog_error)
        })
        .await?;
        let id = InstallationOfferId(Uuid::new_v4().to_string());
        let offer = map_installation_offer(&core_offer, id.clone());
        let total_download_bytes = offer.components.iter().try_fold(0_u64, |total, component| {
            total.checked_add(component.download_bytes)
        });
        let total_download_bytes =
            total_download_bytes.ok_or_else(|| SemanticComponentError::State {
                message: "component download-size sum overflowed".to_owned(),
            })?;
        {
            let mut offers = self
                .offers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            offers.clear();
            offers.insert(
                id.clone(),
                PendingManagedOffer {
                    offer: core_offer,
                    total_download_bytes,
                },
            );
        }
        self.set_lifecycle_after_component_mutation(SemanticComponentLifecycle::Offered {
            offer_id: id,
        })
        .await;
        Ok(offer)
    }

    async fn install_or_enable(
        &self,
        consent: SemanticInstallationConsent,
    ) -> Result<SemanticInstallReceipt, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let pending = self
            .offers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&consent.offer_id)
            .ok_or(SemanticComponentError::ConsentRequired)?;
        let total_download_bytes = pending.total_download_bytes;
        self.set_lifecycle(SemanticComponentLifecycle::Downloading {
            downloaded_bytes: 0,
            total_bytes: total_download_bytes,
            resumable: true,
        });
        let manager = self.manager.clone();
        let catalog = Arc::clone(&self.catalog);
        let environment = self.configuration.environment.clone();
        let gemma_library_configuration_directory = self
            .configuration
            .gemma_library_configuration_directory
            .clone();
        let source = Arc::clone(&self.adapters.artifact_source);
        let free_space = Arc::clone(&self.adapters.free_space);
        let activation = Arc::clone(&self.adapters.activation);
        let result = run_component_blocking(move || {
            let profile = pending.offer.profile();
            let selected_model = pending.offer.resolved_model().clone();
            let consent = pending.offer.consent();
            let state = manager.state().map_err(map_install_error)?;
            let active = state.active_model();
            let fresh_gemma = profile == SemanticProfile::EmbeddingGemma2
                && active.is_some_and(|selection| {
                    selection.profile() != profile || selection.identity() != &selected_model
                });
            if profile == SemanticProfile::EmbeddingGemma2 {
                let coordinator = fm_semantic_library::SemanticLibraryCoordinator::new(
                    gemma_library_configuration_directory.join("semantic-library-gemma"),
                    state.data_root().path().join("library-gemma"),
                );
                let policy = coordinator
                    .load()
                    .map_err(|error| SemanticComponentError::State {
                        message: format!(
                            "Gemma library must be initialized before installation: {error}"
                        ),
                    })?
                    .policy;
                let library_model = policy.library().model();
                if library_model.model_id() != selected_model.model_id().as_str()
                    || library_model.revision() != selected_model.revision().as_str()
                {
                    return Err(SemanticComponentError::State {
                        message: "Gemma library identity does not match the offered model"
                            .to_owned(),
                    });
                }
            }
            let receipt = if fresh_gemma {
                manager.install_for_model_migration(
                    consent,
                    &catalog,
                    &environment,
                    source.as_ref(),
                    free_space.as_ref(),
                    activation.as_ref(),
                )
            } else {
                manager.install(
                    consent,
                    &catalog,
                    &environment,
                    source.as_ref(),
                    free_space.as_ref(),
                    activation.as_ref(),
                )
            }
            .map_err(map_install_error)?;
            if fresh_gemma {
                let model = catalog
                    .artifacts()
                    .iter()
                    .find(|artifact| {
                        matches!(
                            artifact.kind(),
                            core::ArtifactKind::Model(identity)
                                | core::ArtifactKind::OriginalModel(identity)
                                if identity == &selected_model
                        )
                    })
                    .ok_or_else(|| SemanticComponentError::Catalog {
                        message: "Gemma offer has no signed model artifact".to_owned(),
                    })?;
                manager
                    .activate_fresh_library_model(
                        SemanticProfile::EmbeddingGemma2,
                        selected_model,
                        model.compatibility().index_schema_version(),
                    )
                    .map_err(map_state_error)?;
            }
            Ok(receipt)
        })
        .await;
        match result {
            Ok(receipt) => {
                self.set_lifecycle_after_component_mutation(
                    SemanticComponentLifecycle::InstalledEnabled,
                )
                .await;
                Ok(SemanticInstallReceipt {
                    installed_artifact_ids: receipt
                        .installed_artifacts()
                        .iter()
                        .map(|artifact| artifact.as_str().to_owned())
                        .collect(),
                })
            }
            Err(error) => {
                let lifecycle = if let SemanticComponentError::InsufficientSpace {
                    available_bytes,
                    required_bytes,
                    ..
                } = &error
                {
                    SemanticComponentLifecycle::LowDisk {
                        available_bytes: *available_bytes,
                        required_bytes: *required_bytes,
                    }
                } else if !matches!(error, SemanticComponentError::DownloadInterrupted { .. }) {
                    SemanticComponentLifecycle::Absent
                } else {
                    SemanticComponentLifecycle::Downloading {
                        downloaded_bytes: 0,
                        total_bytes: total_download_bytes,
                        resumable: true,
                    }
                };
                self.set_lifecycle_after_component_mutation(lifecycle).await;
                Err(error)
            }
        }
    }

    async fn install_compatible_worker_patch(
        &self,
        request: SemanticWorkerPatchRequest,
    ) -> Result<Option<SemanticInstallReceipt>, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        if self.configuration.distribution == DesktopSemanticDistribution::MacAppStore {
            return Err(SemanticComponentError::ExecutableDownloadProhibited);
        }
        let component_id =
            core::ComponentId::new(request.component_id).map_err(map_catalog_error)?;
        let manager = self.manager.clone();
        let catalog = Arc::clone(&self.catalog);
        let environment = self.configuration.environment.clone();
        let reserve = self.configuration.minimum_free_space_reserve_bytes;
        let selected = run_component_blocking(move || {
            let state = manager.state().map_err(map_install_error)?;
            let installed = state.installed_component(&component_id).ok_or_else(|| {
                SemanticComponentError::State {
                    message: format!("component `{}` is not installed", component_id.as_str()),
                }
            })?;
            let current_version = installed.version().clone();
            let Some(active_index_schema_version) = state.active_index_schema_version() else {
                return Ok(None);
            };
            let mut installed_runtimes = environment.installed_runtimes().clone();
            for component in state.installed_components() {
                if matches!(component.kind(), core::ArtifactKind::Runtime) {
                    installed_runtimes.insert(
                        component.component_id().clone(),
                        component.version().clone(),
                    );
                }
            }
            let update = catalog.worker_patch_update(
                &component_id,
                &current_version,
                active_index_schema_version,
                environment.target(),
                environment.protocol_version(),
                &installed_runtimes,
                reserve,
            );
            let Some(update) = update else {
                return Ok(None);
            };
            let artifact = catalog.artifact(update.artifact_id()).ok_or_else(|| {
                SemanticComponentError::Catalog {
                    message: "selected worker patch disappeared from the catalog".to_owned(),
                }
            })?;
            Ok(Some((
                update,
                current_version.to_string(),
                artifact.version().to_string(),
                artifact.resources().download_bytes(),
            )))
        })
        .await?;
        let Some((update, active_version, failed_version, download_bytes)) = selected else {
            return Ok(None);
        };
        self.set_lifecycle(SemanticComponentLifecycle::Downloading {
            downloaded_bytes: 0,
            total_bytes: download_bytes,
            resumable: true,
        });
        let manager = self.manager.clone();
        let catalog = Arc::clone(&self.catalog);
        let environment = self.configuration.environment.clone();
        let source = Arc::clone(&self.adapters.artifact_source);
        let free_space = Arc::clone(&self.adapters.free_space);
        let activation = Arc::clone(&self.adapters.activation);
        let result = run_component_blocking(move || {
            manager
                .install_worker_patch_update(
                    update,
                    &catalog,
                    &environment,
                    source.as_ref(),
                    free_space.as_ref(),
                    activation.as_ref(),
                )
                .map_err(map_install_error)
        })
        .await;
        match result {
            Ok(receipt) => {
                self.set_lifecycle_after_component_mutation(
                    SemanticComponentLifecycle::InstalledEnabled,
                )
                .await;
                Ok(Some(SemanticInstallReceipt {
                    installed_artifact_ids: receipt
                        .installed_artifacts()
                        .iter()
                        .map(|artifact| artifact.as_str().to_owned())
                        .collect(),
                }))
            }
            Err(error) => {
                let lifecycle = match &error {
                    SemanticComponentError::InsufficientSpace {
                        available_bytes,
                        required_bytes,
                        ..
                    } => SemanticComponentLifecycle::LowDisk {
                        available_bytes: *available_bytes,
                        required_bytes: *required_bytes,
                    },
                    _ => SemanticComponentLifecycle::UpdateFailedRolledBack {
                        failed_version,
                        active_version,
                    },
                };
                self.set_lifecycle_after_component_mutation(lifecycle).await;
                Err(error)
            }
        }
    }

    async fn pause_indexing(&self) -> Result<(), SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let mut paused = self.paused.lock().await;
        if paused.is_some() {
            return Err(SemanticComponentError::InvalidLifecycle {
                operation: SemanticComponentOperation::PauseIndexing,
                lifecycle: "paused".to_owned(),
            });
        }
        let indexing = Arc::clone(&self.adapters.indexing);
        let manager = self.manager.clone();
        let guard = run_component_blocking(move || {
            manager.run_serialized_lifecycle(|| {
                indexing
                    .pause()
                    .map_err(|error| SemanticComponentError::Indexing {
                        message: error.to_string(),
                    })
            })
        })
        .await?;
        *paused = Some(guard);
        self.set_lifecycle(SemanticComponentLifecycle::Paused);
        Ok(())
    }

    async fn resume_indexing(&self) -> Result<(), SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let guard = self.paused.lock().await.take().ok_or_else(|| {
            SemanticComponentError::InvalidLifecycle {
                operation: SemanticComponentOperation::ResumeIndexing,
                lifecycle: "not paused".to_owned(),
            }
        })?;
        let manager = self.manager.clone();
        run_component_blocking(move || {
            manager.run_serialized_lifecycle(|| {
                drop(guard);
                Ok(())
            })
        })
        .await?;
        self.set_lifecycle(SemanticComponentLifecycle::InstalledEnabled);
        Ok(())
    }

    async fn remove_index(
        &self,
        request: RemoveSemanticIndexRequest,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let enrolment = core::EnrolmentId::new(request.enrolment_id.clone())
            .map_err(|_| SemanticComponentError::InvalidEnrolment)?;
        let (inventory, remover) = self.index_adapters()?;
        self.remove_authoritative_index(
            enrolment,
            to_core_counts(request.expected),
            inventory,
            remover,
        )
        .await
    }

    async fn plan_index_removal(
        &self,
        enrolment_id: String,
    ) -> Result<SemanticIndexRemovalPlan, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let enrolment = core::EnrolmentId::new(enrolment_id.clone())
            .map_err(|_| SemanticComponentError::InvalidEnrolment)?;
        let (inventory, _) = self.index_adapters()?;
        let manager = self.manager.clone();
        let inventory_enrolment = enrolment.clone();
        let expected = run_component_blocking(move || {
            manager.run_serialized_lifecycle(|| {
                inventory.counts(&inventory_enrolment).map_err(|error| {
                    SemanticComponentError::IndexRemoval {
                        message: error.to_string(),
                    }
                })
            })
        })
        .await?;
        let id = SemanticIndexRemovalPlanId(Uuid::new_v4().to_string());
        self.index_removal_plans
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                id.clone(),
                PendingIndexRemoval {
                    enrolment_id: enrolment,
                    expected,
                },
            );
        Ok(SemanticIndexRemovalPlan {
            id,
            enrolment_id,
            expected: from_core_counts(expected),
        })
    }

    async fn confirm_index_removal(
        &self,
        confirmation: SemanticIndexRemovalConfirmation,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let pending = self
            .index_removal_plans
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&confirmation.plan_id)
            .ok_or_else(|| SemanticComponentError::IndexRemoval {
                message: "index removal plan is stale or unknown".to_owned(),
            })?;
        let (inventory, remover) = self.index_adapters()?;
        self.remove_authoritative_index(pending.enrolment_id, pending.expected, inventory, remover)
            .await
    }

    async fn move_data(
        &self,
        destination: PathBuf,
    ) -> Result<SemanticDataMoveReceipt, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let manager = self.manager.clone();
        let indexing = Arc::clone(&self.adapters.indexing);
        let receipt = run_component_blocking(move || {
            manager
                .move_data_root(&destination, indexing.as_ref(), &NeverCancelled)
                .map_err(|error| SemanticComponentError::DataMigration {
                    message: error.to_string(),
                })
        })
        .await?;
        Ok(SemanticDataMoveReceipt {
            source: receipt.source().to_owned(),
            destination: receipt.destination().to_owned(),
            verified_file_count: receipt.verified_file_count(),
            verified_bytes: receipt.verified_bytes(),
        })
    }

    async fn uninstall_components(
        &self,
        index_decision: SemanticIndexRetentionDecision,
    ) -> Result<SemanticUninstallReceipt, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let existing_pause = self.paused.lock().await.take();
        let was_paused = existing_pause.is_some();
        let manager = self.manager.clone();
        let quiescer = Arc::clone(&self.adapters.quiescer);
        let core_decision = match index_decision {
            SemanticIndexRetentionDecision::Retain => core::UninstallIndexDecision::Retain,
            SemanticIndexRetentionDecision::Delete => core::UninstallIndexDecision::Delete,
        };
        let receipt = run_component_blocking(move || {
            let result = match existing_pause {
                Some(pause) => {
                    manager.uninstall_while_paused(core_decision, pause, quiescer.as_ref())
                }
                None => manager.uninstall(core_decision, quiescer.as_ref()),
            };
            result.map_err(|error| SemanticComponentError::Filesystem {
                message: error.to_string(),
            })
        })
        .await;
        let receipt = match receipt {
            Ok(receipt) => receipt,
            Err(error) => {
                if was_paused {
                    self.set_lifecycle(SemanticComponentLifecycle::InstalledEnabled);
                }
                return Err(error);
            }
        };
        self.offers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.migration_plans
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.index_removal_plans
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.set_lifecycle(SemanticComponentLifecycle::Uninstalled { index_decision });
        Ok(SemanticUninstallReceipt {
            index_decision,
            removed_component_count: receipt.removed_component_count(),
        })
    }

    async fn import_local_model(
        &self,
        request: SemanticLocalModelImportRequest,
        profile: SemanticProfile,
        estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let manager = self.manager.clone();
        let result = run_component_blocking(move || {
            let import = core::LocalModelImport::validate(to_core_import_request(request))
                .map_err(map_model_import_error)?;
            manager
                .plan_local_model_migration(
                    &import,
                    profile,
                    core::ReindexEstimate::new(estimate.documents(), estimate.source_bytes()),
                )
                .map_err(map_state_error)
        })
        .await?;
        Ok(self.retain_migration_plan(result))
    }

    async fn plan_model_migration(
        &self,
        profile: SemanticProfile,
        estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let identity = self
            .catalog
            .resolve_profile(profile)
            .cloned()
            .ok_or_else(|| SemanticComponentError::Catalog {
                message: format!("profile {profile:?} has no signed model resolution"),
            })?;
        let manager = self.manager.clone();
        let plan = run_component_blocking(move || {
            manager
                .plan_model_migration(
                    profile,
                    identity,
                    core::ReindexEstimate::new(estimate.documents(), estimate.source_bytes()),
                )
                .map_err(map_state_error)
        })
        .await?;
        Ok(self.retain_migration_plan(plan))
    }

    async fn confirm_model_migration(
        &self,
        confirmation: SemanticModelMigrationConfirmation,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let plan = self
            .migration_plans
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&confirmation.migration_id)
            .cloned()
            .ok_or(SemanticComponentError::InvalidMigrationPlan)?;
        let manager = self.manager.clone();
        let catalog = Arc::clone(&self.catalog);
        let environment = self.configuration.environment.clone();
        let runtime_and_worker_artifacts = self.configuration.runtime_and_worker_artifacts.clone();
        let reserve = self.configuration.minimum_free_space_reserve_bytes;
        let source = Arc::clone(&self.adapters.artifact_source);
        let free_space = Arc::clone(&self.adapters.free_space);
        let activation = Arc::clone(&self.adapters.activation);
        let profile = plan.target().profile();
        let curated_target = catalog.resolve_profile(profile) == Some(plan.target().identity());
        if curated_target {
            run_component_blocking(move || {
                let state = manager.state().map_err(map_install_error)?;
                let artifact_ids = catalog
                    .installation_artifacts(profile, &runtime_and_worker_artifacts)
                    .map_err(map_catalog_error)?;
                let offer = catalog
                    .installation_offer(
                        profile,
                        &artifact_ids,
                        environment.target(),
                        environment.protocol_version(),
                        state.data_root().path(),
                        reserve,
                    )
                    .map_err(map_catalog_error)?;
                manager
                    .install_for_model_migration(
                        offer.consent(),
                        &catalog,
                        &environment,
                        source.as_ref(),
                        free_space.as_ref(),
                        activation.as_ref(),
                    )
                    .map_err(map_install_error)?;
                Ok(())
            })
            .await?;
        }
        let manager = self.manager.clone();
        let pending = run_component_blocking(move || {
            manager
                .begin_model_migration(plan.confirm())
                .map_err(map_state_error)
        })
        .await?;
        self.migration_plans
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&confirmation.migration_id);
        let progress = map_pending_migration(&pending);
        self.set_lifecycle(SemanticComponentLifecycle::Migrating {
            progress: progress.clone(),
        });
        Ok(progress)
    }

    async fn checkpoint_model_migration(
        &self,
        checkpoint: SemanticModelMigrationCheckpoint,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let migration_id = core::MigrationId::from_uuid(
            Uuid::parse_str(checkpoint.migration_id.as_str())
                .map_err(|_| SemanticComponentError::InvalidMigrationPlan)?,
        );
        let manager = self.manager.clone();
        let pending = run_component_blocking(move || {
            manager
                .checkpoint_model_migration(
                    migration_id,
                    checkpoint.completed_documents,
                    checkpoint.resume_cursor,
                )
                .map_err(map_state_error)
        })
        .await?;
        let progress = map_pending_migration(&pending);
        self.set_lifecycle(SemanticComponentLifecycle::Migrating {
            progress: progress.clone(),
        });
        Ok(progress)
    }

    async fn complete_model_migration(
        &self,
        migration_id: SemanticModelMigrationId,
    ) -> Result<SemanticModelSelection, SemanticComponentError> {
        let _mutation = self.mutation.lock().await;
        let migration_id = core::MigrationId::from_uuid(
            Uuid::parse_str(migration_id.as_str())
                .map_err(|_| SemanticComponentError::InvalidMigrationPlan)?,
        );
        let manager = self.manager.clone();
        let selection = run_component_blocking(move || {
            let state = manager.state().map_err(map_install_error)?;
            let target = state
                .pending_model_migration()
                .filter(|pending| pending.plan().id() == migration_id)
                .map(|pending| pending.plan().target().identity())
                .ok_or(SemanticComponentError::InvalidMigrationPlan)?;
            if state.installed_model(target).is_none() {
                return Err(SemanticComponentError::State {
                    message:
                        "the target model package must be installed before migration can complete"
                            .to_owned(),
                });
            }
            manager
                .complete_model_migration(migration_id)
                .map_err(map_state_error)
        })
        .await?;
        self.set_lifecycle_after_component_mutation(SemanticComponentLifecycle::InstalledEnabled)
            .await;
        Ok(map_model_selection(&selection))
    }
}
