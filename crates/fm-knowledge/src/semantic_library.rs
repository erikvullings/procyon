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
struct LibraryData {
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
struct LibraryCache {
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

struct ManagedSemanticLibrary {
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

    /// Creates an authoritative destructive exclusion inventory.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, consent-state, stale-revision,
    /// lock, or persistence failure.
    pub fn plan_exclusion(
        &self,
        access: &SemanticAccessContext,
        context: SemanticFolderContext,
        expected_revision: u64,
    ) -> Result<SemanticExclusionPlan, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::PlanExclusion)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.checked_data(expected_revision)?;
        let root_id = match data
            .policy
            .consent_state(&context.location)
            .map_err(map_policy_error)?
        {
            core::ConsentState::IncludedHere { root_id }
            | core::ConsentState::InheritedFromParent { root_id } => root_id,
            core::ConsentState::Excluded { .. } => {
                return Err(SemanticLibraryError::AlreadyExcluded);
            }
            core::ConsentState::NotIncluded => return Err(SemanticLibraryError::NotEnrolled),
        };
        let mut candidate = data.clone();
        let deterministic = managed.deterministic;
        let exclusion_id = next_exclusion_id(&mut locked.cache, deterministic);
        apply_exclusion(&mut candidate, root_id, exclusion_id, &context.location)?;
        let plan_id = candidate
            .catalog
            .begin_exclusion_cleanup(&mut candidate.policy, root_id, exclusion_id)
            .map_err(map_deletion_error)?;
        let categories = cleanup_categories(
            candidate
                .catalog
                .deletion_plan(plan_id)
                .ok_or(SemanticLibraryError::NotFound)?,
        );
        let confirmation_id = next_confirmation(&mut locked.cache, deterministic, "exclude");
        locked.cache.exclusion_confirmations.insert(
            confirmation_id.clone(),
            PendingExclusion {
                revision: expected_revision,
                context: context.clone(),
                root_id,
                exclusion_id,
            },
        );
        Ok(SemanticExclusionPlan {
            confirmation_id,
            policy_revision: expected_revision,
            root_id: root_id.to_string(),
            location: context.location,
            categories,
        })
    }

    /// Confirms an exclusion, durably revoking consent and persisting its
    /// authoritative plan before any deletion runs, then advances the plan
    /// category by category.
    ///
    /// Consent revocation and the plan commit together, so a failure while
    /// deleting leaves the scope revoked and the remaining work resumable
    /// instead of discarding either.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, stale-confirmation,
    /// lock, or persistence failure. A cleanup category failure is *not* an
    /// error: it is reported as a resumable failed plan.
    pub fn confirm_exclusion(
        &self,
        access: &SemanticAccessContext,
        confirmation_id: &str,
        expected_revision: u64,
        context: &SemanticFolderContext,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::ConfirmExclusion)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.checked_data(expected_revision)?.clone();
        let pending = locked
            .cache
            .exclusion_confirmations
            .get(confirmation_id)
            .cloned()
            .ok_or(SemanticLibraryError::StaleConfirmation)?;
        if pending.revision != expected_revision || pending.context != *context {
            return Err(SemanticLibraryError::StaleConfirmation);
        }
        apply_exclusion(
            &mut next,
            pending.root_id,
            pending.exclusion_id,
            &context.location,
        )?;
        let plan_id = next
            .catalog
            .begin_exclusion_cleanup(&mut next.policy, pending.root_id, pending.exclusion_id)
            .map_err(map_deletion_error)?;
        locked.commit(next, core::LibraryOperation::ScopeRevocation)?;
        let observers: Vec<_> = locked
            .managed
            .exclusion_observers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        for observer in observers {
            observer.excluded(&context.location);
        }
        locked.advance_cleanup(plan_id)?;
        locked.status()
    }

    /// Resumes an incomplete or failed cleanup using its durable plan.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, not-found, lock,
    /// or persistence failure.
    pub fn resume_cleanup(
        &self,
        access: &SemanticAccessContext,
        plan_id: core::DeletionPlanId,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::ResumeCleanup)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.checked_data(expected_revision)?;
        let status = data
            .catalog
            .deletion_plan(plan_id)
            .ok_or(SemanticLibraryError::NotFound)?
            .status();
        if status == core::DeletionPlanStatus::Failed {
            let mut next = data.clone();
            next.catalog
                .resume_deletion(plan_id)
                .map_err(map_deletion_error)?;
            locked.commit(next, core::LibraryOperation::ExclusionCleanup)?;
        }
        locked.advance_cleanup(plan_id)?;
        locked.status()
    }

    /// Pauses ingestion without changing consent or indexed generations.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, lock, or
    /// persistence failure.
    pub fn pause(
        &self,
        access: &SemanticAccessContext,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.set_paused(access, expected_revision, true)
    }

    /// Resumes explicitly paused ingestion.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, stale-revision, lock, or
    /// persistence failure.
    pub fn resume(
        &self,
        access: &SemanticAccessContext,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.set_paused(access, expected_revision, false)
    }

    fn set_paused(
        &self,
        access: &SemanticAccessContext,
        expected_revision: u64,
        paused: bool,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(
            access,
            if paused {
                SemanticLibraryOperation::Pause
            } else {
                SemanticLibraryOperation::Resume
            },
        )?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.checked_data(expected_revision)?.clone();
        if paused {
            next.state.pause();
        } else {
            next.state.resume();
        }
        locked.commit(next, core::LibraryOperation::RuntimeState)?;
        locked.status()
    }

    /// Replaces fixed reason-based per-root eligibility overrides.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, unsafe-override, workspace,
    /// not-found, stale-revision, lock, or persistence failure.
    pub fn update_eligibility_overrides(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        workspace_id: WorkspaceId,
        expected_revision: u64,
        overrides: BTreeMap<core::EligibilityReason, core::EligibilityOverride>,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(
            access,
            SemanticLibraryOperation::UpdateEligibilityOverrides,
        )?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        if overrides.iter().any(|(reason, action)| {
            *action == core::EligibilityOverride::Include && !is_safely_overridable(*reason)
        }) {
            return Err(SemanticLibraryError::UnsafeEligibilityOverride);
        }
        let mut locked = managed.lock()?;
        let mut next = locked.checked_data(expected_revision)?.clone();
        let root = next
            .policy
            .root_mut(root_id)
            .ok_or(SemanticLibraryError::NotFound)?;
        if !root.applies_to(workspace_id) {
            return Err(SemanticLibraryError::WorkspaceRequired);
        }
        root.set_eligibility_overrides(overrides);
        locked.commit(next, core::LibraryOperation::Enrolment)?;
        locked.status()
    }

    /// Replaces the workspaces a root is available in; an empty set means every workspace.
    ///
    /// Scopes of workspaces that lose the root are dropped immediately, so their
    /// queries stop seeing it before any cleanup runs.
    ///
    /// # Errors
    ///
    /// Returns an authority, authorization, not-found, stale-revision, lock, or
    /// persistence failure.
    pub fn update_root_workspaces(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        workspaces: Vec<WorkspaceId>,
        expected_revision: u64,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::UpdateRootWorkspaces)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.checked_data(expected_revision)?.clone();
        let root = next
            .policy
            .root_mut(root_id)
            .ok_or(SemanticLibraryError::NotFound)?;
        let previous: Vec<WorkspaceId> = root.workspace_references().to_vec();
        root.set_workspace_references(workspaces);
        let was_all = previous.is_empty();
        let now: Vec<WorkspaceId> = root.workspace_references().to_vec();
        if !was_all {
            for removed in previous
                .iter()
                .filter(|id| !now.is_empty() && !now.contains(id))
            {
                next.catalog.remove_root_workspace_scopes(root_id, *removed);
            }
        }
        locked.commit(next, core::LibraryOperation::Enrolment)?;
        locked.status()
    }

    /// Updates optional Gemma media consent at an optimistic policy revision.
    ///
    /// Removals require explicit confirmation. The durable policy is committed
    /// before returning, so every subsequent feed uses the new permissions.
    pub fn update_gemma_media(
        &self,
        access: &SemanticAccessContext,
        media: core::GemmaMediaSelection,
        expected_revision: u64,
        confirm_removal: bool,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        self.ensure_operation_allowed(access, SemanticLibraryOperation::UpdateGemmaMedia)?;
        let managed = self.managed_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.checked_data(expected_revision)?.clone();
        if next.policy.library().model().gemma_media().is_none() {
            return Err(SemanticLibraryError::InvalidRequest);
        }
        if !next
            .policy
            .set_gemma_media(media, confirm_removal)
            .map_err(|error| match error {
                core::PolicyError::MediaRemovalRequiresConfirmation => {
                    SemanticLibraryError::RemovalRequiresConfirmation
                }
                _ => SemanticLibraryError::InvalidRequest,
            })?
        {
            return locked.status();
        }
        locked.commit(next, core::LibraryOperation::Enrolment)?;
        locked.status()
    }

    /// Detaches an *already deleted* workspace while retaining global root
    /// consent and deduplicated content.
    ///
    /// This must only be called after the authoritative workspace repository
    /// has actually deleted the workspace. It is deliberately idempotent and
    /// self-healing: a failure queues the detachment and the next locked
    /// operation retries it, because the two stores cannot commit atomically
    /// and pretending otherwise would either revoke references for a workspace
    /// that survived or leave the obligation forgotten.
    ///
    /// If the process ends before a queued retry lands, the surviving scope is
    /// inert rather than dangerous: it names a workspace the repository no
    /// longer has, and every semantic call resolves its workspace before doing
    /// anything, so the scope can never be queried, fed, or previewed. It also
    /// holds no content of its own — occurrences are deduplicated and shared —
    /// so nothing extra is retained by it.
    ///
    /// Only a host-managed device-local library is mutated. A read-only
    /// administrator-provisioned server library is skipped entirely — no lock
    /// is taken and no path beneath its roots is touched — because workspace
    /// deletion is a desktop concern and a server user must never reach
    /// administrator-owned semantic storage through it.
    ///
    /// # Errors
    ///
    /// Returns a lock or persistence failure from the desktop mutation. The
    /// detachment stays queued for retry in that case.
    pub fn detach_workspace(&self, workspace_id: WorkspaceId) -> Result<(), SemanticLibraryError> {
        let Some(managed) = self.resolved_backend() else {
            return Ok(());
        };
        if managed.read_only || managed.server_access.is_some() {
            return Ok(());
        }
        managed.authorize(&SemanticAccessContext::Host)?;
        let mut locked = match managed.lock() {
            Ok(locked) => locked,
            Err(error) => {
                managed.queue_workspace_detachment(workspace_id);
                return Err(error);
            }
        };
        locked
            .cache
            .pending_workspace_detachments
            .insert(workspace_id);
        locked.load_data()?;
        // Draining the queue — including this workspace — under the lock means
        // success here is durable, and failure leaves the obligation queued for
        // the next locked operation instead of dropping it.
        locked.drain_pending_workspace_detachments()
    }

    /// Returns workspaces whose semantic detachment is still owed after a
    /// failed commit.
    #[must_use]
    pub fn pending_workspace_detachments(&self) -> HashSet<WorkspaceId> {
        self.resolved_backend()
            .map_or_else(HashSet::new, |managed| {
                managed
                    .cache
                    .lock()
                    .map(|cache| cache.pending_workspace_detachments.clone())
                    .unwrap_or_default()
            })
    }

    /// Records that an enrolled provider root is temporarily unreachable.
    ///
    /// This is an internal reconciliation input, not a user mutation. Consent
    /// and all indexed evidence remain intact.
    ///
    /// # Errors
    ///
    /// Returns a not-found, lock, or persistence failure.
    pub fn mark_root_unavailable(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        reason: core::RootUnavailabilityReason,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let managed = self.maintainable_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.data()?.clone();
        if next.policy.root(root_id).is_none() {
            return Err(SemanticLibraryError::NotFound);
        }
        if matches!(
            next.catalog.root_availability(root_id),
            core::RootAvailability::TemporarilyUnavailable { .. }
        ) {
            return locked.status();
        }
        next.catalog
            .mark_root_unavailable(root_id, root_unavailability_message(reason));
        locked.commit(next, core::LibraryOperation::Reconciliation)?;
        locked.status()
    }

    /// Returns the enrolled root whose consent covers a provider location.
    ///
    /// Watchers and reconciliation schedulers use this to translate an
    /// observed provider event into the stable root identity the library
    /// speaks, without giving them the policy document.
    ///
    /// # Errors
    ///
    /// Returns a lock or persistence failure.
    pub fn root_for_location(
        &self,
        access: &SemanticAccessContext,
        location: &Location,
    ) -> Result<Option<core::RootId>, SemanticLibraryError> {
        let Some(managed) = self.resolved_backend() else {
            return Ok(None);
        };
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let data = locked.data()?;
        Ok(match data.policy.consent_state(location) {
            Ok(
                core::ConsentState::IncludedHere { root_id }
                | core::ConsentState::InheritedFromParent { root_id }
                | core::ConsentState::Excluded { root_id, .. },
            ) => Some(root_id),
            _ => None,
        })
    }

    /// Returns the enrolled root whose own location is exactly this one.
    ///
    /// Unlike [`Self::root_for_location`] this never resolves a descendant, so
    /// a caller can distinguish "this enrolled source itself is unreachable"
    /// from "one folder inside it could not be read".
    ///
    /// # Errors
    ///
    /// Returns an authorization, lock, or persistence failure.
    pub fn enrolled_root_at(
        &self,
        access: &SemanticAccessContext,
        location: &Location,
    ) -> Result<Option<core::RootId>, SemanticLibraryError> {
        let Some(managed) = self.resolved_backend() else {
            return Ok(None);
        };
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        Ok(locked
            .data()?
            .policy
            .roots()
            .values()
            .find(|root| root.location() == location)
            .map(core::EnrolledRoot::id))
    }

    /// Applies provider observations, following a move — and restoring
    /// availability — only when stable same-provider/same-volume identity
    /// proves it.
    ///
    /// This is the only way an unavailable root becomes available again: there
    /// is deliberately no "mark available" counterpart to
    /// [`Self::mark_root_unavailable`], because a path that merely exists
    /// again is not evidence. A quarantined root — one whose path was reused
    /// by a different filesystem object, or that appeared on another volume or
    /// through another provider — stays quarantined until an observation
    /// carries the enrolled `(volume, file)` identity, and a root that never
    /// had a stable identity is never restored automatically at all.
    ///
    /// Callers must therefore obtain identities from a provider capability
    /// that exposes a verified stable entry and volume identity. A directory
    /// listing alone does not, which is why nothing in the listing path calls
    /// this.
    ///
    /// # Errors
    ///
    /// Returns an invalid-request, lock, or persistence failure.
    pub fn observe_root_identity(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        observations: &[core::ObservedRootIdentity],
    ) -> Result<core::RootMoveResolution, SemanticLibraryError> {
        let managed = self.maintainable_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.data()?.clone();
        let resolution = next
            .catalog
            .reconcile_root_location(&mut next.policy, root_id, observations)
            .map_err(|_| SemanticLibraryError::InvalidRequest)?;
        locked.commit(next, core::LibraryOperation::Reconciliation)?;
        Ok(resolution)
    }

    /// Commits one complete, successful enumeration of a root.
    ///
    /// Only this call may remove documents that were merely absent: pause,
    /// unavailability, and a partial crawl never do.
    ///
    /// # Errors
    ///
    /// Returns an invalid-request (paused, unavailable, unknown root), lock,
    /// or persistence failure.
    pub fn complete_reconciliation(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        observed_occurrences: &BTreeSet<core::OccurrenceId>,
    ) -> Result<u64, SemanticLibraryError> {
        self.complete_reconciliation_preserving(
            access,
            root_id,
            observed_occurrences,
            &[],
            &BTreeMap::new(),
        )
    }

    /// Commits an enumeration that could not read some entries, retaining
    /// every occurrence at or below a `preserved` location.
    ///
    /// # Errors
    ///
    /// As [`Self::complete_reconciliation`].
    pub fn complete_reconciliation_preserving(
        &self,
        access: &SemanticAccessContext,
        root_id: core::RootId,
        observed_occurrences: &BTreeSet<core::OccurrenceId>,
        preserved: &[Location],
        skipped: &BTreeMap<core::EligibilityReason, u64>,
    ) -> Result<u64, SemanticLibraryError> {
        let managed = self.maintainable_backend()?;
        managed.authorize(access)?;
        let mut locked = managed.lock()?;
        let mut next = locked.data()?.clone();
        let generation = next
            .catalog
            .complete_reconciliation_preserving(
                &next.policy,
                &next.state,
                root_id,
                observed_occurrences,
                preserved,
            )
            .map_err(|_| SemanticLibraryError::InvalidRequest)?;
        next.state
            .record_indexed_generation(root_id, generation)
            .map_err(|_| SemanticLibraryError::InvalidRequest)?;
        next.state.set_eligibility_reason_counts(
            root_id,
            core::EligibilityReasonCounts::from_counts(
                skipped.iter().map(|(reason, count)| (*reason, *count)),
            ),
        );
        locked.commit(next, core::LibraryOperation::Reconciliation)?;
        Ok(generation)
    }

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
    fn resolve_scope_sources(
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

    fn unresolved_authority(&self) -> SemanticLibraryAuthority {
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
    fn resolved_backend(&self) -> Option<Arc<ManagedSemanticLibrary>> {
        match &self.backend {
            SemanticLibraryBackend::Unavailable { .. } => None,
            SemanticLibraryBackend::Managed(managed) => Some(Arc::clone(managed)),
        }
    }

    fn managed_backend(&self) -> Result<Arc<ManagedSemanticLibrary>, SemanticLibraryError> {
        self.resolved_backend()
            .ok_or(SemanticLibraryError::Unavailable)
    }

    /// Resolves a backend this process may maintain with internal
    /// reconciliation commits; an attached library is maintained only by the
    /// host process that owns it.
    fn maintainable_backend(&self) -> Result<Arc<ManagedSemanticLibrary>, SemanticLibraryError> {
        let managed = self.managed_backend()?;
        if managed.attached {
            return Err(SemanticLibraryError::AccessDenied);
        }
        Ok(managed)
    }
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

#[cfg(test)]
mod tenant_tests {
    use super::*;

    #[test]
    fn re_observing_and_re_confirming_an_unchanged_file_is_not_a_durable_change() {
        let service = SemanticLibraryService::deterministic_mock();
        let workspace_id = WorkspaceId::new();
        let folder = SemanticFolderContext::new(
            workspace_id,
            Location::parse("file:///semantic-library").unwrap(),
        );
        let preview = service
            .preview_enrolment(&SemanticAccessContext::Host, folder.clone(), true)
            .unwrap();
        service
            .confirm_enrolment(
                &SemanticAccessContext::Host,
                &preview.confirmation_id,
                preview.policy_revision,
                &folder,
            )
            .unwrap();
        let root_id: core::RootId = service.status(&SemanticAccessContext::Host).unwrap().roots[0]
            .id
            .parse()
            .unwrap();
        let fingerprint = core::ContentFingerprint::new("sha256:stable").unwrap();
        let entry_id = fm_domain::EntryId::new();
        let observation = || SemanticIndexingObservation {
            entry_id,
            location: Location::parse("file:///semantic-library/stable.md").unwrap(),
            content_fingerprint: fingerprint.clone(),
            root_id,
            workspace_ids: vec![workspace_id],
            source_bytes: 10,
            streamed_source: false,
        };
        let occurrence = service
            .record_indexing_observation(&SemanticAccessContext::Host, observation())
            .unwrap();
        let scope = core::OccurrenceScope::new(workspace_id, root_id);
        service
            .confirm_indexed_observation(
                &SemanticAccessContext::Host,
                occurrence,
                &fingerprint,
                scope,
            )
            .unwrap();
        let revision = || {
            service
                .status(&SemanticAccessContext::Host)
                .unwrap()
                .revision
        };
        let settled = revision();

        let again = service
            .record_indexing_observation(&SemanticAccessContext::Host, observation())
            .unwrap();
        service
            .confirm_indexed_observation(&SemanticAccessContext::Host, again, &fingerprint, scope)
            .unwrap();
        assert_eq!(again, occurrence);
        assert_eq!(
            revision(),
            settled,
            "nothing changed, so nothing was persisted"
        );
    }

    #[test]
    fn desktop_entire_library_retrieves_roots_enrolled_from_another_workspace() {
        let service = SemanticLibraryService::deterministic_mock();
        let enrolled_workspace = WorkspaceId::new();
        let active_workspace = WorkspaceId::new();
        let root = SemanticFolderContext::new(
            enrolled_workspace,
            Location::parse("file:///semantic-library").unwrap(),
        );
        let preview = service
            .preview_enrolment(&SemanticAccessContext::Host, root.clone(), true)
            .unwrap();
        service
            .confirm_enrolment(
                &SemanticAccessContext::Host,
                &preview.confirmation_id,
                preview.policy_revision,
                &root,
            )
            .unwrap();
        let root_id = service.status(&SemanticAccessContext::Host).unwrap().roots[0]
            .id
            .parse()
            .unwrap();
        let occurrence_id = service
            .record_indexing_observation(
                &SemanticAccessContext::Host,
                SemanticIndexingObservation {
                    entry_id: fm_domain::EntryId::new(),
                    location: Location::parse("file:///semantic-library/su-fields.txt").unwrap(),
                    content_fingerprint: core::ContentFingerprint::new("sha256:su-fields").unwrap(),
                    root_id,
                    workspace_ids: vec![enrolled_workspace],
                    source_bytes: 128,
                    streamed_source: false,
                },
            )
            .unwrap();

        let resolved = service
            .resolve_rag_scope(
                &SemanticAccessContext::Host,
                active_workspace,
                &RagScopeSelection::EntireLibrary,
                "SU-fields".to_owned(),
                RagRetrievalPolicy::default_ask(),
            )
            .unwrap();

        assert_eq!(
            resolved.retrieval.filters.tenant_id,
            enrolled_workspace.to_string()
        );
        assert!(resolved.retrieval.additional_tenant_ids.is_empty());
        assert!(
            resolved
                .retrieval
                .source_restriction
                .allowed_source_ids
                .contains(&occurrence_id.to_string())
        );
    }

    #[test]
    fn desktop_knowledge_scopes_exclude_other_workspaces() {
        let service = SemanticLibraryService::deterministic_mock();
        let enrolled_workspace = WorkspaceId::new();
        let other_workspace = WorkspaceId::new();
        let root = SemanticFolderContext::new(
            enrolled_workspace,
            Location::parse("file:///semantic-library").unwrap(),
        );
        let preview = service
            .preview_enrolment(&SemanticAccessContext::Host, root.clone(), true)
            .unwrap();
        service
            .confirm_enrolment(
                &SemanticAccessContext::Host,
                &preview.confirmation_id,
                preview.policy_revision,
                &root,
            )
            .unwrap();
        let root_id: core::RootId = service.status(&SemanticAccessContext::Host).unwrap().roots[0]
            .id
            .parse()
            .unwrap();
        let occurrence_id = service
            .record_indexing_observation(
                &SemanticAccessContext::Host,
                SemanticIndexingObservation {
                    entry_id: fm_domain::EntryId::new(),
                    location: Location::parse("file:///semantic-library/turbines.md").unwrap(),
                    content_fingerprint: core::ContentFingerprint::new("sha256:turbines").unwrap(),
                    root_id,
                    workspace_ids: vec![enrolled_workspace],
                    source_bytes: 256,
                    streamed_source: false,
                },
            )
            .unwrap();

        let authorized = service
            .resolve_knowledge_scope(
                &SemanticAccessContext::Host,
                enrolled_workspace,
                &RagScopeSelection::EnrolledRoots(vec![root_id]),
            )
            .unwrap();
        assert_eq!(authorized.filters.tenant_id, enrolled_workspace.to_string());
        // A desktop tenant is the workspace, so the workspace is named on the
        // wire as well; the scope stays exactly representable by filters.
        assert_eq!(
            authorized.filters.workspace_id,
            Some(enrolled_workspace.to_string())
        );
        assert!(authorized.filters_are_exact);
        assert_eq!(
            authorized.sources_by_root.get(&root_id.to_string()),
            Some(&BTreeSet::from([occurrence_id.to_string()]))
        );
        assert!(
            authorized
                .allowed_source_ids
                .contains(&occurrence_id.to_string())
        );
        // Current source truth travels with the scope so evidence staleness is
        // measured rather than assumed.
        assert_eq!(
            authorized
                .fingerprints
                .get(&occurrence_id.to_string())
                .map(String::as_str),
            Some("sha256:turbines")
        );
        assert!(authorized.unavailable_source_ids.is_empty());
        assert_eq!(authorized.eligible, 1);

        // Even an explicit whole-library Knowledge scope cannot search a root
        // that belongs only to another workspace.
        let foreign = service
            .resolve_knowledge_scope(
                &SemanticAccessContext::Host,
                other_workspace,
                &RagScopeSelection::EntireLibrary,
            )
            .unwrap();
        assert_eq!(foreign.filters.tenant_id, other_workspace.to_string());
        assert_eq!(
            foreign.filters.workspace_id,
            Some(other_workspace.to_string())
        );
        assert!(foreign.additional_tenant_ids.is_empty());
        assert!(foreign.allowed_source_ids.is_empty());
        assert_eq!(foreign.eligible, 0);
        let own_library = service
            .resolve_knowledge_scope(
                &SemanticAccessContext::Host,
                enrolled_workspace,
                &RagScopeSelection::EntireLibrary,
            )
            .unwrap();
        assert!(
            own_library
                .allowed_source_ids
                .contains(&occurrence_id.to_string())
        );
        let opened = service
            .resolve_occurrence(
                &SemanticAccessContext::Host,
                other_workspace,
                &occurrence_id.to_string(),
            )
            .unwrap()
            .expect("host-wide evidence remains openable after workspace replacement");
        assert_eq!(opened.root_id, root_id);
        assert_eq!(opened.location.uri, "file:///semantic-library/turbines.md");

        // A root enrolled through another workspace cannot be named as a scope.
        let denied = service.resolve_knowledge_scope(
            &SemanticAccessContext::Host,
            other_workspace,
            &RagScopeSelection::EnrolledRoots(vec![root_id]),
        );
        assert!(matches!(denied, Err(SemanticLibraryError::InvalidRequest)));
    }

    #[test]
    fn knowledge_scope_partitions_only_the_requested_overlapping_root() {
        let service = SemanticLibraryService::deterministic_mock();
        let workspace_id = WorkspaceId::new();
        let parent = SemanticFolderContext::new(
            workspace_id,
            Location::parse("file:///semantic-library").unwrap(),
        );
        let child = SemanticFolderContext::new(
            workspace_id,
            Location::parse("file:///semantic-library/child").unwrap(),
        );
        for folder in [&parent, &child] {
            let preview = service
                .preview_enrolment(&SemanticAccessContext::Host, folder.clone(), true)
                .unwrap();
            service
                .confirm_enrolment(
                    &SemanticAccessContext::Host,
                    &preview.confirmation_id,
                    preview.policy_revision,
                    folder,
                )
                .unwrap();
        }
        let status = service.status(&SemanticAccessContext::Host).unwrap();
        let parent_id: core::RootId = status
            .roots
            .iter()
            .find(|root| root.location == parent.location)
            .unwrap()
            .id
            .parse()
            .unwrap();
        let child_id: core::RootId = status
            .roots
            .iter()
            .find(|root| root.location == child.location)
            .unwrap()
            .id
            .parse()
            .unwrap();
        let entry_id = fm_domain::EntryId::new();
        let location = Location::parse("file:///semantic-library/child/guide.md").unwrap();
        let fingerprint = core::ContentFingerprint::new("sha256:overlapping").unwrap();
        for root_id in [parent_id, child_id] {
            service
                .record_indexing_observation(
                    &SemanticAccessContext::Host,
                    SemanticIndexingObservation {
                        entry_id,
                        location: location.clone(),
                        content_fingerprint: fingerprint.clone(),
                        root_id,
                        workspace_ids: vec![workspace_id],
                        source_bytes: 256,
                        streamed_source: false,
                    },
                )
                .unwrap();
        }

        let authorized = service
            .resolve_knowledge_scope(
                &SemanticAccessContext::Host,
                workspace_id,
                &RagScopeSelection::EnrolledRoots(vec![child_id]),
            )
            .unwrap();

        assert_eq!(
            authorized
                .sources_by_root
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            vec![child_id.to_string()]
        );
    }

    #[test]
    fn desktop_worker_tenant_matches_the_ingestion_workspace() {
        let workspace_id = WorkspaceId::new();

        assert_eq!(
            semantic_worker_tenant(&SemanticAccessContext::Host, workspace_id).unwrap(),
            workspace_id.to_string()
        );
    }
}

fn build_managed(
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
    fn authorize(&self, access: &SemanticAccessContext) -> Result<(), SemanticLibraryError> {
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
    fn ensure_configured_identity(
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
    fn tenant_for(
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
    fn queue_workspace_detachment(&self, workspace_id: WorkspaceId) {
        if let Ok(mut cache) = self.cache.lock() {
            cache.pending_workspace_detachments.insert(workspace_id);
        }
    }

    /// Takes the in-process cache lock and then the cross-process library lock.
    ///
    /// The order is fixed everywhere, and the returned value owns both, so a
    /// mutation can recover, reload, check, mutate, commit, and refresh its
    /// cache without any window for another thread or process.
    fn lock(&self) -> Result<LockedLibrary<'_>, SemanticLibraryError> {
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

/// A semantic library held under both locks.
struct LockedLibrary<'library> {
    managed: &'library ManagedSemanticLibrary,
    cache: MutexGuard<'library, LibraryCache>,
    session: Option<core::LibrarySession<'library>>,
}

impl LockedLibrary<'_> {
    /// Returns durable data, reloading whenever the cache is empty, a
    /// committed journal record is still waiting to be installed, or another
    /// process moved the durable revision.
    ///
    /// The pending-record probe comes first and is not an optimisation: a
    /// writer that died after making its intent durable left the installed
    /// documents — and therefore the installed revision — at their old values,
    /// so a cached reader that trusted the revision alone would keep serving a
    /// scope the user already revoked. Proving that nothing is pending is a
    /// directory scan, so the expensive full reload still only happens when the
    /// snapshot really is stale.
    fn data(&mut self) -> Result<&LibraryData, SemanticLibraryError> {
        self.load_data()?;
        if self.drain_pending_workspace_detachments().is_err() {
            // The failed commit discarded the cached snapshot. Reload it so
            // the caller still sees consistent durable state while the
            // detachment stays queued for the next operation.
            self.load_data()?;
        }
        self.cache
            .data
            .as_ref()
            .ok_or(SemanticLibraryError::StateUnavailable)
    }

    fn load_data(&mut self) -> Result<(), SemanticLibraryError> {
        if let Some(session) = &self.session {
            if session.has_pending_record().map_err(map_store_error)? {
                session.recover().map_err(map_store_error)?;
                // Whatever recovery installed was decided by another process,
                // so the cached snapshot and every confirmation minted from it
                // are worthless.
                self.cache.invalidate();
            }
            let durable = session.durable_revision().map_err(map_store_error)?;
            if self.cache.data.is_none() || self.cache.durable_revision != durable {
                if self.cache.data.is_some() {
                    // Another writer changed durable consent: every
                    // confirmation minted against the old snapshot is stale.
                    self.cache.clear_confirmations();
                }
                let loaded = match session.load() {
                    Ok(loaded) => LibraryData {
                        policy: loaded.policy,
                        catalog: loaded.catalog,
                        state: loaded.state,
                    },
                    Err(core::StoreError::PolicyMissing) => {
                        let library_id = self.managed.initial_policy.library().id();
                        LibraryData {
                            policy: self.managed.initial_policy.clone(),
                            catalog: core::SemanticCatalog::new(library_id),
                            state: core::SemanticLibraryState::new(library_id),
                        }
                    }
                    Err(error) => {
                        self.cache.invalidate();
                        return Err(map_store_error(error));
                    }
                };
                self.managed.ensure_configured_identity(&loaded.policy)?;
                self.cache.durable_revision =
                    session.durable_revision().map_err(map_store_error)?;
                self.cache.data = Some(loaded);
            }
        } else if self.cache.data.is_none() {
            let library_id = self.managed.initial_policy.library().id();
            self.cache.data = Some(LibraryData {
                policy: self.managed.initial_policy.clone(),
                catalog: core::SemanticCatalog::new(library_id),
                state: core::SemanticLibraryState::new(library_id),
            });
        }
        Ok(())
    }

    /// Retries workspace detachments whose durable commit failed earlier.
    ///
    /// Workspace deletion is authoritative in the workspace repository, and
    /// the semantic library is a second store: pretending the two commit
    /// atomically would be a lie. The repository deletion therefore happens
    /// first and stands on its own, while the semantic reference cleanup is
    /// idempotent and simply retried on the next locked operation until it
    /// lands. Nothing is queryable in the meantime because every semantic
    /// query path validates that the workspace still exists.
    fn drain_pending_workspace_detachments(&mut self) -> Result<(), SemanticLibraryError> {
        if self.cache.pending_workspace_detachments.is_empty() || self.cache.data.is_none() {
            return Ok(());
        }
        let pending: Vec<WorkspaceId> = self
            .cache
            .pending_workspace_detachments
            .iter()
            .copied()
            .collect();
        let Some(current) = self.cache.data.as_ref() else {
            return Ok(());
        };
        let mut next = current.clone();
        for workspace_id in &pending {
            next.policy.remove_workspace_reference(*workspace_id);
            next.catalog.remove_workspace_scopes(*workspace_id);
        }
        if next == *current {
            self.cache.pending_workspace_detachments.clear();
            return Ok(());
        }
        match self.commit(next, core::LibraryOperation::Enrolment) {
            Ok(()) => {
                self.cache.pending_workspace_detachments.clear();
                Ok(())
            }
            // Still unavailable: keep the retry queued rather than dropping
            // the obligation, and let the caller see its own failure.
            Err(error) => Err(error),
        }
    }

    /// Returns durable data only when it still matches the caller's optimistic
    /// revision, compared against what was just read from disk.
    fn checked_data(
        &mut self,
        expected_revision: u64,
    ) -> Result<&LibraryData, SemanticLibraryError> {
        let actual = self.data()?.policy.revision();
        if actual != expected_revision {
            return Err(SemanticLibraryError::StaleRevision {
                expected: expected_revision,
                actual,
            });
        }
        self.cache
            .data
            .as_ref()
            .ok_or(SemanticLibraryError::StateUnavailable)
    }

    /// Advances the durable revision, commits every participant, and refreshes
    /// the cache.
    ///
    /// Any failure — before, at, or after the commit point — discards the
    /// cached snapshot and every pending confirmation, so the next call reloads
    /// whatever deterministic recovery decided rather than trusting a snapshot
    /// that may never have landed.
    fn commit(
        &mut self,
        mut next: LibraryData,
        operation: core::LibraryOperation,
    ) -> Result<(), SemanticLibraryError> {
        if next.policy.advance_revision().is_err() {
            self.cache.invalidate();
            return Err(SemanticLibraryError::RevisionOverflow);
        }
        // Per-root runtime metadata is only meaningful while the policy still
        // has that root, and it travels in the same transaction as the policy
        // that decides it.
        next.state
            .retain_roots(|root_id| next.policy.root(root_id).is_some());
        let commit_observer = Arc::clone(&self.managed.commit_observer);
        let Some(session) = self.session.as_ref() else {
            self.cache.durable_revision = Some(next.policy.revision());
            self.cache.data = Some(next);
            self.cache.clear_confirmations();
            return Ok(());
        };
        let expected = self.cache.durable_revision;
        let outcome = (|| -> Result<(), SemanticLibraryError> {
            // The exclusive cross-process lock has been held since the session
            // was acquired, so this only guards against an in-process caller
            // that decided from a snapshot older than the last reload.
            let observed = session.durable_revision().map_err(map_store_error)?;
            if observed != expected {
                return Err(SemanticLibraryError::StaleRevision {
                    expected: expected.unwrap_or(0),
                    actual: observed.unwrap_or(0),
                });
            }
            let mut transaction = session
                .transaction(
                    operation,
                    Some(&next.policy),
                    Some(&next.catalog),
                    Some(&next.state),
                )
                .map_err(map_store_error)?;
            while let Some(step) = transaction.next_step() {
                if commit_observer.before_step(step).is_err() {
                    transaction.interrupt();
                    return Err(SemanticLibraryError::Persistence);
                }
                transaction.advance().map_err(map_store_error)?;
            }
            Ok(())
        })();
        match outcome {
            Ok(()) => {
                self.cache.durable_revision = Some(next.policy.revision());
                self.cache.data = Some(next);
                self.cache.clear_confirmations();
                Ok(())
            }
            Err(error) => {
                self.cache.invalidate();
                Err(error)
            }
        }
    }

    /// Advances every incomplete deletion category batch by batch, committing
    /// a durable checkpoint after each one.
    ///
    /// A category failure is persisted against the plan and stops the run:
    /// completed categories *and* the item progress of the failed one keep
    /// their durable checkpoints, so a resume — or a restart in the middle of
    /// a running plan — continues from the last checkpoint instead of
    /// repeating finished work or discarding the plan.
    ///
    /// Each batch is handed to the executor with a key derived from that
    /// durable checkpoint, so a retry after a crash between the external
    /// deletion and its checkpoint presents the identical key.
    fn advance_cleanup(
        &mut self,
        plan_id: core::DeletionPlanId,
    ) -> Result<SemanticCleanupState, SemanticLibraryError> {
        let plan_key = plan_id.to_string();
        for category in core::DeletionCategory::all() {
            let (complete, total_items, mut completed_items) = {
                let progress = self
                    .data()?
                    .catalog
                    .deletion_plan(plan_id)
                    .ok_or(SemanticLibraryError::NotFound)?
                    .progress(*category);
                (
                    progress.is_complete(),
                    progress.total_items(),
                    progress.completed_items(),
                )
            };
            if complete {
                continue;
            }
            let category_dto = map_deletion_category(*category);
            loop {
                let item_count = total_items
                    .saturating_sub(completed_items)
                    .min(CLEANUP_BATCH_ITEMS);
                let request = SemanticCleanupRequest::new(
                    &plan_key,
                    category_dto,
                    completed_items,
                    item_count,
                );
                if let Err(failure) = self.managed.cleanup.execute(&request) {
                    let mut next = self.data()?.clone();
                    next.catalog
                        .fail_deletion_category(plan_id, *category, failure.message())
                        .map_err(map_deletion_error)?;
                    self.commit(next, core::LibraryOperation::ExclusionCleanup)?;
                    return Ok(SemanticCleanupState::Failed);
                }
                let advanced = completed_items.saturating_add(item_count);
                let mut next = self.data()?.clone();
                if advanced >= total_items {
                    next.catalog
                        .complete_deletion_category(&mut next.policy, plan_id, *category)
                        .map_err(map_deletion_error)?;
                    self.commit(next, core::LibraryOperation::ExclusionCleanup)?;
                    break;
                }
                next.catalog
                    .checkpoint_deletion_category(plan_id, *category, advanced)
                    .map_err(map_deletion_error)?;
                self.commit(next, core::LibraryOperation::ExclusionCleanup)?;
                completed_items = advanced;
            }
        }
        Ok(SemanticCleanupState::Complete)
    }

    fn status(&mut self) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let data = self.data()?.clone();
        Ok(project_status(&data))
    }
}

fn apply_exclusion(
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

fn next_confirmation(cache: &mut LibraryCache, deterministic: bool, prefix: &str) -> String {
    if deterministic {
        let value = format!("mock-{prefix}-confirmation-{}", cache.next_id);
        cache.next_id = cache.next_id.saturating_add(1);
        value
    } else {
        Uuid::new_v4().to_string()
    }
}

fn next_root_id(cache: &mut LibraryCache, deterministic: bool) -> core::RootId {
    if deterministic {
        let id = core::RootId::from_uuid(Uuid::from_u128(0x179_0000 + cache.next_id));
        cache.next_id = cache.next_id.saturating_add(1);
        id
    } else {
        core::RootId::new()
    }
}

fn next_exclusion_id(cache: &mut LibraryCache, deterministic: bool) -> core::ExclusionId {
    if deterministic {
        let id = core::ExclusionId::from_uuid(Uuid::from_u128(0x179_1000 + cache.next_id));
        cache.next_id = cache.next_id.saturating_add(1);
        id
    } else {
        core::ExclusionId::new()
    }
}

fn project_estimate(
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

fn project_status(data: &LibraryData) -> SemanticLibraryStatus {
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

fn project_root(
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

fn project_folder_status(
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

fn reason_counts(counts: &core::EligibilityReasonCounts) -> Vec<SemanticEligibilityReasonCount> {
    counts
        .as_map()
        .iter()
        .map(|(reason, count)| SemanticEligibilityReasonCount {
            reason: *reason,
            count: *count,
        })
        .collect()
}

fn cleanup_projection(plan: &core::ExclusionDeletionPlan) -> SemanticCleanupStatus {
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

fn cleanup_categories(plan: &core::ExclusionDeletionPlan) -> Vec<SemanticDeletionCategoryStatus> {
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

fn empty_cleanup_categories() -> Vec<SemanticDeletionCategoryStatus> {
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
const fn category_key(category: SemanticDeletionCategory) -> &'static str {
    match category {
        SemanticDeletionCategory::Occurrences => "occurrences",
        SemanticDeletionCategory::ExtractedContent => "extracted-content",
        SemanticDeletionCategory::Summaries => "summaries",
        SemanticDeletionCategory::Labels => "labels",
        SemanticDeletionCategory::OrphanVectors => "orphan-vectors",
        SemanticDeletionCategory::ConversationEvidencePins => "conversation-evidence-pins",
    }
}

const fn map_deletion_category(category: core::DeletionCategory) -> SemanticDeletionCategory {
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

const fn is_safely_overridable(reason: core::EligibilityReason) -> bool {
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

const fn root_unavailability_message(reason: core::RootUnavailabilityReason) -> &'static str {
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
