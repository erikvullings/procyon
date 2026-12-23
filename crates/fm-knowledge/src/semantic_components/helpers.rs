use std::collections::BTreeSet;

use fm_semantic_components as core;

use super::*;

pub(crate) struct NeverCancelled;

pub(crate) async fn lifecycle_after_component_mutation(
    paused: &tokio::sync::Mutex<Option<Box<dyn core::IndexingPauseGuard>>>,
    lifecycle: SemanticComponentLifecycle,
) -> SemanticComponentLifecycle {
    if paused.lock().await.is_some() {
        SemanticComponentLifecycle::Paused
    } else {
        lifecycle
    }
}

impl core::DataMigrationCancellation for NeverCancelled {
    fn is_cancelled(&self) -> bool {
        false
    }
}

pub(crate) async fn run_component_blocking<T, F>(work: F) -> Result<T, SemanticComponentError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, SemanticComponentError> + Send + 'static,
{
    tokio::task::spawn_blocking(work).await.map_err(|error| {
        SemanticComponentError::BlockingTaskFailed {
            message: error.to_string(),
        }
    })?
}

pub(crate) fn map_installation_offer(
    offer: &core::InstallationOffer,
    id: InstallationOfferId,
) -> SemanticInstallationOffer {
    SemanticInstallationOffer {
        id,
        catalog_revision: offer.catalog_revision().as_str().to_owned(),
        profile: offer.profile(),
        resolved_model: map_model_identity(offer.resolved_model()),
        components: offer
            .components()
            .iter()
            .map(|component| {
                let (kind, model) = map_artifact_kind(component.kind());
                SemanticComponentDisclosure {
                    artifact_id: component.artifact_id().as_str().to_owned(),
                    component_id: component.component_id().as_str().to_owned(),
                    kind,
                    model,
                    version: component.version().to_string(),
                    license: SemanticLicense {
                        spdx: component.license().spdx().to_owned(),
                        notice: component.license().notice().to_owned(),
                    },
                    download_bytes: component.download_bytes(),
                    estimated_installed_bytes: component.estimated_installed_bytes(),
                    estimated_ram_bytes: component.estimated_ram_bytes(),
                }
            })
            .collect(),
        embeddings_stay_local: offer.local_only_disclosure().embeddings_stay_local(),
        local_only_disclosure: offer.local_only_disclosure().text().to_owned(),
        data_root: offer.semantic_data_root().to_owned(),
        minimum_free_space_reserve_bytes: offer.minimum_free_space_reserve_bytes(),
    }
}

pub(crate) fn map_catalog_profile(
    catalog: &core::TrustedCatalog,
    profile: SemanticProfile,
) -> Result<SemanticModelProfile, SemanticComponentError> {
    let identity =
        catalog
            .resolve_profile(profile)
            .ok_or_else(|| SemanticComponentError::Catalog {
                message: format!("profile {profile:?} has no signed model resolution"),
            })?;
    let model = catalog
        .model(identity)
        .ok_or_else(|| SemanticComponentError::Catalog {
            message: format!(
                "resolved model `{}` at `{}` is absent",
                identity.model_id().as_str(),
                identity.revision().as_str()
            ),
        })?;
    Ok(SemanticModelProfile {
        profile,
        recommended: profile == SemanticProfile::recommended(),
        explanation: profile.explanation().to_owned(),
        resolved_model: map_model_identity(identity),
        metadata: map_model_metadata(model.metadata()),
    })
}

fn map_model_metadata(metadata: &core::ModelMetadata) -> SemanticModelMetadata {
    SemanticModelMetadata {
        identity: map_model_identity(metadata.identity()),
        license: SemanticLicense {
            spdx: metadata.license().spdx().to_owned(),
            notice: metadata.license().notice().to_owned(),
        },
        tokenizer: metadata.tokenizer().as_str().to_owned(),
        dimensions: metadata.dimensions(),
        normalization: match metadata.normalization() {
            core::EmbeddingNormalization::UnitLength => SemanticEmbeddingNormalization::UnitLength,
            core::EmbeddingNormalization::None => SemanticEmbeddingNormalization::None,
        },
        runtime_component_id: metadata.runtime().component_id().as_str().to_owned(),
        runtime_version_requirement: metadata.runtime().version_requirement().to_string(),
        language_coverage: metadata.language_coverage().to_vec(),
        estimated_disk_bytes: metadata.estimated_disk_bytes(),
        estimated_ram_bytes: metadata.estimated_ram_bytes(),
    }
}

fn map_model_identity(identity: &core::ModelIdentity) -> SemanticModelIdentity {
    SemanticModelIdentity::new(identity.model_id().as_str(), identity.revision().as_str())
}

pub(crate) fn map_model_selection(
    selection: &core::ResolvedModelSelection,
) -> SemanticModelSelection {
    SemanticModelSelection::new(
        selection.profile(),
        map_model_identity(selection.identity()),
    )
}

pub(crate) fn map_model_migration_plan(
    plan: &core::ModelMigrationPlan,
) -> SemanticModelMigrationPlan {
    SemanticModelMigrationPlan {
        id: SemanticModelMigrationId::new(plan.id().as_uuid().to_string()),
        from: plan.from().map(map_model_selection),
        target: map_model_selection(plan.target()),
        estimate: SemanticReindexEstimate::new(
            plan.estimate().documents(),
            plan.estimate().source_bytes(),
        ),
        reason: match plan.reason() {
            core::ReindexReason::ModelChanged => SemanticModelMigrationReason::ModelChanged,
            core::ReindexReason::SchemaChanged {
                from_version,
                to_version,
            } => SemanticModelMigrationReason::SchemaChanged {
                from_version,
                to_version,
            },
        },
    }
}

pub(crate) fn map_pending_migration(
    pending: &core::PendingModelMigration,
) -> SemanticModelMigrationProgress {
    SemanticModelMigrationProgress::new(
        SemanticModelMigrationId::new(pending.plan().id().as_uuid().to_string()),
        pending.completed_documents(),
        SemanticReindexEstimate::new(
            pending.plan().estimate().documents(),
            pending.plan().estimate().source_bytes(),
        ),
        map_model_selection(pending.plan().target()),
        match pending.plan().reason() {
            core::ReindexReason::ModelChanged => SemanticModelMigrationReason::ModelChanged,
            core::ReindexReason::SchemaChanged {
                from_version,
                to_version,
            } => SemanticModelMigrationReason::SchemaChanged {
                from_version,
                to_version,
            },
        },
        pending.resume_cursor().map(str::to_owned),
    )
}

pub(crate) fn to_core_import_request(
    request: SemanticLocalModelImportRequest,
) -> core::LocalModelImportRequest {
    core::LocalModelImportRequest {
        source_path: request.source_path,
        model_id: request.model_id,
        upstream_revision: request.upstream_revision,
        license_spdx: request.license_spdx,
        license_notice: request.license_notice,
        tokenizer: request.tokenizer,
        dimensions: request.dimensions,
        normalization: request
            .normalization
            .map(|normalization| match normalization {
                SemanticEmbeddingNormalization::UnitLength => {
                    core::EmbeddingNormalization::UnitLength
                }
                SemanticEmbeddingNormalization::None => core::EmbeddingNormalization::None,
            }),
        runtime_component_id: request.runtime_component_id,
        runtime_version_requirement: request.runtime_version_requirement,
        language_coverage: request.language_coverage,
        estimated_disk_bytes: request.estimated_disk_bytes,
        estimated_ram_bytes: request.estimated_ram_bytes,
    }
}

pub(crate) fn map_model_import_error(error: core::ModelImportError) -> SemanticComponentError {
    match error {
        core::ModelImportError::MissingMetadata { field }
        | core::ModelImportError::InvalidMetadata { field } => {
            SemanticComponentError::InvalidLocalModelMetadata {
                field: map_model_import_field(field),
            }
        }
        core::ModelImportError::InvalidSource => {
            SemanticComponentError::InvalidLocalModelMetadata {
                field: SemanticModelImportField::SourcePath,
            }
        }
        core::ModelImportError::SourceTooLarge => SemanticComponentError::Filesystem {
            message: "local model package size overflowed".to_owned(),
        },
        core::ModelImportError::Io(error) => SemanticComponentError::Filesystem {
            message: error.to_string(),
        },
    }
}

fn map_model_import_field(field: core::ModelImportField) -> SemanticModelImportField {
    match field {
        core::ModelImportField::SourcePath => SemanticModelImportField::SourcePath,
        core::ModelImportField::ModelId => SemanticModelImportField::ModelId,
        core::ModelImportField::UpstreamRevision => SemanticModelImportField::UpstreamRevision,
        core::ModelImportField::License => SemanticModelImportField::License,
        core::ModelImportField::Tokenizer => SemanticModelImportField::Tokenizer,
        core::ModelImportField::Dimensions => SemanticModelImportField::Dimensions,
        core::ModelImportField::Normalization => SemanticModelImportField::Normalization,
        core::ModelImportField::RuntimeCompatibility => {
            SemanticModelImportField::RuntimeCompatibility
        }
        core::ModelImportField::LanguageCoverage => SemanticModelImportField::LanguageCoverage,
        core::ModelImportField::EstimatedDiskBytes => SemanticModelImportField::EstimatedDiskBytes,
        core::ModelImportField::EstimatedRamBytes => SemanticModelImportField::EstimatedRamBytes,
    }
}

fn map_artifact_kind(
    kind: &core::ArtifactKind,
) -> (SemanticComponentKind, Option<SemanticModelIdentity>) {
    match kind {
        core::ArtifactKind::Worker => (SemanticComponentKind::Worker, None),
        core::ArtifactKind::Runtime => (SemanticComponentKind::Runtime, None),
        core::ArtifactKind::Model(identity)
        | core::ArtifactKind::OriginalModel(identity)
        | core::ArtifactKind::ModelFile(identity) => (
            SemanticComponentKind::Model,
            Some(map_model_identity(identity)),
        ),
    }
}

pub(crate) fn map_managed_status(
    state: &core::SemanticState,
    report: &core::SemanticStatusReport,
    trusted_artifact_ids: &BTreeSet<String>,
    observed: SemanticComponentLifecycle,
) -> SemanticComponentStatus {
    let has_trusted_components = report
        .components()
        .iter()
        .any(|component| trusted_artifact_ids.contains(component.artifact_id().as_str()));
    // A worker from an older catalog generation is no longer launchable, so the install is
    // incomplete (not enabled) until the current signed worker is installed again.
    let has_trusted_worker = report.components().iter().any(|component| {
        matches!(component.kind(), core::ArtifactKind::Worker)
            && trusted_artifact_ids.contains(component.artifact_id().as_str())
    });
    let migration = has_trusted_components
        .then(|| state.pending_model_migration().map(map_pending_migration))
        .flatten();
    let lifecycle = if let Some(progress) = migration.clone() {
        SemanticComponentLifecycle::Migrating { progress }
    } else if matches!(
        observed,
        SemanticComponentLifecycle::Offered { .. }
            | SemanticComponentLifecycle::Downloading { .. }
            | SemanticComponentLifecycle::Paused
            | SemanticComponentLifecycle::UpdateFailedRolledBack { .. }
            | SemanticComponentLifecycle::LowDisk { .. }
            | SemanticComponentLifecycle::Uninstalled { .. }
    ) {
        observed
    } else if !has_trusted_components || !has_trusted_worker {
        SemanticComponentLifecycle::Absent
    } else {
        SemanticComponentLifecycle::InstalledEnabled
    };
    let components = report
        .components()
        .iter()
        .map(|component| InstalledSemanticComponent {
            artifact_id: component.artifact_id().as_str().to_owned(),
            component_id: component.component_id().as_str().to_owned(),
            kind: map_artifact_kind(component.kind()).0,
            version: component.version().to_string(),
            state: if !trusted_artifact_ids.contains(component.artifact_id().as_str()) {
                InstalledSemanticComponentState::Rollback
            } else {
                match component.status() {
                    core::ComponentLifecycleStatus::Active => {
                        InstalledSemanticComponentState::Active
                    }
                    core::ComponentLifecycleStatus::Rollback => {
                        InstalledSemanticComponentState::Rollback
                    }
                }
            },
            installed_bytes: component.installed_bytes(),
        })
        .collect();
    let categories = report
        .disk_use()
        .categories()
        .iter()
        .map(|usage| {
            SemanticCategoryDiskUse::new(map_data_category(usage.category()), usage.bytes())
        })
        .collect();
    SemanticComponentStatus {
        lifecycle,
        data_root: Some(state.data_root().path().to_owned()),
        active_model: state.active_model().and_then(|selection| {
            report
                .components()
                .iter()
                .any(|component| {
                    trusted_artifact_ids.contains(component.artifact_id().as_str())
                        && matches!(
                            component.kind(),
                            core::ArtifactKind::Model(identity)
                                | core::ArtifactKind::OriginalModel(identity)
                                if identity == selection.identity()
                        )
                })
                .then(|| {
                    SemanticModelSelection::new(
                        selection.profile(),
                        map_model_identity(selection.identity()),
                    )
                })
        }),
        migration,
        components,
        disk_use: SemanticDiskUse {
            categories,
            total_bytes: report.disk_use().total_bytes(),
        },
    }
}

fn map_data_category(category: core::DataCategory) -> SemanticDataCategory {
    match category {
        core::DataCategory::Catalog => SemanticDataCategory::Catalog,
        core::DataCategory::Extracted => SemanticDataCategory::Extracted,
        core::DataCategory::Zvec => SemanticDataCategory::Zvec,
        core::DataCategory::EmbeddingCache => SemanticDataCategory::EmbeddingCache,
        core::DataCategory::Models => SemanticDataCategory::Models,
        core::DataCategory::Workers => SemanticDataCategory::Workers,
    }
}

pub(crate) fn to_core_counts(counts: SemanticIndexRecordCounts) -> core::EnrolmentDeletionCounts {
    core::EnrolmentDeletionCounts {
        index_records: counts.index_records,
        extracted_files: counts.extracted_files,
        zvec_vectors: counts.zvec_vectors,
        cache_entries: counts.cache_entries,
        conversation_evidence: counts.conversation_evidence,
    }
}

pub(crate) fn from_core_counts(counts: core::EnrolmentDeletionCounts) -> SemanticIndexRecordCounts {
    SemanticIndexRecordCounts {
        index_records: counts.index_records,
        extracted_files: counts.extracted_files,
        zvec_vectors: counts.zvec_vectors,
        cache_entries: counts.cache_entries,
        conversation_evidence: counts.conversation_evidence,
    }
}

pub(crate) fn map_catalog_error(error: core::CatalogError) -> SemanticComponentError {
    SemanticComponentError::Catalog {
        message: error.to_string(),
    }
}

pub(crate) fn map_status_error(error: core::SemanticStatusError) -> SemanticComponentError {
    match error {
        core::SemanticStatusError::SizeOverflow => SemanticComponentError::DiskUseOverflow,
        core::SemanticStatusError::State(error) => map_state_error(error),
        core::SemanticStatusError::UnsafeEntry { path } => SemanticComponentError::Filesystem {
            message: format!(
                "semantic status encountered an unsafe entry: {}",
                path.display()
            ),
        },
        core::SemanticStatusError::Io(error) => SemanticComponentError::Filesystem {
            message: error.to_string(),
        },
    }
}

pub(crate) fn map_install_error(error: core::InstallError) -> SemanticComponentError {
    match error {
        core::InstallError::CatalogChanged | core::InstallError::DataRootChanged => {
            SemanticComponentError::ConsentRequired
        }
        core::InstallError::InsufficientSpace {
            available_bytes,
            required_bytes,
            reserve_bytes,
        } => SemanticComponentError::InsufficientSpace {
            available_bytes,
            required_bytes,
            reserve_bytes,
        },
        core::InstallError::DownloadInterrupted { artifact, source } => {
            SemanticComponentError::DownloadInterrupted {
                artifact_id: artifact.as_str().to_owned(),
                message: source.to_string(),
            }
        }

        core::InstallError::EmptyDownloadChunk { artifact } => {
            SemanticComponentError::DownloadInterrupted {
                artifact_id: artifact.as_str().to_owned(),
                message: "source returned an empty non-final chunk".to_owned(),
            }
        }
        core::InstallError::InstalledArtifactInvalid { artifact }
        | core::InstallError::ChecksumMismatch { artifact }
        | core::InstallError::ArtifactSizeMismatch { artifact, .. } => {
            SemanticComponentError::ArtifactVerificationFailed {
                artifact_id: artifact.as_str().to_owned(),
            }
        }
        core::InstallError::ActivationFailed { artifact, source } => {
            SemanticComponentError::ActivationFailed {
                artifact_id: artifact.as_str().to_owned(),
                message: source.to_string(),
            }
        }
        core::InstallError::Catalog(error) => map_catalog_error(error),
        core::InstallError::FreeSpace(error) => SemanticComponentError::FreeSpaceProbe {
            message: error.to_string(),
        },
        core::InstallError::DataRoot(error) => SemanticComponentError::Filesystem {
            message: error.to_string(),
        },
        core::InstallError::UnsafePath { path } => SemanticComponentError::Filesystem {
            message: format!("unsafe component installation path: {}", path.display()),
        },
        core::InstallError::State(error) => SemanticComponentError::State {
            message: error.to_string(),
        },
        core::InstallError::Io(error) => SemanticComponentError::Filesystem {
            message: error.to_string(),
        },
        core::InstallError::ComponentNotInstalled { component } => SemanticComponentError::State {
            message: format!("component `{}` is not installed", component.as_str()),
        },
        core::InstallError::StaleWorkerUpdate { component } => SemanticComponentError::State {
            message: format!("worker update for `{}` is stale", component.as_str()),
        },
        core::InstallError::MissingActiveModel => SemanticComponentError::State {
            message: "automatic worker update requires an active model".to_owned(),
        },
        core::InstallError::SizeOverflow => SemanticComponentError::State {
            message: "component size estimate overflowed".to_owned(),
        },
    }
}

pub(crate) fn map_state_error(error: core::SemanticStateError) -> SemanticComponentError {
    match error {
        core::SemanticStateError::StaleMigration | core::SemanticStateError::NoPendingMigration => {
            SemanticComponentError::InvalidMigrationPlan
        }
        core::SemanticStateError::InvalidMigrationProgress { completed, total }
        | core::SemanticStateError::MigrationIncomplete { completed, total } => {
            SemanticComponentError::InvalidMigrationProgress {
                completed_documents: completed,
                total_documents: total,
            }
        }
        other => SemanticComponentError::State {
            message: other.to_string(),
        },
    }
}

impl From<core::SemanticStateError> for SemanticComponentError {
    fn from(error: core::SemanticStateError) -> Self {
        map_state_error(error)
    }
}
