//! The `FileManagerService` facade (specification §7).

mod agent_friction;
mod agent_learned_rules;
mod agent_lessons;
mod agent_rewind;
mod automation;
mod automation_rules;
mod build;
mod calculator;
mod cases;
mod chat;
mod concept_records;
mod connections;
mod encrypted_folders;
mod faces;
mod files;
mod git;
mod headless;
mod images;
mod inspection;
mod knowledge;
mod labelling;
mod lan;
mod llm;
mod mcp_servers;
mod name_index;
mod notes;
mod operations;
mod photos;
mod platform;
mod plugins;
mod search;
mod semantic;
mod semantic_components;
mod semantic_indexing;
mod semantic_ocr;
mod settings;
mod settings_bundle;
mod stance;
mod terminal_assist;
mod theme_gaps;
mod vault;
mod video;
mod volume_sets;
mod watched_folders;
mod workspaces;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fm_archive::ArchiveFileSystemProvider;
use fm_checksum::{ChecksumEngine, ChecksumResultsStore, DuplicateResultsStore};
use fm_comparison::{ComparisonEngine, ComparisonResultsStore};
use fm_connections::{ConnectionService, JsonFileConnectionRepository};
use fm_credentials::{CredentialStorageKind, CredentialStore, SessionCredentialStore};
use fm_domain::OperationId;
use fm_domain::{ActionId, DirectorySnapshot, EntryMetadata, Location, PaneId};
use fm_events::{
    BackendEventPayload, EventAudience, EventBus, NotificationLevelPayload, NotificationPayload,
};
use fm_operations::journal::{FileOperationJournal, OperationJournal};
use fm_operations::{Scheduler, SchedulerError};
use fm_platform::PlatformAdapter;
use fm_plugin_runtime::{PluginDiscovery, PluginRuntime};
use fm_search::{SearchEngine, SearchFileSystemProvider, SearchResultsStore};
use fm_search_acceleration::ChainedSearchAccelerator;
use fm_settings::{Settings, SettingsError, SettingsStore};
use fm_transport_dto::{
    ActionDescriptorDto, ActionResultDto, ApplicationUninstallCandidateDto,
    ApplySyncPlanRequestDto, ApplySyncPlanResponseDto, ArchiveSummaryRequestDto,
    ArchiveSummaryResponseDto, ChecksumFileDto, ChecksumPageDto, ComparisonPageDto,
    ConflictResolutionDto, ConnectionDto, CreateConnectionRequestDto, CredentialStorageDto,
    DeleteLlmProfileRequestDto, DeleteRagConversationRequestDto, DirectorySnapshotDto,
    DiscoverApplicationUninstallCandidatesRequestDto,
    DiscoverApplicationUninstallCandidatesResponseDto, DuplicatePageDto, EntryMetadataRequest,
    FinderTagsDto, GenerateRagAnswerRequestDto, GenerateRagAnswerResponseDto,
    GenerateSyncPlanRequestDto, GetFileGitHistoryRequestDto, GetFileGitHistoryResponseDto,
    InterruptedTransfersDto, InvokeActionRequestDto, LinkOptionsDto, LinkOptionsRequestDto,
    ListDirectoryRequest, LlmEndpointLocalityDto, LlmModelLimitsDto, LlmProfileDto,
    LlmProfileExportDto, LlmProfilePresetDto, LlmProfileTestResultDto, LlmRoleDto, LlmRolesDto,
    NavigateRequest, OperationDto, PluginDescriptorDto, PluginLogEntryDto, PreviewRagRequestDto,
    RagPreviewDto, RagScopeDto, ReadFileRangeRequestDto, ReadFileRangeResponseDto,
    RemoveApplicationDockIconRequestDto, RemoveApplicationDockIconResponseDto,
    RenderChecksumFileRequestDto, ResolveOperationConflictRequestDto, ResolveRagCitationRequestDto,
    ResolvedRagCitationDto, RuntimeCapabilitiesDto, RuntimeKindDto, SaveLlmProfileRequestDto,
    SaveLlmRoleRequestDto, SaveRagConversationRequestDto, SavedRagConversationDto,
    SearchInFileRequestDto, SearchInFileResponseDto, SetDirectoryWatchesRequest,
    SetPaneActivityRequest, SettingsDto, SpotlightCommentDto, StartChecksumRequestDto,
    StartChecksumResponseDto, StartComparisonRequestDto, StartComparisonResponseDto,
    StartDuplicateScanRequestDto, StartDuplicateScanResponseDto, StartOperationRequestDto,
    StartSearchRequestDto, StartSearchResponseDto, SyncPlanDto, ToolbarLayoutDto,
    UpdateConnectionRequestDto, VerificationReportDto, VerifyChecksumFileRequestDto,
    WorkspaceCommandDto, WorkspaceDto, WorkspaceSummaryDto,
};
use fm_vfs::ProviderRegistry;
use fm_vfs_local::LocalFileSystemProvider;
use uuid::Uuid;

use crate::DirectoryService;
use crate::agent::llm_profiles::{LlmHostPolicy, LlmProfileService};
use crate::agent::llm_profiles::{
    disposition_from_dto, draft_from_dto, locality_to_dto, model_limits_to_dto,
    preset_to_profile_dto, profile_to_dto, profile_to_export_dto, role_from_dto,
    role_input_from_dto, test_result_to_dto,
};
use crate::document_conversion::DocumentConversionService;
use crate::document_summary::{
    DocumentSummaryCapability, DocumentSummaryCoordinator, SummaryContext,
    UnavailableDocumentSummaryCapability,
};
use crate::error::ApplicationError;
use crate::files::disk_usage_coordinator::DiskUsageCoordinator;
use crate::files::file_diff::FileDiffService;
use crate::files::file_editor::FileEditorService;
use crate::files::search_comparison_coordinator::SearchComparisonCoordinator;
use crate::knowledge_release::KnowledgeReleaseAccess;
use crate::knowledge_search::{
    KnowledgeRetrievalCapability, UnavailableKnowledgeRetrievalCapability,
};
use crate::knowledge_service::KnowledgeService;
use crate::media::cancellable_requests::CancellableRequests;
use crate::media::content_streaming;
use crate::media::docx_preview::DocxPreviewService;
use crate::media::pptx_preview::PptxPreviewService;
use crate::media::rendition::RenditionService;
use crate::media::sqlite_view::SqliteViewService;
use crate::media::structured_view::StructuredViewService;
use crate::media::thumbnails::ThumbnailService;
use crate::operations::checksum_coordinator::ChecksumCoordinator;
use crate::operations::operation_history::{ApplicationOperationObserver, OperationHistory};
use crate::operations::operation_planner::OperationPlanner;
use crate::operations::operations_coordinator::OperationsCoordinator;
use crate::operations::operations_coordinator::map_scheduler_error;
use crate::rag::{
    RagCoordinator, RagRetrievalCapability, SemanticRagRetrievalCapability,
    UnavailableRagRetrievalCapability,
};
use crate::remote::connection_facade::ConnectionFacade;
use crate::remote::remote_terminal::RemoteTerminalService;
use crate::semantic::{
    DocumentIngestion, SemanticCapability, SemanticError, SemanticHealth, SemanticIngestionJob,
    SemanticJobId, SemanticOperationId, SemanticProgressEvent, SemanticQuery, SemanticScope,
    SemanticSearchResult, SemanticService,
};
use crate::semantic_components::{
    AdministratorProvisionedSemanticComponentCapability, FakeSemanticComponentCapability,
    RemoveSemanticIndexRequest, SemanticComponentCapabilities, SemanticComponentCapability,
    SemanticComponentError, SemanticComponentOperation, SemanticComponentService,
    SemanticComponentStatus, SemanticDataMoveReceipt, SemanticIndexRemovalConfirmation,
    SemanticIndexRemovalPlan, SemanticIndexRemovalReceipt, SemanticIndexRetentionDecision,
    SemanticInstallReceipt, SemanticInstallationConsent, SemanticInstallationOffer,
    SemanticLocalModelImportRequest, SemanticModelMigrationCheckpoint,
    SemanticModelMigrationConfirmation, SemanticModelMigrationId, SemanticModelMigrationPlan,
    SemanticModelMigrationProgress, SemanticModelProfile, SemanticModelSelection, SemanticProfile,
    SemanticReindexEstimate, SemanticUninstallReceipt, SemanticWorkerPatchRequest,
};
use crate::semantic_indexing::{
    SemanticIndexingError, SemanticIndexingReport, SemanticIndexingService,
};
use crate::semantic_library::SemanticLibraryComposition;
use crate::semantic_library::{
    SemanticAccessContext, SemanticEnrolmentPreview, SemanticExclusionPlan, SemanticFeedCandidate,
    SemanticFolderContext, SemanticFolderStatus, SemanticLibraryCapabilities, SemanticLibraryError,
    SemanticLibraryOperation, SemanticLibraryService, SemanticLibraryStatus,
    SemanticWorkerFeedPlan,
};
use crate::semantic_ocr::{
    OcrPolicyStore, OcrRemediationJob, OcrRemediationJobId, OcrRemediationScope,
    SemanticOcrCoordinator, SemanticOcrError, SemanticOcrService, SemanticOcrStatus,
    UnavailableOcrExecutableProbe,
};
use crate::service_config::ServiceConfig;
use crate::settings::action::ActionRegistry;
use crate::settings::action_invoker::ActionInvoker;
use crate::settings::platform_mapping::{
    self, action_capabilities_for_runtime, discover_system_locations, discover_volumes,
    map_platform_error, runtime_capabilities_dto, runtime_capabilities_dto_with_semantic,
    volume_capacity,
};
use crate::settings::plugin_manager::PluginManager;
use crate::settings::settings_mapping::{settings_from_dto, settings_to_dto};
use crate::workspace::{JsonFileWorkspaceRepository, WorkspaceService, WorkspaceSummary};
use sendril_llm::ReqwestLlmProbeTransport;

/// How often allowed OCR looks for newly reported scanned PDFs.
const AUTOMATIC_OCR_INTERVAL: Duration = Duration::from_secs(30);
/// The percent-decoded last path segment of a location URI, without query or fragment.
fn file_name_from_uri(uri: &str) -> String {
    let path = uri.split(['?', '#']).next().unwrap_or(uri);
    let segment = path.rsplit('/').next().unwrap_or_default();
    percent_encoding::percent_decode_str(segment)
        .decode_utf8_lossy()
        .into_owned()
}

/// Lowercase extension of `name`; a leading-dot name such as `.torrent` has none (matching the
/// frontend's routing).
fn file_extension(name: &str) -> String {
    match name.rfind('.') {
        Some(index) if index > 0 => name[index + 1..].to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Central application service that every host (Axum, Tauri, CLI) calls into.
///
/// Only the capabilities needed by the current milestone are implemented; the
/// remaining fields from the specification's example facade (directories,
/// operations, actions, plugins, events) are added incrementally as their
/// crates land, rather than stubbed out ahead of time.
///
/// Holds a concrete [`WorkspaceService<JsonFileWorkspaceRepository>`] rather
/// than being generic over the repository type: making this facade generic
/// would propagate a type parameter into every host's `AppState`, for no
/// benefit since every host uses the same JSON-file-backed repository.
pub struct FileManagerService {
    name_indexes: Arc<fm_name_index::NameIndexes>,
    runtime: RuntimeKindDto,
    fresh_install: bool,
    /// The credential store, kept to report where secrets live (task 0522): a lazily connected
    /// store may only learn that at its first use, so this is read when asked, not at startup.
    credentials: Arc<dyn CredentialStore>,
    platform: Arc<dyn PlatformAdapter>,
    workspaces: WorkspaceService<JsonFileWorkspaceRepository>,
    connections: ConnectionFacade,
    llm_profiles: LlmProfileService,
    file_assistant: crate::agent::file_assistant::FileAssistantService,
    chat: crate::agent::chat::ChatService,
    terminal_sessions: crate::agent::terminal_assist::Sessions,
    /// File changes waiting for the person's answer, for the chat and the terminal (task 0371).
    file_approvals: crate::agent::agent_host::ApprovalBroker,
    /// The background processes the assistants started (task 0392), stopped with the service.
    agent_processes: crate::agent::agent_host::ProcessTable,
    /// What each conversation and terminal session remembers between requests: todo list,
    /// checkpoints, token count and tool limit (task 0401).
    agent_ledger: crate::agent::agent_host::ConversationLedger,
    /// How the assistants' tool calls go, counted per tool (task 0408).
    agent_friction: crate::agent::friction::FrictionStats,
    agent_learned_rules: crate::agent::learned_rules::LearnedRules,
    /// The lessons the assistants learn and are given as hints (task 0410).
    agent_lessons: Arc<crate::agent::lessons::Lessons>,
    /// What the person allowed for the file changes of each chat conversation (task 0371).
    chat_grants: crate::agent::agent_host::ConversationGrants,
    /// The MCP servers of the agent and their tools (task 0370).
    mcp: Arc<crate::agent::mcp::McpManager>,
    /// Skill headers remembered between agent requests (task 0339).
    skill_index: Arc<sendril_agent::SkillIndex>,
    notes: crate::agent::notes::NotesService,
    /// The person's own encrypted vault (task 0555).
    vault: crate::vault::VaultService,
    /// Cryptomator vaults opened as locations (task 0535).
    encrypted_folders: crate::encrypted_folders::EncryptedFolderService,
    chat_conversations: crate::agent::chat_conversations::ChatConversationService,
    image_prompts: crate::agent::image_prompts::ImagePromptService,
    toolbar_layout: crate::settings::toolbar_layout::ToolbarLayoutService,
    image_generation: crate::agent::image_generation::ImageGenerationService,
    onedrive: crate::remote::onedrive::OneDriveAuthorizationService<JsonFileConnectionRepository>,
    remote_terminals: RemoteTerminalService,
    /// Archive passwords kept in the credential store on request (task 0498).
    archive_passwords: crate::files::archive_passwords::RememberedArchivePasswords,
    /// Servers found on the local network (task 0541).
    network: crate::remote::network_service::NetworkDiscoveryService,
    /// Questions SSH servers ask while logging in (keyboard-interactive, task 0505).
    ssh_prompts: Arc<crate::remote::ssh_prompts::SshPromptBroker>,
    directories: DirectoryService,
    editor: FileEditorService,
    file_diff: FileDiffService,
    docx_preview: DocxPreviewService,
    document_conversion: DocumentConversionService,
    document_summaries: DocumentSummaryCoordinator,
    corpus_themes: crate::corpus_themes::CorpusThemeCoordinator,
    knowledge: KnowledgeService,
    knowledge_release: KnowledgeReleaseAccess,
    rag: RagCoordinator,
    rag_operations: crate::semantic_host::rag_operations::RagOperations,
    semantic_indexing_policy: crate::SemanticIndexingPolicy,
    vocabularies: crate::semantic_vocabulary::VocabularyCatalog,
    stance: crate::stance::StanceService,
    cases: crate::cases::CaseStore,
    labelling: crate::labelling::LabellingService,
    pptx_preview: PptxPreviewService,
    structured_view: StructuredViewService,
    sqlite_view: SqliteViewService,
    providers: ProviderRegistry,
    /// What assistants and other model-fed features read through: no vaults.
    model_files: ProviderRegistry,
    archive_provider: Arc<ArchiveFileSystemProvider>,
    events: EventBus,
    cleanup_jobs: crate::files::watched_folders::CleanupJobs,
    settings_store: SettingsStore,
    settings: Arc<Mutex<Settings>>,
    plugin_manager: PluginManager,
    operations: Arc<OperationsCoordinator>,
    automation: Arc<crate::automation::AutomationCoordinator>,
    rules: Arc<crate::automation::RuleEngine>,
    lan: crate::remote::lan_transfer::LanTransferService,
    folder_filing: Arc<crate::files::folder_filing::FolderFiling>,
    transfer_recovery: crate::operations::transfer_recovery::TransferRecoveryCoordinator,
    action_invoker: ActionInvoker,
    search_comparison: SearchComparisonCoordinator,
    file_tags: Arc<crate::files::file_tags::FileTagStore>,
    checksums: ChecksumCoordinator,
    music_duplicates: crate::files::music_duplicates::MusicDuplicateCoordinator,
    link_doctor: crate::files::link_doctor::LinkDoctorCoordinator,
    snapshots: crate::files::snapshots::SnapshotCoordinator,
    map_tiles: crate::media::map_tiles::MapTileService,
    geocoder: crate::media::geocode::GeocodeService,
    disk_usage: DiskUsageCoordinator,
    saved_scans: crate::files::disk_usage_saved::SavedScans,
    thumbnails: ThumbnailService,
    video: crate::media::video::VideoService,
    renditions: RenditionService,
    /// Thumbnail requests a desktop window may still cancel.
    thumbnail_requests: CancellableRequests,
    semantic: SemanticService,
    semantic_indexing: Arc<SemanticIndexingService>,
    semantic_ocr: SemanticOcrCoordinator,
    semantic_components: Arc<SemanticComponentService>,
    semantic_library: SemanticLibraryComposition,
    photos: Arc<crate::photos::capability::PhotoComposition>,
    file_changes: Arc<crate::operations::file_changes::FileChangeHub>,
    photo_data_root: Option<std::path::PathBuf>,
    /// Fetches face model files (task 0427); `None` means HTTPS.
    face_model_downloader: Option<Arc<dyn crate::photos::faces::component::FaceModelDownloader>>,
}

/// Maps a credential store's storage kind to the DTO the connections UI shows.
pub(crate) fn credential_storage_dto(kind: CredentialStorageKind) -> CredentialStorageDto {
    match kind {
        CredentialStorageKind::Keychain => CredentialStorageDto::Keychain,
        CredentialStorageKind::CredentialManager => CredentialStorageDto::CredentialManager,
        CredentialStorageKind::SecretService => CredentialStorageDto::SecretService,
        CredentialStorageKind::EncryptedFile => CredentialStorageDto::EncryptedFile,
        CredentialStorageKind::Session => CredentialStorageDto::Session,
    }
}

impl FileManagerService {
    /// Lets a server host browse the network (`--enable-discovery`, task 0541); the desktop host
    /// always may. Browsing still starts only when the person turns the setting on.
    pub fn allow_network_discovery(&self) {
        self.network.allow();
    }

    /// The servers found on the local network, starting or stopping the browse to match the
    /// `networkDiscoveryEnabled` setting.
    pub fn network_hosts(&self) -> fm_transport_dto::NetworkHostsDto {
        let enabled = self
            .settings
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .network_discovery_enabled;
        self.network.hosts(enabled)
    }

    /// Opens a listed SMB host in the operating system's file browser, which mounts it.
    pub async fn mount_network_host(&self, host: &str) -> Result<(), ApplicationError> {
        let command = self
            .network
            .mount_command(host)
            .ok_or_else(|| ApplicationError::InvalidRequest("unknown network host".to_owned()))?;
        let status = tokio::process::Command::new(command.program)
            .args(&command.args)
            .status()
            .await
            .map_err(|_| ApplicationError::ProviderUnavailable)?;
        // `explorer` exits 1 even when it opens the window.
        if status.success() || cfg!(windows) {
            Ok(())
        } else {
            Err(ApplicationError::ProviderUnavailable)
        }
    }

    /// Discovers OS-managed locations and maps their native paths to the existing local provider.
    pub async fn system_locations(
        &self,
    ) -> Result<Vec<fm_transport_dto::SystemLocationDto>, ApplicationError> {
        discover_system_locations(Arc::clone(&self.platform)).await
    }

    /// Discovers currently mounted local/removable/disk-image volumes (task
    /// 0144) and maps their native paths to the existing local provider.
    pub async fn volumes(&self) -> Result<Vec<fm_transport_dto::VolumeDto>, ApplicationError> {
        discover_volumes(Arc::clone(&self.platform)).await
    }

    /// Returns a reference to the platform adapter, for platform-specific
    /// operations like native menu installation (task 0131, Windows).
    pub fn platform_adapter(&self) -> Arc<dyn PlatformAdapter> {
        Arc::clone(&self.platform)
    }

    /// Returns the current user's home directory as a native path, or `None` if it cannot be
    /// determined. Lets the frontend expand a leading `~` typed into an address bar, mirroring
    /// the `~` convention `ssh.rs` already honors for SFTP connection dialogs - the local
    /// filesystem provider otherwise has no such expansion at any layer.
    pub fn home_directory(&self) -> Option<String> {
        dirs::home_dir().map(|path| path.to_string_lossy().into_owned())
    }

    /// Expands a leading `%NAME%` environment reference (`%TEMP%\work`) typed into an address
    /// bar; any other text, or an unknown variable, comes back unchanged.
    #[must_use]
    pub fn expand_environment_path(&self, input: &str) -> String {
        crate::files::path_expansion::expand_leading_variable(input, |name| {
            std::env::var(name).ok()
        })
    }

    /// Builds a service for the given host runtime with the default (fallback)
    /// platform adapter, in-memory credential store and no native search
    /// acceleration. Hosts with real native integration use [`Self::from_config`].
    pub fn new(
        runtime: RuntimeKindDto,
        workspace_directory: impl Into<PathBuf>,
        settings_directory: impl Into<PathBuf>,
    ) -> Self {
        Self::from_config(ServiceConfig::new(
            runtime,
            workspace_directory,
            settings_directory,
        ))
    }

    /// Builds a service from an explicit [`ServiceConfig`]: the single place a host
    /// injects its event bus, platform adapter, credential store and native-search
    /// accelerator.
    pub fn from_config(config: ServiceConfig) -> Self {
        let ServiceConfig {
            runtime,
            workspace_directory,
            settings_directory,
            events,
            platform,
            credential_store,
            search_accelerator,
        } = config;
        // What the agents changed stays next to the settings, so a rewind survives a restart.
        let agent_ledger = crate::agent::agent_host::ConversationLedger::persisting_in(
            settings_directory.join("agent-checkpoints"),
        );
        let agent_friction =
            crate::agent::friction::FrictionStats::in_directory(&settings_directory);
        let agent_learned_rules =
            crate::agent::learned_rules::LearnedRules::in_directory(&settings_directory);
        let fresh_install =
            [&workspace_directory, &settings_directory]
                .into_iter()
                .all(|directory| match std::fs::read_dir(directory) {
                    Ok(mut entries) => entries.next().is_none(),
                    Err(error) => error.kind() == std::io::ErrorKind::NotFound,
                });
        let credentials: Arc<dyn CredentialStore> =
            Arc::new(SessionCredentialStore::new(credential_store));
        let settings_store = SettingsStore::new(&settings_directory);
        let settings = Arc::new(Mutex::new(build::load_settings(&settings_store, &events)));

        let providers = build::build_providers(&settings_directory, &credentials, &events);
        let connections = build::build_connections(
            &providers,
            &settings_directory,
            credentials.clone(),
            &events,
        );
        let remote_terminals = build::build_remote_terminals(
            &providers.ssh_connections,
            &providers.ssh_prompts,
            &settings_directory,
            &credentials,
        );
        let llm_profiles =
            build::build_llm_profiles(runtime, &settings_store, &credentials, &events);
        let stores = build::build_persisted_stores(&settings_store);
        let operations = build::build_operations(
            runtime,
            &providers.registry,
            &platform,
            &settings,
            &settings_directory,
            &events,
        );
        let semantic = build::build_semantic(
            &providers.model_files,
            &platform,
            &settings_directory,
            &events,
        );
        // Procyon's own index of the chosen folders answers first (task 0564).
        let name_indexes = Arc::new(fm_name_index::NameIndexes::open(
            settings_directory.join("name-index"),
        ));
        // On Windows the optional name service (task 0565) comes next; it answers only when
        // installed.
        let search_accelerator: Arc<dyn fm_search_acceleration::SearchAcceleration> =
            Arc::new(ChainedSearchAccelerator::new(vec![
                name_indexes.clone(),
                #[cfg(windows)]
                Arc::new(fm_name_index::ServiceAccelerator::default()),
                search_accelerator,
            ]));
        let scans = build::build_scans(
            &providers,
            search_accelerator,
            &semantic.semantic,
            &operations.file_tags,
            &events,
        );
        let (plugin_manager, action_invoker) = build::build_plugins_and_actions(
            &platform,
            runtime,
            &settings,
            &settings_store,
            &settings_directory,
            &events,
        );
        let registry = &providers.registry;
        let agent_lessons = Arc::new(crate::agent::lessons::Lessons::new(
            providers.model_files.clone(),
            settings.clone(),
            &settings_directory,
            Some(Arc::new(crate::agent::lessons::OwnedSideModel(
                llm_profiles.clone(),
            ))),
        ));
        let thumbnails = ThumbnailService::new(settings_directory.join("thumbnails"))
            .with_platform(Arc::clone(&platform));
        {
            let current = settings.lock().unwrap_or_else(|error| error.into_inner());
            thumbnails.configure(
                current.thumbnail_max_source_mib,
                current.thumbnail_cache_mib,
            );
        }
        let renditions = RenditionService::new(thumbnails.cache(), Arc::clone(&platform));
        let automation = Arc::new(crate::automation::AutomationCoordinator::new(
            crate::automation::RecipeStore::new(settings_directory.clone()),
            Arc::clone(&operations.operations),
            providers.registry.clone(),
        ));
        let rules = Arc::new(crate::automation::RuleEngine::new(
            crate::automation::RuleStore::new(settings_directory.clone()),
            Arc::clone(&automation),
            providers.registry.clone(),
            Arc::clone(&operations.operations),
            Arc::clone(&platform),
            Arc::clone(&operations.file_tags),
        ));
        let service = Self {
            name_indexes,
            runtime,
            fresh_install,
            credentials: credentials.clone(),
            workspaces: WorkspaceService::new(JsonFileWorkspaceRepository::new(
                workspace_directory,
            )),
            connections: ConnectionFacade::new(
                connections.service,
                providers.ssh_connections.clone(),
                connections.ssh_resolver,
            ),
            llm_profiles: llm_profiles.clone(),
            file_assistant: crate::agent::file_assistant::FileAssistantService::default(),
            chat: crate::agent::chat::ChatService::default(),
            terminal_sessions: crate::agent::terminal_assist::Sessions::persistent(
                settings_store
                    .directory()
                    .join(crate::agent::terminal_assist::SAVED_SESSIONS_DIRECTORY),
            ),
            file_approvals: crate::agent::agent_host::ApprovalBroker::default(),
            agent_processes: crate::agent::agent_host::ProcessTable::default(),
            agent_ledger,
            agent_friction,
            agent_learned_rules,
            agent_lessons,
            chat_grants: crate::agent::agent_host::ConversationGrants::default(),
            mcp: Arc::new(crate::agent::mcp::McpManager::new(credentials.clone())),
            skill_index: Arc::new(sendril_agent::SkillIndex::new()),
            chat_conversations: stores.chat_conversations,
            image_prompts: stores.image_prompts,
            toolbar_layout: stores.toolbar_layout,
            image_generation: crate::agent::image_generation::ImageGenerationService::new(),
            onedrive: connections.onedrive,
            remote_terminals,
            archive_passwords: crate::files::archive_passwords::RememberedArchivePasswords::new(
                credentials.clone(),
                &settings_directory,
            ),
            network: crate::remote::network_service::NetworkDiscoveryService::new(
                runtime != RuntimeKindDto::BrowserServer,
            ),
            ssh_prompts: Arc::clone(&providers.ssh_prompts),
            directories: operations.directories.clone(),
            editor: FileEditorService::new(registry.clone(), operations.audit_log_path),
            file_diff: FileDiffService::new(registry.clone()),
            docx_preview: DocxPreviewService::new(registry.clone()),
            document_conversion: DocumentConversionService::new(registry.clone()),
            document_summaries: DocumentSummaryCoordinator::new(Arc::new(
                UnavailableDocumentSummaryCapability,
            )),
            corpus_themes: crate::corpus_themes::CorpusThemeCoordinator::new(Arc::new(
                crate::corpus_themes::UnavailableCorpusThemeCapability,
            )),
            rag: RagCoordinator::new(Arc::new(UnavailableRagRetrievalCapability))
                .with_conversation_path(settings_directory.join("rag-conversations.json")),
            rag_operations: crate::semantic_host::rag_operations::RagOperations::default(),
            semantic_indexing_policy: crate::SemanticIndexingPolicy::default(),
            knowledge: KnowledgeService::new(Arc::new(UnavailableKnowledgeRetrievalCapability)),
            knowledge_release: KnowledgeReleaseAccess::from_build(),
            vocabularies: crate::semantic_vocabulary::VocabularyCatalog::in_directory(
                &settings_directory,
            ),
            labelling: crate::labelling::LabellingService::default(),
            cases: crate::cases::CaseStore::new(settings_directory.join("semantic-cases.json")),
            stance: crate::stance::StanceService::new(
                settings_directory.join("semantic-stance-verdicts.json"),
            ),
            pptx_preview: PptxPreviewService::new(registry.clone()),
            structured_view: StructuredViewService::new(registry.clone()),
            sqlite_view: SqliteViewService::new(registry.clone()),
            encrypted_folders: crate::encrypted_folders::EncryptedFolderService::new(
                &settings_directory,
                providers.vaults.clone(),
                credentials.clone(),
                events.clone(),
            ),
            vault: crate::vault::VaultService::new(
                &settings_directory,
                match runtime {
                    // As with notes, a server guesses no file on its host.
                    RuntimeKindDto::BrowserServer => None,
                    RuntimeKindDto::Tauri | RuntimeKindDto::Mock => dirs::document_dir()
                        .map(|documents| documents.join("procyon-vault.toml.age")),
                },
            ),
            notes: crate::agent::notes::NotesService::new(
                providers.model_files.clone(),
                settings.clone(),
                settings_store.clone(),
                match runtime {
                    // A server guesses no folder on its host; the person chooses one.
                    RuntimeKindDto::BrowserServer => None,
                    RuntimeKindDto::Tauri | RuntimeKindDto::Mock => {
                        crate::agent::notes::NotesService::desktop_suggested_root()
                    }
                },
            ),
            folder_filing: Arc::new(crate::files::folder_filing::FolderFiling::new(
                settings_store.clone(),
                providers.model_files.clone(),
                operations.directories,
                operations.operations.clone(),
                events.clone(),
                llm_profiles,
            )),
            archive_provider: providers.archive,
            providers: providers.registry.clone(),
            model_files: providers.model_files,
            cleanup_jobs: crate::files::watched_folders::CleanupJobs::default(),
            map_tiles: crate::media::map_tiles::MapTileService::new(settings.clone()),
            geocoder: crate::media::geocode::GeocodeService::new(settings.clone()),
            thumbnail_requests: CancellableRequests::default(),
            thumbnails,
            video: Default::default(),
            renditions,
            music_duplicates: crate::files::music_duplicates::MusicDuplicateCoordinator::default(),
            link_doctor: crate::files::link_doctor::LinkDoctorCoordinator::default(),
            snapshots: crate::files::snapshots::SnapshotCoordinator::default(),
            transfer_recovery: operations.transfer_recovery,
            automation,
            rules,
            lan: crate::remote::lan_transfer::LanTransferService::new(
                &settings_directory,
                Arc::clone(&operations.operations),
            ),
            operations: operations.operations,
            file_tags: operations.file_tags,
            search_comparison: scans.search_comparison,
            checksums: scans.checksums,
            disk_usage: scans.disk_usage,
            saved_scans: crate::files::disk_usage_saved::SavedScans::new(&settings_directory),
            plugin_manager,
            action_invoker,
            semantic: semantic.semantic,
            semantic_indexing: semantic.indexing,
            semantic_ocr: semantic.ocr,
            semantic_components: Arc::new(build::build_semantic_components(runtime)),
            semantic_library: SemanticLibraryComposition::new(runtime, settings_directory),
            photos: Arc::default(),
            file_changes: operations.file_changes,
            photo_data_root: None,
            face_model_downloader: None,
            settings_store,
            settings,
            platform,
            events,
        };
        service.register_photo_follower();
        service
    }

    /// Returns the shared backend event bus used by both host adapters.
    #[must_use]
    pub fn event_bus(&self) -> EventBus {
        self.events.clone()
    }
}

impl From<WorkspaceSummary> for WorkspaceSummaryDto {
    fn from(summary: WorkspaceSummary) -> Self {
        Self {
            id: summary.id.into(),
            name: summary.name,
            updated_at: summary.updated_at,
            revision: summary.revision,
            ephemeral: summary.ephemeral,
        }
    }
}

/// Opens the durable transfer journal beside settings (task 0299).
///
/// Jobs a previous process left queued or running are only logged here: deciding
/// whether to resume, restart or ask is task 0300, and their files stay in place
/// until then. A journal that cannot be opened degrades recovery, never startup.
fn open_transfer_journal(
    settings_directory: &Path,
) -> (
    Option<Arc<dyn OperationJournal>>,
    Vec<fm_operations::journal::RecoveredJob>,
) {
    match FileOperationJournal::open(settings_directory.join("transfer-journal")) {
        Ok((journal, recovery)) => {
            for job in &recovery.jobs {
                tracing::warn!(
                    operation = %job.intent.operation_id,
                    kind = ?job.intent.kind,
                    items = job.items.len(),
                    committed = job.items.iter().filter(|item| item.committed).count(),
                    damage = ?job.damage,
                    "transfer was interrupted by the previous shutdown"
                );
            }
            for file in &recovery.quarantined {
                tracing::warn!(
                    path = %file.path.display(),
                    reason = %file.reason,
                    "unreadable transfer journal set aside"
                );
            }
            (Some(Arc::new(journal)), recovery.jobs)
        }
        Err(error) => {
            tracing::warn!(%error, "transfer journal unavailable; interrupted transfers cannot be recovered");
            (None, Vec::new())
        }
    }
}

fn parse_interrupted_id(id: &str) -> Result<fm_domain::OperationId, ApplicationError> {
    id.parse()
        .map_err(|_| ApplicationError::InvalidRequest("invalid transfer id".into()))
}

fn with_transfer_journal(
    scheduler: Scheduler,
    journal: Option<Arc<dyn OperationJournal>>,
) -> Scheduler {
    match journal {
        Some(journal) => scheduler.with_journal(journal),
        None => scheduler,
    }
}

/// Whether the operator opted this server into reaching models on its own machine
/// (`PROCYON_LLM_ALLOW_LOOPBACK`, documented in the README). Only a clear yes is a yes: an empty
/// value, a misspelling or nothing at all leaves the loopback branch closed.
fn llm_loopback_opt_in(value: Option<&str>) -> bool {
    matches!(
        value
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_ascii_lowercase())
            .as_deref(),
        Some("1") | Some("true") | Some("yes") | Some("on")
    )
}

/// Which skill folders a chat may read: a desktop host's own, or only the followed folder's on a
/// server, which must not see the host's home folder (task 0377).
fn uninstall_candidate_dto(
    candidate: fm_platform::UninstallCandidate,
) -> Result<ApplicationUninstallCandidateDto, ApplicationError> {
    let location = Location::from_native_path(&candidate.path)
        .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))?;
    Ok(ApplicationUninstallCandidateDto {
        location: location.into(),
        size_bytes: candidate.size_bytes,
        removable: candidate.removable,
    })
}

fn chat_skill_scope(access: &SemanticAccessContext) -> crate::agent::agent_host::SkillScope {
    if matches!(access, SemanticAccessContext::Host) {
        crate::agent::agent_host::SkillScope::HostWide
    } else {
        crate::agent::agent_host::SkillScope::WorkingFolder
    }
}

#[cfg(test)]
mod notes_tests;
#[cfg(test)]
pub(crate) mod service_tests;
#[cfg(test)]
mod service_tests_1;
#[cfg(test)]
mod service_tests_2;
#[cfg(test)]
mod service_tests_3;
