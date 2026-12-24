//! Stable HTTP/Tauri wire types for semantic-library enrolment (task 0179).
//!
//! These DTOs intentionally duplicate the application vocabulary. Core policy
//! and catalog types never become an accidental transport ABI.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::LocationDto;

/// Type of a typed JSON Lines record facet in the transport contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SemanticFacetTypeDto {
    /// A parsed date.
    Date,
    /// An opaque text value.
    Text,
    /// A numeric value.
    Number,
    /// A normalized grouping value.
    Category,
}

/// Which keys of a JSON Lines record carry which meaning, chosen when a single
/// `.jsonl` file is added to the semantic index.
///
/// A dotted key (`channel.title`) reaches into a nested object.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SemanticJsonlMappingDto {
    /// Key holding the record title.
    #[serde(default)]
    pub title: Option<String>,
    /// Keys whose text forms the searchable body, in order.
    #[serde(default)]
    pub body: Vec<String>,
    /// Key naming where the record came from (channel, site, author).
    #[serde(default)]
    pub source: Option<String>,
    /// Key holding a reference back to the original (URL, id).
    #[serde(default)]
    pub reference: Option<String>,
    /// Key holding the publication date.
    #[serde(default)]
    pub date: Option<String>,
    /// Further keys kept as `key: value` lines after the body.
    #[serde(default)]
    pub extra: Vec<String>,
    /// Keys stored with each record and shown beside its passages, but never indexed.
    #[serde(default)]
    pub keep: Vec<String>,
    /// Additional keys stored as typed facets, never added to embedded text.
    #[serde(default)]
    pub facets: Vec<(String, SemanticFacetTypeDto)>,
}

/// Looks at the first records of a JSON Lines file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InspectSemanticJsonlRequestDto {
    /// Active workspace.
    pub workspace_id: Uuid,
    /// The `.jsonl` file shown in the active folder.
    pub location: LocationDto,
}

/// What a JSON Lines key looks like in the sampled records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum SemanticJsonlKeyKindDto {
    Text,
    Number,
    Boolean,
    List,
    Binary,
    Mixed,
}

/// One key found in the sampled records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticJsonlKeyDto {
    /// Dotted key path.
    pub key: String,
    /// Sampled records that have a value for it.
    pub present: u32,
    /// What its values look like.
    pub kind: SemanticJsonlKeyKindDto,
    /// Average length of its text values, in characters.
    pub average_chars: u32,
    /// First value seen, shortened.
    pub sample: String,
}

/// The keys of a JSON Lines file with a suggested mapping.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticJsonlInspectionDto {
    /// Records sampled.
    pub records_sampled: u32,
    /// Sampled lines that were not JSON objects.
    pub lines_skipped: u32,
    /// Keys found, sorted by name.
    pub keys: Vec<SemanticJsonlKeyDto>,
    /// Mapping suggested from key names and value shapes.
    pub suggested_mapping: SemanticJsonlMappingDto,
}

/// Principal controlling semantic-library policy in this host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SemanticLibraryAuthorityDto {
    /// No implementation is configured.
    Unavailable,
    /// The local desktop user manages one device-local library.
    DesktopManaged,
    /// A server administrator provisioned a private read-only library.
    AdministratorProvisioned,
    /// Deterministic in-process mock behavior.
    DeterministicMock,
}

/// Explicit operation supported by the active semantic-library capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum SemanticLibraryOperationDto {
    ViewStatus,
    ViewFolderStatus,
    PreviewEnrolment,
    Enrol,
    PlanExclusion,
    ConfirmExclusion,
    ResumeCleanup,
    Pause,
    Resume,
    UpdateEligibilityOverrides,
    UpdateRootWorkspaces,
    UpdateGemmaMedia,
}

/// Mutable media indexing consent for a Gemma library; text is always indexed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GemmaMediaSelectionDto {
    /// Image and consented PDF-page visual indexing.
    pub images: bool,
    /// Audio indexing.
    pub audio: bool,
    /// Video indexing.
    pub video: bool,
}

/// Semantic-library authority and supported operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticLibraryCapabilitiesDto {
    /// Active authority.
    pub authority: SemanticLibraryAuthorityDto,
    /// Explicit supported operations.
    pub operations: Vec<SemanticLibraryOperationDto>,
}

/// Effective consent at one active folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SemanticFolderConsentDto {
    /// The folder itself is enrolled.
    IncludedHere,
    /// A recursively enrolled ancestor grants consent.
    InheritedFromParent,
    /// An explicit exclusion revokes consent.
    Excluded,
    /// No root grants consent.
    NotIncluded,
}

/// Safe active-folder consent status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticFolderStatusDto {
    /// Effective consent.
    pub consent: SemanticFolderConsentDto,
    /// Root granting or formerly granting consent.
    pub root_id: Option<String>,
    /// Most-specific exclusion, when excluded.
    pub exclusion_id: Option<String>,
    /// Whether the active workspace is attached to the granting root.
    pub workspace_referenced: bool,
    /// Whether source links can currently open.
    pub source_available: bool,
    /// English source-unavailable explanation (fallback for clients without a code).
    pub unavailable_reason: Option<String>,
    /// Stable code of `unavailableReason` that clients localise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable_reason_code: Option<SemanticUnavailableReasonDto>,
}

/// Why a folder source or an estimate is unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SemanticUnavailableReasonDto {
    /// The source root is temporarily unreachable.
    SourceUnavailable,
    /// No provider-neutral recursive estimate exists for this source.
    NoRecursiveEstimate,
}

/// Whether a folder preview is complete, partial, or unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SemanticEstimateCompletenessDto {
    /// Bounded enumeration completed.
    Estimated,
    /// Some entries could not be inspected or enumeration was bounded.
    Partial,
    /// No trustworthy estimate is available.
    Unavailable,
}

/// Curated reason why content is skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum SemanticEligibilityReasonDto {
    Hidden,
    System,
    ApplicationOrPackageBundle,
    DependencyDirectory,
    BuildDirectory,
    CacheDirectory,
    GitIgnored,
    UnsupportedMime,
    Oversized,
    OnlineOnly,
    OverBudget,
    SymlinkOutsideRoot,
    ExplicitlyExcluded,
}

/// One skip reason and its estimate/observation count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticEligibilityReasonCountDto {
    /// Stable reason.
    pub reason: SemanticEligibilityReasonDto,
    /// Number of entries.
    pub count: u64,
}

/// Invalid values for one typed JSON Lines facet in the latest reconciliation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticFacetCountDto {
    /// Canonical or configured facet key.
    pub key: String,
    /// Number of invalid facet values or array elements.
    pub count: u64,
}

/// A file that failed to index in its root's latest reconciliation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticFailedSourceDto {
    /// The file that failed to index.
    pub location: LocationDto,
    /// Sanitized reason from the worker or conversion step.
    pub reason: String,
}

/// Files skipped for one reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticSkippedFilesDto {
    /// Stable reason.
    pub reason: SemanticEligibilityReasonDto,
    /// Skipped files, capped per reason.
    pub files: Vec<LocationDto>,
}

/// Hard budget apparently exceeded by an estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum SemanticBudgetKindDto {
    Documents,
    SourceBytes,
    ExtractedBytes,
    VectorBytes,
}

/// Bounded estimate shown before consent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticEnrolmentEstimateDto {
    /// Estimate completeness.
    pub completeness: SemanticEstimateCompletenessDto,
    /// Estimated eligible file count.
    pub estimated_files: Option<u64>,
    /// Estimated source bytes.
    pub estimated_source_bytes: Option<u64>,
    /// Estimated normalized excerpt bytes.
    pub estimated_extracted_bytes: Option<u64>,
    /// Estimated vector storage.
    pub estimated_vector_bytes: Option<u64>,
    /// Estimated additional local storage, including a missing model.
    pub estimated_additional_local_bytes: Option<u64>,
    /// Estimated missing model download bytes.
    pub missing_model_download_bytes: Option<u64>,
    /// Unsupported/skipped entries by fixed reason.
    pub skipped_reason_counts: Vec<SemanticEligibilityReasonCountDto>,
    /// Hard budgets the estimate appears to exceed.
    pub exceeded_budgets: Vec<SemanticBudgetKindDto>,
    /// English reason no estimate is available (fallback for clients without a code).
    pub unavailable_reason: Option<String>,
    /// Stable code of `unavailableReason` that clients localise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable_reason_code: Option<SemanticUnavailableReasonDto>,
}

/// Confirmation-gated enrolment disclosure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticEnrolmentPreviewDto {
    /// Opaque confirmation identity.
    pub confirmation_id: String,
    /// Optimistic policy revision.
    pub policy_revision: u64,
    /// Reviewed provider-neutral location.
    pub location: LocationDto,
    /// Whether descendants will inherit consent.
    pub recursive: bool,
    /// Whether this root separately consents to PDF page-image embeddings.
    #[serde(default)]
    pub pdf_images_enabled: bool,
    /// Maximum PDF page images embedded per document, or `None` for no cap.
    #[serde(default)]
    pub pdf_image_page_budget: Option<u32>,
    /// Chosen JSON Lines keys when the reviewed location is a single file.
    #[serde(default)]
    pub jsonl_mapping: Option<SemanticJsonlMappingDto>,
    /// Bounded estimate; values are never represented as exact promises.
    pub estimate: SemanticEnrolmentEstimateDto,
    /// Explicit local normalized-excerpt retention disclosure.
    pub normalized_excerpts_retained_locally: bool,
}

/// Named semantic resource profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SemanticLibraryResourceProfileKindDto {
    /// Minimise local resource use.
    Compact,
    /// Balance resources and coverage.
    Balanced,
    /// Prioritise quality within hard ceilings.
    Quality,
}

/// Enforced semantic resource ceilings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticLibraryResourceBudgetsDto {
    /// Maximum documents.
    pub max_documents: u64,
    /// Maximum source bytes for one document.
    pub max_source_bytes_per_document: u64,
    /// Maximum cumulative source bytes.
    pub max_total_source_bytes: u64,
    /// Maximum normalized excerpt bytes.
    pub max_total_extracted_bytes: u64,
    /// Maximum vector bytes.
    pub max_total_vector_bytes: u64,
}

/// Selected resource profile and hard ceilings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticLibraryResourceProfileDto {
    /// Named profile.
    pub kind: SemanticLibraryResourceProfileKindDto,
    /// Enforced ceilings.
    pub budgets: SemanticLibraryResourceBudgetsDto,
}

/// Exact embedding identity for a library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticLibraryModelIdentityDto {
    /// Model identifier.
    pub model_id: String,
    /// Immutable upstream revision.
    pub revision: String,
    /// Embedding dimensions.
    pub dimensions: u32,
    /// Embedding-space identity.
    pub embedding_space: String,
}

/// Stable library and exact model identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticLibraryIdentityDto {
    /// Stable library UUID.
    pub library_id: String,
    /// Exact model identity.
    pub model: SemanticLibraryModelIdentityDto,
}

/// Current source-root reachability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SemanticRootAvailabilityDto {
    /// Source can be opened.
    Available,
    /// Indexed evidence remains usable but source links cannot open.
    TemporarilyUnavailable {
        /// Sanitized provider diagnostic.
        reason: String,
    },
}

/// Fixed eligibility override action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SemanticEligibilityOverrideDto {
    /// Admit content skipped only for this overridable reason.
    Include,
    /// Explicitly retain the exclusion.
    Exclude,
}

/// One root eligibility override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticEligibilityOverrideStatusDto {
    /// Fixed curated reason.
    pub reason: SemanticEligibilityReasonDto,
    /// Include or exclude.
    pub action: SemanticEligibilityOverrideDto,
}

/// Destructive cleanup lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SemanticCleanupStateDto {
    /// Consent is revoked but no cleanup plan is attached yet.
    Pending,
    /// Categories remain incomplete.
    Running,
    /// A category failed and cleanup is resumable.
    Failed,
    /// Every category completed.
    Complete,
}

/// Mandatory deletion category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum SemanticDeletionCategoryDto {
    Occurrences,
    ExtractedContent,
    Summaries,
    Labels,
    OrphanVectors,
    ConversationEvidencePins,
}

/// Progress for one mandatory cleanup category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticDeletionCategoryStatusDto {
    /// Stable category.
    pub category: SemanticDeletionCategoryDto,
    /// Authoritatively derived total.
    pub total_items: u64,
    /// Durably completed items.
    pub completed_items: u64,
    /// Whether this category completed.
    pub complete: bool,
    /// Sanitized last failure.
    pub last_error: Option<String>,
}

/// Complete cleanup status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticCleanupStatusDto {
    /// Opaque durable plan identity.
    pub plan_id: Option<String>,
    /// Overall state.
    pub status: SemanticCleanupStateDto,
    /// Every mandatory category.
    pub categories: Vec<SemanticDeletionCategoryStatusDto>,
}

/// One explicit descendant/root exclusion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticExclusionStatusDto {
    /// Stable exclusion identity.
    pub id: String,
    /// Provider-neutral scope.
    pub location: LocationDto,
    /// Destructive cleanup state.
    pub cleanup: SemanticCleanupStatusDto,
}

/// Safe status for one globally enrolled root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticRootStatusDto {
    /// Stable path-independent root identity.
    pub id: String,
    /// Provider-neutral location already visible to the user.
    pub location: LocationDto,
    /// Whether descendants inherit consent.
    pub recursive: bool,
    /// Whether this root separately consents to PDF page-image embeddings.
    #[serde(default)]
    pub pdf_images_enabled: bool,
    /// Maximum PDF page images embedded per document, or `None` for no cap.
    #[serde(default)]
    pub pdf_image_page_budget: Option<u32>,
    /// Chosen JSON Lines keys when the root is a single file.
    #[serde(default)]
    pub jsonl_mapping: Option<SemanticJsonlMappingDto>,
    /// Whether a provider supplied stable identity.
    pub stable_identity_verified: bool,
    /// Workspaces attached to this global consent.
    pub workspace_references: Vec<Uuid>,
    /// Fixed reason-based eligibility overrides.
    pub eligibility_overrides: Vec<SemanticEligibilityOverrideStatusDto>,
    /// Persisted vocabulary identifiers.
    pub attached_vocabulary_ids: Vec<String>,
    /// Last available skip-reason counts.
    pub eligibility_reason_counts: Vec<SemanticEligibilityReasonCountDto>,
    /// Files whose latest completed reconciliation requires OCR.
    pub ocr_required_files: Vec<LocationDto>,
    /// Files whose latest completed reconciliation failed to index.
    #[serde(default)]
    pub failed_sources: Vec<SemanticFailedSourceDto>,
    /// Invalid JSON Lines facet values from the latest reconciliation.
    #[serde(default)]
    pub invalid_facet_counts: Vec<SemanticFacetCountDto>,
    /// Whether invalid facet keys were omitted because the diagnostic cap was reached.
    #[serde(default)]
    pub invalid_facet_counts_truncated: bool,
    /// Files skipped by the last reconciliation, grouped by reason and capped per reason.
    #[serde(default)]
    pub skipped_files: Vec<SemanticSkippedFilesDto>,
    /// Current source reachability.
    pub availability: SemanticRootAvailabilityDto,
    /// Last complete catalog reconciliation generation.
    pub reconciliation_generation: u64,
    /// Last indexed generation.
    pub indexed_generation: u64,
    /// Explicit exclusions.
    pub exclusions: Vec<SemanticExclusionStatusDto>,
}

/// Complete safe policy/catalog/state projection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticLibraryStatusDto {
    /// Whether a library is configured.
    pub available: bool,
    /// Optimistic mutation revision.
    pub revision: u64,
    /// Whether ingestion is paused.
    pub paused: bool,
    /// Whether this host indexes enrolled folders itself, so a rescan does something. A browser
    /// server that only reads a library it does not feed answers `false`.
    #[serde(default)]
    pub indexing_managed: bool,
    /// Stable library/model identity.
    pub library: Option<SemanticLibraryIdentityDto>,
    /// Current media consent, present only for a Gemma library.
    #[serde(default)]
    pub gemma_media: Option<GemmaMediaSelectionDto>,
    /// Selected resource policy.
    pub resource_profile: Option<SemanticLibraryResourceProfileDto>,
    /// Reconciliation cadence.
    pub reconciliation_interval_seconds: Option<u64>,
    /// Globally enrolled roots.
    pub roots: Vec<SemanticRootStatusDto>,
    /// Explicit retention disclosure.
    pub normalized_excerpts_retained_locally: bool,
}

/// Replaces the Gemma library's media consent at an expected policy revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateGemmaMediaRequestDto {
    /// Expected durable policy revision.
    pub policy_revision: u64,
    /// Image consent.
    pub images: bool,
    /// Audio consent.
    pub audio: bool,
    /// Video consent.
    pub video: bool,
    /// Explicit acknowledgement when any currently indexed medium is disabled.
    pub confirm_removal: bool,
}

/// Requests consent status for the active workspace folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetSemanticFolderStatusRequestDto {
    /// Active workspace.
    pub workspace_id: Uuid,
    /// Active folder.
    pub location: LocationDto,
}

/// Requests a pre-consent enrolment disclosure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewSemanticEnrolmentRequestDto {
    /// Active workspace.
    pub workspace_id: Uuid,
    /// Active folder.
    pub location: LocationDto,
    /// Whether descendants inherit consent.
    pub recursive: bool,
    /// Additional per-root PDF page-image consent; defaults safely to off.
    #[serde(default)]
    pub pdf_images_enabled: bool,
    /// Per-document page-image budget; `None` allows every page on Metal.
    #[serde(default)]
    pub pdf_image_page_budget: Option<u32>,
    /// Index one `.jsonl` file (not its folder) reading these keys. Requires
    /// `recursive` to be false.
    #[serde(default)]
    pub jsonl_mapping: Option<SemanticJsonlMappingDto>,
}

/// Confirms one live enrolment preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfirmSemanticEnrolmentRequestDto {
    /// Opaque preview confirmation.
    pub confirmation_id: String,
    /// Optimistic policy revision.
    pub policy_revision: u64,
    /// Still-active workspace.
    pub workspace_id: Uuid,
    /// Still-active folder; must match the preview.
    pub location: LocationDto,
}

/// Creates an authoritative exclusion plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanSemanticExclusionRequestDto {
    /// Optimistic policy revision.
    pub policy_revision: u64,
    /// Active workspace.
    pub workspace_id: Uuid,
    /// Root or descendant to exclude.
    pub location: LocationDto,
}

/// Authoritative destructive plan awaiting confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticExclusionPlanDto {
    /// Opaque confirmation identity.
    pub confirmation_id: String,
    /// Revision the plan was derived from.
    pub policy_revision: u64,
    /// Stable owning root.
    pub root_id: String,
    /// Provider-neutral excluded scope.
    pub location: LocationDto,
    /// Every mandatory category and authoritative count.
    pub categories: Vec<SemanticDeletionCategoryStatusDto>,
}

/// Confirms one live exclusion plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfirmSemanticExclusionRequestDto {
    /// Opaque confirmation identity.
    pub confirmation_id: String,
    /// Optimistic policy revision.
    pub policy_revision: u64,
    /// Still-active workspace.
    pub workspace_id: Uuid,
    /// Still-active folder; must match the plan.
    pub location: LocationDto,
}

/// Optimistically guarded pause/resume request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SemanticLibraryRevisionRequestDto {
    /// Current policy revision.
    pub policy_revision: u64,
}

/// Resumes an incomplete cleanup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResumeSemanticCleanupRequestDto {
    /// Opaque durable cleanup plan.
    pub plan_id: String,
    /// Current policy revision.
    pub policy_revision: u64,
}

/// Replaces safe reason-based eligibility overrides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateSemanticEligibilityOverridesRequestDto {
    /// Stable root identity.
    pub root_id: String,
    /// Attached active workspace.
    pub workspace_id: Uuid,
    /// Current policy revision.
    pub policy_revision: u64,
    /// Complete replacement override set.
    pub overrides: Vec<SemanticEligibilityOverrideStatusDto>,
}

/// Chooses the workspaces a root is available in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateSemanticRootWorkspacesRequestDto {
    /// Stable root identity.
    pub root_id: String,
    /// Selected workspaces; empty makes the root available in every workspace.
    pub workspace_ids: Vec<Uuid>,
    /// Current policy revision.
    pub policy_revision: u64,
}

/// Stable semantic-library error code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)]
pub enum SemanticLibraryErrorCodeDto {
    Unavailable,
    AuthorityDenied,
    AccessDenied,
    IncompatibleLibraryIdentity,
    InvalidRequest,
    WorkspaceRequired,
    NotEnrolled,
    AlreadyExcluded,
    UnsafeEligibilityOverride,
    StaleRevision,
    StaleConfirmation,
    NotFound,
    Persistence,
    Cleanup,
    StateUnavailable,
    RevisionOverflow,
}

/// Structured semantic-library error details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SemanticLibraryErrorDetailsDto {
    /// Rejected host operation.
    AuthorityDenied {
        /// Active authority.
        authority: SemanticLibraryAuthorityDto,
        /// Rejected operation.
        operation: SemanticLibraryOperationDto,
    },
    /// Optimistic revision mismatch.
    StaleRevision {
        /// Submitted revision.
        expected: u64,
        /// Current revision.
        actual: u64,
    },
}

/// Shared HTTP/Tauri semantic-library failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticLibraryErrorDto {
    /// Stable machine-readable code.
    pub code: SemanticLibraryErrorCodeDto,
    /// Safe human-readable message.
    pub message: String,
    /// Request correlation identity.
    pub request_id: Uuid,
    /// Structured details when useful.
    pub details: Option<SemanticLibraryErrorDetailsDto>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_use_camel_case_and_reject_caller_supplied_deletion_counts() {
        let request: PreviewSemanticEnrolmentRequestDto =
            serde_json::from_value(serde_json::json!({
                "workspaceId": Uuid::nil(),
                "location": {"providerId": "local", "uri": "file:///docs"},
                "recursive": true
            }))
            .expect("camelCase request");
        assert!(request.recursive);

        let bypass =
            serde_json::from_value::<ConfirmSemanticExclusionRequestDto>(serde_json::json!({
                "confirmationId": "opaque",
                "policyRevision": 1,
                "workspaceId": Uuid::nil(),
                "location": {"providerId": "local", "uri": "file:///docs"},
                "categories": [{"category": "occurrences", "totalItems": 0}]
            }));
        assert!(bypass.is_err());
    }
}
