use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use async_trait::async_trait;
use fm_semantic_components as core;

use super::*;

/// Deterministic lifecycle scenarios available to mock-mode callers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeSemanticComponentScenario {
    /// Components have never been installed.
    Absent,
    /// A complete offer awaits consent.
    Offered,
    /// A partial download can resume.
    DownloadingResumable,
    /// Components are installed and enabled.
    InstalledEnabled,
    /// Indexing is paused.
    Paused,
    /// A confirmed full reindex has a durable checkpoint.
    Migrating,
    /// An update failed and the last worker was restored.
    UpdateFailedRolledBack,
    /// Installation is blocked on required free space.
    LowDisk,
    /// Components were removed while indexes were retained.
    UninstalledRetainingIndex,
    /// Components and indexes were deleted.
    UninstalledDeletingIndex,
}

impl FakeSemanticComponentScenario {
    /// Returns every deterministic mock scenario.
    #[must_use]
    pub const fn all() -> &'static [Self; 10] {
        &[
            Self::Absent,
            Self::Offered,
            Self::DownloadingResumable,
            Self::InstalledEnabled,
            Self::Paused,
            Self::Migrating,
            Self::UpdateFailedRolledBack,
            Self::LowDisk,
            Self::UninstalledRetainingIndex,
            Self::UninstalledDeletingIndex,
        ]
    }

    /// Returns the lifecycle value represented by this scenario.
    #[must_use]
    pub fn lifecycle(self) -> SemanticComponentLifecycle {
        match self {
            Self::Absent => SemanticComponentLifecycle::Absent,
            Self::Offered => SemanticComponentLifecycle::Offered {
                offer_id: InstallationOfferId("fake-scenario-offer".to_owned()),
            },
            Self::DownloadingResumable => SemanticComponentLifecycle::Downloading {
                downloaded_bytes: 40,
                total_bytes: 100,
                resumable: true,
            },
            Self::InstalledEnabled => SemanticComponentLifecycle::InstalledEnabled,
            Self::Paused => SemanticComponentLifecycle::Paused,
            Self::Migrating => SemanticComponentLifecycle::Migrating {
                progress: SemanticModelMigrationProgress::new(
                    SemanticModelMigrationId::new("fake-scenario-migration"),
                    4,
                    SemanticReindexEstimate::new(10, 100),
                    SemanticModelSelection::new(
                        SemanticProfile::CompactMultilingual,
                        fake_model_identity(SemanticProfile::CompactMultilingual),
                    ),
                    SemanticModelMigrationReason::ModelChanged,
                    Some("fake-resume-cursor".to_owned()),
                ),
            },
            Self::UpdateFailedRolledBack => SemanticComponentLifecycle::UpdateFailedRolledBack {
                failed_version: "1.0.1".to_owned(),
                active_version: "1.0.0".to_owned(),
            },
            Self::LowDisk => SemanticComponentLifecycle::LowDisk {
                available_bytes: 50,
                required_bytes: 100,
            },
            Self::UninstalledRetainingIndex => SemanticComponentLifecycle::Uninstalled {
                index_decision: SemanticIndexRetentionDecision::Retain,
            },
            Self::UninstalledDeletingIndex => SemanticComponentLifecycle::Uninstalled {
                index_decision: SemanticIndexRetentionDecision::Delete,
            },
        }
    }
}

struct FakeSemanticComponentState {
    status: SemanticComponentStatus,
    live_offers: BTreeMap<InstallationOfferId, SemanticModelSelection>,
    plans: BTreeMap<SemanticModelMigrationId, SemanticModelMigrationPlan>,
    index_removal_plans: BTreeMap<SemanticIndexRemovalPlanId, (String, SemanticIndexRecordCounts)>,
    next_offer: u64,
    next_migration: u64,
    next_index_removal: u64,
}

/// Controllable deterministic semantic component capability for mock mode.
pub struct FakeSemanticComponentCapability {
    state: Mutex<FakeSemanticComponentState>,
}

impl Default for FakeSemanticComponentCapability {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeSemanticComponentCapability {
    /// Creates a fake in the absent state without touching the filesystem.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Mutex::new(FakeSemanticComponentState {
                status: SemanticComponentStatus::fake(SemanticComponentLifecycle::Absent),
                live_offers: BTreeMap::new(),
                plans: BTreeMap::new(),
                index_removal_plans: BTreeMap::new(),
                next_offer: 1,
                next_migration: 1,
                next_index_removal: 1,
            }),
        }
    }

    /// Selects one deterministic lifecycle scenario.
    pub fn set_scenario(&self, scenario: FakeSemanticComponentScenario) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .status = SemanticComponentStatus::fake(scenario.lifecycle());
    }

    fn next_migration_plan(
        state: &mut FakeSemanticComponentState,
        profile: SemanticProfile,
        identity: SemanticModelIdentity,
        estimate: SemanticReindexEstimate,
    ) -> SemanticModelMigrationPlan {
        let id = SemanticModelMigrationId::new(format!("fake-migration-{}", state.next_migration));
        state.next_migration = state.next_migration.saturating_add(1);
        let plan = SemanticModelMigrationPlan {
            id: id.clone(),
            from: state.status.active_model.clone(),
            target: SemanticModelSelection::new(profile, identity),
            estimate,
            reason: SemanticModelMigrationReason::ModelChanged,
        };
        state.plans.insert(id, plan.clone());
        plan
    }
}

#[async_trait]
impl SemanticComponentCapability for FakeSemanticComponentCapability {
    async fn capabilities(&self) -> SemanticComponentCapabilities {
        SemanticComponentCapabilities::deterministic_mock()
    }

    async fn status(&self) -> Result<SemanticComponentStatus, SemanticComponentError> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .status
            .clone())
    }

    async fn catalog_profiles(&self) -> Result<Vec<SemanticModelProfile>, SemanticComponentError> {
        Ok(fake_profiles())
    }

    async fn installation_offer(
        &self,
        profile: SemanticProfile,
    ) -> Result<SemanticInstallationOffer, SemanticComponentError> {
        let resolved_model = fake_model_identity(profile);
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = InstallationOfferId(format!("fake-offer-{}", state.next_offer));
        state.next_offer = state.next_offer.saturating_add(1);
        state.live_offers.insert(
            id.clone(),
            SemanticModelSelection::new(profile, resolved_model.clone()),
        );
        state.status.lifecycle = SemanticComponentLifecycle::Offered {
            offer_id: id.clone(),
        };
        Ok(fake_installation_offer(id, profile, resolved_model))
    }

    async fn install_or_enable(
        &self,
        consent: SemanticInstallationConsent,
    ) -> Result<SemanticInstallReceipt, SemanticComponentError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let selection = state
            .live_offers
            .remove(&consent.offer_id)
            .ok_or(SemanticComponentError::ConsentRequired)?;
        state.status.lifecycle = SemanticComponentLifecycle::InstalledEnabled;
        state.status.active_model = Some(selection);
        state.status.components = fake_installed_components();
        state.status.disk_use = SemanticDiskUse {
            categories: vec![
                SemanticCategoryDiskUse::new(SemanticDataCategory::Catalog, 1),
                SemanticCategoryDiskUse::new(SemanticDataCategory::Extracted, 0),
                SemanticCategoryDiskUse::new(SemanticDataCategory::Zvec, 0),
                SemanticCategoryDiskUse::new(SemanticDataCategory::EmbeddingCache, 0),
                SemanticCategoryDiskUse::new(SemanticDataCategory::Models, 300),
                SemanticCategoryDiskUse::new(SemanticDataCategory::Workers, 130),
            ],
            total_bytes: 431,
        };
        Ok(SemanticInstallReceipt {
            installed_artifact_ids: vec![
                "fake-worker-artifact".to_owned(),
                "fake-runtime-artifact".to_owned(),
                "fake-model-artifact".to_owned(),
            ],
        })
    }

    async fn install_compatible_worker_patch(
        &self,
        _request: SemanticWorkerPatchRequest,
    ) -> Result<Option<SemanticInstallReceipt>, SemanticComponentError> {
        Ok(None)
    }

    async fn pause_indexing(&self) -> Result<(), SemanticComponentError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status.lifecycle != SemanticComponentLifecycle::InstalledEnabled {
            return Err(invalid_fake_lifecycle(
                SemanticComponentOperation::PauseIndexing,
                &state.status.lifecycle,
            ));
        }
        state.status.lifecycle = SemanticComponentLifecycle::Paused;
        Ok(())
    }

    async fn resume_indexing(&self) -> Result<(), SemanticComponentError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.status.lifecycle != SemanticComponentLifecycle::Paused {
            return Err(invalid_fake_lifecycle(
                SemanticComponentOperation::ResumeIndexing,
                &state.status.lifecycle,
            ));
        }
        state.status.lifecycle = SemanticComponentLifecycle::InstalledEnabled;
        Ok(())
    }

    async fn remove_index(
        &self,
        request: RemoveSemanticIndexRequest,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        if request.enrolment_id.is_empty()
            || !request
                .enrolment_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return Err(SemanticComponentError::InvalidEnrolment);
        }
        Ok(SemanticIndexRemovalReceipt {
            enrolment_id: request.enrolment_id,
            deleted: request.expected,
            conversation_evidence_deleted: true,
        })
    }

    async fn plan_index_removal(
        &self,
        enrolment_id: String,
    ) -> Result<SemanticIndexRemovalPlan, SemanticComponentError> {
        core::EnrolmentId::new(enrolment_id.clone())
            .map_err(|_| SemanticComponentError::InvalidEnrolment)?;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let id =
            SemanticIndexRemovalPlanId(format!("fake-index-removal-{}", state.next_index_removal));
        state.next_index_removal = state.next_index_removal.saturating_add(1);
        let expected = SemanticIndexRecordCounts {
            index_records: 3,
            extracted_files: 2,
            zvec_vectors: 3,
            cache_entries: 1,
            conversation_evidence: 2,
        };
        state
            .index_removal_plans
            .insert(id.clone(), (enrolment_id.clone(), expected));
        Ok(SemanticIndexRemovalPlan {
            id,
            enrolment_id,
            expected,
        })
    }

    async fn confirm_index_removal(
        &self,
        confirmation: SemanticIndexRemovalConfirmation,
    ) -> Result<SemanticIndexRemovalReceipt, SemanticComponentError> {
        let (enrolment_id, deleted) = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .index_removal_plans
            .remove(&confirmation.plan_id)
            .ok_or_else(|| SemanticComponentError::IndexRemoval {
                message: "index removal plan is stale or unknown".to_owned(),
            })?;
        Ok(SemanticIndexRemovalReceipt {
            enrolment_id,
            deleted,
            conversation_evidence_deleted: true,
        })
    }

    async fn move_data(
        &self,
        destination: PathBuf,
    ) -> Result<SemanticDataMoveReceipt, SemanticComponentError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let source = state
            .status
            .data_root
            .replace(destination.clone())
            .unwrap_or_else(|| PathBuf::from("mock/semantic"));
        Ok(SemanticDataMoveReceipt {
            source,
            destination,
            verified_file_count: 0,
            verified_bytes: 0,
        })
    }

    async fn uninstall_components(
        &self,
        index_decision: SemanticIndexRetentionDecision,
    ) -> Result<SemanticUninstallReceipt, SemanticComponentError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.status.lifecycle = SemanticComponentLifecycle::Uninstalled { index_decision };
        state.status.components.clear();
        if index_decision == SemanticIndexRetentionDecision::Delete {
            state.status.active_model = None;
            state.status.migration = None;
            state.status.disk_use = SemanticDiskUse::empty();
        }
        Ok(SemanticUninstallReceipt {
            index_decision,
            removed_component_count: 3,
        })
    }

    async fn import_local_model(
        &self,
        request: SemanticLocalModelImportRequest,
        profile: SemanticProfile,
        estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        validate_fake_local_model(&request)?;
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(Self::next_migration_plan(
            &mut state,
            profile,
            SemanticModelIdentity::new(request.model_id, request.upstream_revision),
            estimate,
        ))
    }

    async fn plan_model_migration(
        &self,
        profile: SemanticProfile,
        estimate: SemanticReindexEstimate,
    ) -> Result<SemanticModelMigrationPlan, SemanticComponentError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(Self::next_migration_plan(
            &mut state,
            profile,
            fake_model_identity(profile),
            estimate,
        ))
    }

    async fn confirm_model_migration(
        &self,
        confirmation: SemanticModelMigrationConfirmation,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let plan = state
            .plans
            .get(&confirmation.migration_id)
            .cloned()
            .ok_or(SemanticComponentError::InvalidMigrationPlan)?;
        let progress = SemanticModelMigrationProgress::new(
            confirmation.migration_id,
            0,
            plan.estimate,
            plan.target,
            plan.reason,
            None,
        );
        state.status.migration = Some(progress.clone());
        state.status.lifecycle = SemanticComponentLifecycle::Migrating {
            progress: progress.clone(),
        };
        Ok(progress)
    }

    async fn checkpoint_model_migration(
        &self,
        checkpoint: SemanticModelMigrationCheckpoint,
    ) -> Result<SemanticModelMigrationProgress, SemanticComponentError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let plan = state
            .plans
            .get(&checkpoint.migration_id)
            .cloned()
            .ok_or(SemanticComponentError::InvalidMigrationPlan)?;
        let total_documents = plan.estimate.documents();
        let previous = state
            .status
            .migration
            .as_ref()
            .filter(|progress| progress.migration_id == checkpoint.migration_id)
            .ok_or(SemanticComponentError::InvalidMigrationPlan)?;
        if checkpoint.completed_documents < previous.completed_documents
            || checkpoint.completed_documents > total_documents
        {
            return Err(SemanticComponentError::InvalidMigrationProgress {
                completed_documents: checkpoint.completed_documents,
                total_documents,
            });
        }
        let progress = SemanticModelMigrationProgress::new(
            checkpoint.migration_id,
            checkpoint.completed_documents,
            plan.estimate,
            plan.target,
            plan.reason,
            checkpoint.resume_cursor,
        );
        state.status.migration = Some(progress.clone());
        state.status.lifecycle = SemanticComponentLifecycle::Migrating {
            progress: progress.clone(),
        };
        Ok(progress)
    }

    async fn complete_model_migration(
        &self,
        migration_id: SemanticModelMigrationId,
    ) -> Result<SemanticModelSelection, SemanticComponentError> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let plan = state
            .plans
            .get(&migration_id)
            .cloned()
            .ok_or(SemanticComponentError::InvalidMigrationPlan)?;
        let completed = state
            .status
            .migration
            .as_ref()
            .filter(|progress| progress.migration_id == migration_id)
            .map_or(0, SemanticModelMigrationProgress::completed_documents);
        if completed < plan.estimate.documents() {
            return Err(SemanticComponentError::InvalidMigrationProgress {
                completed_documents: completed,
                total_documents: plan.estimate.documents(),
            });
        }
        state.plans.remove(&migration_id);
        state.status.active_model = Some(plan.target.clone());
        state.status.migration = None;
        state.status.lifecycle = SemanticComponentLifecycle::InstalledEnabled;
        Ok(plan.target)
    }
}

fn invalid_fake_lifecycle(
    operation: SemanticComponentOperation,
    lifecycle: &SemanticComponentLifecycle,
) -> SemanticComponentError {
    SemanticComponentError::InvalidLifecycle {
        operation,
        lifecycle: format!("{lifecycle:?}"),
    }
}

fn fake_model_identity(profile: SemanticProfile) -> SemanticModelIdentity {
    let suffix = match profile {
        SemanticProfile::CompactMultilingual => "compact-multilingual",
        SemanticProfile::CompactEnglish => "compact-english",
        SemanticProfile::MultilingualQuality => "multilingual-quality",
        SemanticProfile::EmbeddingGemma2 => "embeddinggemma-2",
    };
    SemanticModelIdentity::new(format!("fake-{suffix}"), format!("fake-{suffix}-revision"))
}

fn fake_model_metadata(profile: SemanticProfile) -> SemanticModelMetadata {
    SemanticModelMetadata {
        identity: fake_model_identity(profile),
        license: SemanticLicense {
            spdx: "MIT".to_owned(),
            notice: "Deterministic mock model; no package is downloaded.".to_owned(),
        },
        tokenizer: format!("fake-{profile:?}-tokenizer"),
        dimensions: 384,
        normalization: SemanticEmbeddingNormalization::UnitLength,
        runtime_component_id: "fake-runtime".to_owned(),
        runtime_version_requirement: "^1.0".to_owned(),
        language_coverage: match profile {
            SemanticProfile::CompactEnglish => vec!["en".to_owned()],
            SemanticProfile::CompactMultilingual
            | SemanticProfile::MultilingualQuality
            | SemanticProfile::EmbeddingGemma2 => {
                vec!["en".to_owned(), "nl".to_owned()]
            }
        },
        estimated_disk_bytes: 300,
        estimated_ram_bytes: 400,
    }
}

fn fake_profiles() -> Vec<SemanticModelProfile> {
    SemanticProfile::all()
        .iter()
        .copied()
        .map(|profile| SemanticModelProfile {
            profile,
            recommended: profile == SemanticProfile::recommended(),
            explanation: profile.explanation().to_owned(),
            resolved_model: fake_model_identity(profile),
            metadata: fake_model_metadata(profile),
        })
        .collect()
}

fn fake_installed_components() -> Vec<InstalledSemanticComponent> {
    vec![
        InstalledSemanticComponent::new(
            "fake-worker-artifact",
            "fake-worker",
            SemanticComponentKind::Worker,
            "1.0.0",
            InstalledSemanticComponentState::Active,
            60,
        ),
        InstalledSemanticComponent::new(
            "fake-runtime-artifact",
            "fake-runtime",
            SemanticComponentKind::Runtime,
            "1.0.0",
            InstalledSemanticComponentState::Active,
            70,
        ),
        InstalledSemanticComponent::new(
            "fake-model-artifact",
            "fake-model",
            SemanticComponentKind::Model,
            "1.0.0",
            InstalledSemanticComponentState::Active,
            300,
        ),
    ]
}

fn fake_installation_offer(
    id: InstallationOfferId,
    profile: SemanticProfile,
    resolved_model: SemanticModelIdentity,
) -> SemanticInstallationOffer {
    let license = SemanticLicense {
        spdx: "MIT".to_owned(),
        notice: "Deterministic mock component; no package is downloaded.".to_owned(),
    };
    SemanticInstallationOffer {
        id,
        catalog_revision: "fake-signed-catalog-revision".to_owned(),
        profile,
        resolved_model: resolved_model.clone(),
        components: vec![
            SemanticComponentDisclosure {
                artifact_id: "fake-worker-artifact".to_owned(),
                component_id: "fake-worker".to_owned(),
                kind: SemanticComponentKind::Worker,
                model: None,
                version: "1.0.0".to_owned(),
                license: license.clone(),
                download_bytes: 100,
                estimated_installed_bytes: 200,
                estimated_ram_bytes: 50,
            },
            SemanticComponentDisclosure {
                artifact_id: "fake-runtime-artifact".to_owned(),
                component_id: "fake-runtime".to_owned(),
                kind: SemanticComponentKind::Runtime,
                model: None,
                version: "1.0.0".to_owned(),
                license: license.clone(),
                download_bytes: 100,
                estimated_installed_bytes: 200,
                estimated_ram_bytes: 100,
            },
            SemanticComponentDisclosure {
                artifact_id: "fake-model-artifact".to_owned(),
                component_id: "fake-model".to_owned(),
                kind: SemanticComponentKind::Model,
                model: Some(resolved_model),
                version: "1.0.0".to_owned(),
                license,
                download_bytes: 200,
                estimated_installed_bytes: 300,
                estimated_ram_bytes: 400,
            },
        ],
        embeddings_stay_local: true,
        local_only_disclosure: "Embedding inference and semantic index data stay on this device."
            .to_owned(),
        data_root: PathBuf::from("mock/semantic"),
        minimum_free_space_reserve_bytes: 1_024,
    }
}

fn validate_fake_local_model(
    request: &SemanticLocalModelImportRequest,
) -> Result<(), SemanticComponentError> {
    let missing = if request.source_path.as_os_str().is_empty() {
        Some(SemanticModelImportField::SourcePath)
    } else if request.model_id.trim().is_empty() {
        Some(SemanticModelImportField::ModelId)
    } else if request.upstream_revision.trim().is_empty() {
        Some(SemanticModelImportField::UpstreamRevision)
    } else if request.license_spdx.trim().is_empty() {
        Some(SemanticModelImportField::License)
    } else if request.tokenizer.trim().is_empty() {
        Some(SemanticModelImportField::Tokenizer)
    } else if request.dimensions == 0 {
        Some(SemanticModelImportField::Dimensions)
    } else if request.normalization.is_none() {
        Some(SemanticModelImportField::Normalization)
    } else if request.runtime_component_id.trim().is_empty()
        || request.runtime_version_requirement.trim().is_empty()
    {
        Some(SemanticModelImportField::RuntimeCompatibility)
    } else if request.language_coverage.is_empty()
        || request
            .language_coverage
            .iter()
            .any(|language| language.trim().is_empty())
    {
        Some(SemanticModelImportField::LanguageCoverage)
    } else if request.estimated_disk_bytes == 0 {
        Some(SemanticModelImportField::EstimatedDiskBytes)
    } else if request.estimated_ram_bytes == 0 {
        Some(SemanticModelImportField::EstimatedRamBytes)
    } else {
        None
    };
    match missing {
        Some(field) => Err(SemanticComponentError::InvalidLocalModelMetadata { field }),
        None => Ok(()),
    }
}
