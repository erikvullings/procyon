//! The `FileManagerService` facade (specification §7).

mod agent_rewind;
mod chat;
mod connections;
mod files;
mod images;
mod inspection;
mod knowledge;
mod llm;
mod mcp_servers;
mod notes;
mod operations;
mod platform;
mod plugins;
mod search;
mod semantic;
mod semantic_components;
mod semantic_indexing;
mod semantic_ocr;
mod settings;
mod terminal_assist;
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
use fm_credentials::{CredentialStore, SessionCredentialStore};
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
use fm_settings::{Settings, SettingsError, SettingsStore};
use fm_transport_dto::{
    ActionDescriptorDto, ActionResultDto, ApplicationUninstallCandidateDto,
    ApplySyncPlanRequestDto, ApplySyncPlanResponseDto, ArchiveSummaryRequestDto,
    ArchiveSummaryResponseDto, ChecksumFileDto, ChecksumPageDto, ComparisonPageDto,
    ConflictResolutionDto, ConnectionDto, CreateConnectionRequestDto, DeleteLlmProfileRequestDto,
    DeleteRagConversationRequestDto, DirectorySnapshotDto,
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
    SearchInFileRequestDto, SearchInFileResponseDto, SetPaneActivityRequest, SettingsDto,
    SpotlightCommentDto, StartChecksumRequestDto, StartChecksumResponseDto,
    StartComparisonRequestDto, StartComparisonResponseDto, StartDuplicateScanRequestDto,
    StartDuplicateScanResponseDto, StartOperationRequestDto, StartSearchRequestDto,
    StartSearchResponseDto, SyncPlanDto, ToolbarLayoutDto, UpdateConnectionRequestDto,
    VerificationReportDto, VerifyChecksumFileRequestDto, WorkspaceCommandDto, WorkspaceDto,
    WorkspaceSummaryDto,
};
use fm_vfs::ProviderRegistry;
use fm_vfs_local::LocalFileSystemProvider;
use uuid::Uuid;

use crate::DirectoryService;
use crate::action::ActionRegistry;
use crate::action_invoker::ActionInvoker;
use crate::checksum_coordinator::ChecksumCoordinator;
use crate::connection_facade::ConnectionFacade;
use crate::content_streaming;
use crate::disk_usage_coordinator::DiskUsageCoordinator;
use crate::document_conversion::DocumentConversionService;
use crate::document_summary::{
    DocumentSummaryCapability, DocumentSummaryCoordinator, SummaryContext,
    UnavailableDocumentSummaryCapability,
};
use crate::docx_preview::DocxPreviewService;
use crate::error::ApplicationError;
use crate::file_diff::FileDiffService;
use crate::file_editor::FileEditorService;
use crate::knowledge_release::KnowledgeReleaseAccess;
use crate::knowledge_search::{
    KnowledgeRetrievalCapability, UnavailableKnowledgeRetrievalCapability,
};
use crate::knowledge_service::KnowledgeService;
use crate::llm_profiles::{LlmHostPolicy, LlmProfileService};
use crate::llm_profiles::{
    disposition_from_dto, draft_from_dto, locality_to_dto, model_limits_to_dto,
    preset_to_profile_dto, profile_to_dto, profile_to_export_dto, role_from_dto,
    role_input_from_dto, test_result_to_dto,
};
use crate::operation_history::{ApplicationOperationObserver, OperationHistory};
use crate::operation_planner::OperationPlanner;
use crate::operations_coordinator::OperationsCoordinator;
use crate::operations_coordinator::map_scheduler_error;
use crate::platform_mapping::{
    self, action_capabilities_for_runtime, discover_system_locations, discover_volumes,
    map_platform_error, runtime_capabilities_dto, runtime_capabilities_dto_with_semantic,
    volume_capacity,
};
use crate::plugin_manager::PluginManager;
use crate::pptx_preview::PptxPreviewService;
use crate::rag::{
    RagCoordinator, RagRetrievalCapability, SemanticRagRetrievalCapability,
    UnavailableRagRetrievalCapability,
};
use crate::remote_terminal::RemoteTerminalService;
use crate::search_comparison_coordinator::SearchComparisonCoordinator;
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
use crate::settings_mapping::{settings_from_dto, settings_to_dto};
use crate::sqlite_view::SqliteViewService;
use crate::structured_view::StructuredViewService;
use crate::thumbnails::ThumbnailService;
use crate::workspace::{JsonFileWorkspaceRepository, WorkspaceService, WorkspaceSummary};
use fm_llm::ReqwestLlmProbeTransport;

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
    runtime: RuntimeKindDto,
    fresh_install: bool,
    platform: Arc<dyn PlatformAdapter>,
    workspaces: WorkspaceService<JsonFileWorkspaceRepository>,
    connections: ConnectionFacade,
    llm_profiles: LlmProfileService,
    file_assistant: crate::file_assistant::FileAssistantService,
    chat: crate::chat::ChatService,
    terminal_sessions: crate::terminal_assist::Sessions,
    /// File changes waiting for the person's answer, for the chat and the terminal (task 0371).
    file_approvals: crate::agent_host::ApprovalBroker,
    /// The background processes the assistants started (task 0392), stopped with the service.
    agent_processes: crate::agent_host::ProcessTable,
    /// What the person allowed for the file changes of each chat conversation (task 0371).
    chat_grants: crate::agent_host::ConversationGrants,
    /// The MCP servers of the agent and their tools (task 0370).
    mcp: Arc<crate::mcp::McpManager>,
    /// Skill headers remembered between agent requests (task 0339).
    skill_index: Arc<fm_agent::SkillIndex>,
    notes: crate::notes::NotesService,
    chat_conversations: crate::chat_conversations::ChatConversationService,
    image_prompts: crate::image_prompts::ImagePromptService,
    toolbar_layout: crate::toolbar_layout::ToolbarLayoutService,
    image_generation: crate::image_generation::ImageGenerationService,
    onedrive: crate::onedrive::OneDriveAuthorizationService<JsonFileConnectionRepository>,
    remote_terminals: RemoteTerminalService,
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
    vocabularies: crate::semantic_vocabulary::VocabularyCatalog,
    pptx_preview: PptxPreviewService,
    structured_view: StructuredViewService,
    sqlite_view: SqliteViewService,
    providers: ProviderRegistry,
    archive_provider: Arc<ArchiveFileSystemProvider>,
    events: EventBus,
    cleanup_jobs: crate::watched_folders::CleanupJobs,
    settings_store: SettingsStore,
    settings: Arc<Mutex<Settings>>,
    plugin_manager: PluginManager,
    operations: Arc<OperationsCoordinator>,
    folder_filing: Arc<crate::folder_filing::FolderFiling>,
    transfer_recovery: crate::transfer_recovery::TransferRecoveryCoordinator,
    action_invoker: ActionInvoker,
    search_comparison: SearchComparisonCoordinator,
    file_tags: Arc<crate::file_tags::FileTagStore>,
    checksums: ChecksumCoordinator,
    music_duplicates: crate::music_duplicates::MusicDuplicateCoordinator,
    link_doctor: crate::link_doctor::LinkDoctorCoordinator,
    snapshots: crate::snapshots::SnapshotCoordinator,
    map_tiles: crate::map_tiles::MapTileService,
    disk_usage: DiskUsageCoordinator,
    thumbnails: ThumbnailService,
    semantic: SemanticService,
    semantic_indexing: Arc<SemanticIndexingService>,
    semantic_ocr: SemanticOcrCoordinator,
    semantic_components: SemanticComponentService,
    semantic_library: SemanticLibraryComposition,
}

impl FileManagerService {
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
        crate::path_expansion::expand_leading_variable(input, |name| std::env::var(name).ok())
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
        crate::agent_host::persist_checkpoints_in(settings_directory.join("agent-checkpoints"));
        let fresh_install =
            [&workspace_directory, &settings_directory]
                .into_iter()
                .all(|directory| match std::fs::read_dir(directory) {
                    Ok(mut entries) => entries.next().is_none(),
                    Err(error) => error.kind() == std::io::ErrorKind::NotFound,
                });
        let credential_store: Arc<dyn CredentialStore> =
            Arc::new(SessionCredentialStore::new(credential_store));
        let mcp = Arc::new(crate::mcp::McpManager::new(credential_store.clone()));
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(LocalFileSystemProvider));
        let archive_provider = Arc::new(ArchiveFileSystemProvider::new());
        providers.register(archive_provider.clone());
        let search_store = Arc::new(SearchResultsStore::new());
        providers.register(Arc::new(SearchFileSystemProvider::new(Arc::clone(
            &search_store,
        ))));
        // SSH/SFTP (task 0104, spec §6). `known_hosts` is a sibling of
        // `connections` under the same settings directory, following that
        // repository's own convention; `ssh_connections` is shared between
        // the dialer (connect/test from the Connections UI) and the SFTP
        // provider (browsing), so a successful connect/test and a later
        // browse reuse the same pooled session instead of dialing twice.
        let ssh_known_hosts = Arc::new(fm_ssh::JsonFileKnownHostsStore::new(
            settings_directory.join("ssh-known-hosts.json"),
        ));
        let ssh_connections = Arc::new(fm_ssh::SshConnectionManager::new(ssh_known_hosts));
        providers.register(Arc::new(fm_vfs_sftp::SftpFileSystemProvider::new(
            ssh_connections.clone(),
            Arc::new(crate::ssh::SshResolver::new(
                JsonFileConnectionRepository::new(settings_directory.join("connections")),
                credential_store.clone(),
            )),
        )));
        providers.register(Arc::new(fm_vfs_ftp::FtpFileSystemProvider::new(Arc::new(
            crate::ftp::FtpResolver::new(
                JsonFileConnectionRepository::new(settings_directory.join("connections")),
                credential_store.clone(),
            ),
        ))));
        providers.register(Arc::new(fm_vfs_s3::S3FileSystemProvider::new(Arc::new(
            crate::s3::S3Resolver::new(
                JsonFileConnectionRepository::new(settings_directory.join("connections")),
                credential_store.clone(),
            ),
        ))));
        providers.register(Arc::new(fm_vfs_webdav::WebDavFileSystemProvider::new(
            Arc::new(crate::webdav::WebDavResolver::new(
                JsonFileConnectionRepository::new(settings_directory.join("connections")),
                credential_store.clone(),
            )),
        )));
        // Native OneDrive (task 0110). `onedrive_token_resolver` is shared
        // between the `FileSystemProvider` (browsing), the `ConnectionDialer`
        // registered below (connect/test) and `OneDriveAuthorizationService`
        // (authorization completion re-verifying `/me/drive`) - one cache,
        // one per-connection refresh serialization, for every code path that
        // needs a currently valid Graph bearer token for a given connection.
        let onedrive_config = crate::onedrive::OneDriveAuthorizationServiceConfig::production();
        let onedrive_token_resolver = crate::onedrive::token_resolver(
            Arc::new(JsonFileConnectionRepository::new(
                settings_directory.join("connections"),
            )),
            credential_store.clone(),
            onedrive_config.oauth.clone(),
            onedrive_config.http.clone(),
        );
        providers.register(Arc::new(fm_vfs_onedrive::OneDriveFileSystemProvider::new(
            onedrive_token_resolver.clone(),
        )));
        // A second, independently-constructed `SshResolver` for the embedded
        // terminal's remote shell channel (task 0105) - safe to construct
        // separately for the same reason `SshResolver::new` above is: a
        // stateless, file-per-connection repository with no in-memory cache
        // to desynchronize.
        let remote_terminals = RemoteTerminalService::new(
            ssh_connections.clone(),
            Arc::new(crate::ssh::SshResolver::new(
                JsonFileConnectionRepository::new(settings_directory.join("connections")),
                credential_store.clone(),
            )),
        );
        let settings_store = SettingsStore::new(&settings_directory);
        let llm_transport = Arc::new(ReqwestLlmProbeTransport::new());
        let llm_policy = match runtime {
            RuntimeKindDto::BrowserServer => {
                let allowed_hosts: Vec<String> = std::env::var("PROCYON_LLM_ALLOWED_HOSTS")
                    .unwrap_or_default()
                    .split(',')
                    .map(str::trim)
                    .filter(|host| !host.is_empty())
                    .map(str::to_owned)
                    .collect();
                let allow_loopback = llm_loopback_opt_in(
                    std::env::var("PROCYON_LLM_ALLOW_LOOPBACK").ok().as_deref(),
                );
                if allow_loopback {
                    // Said out loud, because the host list is what normally keeps this server's own
                    // localhost away from whoever can reach the API (README: AI endpoints).
                    events.publish(
                        EventAudience::Global,
                        BackendEventPayload::NotificationCreated {
                            notification: NotificationPayload::new(
                                NotificationLevelPayload::Warning,
                                "This server may reach AI models on its own machine (PROCYON_LLM_ALLOW_LOOPBACK). Anyone who can use it can make it contact its own localhost.",
                            )
                            .with_code(fm_events::notification_codes::LLM_LOOPBACK_ALLOWED),
                        },
                    );
                }
                LlmHostPolicy::server_with_loopback(allowed_hosts, allow_loopback)
            }
            RuntimeKindDto::Tauri | RuntimeKindDto::Mock => LlmHostPolicy::desktop(),
        };
        let llm_profiles = LlmProfileService::new(
            settings_store.clone(),
            credential_store.clone(),
            llm_transport.clone(),
            llm_policy.clone(),
        )
        .unwrap_or_else(|_| {
            events.publish(
                EventAudience::Global,
                BackendEventPayload::NotificationCreated {
                    notification: NotificationPayload::new(
                        NotificationLevelPayload::Warning,
                        "LLM profiles could not be read. No generation profiles were loaded.",
                    )
                    .with_code(fm_events::notification_codes::LLM_PROFILES_UNREADABLE),
                },
            );
            LlmProfileService::empty(
                settings_store.clone(),
                credential_store.clone(),
                llm_transport,
                llm_policy,
            )
        });
        // Saved conversations are read on their own, so a damaged file never blocks settings.
        let chat_conversations =
            crate::chat_conversations::ChatConversationService::new(&settings_store)
                .unwrap_or_else(|_| {
                    crate::chat_conversations::ChatConversationService::unavailable(&settings_store)
                });
        let image_prompts = crate::image_prompts::ImagePromptService::new(&settings_store)
            .unwrap_or_else(|_| {
                crate::image_prompts::ImagePromptService::unavailable(&settings_store)
            });
        let toolbar_layout = crate::toolbar_layout::ToolbarLayoutService::new(&settings_store)
            .unwrap_or_else(|_| {
                crate::toolbar_layout::ToolbarLayoutService::unavailable(&settings_store)
            });
        let loaded = match settings_store.load() {
            Ok(loaded) => loaded,
            Err(error @ SettingsError::NewerSchema { .. }) => fm_settings::LoadOutcome {
                settings: Settings::default(),
                warning: Some(fm_settings::LoadWarning {
                    code: fm_events::notification_codes::SETTINGS_NEWER_SCHEMA,
                    message: format!(
                        "{error}. The settings file was left unchanged; close this older Procyon version before changing settings."
                    ),
                    backup_path: None,
                }),
            },
            Err(_) => fm_settings::LoadOutcome {
                settings: Settings::default(),
                warning: Some(fm_settings::LoadWarning {
                    code: fm_events::notification_codes::SETTINGS_UNREADABLE,
                    message: "Settings could not be read. Application defaults were loaded.".into(),
                    backup_path: None,
                }),
            },
        };
        if let Some(warning) = loaded.warning {
            let mut notification =
                NotificationPayload::new(NotificationLevelPayload::Warning, warning.message)
                    .with_code(warning.code);
            if let Some(path) = warning.backup_path {
                notification = notification.with_param("path", path);
            }
            events.publish(
                EventAudience::Global,
                BackendEventPayload::NotificationCreated { notification },
            );
        }
        let operation_concurrency = loaded.settings.operation_concurrency;
        let operation_history = Arc::new(OperationHistory::load(&settings_directory));
        let (transfer_journal, interrupted_transfers) = open_transfer_journal(&settings_directory);
        let directories = DirectoryService::with_event_bus(providers.clone(), events.clone());
        let file_tags = Arc::new(crate::file_tags::FileTagStore::load(&settings_directory));
        let operation_observer = Arc::new(ApplicationOperationObserver::new(
            operation_history.clone(),
            directories.clone(),
            file_tags.clone(),
        ));
        let platform_capabilities =
            action_capabilities_for_runtime(runtime, platform.capabilities());
        let search = SearchEngine::with_accelerator(
            search_store,
            events.clone(),
            providers.clone(),
            search_accelerator,
        );
        let comparison_store = Arc::new(ComparisonResultsStore::new());
        let comparison = ComparisonEngine::new(
            Arc::clone(&comparison_store),
            events.clone(),
            providers.clone(),
        );
        let semantic = SemanticService::unavailable();
        let semantic_indexing = Arc::new(SemanticIndexingService::new(
            providers.clone(),
            events.clone(),
        ));
        let semantic_ocr_directory = settings_directory.join("semantic-ocr");
        let semantic_ocr_policy = Arc::new(OcrPolicyStore::load(&semantic_ocr_directory));
        let semantic_ocr = SemanticOcrCoordinator::new(
            Arc::new(SemanticOcrService::load(
                semantic_ocr_directory,
                semantic_ocr_policy,
                Arc::new(UnavailableOcrExecutableProbe),
            )),
            Arc::clone(&semantic_indexing),
            Arc::clone(&platform),
        );
        let search_comparison = SearchComparisonCoordinator::new(
            search,
            comparison,
            comparison_store,
            events.clone(),
            semantic.clone(),
            providers.clone(),
            Arc::clone(&file_tags),
        );
        let checksum_store = Arc::new(ChecksumResultsStore::new());
        let duplicate_store = Arc::new(DuplicateResultsStore::new());
        let checksum = ChecksumEngine::new(
            Arc::clone(&checksum_store),
            Arc::clone(&duplicate_store),
            events.clone(),
            providers.clone(),
        );
        let checksums =
            ChecksumCoordinator::new(checksum, checksum_store, duplicate_store, events.clone());
        let disk_usage = DiskUsageCoordinator::new(events.clone());
        let audit_log_path = settings_directory.join("audit.jsonl");
        let settings_mutex = Arc::new(Mutex::new(loaded.settings));
        let force_cross_volume_moves = Arc::new(AtomicBool::new(false));
        let planner = OperationPlanner::new(
            providers.clone(),
            Arc::clone(&platform),
            Arc::clone(&settings_mutex),
            audit_log_path.clone(),
            Arc::clone(&force_cross_volume_moves),
        );
        let plugin_manager = PluginManager::new(
            PluginDiscovery::new(settings_directory.join("plugins")).with_bundled_directory(
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins"),
            ),
            PluginRuntime::default(),
            Arc::clone(&settings_mutex),
            settings_store.clone(),
            events.clone(),
        );
        let action_invoker = ActionInvoker::new(
            ActionRegistry::with_core_actions(platform_capabilities),
            Arc::clone(&platform),
            Arc::clone(&settings_mutex),
        );
        let connection_service = Arc::new(
            ConnectionService::new(
                JsonFileConnectionRepository::new(settings_directory.join("connections")),
                credential_store,
                events.clone(),
            )
            .with_dialer(
                fm_connections::ConnectionKind::Ssh,
                Arc::new(crate::ssh::SshDialer::new(ssh_connections.clone())),
            )
            .with_dialer(
                fm_connections::ConnectionKind::Ftp,
                Arc::new(crate::ftp::FtpDialer),
            )
            .with_dialer(
                fm_connections::ConnectionKind::Ftps,
                Arc::new(crate::ftp::FtpDialer),
            )
            .with_dialer(
                fm_connections::ConnectionKind::S3,
                Arc::new(crate::s3::S3Dialer),
            )
            .with_dialer(
                fm_connections::ConnectionKind::WebDav,
                Arc::new(crate::webdav::WebDavDialer),
            )
            .with_dialer(
                fm_connections::ConnectionKind::OneDrive,
                crate::onedrive::dialer(
                    Arc::clone(&onedrive_token_resolver),
                    onedrive_config.graph_base_url.clone(),
                    onedrive_config.http.clone(),
                ),
            ),
        );
        let onedrive = crate::onedrive::OneDriveAuthorizationService::new(
            Arc::clone(&connection_service),
            onedrive_token_resolver,
            onedrive_config,
        );
        let transfer_recovery = crate::transfer_recovery::TransferRecoveryCoordinator::new(
            providers.clone(),
            transfer_journal.clone(),
            interrupted_transfers,
        );
        let operations = Arc::new(OperationsCoordinator::new(
            with_transfer_journal(
                Scheduler::new(operation_concurrency, events.clone())
                    .with_observer(operation_observer),
                transfer_journal,
            ),
            operation_history,
            planner,
            force_cross_volume_moves,
        ));
        let filing_providers = providers.clone();
        let filing_directories = directories.clone();
        Self {
            runtime,
            fresh_install,
            platform,
            workspaces: WorkspaceService::new(JsonFileWorkspaceRepository::new(
                workspace_directory,
            )),
            connections: ConnectionFacade::new(connection_service, ssh_connections),
            llm_profiles: llm_profiles.clone(),
            file_assistant: crate::file_assistant::FileAssistantService::default(),
            chat: crate::chat::ChatService::default(),
            terminal_sessions: crate::terminal_assist::Sessions::persistent(
                settings_store
                    .directory()
                    .join(crate::terminal_assist::SAVED_SESSIONS_DIRECTORY),
            ),
            file_approvals: crate::agent_host::ApprovalBroker::default(),
            agent_processes: crate::agent_host::ProcessTable::default(),
            chat_grants: crate::agent_host::ConversationGrants::default(),
            mcp,
            skill_index: Arc::new(fm_agent::SkillIndex::new()),
            chat_conversations,
            image_prompts,
            toolbar_layout,
            image_generation: crate::image_generation::ImageGenerationService::new(),
            onedrive,
            remote_terminals,
            directories,
            editor: FileEditorService::new(providers.clone(), audit_log_path.clone()),
            file_diff: FileDiffService::new(providers.clone()),
            docx_preview: DocxPreviewService::new(providers.clone()),
            document_conversion: DocumentConversionService::new(providers.clone()),
            document_summaries: DocumentSummaryCoordinator::new(Arc::new(
                UnavailableDocumentSummaryCapability,
            )),
            corpus_themes: crate::corpus_themes::CorpusThemeCoordinator::new(Arc::new(
                crate::corpus_themes::UnavailableCorpusThemeCapability,
            )),
            rag: RagCoordinator::new(Arc::new(UnavailableRagRetrievalCapability))
                .with_conversation_path(settings_directory.join("rag-conversations.json")),
            knowledge: KnowledgeService::new(Arc::new(UnavailableKnowledgeRetrievalCapability)),
            knowledge_release: KnowledgeReleaseAccess::from_build(),
            vocabularies: crate::semantic_vocabulary::VocabularyCatalog::in_directory(
                &settings_directory,
            ),
            pptx_preview: PptxPreviewService::new(providers.clone()),
            structured_view: StructuredViewService::new(providers.clone()),
            sqlite_view: SqliteViewService::new(providers.clone()),
            notes: crate::notes::NotesService::new(
                providers.clone(),
                settings_mutex.clone(),
                settings_store.clone(),
                match runtime {
                    // A server guesses no folder on its host; the person chooses one.
                    RuntimeKindDto::BrowserServer => None,
                    RuntimeKindDto::Tauri | RuntimeKindDto::Mock => {
                        crate::notes::NotesService::desktop_suggested_root()
                    }
                },
            ),
            providers,
            archive_provider,
            events: events.clone(),
            cleanup_jobs: crate::watched_folders::CleanupJobs::default(),
            settings_store: settings_store.clone(),
            settings: settings_mutex.clone(),
            plugin_manager,
            transfer_recovery,
            operations: operations.clone(),
            folder_filing: Arc::new(crate::folder_filing::FolderFiling::new(
                settings_store.clone(),
                filing_providers,
                filing_directories,
                operations,
                events.clone(),
                llm_profiles.clone(),
            )),
            action_invoker,
            search_comparison,
            file_tags,
            checksums,
            music_duplicates: crate::music_duplicates::MusicDuplicateCoordinator::default(),
            link_doctor: crate::link_doctor::LinkDoctorCoordinator::default(),
            snapshots: crate::snapshots::SnapshotCoordinator::default(),
            map_tiles: crate::map_tiles::MapTileService::new(settings_mutex.clone()),
            disk_usage,
            thumbnails: ThumbnailService::new(settings_directory.join("thumbnails")),
            semantic,
            semantic_indexing,
            semantic_ocr,
            semantic_components: match runtime {
                RuntimeKindDto::BrowserServer => SemanticComponentService::new(Arc::new(
                    AdministratorProvisionedSemanticComponentCapability::new(
                        SemanticComponentStatus::absent(None),
                        Vec::new(),
                    ),
                )),
                RuntimeKindDto::Mock => {
                    SemanticComponentService::new(Arc::new(FakeSemanticComponentCapability::new()))
                }
                // Desktop management is injection-ready, but remains unavailable
                // until the host supplies an evaluated signed catalog and real adapters.
                RuntimeKindDto::Tauri => SemanticComponentService::unavailable(),
            },
            semantic_library: SemanticLibraryComposition::new(runtime, settings_directory),
        }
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

fn chat_skill_scope(access: &SemanticAccessContext) -> crate::agent_host::SkillScope {
    if matches!(access, SemanticAccessContext::Host) {
        crate::agent_host::SkillScope::HostWide
    } else {
        crate::agent_host::SkillScope::WorkingFolder
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn preview_file_names_are_percent_decoded_and_dotfiles_have_no_extension() {
        assert_eq!(
            file_name_from_uri("file:///a/My%20Movie.TORRENT?x=1#y"),
            "My Movie.TORRENT"
        );
        assert_eq!(file_extension("My Movie.TORRENT"), "torrent");
        assert_eq!(file_extension(".torrent"), "");
        assert_eq!(file_extension("README"), "");
    }

    #[test]
    fn only_a_clear_yes_opens_the_servers_loopback_branch() {
        for value in ["1", "true", "TRUE", " yes ", "on"] {
            assert!(llm_loopback_opt_in(Some(value)), "{value} should open it");
        }
        for value in ["", "   ", "0", "false", "off", "sure"] {
            assert!(!llm_loopback_opt_in(Some(value)), "{value} should not");
        }
        // No variable at all is the common case, and it stays closed.
        assert!(!llm_loopback_opt_in(None));
    }

    use std::io::Write;
    use std::path::Path;

    use fm_events::{SessionId, SubscriptionEvent};
    use fm_operations::Operation;
    use fm_transport_dto::{
        LoadEditableFileRequestDto, OperationConflictPolicyDto, OperationKindDto,
        OperationStateDto, PlatformKindDto, SaveEditableFileRequestDto,
    };

    use fm_platform::PlatformCapabilities;

    use crate::content_streaming::MAX_RANGE_LENGTH;
    use crate::file_editor::MAX_EDITABLE_FILE_BYTES;
    use crate::platform_mapping::detect_platform;

    fn service() -> (tempfile::TempDir, FileManagerService) {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let service = FileManagerService::new(
            RuntimeKindDto::BrowserServer,
            dir.path(),
            dir.path().join("settings"),
        );
        (dir, service)
    }

    #[test]
    fn stale_appearance_update_does_not_erase_panel_preferences() {
        let (_root, service) = service();
        let stale = service.get_settings();
        let preferences = serde_json::json!({"precision": 3});
        service
            .save_plugin_panel_settings("procyon.svgo", preferences.clone())
            .expect("save preferences");
        service
            .update_settings(stale)
            .expect("apply stale appearance form");
        assert_eq!(
            service.plugin_panel_settings("procyon.svgo"),
            Some(preferences)
        );
    }

    fn server_with_secret(secret: uuid::Uuid) -> fm_transport_dto::McpServerSettingsDto {
        fm_transport_dto::McpServerSettingsDto {
            name: "notes".to_owned(),
            transport: fm_transport_dto::McpTransportSettingsDto::Http {
                url: "https://example.com/mcp".to_owned(),
                headers: vec![fm_transport_dto::McpSecretSettingDto {
                    name: "Authorization".to_owned(),
                    secret,
                }],
            },
            enabled: false,
            trusted: false,
            call_timeout_seconds: 60,
        }
    }

    #[tokio::test]
    async fn an_mcp_server_may_refer_only_to_secrets_stored_for_it() {
        let (_root, service) = service();
        let mut settings = service.get_settings();
        // Another credential of the store (an SFTP password, say) cannot be named by a server.
        settings.mcp_servers = vec![server_with_secret(uuid::Uuid::new_v4())];
        assert!(matches!(
            service.update_settings(settings.clone()),
            Err(ApplicationError::InvalidRequest(_))
        ));

        let stored = service
            .store_mcp_secret(fm_transport_dto::StoreMcpSecretRequestDto {
                label: "MCP notes: Authorization".to_owned(),
                value: "Bearer secret".to_owned(),
            })
            .await
            .expect("stored")
            .secret;
        settings.mcp_servers = vec![server_with_secret(stored)];
        let saved = service.update_settings(settings).expect("its own secret");
        assert_eq!(saved.mcp_servers.len(), 1);
        // The reference stays valid for later saves of the same server.
        service
            .update_settings(saved)
            .expect("a server keeps the secret it already had");
    }

    #[test]
    fn bundled_svgo_panel_is_available_only_in_the_desktop_host() {
        let root = tempfile::tempdir().expect("temp dir");
        let desktop = FileManagerService::new(
            RuntimeKindDto::Tauri,
            root.path(),
            root.path().join("desktop-settings"),
        );
        desktop
            .set_plugin_enabled("procyon.svgo".to_owned(), true)
            .expect("enable SVGO");
        let location = fm_transport_dto::LocationDto {
            provider_id: "local".to_owned(),
            uri: "file:///drawing.svg".to_owned(),
        };
        assert!(
            desktop
                .list_actions()
                .iter()
                .any(|action| action.id == "procyon.svgo.open"
                    && action.context_requirements.feature_available)
        );
        assert!(
            desktop
                .plugin_panel("procyon.svgo", "procyon.svgo.open", &location)
                .is_ok()
        );

        let browser = FileManagerService::new(
            RuntimeKindDto::BrowserServer,
            root.path(),
            root.path().join("browser-settings"),
        );
        browser
            .set_plugin_enabled("procyon.svgo".to_owned(), true)
            .expect("enable SVGO");
        assert!(
            browser
                .list_actions()
                .iter()
                .any(|action| action.id == "procyon.svgo.open"
                    && !action.context_requirements.feature_available)
        );
        assert!(matches!(
            browser.plugin_panel("procyon.svgo", "procyon.svgo.open", &location),
            Err(ApplicationError::ActionUnavailable(_))
        ));
    }

    #[test]
    fn enabled_plugin_actions_are_projected_into_the_shared_action_registry() {
        let (directory, service) = service();
        let plugin = directory.path().join("settings/plugins/copy-path");
        std::fs::create_dir_all(&plugin).expect("plugin directory");
        std::fs::write(
            plugin.join("plugin.toml"),
            "id='example.copy-path'\nname='Copy Path'\nversion='1'\napi_version='1'\ndescription='Copies a path'\nentrypoint='plugin.lua'\n[contributions]\nactions=true",
        )
        .expect("manifest");
        std::fs::write(
            plugin.join("plugin.lua"),
            "return { actions = function() return {{ id = 'example.copy-path.copy', title = 'Copy Path', description = 'Copies the selected path' }} end }",
        )
        .expect("script");
        service
            .set_plugin_enabled("example.copy-path".to_owned(), true)
            .expect("enable plugin");

        let action = service
            .list_actions()
            .into_iter()
            .find(|action| action.id == "example.copy-path.copy")
            .expect("plugin action");

        assert_eq!(action.title, "Copy Path");
        assert!(matches!(
            action.source,
            fm_transport_dto::ActionSourceDto::Plugin { .. }
        ));
    }

    fn write_copy_markdown_plugin(directory: &std::path::Path, clipboard_write: bool) {
        std::fs::create_dir_all(directory).expect("plugin directory");
        std::fs::write(
            directory.join("plugin.toml"),
            format!(
                "id='example.copy-markdown'\nname='Copy Markdown'\nversion='1'\napi_version='1'\ndescription='Copies a markdown link'\nentrypoint='plugin.lua'\n[permissions]\nselected_entry_metadata=true\nclipboard_write={clipboard_write}\n[contributions]\nactions=true"
            ),
        )
        .expect("manifest");
        std::fs::write(
            directory.join("plugin.lua"),
            "return { actions = function() return {{ id = 'example.copy-markdown.copy', title = 'Copy Markdown', description = 'Copies a markdown link', requires_single_selection = true }} end, invoke = function(action_id) local entries = host.selected_entry_metadata() host.clipboard_write('[' .. entries[1].name .. '](' .. entries[1].uri .. ')') end }",
        )
        .expect("script");
    }

    #[test]
    fn plugin_action_requiring_single_selection_reports_that_context_requirement() {
        let (directory, service) = service();
        write_copy_markdown_plugin(
            &directory.path().join("settings/plugins/copy-markdown"),
            true,
        );
        service
            .set_plugin_enabled("example.copy-markdown".to_owned(), true)
            .expect("enable plugin");

        let action = service
            .list_actions()
            .into_iter()
            .find(|action| action.id == "example.copy-markdown.copy")
            .expect("plugin action");

        assert!(action.context_requirements.requires_single_selection);
    }

    #[tokio::test]
    async fn invoke_action_runs_a_plugin_action_and_publishes_a_clipboard_notification() {
        let (directory, service) = service();
        write_copy_markdown_plugin(
            &directory.path().join("settings/plugins/copy-markdown"),
            true,
        );
        service
            .set_plugin_enabled("example.copy-markdown".to_owned(), true)
            .expect("enable plugin");
        // `None` (rather than `Some(0)`) skips backlog replay, since this test
        // only cares about the notification `invoke_action` publishes below and
        // `set_plugin_enabled` above now also publishes a `plugin.changed` event.
        let mut events = service
            .event_bus()
            .subscribe(SessionId::new("test"), [], None);

        let result = service
            .invoke_action(
                "example.copy-markdown.copy".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({
                        "selectedEntries": [
                            { "name": "report.pdf", "uri": "file:///Users/erik/Documents/report.pdf" }
                        ]
                    })),
                    context: fm_transport_dto::ActionInvocationContextDto {
                        selected_entry_ids: vec![uuid::Uuid::new_v4()],
                        ..Default::default()
                    },
                },
                None,
            )
            .expect("plugin action must be invoked");

        assert!(result.invoked);
        assert_eq!(
            result.clipboard_text.as_deref(),
            Some("[report.pdf](file:///Users/erik/Documents/report.pdf)")
        );

        let event = events.recv().await.expect("notification event");
        assert!(matches!(
            event,
            SubscriptionEvent::Event(envelope)
                if matches!(
                    envelope.payload,
                    BackendEventPayload::NotificationCreated {
                        notification: NotificationPayload {
                            level: NotificationLevelPayload::Info,
                            ..
                        }
                    }
                )
        ));
    }

    #[test]
    fn invoke_action_reports_a_visible_error_when_a_plugin_action_lacks_the_clipboard_write_permission()
     {
        let (directory, service) = service();
        write_copy_markdown_plugin(
            &directory.path().join("settings/plugins/copy-markdown"),
            false,
        );
        service
            .set_plugin_enabled("example.copy-markdown".to_owned(), true)
            .expect("enable plugin");

        let error = service
            .invoke_action(
                "example.copy-markdown.copy".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({
                        "selectedEntries": [
                            { "name": "report.pdf", "uri": "file:///Users/erik/Documents/report.pdf" }
                        ]
                    })),
                    context: fm_transport_dto::ActionInvocationContextDto {
                        selected_entry_ids: vec![uuid::Uuid::new_v4()],
                        ..Default::default()
                    },
                },
                None,
            )
            .expect_err("clipboard write must be denied without the permission");

        assert_eq!(
            error.code(),
            fm_transport_dto::ApplicationErrorCode::InvalidRequest
        );
        assert!(error.to_string().contains("permission denied"));
    }

    #[test]
    fn invoke_action_reports_unavailable_when_the_plugin_action_context_requirement_is_not_met() {
        let (directory, service) = service();
        write_copy_markdown_plugin(
            &directory.path().join("settings/plugins/copy-markdown"),
            true,
        );
        service
            .set_plugin_enabled("example.copy-markdown".to_owned(), true)
            .expect("enable plugin");

        let error = service
            .invoke_action(
                "example.copy-markdown.copy".to_owned(),
                InvokeActionRequestDto::default(),
                None,
            )
            .expect_err("action requires exactly one selected entry");

        assert_eq!(
            error.code(),
            fm_transport_dto::ApplicationErrorCode::ActionUnavailable
        );
    }

    #[test]
    fn enabled_plugin_columns_are_exposed_as_declarative_descriptors() {
        let (directory, service) = service();
        let plugin = directory.path().join("settings/plugins/file-age");
        std::fs::create_dir_all(&plugin).expect("plugin directory");
        std::fs::write(
            plugin.join("plugin.toml"),
            "id='example.file-age'\nname='File Age'\nversion='1'\napi_version='1'\ndescription='Shows file age'\nentrypoint='plugin.lua'\n[contributions]\ncolumns=true",
        )
        .expect("manifest");
        std::fs::write(
            plugin.join("plugin.lua"),
            "return { columns = function() return {{ id = 'sample.fileAge', title = 'Age' }} end }",
        )
        .expect("script");
        service
            .set_plugin_enabled("example.file-age".to_owned(), true)
            .expect("enable plugin");

        let plugin = service
            .list_plugins()
            .into_iter()
            .find(|plugin| plugin.id == "example.file-age")
            .expect("plugin descriptor");

        assert!(plugin.enabled);
        assert_eq!(plugin.columns.len(), 1);
        assert_eq!(plugin.columns[0].id, "sample.fileAge");
        assert_eq!(plugin.columns[0].title, "Age");
    }

    #[test]
    fn listed_plugins_project_declared_permissions_and_mark_ungranted_ones_denied() {
        let (directory, service) = service();
        let plugin = directory.path().join("settings/plugins/copy-markdown");
        write_copy_markdown_plugin(&plugin, true);
        service
            .set_plugin_enabled("example.copy-markdown".to_owned(), true)
            .expect("enable plugin");

        let descriptor = service
            .list_plugins()
            .into_iter()
            .find(|plugin| plugin.id == "example.copy-markdown")
            .expect("plugin descriptor");

        assert!(descriptor.permissions.selected_entry_metadata);
        assert!(descriptor.permissions.clipboard_write);
        assert!(
            !descriptor.permissions.clipboard_read,
            "clipboard_read was never granted"
        );
        assert!(
            !descriptor.permissions.notifications,
            "notifications was never granted"
        );
        assert!(descriptor.permissions.filesystem_read.is_empty());
    }

    #[test]
    fn an_invalid_manifest_is_listed_with_its_validation_diagnostic() {
        let (directory, service) = service();
        let plugin = directory.path().join("settings/plugins/broken");
        std::fs::create_dir_all(&plugin).expect("plugin directory");
        std::fs::write(plugin.join("plugin.toml"), "id=''\n").expect("malformed manifest");

        let descriptor = service
            .list_plugins()
            .into_iter()
            .find(|plugin| plugin.id == "broken")
            .expect("invalid plugin is still listed");

        assert!(!descriptor.enabled);
        assert!(descriptor.diagnostic.is_some());
    }

    #[test]
    fn plugin_logs_reports_not_found_for_an_undiscovered_plugin() {
        let (_directory, service) = service();

        let error = service
            .plugin_logs("unknown.plugin")
            .expect_err("unknown plugin must be reported as not found");

        assert_eq!(
            error.code(),
            fm_transport_dto::ApplicationErrorCode::NotFound
        );
    }

    #[test]
    fn plugin_logs_returns_the_bounded_diagnostic_log_after_a_failure() {
        let (directory, service) = service();
        let plugin = directory.path().join("settings/plugins/copy-path");
        std::fs::create_dir_all(&plugin).expect("plugin directory");
        std::fs::write(
            plugin.join("plugin.toml"),
            "id='example.copy-path'\nname='Copy Path'\nversion='1'\napi_version='1'\ndescription='Copies a path'\nentrypoint='plugin.lua'\n[contributions]\nactions=true",
        )
        .expect("manifest");
        std::fs::write(
            plugin.join("plugin.lua"),
            "return { actions = function() error('boom') end }",
        )
        .expect("script");
        service
            .set_plugin_enabled("example.copy-path".to_owned(), true)
            .expect("enable plugin");

        // Triggers the runtime failure that is recorded into the bounded log.
        let _ = service.list_actions();

        let logs = service
            .plugin_logs("example.copy-path")
            .expect("plugin is discovered");

        assert_eq!(logs.len(), 1);
        assert!(logs[0].message.contains("boom"));
    }

    #[tokio::test]
    async fn enabling_a_plugin_publishes_a_plugin_changed_event() {
        let (directory, service) = service();
        let plugin = directory.path().join("settings/plugins/copy-path");
        std::fs::create_dir_all(&plugin).expect("plugin directory");
        std::fs::write(
            plugin.join("plugin.toml"),
            "id='example.copy-path'\nname='Copy Path'\nversion='1'\napi_version='1'\ndescription='Copies a path'\nentrypoint='plugin.lua'\n[contributions]\nactions=true",
        )
        .expect("manifest");
        std::fs::write(
            plugin.join("plugin.lua"),
            "return { actions = function() return {} end }",
        )
        .expect("script");
        let mut events = service
            .event_bus()
            .subscribe(SessionId::new("test"), [], Some(0));

        service
            .set_plugin_enabled("example.copy-path".to_owned(), true)
            .expect("enable plugin");

        let event = events.recv().await.expect("plugin.changed event");
        let SubscriptionEvent::Event(envelope) = event else {
            panic!("expected an event envelope");
        };
        let BackendEventPayload::PluginChanged { plugin } = envelope.payload else {
            panic!("expected a PluginChanged payload");
        };
        assert_eq!(plugin.id.as_str(), "example.copy-path");
        assert_eq!(plugin.name, "Copy Path");
        assert!(plugin.enabled);
    }

    #[test]
    fn restarted_service_restores_inflight_history_as_interrupted() {
        let directory = tempfile::tempdir().expect("must create a temp dir");
        let settings_directory = directory.path().join("settings");
        std::fs::create_dir_all(&settings_directory).expect("must create settings directory");
        let mut operation = Operation::new(
            fm_operations::OperationKind::Copy,
            vec![],
            None,
            fm_operations::ConflictPolicy::Ask,
        );
        operation
            .transition(fm_operations::OperationState::Planning)
            .expect("queued operation starts planning");
        std::fs::write(
            settings_directory.join(crate::operation_history::OPERATION_HISTORY_FILE_NAME),
            serde_json::to_vec(&vec![operation]).expect("history serializes"),
        )
        .expect("must write persisted history");

        let service = FileManagerService::new(
            RuntimeKindDto::BrowserServer,
            directory.path(),
            &settings_directory,
        );
        let page = service.list_operation_page(0, 50);

        assert_eq!(page.total, 1);
        assert_eq!(page.operations[0].state, OperationStateDto::Interrupted);
        assert_eq!(
            page.operations[0].result_summary.as_deref(),
            Some("Interrupted after 0 items; it was not resumed.")
        );
    }

    #[tokio::test]
    async fn semantic_reconciliation_announces_start_and_failure() {
        let (_directory, service) = service();
        let mut events =
            service
                .event_bus()
                .subscribe(SessionId::new("activity-test"), [], Some(0));
        let root_id = fm_semantic_library::RootId::new();
        let result = service
            .semantic_indexing
            .reconcile(
                service.semantic_library().await,
                &SemanticAccessContext::Host,
                root_id,
                tokio_util::sync::CancellationToken::new(),
            )
            .await;
        assert!(result.is_err());
        assert!(!service.is_semantic_indexing_active());
        for expected in ["reconciling", "failed"] {
            let SubscriptionEvent::Event(envelope) = events.recv().await.expect("progress event")
            else {
                panic!("expected an event envelope");
            };
            let BackendEventPayload::SemanticIngestionProgress { job_id, stage, .. } =
                envelope.payload
            else {
                panic!("expected semantic progress");
            };
            assert_eq!(job_id, format!("root:{root_id}"));
            assert_eq!(stage, expected);
        }
    }

    #[test]
    fn runtime_capabilities_report_the_configured_runtime_kind() {
        let (_dir, service) = service();
        assert_eq!(
            service.runtime_capabilities().runtime,
            RuntimeKindDto::BrowserServer
        );

        let dir = tempfile::tempdir().expect("must create a temp dir");
        let service = FileManagerService::new(
            RuntimeKindDto::Tauri,
            dir.path(),
            dir.path().join("settings"),
        );
        assert_eq!(
            service.runtime_capabilities().runtime,
            RuntimeKindDto::Tauri
        );
    }

    #[tokio::test]
    async fn walkthrough_invitation_is_only_eligible_before_a_fresh_install_has_data() {
        let dir = tempfile::tempdir().expect("temp directory");
        let workspaces = dir.path().join("workspaces");
        let settings = dir.path().join("settings");
        let fresh = FileManagerService::new(RuntimeKindDto::Tauri, &workspaces, &settings);
        assert!(fresh.runtime_capabilities().fresh_install);
        fresh
            .start_workspace(None)
            .await
            .expect("initial workspace");
        drop(fresh);

        let existing = FileManagerService::new(RuntimeKindDto::Tauri, &workspaces, &settings);
        assert!(!existing.runtime_capabilities().fresh_install);

        let other = tempfile::tempdir().expect("another installation");
        let settings = other.path().join("settings");
        std::fs::create_dir_all(&settings).expect("settings directory");
        std::fs::write(settings.join(fm_settings::SETTINGS_FILE_NAME), "{}")
            .expect("persisted settings");
        let upgraded = FileManagerService::new(
            RuntimeKindDto::BrowserServer,
            other.path().join("workspaces"),
            settings,
        );
        assert!(!upgraded.runtime_capabilities().fresh_install);
    }

    #[tokio::test]
    async fn corrupt_settings_surface_a_global_warning_notification() {
        let directory = tempfile::tempdir().expect("must create a temp dir");
        let settings_directory = directory.path().join("settings");
        std::fs::create_dir_all(&settings_directory).expect("create settings directory");
        std::fs::write(
            settings_directory.join(fm_settings::SETTINGS_FILE_NAME),
            "{broken",
        )
        .expect("write corrupt settings");
        let service = FileManagerService::new(
            RuntimeKindDto::BrowserServer,
            directory.path().join("workspaces"),
            settings_directory,
        );
        let mut events = service
            .event_bus()
            .subscribe(SessionId::new("test"), [], Some(0));

        let event = events.recv().await.expect("warning event");
        assert!(matches!(
            event,
            SubscriptionEvent::Event(envelope)
                if matches!(
                    envelope.payload,
                    BackendEventPayload::NotificationCreated {
                        notification: NotificationPayload {
                            level: NotificationLevelPayload::Warning,
                            ..
                        }
                    }
                )
        ));
    }

    #[test]
    fn runtime_capabilities_report_no_unimplemented_natives() {
        let (_dir, service) = service();
        let capabilities = service.runtime_capabilities();

        assert!(!capabilities.native_menus);
        assert!(!capabilities.native_file_icons);
        assert!(!capabilities.native_thumbnails);
        assert!(!capabilities.native_drag_out);
        assert!(!capabilities.system_trash);
        assert!(!capabilities.reveal_in_system_file_manager);
        assert!(!capabilities.open_terminal);
        assert!(capabilities.plugins);
        assert!(!capabilities.server_administration);
        assert!(capabilities.clipboard);
    }

    fn location_dto_for(path: &std::path::Path) -> fm_transport_dto::LocationDto {
        Location::from_native_path(path)
            .expect("path must convert to a location")
            .into()
    }

    fn write_xlsx_fixture(path: &Path) {
        let file = std::fs::File::create(path).expect("create XLSX fixture");
        let mut archive = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        let entries = [
            (
                "[Content_Types].xml",
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
<Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#,
            ),
            (
                "_rels/.rels",
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#,
            ),
            (
                "xl/workbook.xml",
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="Summary" sheetId="1" r:id="rId1"/><sheet name="Details" sheetId="2" r:id="rId2"/></sheets>
</workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
</Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:F2"/><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Label</t></is></c><c r="B1"><v>42</v></c><c r="C1" t="b"><v>1</v></c><c r="D1" t="e"><v>#DIV/0!</v></c><c r="E1" t="d"><v>2026-09-01T18:30:00Z</v></c><c r="F1"><f>B1*2</f><v>84</v></c></row>
<row r="2"><c r="A2" t="inlineStr"><is><t>Second</t></is></c></row>
</sheetData></worksheet>"#,
            ),
            (
                "xl/worksheets/sheet2.xml",
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:A3"/><sheetData>
<row r="1"><c r="A1" t="inlineStr"><is><t>Other sheet</t></is></c></row>
<row r="3"><c r="A3" t="inlineStr"><is><t>Sparse row</t></is></c></row>
</sheetData></worksheet>"#,
            ),
        ];
        for (name, data) in entries {
            archive.start_file(name, options).expect("start XLSX entry");
            archive
                .write_all(data.as_bytes())
                .expect("write XLSX entry");
        }
        archive.finish().expect("finish XLSX fixture");
    }

    async fn media_bytes(
        service: &FileManagerService,
        path: &std::path::Path,
        range: Option<&str>,
        cap: Option<u64>,
    ) -> (Option<crate::media_stream::ByteSpan>, u64, Vec<u8>) {
        use tokio::io::AsyncReadExt;
        let outcome = service
            .open_media_range(crate::media_stream::MediaRangeRequest {
                location: location_dto_for(path).into(),
                range_header: range.map(str::to_owned),
                max_response_bytes: cap,
            })
            .await
            .expect("media request must open");
        let crate::media_stream::MediaOutcome::Content(mut content) = outcome else {
            panic!("expected content");
        };
        let mut bytes = Vec::new();
        content
            .reader
            .read_to_end(&mut bytes)
            .await
            .expect("stream must read");
        assert_eq!(bytes.len() as u64, content.content_length);
        (content.span, content.total_size, bytes)
    }

    #[tokio::test]
    async fn media_range_streams_whole_file_open_ended_suffix_and_capped_spans() {
        let (dir, service) = service();
        let target = dir.path().join("song.mp3");
        std::fs::write(&target, b"0123456789").expect("write fixture file");

        let (span, total, bytes) = media_bytes(&service, &target, None, None).await;
        assert_eq!(
            (span, total, bytes.as_slice()),
            (None, 10, &b"0123456789"[..])
        );

        let (span, _, bytes) = media_bytes(&service, &target, Some("bytes=4-6"), None).await;
        assert_eq!(span.map(|s| (s.start, s.end)), Some((4, 6)));
        assert_eq!(bytes, b"456");

        let (_, _, bytes) = media_bytes(&service, &target, Some("bytes=7-"), None).await;
        assert_eq!(bytes, b"789");

        let (_, _, bytes) = media_bytes(&service, &target, Some("bytes=-2"), None).await;
        assert_eq!(bytes, b"89");

        let (span, _, bytes) = media_bytes(&service, &target, Some("bytes=2-"), Some(3)).await;
        assert_eq!(span.map(|s| (s.start, s.end)), Some((2, 4)));
        assert_eq!(bytes, b"234");

        let (span, _, bytes) = media_bytes(&service, &target, None, Some(4)).await;
        assert_eq!(span.map(|s| (s.start, s.end)), Some((0, 3)));
        assert_eq!(bytes, b"0123");
    }

    #[tokio::test]
    async fn media_range_past_the_end_is_unsatisfiable() {
        let (dir, service) = service();
        let target = dir.path().join("song.mp3");
        std::fs::write(&target, b"0123456789").expect("write fixture file");
        let outcome = service
            .open_media_range(crate::media_stream::MediaRangeRequest {
                location: location_dto_for(&target).into(),
                range_header: Some("bytes=10-".to_owned()),
                max_response_bytes: None,
            })
            .await
            .expect("request resolves");
        assert!(matches!(
            outcome,
            crate::media_stream::MediaOutcome::Unsatisfiable { total_size: 10 }
        ));
    }

    #[tokio::test]
    async fn read_file_range_reads_the_requested_bytes_at_an_offset() {
        let (dir, service) = service();
        let target = dir.path().join("report.txt");
        std::fs::write(&target, b"0123456789").expect("write fixture file");

        let response = service
            .read_file_range(ReadFileRangeRequestDto {
                location: location_dto_for(&target),
                offset: 4,
                length: 3,
            })
            .await
            .expect("range read must succeed");

        assert_eq!(response.data, b"456");
        assert_eq!(response.offset, 4);
        assert_eq!(response.length, 3);
        assert!(!response.eof);
        assert_eq!(response.probably_binary, None);
    }

    #[tokio::test]
    async fn structured_csv_session_returns_quoted_newlines_as_one_logical_row() {
        let (dir, service) = service();
        let target = dir.path().join("quoted.csv");
        std::fs::write(&target, b"name,notes\nAda,\"one\ntwo\"\nGrace,three\n")
            .expect("write CSV fixture");

        let opened = service
            .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
                location: location_dto_for(&target),
                format: fm_transport_dto::StructuredViewFormatDto::Csv,
                delimiter: None,
                header_mode: fm_transport_dto::StructuredHeaderModeDto::FirstRow,
            })
            .await
            .expect("open structured view");

        assert_eq!(opened.headers, ["name", "notes"]);
        assert_eq!(opened.rows[0].cells, ["Ada", "one\ntwo"]);
        assert_eq!(opened.rows[1].cells, ["Grace", "three"]);
        assert!(opened.rows.len() <= 200);
    }

    #[tokio::test]
    async fn structured_excel_opens_multiple_sheets_with_typed_cells_and_cached_formulas() {
        let (dir, service) = service();
        let target = dir.path().join("typed.xlsx");
        write_xlsx_fixture(&target);

        let opened = service
            .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
                location: location_dto_for(&target),
                format: fm_transport_dto::StructuredViewFormatDto::Excel,
                delimiter: None,
                header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
            })
            .await
            .expect("open bounded workbook");

        assert_eq!(opened.kind, fm_transport_dto::StructuredViewKindDto::Table);
        assert_eq!(opened.selected_sheet.as_deref(), Some("Summary"));
        assert_eq!(
            opened
                .sheets
                .iter()
                .map(|sheet| sheet.name.as_str())
                .collect::<Vec<_>>(),
            ["Summary", "Details"]
        );
        assert_eq!(
            opened.rows[0].cells,
            [
                "Label",
                "42",
                "true",
                "#DIV/0!",
                "2026-09-01T18:30:00Z",
                "84"
            ]
        );
        assert_eq!(
            opened.rows[0].cell_details[5].formula.as_deref(),
            Some("B1*2")
        );
        assert_eq!(
            opened.rows[0].cell_details[3].value_type,
            fm_transport_dto::StructuredCellValueTypeDto::Error
        );
        assert_eq!(
            opened.rows[0].cell_details[4].value_type,
            fm_transport_dto::StructuredCellValueTypeDto::DateTime
        );
    }

    #[tokio::test]
    async fn structured_excel_switches_sheets_and_pages_sparse_rows_without_dense_session_state() {
        let (dir, service) = service();
        let target = dir.path().join("sparse.xlsx");
        write_xlsx_fixture(&target);
        let opened = service
            .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
                location: location_dto_for(&target),
                format: fm_transport_dto::StructuredViewFormatDto::Excel,
                delimiter: None,
                header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
            })
            .await
            .expect("open bounded workbook");

        let selected = service
            .update_structured_view(fm_transport_dto::UpdateStructuredViewRequestDto {
                session_id: opened.session_id,
                delimiter: None,
                header_mode: None,
                selected_sheet: Some("Details".to_owned()),
            })
            .await
            .expect("select worksheet");
        assert_eq!(selected.selected_sheet.as_deref(), Some("Details"));
        assert_eq!(selected.total_rows, Some(3));
        assert_eq!(selected.rows[0].cells, ["Other sheet"]);
        assert!(selected.rows[1].cells.is_empty());
        assert_eq!(selected.rows[2].cells, ["Sparse row"]);

        let page = service
            .read_structured_rows(fm_transport_dto::ReadStructuredRowsRequestDto {
                session_id: opened.session_id,
                start_row: 1,
                count: 2,
            })
            .await
            .expect("read sparse page");
        assert_eq!(page.rows.len(), 2);
        assert!(page.rows[0].cells.is_empty());
        assert_eq!(page.rows[1].cells, ["Sparse row"]);
    }

    #[tokio::test]
    async fn structured_excel_falls_back_with_the_specific_source_or_parse_limit() {
        let (dir, service) = service();
        let oversized = dir.path().join("oversized.xls");
        let file = std::fs::File::create(&oversized).expect("create oversized workbook");
        file.set_len(crate::structured_view::WORKBOOK_SOURCE_BYTES + 1)
            .expect("size oversized workbook");
        let source_fallback = service
            .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
                location: location_dto_for(&oversized),
                format: fm_transport_dto::StructuredViewFormatDto::Excel,
                delimiter: None,
                header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
            })
            .await
            .expect("open oversized workbook as fallback");
        assert_eq!(
            source_fallback.kind,
            fm_transport_dto::StructuredViewKindDto::ExternalFallback
        );
        assert!(
            source_fallback
                .warning
                .as_deref()
                .is_some_and(|warning| warning.contains("source") && warning.contains("limit"))
        );

        let corrupt = dir.path().join("corrupt.xlsb");
        std::fs::write(&corrupt, b"not a workbook").expect("write corrupt workbook");
        let parse_fallback = service
            .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
                location: location_dto_for(&corrupt),
                format: fm_transport_dto::StructuredViewFormatDto::Excel,
                delimiter: None,
                header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
            })
            .await
            .expect("open corrupt workbook as fallback");
        assert!(
            parse_fallback
                .warning
                .as_deref()
                .is_some_and(|warning| warning.contains("corrupt or unsupported"))
        );
    }

    #[tokio::test]
    async fn structured_excel_revision_change_invalidates_sheet_access_and_close_releases_state() {
        let (dir, service) = service();
        let target = dir.path().join("revision.xlsx");
        write_xlsx_fixture(&target);
        let opened = service
            .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
                location: location_dto_for(&target),
                format: fm_transport_dto::StructuredViewFormatDto::Excel,
                delimiter: None,
                header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
            })
            .await
            .expect("open bounded workbook");
        std::fs::OpenOptions::new()
            .append(true)
            .open(&target)
            .expect("open workbook for revision change")
            .write_all(b"changed")
            .expect("change workbook revision");

        assert!(matches!(
            service
                .update_structured_view(fm_transport_dto::UpdateStructuredViewRequestDto {
                    session_id: opened.session_id,
                    delimiter: None,
                    header_mode: None,
                    selected_sheet: Some("Details".to_owned()),
                })
                .await,
            Err(ApplicationError::FileRevisionConflict { .. })
        ));
        service
            .close_structured_view(fm_transport_dto::StructuredViewSessionRequestDto {
                session_id: opened.session_id,
            })
            .await
            .expect("close invalidated workbook");
        assert!(matches!(
            service
                .read_structured_rows(fm_transport_dto::ReadStructuredRowsRequestDto {
                    session_id: opened.session_id,
                    start_row: 0,
                    count: 1,
                })
                .await,
            Err(ApplicationError::NotFound)
        ));
    }

    #[tokio::test]
    async fn structured_csv_supports_bom_dialect_and_header_overrides_without_reopen() {
        let (dir, service) = service();
        let target = dir.path().join("dialect.csv");
        std::fs::write(&target, b"\xef\xbb\xbfname;city\nAda;London\n").expect("write CSV fixture");
        let opened = service
            .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
                location: location_dto_for(&target),
                format: fm_transport_dto::StructuredViewFormatDto::Csv,
                delimiter: Some(",".to_owned()),
                header_mode: fm_transport_dto::StructuredHeaderModeDto::FirstRow,
            })
            .await
            .expect("open with deliberately wrong delimiter");
        assert_eq!(opened.headers, ["name;city"]);

        let corrected = service
            .update_structured_view(fm_transport_dto::UpdateStructuredViewRequestDto {
                session_id: opened.session_id,
                delimiter: Some(";".to_owned()),
                header_mode: Some(fm_transport_dto::StructuredHeaderModeDto::None),
                selected_sheet: None,
            })
            .await
            .expect("correct options in the same session");
        assert!(corrected.headers.is_empty());
        assert_eq!(corrected.rows[0].cells, ["name", "city"]);
        assert_eq!(corrected.rows[1].cells, ["Ada", "London"]);
    }

    #[tokio::test]
    async fn structured_json_window_is_bounded_and_valid_when_offset_splits_utf8_and_string_state()
    {
        let (dir, service) = service();
        let target = dir.path().join("minified.json");
        let bytes = r#"{"prefix":"aaaaaaaaaaaaaaaa","city":"Zürich","ok":true}"#.as_bytes();
        std::fs::write(&target, bytes).expect("write JSON fixture");
        let opened = service
            .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
                location: location_dto_for(&target),
                format: fm_transport_dto::StructuredViewFormatDto::Json,
                delimiter: None,
                header_mode: fm_transport_dto::StructuredHeaderModeDto::None,
            })
            .await
            .expect("open JSON");
        let split = bytes
            .windows("ü".len())
            .position(|candidate| candidate == "ü".as_bytes())
            .expect("multibyte fixture") as u64
            + 1;
        let window = service
            .read_structured_json_window(fm_transport_dto::ReadStructuredJsonWindowRequestDto {
                session_id: opened.session_id,
                offset: split,
                length: 24,
            })
            .await
            .expect("read aligned JSON window");
        assert!(window.data.len() <= 24);
        assert!(std::str::from_utf8(&window.data).is_ok());
        assert!(
            window
                .tokens
                .iter()
                .any(|token| token.kind == fm_transport_dto::JsonTokenKindDto::String)
        );
    }

    #[tokio::test]
    async fn structured_session_invalidates_on_revision_change_and_close_cleans_it_up() {
        let (dir, service) = service();
        let target = dir.path().join("revision.csv");
        std::fs::write(&target, b"a,b\n1,2\n").expect("write CSV fixture");
        let opened = service
            .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
                location: location_dto_for(&target),
                format: fm_transport_dto::StructuredViewFormatDto::Csv,
                delimiter: None,
                header_mode: fm_transport_dto::StructuredHeaderModeDto::FirstRow,
            })
            .await
            .expect("open CSV");
        std::fs::write(&target, b"a,b\n9,8\nchanged\n").expect("change source");
        assert!(matches!(
            service
                .structured_view_status(fm_transport_dto::StructuredViewSessionRequestDto {
                    session_id: opened.session_id,
                })
                .await,
            Err(ApplicationError::FileRevisionConflict { .. })
        ));
        service
            .close_structured_view(fm_transport_dto::StructuredViewSessionRequestDto {
                session_id: opened.session_id,
            })
            .await
            .expect("close invalidated session");
        assert!(matches!(
            service
                .structured_view_status(fm_transport_dto::StructuredViewSessionRequestDto {
                    session_id: opened.session_id,
                })
                .await,
            Err(ApplicationError::NotFound)
        ));
    }

    #[tokio::test]
    async fn generated_large_csv_never_returns_an_unbounded_initial_row_set() {
        let (dir, service) = service();
        let target = dir.path().join("large.csv");
        let mut fixture = String::from("id,value\n");
        for index in 0..100_000 {
            use std::fmt::Write as _;
            writeln!(&mut fixture, "{index},value-{index}").expect("append fixture row");
        }
        std::fs::write(&target, fixture).expect("write generated CSV fixture");
        let opened = service
            .open_structured_view(fm_transport_dto::OpenStructuredViewRequestDto {
                location: location_dto_for(&target),
                format: fm_transport_dto::StructuredViewFormatDto::Csv,
                delimiter: None,
                header_mode: fm_transport_dto::StructuredHeaderModeDto::FirstRow,
            })
            .await
            .expect("open large CSV");
        assert_eq!(opened.rows.len(), 200);
        assert!(opened.total_rows.is_none());
        assert!(!opened.indexing_complete);
        service
            .close_structured_view(fm_transport_dto::StructuredViewSessionRequestDto {
                session_id: opened.session_id,
            })
            .await
            .expect("cancel and release session");
    }

    #[tokio::test]
    async fn read_file_range_reports_eof_and_sniffs_binary_only_at_offset_zero() {
        let (dir, service) = service();
        let target = dir.path().join("short.bin");
        std::fs::write(&target, [b'a', b'b', 0, b'c']).expect("write fixture file");

        let first_chunk = service
            .read_file_range(ReadFileRangeRequestDto {
                location: location_dto_for(&target),
                offset: 0,
                length: 1000,
            })
            .await
            .expect("range read must succeed");
        assert_eq!(first_chunk.data, [b'a', b'b', 0, b'c']);
        assert!(first_chunk.eof);
        assert_eq!(first_chunk.probably_binary, Some(true));

        let later_chunk = service
            .read_file_range(ReadFileRangeRequestDto {
                location: location_dto_for(&target),
                offset: 2,
                length: 2,
            })
            .await
            .expect("range read must succeed");
        assert_eq!(later_chunk.probably_binary, None);
    }

    #[tokio::test]
    async fn read_file_range_rejects_a_zero_or_oversized_length() {
        let (dir, service) = service();
        let target = dir.path().join("report.txt");
        std::fs::write(&target, b"contents").expect("write fixture file");

        assert!(matches!(
            service
                .read_file_range(ReadFileRangeRequestDto {
                    location: location_dto_for(&target),
                    offset: 0,
                    length: 0,
                })
                .await,
            Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
        ));
        assert!(matches!(
            service
                .read_file_range(ReadFileRangeRequestDto {
                    location: location_dto_for(&target),
                    offset: 0,
                    length: MAX_RANGE_LENGTH + 1,
                })
                .await,
            Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
        ));
    }

    #[tokio::test]
    async fn editable_file_save_uses_revision_and_preserves_external_changes() {
        let (dir, service) = service();
        let target = dir.path().join("note.json");
        std::fs::write(&target, b"{\"value\":1}").expect("write fixture file");
        let location = location_dto_for(&target);
        let loaded = service
            .load_editable_file(LoadEditableFileRequestDto {
                location: location.clone(),
            })
            .await
            .expect("editable load must succeed");
        assert_eq!(loaded.content, "{\"value\":1}");

        std::fs::write(&target, b"external").expect("simulate external edit");
        let result = service
            .save_editable_file(SaveEditableFileRequestDto {
                location,
                destination: None,
                content: "editor".to_owned(),
                expected_revision: loaded.revision,
                overwrite_conflict: false,
            })
            .await;
        assert!(matches!(
            result,
            Err(ApplicationError::FileRevisionConflict { .. })
        ));
        assert_eq!(
            std::fs::read_to_string(&target).expect("read target"),
            "external"
        );
    }

    #[tokio::test]
    async fn editable_file_explicit_overwrite_is_reported_and_audited() {
        let (dir, service) = service();
        let target = dir.path().join("note.txt");
        std::fs::write(&target, b"one").expect("write fixture file");
        let location = location_dto_for(&target);
        let loaded = service
            .load_editable_file(LoadEditableFileRequestDto {
                location: location.clone(),
            })
            .await
            .expect("load");
        std::fs::write(&target, b"two").expect("external edit");
        let saved = service
            .save_editable_file(SaveEditableFileRequestDto {
                location,
                destination: None,
                content: "three".to_owned(),
                expected_revision: loaded.revision,
                overwrite_conflict: true,
            })
            .await
            .expect("explicit overwrite");
        assert!(saved.overwrote_conflict);
        assert_eq!(
            std::fs::read_to_string(&target).expect("read target"),
            "three"
        );
        let audit =
            std::fs::read_to_string(dir.path().join("settings/audit.jsonl")).expect("audit log");
        assert!(audit.contains("note.txt"));
    }

    #[tokio::test]
    async fn editable_file_load_rejects_binary_and_oversized_files() {
        let (dir, service) = service();
        let binary = dir.path().join("binary.txt");
        std::fs::write(&binary, [1, 0, 2]).expect("write binary fixture");
        assert!(
            service
                .load_editable_file(LoadEditableFileRequestDto {
                    location: location_dto_for(&binary)
                })
                .await
                .is_err()
        );
        let large = dir.path().join("large.txt");
        std::fs::File::create(&large)
            .expect("create large fixture")
            .set_len(MAX_EDITABLE_FILE_BYTES + 1)
            .expect("size fixture");
        assert!(matches!(
            service
                .load_editable_file(LoadEditableFileRequestDto {
                    location: location_dto_for(&large)
                })
                .await,
            Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
        ));
    }

    #[tokio::test]
    async fn editable_file_save_as_creates_a_sibling_without_changing_the_source() {
        let (dir, service) = service();
        let source = dir.path().join("source.txt");
        let destination = dir.path().join("copy.txt");
        std::fs::write(&source, b"source").expect("write fixture");
        let location = location_dto_for(&source);
        let loaded = service
            .load_editable_file(LoadEditableFileRequestDto {
                location: location.clone(),
            })
            .await
            .expect("load");
        service
            .save_editable_file(SaveEditableFileRequestDto {
                location,
                destination: Some(location_dto_for(&destination)),
                content: "copy".to_owned(),
                expected_revision: loaded.revision,
                overwrite_conflict: false,
            })
            .await
            .expect("save as");
        assert_eq!(std::fs::read_to_string(source).expect("source"), "source");
        assert_eq!(
            std::fs::read_to_string(destination).expect("destination"),
            "copy"
        );
    }

    #[tokio::test]
    async fn search_in_file_finds_substring_matches_across_lines() {
        let (dir, service) = service();
        let target = dir.path().join("log.txt");
        std::fs::write(
            &target,
            b"first line\nsecond ERROR line\nthird error line\n",
        )
        .expect("write fixture file");

        let response = service
            .search_in_file(SearchInFileRequestDto {
                location: location_dto_for(&target),
                query: "error".to_owned(),
                regex: false,
                case_sensitive: false,
                whole_word: false,
            })
            .await
            .expect("search must succeed");

        assert_eq!(response.matches.len(), 2);
        assert_eq!(response.matches[0].line_number, 2);
        assert_eq!(response.matches[1].line_number, 3);
        assert!(!response.truncated);
    }

    #[tokio::test]
    async fn search_in_file_whole_word_excludes_matches_inside_a_larger_word() {
        let (dir, service) = service();
        let target = dir.path().join("log.txt");
        std::fs::write(&target, b"cat concatenate cats\n").expect("write fixture file");

        let response = service
            .search_in_file(SearchInFileRequestDto {
                location: location_dto_for(&target),
                query: "cat".to_owned(),
                regex: false,
                case_sensitive: false,
                whole_word: true,
            })
            .await
            .expect("search must succeed");

        assert_eq!(response.matches.len(), 1);
        assert_eq!(response.matches[0].offset, 0);
    }

    #[tokio::test]
    async fn search_in_file_rejects_an_invalid_regex() {
        let (dir, service) = service();
        let target = dir.path().join("log.txt");
        std::fs::write(&target, b"contents").expect("write fixture file");

        assert!(matches!(
            service
                .search_in_file(SearchInFileRequestDto {
                    location: location_dto_for(&target),
                    query: "(unclosed".to_owned(),
                    regex: true,
                    case_sensitive: false,
                    whole_word: false,
                })
                .await,
            Err(ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_))
        ));
    }

    #[tokio::test]
    async fn calculate_folder_size_sums_nested_files_recursively() {
        let (dir, service) = service();
        // A dedicated subdirectory, isolated from whatever `service()` itself writes into the
        // temp dir's root (e.g. its settings file), so the walk only ever sees this test's fixtures.
        let root = dir.path().join("root");
        std::fs::create_dir(&root).expect("create root dir");
        std::fs::write(root.join("top.txt"), [0_u8; 10]).expect("write top-level fixture");
        let nested = root.join("nested");
        std::fs::create_dir(&nested).expect("create nested dir");
        std::fs::write(nested.join("a.txt"), [0_u8; 20]).expect("write nested fixture a");
        std::fs::write(nested.join("b.txt"), [0_u8; 5]).expect("write nested fixture b");
        let deeper = nested.join("deeper");
        std::fs::create_dir(&deeper).expect("create deeper dir");
        std::fs::write(deeper.join("c.txt"), [0_u8; 7]).expect("write deeper fixture c");

        let response = service
            .calculate_folder_size(fm_transport_dto::CalculateFolderSizeRequestDto {
                location: location_dto_for(&root),
            })
            .await
            .expect("calculate_folder_size must succeed");

        assert_eq!(response.total_bytes, 10 + 20 + 5 + 7);
        assert_eq!(response.file_count, 4);
    }

    #[tokio::test]
    async fn calculate_folder_size_reports_not_found_for_a_missing_directory() {
        let (dir, service) = service();
        let missing = dir.path().join("does-not-exist");

        let result = service
            .calculate_folder_size(fm_transport_dto::CalculateFolderSizeRequestDto {
                location: location_dto_for(&missing),
            })
            .await;

        assert!(result.is_err());
    }

    #[tokio::test]
    async fn archive_summary_counts_nested_zip_tar_and_seven_zip_entries() {
        let (dir, service) = service();
        let contents = [
            ("top.txt", b"top".as_slice()),
            ("docs/a.txt", b"alpha"),
            ("docs/nested/b.txt", b"bravo!"),
        ];

        let zip_path = dir.path().join("summary.zip");
        let zip_file = std::fs::File::create(&zip_path).expect("create zip fixture");
        let mut zip_writer = zip::ZipWriter::new(zip_file);
        for (name, bytes) in contents {
            zip_writer
                .start_file(
                    name,
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Deflated),
                )
                .expect("start zip entry");
            zip_writer.write_all(bytes).expect("write zip entry");
        }
        zip_writer.finish().expect("finish zip fixture");

        let tar_path = dir.path().join("summary.tar");
        let tar_file = std::fs::File::create(&tar_path).expect("create tar fixture");
        let mut tar_writer = tar::Builder::new(tar_file);
        for (name, bytes) in contents {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar_writer
                .append_data(&mut header, name, bytes)
                .expect("write tar entry");
        }
        tar_writer.finish().expect("finish tar fixture");

        let seven_path = dir.path().join("summary.7z");
        let mut seven_writer =
            sevenz_rust2::ArchiveWriter::create(&seven_path).expect("create 7z fixture");
        for (name, bytes) in contents {
            seven_writer
                .push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(bytes))
                .expect("write 7z entry");
        }
        seven_writer.finish().expect("finish 7z fixture");

        for (path, format, compressed_size_known) in [
            (&zip_path, "zip", true),
            (&tar_path, "tar", false),
            (&seven_path, "7z", true),
        ] {
            let summary = service
                .archive_summary(ArchiveSummaryRequestDto {
                    location: location_dto_for(path),
                })
                .await
                .expect("archive summary must succeed");
            assert_eq!(summary.format, format);
            assert_eq!(summary.file_count, 3);
            assert_eq!(summary.directory_count, 2);
            assert_eq!(summary.uncompressed_size, 14);
            assert_eq!(summary.compressed_size.is_some(), compressed_size_known);
        }
    }

    #[tokio::test]
    async fn disk_usage_scan_builds_a_hierarchy_and_deduplicates_hardlinks() {
        let (dir, service) = service();
        let root = dir.path().join("usage");
        let nested = root.join("nested");
        std::fs::create_dir_all(&nested).expect("create fixture directories");
        let original = root.join("shared.bin");
        std::fs::write(&original, [7_u8; 13]).expect("write fixture file");
        std::fs::hard_link(&original, nested.join("shared-too.bin")).expect("create hardlink");
        std::fs::write(nested.join("unique.txt"), [3_u8; 5]).expect("write unique fixture");

        let response = service
            .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
                workspace_id: Uuid::new_v4(),
                scan_id: Uuid::new_v4(),
                location: location_dto_for(&root),
                expand_root: false,
            })
            .await
            .expect("disk-usage scan must succeed");

        assert_eq!(
            response.root.kind,
            fm_transport_dto::DiskUsageNodeKindDto::Directory
        );
        fn file_total(node: &fm_transport_dto::DiskUsageNodeDto) -> u64 {
            if node.kind == fm_transport_dto::DiskUsageNodeKindDto::Directory {
                node.children.iter().map(file_total).sum()
            } else {
                node.logical_bytes
            }
        }
        fn child_totals_fit(node: &fm_transport_dto::DiskUsageNodeDto) -> bool {
            let logical_children = node
                .children
                .iter()
                .map(|child| child.logical_bytes)
                .sum::<u64>();
            let physical_children = node
                .children
                .iter()
                .map(|child| child.physical_bytes)
                .sum::<u64>();
            logical_children <= node.logical_bytes
                && physical_children <= node.physical_bytes
                && node.children.iter().all(child_totals_fit)
        }

        assert_eq!(file_total(&response.root), 18);
        assert!(response.root.logical_bytes >= 18);
        assert!(child_totals_fit(&response.root));
        assert_eq!(response.root.children.len(), 2);
        assert!(
            response
                .root
                .children
                .iter()
                .any(|child| child.name == "nested" && !child.children.is_empty())
        );
    }

    #[tokio::test]
    async fn disk_usage_scan_keeps_sizes_beyond_the_display_depth_cap() {
        let (dir, service) = service();
        let root = dir.path().join("deep-usage");
        let mut left = root.join("left");
        let mut right = root.join("right");
        for level in 0..14 {
            left = left.join(format!("level-{level}"));
            right = right.join(format!("level-{level}"));
            std::fs::create_dir_all(&left).expect("create left fixture directory");
            std::fs::create_dir_all(&right).expect("create right fixture directory");
        }
        let original = root.join("shallow.bin");
        std::fs::write(&original, [9_u8; 17]).expect("write shallow fixture");
        std::fs::hard_link(&original, left.join("deep.bin")).expect("create first deep hardlink");
        std::fs::hard_link(&original, right.join("deep-too.bin"))
            .expect("create second deep hardlink");
        fn deduplicated_logical_size(
            path: &Path,
            seen_files: &mut HashSet<fm_checksum::FileIdentity>,
        ) -> u64 {
            let metadata = std::fs::symlink_metadata(path).expect("fixture metadata");
            if metadata.is_dir() {
                metadata.len()
                    + std::fs::read_dir(path)
                        .expect("read fixture directory")
                        .map(|entry| {
                            deduplicated_logical_size(
                                &entry.expect("fixture entry").path(),
                                seen_files,
                            )
                        })
                        .sum::<u64>()
            } else if fm_checksum::FileIdentity::of_path(path)
                .is_some_and(|identity| !seen_files.insert(identity))
            {
                0
            } else {
                metadata.len()
            }
        }
        let expected_logical =
            deduplicated_logical_size(&root, &mut HashSet::<fm_checksum::FileIdentity>::new());

        let response = service
            .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
                workspace_id: Uuid::new_v4(),
                scan_id: Uuid::new_v4(),
                location: location_dto_for(&root),
                expand_root: false,
            })
            .await
            .expect("deep disk-usage scan must succeed");

        assert_eq!(response.root.logical_bytes, expected_logical);
        fn child_totals_fit(node: &fm_transport_dto::DiskUsageNodeDto) -> bool {
            node.children
                .iter()
                .map(|child| child.logical_bytes)
                .sum::<u64>()
                <= node.logical_bytes
                && node
                    .children
                    .iter()
                    .map(|child| child.physical_bytes)
                    .sum::<u64>()
                    <= node.physical_bytes
                && node.children.iter().all(child_totals_fit)
        }
        assert!(child_totals_fit(&response.root));
    }

    #[tokio::test]
    async fn disk_usage_scan_bounds_wide_directory_responses() {
        let (dir, service) = service();
        let root = dir.path().join("wide-usage");
        std::fs::create_dir(&root).expect("create fixture directory");
        for index in 0..2055 {
            std::fs::write(root.join(format!("file-{index:04}.bin")), [1_u8])
                .expect("write fixture file");
        }

        let response = service
            .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
                workspace_id: Uuid::new_v4(),
                scan_id: Uuid::new_v4(),
                location: location_dto_for(&root),
                expand_root: false,
            })
            .await
            .expect("wide disk-usage scan must succeed");

        assert_eq!(response.root.children.len(), 2048);
        assert!(
            response
                .root
                .children
                .iter()
                .any(|child| child.name == "Small files (8)")
        );
        assert_eq!(
            response
                .root
                .children
                .iter()
                .map(|child| child.logical_bytes)
                .sum::<u64>(),
            2055
        );
    }

    #[tokio::test]
    async fn disk_usage_scan_streams_workspace_scoped_ordered_snapshots() {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let events = EventBus::default();
        let service = FileManagerService::from_config(
            ServiceConfig::new(
                RuntimeKindDto::BrowserServer,
                dir.path(),
                dir.path().join("settings"),
            )
            .events(events.clone()),
        );
        let root = dir.path().join("progressive-usage");
        std::fs::create_dir(&root).expect("create fixture directory");
        for name in ["charlie.bin", "alpha.bin", "bravo.bin"] {
            std::fs::write(root.join(name), [1_u8; 8]).expect("write fixture file");
        }
        let workspace_id = Uuid::new_v4();
        let scan_id = Uuid::new_v4();
        let mut subscription = events.subscribe(
            SessionId::new("disk-usage-test"),
            [workspace_id.into()],
            None,
        );

        let response = service
            .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
                workspace_id,
                scan_id,
                location: location_dto_for(&root),
                expand_root: false,
            })
            .await
            .expect("disk-usage scan must succeed");

        let mut snapshots = Vec::new();
        let mut saw_finalizing = false;
        let mut latest_progress_names = Vec::new();
        loop {
            let SubscriptionEvent::Event(envelope) = subscription
                .recv()
                .await
                .expect("disk-usage progress event")
            else {
                panic!("expected an event envelope");
            };
            assert_eq!(envelope.workspace_id, Some(workspace_id.into()));
            let (event_scan_id, root, is_complete) = match envelope.payload {
                BackendEventPayload::DiskUsageProgress {
                    scan_id,
                    tree,
                    is_complete,
                    ..
                } => (
                    scan_id,
                    crate::disk_usage::node_from_event_tree(tree),
                    is_complete,
                ),
                BackendEventPayload::DiskUsageFinalizing {
                    scan_id: finalizing_scan_id,
                    scanned_entries,
                } => {
                    assert_eq!(finalizing_scan_id, scan_id);
                    assert_eq!(scanned_entries, 3);
                    assert_eq!(
                        latest_progress_names,
                        ["alpha.bin", "bravo.bin", "charlie.bin"]
                    );
                    saw_finalizing = true;
                    continue;
                }
                _ => continue,
            };
            assert_eq!(event_scan_id, scan_id);
            latest_progress_names = root
                .children
                .iter()
                .map(|child| child.name.clone())
                .collect();
            snapshots.push((root, is_complete));
            if is_complete {
                break;
            }
        }

        assert_eq!(snapshots[0].0.children.len(), 1);
        assert!(!snapshots[0].1);
        assert!(saw_finalizing);
        assert!(snapshots.last().expect("final snapshot").1);
        let final_names = snapshots
            .last()
            .expect("final snapshot")
            .0
            .children
            .iter()
            .map(|child| child.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(final_names, ["alpha.bin", "bravo.bin", "charlie.bin"]);
        assert_eq!(snapshots.last().expect("final snapshot").0, response.root);
    }

    #[tokio::test]
    async fn disk_usage_scan_collapses_heavy_directories_and_can_expand_its_root() {
        let (dir, service) = service();
        let root = dir.path().join(".git");
        let nested = root.join("node_modules");
        std::fs::create_dir_all(&nested).expect("create fixture directories");
        std::fs::write(root.join("config"), [2_u8; 7]).expect("write root fixture");
        std::fs::write(nested.join("package.bin"), [3_u8; 11]).expect("write nested fixture");

        let collapsed = service
            .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
                workspace_id: Uuid::new_v4(),
                scan_id: Uuid::new_v4(),
                location: location_dto_for(&root),
                expand_root: false,
            })
            .await
            .expect("collapsed disk-usage scan must succeed");
        assert!(collapsed.root.collapsed);
        assert!(collapsed.root.children.is_empty());
        assert!(collapsed.root.logical_bytes >= 18);

        let expanded = service
            .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
                workspace_id: Uuid::new_v4(),
                scan_id: Uuid::new_v4(),
                location: location_dto_for(&root),
                expand_root: true,
            })
            .await
            .expect("expanded disk-usage scan must succeed");
        assert!(!expanded.root.collapsed);
        let nested = expanded
            .root
            .children
            .iter()
            .find(|child| child.name == "node_modules")
            .expect("nested heavy directory");
        assert!(nested.collapsed);
        assert!(nested.children.is_empty());
        assert!(nested.logical_bytes >= 11);
        assert_eq!(expanded.root.logical_bytes, collapsed.root.logical_bytes);
        assert_eq!(expanded.root.physical_bytes, collapsed.root.physical_bytes);
    }

    #[tokio::test]
    async fn empty_disk_usage_scan_emits_only_its_final_snapshot() {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let events = EventBus::default();
        let service = FileManagerService::from_config(
            ServiceConfig::new(
                RuntimeKindDto::BrowserServer,
                dir.path(),
                dir.path().join("settings"),
            )
            .events(events.clone()),
        );
        let root = dir.path().join("empty-usage");
        std::fs::create_dir(&root).expect("create empty fixture directory");
        let workspace_id = Uuid::new_v4();
        let scan_id = Uuid::new_v4();
        let mut subscription = events.subscribe(
            SessionId::new("empty-disk-usage-test"),
            [workspace_id.into()],
            None,
        );

        service
            .scan_disk_usage(fm_transport_dto::ScanDiskUsageRequestDto {
                workspace_id,
                scan_id,
                location: location_dto_for(&root),
                expand_root: false,
            })
            .await
            .expect("empty disk-usage scan must succeed");

        let SubscriptionEvent::Event(envelope) =
            subscription.recv().await.expect("final disk-usage event")
        else {
            panic!("expected an event envelope");
        };
        assert!(matches!(
            envelope.payload,
            BackendEventPayload::DiskUsageProgress {
                scan_id: event_scan_id,
                is_complete: true,
                ..
            } if event_scan_id == scan_id
        ));
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(25), subscription.recv())
                .await
                .is_err()
        );
    }

    /// A platform adapter test double reporting a hand-picked, non-uniform
    /// set of capabilities, so `runtime_capabilities` tests can distinguish
    /// "derives from the adapter" from "always reports every flag the same
    /// way" - a fixture where every flag were true or every flag were false
    /// would pass even if the mapping from bit to DTO field were wrong.
    #[derive(Debug, Clone, Copy)]
    struct StubPlatformAdapter;

    impl fm_platform::PlatformAdapter for StubPlatformAdapter {
        fn capabilities(&self) -> PlatformCapabilities {
            PlatformCapabilities::TRASH
                | PlatformCapabilities::OPEN_TERMINAL
                | PlatformCapabilities::NATIVE_DRAG_OUT
        }
    }

    #[test]
    fn runtime_capabilities_are_derived_from_the_injected_platform_adapter() {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let service = FileManagerService::from_config(
            ServiceConfig::new(
                RuntimeKindDto::Tauri,
                dir.path(),
                dir.path().join("settings"),
            )
            .events(EventBus::default())
            .platform(Arc::new(StubPlatformAdapter)),
        );
        let capabilities = service.runtime_capabilities();

        assert!(capabilities.system_trash);
        assert!(capabilities.open_terminal);
        assert!(capabilities.native_drag_out);
        assert!(!capabilities.native_menus);
        assert!(!capabilities.native_file_icons);
        assert!(!capabilities.native_thumbnails);
        assert!(!capabilities.reveal_in_system_file_manager);
    }

    /// A platform adapter test double reporting a fixed volume capacity
    /// (task 0096), so `list_directory` tests can distinguish "the service
    /// actually calls into the adapter and forwards its result" from a
    /// coincidentally-passing empty default.
    #[derive(Debug, Clone, Copy)]
    struct VolumeCapacityPlatformAdapter {
        capabilities: PlatformCapabilities,
    }

    impl fm_platform::PlatformAdapter for VolumeCapacityPlatformAdapter {
        fn capabilities(&self) -> PlatformCapabilities {
            self.capabilities
        }

        fn volume_capacity(
            &self,
            _path: &Path,
        ) -> Result<fm_platform::VolumeCapacity, fm_platform::PlatformError> {
            Ok(fm_platform::VolumeCapacity {
                total_bytes: 1_000_000_000_000,
                available_bytes: 616_040_000_000,
            })
        }
    }

    fn list_directory_request(location: Location) -> ListDirectoryRequest {
        ListDirectoryRequest {
            workspace_id: fm_domain::WorkspaceId::new().into(),
            pane_id: fm_domain::PaneId::new().into(),
            request_id: Uuid::new_v4(),
            location: location.into(),
            continuation_token: None,
            sort: Vec::new(),
            show_hidden: false,
            folders_first: true,
            show_git_status: false,
        }
    }

    #[tokio::test]
    async fn list_directory_attaches_volume_capacity_when_the_platform_adapter_supports_it() {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let service = FileManagerService::from_config(
            ServiceConfig::new(
                RuntimeKindDto::BrowserServer,
                dir.path(),
                dir.path().join("settings"),
            )
            .events(EventBus::default())
            .platform(Arc::new(VolumeCapacityPlatformAdapter {
                capabilities: PlatformCapabilities::VOLUME_CAPACITY,
            })),
        );
        let location = Location::from_native_path(dir.path()).expect("native path location");

        let snapshot = service
            .list_directory(list_directory_request(location))
            .await
            .expect("list directory");

        let capacity = snapshot
            .volume_capacity
            .expect("volume capacity must be attached");
        assert_eq!(capacity.total_bytes, 1_000_000_000_000);
        assert_eq!(capacity.available_bytes, 616_040_000_000);
    }

    #[tokio::test]
    async fn list_directory_omits_volume_capacity_when_the_adapter_lacks_the_capability() {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let service = FileManagerService::from_config(
            ServiceConfig::new(
                RuntimeKindDto::BrowserServer,
                dir.path(),
                dir.path().join("settings"),
            )
            .events(EventBus::default())
            .platform(Arc::new(VolumeCapacityPlatformAdapter {
                capabilities: PlatformCapabilities::empty(),
            })),
        );
        let location = Location::from_native_path(dir.path()).expect("native path location");

        let snapshot = service
            .list_directory(list_directory_request(location))
            .await
            .expect("list directory");

        assert!(snapshot.volume_capacity.is_none());
    }

    #[tokio::test]
    async fn list_directory_omits_volume_capacity_for_a_non_local_location() {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let service = FileManagerService::from_config(
            ServiceConfig::new(
                RuntimeKindDto::BrowserServer,
                dir.path(),
                dir.path().join("settings"),
            )
            .events(EventBus::default())
            .platform(Arc::new(VolumeCapacityPlatformAdapter {
                capabilities: PlatformCapabilities::VOLUME_CAPACITY,
            })),
        );
        // A search location has no backing native path, so capacity lookup must
        // degrade gracefully rather than erroring the whole listing.
        let location = Location::new(
            fm_domain::ProviderId::new("search"),
            "search://local/example-search",
        );

        let capacity = volume_capacity(&service.platform, &location).await;

        assert!(capacity.is_none());
    }

    #[tokio::test]
    async fn list_directory_children_returns_only_directories() {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let content_root = dir.path().join("content");
        std::fs::create_dir(&content_root).expect("create content root");
        std::fs::create_dir(content_root.join("child")).expect("create child dir");
        std::fs::write(content_root.join("file.txt"), b"contents").expect("create file");
        let service = FileManagerService::new(
            RuntimeKindDto::BrowserServer,
            dir.path().join("workspaces"),
            dir.path().join("settings"),
        );
        let location = Location::from_native_path(&content_root).expect("native path location");

        let children = service
            .list_directory_children(fm_transport_dto::ListDirectoryChildrenRequest {
                location: location.into(),
                show_hidden: false,
            })
            .await
            .expect("list directory children");

        assert_eq!(children.len(), 1);
        assert_eq!(children[0].name, "child");
    }

    /// A platform adapter test double reporting a fixed set of mounted
    /// volumes (task 0144), so `volumes` tests can distinguish "the service
    /// actually calls into the adapter and forwards its result" from a
    /// coincidentally-passing empty default.
    #[derive(Debug, Clone, Copy)]
    struct MountedVolumesPlatformAdapter {
        capabilities: PlatformCapabilities,
    }

    impl fm_platform::PlatformAdapter for MountedVolumesPlatformAdapter {
        fn capabilities(&self) -> PlatformCapabilities {
            self.capabilities
        }

        fn mounted_volumes(
            &self,
        ) -> Result<Vec<fm_platform::MountedVolume>, fm_platform::PlatformError> {
            // Platform-native root: `from_native_path` rejects `/` on Windows (no drive letter).
            #[cfg(windows)]
            let mount_point = PathBuf::from(r"C:\");
            #[cfg(not(windows))]
            let mount_point = PathBuf::from("/");

            Ok(vec![fm_platform::MountedVolume {
                name: "Macintosh HD".to_owned(),
                mount_point,
            }])
        }
    }

    #[tokio::test]
    async fn volumes_are_surfaced_when_the_platform_adapter_supports_it() {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let service = FileManagerService::from_config(
            ServiceConfig::new(
                RuntimeKindDto::BrowserServer,
                dir.path(),
                dir.path().join("settings"),
            )
            .events(EventBus::default())
            .platform(Arc::new(MountedVolumesPlatformAdapter {
                capabilities: PlatformCapabilities::MOUNTED_VOLUMES,
            })),
        );

        let volumes = service.volumes().await.expect("volumes discovered");

        assert_eq!(volumes.len(), 1);
        assert_eq!(volumes[0].name, "Macintosh HD");
        assert_eq!(volumes[0].location.provider_id, "local");
    }

    #[tokio::test]
    async fn volumes_are_empty_when_the_adapter_lacks_the_capability() {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let service = FileManagerService::from_config(
            ServiceConfig::new(
                RuntimeKindDto::BrowserServer,
                dir.path(),
                dir.path().join("settings"),
            )
            .events(EventBus::default())
            .platform(Arc::new(MountedVolumesPlatformAdapter {
                capabilities: PlatformCapabilities::empty(),
            })),
        );

        let volumes = service.volumes().await.expect("volumes discovered");

        assert!(volumes.is_empty());
    }

    /// A platform adapter test double that records every call it receives
    /// (task 0061), so `invoke_action`'s platform dispatch can be asserted
    /// end to end: which path was passed (verifying `Location`
    /// parsing/round-tripping never mangles spaces, quotes or Unicode
    /// instead of shell-interpolating a string), and what terminal command
    /// override was forwarded from settings.
    struct RecordingPlatformAdapter {
        capabilities: PlatformCapabilities,
        opened: Mutex<Vec<PathBuf>>,
        opened_with_chooser: Mutex<Vec<PathBuf>>,
        quick_looked: Mutex<Vec<PathBuf>>,
        revealed: Mutex<Vec<PathBuf>>,
        terminals: Mutex<Vec<(PathBuf, Option<String>)>>,
        edited: Mutex<Vec<(PathBuf, Option<String>)>>,
        trashed: Mutex<Vec<PathBuf>>,
        open_error: Mutex<Option<fm_platform::PlatformError>>,
        trash_error: Mutex<Option<fm_platform::PlatformError>>,
        installed_menus: Mutex<Vec<fm_domain::NativeMenuSpec>>,
        install_native_menu_error: Mutex<Option<fm_platform::PlatformError>>,
        uninstall_plan: Mutex<
            Option<Result<fm_platform::ApplicationUninstallPlan, fm_platform::PlatformError>>,
        >,
        dock_icon_removal: Mutex<Option<Result<bool, fm_platform::PlatformError>>>,
    }

    impl RecordingPlatformAdapter {
        fn new(capabilities: PlatformCapabilities) -> Self {
            Self {
                capabilities,
                opened: Mutex::new(Vec::new()),
                opened_with_chooser: Mutex::new(Vec::new()),
                quick_looked: Mutex::new(Vec::new()),
                revealed: Mutex::new(Vec::new()),
                terminals: Mutex::new(Vec::new()),
                edited: Mutex::new(Vec::new()),
                trashed: Mutex::new(Vec::new()),
                open_error: Mutex::new(None),
                trash_error: Mutex::new(None),
                installed_menus: Mutex::new(Vec::new()),
                install_native_menu_error: Mutex::new(None),
                uninstall_plan: Mutex::new(None),
                dock_icon_removal: Mutex::new(None),
            }
        }

        fn set_next_uninstall_plan(
            &self,
            result: Result<fm_platform::ApplicationUninstallPlan, fm_platform::PlatformError>,
        ) {
            *self
                .uninstall_plan
                .lock()
                .expect("lock must not be poisoned") = Some(result);
        }

        fn set_next_dock_icon_removal(&self, result: Result<bool, fm_platform::PlatformError>) {
            *self
                .dock_icon_removal
                .lock()
                .expect("lock must not be poisoned") = Some(result);
        }

        fn fail_next_open_with(&self, error: fm_platform::PlatformError) {
            *self.open_error.lock().expect("lock must not be poisoned") = Some(error);
        }

        fn fail_next_trash_with(&self, error: fm_platform::PlatformError) {
            *self.trash_error.lock().expect("lock must not be poisoned") = Some(error);
        }

        fn fail_next_install_native_menu_with(&self, error: fm_platform::PlatformError) {
            *self
                .install_native_menu_error
                .lock()
                .expect("lock must not be poisoned") = Some(error);
        }
    }

    impl fm_platform::PlatformAdapter for RecordingPlatformAdapter {
        fn capabilities(&self) -> PlatformCapabilities {
            self.capabilities
        }

        fn open_with_default_application(
            &self,
            path: &Path,
        ) -> Result<(), fm_platform::PlatformError> {
            if let Some(error) = self
                .open_error
                .lock()
                .expect("lock must not be poisoned")
                .take()
            {
                return Err(error);
            }
            self.opened
                .lock()
                .expect("lock must not be poisoned")
                .push(path.to_path_buf());
            Ok(())
        }

        fn reveal_in_file_manager(&self, path: &Path) -> Result<(), fm_platform::PlatformError> {
            self.revealed
                .lock()
                .expect("lock must not be poisoned")
                .push(path.to_path_buf());
            Ok(())
        }

        fn trash(&self, path: &Path) -> Result<(), fm_platform::PlatformError> {
            if let Some(error) = self
                .trash_error
                .lock()
                .expect("lock must not be poisoned")
                .take()
            {
                return Err(error);
            }
            self.trashed
                .lock()
                .expect("lock must not be poisoned")
                .push(path.to_path_buf());
            Ok(())
        }

        fn open_terminal(
            &self,
            path: &Path,
            command_override: Option<&str>,
        ) -> Result<(), fm_platform::PlatformError> {
            self.terminals
                .lock()
                .expect("lock must not be poisoned")
                .push((path.to_path_buf(), command_override.map(str::to_owned)));
            Ok(())
        }

        fn open_in_text_editor(
            &self,
            path: &Path,
            command_override: Option<&str>,
        ) -> Result<(), fm_platform::PlatformError> {
            self.edited
                .lock()
                .expect("lock must not be poisoned")
                .push((path.to_path_buf(), command_override.map(str::to_owned)));
            Ok(())
        }

        fn open_with_chooser(&self, path: &Path) -> Result<(), fm_platform::PlatformError> {
            self.opened_with_chooser
                .lock()
                .expect("lock must not be poisoned")
                .push(path.to_path_buf());
            Ok(())
        }

        fn quick_look(&self, path: &Path) -> Result<(), fm_platform::PlatformError> {
            self.quick_looked
                .lock()
                .expect("lock must not be poisoned")
                .push(path.to_path_buf());
            Ok(())
        }

        fn install_native_menu(
            &self,
            spec: &fm_domain::NativeMenuSpec,
            on_action: Arc<dyn Fn(String) + Send + Sync>,
        ) -> Result<(), fm_platform::PlatformError> {
            if let Some(error) = self
                .install_native_menu_error
                .lock()
                .expect("lock must not be poisoned")
                .take()
            {
                return Err(error);
            }
            self.installed_menus
                .lock()
                .expect("lock must not be poisoned")
                .push(spec.clone());
            // Exercises the wiring end to end: a real caller's `on_action`
            // would forward this to the frontend over a Tauri `Channel`.
            on_action("recorded-action-id".to_owned());
            Ok(())
        }

        fn plan_application_uninstall(
            &self,
            bundle_path: &Path,
        ) -> Result<fm_platform::ApplicationUninstallPlan, fm_platform::PlatformError> {
            self.uninstall_plan
                .lock()
                .expect("lock must not be poisoned")
                .take()
                .unwrap_or_else(|| {
                    Ok(fm_platform::ApplicationUninstallPlan {
                        bundle_identifier: None,
                        product_name: bundle_path
                            .file_stem()
                            .map(|stem| stem.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        related_files: Vec::new(),
                    })
                })
        }

        fn remove_application_dock_icon(
            &self,
            _bundle_path: &Path,
        ) -> Result<bool, fm_platform::PlatformError> {
            self.dock_icon_removal
                .lock()
                .expect("lock must not be poisoned")
                .take()
                .unwrap_or(Ok(false))
        }
    }

    /// Builds a service backed by a [`RecordingPlatformAdapter`] reporting
    /// every platform capability task 0061/0043 cares about, and returns the
    /// adapter (still owned via a second `Arc`) so tests can inspect what it
    /// recorded.
    fn service_with_recording_adapter() -> (
        tempfile::TempDir,
        FileManagerService,
        Arc<RecordingPlatformAdapter>,
    ) {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let adapter = Arc::new(RecordingPlatformAdapter::new(
            PlatformCapabilities::OPEN_WITH_DEFAULT_APPLICATION
                | PlatformCapabilities::REVEAL_IN_FILE_MANAGER
                | PlatformCapabilities::OPEN_TERMINAL
                | PlatformCapabilities::TRASH
                | PlatformCapabilities::QUICK_LOOK,
        ));
        let service = FileManagerService::from_config(
            ServiceConfig::new(
                RuntimeKindDto::Tauri,
                dir.path(),
                dir.path().join("settings"),
            )
            .events(EventBus::default())
            .platform(adapter.clone()),
        );
        (dir, service, adapter)
    }

    fn single_selection_context() -> fm_transport_dto::ActionInvocationContextDto {
        fm_transport_dto::ActionInvocationContextDto {
            selected_entry_ids: vec![uuid::Uuid::new_v4()],
            ..Default::default()
        }
    }

    #[test]
    fn invoke_action_opens_the_uri_parameters_path_with_the_default_application() {
        let (dir, service, adapter) = service_with_recording_adapter();
        // Spaces, single/double quotes and non-ASCII must round-trip exactly:
        // this proves the dispatch parses the URI via `Location` rather than
        // building a shell command string.
        let target = dir.path().join("with spaces & 'quotes' café.txt");
        std::fs::write(&target, b"contents").expect("write fixture file");
        let uri = Location::from_native_path(&target)
            .expect("path must convert to a location")
            .uri;

        let result = service
            .invoke_action(
                "core.open".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": uri })),
                    context: single_selection_context(),
                },
                None,
            )
            .expect("core.open must dispatch to the platform adapter");

        assert!(result.invoked);
        assert!(result.operation_id.is_none());
        assert_eq!(adapter.opened.lock().unwrap().as_slice(), [target]);
    }

    #[test]
    fn invoke_action_reveals_the_uri_parameters_path() {
        let (dir, service, adapter) = service_with_recording_adapter();
        let target = dir.path().join("report.pdf");
        let uri = Location::from_native_path(&target)
            .expect("path must convert to a location")
            .uri;

        service
            .invoke_action(
                "core.revealInSystemFileManager".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": uri })),
                    context: single_selection_context(),
                },
                None,
            )
            .expect("core.revealInSystemFileManager must dispatch to the platform adapter");

        assert_eq!(adapter.revealed.lock().unwrap().as_slice(), [target]);
    }

    #[test]
    fn invoke_action_open_terminal_forwards_the_configured_terminal_command_override() {
        let (dir, service, adapter) = service_with_recording_adapter();
        let mut settings = service.get_settings();
        settings.terminal_command = Some("alacritty".to_owned());
        service
            .update_settings(settings)
            .expect("settings update must succeed");
        let uri = Location::from_native_path(dir.path())
            .expect("path must convert to a location")
            .uri;

        service
            .invoke_action(
                "core.openTerminal".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": uri })),
                    context: fm_transport_dto::ActionInvocationContextDto::default(),
                },
                None,
            )
            .expect("core.openTerminal must dispatch to the platform adapter");

        assert_eq!(
            adapter.terminals.lock().unwrap().as_slice(),
            [(dir.path().to_path_buf(), Some("alacritty".to_owned()))]
        );
    }

    #[test]
    fn invoke_action_open_terminal_with_launches_only_a_configured_terminal() {
        let (dir, service, adapter) = service_with_recording_adapter();
        let mut settings = service.get_settings();
        settings.terminal_apps = vec![fm_transport_dto::TerminalAppDto {
            name: "Ghostty".to_owned(),
            command: "Ghostty".to_owned(),
        }];
        service
            .update_settings(settings)
            .expect("settings update must succeed");
        let uri = Location::from_native_path(dir.path())
            .expect("path must convert to a location")
            .uri;
        let invoke = |parameters: serde_json::Value| {
            service.invoke_action(
                "core.openTerminalWith".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(parameters),
                    context: fm_transport_dto::ActionInvocationContextDto::default(),
                },
                None,
            )
        };

        invoke(serde_json::json!({ "uri": uri, "terminal": "Ghostty" }))
            .expect("a configured terminal must launch");
        assert_eq!(
            adapter.terminals.lock().unwrap().as_slice(),
            [(dir.path().to_path_buf(), Some("Ghostty".to_owned()))]
        );

        // The client names a terminal; it can never supply the command itself.
        assert!(invoke(serde_json::json!({ "uri": uri, "terminal": "rm -rf /" })).is_err());
        assert!(invoke(serde_json::json!({ "uri": uri })).is_err());
        assert_eq!(adapter.terminals.lock().unwrap().len(), 1);
    }

    #[test]
    fn invoke_action_views_the_uri_parameters_path_with_the_default_application() {
        // core.view (task 0087) is a documented stopgap that dispatches
        // exactly like core.open until a real in-app viewer (task 0088) exists.
        let (dir, service, adapter) = service_with_recording_adapter();
        let target = dir.path().join("report.pdf");
        let uri = Location::from_native_path(&target)
            .expect("path must convert to a location")
            .uri;

        service
            .invoke_action(
                "core.view".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": uri })),
                    context: single_selection_context(),
                },
                None,
            )
            .expect("core.view must dispatch to the platform adapter");

        assert_eq!(adapter.opened.lock().unwrap().as_slice(), [target]);
    }

    #[test]
    fn invoke_action_open_with_shows_the_chooser_not_the_default_application() {
        // core.openWith (task 0061 follow-up) dispatches to the platform
        // adapter's distinct open_with_chooser method, not the same
        // open_with_default_application path as core.open/core.view.
        let (dir, service, adapter) = service_with_recording_adapter();
        let target = dir.path().join("report.pdf");
        let uri = Location::from_native_path(&target)
            .expect("path must convert to a location")
            .uri;

        service
            .invoke_action(
                "core.openWith".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": uri })),
                    context: single_selection_context(),
                },
                None,
            )
            .expect("core.openWith must dispatch to the platform adapter");

        assert_eq!(
            adapter.opened_with_chooser.lock().unwrap().as_slice(),
            [target]
        );
        assert!(
            adapter.opened.lock().unwrap().is_empty(),
            "core.openWith must not dispatch through open_with_default_application"
        );
    }

    #[test]
    fn invoke_action_quick_looks_the_native_unicode_path() {
        let (dir, service, adapter) = service_with_recording_adapter();
        let target = dir.path().join("résumé 'final'.pdf");
        let uri = Location::from_native_path(&target)
            .expect("path must convert to a location")
            .uri;

        service
            .invoke_action(
                "core.quickLook".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": uri })),
                    context: single_selection_context(),
                },
                None,
            )
            .expect("core.quickLook must dispatch to the platform adapter");

        assert_eq!(
            adapter.quick_looked.lock().unwrap().as_slice(),
            [target],
            "the native path must be preserved without shell interpolation"
        );
    }

    #[test]
    fn invoke_action_quick_look_rejects_non_local_locations() {
        let (_dir, service, adapter) = service_with_recording_adapter();

        let error = service
            .invoke_action(
                "core.quickLook".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({
                        "uri": format!("sftp://{}/report.pdf", uuid::Uuid::new_v4())
                    })),
                    context: single_selection_context(),
                },
                None,
            )
            .expect_err("Quick Look must not materialize remote files");

        assert_eq!(
            error,
            ApplicationError::ActionUnavailable(ActionId::new("core.quickLook"))
        );
        assert!(adapter.quick_looked.lock().unwrap().is_empty());
    }

    #[test]
    fn invoke_action_edit_opens_the_uri_parameters_path_in_a_text_editor() {
        let (dir, service, adapter) = service_with_recording_adapter();
        let target = dir.path().join("notes.txt");
        let uri = Location::from_native_path(&target)
            .expect("path must convert to a location")
            .uri;

        service
            .invoke_action(
                "core.edit".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": uri })),
                    context: single_selection_context(),
                },
                None,
            )
            .expect("core.edit must dispatch to the platform adapter");

        assert_eq!(adapter.edited.lock().unwrap().as_slice(), [(target, None)]);
    }

    #[test]
    fn invoke_action_edit_forwards_the_configured_editor_command_override() {
        let (dir, service, adapter) = service_with_recording_adapter();
        let mut settings = service.get_settings();
        settings.editor_command = Some("code --wait".to_owned());
        service
            .update_settings(settings)
            .expect("settings update must succeed");
        let target = dir.path().join("notes.txt");
        let uri = Location::from_native_path(&target)
            .expect("path must convert to a location")
            .uri;

        service
            .invoke_action(
                "core.edit".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": uri })),
                    context: single_selection_context(),
                },
                None,
            )
            .expect("core.edit must dispatch to the platform adapter");

        assert_eq!(
            adapter.edited.lock().unwrap().as_slice(),
            [(target, Some("code --wait".to_owned()))]
        );
    }

    /// Builds a `Trash` request targeting the given native paths.
    fn trash_request(paths: &[&std::path::Path]) -> StartOperationRequestDto {
        StartOperationRequestDto {
            operation_type: OperationKindDto::Trash,
            sources: paths
                .iter()
                .map(|path| {
                    Location::from_native_path(path)
                        .expect("path must convert to a location")
                        .into()
                })
                .collect(),
            destination: None,
            destinations: vec![],
            conflict_policy: OperationConflictPolicyDto::Ask,
            name: None,
            archive_format: None,
            archive_compression_level: None,
            create_intermediate_directories: false,
            initial_content: None,
            skip_space_check: false,
            image_metadata_edit: None,
            attribute_change: None,
            split_file: None,
            geo_transform: None,
            symlink_policy: Default::default(),
            permanent_delete_confirmed: false,
            override_read_only: false,
            link: None,
            verify_transfer: false,
        }
    }

    struct RestorableTrashAdapter {
        directory: PathBuf,
    }

    impl fm_platform::PlatformAdapter for RestorableTrashAdapter {
        fn capabilities(&self) -> PlatformCapabilities {
            PlatformCapabilities::TRASH
        }

        fn trash_with_restore_location(
            &self,
            path: &Path,
        ) -> Result<Option<PathBuf>, fm_platform::PlatformError> {
            std::fs::create_dir_all(&self.directory).map_err(|_| {
                fm_platform::PlatformError::Io {
                    message: "could not create test trash directory".into(),
                }
            })?;
            let destination = self.directory.join(path.file_name().ok_or_else(|| {
                fm_platform::PlatformError::Io {
                    message: "trash path has no file name".into(),
                }
            })?);
            std::fs::rename(path, &destination).map_err(|_| fm_platform::PlatformError::Io {
                message: "could not move test item to trash".into(),
            })?;
            Ok(Some(destination))
        }
    }

    async fn wait_for_terminal_operation(
        service: &FileManagerService,
        id: fm_domain::OperationId,
    ) -> OperationDto {
        loop {
            let operation = service.get_operation(id).expect("operation must exist");
            if matches!(
                operation.state,
                OperationStateDto::Completed
                    | OperationStateDto::CompletedWithWarnings
                    | OperationStateDto::Failed
                    | OperationStateDto::Cancelled
            ) {
                return operation;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn start_operation_trash_dispatches_every_source_to_the_platform_adapter() {
        let (dir, service, adapter) = service_with_recording_adapter();
        let first = dir.path().join("trash-me.txt");
        let second = dir.path().join("trash-me-too.txt");
        std::fs::write(&first, b"1").expect("write first fixture");
        std::fs::create_dir(&second).expect("create second fixture");
        std::fs::write(second.join("nested.txt"), b"2345").expect("write nested fixture");

        let started = service
            .start_operation(trash_request(&[&first, &second]), None)
            .expect("trash must be accepted when TRASH capability is available");
        let result = wait_for_terminal_operation(&service, started.id.into()).await;

        assert_eq!(result.state, OperationStateDto::Completed);
        assert_eq!(result.progress.total_items, Some(2));
        assert_eq!(result.progress.completed_items, 2);
        assert_eq!(result.progress.total_bytes, Some(5));
        assert_eq!(result.progress.completed_bytes, 5);
        assert_eq!(adapter.trashed.lock().unwrap().as_slice(), [first, second]);
        // Trashing never routes through a `FileSystemProvider::remove` call,
        // so the fixtures are untouched by this test double; only the real
        // macOS adapter test (`fm-platform-macos`) exercises an actual move.
    }

    #[tokio::test]
    async fn trash_undo_restores_a_directory_with_read_only_descendants() {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let source = dir.path().join("trash-me");
        let file = source.join(".git/objects/pack/index.idx");
        std::fs::create_dir_all(file.parent().expect("fixture file must have a parent"))
            .expect("create fixture tree");
        std::fs::write(&file, b"content").expect("write fixture");
        let mut permissions = std::fs::metadata(&file)
            .expect("read fixture metadata")
            .permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions).expect("make fixture read-only");
        let service = FileManagerService::from_config(
            ServiceConfig::new(
                RuntimeKindDto::Tauri,
                dir.path().join("workspaces"),
                dir.path().join("settings"),
            )
            .events(EventBus::default())
            .platform(Arc::new(RestorableTrashAdapter {
                directory: dir.path().join("trash"),
            })),
        );

        let started = service
            .start_operation(trash_request(&[&source]), None)
            .expect("trash must be accepted");
        let completed = wait_for_terminal_operation(&service, started.id.into()).await;
        assert!(completed.undo.available);
        assert!(!source.exists());

        let undo = service
            .undo_operation(started.id.into())
            .expect("trash undo must be accepted");
        let undone = wait_for_terminal_operation(&service, undo.id.into()).await;
        assert_eq!(undone.state, OperationStateDto::Completed);
        assert_eq!(std::fs::read(&file).expect("restored fixture"), b"content");
        #[cfg(windows)]
        {
            let mut permissions = std::fs::metadata(&file)
                .expect("read restored fixture metadata")
                .permissions();
            // On Windows this clears the read-only file attribute; the Unix warning is inapplicable.
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            std::fs::set_permissions(file, permissions).expect("make restored fixture writable");
        }
    }

    #[test]
    fn start_operation_trash_is_rejected_when_the_platform_reports_no_trash_capability() {
        let dir = tempfile::tempdir().expect("must create a temp dir");
        let file = dir.path().join("trash-me.txt");
        std::fs::write(&file, b"content").expect("write fixture");
        // `FileManagerService::new` defaults to `FallbackPlatformAdapter`,
        // which reports no capabilities at all (browser/server mode).
        let service = FileManagerService::new(
            RuntimeKindDto::BrowserServer,
            dir.path().join("workspaces"),
            dir.path().join("settings"),
        );

        let error = service
            .start_operation(trash_request(&[&file]), None)
            .expect_err("trash must be rejected without the TRASH capability");

        assert_eq!(
            error.code(),
            fm_transport_dto::ApplicationErrorCode::PlatformOperationFailed
        );
        assert!(file.exists(), "no attempt to move the file must be made");
    }

    #[tokio::test]
    async fn start_operation_trash_reports_completed_with_warnings_on_a_platform_failure() {
        let (dir, service, adapter) = service_with_recording_adapter();
        let file = dir.path().join("stubborn.txt");
        std::fs::write(&file, b"content").expect("write fixture");
        adapter.fail_next_trash_with(fm_platform::PlatformError::Io {
            message: "permission denied".to_owned(),
        });

        let started = service
            .start_operation(trash_request(&[&file]), None)
            .expect("trash must be accepted when TRASH capability is available");
        let result = wait_for_terminal_operation(&service, started.id.into()).await;

        assert_eq!(result.state, OperationStateDto::CompletedWithWarnings);
    }

    #[test]
    fn invoke_action_rejects_a_missing_uri_parameter_as_invalid_request() {
        let (_dir, service, _adapter) = service_with_recording_adapter();

        let error = service
            .invoke_action(
                "core.open".to_owned(),
                InvokeActionRequestDto {
                    parameters: None,
                    context: single_selection_context(),
                },
                None,
            )
            .expect_err("a missing uri parameter must be rejected");

        assert_eq!(
            error.code(),
            fm_transport_dto::ApplicationErrorCode::InvalidRequest
        );
    }

    #[test]
    fn invoke_action_rejects_a_malformed_uri_as_invalid_request() {
        let (_dir, service, _adapter) = service_with_recording_adapter();

        let error = service
            .invoke_action(
                "core.open".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": "not a valid uri" })),
                    context: single_selection_context(),
                },
                None,
            )
            .expect_err("a malformed uri must be rejected");

        assert_eq!(
            error.code(),
            fm_transport_dto::ApplicationErrorCode::InvalidRequest
        );
    }

    #[test]
    fn invoke_action_maps_a_genuine_platform_failure_to_a_user_readable_platform_operation_failed_error()
     {
        let (dir, service, adapter) = service_with_recording_adapter();
        adapter.fail_next_open_with(fm_platform::PlatformError::Io {
            message: "no default application is registered for .xyz files".to_owned(),
        });
        let uri = Location::from_native_path(&dir.path().join("mystery.xyz"))
            .expect("path must convert to a location")
            .uri;

        let error = service
            .invoke_action(
                "core.open".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": uri })),
                    context: single_selection_context(),
                },
                None,
            )
            .expect_err("a genuine platform failure must be reported, not swallowed");

        assert_eq!(
            error.code(),
            fm_transport_dto::ApplicationErrorCode::PlatformOperationFailed
        );
        assert!(
            error
                .to_string()
                .contains("no default application is registered for .xyz files")
        );
    }

    /// `install_native_menu` (task 0133) is a thin passthrough: it forwards
    /// the spec and callback unchanged to the platform adapter, and maps
    /// whatever failure the adapter reports to a user-readable
    /// `PlatformOperationFailed` error rather than swallowing it.
    #[test]
    fn install_native_menu_forwards_the_spec_and_maps_adapter_failures() {
        let (_dir, service, adapter) = service_with_recording_adapter();
        let spec = fm_domain::NativeMenuSpec {
            menus: vec![fm_domain::NativeMenu {
                title: "File".to_owned(),
                items: vec![fm_domain::NativeMenuItem::Action {
                    id: "core.newWindow".to_owned(),
                    title: "New Window".to_owned(),
                    shortcut: None,
                    enabled: true,
                    checked: false,
                }],
            }],
        };
        let received_ids = Arc::new(Mutex::new(Vec::new()));
        let received_ids_clone = Arc::clone(&received_ids);
        let on_action: Arc<dyn Fn(String) + Send + Sync> =
            Arc::new(move |id| received_ids_clone.lock().unwrap().push(id));

        service
            .install_native_menu(&spec, Arc::clone(&on_action))
            .expect("the recording adapter always succeeds by default");

        assert_eq!(
            adapter.installed_menus.lock().unwrap().as_slice(),
            std::slice::from_ref(&spec)
        );
        assert_eq!(
            received_ids.lock().unwrap().as_slice(),
            &["recorded-action-id".to_owned()]
        );

        adapter.fail_next_install_native_menu_with(fm_platform::PlatformError::Unsupported {
            capability: PlatformCapabilities::NATIVE_MENUS,
        });
        let error = service
            .install_native_menu(&spec, on_action)
            .expect_err("an adapter failure must be reported, not swallowed");
        assert_eq!(
            error.code(),
            fm_transport_dto::ApplicationErrorCode::PlatformOperationFailed
        );
    }

    /// Task 0148: discovery is a plain platform dispatch, like
    /// `core.revealInSystemFileManager`/`core.openTerminal` - it forwards the
    /// bundle's native path unchanged and translates whatever the adapter
    /// found into the DTOs the frontend's review checklist renders.
    #[test]
    fn discover_application_uninstall_candidates_returns_the_planned_bundle_identity_and_related_files()
     {
        let (dir, service, adapter) = service_with_recording_adapter();
        let bundle_path = dir.path().join("Widget.app");
        let related_path = dir.path().join("Widget-support");
        adapter.set_next_uninstall_plan(Ok(fm_platform::ApplicationUninstallPlan {
            bundle_identifier: Some("com.example.Widget".to_owned()),
            product_name: "Widget".to_owned(),
            related_files: vec![fm_platform::UninstallCandidate {
                path: related_path.clone(),
                size_bytes: 4096,
                removable: true,
            }],
        }));
        let location = Location::from_native_path(&bundle_path).expect("native path location");

        let response = service
            .discover_application_uninstall_candidates(
                DiscoverApplicationUninstallCandidatesRequestDto {
                    location: location.into(),
                },
            )
            .expect("discovery must succeed");

        assert_eq!(
            response.bundle_identifier.as_deref(),
            Some("com.example.Widget")
        );
        assert_eq!(response.product_name, "Widget");
        assert_eq!(response.related_files.len(), 1);
        let candidate = &response.related_files[0];
        assert_eq!(candidate.size_bytes, 4096);
        assert!(candidate.removable);
        let candidate_location: Location = candidate.location.clone().into();
        assert_eq!(
            candidate_location.to_native_path().expect("native path"),
            related_path
        );
    }

    #[test]
    fn discover_application_uninstall_candidates_reports_a_missing_bundle_as_not_found() {
        let (dir, service, adapter) = service_with_recording_adapter();
        adapter.set_next_uninstall_plan(Err(fm_platform::PlatformError::NotFound {
            path: dir.path().join("Missing.app").display().to_string(),
        }));
        let location = Location::from_native_path(&dir.path().join("Missing.app"))
            .expect("native path location");

        let error = service
            .discover_application_uninstall_candidates(
                DiscoverApplicationUninstallCandidatesRequestDto {
                    location: location.into(),
                },
            )
            .expect_err("a missing bundle must not be reported as a generic platform failure");

        assert_eq!(error, ApplicationError::NotFound);
    }

    #[test]
    fn discover_application_uninstall_candidates_maps_unsupported_to_action_unavailable() {
        let (dir, service, adapter) = service_with_recording_adapter();
        adapter.set_next_uninstall_plan(Err(fm_platform::PlatformError::Unsupported {
            capability: PlatformCapabilities::APPLICATION_UNINSTALL,
        }));
        let location = Location::from_native_path(&dir.path().join("Widget.app"))
            .expect("native path location");

        let error = service
            .discover_application_uninstall_candidates(
                DiscoverApplicationUninstallCandidatesRequestDto {
                    location: location.into(),
                },
            )
            .expect_err("an unsupported capability must be reported as action-unavailable");

        assert_eq!(
            error,
            ApplicationError::ActionUnavailable(ActionId::new("core.uninstallApplication"))
        );
    }

    #[test]
    fn discover_application_uninstall_candidates_rejects_a_non_local_location() {
        let (_dir, service, _adapter) = service_with_recording_adapter();
        let location = Location::new(
            fm_domain::ProviderId::new("search"),
            "search://local/example-search",
        );

        let error = service
            .discover_application_uninstall_candidates(
                DiscoverApplicationUninstallCandidatesRequestDto {
                    location: location.into(),
                },
            )
            .expect_err("a non-local location has no native path to scan");

        assert!(matches!(
            error,
            ApplicationError::InvalidRequest(_) | ApplicationError::Rejected(_)
        ));
    }

    #[test]
    fn remove_application_dock_icon_reports_whether_a_pinned_icon_was_found() {
        let (dir, service, adapter) = service_with_recording_adapter();
        adapter.set_next_dock_icon_removal(Ok(true));
        let location =
            Location::from_native_path(&dir.path().join("Widget.app")).expect("native path");

        let response = service
            .remove_application_dock_icon(RemoveApplicationDockIconRequestDto {
                location: location.into(),
            })
            .expect("removal must succeed");

        assert!(response.removed);
    }

    #[test]
    fn remove_application_dock_icon_treats_unsupported_as_not_removed_rather_than_an_error() {
        let (dir, service, adapter) = service_with_recording_adapter();
        adapter.set_next_dock_icon_removal(Err(fm_platform::PlatformError::Unsupported {
            capability: PlatformCapabilities::APPLICATION_UNINSTALL,
        }));
        let location =
            Location::from_native_path(&dir.path().join("Widget.app")).expect("native path");

        let response = service
            .remove_application_dock_icon(RemoveApplicationDockIconRequestDto {
                location: location.into(),
            })
            .expect("an unsupported adapter must degrade to removed: false, not an error");

        assert!(!response.removed);
    }

    #[test]
    fn remove_application_dock_icon_surfaces_a_genuine_platform_failure() {
        let (dir, service, adapter) = service_with_recording_adapter();
        adapter.set_next_dock_icon_removal(Err(fm_platform::PlatformError::Io {
            message: "failed to update Dock preferences".to_owned(),
        }));
        let location =
            Location::from_native_path(&dir.path().join("Widget.app")).expect("native path");

        let error = service
            .remove_application_dock_icon(RemoveApplicationDockIconRequestDto {
                location: location.into(),
            })
            .expect_err("a genuine I/O failure must be reported, not swallowed");

        assert_eq!(
            error.code(),
            fm_transport_dto::ApplicationErrorCode::PlatformOperationFailed
        );
    }

    #[test]
    fn invoke_action_reveal_and_terminal_are_unavailable_in_browser_server_mode() {
        let (_dir, service) = service();
        let context = single_selection_context();

        let reveal_error = service
            .invoke_action(
                "core.revealInSystemFileManager".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": "file:///tmp/report.pdf" })),
                    context: context.clone(),
                },
                None,
            )
            .expect_err("reveal has no native access in browser/server mode");
        assert_eq!(
            reveal_error.code(),
            fm_transport_dto::ApplicationErrorCode::ActionUnavailable
        );

        let terminal_error = service
            .invoke_action(
                "core.openTerminal".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(serde_json::json!({ "uri": "file:///tmp" })),
                    context: fm_transport_dto::ActionInvocationContextDto::default(),
                },
                None,
            )
            .expect_err("openTerminal has no native access in browser/server mode");
        assert_eq!(
            terminal_error.code(),
            fm_transport_dto::ApplicationErrorCode::ActionUnavailable
        );

        for action_id in ["core.view", "core.edit"] {
            let error = service
                .invoke_action(
                    action_id.to_owned(),
                    InvokeActionRequestDto {
                        parameters: Some(serde_json::json!({ "uri": "file:///tmp/report.pdf" })),
                        context: context.clone(),
                    },
                    None,
                )
                .expect_err("view/edit have no native access in browser/server mode");
            assert_eq!(
                error.code(),
                fm_transport_dto::ApplicationErrorCode::ActionUnavailable
            );
        }
    }

    #[test]
    fn list_actions_includes_every_core_and_reserved_action_id() {
        let (_dir, service) = service();
        let ids: Vec<String> = service
            .list_actions()
            .into_iter()
            .map(|action| action.id)
            .collect();

        for expected in [
            "core.copy",
            "core.rename",
            "core.selectAll",
            "core.open",
            "core.paste",
            "core.refresh",
            "core.openTerminal",
        ] {
            assert!(ids.iter().any(|id| id == expected), "missing {expected}");
        }
    }

    #[test]
    fn invoke_action_reports_an_unknown_action_without_panicking() {
        let (_dir, service) = service();
        let error = service
            .invoke_action(
                "does.not.exist".to_owned(),
                InvokeActionRequestDto::default(),
                None,
            )
            .expect_err("an unregistered action must be reported, not panic");
        assert_eq!(
            error,
            ApplicationError::ActionNotFound(fm_domain::ActionId::new("does.not.exist"))
        );
    }

    #[test]
    fn invoke_action_reports_unavailable_for_a_feature_without_a_backend_implementation() {
        let (_dir, service) = service();
        let error = service
            .invoke_action(
                "core.open".to_owned(),
                InvokeActionRequestDto::default(),
                None,
            )
            .expect_err("core.open has no backend feature yet");
        assert_eq!(
            error,
            ApplicationError::ActionUnavailable(fm_domain::ActionId::new("core.open"))
        );
    }

    #[test]
    fn invoke_action_reports_unavailable_when_context_requirements_are_not_met() {
        let (_dir, service) = service();
        let error = service
            .invoke_action(
                "core.rename".to_owned(),
                InvokeActionRequestDto::default(),
                None,
            )
            .expect_err("rename requires exactly one selected entry");
        assert_eq!(
            error,
            ApplicationError::ActionUnavailable(fm_domain::ActionId::new("core.rename"))
        );
    }

    #[test]
    fn invoke_action_returns_invoked_without_an_operation_for_non_mutating_actions() {
        let (_dir, service) = service();
        let result = service
            .invoke_action(
                "core.selectAll".to_owned(),
                InvokeActionRequestDto::default(),
                None,
            )
            .expect("core.selectAll has no context requirements");
        assert_eq!(result.action_id, "core.selectAll");
        assert!(result.invoked);
        assert!(result.operation_id.is_none());
    }

    #[tokio::test]
    async fn invoke_action_delegates_create_directory_to_the_operation_engine() {
        let (dir, service) = service();
        let parent = dir.path().join("parent");
        std::fs::create_dir_all(&parent).expect("must create parent directory");
        let destination = fm_transport_dto::LocationDto {
            provider_id: "local".to_owned(),
            uri: Location::from_native_path(&parent)
                .expect("path must convert to a location")
                .uri,
        };
        let parameters = serde_json::to_value(StartOperationRequestDto {
            operation_type: OperationKindDto::CreateDirectory,
            sources: Vec::new(),
            destination: Some(destination),
            destinations: vec![],
            conflict_policy: OperationConflictPolicyDto::Ask,
            name: Some("child".to_owned()),
            archive_format: None,
            archive_compression_level: None,
            create_intermediate_directories: false,
            initial_content: None,
            skip_space_check: false,
            image_metadata_edit: None,
            attribute_change: None,
            split_file: None,
            geo_transform: None,
            symlink_policy: fm_transport_dto::SymlinkPolicyDto::default(),
            permanent_delete_confirmed: false,
            override_read_only: false,
            link: None,
            verify_transfer: false,
        })
        .expect("must serialize the operation request");

        let result = service
            .invoke_action(
                "core.createDirectory".to_owned(),
                InvokeActionRequestDto {
                    parameters: Some(parameters),
                    context: fm_transport_dto::ActionInvocationContextDto::default(),
                },
                None,
            )
            .expect("createDirectory has no context requirements");

        assert!(result.invoked);
        let operation_id = result
            .operation_id
            .expect("a mutating action must return an operation id");
        let operation = loop {
            let current = service
                .get_operation(OperationId::from(operation_id))
                .expect("the started operation must be retrievable");
            if matches!(
                current.state,
                OperationStateDto::Completed | OperationStateDto::Failed
            ) {
                break current;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        };
        assert_eq!(operation.state, OperationStateDto::Completed);
        assert!(parent.join("child").is_dir());
    }

    #[test]
    fn invoke_action_reports_invalid_request_when_mutating_action_parameters_are_missing() {
        let (_dir, service) = service();
        let error = service
            .invoke_action(
                "core.createDirectory".to_owned(),
                InvokeActionRequestDto::default(),
                None,
            )
            .expect_err("createDirectory requires parameters");
        assert_eq!(
            error.code(),
            fm_transport_dto::ApplicationErrorCode::InvalidRequest
        );
    }

    #[test]
    fn detect_platform_matches_the_compiled_target() {
        let expected = match std::env::consts::OS {
            "macos" => PlatformKindDto::Macos,
            "windows" => PlatformKindDto::Windows,
            "linux" => PlatformKindDto::Linux,
            _ => PlatformKindDto::Unknown,
        };
        assert_eq!(detect_platform(), expected);
    }

    #[tokio::test]
    async fn create_list_open_and_delete_workspace_round_trip_through_dtos() {
        let (_dir, service) = service();

        let created = service
            .create_workspace(Some("Photos".to_owned()))
            .await
            .expect("create must succeed");
        assert_eq!(created.name, "Photos");

        let summaries = service.list_workspaces().await.expect("list must succeed");
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].id, created.id);

        let opened = service
            .open_workspace(created.id)
            .await
            .expect("open must succeed");
        assert_eq!(opened.id, created.id);

        service
            .delete_workspace(created.id, Some(created.revision))
            .await
            .expect("delete must succeed");
        assert!(service.list_workspaces().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn apply_workspace_command_reports_a_stale_revision_conflict() {
        let (_dir, service) = service();
        let created = service
            .create_workspace(None)
            .await
            .expect("create must succeed");

        let command = fm_transport_dto::WorkspaceCommandDto::RenameWorkspace {
            workspace_id: created.id,
            name: "Renamed".to_owned(),
            expected_revision: created.revision + 1,
        };

        let error = service
            .apply_workspace_command(command)
            .await
            .expect_err("a stale revision must be rejected");

        assert!(matches!(
            error,
            ApplicationError::WorkspaceRevisionConflict { .. }
        ));
    }
}
