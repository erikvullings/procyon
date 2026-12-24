//! Explicit semantic-library application/transport mappings.

use std::collections::BTreeMap;

use fm_domain::{Location, ProviderId, WorkspaceId};
use fm_semantic_library as core;
use fm_transport_dto::{
    ConfirmSemanticEnrolmentRequestDto, ConfirmSemanticExclusionRequestDto, GemmaMediaSelectionDto,
    GetSemanticFolderStatusRequestDto, InspectSemanticJsonlRequestDto,
    PlanSemanticExclusionRequestDto, PreviewSemanticEnrolmentRequestDto,
    ResumeSemanticCleanupRequestDto, SemanticBudgetKindDto, SemanticCleanupStateDto,
    SemanticCleanupStatusDto, SemanticDeletionCategoryDto, SemanticDeletionCategoryStatusDto,
    SemanticEligibilityOverrideDto, SemanticEligibilityOverrideStatusDto,
    SemanticEligibilityReasonCountDto, SemanticEligibilityReasonDto, SemanticEnrolmentEstimateDto,
    SemanticEnrolmentPreviewDto, SemanticEstimateCompletenessDto, SemanticExclusionPlanDto,
    SemanticExclusionStatusDto, SemanticFacetCountDto, SemanticFacetTypeDto,
    SemanticFailedSourceDto, SemanticFolderConsentDto, SemanticFolderStatusDto,
    SemanticJsonlInspectionDto, SemanticJsonlKeyDto, SemanticJsonlKeyKindDto,
    SemanticJsonlMappingDto, SemanticLibraryAuthorityDto, SemanticLibraryCapabilitiesDto,
    SemanticLibraryErrorCodeDto, SemanticLibraryErrorDetailsDto, SemanticLibraryErrorDto,
    SemanticLibraryIdentityDto, SemanticLibraryModelIdentityDto, SemanticLibraryOperationDto,
    SemanticLibraryResourceBudgetsDto, SemanticLibraryResourceProfileDto,
    SemanticLibraryResourceProfileKindDto, SemanticLibraryRevisionRequestDto,
    SemanticLibraryStatusDto, SemanticRootAvailabilityDto, SemanticRootStatusDto,
    SemanticSkippedFilesDto, SemanticUnavailableReasonDto, UpdateGemmaMediaRequestDto,
    UpdateSemanticEligibilityOverridesRequestDto, UpdateSemanticRootWorkspacesRequestDto,
};
use uuid::Uuid;

use crate::FileManagerService;
use crate::semantic_library::{
    SemanticAccessContext, SemanticBudgetKind, SemanticCleanupState, SemanticCleanupStatus,
    SemanticDeletionCategory, SemanticDeletionCategoryStatus, SemanticEligibilityOverrideStatus,
    SemanticEligibilityReasonCount, SemanticEnrolmentEstimateStatus, SemanticEnrolmentPreview,
    SemanticEstimateCompleteness, SemanticExclusionPlan, SemanticExclusionStatus,
    SemanticFolderConsent, SemanticFolderContext, SemanticFolderStatus, SemanticLibraryAuthority,
    SemanticLibraryCapabilities, SemanticLibraryError, SemanticLibraryIdentity,
    SemanticLibraryModelIdentity, SemanticLibraryOperation, SemanticLibraryStatus,
    SemanticResourceProfile, SemanticRootAvailability, SemanticRootStatus,
    SemanticUnavailableReason, parse_semantic_deletion_plan_id, parse_semantic_root_id,
};

/// Maps semantic-library authority to its wire discriminator.
#[must_use]
pub const fn semantic_library_authority_to_dto(
    authority: SemanticLibraryAuthority,
) -> SemanticLibraryAuthorityDto {
    match authority {
        SemanticLibraryAuthority::Unavailable => SemanticLibraryAuthorityDto::Unavailable,
        SemanticLibraryAuthority::DesktopManaged => SemanticLibraryAuthorityDto::DesktopManaged,
        SemanticLibraryAuthority::AdministratorProvisioned => {
            SemanticLibraryAuthorityDto::AdministratorProvisioned
        }
        SemanticLibraryAuthority::DeterministicMock => {
            SemanticLibraryAuthorityDto::DeterministicMock
        }
    }
}

/// Maps semantic-library capabilities to their wire representation.
#[must_use]
pub fn semantic_library_capabilities_to_dto(
    capabilities: SemanticLibraryCapabilities,
) -> SemanticLibraryCapabilitiesDto {
    SemanticLibraryCapabilitiesDto {
        authority: semantic_library_authority_to_dto(capabilities.authority()),
        operations: capabilities
            .operations()
            .iter()
            .copied()
            .map(semantic_library_operation_to_dto)
            .collect(),
    }
}

/// Maps semantic-library status to its safe wire projection.
///
/// `indexing_managed` says whether this host feeds enrolled folders to the worker itself
/// ([`crate::SemanticIndexingPolicy::is_managed`]); clients offer a rescan only when it does.
#[must_use]
pub fn semantic_library_status_to_dto(
    status: SemanticLibraryStatus,
    indexing_managed: bool,
) -> SemanticLibraryStatusDto {
    SemanticLibraryStatusDto {
        indexing_managed,
        available: status.available,
        revision: status.revision,
        paused: status.paused,
        library: status.library.map(semantic_library_identity_to_dto),
        gemma_media: status.gemma_media.map(|media| GemmaMediaSelectionDto {
            images: media.images,
            audio: media.audio,
            video: media.video,
        }),
        resource_profile: status
            .resource_profile
            .map(semantic_resource_profile_to_dto),
        reconciliation_interval_seconds: status.reconciliation_interval_seconds,
        roots: status
            .roots
            .into_iter()
            .map(semantic_root_status_to_dto)
            .collect(),
        normalized_excerpts_retained_locally: status.normalized_excerpts_retained_locally,
    }
}

/// Maps an application failure to the shared HTTP/Tauri shape.
#[must_use]
pub fn semantic_library_error_to_dto(
    error: SemanticLibraryError,
    request_id: Uuid,
) -> SemanticLibraryErrorDto {
    let message = error.to_string();
    let (code, details) = match error {
        SemanticLibraryError::Unavailable => (SemanticLibraryErrorCodeDto::Unavailable, None),
        SemanticLibraryError::AuthorityDenied {
            authority,
            operation,
        } => (
            SemanticLibraryErrorCodeDto::AuthorityDenied,
            Some(SemanticLibraryErrorDetailsDto::AuthorityDenied {
                authority: semantic_library_authority_to_dto(authority),
                operation: semantic_library_operation_to_dto(operation),
            }),
        ),
        SemanticLibraryError::AccessDenied => (SemanticLibraryErrorCodeDto::AccessDenied, None),
        SemanticLibraryError::IncompatibleLibraryIdentity => (
            SemanticLibraryErrorCodeDto::IncompatibleLibraryIdentity,
            None,
        ),
        SemanticLibraryError::InvalidRequest => (SemanticLibraryErrorCodeDto::InvalidRequest, None),
        SemanticLibraryError::RemovalRequiresConfirmation => {
            (SemanticLibraryErrorCodeDto::InvalidRequest, None)
        }
        SemanticLibraryError::WorkspaceRequired => {
            (SemanticLibraryErrorCodeDto::WorkspaceRequired, None)
        }
        SemanticLibraryError::NotEnrolled => (SemanticLibraryErrorCodeDto::NotEnrolled, None),
        SemanticLibraryError::AlreadyExcluded => {
            (SemanticLibraryErrorCodeDto::AlreadyExcluded, None)
        }
        SemanticLibraryError::UnsafeEligibilityOverride => {
            (SemanticLibraryErrorCodeDto::UnsafeEligibilityOverride, None)
        }
        SemanticLibraryError::StaleRevision { expected, actual } => (
            SemanticLibraryErrorCodeDto::StaleRevision,
            Some(SemanticLibraryErrorDetailsDto::StaleRevision { expected, actual }),
        ),
        SemanticLibraryError::StaleConfirmation => {
            (SemanticLibraryErrorCodeDto::StaleConfirmation, None)
        }
        SemanticLibraryError::NotFound => (SemanticLibraryErrorCodeDto::NotFound, None),
        SemanticLibraryError::Persistence => (SemanticLibraryErrorCodeDto::Persistence, None),
        SemanticLibraryError::Cleanup => (SemanticLibraryErrorCodeDto::Cleanup, None),
        SemanticLibraryError::StateUnavailable => {
            (SemanticLibraryErrorCodeDto::StateUnavailable, None)
        }
        SemanticLibraryError::RevisionOverflow => {
            (SemanticLibraryErrorCodeDto::RevisionOverflow, None)
        }
    };
    SemanticLibraryErrorDto {
        code,
        message,
        request_id,
        details,
    }
}

impl FileManagerService {
    /// Changes the current Gemma media consent after checking the revision.
    pub async fn update_gemma_media_dto(
        &self,
        access: &SemanticAccessContext,
        request: UpdateGemmaMediaRequestDto,
    ) -> Result<SemanticLibraryStatusDto, SemanticLibraryError> {
        self.update_semantic_gemma_media(
            access,
            core::GemmaMediaSelection {
                images: request.images,
                audio: request.audio,
                video: request.video,
            },
            request.policy_revision,
            request.confirm_removal,
        )
        .await
        .map(|status| self.library_status_to_dto(status))
    }

    fn library_status_to_dto(&self, status: SemanticLibraryStatus) -> SemanticLibraryStatusDto {
        semantic_library_status_to_dto(status, self.semantic_indexing_policy().is_managed())
    }

    /// Returns semantic-library capabilities as a wire DTO.
    pub async fn semantic_library_capabilities_dto(
        &self,
        access: &SemanticAccessContext,
    ) -> SemanticLibraryCapabilitiesDto {
        semantic_library_capabilities_to_dto(self.semantic_library_capabilities(access).await)
    }

    /// Returns semantic-library status as a wire DTO.
    ///
    /// # Errors
    ///
    /// Returns an authorization, lock, or persistence failure.
    pub async fn semantic_library_status_dto(
        &self,
        access: &SemanticAccessContext,
    ) -> Result<SemanticLibraryStatusDto, SemanticLibraryError> {
        self.semantic_library_status(access)
            .await
            .map(|status| self.library_status_to_dto(status))
    }

    /// Returns active-folder consent as a wire DTO.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, or persistence failure.
    pub async fn semantic_folder_status_dto(
        &self,
        access: &SemanticAccessContext,
        request: GetSemanticFolderStatusRequestDto,
    ) -> Result<SemanticFolderStatusDto, SemanticLibraryError> {
        let context = semantic_folder_context(request.workspace_id, request.location)?;
        self.semantic_library_folder_status(access, context)
            .await
            .map(semantic_folder_status_to_dto)
    }

    /// Creates an enrolment disclosure from a wire request.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, or persistence failure.
    pub async fn preview_semantic_enrolment(
        &self,
        access: &SemanticAccessContext,
        request: PreviewSemanticEnrolmentRequestDto,
    ) -> Result<SemanticEnrolmentPreviewDto, SemanticLibraryError> {
        self.ensure_semantic_library_operation(access, SemanticLibraryOperation::PreviewEnrolment)
            .await?;
        let context = semantic_folder_context(request.workspace_id, request.location)?;
        let jsonl_mapping = request
            .jsonl_mapping
            .map(jsonl_mapping_from_dto)
            .transpose()?;
        self.semantic_library_preview_enrolment_with_options(
            access,
            context,
            request.recursive,
            request.pdf_images_enabled,
            request.pdf_image_page_budget,
            jsonl_mapping,
        )
        .await
        .map(semantic_enrolment_preview_to_dto)
    }

    /// Reads the first records of a visible `.jsonl` file and lists its keys
    /// with a suggested mapping, so the user can choose what to index.
    ///
    /// # Errors
    ///
    /// Returns an authority, workspace, or request failure when the file is not
    /// a readable file of the active folder.
    pub async fn inspect_semantic_jsonl_file(
        &self,
        access: &SemanticAccessContext,
        request: InspectSemanticJsonlRequestDto,
    ) -> Result<SemanticJsonlInspectionDto, SemanticLibraryError> {
        self.ensure_semantic_library_operation(access, SemanticLibraryOperation::PreviewEnrolment)
            .await?;
        let context = semantic_folder_context(request.workspace_id, request.location)?;
        self.ensure_enrolment_file(&context).await?;
        let sample = self
            .read_jsonl_sample(&context.location)
            .await
            .map_err(|_| SemanticLibraryError::InvalidRequest)?;
        Ok(jsonl_inspection_to_dto(
            &fm_semantic_conversion::inspect_jsonl_sample(&sample.bytes, sample.truncated),
        ))
    }

    /// Confirms one live enrolment disclosure.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, stale-revision,
    /// stale-confirmation, or persistence failure.
    pub async fn confirm_semantic_enrolment(
        &self,
        access: &SemanticAccessContext,
        request: ConfirmSemanticEnrolmentRequestDto,
    ) -> Result<SemanticLibraryStatusDto, SemanticLibraryError> {
        self.ensure_semantic_library_operation(access, SemanticLibraryOperation::Enrol)
            .await?;
        let location = request.location.clone();
        let context = semantic_folder_context(request.workspace_id, request.location)?;
        let status = self
            .semantic_library_confirm_enrolment(
                access,
                &request.confirmation_id,
                request.policy_revision,
                context,
            )
            .await
            .map(|status| self.library_status_to_dto(status))?;
        // Under a managed policy the newly included folder is indexed in the background.
        match status
            .roots
            .iter()
            .find(|root| root.location == location)
            .and_then(|root| root.id.parse().ok())
        {
            Some(root_id) => {
                self.start_managed_root_reconcile(access, root_id, "after including a folder")
                    .await;
            }
            None if self.semantic_indexing_policy().is_managed() => {
                tracing::error!(
                    "semantic indexing could not resolve the newly enrolled root identity"
                );
            }
            None => {}
        }
        Ok(status)
    }

    /// Creates an authoritative exclusion plan.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, consent-state, or
    /// persistence failure.
    pub async fn plan_semantic_exclusion(
        &self,
        access: &SemanticAccessContext,
        request: PlanSemanticExclusionRequestDto,
    ) -> Result<SemanticExclusionPlanDto, SemanticLibraryError> {
        self.ensure_semantic_library_operation(access, SemanticLibraryOperation::PlanExclusion)
            .await?;
        let context = semantic_folder_context(request.workspace_id, request.location)?;
        self.semantic_library_plan_exclusion(access, context, request.policy_revision)
            .await
            .map(semantic_exclusion_plan_to_dto)
    }

    /// Confirms one live exclusion plan.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, stale-revision,
    /// stale-confirmation, or persistence failure.
    pub async fn confirm_semantic_exclusion(
        &self,
        access: &SemanticAccessContext,
        request: ConfirmSemanticExclusionRequestDto,
    ) -> Result<SemanticLibraryStatusDto, SemanticLibraryError> {
        self.ensure_semantic_library_operation(access, SemanticLibraryOperation::ConfirmExclusion)
            .await?;
        let context = semantic_folder_context(request.workspace_id, request.location)?;
        self.semantic_library_confirm_exclusion(
            access,
            &request.confirmation_id,
            request.policy_revision,
            context,
        )
        .await
        .map(|status| self.library_status_to_dto(status))
    }

    /// Resumes a durable cleanup plan.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, not-found, stale-revision, or
    /// persistence failure.
    pub async fn resume_semantic_cleanup(
        &self,
        access: &SemanticAccessContext,
        request: ResumeSemanticCleanupRequestDto,
    ) -> Result<SemanticLibraryStatusDto, SemanticLibraryError> {
        self.semantic_library_resume_cleanup(
            access,
            parse_semantic_deletion_plan_id(&request.plan_id)?,
            request.policy_revision,
        )
        .await
        .map(|status| self.library_status_to_dto(status))
    }

    /// Pauses ingestion without revoking consent.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, or persistence
    /// failure.
    pub async fn pause_semantic_library(
        &self,
        access: &SemanticAccessContext,
        request: SemanticLibraryRevisionRequestDto,
    ) -> Result<SemanticLibraryStatusDto, SemanticLibraryError> {
        self.semantic_library_pause(access, request.policy_revision)
            .await
            .map(|status| self.library_status_to_dto(status))
    }

    /// Resumes ingestion.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, or persistence
    /// failure.
    pub async fn resume_semantic_library(
        &self,
        access: &SemanticAccessContext,
        request: SemanticLibraryRevisionRequestDto,
    ) -> Result<SemanticLibraryStatusDto, SemanticLibraryError> {
        self.semantic_library_resume(access, request.policy_revision)
            .await
            .map(|status| self.library_status_to_dto(status))
    }

    /// Replaces fixed reason-based root overrides.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, workspace, unsafe-override,
    /// not-found, stale-revision, or persistence failure.
    pub async fn update_semantic_eligibility_overrides(
        &self,
        access: &SemanticAccessContext,
        request: UpdateSemanticEligibilityOverridesRequestDto,
    ) -> Result<SemanticLibraryStatusDto, SemanticLibraryError> {
        self.ensure_semantic_library_operation(
            access,
            SemanticLibraryOperation::UpdateEligibilityOverrides,
        )
        .await?;
        let mut overrides = BTreeMap::new();
        for override_status in request.overrides {
            let previous = overrides.insert(
                semantic_eligibility_reason_from_dto(override_status.reason),
                semantic_eligibility_override_from_dto(override_status.action),
            );
            if previous.is_some() {
                return Err(SemanticLibraryError::InvalidRequest);
            }
        }
        self.semantic_library_update_eligibility_overrides(
            access,
            parse_semantic_root_id(&request.root_id)?,
            WorkspaceId::from(request.workspace_id),
            request.policy_revision,
            overrides,
        )
        .await
        .map(|status| self.library_status_to_dto(status))
    }
}

impl FileManagerService {
    /// Chooses the workspaces a root is available in; none selected means all.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, not-found, stale-revision, or
    /// persistence failure.
    pub async fn update_semantic_root_workspaces(
        &self,
        access: &SemanticAccessContext,
        request: UpdateSemanticRootWorkspacesRequestDto,
    ) -> Result<SemanticLibraryStatusDto, SemanticLibraryError> {
        self.ensure_semantic_library_operation(
            access,
            SemanticLibraryOperation::UpdateRootWorkspaces,
        )
        .await?;
        let root_id = parse_semantic_root_id(&request.root_id)?;
        let status = self
            .semantic_library_update_root_workspaces(
                access,
                root_id,
                request
                    .workspace_ids
                    .into_iter()
                    .map(WorkspaceId::from)
                    .collect(),
                request.policy_revision,
            )
            .await
            .map(|status| self.library_status_to_dto(status))?;
        // Workspaces that gained the root need their own index of it.
        self.start_managed_root_reconcile(access, root_id, "after changing a folder's workspaces")
            .await;
        Ok(status)
    }

    /// Re-reads an enrolled folder and re-runs its indexing, so files that failed to index or
    /// now need OCR are tried again.
    ///
    /// Runs in the background and only when the service's indexing policy is managed; the status
    /// shows the progress. An unmanaged service accepts the request and does nothing.
    ///
    /// # Errors
    ///
    /// Returns an invalid-request failure for a malformed root id, or an authority failure when the
    /// caller may not start indexing.
    pub async fn rescan_semantic_root(
        &self,
        access: &SemanticAccessContext,
        root_id: &str,
    ) -> Result<(), SemanticLibraryError> {
        let root_id = parse_semantic_root_id(root_id)?;
        // Indexing is started only by an authority that may also enrol folders.
        self.ensure_semantic_library_operation(access, SemanticLibraryOperation::Enrol)
            .await?;
        self.start_managed_root_reconcile(access, root_id, "while rescanning a folder")
            .await;
        Ok(())
    }
}

fn semantic_folder_context(
    workspace_id: Uuid,
    location: fm_transport_dto::LocationDto,
) -> Result<SemanticFolderContext, SemanticLibraryError> {
    let location = Location::try_new(ProviderId::new(location.provider_id), location.uri)
        .map_err(|_| SemanticLibraryError::InvalidRequest)?;
    Ok(SemanticFolderContext::new(
        WorkspaceId::from(workspace_id),
        location,
    ))
}

fn semantic_library_identity_to_dto(
    identity: SemanticLibraryIdentity,
) -> SemanticLibraryIdentityDto {
    SemanticLibraryIdentityDto {
        library_id: identity.library_id,
        model: semantic_library_model_identity_to_dto(identity.model),
    }
}

fn semantic_library_model_identity_to_dto(
    identity: SemanticLibraryModelIdentity,
) -> SemanticLibraryModelIdentityDto {
    SemanticLibraryModelIdentityDto {
        model_id: identity.model_id,
        revision: identity.revision,
        dimensions: identity.dimensions,
        embedding_space: identity.embedding_space,
    }
}

fn semantic_resource_profile_to_dto(
    profile: SemanticResourceProfile,
) -> SemanticLibraryResourceProfileDto {
    SemanticLibraryResourceProfileDto {
        kind: match profile.kind {
            core::ResourceProfileKind::Compact => SemanticLibraryResourceProfileKindDto::Compact,
            core::ResourceProfileKind::Balanced => SemanticLibraryResourceProfileKindDto::Balanced,
            core::ResourceProfileKind::Quality => SemanticLibraryResourceProfileKindDto::Quality,
        },
        budgets: SemanticLibraryResourceBudgetsDto {
            max_documents: profile.budgets.max_documents,
            max_source_bytes_per_document: profile.budgets.max_source_bytes_per_document,
            max_total_source_bytes: profile.budgets.max_total_source_bytes,
            max_total_extracted_bytes: profile.budgets.max_total_extracted_bytes,
            max_total_vector_bytes: profile.budgets.max_total_vector_bytes,
        },
    }
}

fn facet_type_from_dto(dto: SemanticFacetTypeDto) -> core::FacetType {
    match dto {
        SemanticFacetTypeDto::Date => core::FacetType::Date,
        SemanticFacetTypeDto::Text => core::FacetType::Text,
        SemanticFacetTypeDto::Number => core::FacetType::Number,
        SemanticFacetTypeDto::Category => core::FacetType::Category,
    }
}

fn facet_type_to_dto(dto: core::FacetType) -> SemanticFacetTypeDto {
    match dto {
        core::FacetType::Date => SemanticFacetTypeDto::Date,
        core::FacetType::Text => SemanticFacetTypeDto::Text,
        core::FacetType::Number => SemanticFacetTypeDto::Number,
        core::FacetType::Category => SemanticFacetTypeDto::Category,
    }
}

fn jsonl_mapping_from_dto(
    dto: SemanticJsonlMappingDto,
) -> Result<core::JsonlRecordMapping, SemanticLibraryError> {
    let mapping = core::JsonlRecordMapping {
        title: dto.title,
        body: dto.body,
        source: dto.source,
        reference: dto.reference,
        date: dto.date,
        extra: dto.extra,
        keep: dto.keep,
        facets: dto
            .facets
            .into_iter()
            .map(|(key, kind)| (key, facet_type_from_dto(kind)))
            .collect(),
    };
    mapping
        .validate()
        .map_err(|_| SemanticLibraryError::InvalidRequest)?;
    Ok(mapping)
}

fn jsonl_mapping_to_dto(mapping: core::JsonlRecordMapping) -> SemanticJsonlMappingDto {
    SemanticJsonlMappingDto {
        title: mapping.title,
        body: mapping.body,
        source: mapping.source,
        reference: mapping.reference,
        date: mapping.date,
        extra: mapping.extra,
        keep: mapping.keep,
        facets: mapping
            .facets
            .into_iter()
            .map(|(key, kind)| (key, facet_type_to_dto(kind)))
            .collect(),
    }
}

fn jsonl_inspection_to_dto(
    inspection: &fm_semantic_conversion::JsonlInspection,
) -> SemanticJsonlInspectionDto {
    use fm_semantic_conversion::JsonlValueKind as Kind;
    SemanticJsonlInspectionDto {
        records_sampled: inspection.records,
        lines_skipped: inspection.skipped,
        keys: inspection
            .keys
            .iter()
            .map(|key| SemanticJsonlKeyDto {
                key: key.key.clone(),
                present: key.present,
                kind: match key.kind {
                    Kind::Text => SemanticJsonlKeyKindDto::Text,
                    Kind::Number => SemanticJsonlKeyKindDto::Number,
                    Kind::Boolean => SemanticJsonlKeyKindDto::Boolean,
                    Kind::List => SemanticJsonlKeyKindDto::List,
                    Kind::Binary => SemanticJsonlKeyKindDto::Binary,
                    Kind::Mixed => SemanticJsonlKeyKindDto::Mixed,
                },
                average_chars: key.average_chars,
                sample: key.sample.clone(),
            })
            .collect(),
        suggested_mapping: SemanticJsonlMappingDto {
            title: inspection.suggested.title.clone(),
            body: inspection.suggested.body.clone(),
            source: inspection.suggested.source.clone(),
            reference: inspection.suggested.reference.clone(),
            date: inspection.suggested.date.clone(),
            extra: inspection.suggested.extra.clone(),
            keep: inspection.suggested.keep.clone(),
            facets: inspection
                .suggested
                .facets
                .iter()
                .map(|(key, kind)| {
                    let kind = match kind {
                        fm_semantic_conversion::FacetType::Date => SemanticFacetTypeDto::Date,
                        fm_semantic_conversion::FacetType::Text => SemanticFacetTypeDto::Text,
                        fm_semantic_conversion::FacetType::Number => SemanticFacetTypeDto::Number,
                        fm_semantic_conversion::FacetType::Category => {
                            SemanticFacetTypeDto::Category
                        }
                    };
                    (key.clone(), kind)
                })
                .collect(),
        },
    }
}

fn semantic_root_status_to_dto(root: SemanticRootStatus) -> SemanticRootStatusDto {
    SemanticRootStatusDto {
        id: root.id,
        location: root.location.into(),
        recursive: root.recursive,
        pdf_images_enabled: root.pdf_images_enabled,
        pdf_image_page_budget: root.pdf_image_page_budget,
        jsonl_mapping: root.jsonl_mapping.map(jsonl_mapping_to_dto),
        stable_identity_verified: root.stable_identity_verified,
        workspace_references: root.workspace_references,
        eligibility_overrides: root
            .eligibility_overrides
            .into_iter()
            .map(semantic_eligibility_override_status_to_dto)
            .collect(),
        attached_vocabulary_ids: root.attached_vocabulary_ids,
        eligibility_reason_counts: root
            .eligibility_reason_counts
            .into_iter()
            .map(semantic_eligibility_reason_count_to_dto)
            .collect(),
        ocr_required_files: root
            .ocr_required_files
            .into_iter()
            .map(Into::into)
            .collect(),
        failed_sources: root
            .failed_sources
            .into_iter()
            .map(|source| SemanticFailedSourceDto {
                location: source.location.into(),
                reason: source.reason,
            })
            .collect(),
        invalid_facet_counts: root
            .invalid_facet_counts
            .into_iter()
            .map(|(key, count)| SemanticFacetCountDto { key, count })
            .collect(),
        invalid_facet_counts_truncated: root.invalid_facet_counts_truncated,
        skipped_files: root
            .skipped_files
            .into_iter()
            .map(|skipped| SemanticSkippedFilesDto {
                reason: semantic_eligibility_reason_to_dto(skipped.reason),
                files: skipped.files.into_iter().map(Into::into).collect(),
            })
            .collect(),
        availability: match root.availability {
            SemanticRootAvailability::Available => SemanticRootAvailabilityDto::Available,
            SemanticRootAvailability::TemporarilyUnavailable { reason } => {
                SemanticRootAvailabilityDto::TemporarilyUnavailable { reason }
            }
        },
        reconciliation_generation: root.reconciliation_generation,
        indexed_generation: root.indexed_generation,
        exclusions: root
            .exclusions
            .into_iter()
            .map(semantic_exclusion_status_to_dto)
            .collect(),
    }
}

fn semantic_eligibility_override_status_to_dto(
    status: SemanticEligibilityOverrideStatus,
) -> SemanticEligibilityOverrideStatusDto {
    SemanticEligibilityOverrideStatusDto {
        reason: semantic_eligibility_reason_to_dto(status.reason),
        action: match status.action {
            core::EligibilityOverride::Include => SemanticEligibilityOverrideDto::Include,
            core::EligibilityOverride::Exclude => SemanticEligibilityOverrideDto::Exclude,
        },
    }
}

fn semantic_exclusion_status_to_dto(
    exclusion: SemanticExclusionStatus,
) -> SemanticExclusionStatusDto {
    SemanticExclusionStatusDto {
        id: exclusion.id,
        location: exclusion.location.into(),
        cleanup: semantic_cleanup_status_to_dto(exclusion.cleanup),
    }
}

fn semantic_cleanup_status_to_dto(cleanup: SemanticCleanupStatus) -> SemanticCleanupStatusDto {
    SemanticCleanupStatusDto {
        plan_id: cleanup.plan_id,
        status: match cleanup.status {
            SemanticCleanupState::Pending => SemanticCleanupStateDto::Pending,
            SemanticCleanupState::Running => SemanticCleanupStateDto::Running,
            SemanticCleanupState::Failed => SemanticCleanupStateDto::Failed,
            SemanticCleanupState::Complete => SemanticCleanupStateDto::Complete,
        },
        categories: cleanup
            .categories
            .into_iter()
            .map(semantic_deletion_category_status_to_dto)
            .collect(),
    }
}

fn semantic_deletion_category_status_to_dto(
    category: SemanticDeletionCategoryStatus,
) -> SemanticDeletionCategoryStatusDto {
    SemanticDeletionCategoryStatusDto {
        category: semantic_deletion_category_to_dto(category.category),
        total_items: category.total_items,
        completed_items: category.completed_items,
        complete: category.complete,
        last_error: category.last_error,
    }
}

fn semantic_folder_status_to_dto(status: SemanticFolderStatus) -> SemanticFolderStatusDto {
    SemanticFolderStatusDto {
        consent: match status.consent {
            SemanticFolderConsent::IncludedHere => SemanticFolderConsentDto::IncludedHere,
            SemanticFolderConsent::InheritedFromParent => {
                SemanticFolderConsentDto::InheritedFromParent
            }
            SemanticFolderConsent::Excluded => SemanticFolderConsentDto::Excluded,
            SemanticFolderConsent::NotIncluded => SemanticFolderConsentDto::NotIncluded,
        },
        root_id: status.root_id,
        exclusion_id: status.exclusion_id,
        workspace_referenced: status.workspace_referenced,
        source_available: status.source_available,
        unavailable_reason: status
            .unavailable_reason
            .map(|reason| reason.message().to_owned()),
        unavailable_reason_code: status.unavailable_reason.map(unavailable_reason_to_dto),
    }
}

fn semantic_enrolment_preview_to_dto(
    preview: SemanticEnrolmentPreview,
) -> SemanticEnrolmentPreviewDto {
    SemanticEnrolmentPreviewDto {
        confirmation_id: preview.confirmation_id,
        policy_revision: preview.policy_revision,
        location: preview.location.into(),
        recursive: preview.recursive,
        pdf_images_enabled: preview.pdf_images_enabled,
        pdf_image_page_budget: preview.pdf_image_page_budget,
        jsonl_mapping: preview.jsonl_mapping.map(jsonl_mapping_to_dto),
        estimate: semantic_estimate_to_dto(preview.estimate),
        normalized_excerpts_retained_locally: preview.normalized_excerpts_retained_locally,
    }
}

fn semantic_estimate_to_dto(
    estimate: SemanticEnrolmentEstimateStatus,
) -> SemanticEnrolmentEstimateDto {
    SemanticEnrolmentEstimateDto {
        completeness: match estimate.completeness {
            SemanticEstimateCompleteness::Estimated => SemanticEstimateCompletenessDto::Estimated,
            SemanticEstimateCompleteness::Partial => SemanticEstimateCompletenessDto::Partial,
            SemanticEstimateCompleteness::Unavailable => {
                SemanticEstimateCompletenessDto::Unavailable
            }
        },
        estimated_files: estimate.estimated_files,
        estimated_source_bytes: estimate.estimated_source_bytes,
        estimated_extracted_bytes: estimate.estimated_extracted_bytes,
        estimated_vector_bytes: estimate.estimated_vector_bytes,
        estimated_additional_local_bytes: estimate.estimated_additional_local_bytes,
        missing_model_download_bytes: estimate.missing_model_download_bytes,
        skipped_reason_counts: estimate
            .skipped_reason_counts
            .into_iter()
            .map(semantic_eligibility_reason_count_to_dto)
            .collect(),
        exceeded_budgets: estimate
            .exceeded_budgets
            .into_iter()
            .map(|kind| match kind {
                SemanticBudgetKind::Documents => SemanticBudgetKindDto::Documents,
                SemanticBudgetKind::SourceBytes => SemanticBudgetKindDto::SourceBytes,
                SemanticBudgetKind::ExtractedBytes => SemanticBudgetKindDto::ExtractedBytes,
                SemanticBudgetKind::VectorBytes => SemanticBudgetKindDto::VectorBytes,
            })
            .collect(),
        unavailable_reason: estimate
            .unavailable_reason
            .map(|reason| reason.message().to_owned()),
        unavailable_reason_code: estimate.unavailable_reason.map(unavailable_reason_to_dto),
    }
}

fn unavailable_reason_to_dto(reason: SemanticUnavailableReason) -> SemanticUnavailableReasonDto {
    match reason {
        SemanticUnavailableReason::SourceUnavailable => {
            SemanticUnavailableReasonDto::SourceUnavailable
        }
        SemanticUnavailableReason::NoRecursiveEstimate => {
            SemanticUnavailableReasonDto::NoRecursiveEstimate
        }
    }
}

fn semantic_eligibility_reason_count_to_dto(
    count: SemanticEligibilityReasonCount,
) -> SemanticEligibilityReasonCountDto {
    SemanticEligibilityReasonCountDto {
        reason: semantic_eligibility_reason_to_dto(count.reason),
        count: count.count,
    }
}

fn semantic_exclusion_plan_to_dto(plan: SemanticExclusionPlan) -> SemanticExclusionPlanDto {
    SemanticExclusionPlanDto {
        confirmation_id: plan.confirmation_id,
        policy_revision: plan.policy_revision,
        root_id: plan.root_id,
        location: plan.location.into(),
        categories: plan
            .categories
            .into_iter()
            .map(semantic_deletion_category_status_to_dto)
            .collect(),
    }
}

const fn semantic_library_operation_to_dto(
    operation: SemanticLibraryOperation,
) -> SemanticLibraryOperationDto {
    match operation {
        SemanticLibraryOperation::ViewStatus => SemanticLibraryOperationDto::ViewStatus,
        SemanticLibraryOperation::ViewFolderStatus => SemanticLibraryOperationDto::ViewFolderStatus,
        SemanticLibraryOperation::PreviewEnrolment => SemanticLibraryOperationDto::PreviewEnrolment,
        SemanticLibraryOperation::Enrol => SemanticLibraryOperationDto::Enrol,
        SemanticLibraryOperation::PlanExclusion => SemanticLibraryOperationDto::PlanExclusion,
        SemanticLibraryOperation::ConfirmExclusion => SemanticLibraryOperationDto::ConfirmExclusion,
        SemanticLibraryOperation::ResumeCleanup => SemanticLibraryOperationDto::ResumeCleanup,
        SemanticLibraryOperation::Pause => SemanticLibraryOperationDto::Pause,
        SemanticLibraryOperation::Resume => SemanticLibraryOperationDto::Resume,
        SemanticLibraryOperation::UpdateEligibilityOverrides => {
            SemanticLibraryOperationDto::UpdateEligibilityOverrides
        }
        SemanticLibraryOperation::UpdateRootWorkspaces => {
            SemanticLibraryOperationDto::UpdateRootWorkspaces
        }
        SemanticLibraryOperation::UpdateGemmaMedia => SemanticLibraryOperationDto::UpdateGemmaMedia,
    }
}

const fn semantic_deletion_category_to_dto(
    category: SemanticDeletionCategory,
) -> SemanticDeletionCategoryDto {
    match category {
        SemanticDeletionCategory::Occurrences => SemanticDeletionCategoryDto::Occurrences,
        SemanticDeletionCategory::ExtractedContent => SemanticDeletionCategoryDto::ExtractedContent,
        SemanticDeletionCategory::Summaries => SemanticDeletionCategoryDto::Summaries,
        SemanticDeletionCategory::Labels => SemanticDeletionCategoryDto::Labels,
        SemanticDeletionCategory::OrphanVectors => SemanticDeletionCategoryDto::OrphanVectors,
        SemanticDeletionCategory::ConversationEvidencePins => {
            SemanticDeletionCategoryDto::ConversationEvidencePins
        }
    }
}

const fn semantic_eligibility_reason_to_dto(
    reason: core::EligibilityReason,
) -> SemanticEligibilityReasonDto {
    match reason {
        core::EligibilityReason::Hidden => SemanticEligibilityReasonDto::Hidden,
        core::EligibilityReason::System => SemanticEligibilityReasonDto::System,
        core::EligibilityReason::ApplicationOrPackageBundle => {
            SemanticEligibilityReasonDto::ApplicationOrPackageBundle
        }
        core::EligibilityReason::DependencyDirectory => {
            SemanticEligibilityReasonDto::DependencyDirectory
        }
        core::EligibilityReason::BuildDirectory => SemanticEligibilityReasonDto::BuildDirectory,
        core::EligibilityReason::CacheDirectory => SemanticEligibilityReasonDto::CacheDirectory,
        core::EligibilityReason::GitIgnored => SemanticEligibilityReasonDto::GitIgnored,
        core::EligibilityReason::UnsupportedMime => SemanticEligibilityReasonDto::UnsupportedMime,
        core::EligibilityReason::Oversized => SemanticEligibilityReasonDto::Oversized,
        core::EligibilityReason::OnlineOnly => SemanticEligibilityReasonDto::OnlineOnly,
        core::EligibilityReason::OverBudget => SemanticEligibilityReasonDto::OverBudget,
        core::EligibilityReason::SymlinkOutsideRoot => {
            SemanticEligibilityReasonDto::SymlinkOutsideRoot
        }
        core::EligibilityReason::ExplicitlyExcluded => {
            SemanticEligibilityReasonDto::ExplicitlyExcluded
        }
    }
}

const fn semantic_eligibility_reason_from_dto(
    reason: SemanticEligibilityReasonDto,
) -> core::EligibilityReason {
    match reason {
        SemanticEligibilityReasonDto::Hidden => core::EligibilityReason::Hidden,
        SemanticEligibilityReasonDto::System => core::EligibilityReason::System,
        SemanticEligibilityReasonDto::ApplicationOrPackageBundle => {
            core::EligibilityReason::ApplicationOrPackageBundle
        }
        SemanticEligibilityReasonDto::DependencyDirectory => {
            core::EligibilityReason::DependencyDirectory
        }
        SemanticEligibilityReasonDto::BuildDirectory => core::EligibilityReason::BuildDirectory,
        SemanticEligibilityReasonDto::CacheDirectory => core::EligibilityReason::CacheDirectory,
        SemanticEligibilityReasonDto::GitIgnored => core::EligibilityReason::GitIgnored,
        SemanticEligibilityReasonDto::UnsupportedMime => core::EligibilityReason::UnsupportedMime,
        SemanticEligibilityReasonDto::Oversized => core::EligibilityReason::Oversized,
        SemanticEligibilityReasonDto::OnlineOnly => core::EligibilityReason::OnlineOnly,
        SemanticEligibilityReasonDto::OverBudget => core::EligibilityReason::OverBudget,
        SemanticEligibilityReasonDto::SymlinkOutsideRoot => {
            core::EligibilityReason::SymlinkOutsideRoot
        }
        SemanticEligibilityReasonDto::ExplicitlyExcluded => {
            core::EligibilityReason::ExplicitlyExcluded
        }
    }
}

const fn semantic_eligibility_override_from_dto(
    action: SemanticEligibilityOverrideDto,
) -> core::EligibilityOverride {
    match action {
        SemanticEligibilityOverrideDto::Include => core::EligibilityOverride::Include,
        SemanticEligibilityOverrideDto::Exclude => core::EligibilityOverride::Exclude,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_status_maps_invalid_facet_truncation() {
        let root = SemanticRootStatus {
            id: "root-a".to_owned(),
            location: Location::from_native_path(&std::env::temp_dir().join("facet-status"))
                .unwrap(),
            recursive: false,
            pdf_images_enabled: false,
            pdf_image_page_budget: None,
            jsonl_mapping: None,
            stable_identity_verified: false,
            workspace_references: Vec::new(),
            eligibility_overrides: Vec::new(),
            attached_vocabulary_ids: Vec::new(),
            eligibility_reason_counts: Vec::new(),
            ocr_required_files: Vec::new(),
            failed_sources: Vec::new(),
            invalid_facet_counts: BTreeMap::from([("facet-00".to_owned(), 1)]),
            invalid_facet_counts_truncated: true,
            skipped_files: Vec::new(),
            availability: SemanticRootAvailability::Available,
            reconciliation_generation: 0,
            indexed_generation: 0,
            indexed_occurrences: 0,
            completed_occurrences_by_workspace: BTreeMap::new(),
            unverified_legacy_occurrences_by_workspace: BTreeMap::new(),
            exclusions: Vec::new(),
        };
        assert!(semantic_root_status_to_dto(root).invalid_facet_counts_truncated);
    }

    #[test]
    fn stale_revision_error_keeps_machine_readable_revisions() {
        let dto = semantic_library_error_to_dto(
            SemanticLibraryError::StaleRevision {
                expected: 3,
                actual: 4,
            },
            Uuid::nil(),
        );
        assert_eq!(dto.code, SemanticLibraryErrorCodeDto::StaleRevision);
        assert_eq!(
            dto.details,
            Some(SemanticLibraryErrorDetailsDto::StaleRevision {
                expected: 3,
                actual: 4,
            })
        );
    }
}
