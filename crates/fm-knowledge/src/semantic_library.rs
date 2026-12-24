//! Host-neutral semantic-library enrolment and consent capability.
//!
//! This service is the only application-layer owner of the durable consent
//! policy, catalog, runtime state, optimistic revisions, and confirmation
//! tokens. Hosts expose its projections; neither transport is allowed to
//! mutate the core documents directly.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard};

use fm_domain::{Location, WorkspaceId};
use fm_semantic_library as core;
use fm_semantic_worker::rag_retrieval::{
    RagRetrievalPolicy, RagRetrievalRequest, RagSourceRestriction,
};
use fm_semantic_worker::semantic_storage::QueryFilters;
use thiserror::Error;
use uuid::Uuid;
mod composition;
mod locked;
mod managed;
mod operations;
mod projections;
mod scope;
mod service;
#[cfg(test)]
mod tenant_tests;

/// Principal controlling semantic-library policy in the current host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticLibraryAuthority {
    /// No library implementation was configured.
    Unavailable,
    /// The local desktop user controls the device-local library.
    DesktopManaged,
    /// A server administrator provisioned a read-only private library.
    AdministratorProvisioned,
    /// In-process deterministic mock behavior.
    DeterministicMock,
}

/// Explicit semantic-library operation advertised to clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SemanticLibraryOperation {
    /// Read the complete safe policy/status projection.
    ViewStatus,
    /// Read effective consent for the active folder.
    ViewFolderStatus,
    /// Inspect a folder before granting durable consent.
    PreviewEnrolment,
    /// Confirm a live enrolment preview.
    Enrol,
    /// Create an authoritative destructive exclusion plan.
    PlanExclusion,
    /// Confirm an exclusion plan.
    ConfirmExclusion,
    /// Resume incomplete or failed cleanup.
    ResumeCleanup,
    /// Pause ingestion while retaining consent and data.
    Pause,
    /// Resume ingestion.
    Resume,
    /// Replace safe per-root eligibility overrides.
    UpdateEligibilityOverrides,
    /// Choose the workspaces a root is available in (none selected means all).
    UpdateRootWorkspaces,
    /// Change optional Gemma media permissions without changing vector dimensions.
    UpdateGemmaMedia,
}

/// Authority and operations exposed by the active semantic-library service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticLibraryCapabilities {
    authority: SemanticLibraryAuthority,
    operations: Vec<SemanticLibraryOperation>,
}

impl SemanticLibraryCapabilities {
    /// Returns the authority that owns this capability.
    #[must_use]
    pub const fn authority(&self) -> SemanticLibraryAuthority {
        self.authority
    }

    /// Returns supported operations in stable presentation order.
    #[must_use]
    pub fn operations(&self) -> &[SemanticLibraryOperation] {
        &self.operations
    }

    /// Reports whether an operation is supported.
    #[must_use]
    pub fn supports(&self, operation: SemanticLibraryOperation) -> bool {
        self.operations.contains(&operation)
    }
}

/// Provider-neutral active-folder context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticFolderContext {
    /// Active workspace.
    pub workspace_id: WorkspaceId,
    /// Active provider-owned folder.
    pub location: Location,
}

impl SemanticFolderContext {
    /// Creates a folder context after the facade has verified it is active.
    #[must_use]
    pub const fn new(workspace_id: WorkspaceId, location: Location) -> Self {
        Self {
            workspace_id,
            location,
        }
    }
}

/// Effective folder consent state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticFolderConsent {
    /// This exact folder is an enrolled root.
    IncludedHere,
    /// Consent comes from a recursively enrolled ancestor.
    InheritedFromParent,
    /// An explicit exclusion revokes consent.
    Excluded,
    /// No root grants consent.
    NotIncluded,
}

/// Safe active-folder consent projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticFolderStatus {
    /// Effective state.
    pub consent: SemanticFolderConsent,
    /// Root granting or formerly granting consent.
    pub root_id: Option<String>,
    /// Most-specific exclusion, when excluded.
    pub exclusion_id: Option<String>,
    /// Whether the active workspace is attached to the granting root.
    pub workspace_referenced: bool,
    /// Whether the source root is currently reachable.
    pub source_available: bool,
    /// Sanitized unavailability explanation.
    pub unavailable_reason: Option<SemanticUnavailableReason>,
}

/// Why a source or an estimate is unavailable; clients localise it by variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticUnavailableReason {
    /// The source root is temporarily unreachable.
    SourceUnavailable,
    /// No provider-neutral recursive estimate exists for this source.
    NoRecursiveEstimate,
}

impl SemanticUnavailableReason {
    /// English fallback text.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::SourceUnavailable => "The source is currently unavailable.",
            Self::NoRecursiveEstimate => {
                "A provider-neutral recursive estimate is not available for this source."
            }
        }
    }
}

/// Completeness of a provider-owned estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticEstimateCompleteness {
    /// The provider completed its bounded enumeration.
    Estimated,
    /// Enumeration was bounded or some entries could not be inspected.
    Partial,
    /// No trustworthy estimate is currently available.
    Unavailable,
}

/// Stable provider identity discovered by the host, never sent to the worker or
/// exposed by transport projections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticRootIdentity {
    volume_id: String,
    file_id: String,
}

impl SemanticRootIdentity {
    /// Creates an opaque stable `(volume, file)` identity.
    #[must_use]
    pub fn new(volume_id: impl Into<String>, file_id: impl Into<String>) -> Self {
        Self {
            volume_id: volume_id.into(),
            file_id: file_id.into(),
        }
    }
}

/// Provider-owned estimate used to build an enrolment disclosure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticEnrolmentEstimate {
    /// Whether enumeration was complete, partial, or unavailable.
    pub completeness: SemanticEstimateCompleteness,
    /// Estimated eligible files, absent when unavailable.
    pub estimated_files: Option<u64>,
    /// Estimated source bytes, absent when unavailable.
    pub estimated_source_bytes: Option<u64>,
    /// Estimated normalized excerpt bytes, absent when unavailable.
    pub estimated_extracted_bytes: Option<u64>,
    /// Estimated vector bytes, absent when unavailable.
    pub estimated_vector_bytes: Option<u64>,
    /// Skipped entries grouped by stable policy reason.
    pub skipped_reason_counts: core::EligibilityReasonCounts,
    /// Model bytes still missing, absent when not knowable.
    pub missing_model_download_bytes: Option<u64>,
    /// Reason an estimate is unavailable.
    pub unavailable_reason: Option<SemanticUnavailableReason>,
    /// Provider identity retained only for consent tracking.
    pub filesystem_identity: Option<SemanticRootIdentity>,
}

impl SemanticEnrolmentEstimate {
    /// Creates an explicit unavailable result without invented numeric values.
    #[must_use]
    pub fn unavailable(reason: SemanticUnavailableReason) -> Self {
        Self {
            completeness: SemanticEstimateCompleteness::Unavailable,
            estimated_files: None,
            estimated_source_bytes: None,
            estimated_extracted_bytes: None,
            estimated_vector_bytes: None,
            skipped_reason_counts: core::EligibilityReasonCounts::default(),
            missing_model_download_bytes: None,
            unavailable_reason: Some(reason),
            filesystem_identity: None,
        }
    }
}

/// Injected provider-side estimation boundary.
///
/// Implementations enumerate through host VFS capabilities. The semantic
/// worker is deliberately absent from this interface and receives no paths.
pub trait SemanticEnrolmentEstimator: Send + Sync {
    /// Returns a bounded estimate or an explicit unavailable result.
    fn estimate(&self, location: &Location, recursive: bool) -> SemanticEnrolmentEstimate;
}

/// Estimator used until provider-neutral recursive enumeration lands.
pub struct UnavailableSemanticEnrolmentEstimator;

impl SemanticEnrolmentEstimator for UnavailableSemanticEnrolmentEstimator {
    fn estimate(&self, _location: &Location, _recursive: bool) -> SemanticEnrolmentEstimate {
        SemanticEnrolmentEstimate::unavailable(SemanticUnavailableReason::NoRecursiveEstimate)
    }
}

/// Desktop estimator that retains stable identity for local roots while leaving
/// provider-neutral recursive size estimation explicitly unavailable.
pub struct LocalSemanticEnrolmentEstimator;

impl SemanticEnrolmentEstimator for LocalSemanticEnrolmentEstimator {
    fn estimate(&self, location: &Location, _recursive: bool) -> SemanticEnrolmentEstimate {
        let mut estimate =
            SemanticEnrolmentEstimate::unavailable(SemanticUnavailableReason::NoRecursiveEstimate);
        estimate.filesystem_identity = fm_vfs_local::stable_filesystem_identity(location)
            .map(|(volume, file)| SemanticRootIdentity::new(volume, file));
        estimate
    }
}

/// Fixed deterministic estimator for tests and mock mode.
pub struct FixedSemanticEnrolmentEstimator {
    estimate: SemanticEnrolmentEstimate,
}

impl FixedSemanticEnrolmentEstimator {
    /// Creates a fixed estimator.
    #[must_use]
    pub const fn new(estimate: SemanticEnrolmentEstimate) -> Self {
        Self { estimate }
    }
}

impl SemanticEnrolmentEstimator for FixedSemanticEnrolmentEstimator {
    fn estimate(&self, _location: &Location, _recursive: bool) -> SemanticEnrolmentEstimate {
        self.estimate.clone()
    }
}

/// One skip reason and its observed/estimated count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticEligibilityReasonCount {
    /// Stable reason.
    pub reason: core::EligibilityReason,
    /// Count observed by the estimator or ingestion coordinator.
    pub count: u64,
}

/// One hard budget that a preview estimate appears to exceed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticBudgetKind {
    /// Document count.
    Documents,
    /// Cumulative source bytes.
    SourceBytes,
    /// Cumulative normalized excerpt bytes.
    ExtractedBytes,
    /// Cumulative vector bytes.
    VectorBytes,
}

/// Transport-safe estimate projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticEnrolmentEstimateStatus {
    /// Completeness marker; numeric values are estimates, never exact promises.
    pub completeness: SemanticEstimateCompleteness,
    /// Estimated eligible file count.
    pub estimated_files: Option<u64>,
    /// Estimated source bytes.
    pub estimated_source_bytes: Option<u64>,
    /// Estimated normalized excerpt bytes retained locally.
    pub estimated_extracted_bytes: Option<u64>,
    /// Estimated vector storage.
    pub estimated_vector_bytes: Option<u64>,
    /// Estimated additional local bytes including a missing model.
    pub estimated_additional_local_bytes: Option<u64>,
    /// Estimated missing model download.
    pub missing_model_download_bytes: Option<u64>,
    /// Stable skipped-reason counts.
    pub skipped_reason_counts: Vec<SemanticEligibilityReasonCount>,
    /// Hard budgets the estimate appears to exceed.
    pub exceeded_budgets: Vec<SemanticBudgetKind>,
    /// Unavailability reason.
    pub unavailable_reason: Option<SemanticUnavailableReason>,
}

/// Confirmation-gated enrolment disclosure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticEnrolmentPreview {
    /// Opaque server-generated confirmation identity.
    pub confirmation_id: String,
    /// Policy revision this preview was built from.
    pub policy_revision: u64,
    /// Provider-neutral folder reviewed by the user.
    pub location: Location,
    /// Whether consent is recursive.
    pub recursive: bool,
    /// Whether this root separately consents to PDF page-image embeddings.
    pub pdf_images_enabled: bool,
    /// Per-document page-image budget, or `None` for no cap.
    pub pdf_image_page_budget: Option<u32>,
    /// Chosen JSON Lines keys when the reviewed location is a single file.
    pub jsonl_mapping: Option<core::JsonlRecordMapping>,
    /// Bounded estimate projection.
    pub estimate: SemanticEnrolmentEstimateStatus,
    /// Explicit retention disclosure.
    pub normalized_excerpts_retained_locally: bool,
}

/// Root availability independent of consent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticRootAvailability {
    /// Provider source is reachable.
    Available,
    /// Evidence remains queryable but source links cannot currently open.
    TemporarilyUnavailable {
        /// Sanitized provider diagnostic.
        reason: String,
    },
}

/// Cleanup lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticCleanupState {
    /// Consent is revoked and cleanup has not yet been planned.
    Pending,
    /// Cleanup has incomplete categories.
    Running,
    /// A category failed and can be resumed.
    Failed,
    /// Every mandatory category completed.
    Complete,
}

/// Stable destructive artifact category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticDeletionCategory {
    /// Provider occurrence records.
    Occurrences,
    /// Retained normalized excerpts.
    ExtractedContent,
    /// Derived summaries.
    Summaries,
    /// Derived labels.
    Labels,
    /// Vectors no longer referenced elsewhere.
    OrphanVectors,
    /// Saved-conversation evidence pins.
    ConversationEvidencePins,
}

/// Visible progress for one mandatory cleanup category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticDeletionCategoryStatus {
    /// Stable category.
    pub category: SemanticDeletionCategory,
    /// Authoritatively derived total.
    pub total_items: u64,
    /// Durably completed items.
    pub completed_items: u64,
    /// Whether this category committed.
    pub complete: bool,
    /// Sanitized last failure.
    pub last_error: Option<String>,
}

/// Complete cleanup projection for an exclusion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticCleanupStatus {
    /// Opaque durable plan identity.
    pub plan_id: Option<String>,
    /// Derived overall state.
    pub status: SemanticCleanupState,
    /// Every mandatory artifact category.
    pub categories: Vec<SemanticDeletionCategoryStatus>,
}

/// One explicit exclusion beneath an enrolled root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticExclusionStatus {
    /// Stable exclusion identity.
    pub id: String,
    /// Provider-neutral excluded location.
    pub location: Location,
    /// Destructive cleanup status.
    pub cleanup: SemanticCleanupStatus,
}

/// One fixed eligibility override.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticEligibilityOverrideStatus {
    /// Curated reason being overridden.
    pub reason: core::EligibilityReason,
    /// Include or exclude action.
    pub action: core::EligibilityOverride,
}

/// Safe status projection for one globally enrolled root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticRootStatus {
    /// Stable path-independent root identity.
    pub id: String,
    /// Provider-neutral location already visible in the file manager.
    pub location: Location,
    /// Whether descendants inherit consent.
    pub recursive: bool,
    /// Whether this root separately consents to PDF page-image embeddings.
    pub pdf_images_enabled: bool,
    /// Per-document page-image budget, or `None` for no cap.
    pub pdf_image_page_budget: Option<u32>,
    /// Chosen JSON Lines keys when the root is a single file.
    pub jsonl_mapping: Option<core::JsonlRecordMapping>,
    /// Whether the provider supplied stable filesystem identity.
    pub stable_identity_verified: bool,
    /// Workspaces referring to this global consent.
    pub workspace_references: Vec<Uuid>,
    /// Fixed reason-based overrides; never arbitrary patterns.
    pub eligibility_overrides: Vec<SemanticEligibilityOverrideStatus>,
    /// Persisted attached vocabulary identifiers.
    pub attached_vocabulary_ids: Vec<String>,
    /// Last visible reason counts, when an estimator supplied them.
    pub eligibility_reason_counts: Vec<SemanticEligibilityReasonCount>,
    /// Files whose latest completed reconciliation requires OCR.
    pub ocr_required_files: Vec<Location>,
    /// Files whose latest completed reconciliation failed to index, with a sanitized reason.
    pub failed_sources: Vec<SemanticFailedSource>,
    /// Invalid JSON Lines facet values from the latest reconciliation, grouped by key.
    pub invalid_facet_counts: BTreeMap<String, u64>,
    /// Whether invalid facet keys were omitted because the diagnostic cap was reached.
    pub invalid_facet_counts_truncated: bool,
    /// Files skipped by the last reconciliation, grouped by reason and capped per reason.
    pub skipped_files: Vec<SemanticSkippedFiles>,
    /// Current source reachability.
    pub availability: SemanticRootAvailability,
    /// Last complete catalog reconciliation.
    pub reconciliation_generation: u64,
    /// Last generation committed to runtime state.
    pub indexed_generation: u64,
    /// Observed occurrences, which may not yet have completed worker ingestion.
    pub indexed_occurrences: u64,
    /// Worker-completed occurrences per attached workspace, including incomplete passes.
    pub completed_occurrences_by_workspace: BTreeMap<Uuid, u64>,
    /// Older occurrences without worker-completion receipts per workspace.
    pub unverified_legacy_occurrences_by_workspace: BTreeMap<Uuid, u64>,
    /// Explicit descendant/root exclusions.
    pub exclusions: Vec<SemanticExclusionStatus>,
}

/// A file whose latest completed reconciliation failed to index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticFailedSource {
    /// The file that failed to index.
    pub location: Location,
    /// Sanitized reason from the worker or conversion step.
    pub reason: String,
}

/// Files skipped for one eligibility reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticSkippedFiles {
    /// Why the files were skipped.
    pub reason: core::EligibilityReason,
    /// The skipped files (capped; the reason count holds the full total).
    pub files: Vec<Location>,
}

/// Immutable model identity in the safe policy projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticLibraryModelIdentity {
    /// Curated or expert model identifier.
    pub model_id: String,
    /// Immutable upstream revision.
    pub revision: String,
    /// Embedding dimensions.
    pub dimensions: u32,
    /// Embedding-space identity.
    pub embedding_space: String,
}

/// Stable library and model identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticLibraryIdentity {
    /// Stable library UUID.
    pub library_id: String,
    /// Exact model identity.
    pub model: SemanticLibraryModelIdentity,
}

/// Safe resource-policy projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticResourceProfile {
    /// Named preset.
    pub kind: core::ResourceProfileKind,
    /// Enforced hard budgets.
    pub budgets: core::ResourceBudgets,
}

/// Complete safe status/policy projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticLibraryStatus {
    /// Whether a library is configured.
    pub available: bool,
    /// Optimistic mutation revision.
    pub revision: u64,
    /// Ingestion pause state.
    pub paused: bool,
    /// Stable library/model identity, when configured.
    pub library: Option<SemanticLibraryIdentity>,
    /// Current optional Gemma media consent; text is always permitted.
    pub gemma_media: Option<core::GemmaMediaSelection>,
    /// Resource policy, when configured.
    pub resource_profile: Option<SemanticResourceProfile>,
    /// Reconciliation cadence.
    pub reconciliation_interval_seconds: Option<u64>,
    /// Every globally enrolled root.
    pub roots: Vec<SemanticRootStatus>,
    /// Explicit privacy disclosure.
    pub normalized_excerpts_retained_locally: bool,
}

impl SemanticLibraryStatus {
    fn unavailable() -> Self {
        Self {
            available: false,
            revision: 0,
            paused: false,
            library: None,
            gemma_media: None,
            resource_profile: None,
            reconciliation_interval_seconds: None,
            roots: Vec::new(),
            normalized_excerpts_retained_locally: true,
        }
    }
}

/// Authoritative exclusion plan awaiting explicit confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticExclusionPlan {
    /// Opaque confirmation identity; deletion counts are never accepted back.
    pub confirmation_id: String,
    /// Policy revision the plan was calculated from.
    pub policy_revision: u64,
    /// Stable root whose consent will be narrowed.
    pub root_id: String,
    /// Provider-neutral excluded location.
    pub location: Location,
    /// Every mandatory category and its authoritative count.
    pub categories: Vec<SemanticDeletionCategoryStatus>,
}

/// Explicit roots and immutable identity required by a managed library.
#[derive(Debug, Clone)]
pub struct SemanticLibraryConfiguration {
    configuration_directory: PathBuf,
    semantic_data_root: PathBuf,
    library: core::DeviceLibraryIdentity,
    resource_profile: core::ResourceProfile,
}

impl SemanticLibraryConfiguration {
    /// Creates a managed configuration from explicit host-owned roots.
    #[must_use]
    pub fn new(
        configuration_directory: impl Into<PathBuf>,
        semantic_data_root: impl Into<PathBuf>,
        library: core::DeviceLibraryIdentity,
        resource_profile: core::ResourceProfile,
    ) -> Self {
        Self {
            configuration_directory: configuration_directory.into(),
            semantic_data_root: semantic_data_root.into(),
            library,
            resource_profile,
        }
    }

    /// Creates a balanced configuration without exposing core policy types to
    /// a host assembly crate.
    ///
    /// # Errors
    ///
    /// Rejects an incomplete or zero-dimensional model identity.
    pub fn balanced(
        configuration_directory: impl Into<PathBuf>,
        semantic_data_root: impl Into<PathBuf>,
        library_id: Uuid,
        model_id: impl Into<String>,
        model_revision: impl Into<String>,
        model_dimensions: u32,
        embedding_space: impl Into<String>,
    ) -> Result<Self, SemanticLibraryError> {
        let model =
            core::ModelIdentity::new(model_id, model_revision, model_dimensions, embedding_space)
                .map_err(map_policy_error)?;
        Ok(Self::new(
            configuration_directory,
            semantic_data_root,
            core::DeviceLibraryIdentity::new(core::LibraryId::from_uuid(library_id), model),
            core::ResourceProfile {
                kind: core::ResourceProfileKind::Balanced,
                budgets: core::ResourceBudgets::default(),
            },
        ))
    }

    /// Creates a fresh Gemma library with fixed dimensions and media consent.
    ///
    /// # Errors
    ///
    /// Rejects unsupported embedding dimensions.
    pub fn embeddinggemma_2(
        configuration_directory: impl Into<PathBuf>,
        semantic_data_root: impl Into<PathBuf>,
        library_id: Uuid,
        dimensions: u32,
        media: core::GemmaMediaSelection,
    ) -> Result<Self, SemanticLibraryError> {
        let model =
            core::ModelIdentity::embeddinggemma_2(dimensions, media).map_err(map_policy_error)?;
        Ok(Self::new(
            configuration_directory,
            semantic_data_root,
            core::DeviceLibraryIdentity::new(core::LibraryId::from_uuid(library_id), model),
            core::ResourceProfile {
                kind: core::ResourceProfileKind::Balanced,
                budgets: core::ResourceBudgets::default(),
            },
        ))
    }
}

/// Server tenant/user identity fixed by trusted host state, never by request
/// headers or request bodies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticServerIdentity {
    tenant_id: core::TenantId,
    user_id: core::UserId,
}

impl SemanticServerIdentity {
    /// Creates validated opaque server identifiers.
    ///
    /// # Errors
    ///
    /// Rejects empty or structurally unsafe values.
    pub fn new(
        tenant_id: impl Into<String>,
        user_id: impl Into<String>,
    ) -> Result<Self, SemanticLibraryError> {
        Ok(Self {
            tenant_id: core::TenantId::new(tenant_id.into())
                .map_err(|_| SemanticLibraryError::InvalidRequest)?,
            user_id: core::UserId::new(user_id.into())
                .map_err(|_| SemanticLibraryError::InvalidRequest)?,
        })
    }
}

/// Caller authority for exactly one semantic-library call.
///
/// The authority travels with the call instead of being baked into the service
/// instance, so one process — and one router over one service — can serve an
/// administrator and a denied principal without the service itself deciding
/// who the caller is. Hosts construct this from trusted state: a desktop
/// process is its own user, and a server derives its principal from
/// authenticated session state, never from request JSON or headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticAccessContext {
    /// The local desktop/host user drives a device-local library.
    Host,
    /// An authenticated server principal.
    Server(SemanticServerIdentity),
    /// No authenticated principal; every operation is denied.
    Anonymous,
}

impl SemanticAccessContext {
    /// Creates a server access context from trusted, already-authenticated
    /// tenant and user identifiers.
    ///
    /// # Errors
    ///
    /// Rejects empty or structurally unsafe values.
    pub fn server(
        tenant_id: impl Into<String>,
        user_id: impl Into<String>,
    ) -> Result<Self, SemanticLibraryError> {
        Ok(Self::Server(SemanticServerIdentity::new(
            tenant_id, user_id,
        )?))
    }

    /// The tenant this caller is authorized for, or why there is none.
    pub fn tenant_id(&self) -> Result<String, SemanticLibraryError> {
        match self {
            Self::Host => Ok(DEVICE_LOCAL_TENANT_ID.to_owned()),
            Self::Server(identity) => Ok(identity.tenant_id.to_string()),
            Self::Anonymous => Err(SemanticLibraryError::InvalidRequest),
        }
    }
}

/// Visible failure of one destructive cleanup category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticCleanupFailure {
    message: String,
}

impl SemanticCleanupFailure {
    /// Creates a sanitized category failure.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Returns the sanitized message persisted with the plan.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Opaque tenant identity of the single device-local desktop library.
///
/// The desktop host has no tenant administration: one device, one library, one
/// tenant. Naming it explicitly keeps the worker protocol's tenant field
/// meaningful without letting a caller choose the value.
const DEVICE_LOCAL_TENANT_ID: &str = "device-local";

/// Number of planned items one external cleanup request may cover.
///
/// Progress is checkpointed durably after every batch, so an interrupted run
/// resumes at most this many items back — and always with the same idempotency
/// key, because the key is derived from the durable checkpoint.
const CLEANUP_BATCH_ITEMS: u64 = 64;

/// One resumable unit of external deletion work.
///
/// The identity is deliberately opaque and derived only from durable state:
/// the plan, the category, and the durably checkpointed item offset the batch
/// starts at. A retry after a crash or a failure therefore recomputes exactly
/// the same [`Self::idempotency_key`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticCleanupRequest {
    plan_id: String,
    category: SemanticDeletionCategory,
    first_item: u64,
    item_count: u64,
    idempotency_key: String,
}

impl SemanticCleanupRequest {
    fn new(
        plan_id: &str,
        category: SemanticDeletionCategory,
        first_item: u64,
        item_count: u64,
    ) -> Self {
        Self {
            plan_id: plan_id.to_owned(),
            category,
            first_item,
            item_count,
            idempotency_key: format!("{plan_id}:{}:{first_item}", category_key(category)),
        }
    }

    /// Returns the durable cleanup plan identity.
    #[must_use]
    pub fn plan_id(&self) -> &str {
        &self.plan_id
    }

    /// Returns the mandatory category being deleted.
    #[must_use]
    pub const fn category(&self) -> SemanticDeletionCategory {
        self.category
    }

    /// Returns the durably checkpointed item offset this batch starts at.
    #[must_use]
    pub const fn first_item(&self) -> u64 {
        self.first_item
    }

    /// Returns how many planned items the batch covers; zero when the category
    /// had nothing to delete.
    #[must_use]
    pub const fn item_count(&self) -> u64 {
        self.item_count
    }

    /// Returns the stable opaque key identifying this exact batch.
    #[must_use]
    pub fn idempotency_key(&self) -> &str {
        &self.idempotency_key
    }
}

/// Boundary that performs the out-of-catalog part of one deletion category.
///
/// The catalog mutation itself is always performed by the core engine under
/// the durable plan, and is inherently idempotent: it removes set members and
/// re-removing an absent member is a no-op. This trait exists because later
/// tasks delete real artifacts — extracted text, vectors, summaries — from the
/// semantic data root, and those deletions can fail independently per
/// category. Failure must be durable and resumable, never a silent discard of
/// the whole plan.
///
/// # Contract
///
/// The engine guarantees exactly-once *effect*, not exactly-once *invocation*:
/// a batch is checkpointed only after its external deletion returned, so a
/// crash between the deletion and the checkpoint — or a retry of a failed
/// plan — invokes [`Self::execute`] again with the identical
/// [`SemanticCleanupRequest::idempotency_key`]. Implementations must therefore
/// treat a repeated key as already done and succeed, never double-delete,
/// double-bill, or fail.
pub trait SemanticCleanupExecutor: Send + Sync {
    /// Performs the external deletion for one idempotent batch.
    ///
    /// # Errors
    ///
    /// Returns a sanitized failure that is persisted against the plan.
    fn execute(&self, request: &SemanticCleanupRequest) -> Result<(), SemanticCleanupFailure>;
}

/// Default executor: the authoritative catalog mutation *is* the deletion.
///
/// Version one keeps every derived artifact inside the catalog document, so
/// there is nothing else to remove, and repeating a batch is trivially safe.
/// The category-by-category durable protocol around it is real and already
/// exercised, which is what makes replacing this executor in task 0180/0181 a
/// drop-in change.
pub struct CatalogSemanticCleanupExecutor;

impl SemanticCleanupExecutor for CatalogSemanticCleanupExecutor {
    fn execute(&self, _request: &SemanticCleanupRequest) -> Result<(), SemanticCleanupFailure> {
        Ok(())
    }
}

/// Told, after an exclusion became durable, which folder was excluded.
///
/// Derived stores outside the library catalogue that are keyed by location (the photo
/// annotation index and its vectors, task 0425) clean up here. The call comes after consent is
/// durably revoked and must not fail the exclusion: an observer keeps its own durable,
/// resumable queue (and reconciles against consent when it starts), so a crash between the
/// commit and this call loses nothing.
pub trait SemanticExclusionObserver: Send + Sync {
    /// `location` was excluded; its descendants with it.
    fn excluded(&self, location: &Location);
}

/// Observer consulted before every durable commit step.
///
/// The default implementation permits every step. A host — or a durability
/// test — can refuse a specific step to reproduce a crash or a filesystem
/// failure at exactly that point without a second, fake persistence path.
pub trait SemanticCommitObserver: Send + Sync {
    /// Returns whether the step may run.
    ///
    /// # Errors
    ///
    /// Returning an error abandons the transaction exactly as an interrupted
    /// process would, leaving the journal for deterministic recovery.
    fn before_step(&self, step: core::CommitStep) -> Result<(), SemanticCleanupFailure>;
}

/// Observer that permits every commit step.
pub struct PermissiveSemanticCommitObserver;

impl SemanticCommitObserver for PermissiveSemanticCommitObserver {
    fn before_step(&self, _step: core::CommitStep) -> Result<(), SemanticCleanupFailure> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LibraryData {
    policy: core::SemanticLibraryPolicy,
    catalog: core::SemanticCatalog,
    state: core::SemanticLibraryState,
}

#[derive(Debug, Clone)]
struct PendingEnrolment {
    revision: u64,
    context: SemanticFolderContext,
    root: core::EnrolledRoot,
    estimate: SemanticEnrolmentEstimate,
}

#[derive(Debug, Clone)]
struct PendingExclusion {
    revision: u64,
    context: SemanticFolderContext,
    root_id: core::RootId,
    exclusion_id: core::ExclusionId,
}

/// In-memory projection of durable state.
///
/// Every field here is a cache of something authoritative on disk, so the
/// whole struct can be discarded whenever durable state might disagree.
#[derive(Debug)]
pub(crate) struct LibraryCache {
    data: Option<LibraryData>,
    /// Durable policy revision observed when `data` was loaded, or `None` when
    /// no policy had been written yet.
    durable_revision: Option<u64>,
    next_id: u128,
    enrolment_confirmations: BTreeMap<String, PendingEnrolment>,
    exclusion_confirmations: BTreeMap<String, PendingExclusion>,
    /// Workspaces whose deletion already succeeded in the authoritative
    /// workspace repository but whose semantic reference cleanup has not
    /// committed yet.
    ///
    /// This is an obligation, not a cache, so [`Self::invalidate`] keeps it.
    pending_workspace_detachments: HashSet<WorkspaceId>,
}

impl LibraryCache {
    /// Drops every cached projection and every outstanding confirmation.
    ///
    /// Called whenever persistence failed or an external writer moved the
    /// durable revision. Keeping a confirmation across either would let a
    /// snapshot taken before the change resurrect consent the durable state no
    /// longer grants.
    fn invalidate(&mut self) {
        self.data = None;
        self.durable_revision = None;
        self.enrolment_confirmations.clear();
        self.exclusion_confirmations.clear();
    }

    fn clear_confirmations(&mut self) {
        self.enrolment_confirmations.clear();
        self.exclusion_confirmations.clear();
    }
}

/// Server access-control list provisioned with the library.
///
/// This is the policy, not the caller: the caller arrives per call as a
/// [`SemanticAccessContext`].
struct ServerAccess {
    policy: core::ServerPolicy,
    library_id: core::LibraryId,
}

pub(crate) struct ManagedSemanticLibrary {
    authority: SemanticLibraryAuthority,
    read_only: bool,
    /// Joined from another host process that owns and maintains the library,
    /// so this process must not run even internal reconciliation commits.
    attached: bool,
    deterministic: bool,
    coordinator: Option<core::SemanticLibraryCoordinator>,
    initial_policy: core::SemanticLibraryPolicy,
    estimator: Arc<dyn SemanticEnrolmentEstimator>,
    cleanup: Arc<dyn SemanticCleanupExecutor>,
    exclusion_observers: Mutex<Vec<Arc<dyn SemanticExclusionObserver>>>,
    commit_observer: Arc<dyn SemanticCommitObserver>,
    server_access: Option<ServerAccess>,
    cache: Mutex<LibraryCache>,
}

enum SemanticLibraryBackend {
    Unavailable { authority: SemanticLibraryAuthority },
    Managed(Arc<ManagedSemanticLibrary>),
}

/// Deep application capability owning semantic consent and catalog mutations.
pub struct SemanticLibraryService {
    backend: SemanticLibraryBackend,
}

/// One host-enumerated entry offered to the semantic feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticFeedCandidate {
    /// Enrolled root the entry was found beneath.
    pub root_id: core::RootId,
    /// Provider-neutral metadata gathered through VFS capabilities.
    pub candidate: core::EligibilityCandidate,
}

/// Complete host-side input for one catalog occurrence.
pub struct SemanticIndexingObservation {
    /// The catalog entry the observation is about.
    pub entry_id: fm_domain::EntryId,
    /// Where the source currently lives.
    pub location: Location,
    /// Fingerprint of the source content, independent of its name and path.
    pub content_fingerprint: core::ContentFingerprint,
    /// The enrolled root that covers the source.
    pub root_id: core::RootId,
    /// Workspaces the source is visible in.
    pub workspace_ids: Vec<WorkspaceId>,
    /// Size of the source in bytes.
    pub source_bytes: u64,
    /// The source is consumed in bounded windows, so the per-document source
    /// ceiling (a memory bound) does not apply to it.
    pub streamed_source: bool,
}

/// Provider-neutral feed plan produced from durable consent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticWorkerFeedPlan {
    /// Whether ingestion is paused; queries still use existing generations.
    pub paused: bool,
    /// Immutable library image consent for PDF visual ingestion; false for E5.
    pub pdf_images_consented: bool,
    /// Path-free decisions the host may send to the isolated worker.
    pub decisions: Vec<core::WorkerFeedDecision>,
    /// Candidate locations the curated policy admitted, retained by the host.
    pub eligible_locations: Vec<Location>,
    /// Visible skip reasons and their counts.
    pub skipped_reason_counts: Vec<SemanticEligibilityReasonCount>,
}

/// Host-only location resolved from an opaque worker evidence source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSemanticOccurrence {
    /// The entry the occurrence belongs to.
    pub entry_id: fm_domain::EntryId,
    /// Where the occurrence currently lives.
    pub location: Location,
    /// The enrolled root that covers it.
    pub root_id: core::RootId,
    /// Whether the file can currently be read.
    pub available: bool,
}

/// Opaque worker identity resolved from an exact authorized host occurrence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSummaryDocument {
    /// Tenant that owns the document.
    pub tenant_id: String,
    /// Library that holds the document.
    pub library_id: String,
    /// Stable identity of the document.
    pub document_id: String,
}

/// Host-side inputs for resolving one visible Ask scope.
#[derive(Debug, Clone)]
pub enum RagScopeSelection {
    /// Every occurrence authorized through the workspace.
    EntireLibrary,
    /// Exact entry/location pairs.
    SelectedFiles(Vec<(fm_domain::EntryId, Location)>),
    /// One folder and all descendants.
    CurrentFolder(Location),
    /// Opaque occurrence identities from a host-owned semantic result set.
    SemanticResults(Vec<String>),
    /// One or more enrolled roots.
    EnrolledRoots(Vec<core::RootId>),
}

/// Worker request and host-only display data derived from current authorization.
pub struct ResolvedRagScope {
    /// The retrieval request limited to the authorized sources.
    pub retrieval: RagRetrievalRequest,
    /// Display titles by source id.
    pub titles: HashMap<String, String>,
    /// Documents in scope that are eligible for the library.
    pub eligible: u64,
    /// Eligible documents that cannot currently be read.
    pub unavailable: u64,
}

/// Exact authorized occurrences of one visible scope, shared by Ask and
/// Structured Knowledge Search.
pub(crate) struct ResolvedScopeSources {
    pub(crate) tenant_id: String,
    pub(crate) additional_tenant_ids: BTreeSet<String>,
    pub(crate) library_id: String,
    pub(crate) allowed_source_ids: BTreeSet<String>,
    pub(crate) sources_by_root: BTreeMap<String, BTreeSet<String>>,
    pub(crate) unavailable_source_ids: BTreeSet<String>,
    pub(crate) fingerprints: HashMap<String, String>,
    pub(crate) titles: HashMap<String, String>,
    pub(crate) eligible: u64,
    pub(crate) unavailable: u64,
}

/// Worker filters and host-only display data for one knowledge search.
///
/// This is a snapshot of *current* authorization: it is re-resolved before
/// evidence is projected so that consent revoked during retrieval cannot leak
/// into a result.
pub struct ResolvedKnowledgeScope {
    /// Tenant and library filters for the query.
    pub filters: QueryFilters,
    /// Additional desktop workspace tenants included by a host-wide library search.
    pub additional_tenant_ids: BTreeSet<String>,
    /// Whether [`Self::filters`] alone describe exactly the authorized scope.
    pub filters_are_exact: bool,
    /// The only sources the query may read; empty never widens to the whole library.
    pub allowed_source_ids: BTreeSet<String>,
    /// Authorized sources grouped by the enrolled root that authorizes them.
    pub sources_by_root: BTreeMap<String, BTreeSet<String>>,
    /// Authorized sources that cannot currently be opened.
    pub unavailable_source_ids: BTreeSet<String>,
    /// Current host content fingerprints keyed by opaque source identity.
    pub fingerprints: HashMap<String, String>,
    /// Display titles by source id.
    pub titles: HashMap<String, String>,
    /// Documents in scope that are eligible for the library.
    pub eligible: u64,
    /// Current optional media permissions for evidence projection.
    pub media: Option<core::GemmaMediaSelection>,
}

fn semantic_worker_tenant(
    access: &SemanticAccessContext,
    workspace_id: WorkspaceId,
) -> Result<String, SemanticLibraryError> {
    match access {
        SemanticAccessContext::Host => Ok(workspace_id.to_string()),
        SemanticAccessContext::Server(identity) => Ok(identity.tenant_id.to_string()),
        SemanticAccessContext::Anonymous => Err(SemanticLibraryError::InvalidRequest),
    }
}

fn location_is_within_uri(candidate: &str, folder: &str) -> bool {
    let folder = folder.trim_end_matches('/');
    candidate == folder
        || candidate
            .strip_prefix(folder)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

fn map_store_error(_error: core::StoreError) -> SemanticLibraryError {
    SemanticLibraryError::Persistence
}

/// Which worker feed decisions a plan computes.
///
/// A scan asks about one file at a time, so computing a decision for every
/// occurrence in the catalog on each call made a scan quadratic.
#[derive(Debug, Clone, Copy)]
pub(crate) enum FeedDecisionScope {
    /// Eligibility only; no worker decisions.
    None,
    /// The decision of one occurrence.
    Occurrence(core::OccurrenceId),
    /// Every occurrence's decision.
    All,
}

fn map_policy_error(error: core::PolicyError) -> SemanticLibraryError {
    match error {
        core::PolicyError::UnsafeEligibilityOverride => {
            SemanticLibraryError::UnsafeEligibilityOverride
        }
        core::PolicyError::UnknownRoot(_) | core::PolicyError::UnknownExclusion(_) => {
            SemanticLibraryError::NotFound
        }
        core::PolicyError::ExclusionCleanupPending => SemanticLibraryError::Cleanup,
        _ => SemanticLibraryError::InvalidRequest,
    }
}

fn map_deletion_error(_error: core::DeletionError) -> SemanticLibraryError {
    SemanticLibraryError::Cleanup
}

/// Semantic-library capability failure.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SemanticLibraryError {
    /// No library implementation is configured.
    #[error("semantic library is unavailable")]
    Unavailable,
    /// The active host authority does not permit this operation.
    #[error("semantic library operation is not permitted by this host")]
    AuthorityDenied {
        /// Active authority.
        authority: SemanticLibraryAuthority,
        /// Rejected operation.
        operation: SemanticLibraryOperation,
    },
    /// Authenticated tenant/library/user context is not authorized.
    #[error("semantic library access denied")]
    AccessDenied,
    /// Durable state belongs to a different library or embedding model than
    /// the one this host is configured for.
    #[error(
        "the semantic library does not match the active model; retry the model migration, or restore the component setup that created copied library storage"
    )]
    IncompatibleLibraryIdentity,
    /// Request data is malformed or violates policy.
    #[error("semantic library request is invalid")]
    InvalidRequest,
    /// The caller did not explicitly confirm removing a currently enabled modality.
    #[error("removing Gemma media consent requires confirmation")]
    RemovalRequiresConfirmation,
    /// The supplied workspace is not attached to the active root.
    #[error("an active workspace/root is required")]
    WorkspaceRequired,
    /// The requested folder is not enrolled.
    #[error("the folder is not included in the semantic library")]
    NotEnrolled,
    /// The requested folder is already explicitly excluded.
    #[error("the folder is already excluded from the semantic library")]
    AlreadyExcluded,
    /// A fixed eligibility reason cannot safely be overridden.
    #[error("this eligibility reason cannot be overridden")]
    UnsafeEligibilityOverride,
    /// Optimistic policy revision is stale.
    #[error("semantic library policy changed; refresh and try again")]
    StaleRevision {
        /// Revision submitted by the client.
        expected: u64,
        /// Current authoritative revision.
        actual: u64,
    },
    /// Opaque confirmation is missing, consumed, stale, or for another folder.
    #[error("semantic library confirmation is stale or invalid")]
    StaleConfirmation,
    /// A root, exclusion, or cleanup plan does not exist.
    #[error("semantic library item was not found")]
    NotFound,
    /// Durable policy/catalog/state synchronization failed.
    #[error("semantic library state could not be persisted")]
    Persistence,
    /// Destructive cleanup could not be completed.
    #[error("semantic library cleanup failed")]
    Cleanup,
    /// In-process state lock is unavailable.
    #[error("semantic library state is unavailable")]
    StateUnavailable,
    /// Optimistic revision cannot advance further.
    #[error("semantic library revision overflowed")]
    RevisionOverflow,
}

/// Parses a transport root identity.
pub fn parse_semantic_root_id(value: &str) -> Result<core::RootId, SemanticLibraryError> {
    core::RootId::from_str(value).map_err(|_| SemanticLibraryError::InvalidRequest)
}

/// Parses a transport cleanup-plan identity.
pub fn parse_semantic_deletion_plan_id(
    value: &str,
) -> Result<core::DeletionPlanId, SemanticLibraryError> {
    core::DeletionPlanId::from_str(value).map_err(|_| SemanticLibraryError::InvalidRequest)
}

pub use composition::{
    DesktopCompositionKey, GemmaLibrarySetup, SemanticLibraryComposition,
    attached_desktop_runtime_directory,
};
pub(crate) use managed::build_managed;
pub(crate) use projections::{
    apply_exclusion, category_key, cleanup_categories, is_safely_overridable,
    map_deletion_category, next_confirmation, next_exclusion_id, next_root_id, project_estimate,
    project_folder_status, project_status, reason_counts, root_unavailability_message,
};
