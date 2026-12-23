//! Host-neutral lifecycle boundary for optional semantic components.

use std::collections::BTreeMap;
use std::path::PathBuf;

pub use fm_semantic_components::SemanticProfile;

mod capability;
mod fake;
mod helpers;
#[cfg(test)]
mod helpers_tests;
mod managed;
mod service;

pub use capability::*;
pub use fake::*;
pub use managed::*;
pub use service::*;

/// Principal allowed to manage semantic components in the current host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticComponentAuthority {
    /// No semantic component implementation was configured.
    Unavailable,
    /// The local desktop user manages optional components.
    DesktopManaged,
    /// Components are provisioned outside Procyon by a server administrator.
    AdministratorProvisioned,
    /// Deterministic in-process mock authority.
    DeterministicMock,
}

/// Explicit semantic component operation advertised by a capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SemanticComponentOperation {
    /// Read component and disk-use status.
    ViewStatus,
    /// Read curated profile and model metadata.
    ViewCatalog,
    /// Create a complete disclosure before installation consent.
    CreateInstallationOffer,
    /// Install the offered components or enable an existing installation.
    InstallOrEnable,
    /// Install an eligible signed worker patch without changing embedding space.
    InstallWorkerPatch,
    /// Pause indexing without uninstalling components.
    PauseIndexing,
    /// Resume explicitly paused indexing.
    ResumeIndexing,
    /// Remove all data derived from one enrolment.
    RemoveIndex,
    /// Move the semantic-data root with verification.
    MoveData,
    /// Uninstall components with an explicit index decision.
    UninstallComponents,
    /// Validate a local model and create a migration plan.
    ImportLocalModel,
    /// Plan a curated model migration.
    PlanModelMigration,
    /// Confirm and begin a model migration.
    ConfirmModelMigration,
    /// Persist a resumable model migration checkpoint.
    CheckpointModelMigration,
    /// Complete a fully reindexed model migration.
    CompleteModelMigration,
}

/// Whether this distribution may download executable semantic components.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeExecutableDownload {
    /// No component implementation is available.
    Unavailable,
    /// Executables may be downloaded by a direct desktop distribution.
    DirectDistribution,
    /// Executable downloads are prohibited in a Mac App Store build.
    ProhibitedByMacAppStore,
    /// Executables are provisioned by a server administrator.
    AdministratorProvisioned,
    /// Executable downloads are simulated without filesystem access.
    Simulated,
}

/// Operations and executable-download policy exposed by the active capability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticComponentCapabilities {
    authority: SemanticComponentAuthority,
    operations: Vec<SemanticComponentOperation>,
    runtime_executable_download: RuntimeExecutableDownload,
}

impl SemanticComponentCapabilities {
    /// Creates a capability report and normalizes duplicate operations.
    #[must_use]
    pub fn new(
        authority: SemanticComponentAuthority,
        mut operations: Vec<SemanticComponentOperation>,
        runtime_executable_download: RuntimeExecutableDownload,
    ) -> Self {
        operations.sort_unstable();
        operations.dedup();
        Self {
            authority,
            operations,
            runtime_executable_download,
        }
    }

    /// Returns who owns component lifecycle mutations.
    #[must_use]
    pub const fn authority(&self) -> SemanticComponentAuthority {
        self.authority
    }

    /// Returns supported operations in stable presentation order.
    #[must_use]
    pub fn operations(&self) -> &[SemanticComponentOperation] {
        &self.operations
    }

    /// Returns the executable-download policy for this distribution.
    #[must_use]
    pub const fn runtime_executable_download(&self) -> RuntimeExecutableDownload {
        self.runtime_executable_download
    }

    /// Reports whether one explicit operation is supported.
    #[must_use]
    pub fn supports(&self, operation: SemanticComponentOperation) -> bool {
        self.operations.contains(&operation)
    }

    fn unavailable() -> Self {
        Self::new(
            SemanticComponentAuthority::Unavailable,
            Vec::new(),
            RuntimeExecutableDownload::Unavailable,
        )
    }

    /// A policy for installs the device administrator already provisioned.
    pub fn administrator_provisioned() -> Self {
        Self::new(
            SemanticComponentAuthority::AdministratorProvisioned,
            vec![
                SemanticComponentOperation::ViewStatus,
                SemanticComponentOperation::ViewCatalog,
            ],
            RuntimeExecutableDownload::AdministratorProvisioned,
        )
    }

    fn deterministic_mock() -> Self {
        Self::new(
            SemanticComponentAuthority::DeterministicMock,
            vec![
                SemanticComponentOperation::ViewStatus,
                SemanticComponentOperation::ViewCatalog,
                SemanticComponentOperation::CreateInstallationOffer,
                SemanticComponentOperation::InstallOrEnable,
                SemanticComponentOperation::InstallWorkerPatch,
                SemanticComponentOperation::PauseIndexing,
                SemanticComponentOperation::ResumeIndexing,
                SemanticComponentOperation::RemoveIndex,
                SemanticComponentOperation::MoveData,
                SemanticComponentOperation::UninstallComponents,
                SemanticComponentOperation::ImportLocalModel,
                SemanticComponentOperation::PlanModelMigration,
                SemanticComponentOperation::ConfirmModelMigration,
                SemanticComponentOperation::CheckpointModelMigration,
                SemanticComponentOperation::CompleteModelMigration,
            ],
            RuntimeExecutableDownload::Simulated,
        )
    }

    fn desktop_managed(distribution: DesktopSemanticDistribution, can_remove_index: bool) -> Self {
        let mut operations = vec![
            SemanticComponentOperation::ViewStatus,
            SemanticComponentOperation::ViewCatalog,
            SemanticComponentOperation::CreateInstallationOffer,
            SemanticComponentOperation::InstallOrEnable,
            SemanticComponentOperation::InstallWorkerPatch,
            SemanticComponentOperation::PauseIndexing,
            SemanticComponentOperation::ResumeIndexing,
            SemanticComponentOperation::MoveData,
            SemanticComponentOperation::UninstallComponents,
            SemanticComponentOperation::ImportLocalModel,
            SemanticComponentOperation::PlanModelMigration,
            SemanticComponentOperation::ConfirmModelMigration,
            SemanticComponentOperation::CheckpointModelMigration,
            SemanticComponentOperation::CompleteModelMigration,
        ];
        if can_remove_index {
            operations.push(SemanticComponentOperation::RemoveIndex);
        }
        Self::new(
            SemanticComponentAuthority::DesktopManaged,
            operations,
            match distribution {
                DesktopSemanticDistribution::Direct => {
                    RuntimeExecutableDownload::DirectDistribution
                }
                DesktopSemanticDistribution::MacAppStore => {
                    RuntimeExecutableDownload::ProhibitedByMacAppStore
                }
            },
        )
    }
}

/// Desktop distribution policy for runtime-downloaded executable code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopSemanticDistribution {
    /// Directly distributed desktop build that may install signed executables.
    Direct,
    /// Sandboxed Mac App Store build that may not download executable code.
    MacAppStore,
}

/// Observable lifecycle of optional semantic components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticComponentLifecycle {
    /// No component implementation was configured.
    Unavailable,
    /// Components are not installed.
    Absent,
    /// A signed installation disclosure is awaiting explicit consent.
    Offered {
        /// Opaque identity of the disclosed offer.
        offer_id: InstallationOfferId,
    },
    /// A resumable component download is in progress or interrupted.
    Downloading {
        /// Durable bytes already downloaded.
        downloaded_bytes: u64,
        /// Total signed download size.
        total_bytes: u64,
        /// Whether the retained partial download can be resumed.
        resumable: bool,
    },
    /// Components are installed and indexing is enabled.
    InstalledEnabled,
    /// Indexing is explicitly paused while components remain installed.
    Paused,
    /// A confirmed full reindex is in progress.
    Migrating {
        /// Durable migration checkpoint.
        progress: SemanticModelMigrationProgress,
    },
    /// A failed update retained or restored the last working component.
    UpdateFailedRolledBack {
        /// Version whose activation failed.
        failed_version: String,
        /// Last known working version that remains active.
        active_version: String,
    },
    /// Installation cannot proceed without freeing disk space.
    LowDisk {
        /// Bytes currently available.
        available_bytes: u64,
        /// Bytes required including the reserve.
        required_bytes: u64,
    },
    /// Components were removed with an explicit index retention decision.
    Uninstalled {
        /// Decision applied to remaining index data.
        index_decision: SemanticIndexRetentionDecision,
    },
}

/// Semantic data category reported independently for stable disk accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SemanticDataCategory {
    /// Signed catalog state and resumable downloads.
    Catalog,
    /// Extracted text and structured content.
    Extracted,
    /// Zvec index data.
    Zvec,
    /// Reusable embedding cache.
    EmbeddingCache,
    /// Installed model packages.
    Models,
    /// Versioned worker and runtime bundles.
    Workers,
}

impl SemanticDataCategory {
    /// Returns all categories in stable presentation order.
    #[must_use]
    pub const fn all() -> &'static [Self; 6] {
        &[
            Self::Catalog,
            Self::Extracted,
            Self::Zvec,
            Self::EmbeddingCache,
            Self::Models,
            Self::Workers,
        ]
    }
}

/// Actual disk use for one semantic data category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticCategoryDiskUse {
    category: SemanticDataCategory,
    bytes: u64,
}

impl SemanticCategoryDiskUse {
    /// Creates one category measurement.
    #[must_use]
    pub const fn new(category: SemanticDataCategory, bytes: u64) -> Self {
        Self { category, bytes }
    }

    /// Returns the measured category.
    #[must_use]
    pub const fn category(self) -> SemanticDataCategory {
        self.category
    }

    /// Returns actual occupied bytes.
    #[must_use]
    pub const fn bytes(self) -> u64 {
        self.bytes
    }
}

/// Stable per-category and aggregate semantic disk use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticDiskUse {
    categories: Vec<SemanticCategoryDiskUse>,
    total_bytes: u64,
}

impl SemanticDiskUse {
    /// Creates a zero-byte report containing every known category.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            categories: SemanticDataCategory::all()
                .iter()
                .copied()
                .map(|category| SemanticCategoryDiskUse::new(category, 0))
                .collect(),
            total_bytes: 0,
        }
    }

    /// Normalizes arbitrary measurements into stable category order.
    ///
    /// Missing categories are reported as zero. Repeated categories use the
    /// final supplied measurement.
    ///
    /// # Errors
    ///
    /// Returns [`SemanticComponentError::DiskUseOverflow`] if the aggregate
    /// cannot be represented.
    pub fn from_categories(
        measurements: impl IntoIterator<Item = SemanticCategoryDiskUse>,
    ) -> Result<Self, SemanticComponentError> {
        let measured: BTreeMap<SemanticDataCategory, u64> = measurements
            .into_iter()
            .map(|usage| (usage.category, usage.bytes))
            .collect();
        let categories: Vec<_> = SemanticDataCategory::all()
            .iter()
            .copied()
            .map(|category| {
                SemanticCategoryDiskUse::new(
                    category,
                    measured.get(&category).copied().unwrap_or(0),
                )
            })
            .collect();
        let total_bytes = categories
            .iter()
            .try_fold(0_u64, |total, usage| total.checked_add(usage.bytes));
        Ok(Self {
            categories,
            total_bytes: total_bytes.ok_or(SemanticComponentError::DiskUseOverflow)?,
        })
    }

    /// Returns every category in stable order, including zero-byte categories.
    #[must_use]
    pub fn categories(&self) -> &[SemanticCategoryDiskUse] {
        &self.categories
    }

    /// Returns aggregate bytes across all categories.
    #[must_use]
    pub const fn total_bytes(&self) -> u64 {
        self.total_bytes
    }
}

/// Exact immutable model identity selected for an index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticModelIdentity {
    model_id: String,
    revision: String,
}

impl SemanticModelIdentity {
    /// Creates an application-level exact model identity.
    #[must_use]
    pub fn new(model_id: impl Into<String>, revision: impl Into<String>) -> Self {
        Self {
            model_id: model_id.into(),
            revision: revision.into(),
        }
    }

    /// Returns the opaque model identifier.
    #[must_use]
    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    /// Returns the immutable upstream revision.
    #[must_use]
    pub fn revision(&self) -> &str {
        &self.revision
    }
}

/// Abstract profile plus the exact model revision used by an index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticModelSelection {
    profile: SemanticProfile,
    identity: SemanticModelIdentity,
}

impl SemanticModelSelection {
    /// Creates one resolved model selection.
    #[must_use]
    pub const fn new(profile: SemanticProfile, identity: SemanticModelIdentity) -> Self {
        Self { profile, identity }
    }

    /// Returns the persisted abstract profile.
    #[must_use]
    pub const fn profile(&self) -> SemanticProfile {
        self.profile
    }

    /// Returns the exact model identity used by the index.
    #[must_use]
    pub const fn identity(&self) -> &SemanticModelIdentity {
        &self.identity
    }
}

/// Opaque identity of one explicit model migration.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SemanticModelMigrationId(String);

impl SemanticModelMigrationId {
    /// Creates an opaque migration identity supplied by a host adapter.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the opaque identity for correlation and checkpoints.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Estimated work disclosed before model migration confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticReindexEstimate {
    documents: u64,
    source_bytes: u64,
}

impl SemanticReindexEstimate {
    /// Creates an estimated full-reindex workload.
    #[must_use]
    pub const fn new(documents: u64, source_bytes: u64) -> Self {
        Self {
            documents,
            source_bytes,
        }
    }

    /// Returns estimated document count.
    #[must_use]
    pub const fn documents(self) -> u64 {
        self.documents
    }

    /// Returns estimated source bytes.
    #[must_use]
    pub const fn source_bytes(self) -> u64 {
        self.source_bytes
    }
}

/// Durable resumable model migration state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticModelMigrationProgress {
    migration_id: SemanticModelMigrationId,
    completed_documents: u64,
    estimate: SemanticReindexEstimate,
    target: SemanticModelSelection,
    reason: SemanticModelMigrationReason,
    resume_cursor: Option<String>,
}

impl SemanticModelMigrationProgress {
    /// Creates one durable resumable migration checkpoint.
    #[must_use]
    pub fn new(
        migration_id: SemanticModelMigrationId,
        completed_documents: u64,
        estimate: SemanticReindexEstimate,
        target: SemanticModelSelection,
        reason: SemanticModelMigrationReason,
        resume_cursor: Option<String>,
    ) -> Self {
        Self {
            migration_id,
            completed_documents,
            estimate,
            target,
            reason,
            resume_cursor,
        }
    }

    /// Returns the migration being resumed.
    #[must_use]
    pub const fn migration_id(&self) -> &SemanticModelMigrationId {
        &self.migration_id
    }

    /// Returns durably completed documents.
    #[must_use]
    pub const fn completed_documents(&self) -> u64 {
        self.completed_documents
    }

    /// Returns the disclosed total document estimate.
    #[must_use]
    pub const fn total_documents(&self) -> u64 {
        self.estimate.documents()
    }

    /// Returns the full estimated workload disclosed before confirmation.
    #[must_use]
    pub const fn estimate(&self) -> SemanticReindexEstimate {
        self.estimate
    }

    /// Returns the exact model selection being built.
    #[must_use]
    pub const fn target(&self) -> &SemanticModelSelection {
        &self.target
    }

    /// Returns why the full reindex was required.
    #[must_use]
    pub const fn reason(&self) -> SemanticModelMigrationReason {
        self.reason
    }

    /// Returns the opaque durable cursor, when present.
    #[must_use]
    pub fn resume_cursor(&self) -> Option<&str> {
        self.resume_cursor.as_deref()
    }
}

/// Installed component role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticComponentKind {
    /// Isolated semantic worker executable.
    Worker,
    /// Embedding runtime executable or library.
    Runtime,
    /// Model package.
    Model,
}

/// Whether an installed component is active or retained for rollback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstalledSemanticComponentState {
    /// Active installation.
    Active,
    /// Inactive component retained for rollback.
    Rollback,
}

/// One installed semantic component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledSemanticComponent {
    artifact_id: String,
    component_id: String,
    kind: SemanticComponentKind,
    version: String,
    state: InstalledSemanticComponentState,
    installed_bytes: u64,
}

impl InstalledSemanticComponent {
    /// Creates an installed component status entry.
    #[must_use]
    pub fn new(
        artifact_id: impl Into<String>,
        component_id: impl Into<String>,
        kind: SemanticComponentKind,
        version: impl Into<String>,
        state: InstalledSemanticComponentState,
        installed_bytes: u64,
    ) -> Self {
        Self {
            artifact_id: artifact_id.into(),
            component_id: component_id.into(),
            kind,
            version: version.into(),
            state,
            installed_bytes,
        }
    }

    /// Returns the signed artifact identifier.
    #[must_use]
    pub fn artifact_id(&self) -> &str {
        &self.artifact_id
    }

    /// Returns the logical component identifier.
    #[must_use]
    pub fn component_id(&self) -> &str {
        &self.component_id
    }

    /// Returns the component role.
    #[must_use]
    pub const fn kind(&self) -> SemanticComponentKind {
        self.kind
    }

    /// Returns the exact installed version.
    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Returns active or rollback state.
    #[must_use]
    pub const fn state(&self) -> InstalledSemanticComponentState {
        self.state
    }

    /// Returns actual installed bytes.
    #[must_use]
    pub const fn installed_bytes(&self) -> u64 {
        self.installed_bytes
    }
}

/// Current semantic component state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticComponentStatus {
    lifecycle: SemanticComponentLifecycle,
    data_root: Option<PathBuf>,
    active_model: Option<SemanticModelSelection>,
    migration: Option<SemanticModelMigrationProgress>,
    components: Vec<InstalledSemanticComponent>,
    disk_use: SemanticDiskUse,
}

impl SemanticComponentStatus {
    /// Creates a complete status reported by a host implementation.
    #[must_use]
    pub const fn new(
        lifecycle: SemanticComponentLifecycle,
        data_root: Option<PathBuf>,
        active_model: Option<SemanticModelSelection>,
        migration: Option<SemanticModelMigrationProgress>,
        components: Vec<InstalledSemanticComponent>,
        disk_use: SemanticDiskUse,
    ) -> Self {
        Self {
            lifecycle,
            data_root,
            active_model,
            migration,
            components,
            disk_use,
        }
    }

    /// Creates an absent status for a reported configured root.
    #[must_use]
    pub fn absent(data_root: Option<PathBuf>) -> Self {
        Self {
            lifecycle: SemanticComponentLifecycle::Absent,
            data_root,
            active_model: None,
            migration: None,
            components: Vec::new(),
            disk_use: SemanticDiskUse::empty(),
        }
    }

    /// Returns the current explicit lifecycle state.
    #[must_use]
    pub const fn lifecycle(&self) -> &SemanticComponentLifecycle {
        &self.lifecycle
    }

    /// Returns the configured semantic-data root when one is reportable.
    #[must_use]
    pub fn data_root(&self) -> Option<&std::path::Path> {
        self.data_root.as_deref()
    }

    /// Returns the active abstract profile and exact model revision.
    #[must_use]
    pub const fn active_model(&self) -> Option<&SemanticModelSelection> {
        self.active_model.as_ref()
    }

    /// Returns resumable migration state when a full reindex is pending.
    #[must_use]
    pub const fn migration(&self) -> Option<&SemanticModelMigrationProgress> {
        self.migration.as_ref()
    }

    /// Returns installed active and rollback components.
    #[must_use]
    pub fn components(&self) -> &[InstalledSemanticComponent] {
        &self.components
    }

    /// Returns stable per-category disk usage.
    #[must_use]
    pub const fn disk_use(&self) -> &SemanticDiskUse {
        &self.disk_use
    }

    fn unavailable() -> Self {
        Self {
            lifecycle: SemanticComponentLifecycle::Unavailable,
            data_root: None,
            active_model: None,
            migration: None,
            components: Vec::new(),
            disk_use: SemanticDiskUse::empty(),
        }
    }

    fn fake(lifecycle: SemanticComponentLifecycle) -> Self {
        let migration = match &lifecycle {
            SemanticComponentLifecycle::Migrating { progress } => Some(progress.clone()),
            _ => None,
        };
        Self {
            lifecycle,
            data_root: Some(PathBuf::from("mock/semantic")),
            active_model: None,
            migration,
            components: Vec::new(),
            disk_use: SemanticDiskUse::empty(),
        }
    }
}

/// Curated model metadata displayed independently of transport DTOs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticModelProfile {
    /// Abstract user-facing quality and language profile.
    pub profile: SemanticProfile,
    /// Whether setup recommends this profile.
    pub recommended: bool,
    /// Stable explanation of the profile trade-off.
    pub explanation: String,
    /// Exact model identity resolved by the signed catalog.
    pub resolved_model: SemanticModelIdentity,
    /// Complete immutable model metadata.
    pub metadata: SemanticModelMetadata,
}

/// Embedding normalization contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticEmbeddingNormalization {
    /// Embeddings have unit L2 length.
    UnitLength,
    /// Embeddings retain runtime magnitudes.
    None,
}

/// Model license disclosed before installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticLicense {
    /// SPDX license expression.
    pub spdx: String,
    /// Human-readable attribution or notice.
    pub notice: String,
}

/// Complete immutable metadata for one model revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticModelMetadata {
    /// Exact model identity.
    pub identity: SemanticModelIdentity,
    /// Model license.
    pub license: SemanticLicense,
    /// Exact tokenizer identity.
    pub tokenizer: String,
    /// Embedding vector dimensions.
    pub dimensions: u32,
    /// Stored embedding normalization.
    pub normalization: SemanticEmbeddingNormalization,
    /// Required logical runtime component.
    pub runtime_component_id: String,
    /// Accepted runtime versions.
    pub runtime_version_requirement: String,
    /// Declared language coverage.
    pub language_coverage: Vec<String>,
    /// Estimated installed model bytes.
    pub estimated_disk_bytes: u64,
    /// Estimated peak RAM bytes.
    pub estimated_ram_bytes: u64,
}

/// Opaque identity of one signed installation disclosure.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstallationOfferId(String);

impl InstallationOfferId {
    /// Parses a non-empty opaque offer identity received from a transport.
    ///
    /// # Errors
    ///
    /// Returns [`SemanticComponentError::ConsentRequired`] for an empty value.
    pub fn new(value: impl Into<String>) -> Result<Self, SemanticComponentError> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(SemanticComponentError::ConsentRequired);
        }
        Ok(Self(value))
    }

    /// Returns the opaque offer identity.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One component disclosed by a signed catalog before consent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticComponentDisclosure {
    /// Signed artifact identifier.
    pub artifact_id: String,
    /// Logical component identifier.
    pub component_id: String,
    /// Component role.
    pub kind: SemanticComponentKind,
    /// Exact model identity for model packages.
    pub model: Option<SemanticModelIdentity>,
    /// Exact signed component version.
    pub version: String,
    /// License displayed before consent.
    pub license: SemanticLicense,
    /// Compressed download bytes.
    pub download_bytes: u64,
    /// Estimated installed bytes.
    pub estimated_installed_bytes: u64,
    /// Estimated peak RAM bytes.
    pub estimated_ram_bytes: u64,
}

/// Complete first-install disclosure backed by one verified signed catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticInstallationOffer {
    id: InstallationOfferId,
    /// Immutable signed catalog revision.
    pub catalog_revision: String,
    /// Selected abstract profile.
    pub profile: SemanticProfile,
    /// Exact model revision resolved by that catalog.
    pub resolved_model: SemanticModelIdentity,
    /// Worker, runtime, and model disclosures.
    pub components: Vec<SemanticComponentDisclosure>,
    /// Whether embedding inference and semantic data remain on this device.
    pub embeddings_stay_local: bool,
    /// Stable local-only privacy disclosure.
    pub local_only_disclosure: String,
    /// Proposed semantic-data root.
    pub data_root: PathBuf,
    /// Free bytes reserved beyond installed-size estimates.
    pub minimum_free_space_reserve_bytes: u64,
}

impl SemanticInstallationOffer {
    /// Returns the opaque identity of this reviewed disclosure.
    #[must_use]
    pub const fn id(&self) -> &InstallationOfferId {
        &self.id
    }

    /// Converts this reviewed disclosure into explicit installation consent.
    #[must_use]
    pub fn consent(self) -> SemanticInstallationConsent {
        SemanticInstallationConsent { offer_id: self.id }
    }
}

/// Proof that one previously returned installation offer was explicitly accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticInstallationConsent {
    offer_id: InstallationOfferId,
}

impl SemanticInstallationConsent {
    /// Records explicit acceptance of a previously displayed offer identity.
    ///
    /// Capabilities still reject identities that were not issued by that
    /// specific live capability instance.
    #[must_use]
    pub const fn accept(offer_id: InstallationOfferId) -> Self {
        Self { offer_id }
    }
}

/// Successful install-or-enable result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticInstallReceipt {
    /// Signed artifacts installed or verified as already installed.
    pub installed_artifact_ids: Vec<String>,
}

/// Request to apply the newest compatible signed worker patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticWorkerPatchRequest {
    /// Logical installed worker component.
    pub component_id: String,
}

/// Required handling of remaining indexes during component uninstall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticIndexRetentionDecision {
    /// Retain remaining index data for a later reinstall.
    Retain,
    /// Delete remaining extracted, vector, and embedding-cache data.
    Delete,
}

/// Successful component uninstall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticUninstallReceipt {
    /// Explicit decision applied to remaining index data.
    pub index_decision: SemanticIndexRetentionDecision,
    /// Active and rollback component records removed.
    pub removed_component_count: u64,
}

/// Expected or removed enrolment-derived records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticIndexRecordCounts {
    /// Index records and enrolment metadata.
    pub index_records: u64,
    /// Extracted content files.
    pub extracted_files: u64,
    /// Zvec vectors.
    pub zvec_vectors: u64,
    /// Embedding-cache records.
    pub cache_entries: u64,
    /// Saved-conversation evidence records.
    pub conversation_evidence: u64,
}

/// Explicit request to remove every record derived from one enrolment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveSemanticIndexRequest {
    /// Opaque enrolment identity.
    pub enrolment_id: String,
    /// Expected counts that must all be met.
    pub expected: SemanticIndexRecordCounts,
}

/// Opaque identity of one live, backend-generated index-removal plan.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SemanticIndexRemovalPlanId(String);

impl SemanticIndexRemovalPlanId {
    /// Reconstructs an opaque plan identity at a transport boundary.
    ///
    /// # Errors
    ///
    /// Returns a removal error for an empty token.
    pub fn new(value: impl Into<String>) -> Result<Self, SemanticComponentError> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err(SemanticComponentError::IndexRemoval {
                message: "index removal confirmation token is empty".to_owned(),
            });
        }
        Ok(Self(value))
    }

    /// Returns the opaque plan identity.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Authoritative deletion inventory awaiting explicit confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticIndexRemovalPlan {
    id: SemanticIndexRemovalPlanId,
    /// Opaque enrolment identity.
    pub enrolment_id: String,
    /// Authoritative records that will be deleted in every category.
    pub expected: SemanticIndexRecordCounts,
}

impl SemanticIndexRemovalPlan {
    /// Returns the opaque confirmation identity.
    #[must_use]
    pub const fn id(&self) -> &SemanticIndexRemovalPlanId {
        &self.id
    }

    /// Confirms this exact authoritative inventory.
    #[must_use]
    pub fn confirm(self) -> SemanticIndexRemovalConfirmation {
        SemanticIndexRemovalConfirmation { plan_id: self.id }
    }
}

/// Proof of consent to one live authoritative index-removal plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticIndexRemovalConfirmation {
    plan_id: SemanticIndexRemovalPlanId,
}

impl SemanticIndexRemovalConfirmation {
    /// Reconstructs explicit confirmation of a previously returned plan.
    #[must_use]
    pub const fn confirm(plan_id: SemanticIndexRemovalPlanId) -> Self {
        Self { plan_id }
    }
}

/// Verified enrolment-derived data removal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticIndexRemovalReceipt {
    /// Opaque removed enrolment identity.
    pub enrolment_id: String,
    /// Actual records removed by category.
    pub deleted: SemanticIndexRecordCounts,
    /// Always true for a successful removal.
    pub conversation_evidence_deleted: bool,
}

/// Successful verified semantic-data root move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticDataMoveReceipt {
    /// Retained source root.
    pub source: PathBuf,
    /// New active root.
    pub destination: PathBuf,
    /// Files independently verified.
    pub verified_file_count: u64,
    /// Bytes independently verified.
    pub verified_bytes: u64,
}

/// Raw expert-mode metadata for a local model file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticLocalModelImportRequest {
    /// Existing local model package.
    pub source_path: PathBuf,
    /// Opaque model identifier.
    pub model_id: String,
    /// Exact immutable upstream revision.
    pub upstream_revision: String,
    /// SPDX license expression.
    pub license_spdx: String,
    /// Human-readable license notice.
    pub license_notice: String,
    /// Exact tokenizer identifier.
    pub tokenizer: String,
    /// Embedding dimensions.
    pub dimensions: u32,
    /// Required normalization metadata.
    pub normalization: Option<SemanticEmbeddingNormalization>,
    /// Required logical runtime component.
    pub runtime_component_id: String,
    /// Accepted runtime semantic versions.
    pub runtime_version_requirement: String,
    /// Declared language coverage.
    pub language_coverage: Vec<String>,
    /// Estimated installed disk bytes.
    pub estimated_disk_bytes: u64,
    /// Estimated peak RAM bytes.
    pub estimated_ram_bytes: u64,
}

/// Why an explicit full reindex is required.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticModelMigrationReason {
    /// The model identity or embedding contract changes.
    ModelChanged,
    /// The stored index schema changes.
    SchemaChanged {
        /// Existing schema version.
        from_version: u32,
        /// Replacement schema version.
        to_version: u32,
    },
}

/// Confirmation-gated model migration plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticModelMigrationPlan {
    id: SemanticModelMigrationId,
    /// Current selection captured by the plan.
    pub from: Option<SemanticModelSelection>,
    /// Exact target selection.
    pub target: SemanticModelSelection,
    /// Estimated full-reindex work.
    pub estimate: SemanticReindexEstimate,
    /// Why full reindexing is mandatory.
    pub reason: SemanticModelMigrationReason,
}

impl SemanticModelMigrationPlan {
    /// Returns the opaque plan identity.
    #[must_use]
    pub const fn id(&self) -> &SemanticModelMigrationId {
        &self.id
    }

    /// Reports that activation requires explicit confirmation.
    #[must_use]
    pub const fn requires_confirmation(&self) -> bool {
        true
    }

    /// Reports that all embeddings must be rebuilt.
    #[must_use]
    pub const fn is_full_reindex(&self) -> bool {
        true
    }

    /// Reports that durable checkpoints can resume the work.
    #[must_use]
    pub const fn is_resumable(&self) -> bool {
        true
    }

    /// Converts this reviewed plan into explicit confirmation.
    #[must_use]
    pub fn confirm(self) -> SemanticModelMigrationConfirmation {
        SemanticModelMigrationConfirmation {
            migration_id: self.id,
        }
    }
}

/// Proof that one returned migration plan was explicitly confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticModelMigrationConfirmation {
    migration_id: SemanticModelMigrationId,
}

impl SemanticModelMigrationConfirmation {
    /// Records explicit confirmation of a previously displayed plan identity.
    ///
    /// Capabilities reject identities that do not refer to one of their live
    /// plans.
    #[must_use]
    pub const fn confirm(migration_id: SemanticModelMigrationId) -> Self {
        Self { migration_id }
    }
}

/// Durable full-reindex checkpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticModelMigrationCheckpoint {
    /// Migration being advanced.
    pub migration_id: SemanticModelMigrationId,
    /// Completely reindexed documents.
    pub completed_documents: u64,
    /// Opaque resume cursor.
    pub resume_cursor: Option<String>,
}

/// Required expert local-model metadata field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticModelImportField {
    /// Local package path.
    SourcePath,
    /// Model identifier.
    ModelId,
    /// Immutable upstream revision.
    UpstreamRevision,
    /// License information.
    License,
    /// Tokenizer identity.
    Tokenizer,
    /// Embedding dimensions.
    Dimensions,
    /// Embedding normalization.
    Normalization,
    /// Runtime compatibility.
    RuntimeCompatibility,
    /// Language coverage.
    LanguageCoverage,
    /// Installed-size estimate.
    EstimatedDiskBytes,
    /// Peak-RAM estimate.
    EstimatedRamBytes,
}

/// Actionable semantic component lifecycle failure.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SemanticComponentError {
    /// No semantic component implementation was configured.
    #[error("semantic component capability is unavailable")]
    Unavailable,
    /// The active authority cannot perform a mutation.
    #[error("{authority:?} authority cannot perform {operation:?}")]
    AuthorityDenied {
        /// Read-only or unavailable authority.
        authority: SemanticComponentAuthority,
        /// Rejected explicit operation.
        operation: SemanticComponentOperation,
    },
    /// An install request was not derived from a live reviewed offer.
    #[error("installation requires explicit consent to a live offer")]
    ConsentRequired,
    /// An expert local model omitted or invalidated required metadata.
    #[error("local model metadata field {field:?} is invalid")]
    InvalidLocalModelMetadata {
        /// Invalid field.
        field: SemanticModelImportField,
    },
    /// An operation is not valid in the current lifecycle state.
    #[error("{operation:?} is not valid while semantic components are {lifecycle}")]
    InvalidLifecycle {
        /// Rejected operation.
        operation: SemanticComponentOperation,
        /// Current lifecycle description.
        lifecycle: String,
    },
    /// An enrolment identity was empty or unsafe.
    #[error("semantic enrolment identifier is invalid")]
    InvalidEnrolment,
    /// A migration confirmation or checkpoint did not identify a live plan.
    #[error("model migration plan is stale or unknown")]
    InvalidMigrationPlan,
    /// A checkpoint regressed or exceeded the disclosed estimate.
    #[error("invalid model migration progress {completed_documents} of {total_documents}")]
    InvalidMigrationProgress {
        /// Rejected completed document count.
        completed_documents: u64,
        /// Disclosed total document estimate.
        total_documents: u64,
    },
    /// The current distribution prohibits runtime-downloaded executable code.
    #[error("this distribution prohibits downloading executable semantic components")]
    ExecutableDownloadProhibited,
    /// Signed catalog lookup or compatibility validation failed.
    #[error("semantic component catalog error: {message}")]
    Catalog {
        /// Actionable catalog diagnostic.
        message: String,
    },
    /// Available storage cannot satisfy the estimate plus reserve.
    #[error(
        "insufficient free space: {available_bytes} available, {required_bytes} required including {reserve_bytes} reserve"
    )]
    InsufficientSpace {
        /// Available bytes.
        available_bytes: u64,
        /// Required installed bytes plus reserve.
        required_bytes: u64,
        /// Explicit reserve included in the requirement.
        reserve_bytes: u64,
    },
    /// A resumable artifact download was interrupted.
    #[error("download of `{artifact_id}` was interrupted: {message}")]
    DownloadInterrupted {
        /// Signed artifact identity.
        artifact_id: String,
        /// Source diagnostic.
        message: String,
    },
    /// Downloaded or installed bytes failed signed integrity validation.
    #[error("artifact `{artifact_id}` failed integrity validation")]
    ArtifactVerificationFailed {
        /// Rejected signed artifact.
        artifact_id: String,
    },
    /// A verified component could not be activated.
    #[error("artifact `{artifact_id}` could not be activated: {message}")]
    ActivationFailed {
        /// Rejected signed artifact.
        artifact_id: String,
        /// Activation diagnostic.
        message: String,
    },
    /// Free-space probing failed before installation.
    #[error("semantic component free-space probe failed: {message}")]
    FreeSpaceProbe {
        /// Probe diagnostic.
        message: String,
    },
    /// Durable component state could not be loaded or persisted.
    #[error("semantic component state error: {message}")]
    State {
        /// State diagnostic.
        message: String,
    },
    /// Component filesystem work failed.
    #[error("semantic component filesystem error: {message}")]
    Filesystem {
        /// Filesystem diagnostic.
        message: String,
    },
    /// Indexing could not be paused or resumed.
    #[error("semantic indexing lifecycle error: {message}")]
    Indexing {
        /// Indexing diagnostic.
        message: String,
    },
    /// Enrolment-derived deletion failed.
    #[error("semantic index removal failed: {message}")]
    IndexRemoval {
        /// Removal diagnostic.
        message: String,
    },
    /// Data-root migration failed before its verified switch.
    #[error("semantic data migration failed: {message}")]
    DataMigration {
        /// Migration diagnostic.
        message: String,
    },
    /// A blocking filesystem task could not complete.
    #[error("semantic component blocking task failed: {message}")]
    BlockingTaskFailed {
        /// Join failure diagnostic.
        message: String,
    },
    /// Aggregate disk usage overflowed its representation.
    #[error("semantic component disk usage overflowed")]
    DiskUseOverflow,
}
