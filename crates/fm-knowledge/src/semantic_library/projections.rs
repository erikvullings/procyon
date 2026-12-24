use super::*;

pub(crate) fn apply_exclusion(
    data: &mut LibraryData,
    root_id: core::RootId,
    exclusion_id: core::ExclusionId,
    location: &Location,
) -> Result<(), SemanticLibraryError> {
    if data
        .policy
        .root(root_id)
        .is_some_and(|root| root.location() == location)
    {
        data.policy
            .exclude_root(root_id, exclusion_id)
            .map_err(map_policy_error)
    } else {
        data.policy
            .exclude_descendant(root_id, exclusion_id, location.clone())
            .map_err(map_policy_error)
    }
}

pub(crate) fn next_confirmation(
    cache: &mut LibraryCache,
    deterministic: bool,
    prefix: &str,
) -> String {
    if deterministic {
        let value = format!("mock-{prefix}-confirmation-{}", cache.next_id);
        cache.next_id = cache.next_id.saturating_add(1);
        value
    } else {
        Uuid::new_v4().to_string()
    }
}

pub(crate) fn next_root_id(cache: &mut LibraryCache, deterministic: bool) -> core::RootId {
    if deterministic {
        let id = core::RootId::from_uuid(Uuid::from_u128(0x179_0000 + cache.next_id));
        cache.next_id = cache.next_id.saturating_add(1);
        id
    } else {
        core::RootId::new()
    }
}

pub(crate) fn next_exclusion_id(
    cache: &mut LibraryCache,
    deterministic: bool,
) -> core::ExclusionId {
    if deterministic {
        let id = core::ExclusionId::from_uuid(Uuid::from_u128(0x179_1000 + cache.next_id));
        cache.next_id = cache.next_id.saturating_add(1);
        id
    } else {
        core::ExclusionId::new()
    }
}

pub(crate) fn project_estimate(
    estimate: &SemanticEnrolmentEstimate,
    budgets: core::ResourceBudgets,
) -> SemanticEnrolmentEstimateStatus {
    let estimated_additional_local_bytes = estimate
        .estimated_extracted_bytes
        .zip(estimate.estimated_vector_bytes)
        .and_then(|(extracted, vectors)| extracted.checked_add(vectors))
        .and_then(|subtotal| {
            estimate
                .missing_model_download_bytes
                .and_then(|model| subtotal.checked_add(model))
        });
    let mut exceeded_budgets = Vec::new();
    if estimate
        .estimated_files
        .is_some_and(|value| value > budgets.max_documents)
    {
        exceeded_budgets.push(SemanticBudgetKind::Documents);
    }
    if estimate
        .estimated_source_bytes
        .is_some_and(|value| value > budgets.max_total_source_bytes)
    {
        exceeded_budgets.push(SemanticBudgetKind::SourceBytes);
    }
    if estimate
        .estimated_extracted_bytes
        .is_some_and(|value| value > budgets.max_total_extracted_bytes)
    {
        exceeded_budgets.push(SemanticBudgetKind::ExtractedBytes);
    }
    if estimate
        .estimated_vector_bytes
        .is_some_and(|value| value > budgets.max_total_vector_bytes)
    {
        exceeded_budgets.push(SemanticBudgetKind::VectorBytes);
    }
    SemanticEnrolmentEstimateStatus {
        completeness: estimate.completeness,
        estimated_files: estimate.estimated_files,
        estimated_source_bytes: estimate.estimated_source_bytes,
        estimated_extracted_bytes: estimate.estimated_extracted_bytes,
        estimated_vector_bytes: estimate.estimated_vector_bytes,
        estimated_additional_local_bytes,
        missing_model_download_bytes: estimate.missing_model_download_bytes,
        skipped_reason_counts: reason_counts(&estimate.skipped_reason_counts),
        exceeded_budgets,
        unavailable_reason: estimate.unavailable_reason,
    }
}

pub(crate) fn project_status(data: &LibraryData) -> SemanticLibraryStatus {
    let library = data.policy.library();
    let model = library.model();
    SemanticLibraryStatus {
        available: true,
        revision: data.policy.revision(),
        paused: data.state.is_paused(),
        library: Some(SemanticLibraryIdentity {
            library_id: library.id().to_string(),
            model: SemanticLibraryModelIdentity {
                model_id: model.model_id().to_owned(),
                revision: model.revision().to_owned(),
                dimensions: model.dimensions(),
                embedding_space: model.embedding_space().to_owned(),
            },
        }),
        gemma_media: data.policy.gemma_media(),
        resource_profile: Some(SemanticResourceProfile {
            kind: data.policy.resource_profile().kind,
            budgets: data.policy.resource_profile().budgets,
        }),
        reconciliation_interval_seconds: Some(data.policy.reconciliation_interval_seconds()),
        roots: data
            .policy
            .roots()
            .values()
            .map(|root| project_root(root, data, data.state.eligibility_reason_counts(root.id())))
            .collect(),
        normalized_excerpts_retained_locally: true,
    }
}

pub(crate) fn project_root(
    root: &core::EnrolledRoot,
    data: &LibraryData,
    counts: Option<&core::EligibilityReasonCounts>,
) -> SemanticRootStatus {
    SemanticRootStatus {
        id: root.id().to_string(),
        location: root.location().clone(),
        recursive: root.recursive(),
        pdf_images_enabled: root.pdf_images_enabled(),
        pdf_image_page_budget: root.pdf_image_page_budget(),
        jsonl_mapping: root.jsonl_mapping().cloned(),
        stable_identity_verified: root.filesystem_identity().is_some(),
        workspace_references: root
            .workspace_references()
            .iter()
            .copied()
            .map(Into::into)
            .collect(),
        eligibility_overrides: root
            .eligibility_overrides()
            .iter()
            .map(|(reason, action)| SemanticEligibilityOverrideStatus {
                reason: *reason,
                action: *action,
            })
            .collect(),
        attached_vocabulary_ids: root
            .vocabulary_ids()
            .iter()
            .map(|id| id.as_str().to_owned())
            .collect(),
        eligibility_reason_counts: counts.map_or_else(Vec::new, reason_counts),
        ocr_required_files: Vec::new(),
        failed_sources: Vec::new(),
        invalid_facet_counts: BTreeMap::new(),
        invalid_facet_counts_truncated: false,
        skipped_files: Vec::new(),
        availability: match data.catalog.root_availability(root.id()) {
            core::RootAvailability::Available => SemanticRootAvailability::Available,
            core::RootAvailability::TemporarilyUnavailable { .. } => {
                SemanticRootAvailability::TemporarilyUnavailable {
                    reason: "The source is currently unavailable.".to_owned(),
                }
            }
        },
        reconciliation_generation: data.catalog.reconciliation_generation(root.id()),
        indexed_generation: data.state.indexed_generation(root.id()),
        indexed_occurrences: u64::try_from(data.catalog.root_occurrence_count(root.id()))
            .unwrap_or(u64::MAX),
        completed_occurrences_by_workspace: root
            .workspace_references()
            .iter()
            .map(|workspace_id| {
                (
                    Uuid::from(*workspace_id),
                    u64::try_from(
                        data.catalog
                            .root_completed_count(core::OccurrenceScope::new(
                                *workspace_id,
                                root.id(),
                            )),
                    )
                    .unwrap_or(u64::MAX),
                )
            })
            .collect(),
        unverified_legacy_occurrences_by_workspace: root
            .workspace_references()
            .iter()
            .map(|workspace_id| {
                (
                    Uuid::from(*workspace_id),
                    u64::try_from(data.catalog.root_unverified_legacy_count(
                        core::OccurrenceScope::new(*workspace_id, root.id()),
                    ))
                    .unwrap_or(u64::MAX),
                )
            })
            .collect(),
        exclusions: root
            .exclusions()
            .iter()
            .map(|exclusion| SemanticExclusionStatus {
                id: exclusion.id().to_string(),
                location: exclusion.location().clone(),
                cleanup: exclusion.deletion_plan_id().map_or_else(
                    || SemanticCleanupStatus {
                        plan_id: None,
                        status: match exclusion.cleanup_status() {
                            core::ExclusionCleanupStatus::Pending => SemanticCleanupState::Pending,
                            core::ExclusionCleanupStatus::Complete => {
                                SemanticCleanupState::Complete
                            }
                        },
                        categories: empty_cleanup_categories(),
                    },
                    |plan_id| {
                        data.catalog.deletion_plan(plan_id).map_or_else(
                            || SemanticCleanupStatus {
                                plan_id: Some(plan_id.to_string()),
                                status: SemanticCleanupState::Pending,
                                categories: empty_cleanup_categories(),
                            },
                            cleanup_projection,
                        )
                    },
                ),
            })
            .collect(),
    }
}

pub(crate) fn project_folder_status(
    consent: core::ConsentState,
    policy: &core::SemanticLibraryPolicy,
    catalog: &core::SemanticCatalog,
    workspace_id: WorkspaceId,
) -> SemanticFolderStatus {
    let (consent, root_id, exclusion_id) = match consent {
        core::ConsentState::IncludedHere { root_id } => {
            (SemanticFolderConsent::IncludedHere, Some(root_id), None)
        }
        core::ConsentState::InheritedFromParent { root_id } => (
            SemanticFolderConsent::InheritedFromParent,
            Some(root_id),
            None,
        ),
        core::ConsentState::Excluded {
            root_id,
            exclusion_id,
        } => (
            SemanticFolderConsent::Excluded,
            Some(root_id),
            Some(exclusion_id),
        ),
        core::ConsentState::NotIncluded => {
            return SemanticFolderStatus {
                consent: SemanticFolderConsent::NotIncluded,
                root_id: None,
                exclusion_id: None,
                workspace_referenced: false,
                source_available: true,
                unavailable_reason: None,
            };
        }
    };
    let availability = root_id
        .map(|id| catalog.root_availability(id))
        .unwrap_or_default();
    let workspace_referenced = root_id
        .and_then(|id| policy.root(id))
        .is_some_and(|root| root.applies_to(workspace_id));
    let (source_available, unavailable_reason) = match availability {
        core::RootAvailability::Available => (true, None),
        core::RootAvailability::TemporarilyUnavailable { .. } => {
            (false, Some(SemanticUnavailableReason::SourceUnavailable))
        }
    };
    SemanticFolderStatus {
        consent,
        root_id: root_id.map(|id| id.to_string()),
        exclusion_id: exclusion_id.map(|id| id.to_string()),
        workspace_referenced,
        source_available,
        unavailable_reason,
    }
}

pub(crate) fn reason_counts(
    counts: &core::EligibilityReasonCounts,
) -> Vec<SemanticEligibilityReasonCount> {
    counts
        .as_map()
        .iter()
        .map(|(reason, count)| SemanticEligibilityReasonCount {
            reason: *reason,
            count: *count,
        })
        .collect()
}

pub(crate) fn cleanup_projection(plan: &core::ExclusionDeletionPlan) -> SemanticCleanupStatus {
    SemanticCleanupStatus {
        plan_id: Some(plan.id().to_string()),
        status: match plan.status() {
            core::DeletionPlanStatus::Running => SemanticCleanupState::Running,
            core::DeletionPlanStatus::Failed => SemanticCleanupState::Failed,
            core::DeletionPlanStatus::Complete => SemanticCleanupState::Complete,
        },
        categories: cleanup_categories(plan),
    }
}

pub(crate) fn cleanup_categories(
    plan: &core::ExclusionDeletionPlan,
) -> Vec<SemanticDeletionCategoryStatus> {
    core::DeletionCategory::all()
        .iter()
        .copied()
        .map(|category| {
            let progress = plan.progress(category);
            SemanticDeletionCategoryStatus {
                category: map_deletion_category(category),
                total_items: progress.total_items(),
                completed_items: progress.completed_items(),
                complete: progress.is_complete(),
                last_error: progress
                    .last_error()
                    .map(|_| "Cleanup failed; retry is available.".to_owned()),
            }
        })
        .collect()
}

pub(crate) fn empty_cleanup_categories() -> Vec<SemanticDeletionCategoryStatus> {
    core::DeletionCategory::all()
        .iter()
        .copied()
        .map(|category| SemanticDeletionCategoryStatus {
            category: map_deletion_category(category),
            total_items: 0,
            completed_items: 0,
            complete: false,
            last_error: None,
        })
        .collect()
}

/// Returns the stable textual discriminator used inside idempotency keys.
///
/// It is deliberately independent of `Debug`, which is a diagnostic format and
/// may change; a persisted external deletion key may not.
pub(crate) const fn category_key(category: SemanticDeletionCategory) -> &'static str {
    match category {
        SemanticDeletionCategory::Occurrences => "occurrences",
        SemanticDeletionCategory::ExtractedContent => "extracted-content",
        SemanticDeletionCategory::Summaries => "summaries",
        SemanticDeletionCategory::Labels => "labels",
        SemanticDeletionCategory::OrphanVectors => "orphan-vectors",
        SemanticDeletionCategory::ConversationEvidencePins => "conversation-evidence-pins",
    }
}

pub(crate) const fn map_deletion_category(
    category: core::DeletionCategory,
) -> SemanticDeletionCategory {
    match category {
        core::DeletionCategory::Occurrences => SemanticDeletionCategory::Occurrences,
        core::DeletionCategory::ExtractedContent => SemanticDeletionCategory::ExtractedContent,
        core::DeletionCategory::Summaries => SemanticDeletionCategory::Summaries,
        core::DeletionCategory::Labels => SemanticDeletionCategory::Labels,
        core::DeletionCategory::OrphanVectors => SemanticDeletionCategory::OrphanVectors,
        core::DeletionCategory::ConversationEvidencePins => {
            SemanticDeletionCategory::ConversationEvidencePins
        }
    }
}

pub(crate) const fn is_safely_overridable(reason: core::EligibilityReason) -> bool {
    matches!(
        reason,
        core::EligibilityReason::Hidden
            | core::EligibilityReason::System
            | core::EligibilityReason::ApplicationOrPackageBundle
            | core::EligibilityReason::DependencyDirectory
            | core::EligibilityReason::BuildDirectory
            | core::EligibilityReason::CacheDirectory
            | core::EligibilityReason::GitIgnored
    )
}

pub(crate) const fn root_unavailability_message(
    reason: core::RootUnavailabilityReason,
) -> &'static str {
    match reason {
        core::RootUnavailabilityReason::UnprovenIdentity => {
            "The source identity could not be verified."
        }
        core::RootUnavailabilityReason::AmbiguousIdentity => {
            "More than one source has the enrolled identity."
        }
        core::RootUnavailabilityReason::CrossVolume => {
            "The source appears on another volume and needs confirmation."
        }
        core::RootUnavailabilityReason::PathReused => {
            "The enrolled path now refers to a different source."
        }
        core::RootUnavailabilityReason::CrossProvider => {
            "The source appears through another provider and needs confirmation."
        }
        core::RootUnavailabilityReason::Missing => "The source is currently unavailable.",
        core::RootUnavailabilityReason::RelocationConflict => {
            "The source move conflicts with another enrolled root."
        }
    }
}
