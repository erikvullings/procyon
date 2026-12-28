//! The per-area builders behind `FileManagerService::from_config` (task 0376).
//!
//! Each builder takes the shared handles it needs as explicit parameters and returns a small
//! struct of what it created, so the wiring order and every shared `Arc` (credential store, event
//! bus, provider registry, SSH connection manager, settings) read from the signatures.

use super::*;

/// Every file system the application can reach, and the handles other areas share with them.
pub(super) struct Providers {
    pub(super) registry: ProviderRegistry,
    /// `registry` without vaults, for what a model reads.
    pub(super) model_files: ProviderRegistry,
    pub(super) archive: Arc<ArchiveFileSystemProvider>,
    pub(super) search_store: Arc<SearchResultsStore>,
    /// Shared between the connection dialer (connect/test from the Connections UI), the SFTP
    /// provider (browsing) and the remote terminal, so a successful connect/test and a later
    /// browse reuse the same pooled session instead of dialing twice.
    pub(super) ssh_connections: Arc<fm_ssh::SshConnectionManager>,
    /// Asks the person the questions an SSH server puts while logging in (task 0505).
    pub(super) ssh_prompts: Arc<crate::remote::ssh_prompts::SshPromptBroker>,
    pub(super) onedrive_config: crate::remote::onedrive::OneDriveAuthorizationServiceConfig,
    /// One token cache and one per-connection refresh serialization, shared between the OneDrive
    /// provider (browsing), its dialer (connect/test) and the authorization service (re-verifying
    /// `/me/drive`), for every code path that needs a currently valid Graph bearer token.
    pub(super) onedrive_tokens: Arc<crate::remote::onedrive::OneDriveTokenResolver>,
    pub(super) vaults: Arc<fm_vfs_vault::VaultProvider>,
}

/// Registers every provider. `known_hosts` is a sibling of `connections` under the settings
/// directory, following that repository's own convention.
pub(super) fn build_providers(
    settings_directory: &Path,
    credentials: &Arc<dyn CredentialStore>,
    events: &EventBus,
) -> Providers {
    let ssh_prompts = Arc::new(crate::remote::ssh_prompts::SshPromptBroker::new(
        events.clone(),
    ));
    let connections = || JsonFileConnectionRepository::new(settings_directory.join("connections"));
    let mut registry = ProviderRegistry::new();
    registry.register(Arc::new(LocalFileSystemProvider));
    let search_store = Arc::new(SearchResultsStore::new());
    registry.register(Arc::new(SearchFileSystemProvider::new(Arc::clone(
        &search_store,
    ))));
    let known_hosts = Arc::new(fm_ssh::JsonFileKnownHostsStore::new(
        settings_directory.join("ssh-known-hosts.json"),
    ));
    let ssh_connections = Arc::new(fm_ssh::SshConnectionManager::new(known_hosts));
    registry.register(Arc::new(fm_vfs_sftp::SftpFileSystemProvider::new(
        ssh_connections.clone(),
        Arc::new(
            crate::remote::ssh::SshResolver::new(connections(), credentials.clone())
                .with_prompts(ssh_prompts.clone()),
        ),
    )));
    registry.register(Arc::new(fm_vfs_ftp::FtpFileSystemProvider::new(Arc::new(
        crate::remote::ftp::FtpResolver::new(connections(), credentials.clone()),
    ))));
    registry.register(Arc::new(fm_vfs_s3::S3FileSystemProvider::new(Arc::new(
        crate::remote::s3::S3Resolver::new(connections(), credentials.clone()),
    ))));
    registry.register(Arc::new(fm_vfs_webdav::WebDavFileSystemProvider::new(
        Arc::new(crate::remote::webdav::WebDavResolver::new(
            connections(),
            credentials.clone(),
        )),
    )));
    let onedrive_config = crate::remote::onedrive::OneDriveAuthorizationServiceConfig::production();
    let onedrive_tokens = crate::remote::onedrive::token_resolver(
        Arc::new(connections()),
        credentials.clone(),
        onedrive_config.oauth.clone(),
        onedrive_config.http.clone(),
    );
    registry.register(Arc::new(fm_vfs_onedrive::OneDriveFileSystemProvider::new(
        onedrive_tokens.clone(),
    )));
    // Archives on other providers are browsed through ranged reads (task 0499). The archive
    // provider sees a snapshot of the other providers, so it never holds itself.
    let archive_files = registry.clone();
    let archive_events = events.clone();
    let archive = Arc::new(
        ArchiveFileSystemProvider::new()
            .with_remote_source(fm_archive::RemoteArchiveSource::new(move |location| {
                archive_files.resolve(location)
            }))
            .with_scan_observer(move |location, update| {
                archive_events.publish(
                    fm_events::EventAudience::Global,
                    fm_events::BackendEventPayload::ArchiveScanProgress {
                        location: fm_events::LocationPayload {
                            provider_id: location.provider_id.clone(),
                            uri: location.uri.clone(),
                        },
                        scan_id: update.scan_id,
                        bytes_read: update.bytes_read,
                        total_bytes: update.total_bytes,
                        done: update.done,
                    },
                );
            }),
    );
    registry.register(archive.clone());
    // Vaults sit on any of the providers above, archives included (task 0535).
    let vault_files = registry.clone();
    let vaults = Arc::new(fm_vfs_vault::VaultProvider::new(Arc::new(
        move |location| vault_files.resolve(location),
    )));
    registry.register(vaults.clone());
    // Everything that hands file contents to a model works from this one, so an unlocked vault
    // stays between the person and their own panes (task 0535).
    let model_files = registry.without(&fm_vfs::FileSystemProvider::id(vaults.as_ref()));
    Providers {
        model_files,
        registry,
        archive,
        vaults,
        search_store,
        ssh_connections,
        ssh_prompts,
        onedrive_config,
        onedrive_tokens,
    }
}

/// The embedded terminal's remote shell channel (task 0105). It gets its own `SshResolver`, which
/// is safe for the same reason the provider's is: a stateless, file-per-connection repository
/// with no in-memory cache to desynchronize.
pub(super) fn build_remote_terminals(
    ssh_connections: &Arc<fm_ssh::SshConnectionManager>,
    ssh_prompts: &Arc<crate::remote::ssh_prompts::SshPromptBroker>,
    settings_directory: &Path,
    credentials: &Arc<dyn CredentialStore>,
) -> RemoteTerminalService {
    RemoteTerminalService::new(
        ssh_connections.clone(),
        Arc::new(
            crate::remote::ssh::SshResolver::new(
                JsonFileConnectionRepository::new(settings_directory.join("connections")),
                credentials.clone(),
            )
            .with_prompts(ssh_prompts.clone()),
        ),
    )
}

/// The connection service with a dialer per connection kind, and the OneDrive authorization flow
/// that completes through it.
pub(super) struct ConnectionServices {
    pub(super) service: Arc<ConnectionService<JsonFileConnectionRepository>>,
    pub(super) onedrive:
        crate::remote::onedrive::OneDriveAuthorizationService<JsonFileConnectionRepository>,
    /// Resolves SSH connections with their jump chains, for the host-key probe (task 0505).
    pub(super) ssh_resolver: Arc<crate::remote::ssh::SshResolver>,
}

pub(super) fn build_connections(
    providers: &Providers,
    settings_directory: &Path,
    credentials: Arc<dyn CredentialStore>,
    events: &EventBus,
) -> ConnectionServices {
    use fm_connections::ConnectionKind;
    let ssh_resolver = Arc::new(
        crate::remote::ssh::SshResolver::new(
            JsonFileConnectionRepository::new(settings_directory.join("connections")),
            credentials.clone(),
        )
        .with_prompts(providers.ssh_prompts.clone()),
    );
    let service = Arc::new(
        ConnectionService::new(
            JsonFileConnectionRepository::new(settings_directory.join("connections")),
            credentials,
            events.clone(),
        )
        .with_dialer(
            ConnectionKind::Ssh,
            Arc::new(crate::remote::ssh::SshDialer::new(
                providers.ssh_connections.clone(),
                ssh_resolver.clone(),
            )),
        )
        .with_dialer(ConnectionKind::Ftp, Arc::new(crate::remote::ftp::FtpDialer))
        .with_dialer(
            ConnectionKind::Ftps,
            Arc::new(crate::remote::ftp::FtpDialer),
        )
        .with_dialer(ConnectionKind::S3, Arc::new(crate::remote::s3::S3Dialer))
        .with_dialer(
            ConnectionKind::WebDav,
            Arc::new(crate::remote::webdav::WebDavDialer),
        )
        .with_dialer(
            ConnectionKind::OneDrive,
            crate::remote::onedrive::dialer(
                Arc::clone(&providers.onedrive_tokens),
                providers.onedrive_config.graph_base_url.clone(),
                providers.onedrive_config.http.clone(),
            ),
        ),
    );
    let onedrive = crate::remote::onedrive::OneDriveAuthorizationService::new(
        Arc::clone(&service),
        Arc::clone(&providers.onedrive_tokens),
        providers.onedrive_config.clone(),
    );
    ConnectionServices {
        service,
        onedrive,
        ssh_resolver,
    }
}

/// Which AI endpoints this host may reach. A server keeps its own machine out of reach unless
/// the operator opts in, and says so out loud when they do.
fn llm_host_policy(runtime: RuntimeKindDto, events: &EventBus) -> LlmHostPolicy {
    match runtime {
        RuntimeKindDto::BrowserServer => {
            let allowed_hosts: Vec<String> = std::env::var("PROCYON_LLM_ALLOWED_HOSTS")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|host| !host.is_empty())
                .map(str::to_owned)
                .collect();
            let allow_loopback =
                llm_loopback_opt_in(std::env::var("PROCYON_LLM_ALLOW_LOOPBACK").ok().as_deref());
            if allow_loopback {
                // The host list is what normally keeps this server's own localhost away from
                // whoever can reach the API (README: AI endpoints).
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
    }
}

pub(super) fn build_llm_profiles(
    runtime: RuntimeKindDto,
    settings_store: &SettingsStore,
    credentials: &Arc<dyn CredentialStore>,
    events: &EventBus,
) -> LlmProfileService {
    let transport = Arc::new(ReqwestLlmProbeTransport::new());
    let policy = llm_host_policy(runtime, events);
    LlmProfileService::new(
        settings_store.clone(),
        credentials.clone(),
        transport.clone(),
        policy.clone(),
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
            credentials.clone(),
            transport,
            policy,
        )
    })
}

/// Stores that are read on their own, so a damaged file never blocks settings.
pub(super) struct PersistedStores {
    pub(super) chat_conversations: crate::agent::chat_conversations::ChatConversationService,
    pub(super) image_prompts: crate::agent::image_prompts::ImagePromptService,
    pub(super) toolbar_layout: crate::settings::toolbar_layout::ToolbarLayoutService,
}

pub(super) fn build_persisted_stores(settings_store: &SettingsStore) -> PersistedStores {
    PersistedStores {
        chat_conversations: crate::agent::chat_conversations::ChatConversationService::new(
            settings_store,
        )
        .unwrap_or_else(|_| {
            crate::agent::chat_conversations::ChatConversationService::unavailable(settings_store)
        }),
        image_prompts: crate::agent::image_prompts::ImagePromptService::new(settings_store)
            .unwrap_or_else(|_| {
                crate::agent::image_prompts::ImagePromptService::unavailable(settings_store)
            }),
        toolbar_layout: crate::settings::toolbar_layout::ToolbarLayoutService::new(settings_store)
            .unwrap_or_else(|_| {
                crate::settings::toolbar_layout::ToolbarLayoutService::unavailable(settings_store)
            }),
    }
}

/// Loads settings, falling back to defaults and telling the person why when the file is unusable.
pub(super) fn load_settings(settings_store: &SettingsStore, events: &EventBus) -> Settings {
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
    loaded.settings
}

/// The operation engine and the services that observe or recover its jobs.
pub(super) struct OperationServices {
    pub(super) directories: DirectoryService,
    pub(super) file_tags: Arc<crate::files::file_tags::FileTagStore>,
    pub(super) file_changes: Arc<crate::operations::file_changes::FileChangeHub>,
    pub(super) operations: Arc<OperationsCoordinator>,
    pub(super) transfer_recovery: crate::operations::transfer_recovery::TransferRecoveryCoordinator,
    pub(super) audit_log_path: PathBuf,
}

pub(super) fn build_operations(
    runtime: RuntimeKindDto,
    providers: &ProviderRegistry,
    platform: &Arc<dyn PlatformAdapter>,
    settings: &Arc<Mutex<Settings>>,
    settings_directory: &Path,
    events: &EventBus,
) -> OperationServices {
    let concurrency = settings
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .operation_concurrency;
    let history = Arc::new(OperationHistory::load(settings_directory));
    let (journal, interrupted) = open_transfer_journal(settings_directory);
    let directories = DirectoryService::with_event_bus(providers.clone(), events.clone());
    let file_tags = Arc::new(crate::files::file_tags::FileTagStore::load(
        settings_directory,
    ));
    let file_changes = Arc::new(crate::operations::file_changes::FileChangeHub::default());
    let observer = Arc::new(ApplicationOperationObserver::new(
        history.clone(),
        directories.clone(),
        file_tags.clone(),
        Arc::clone(&file_changes),
    ));
    let audit_log_path = settings_directory.join("audit.jsonl");
    let force_cross_volume_moves = Arc::new(AtomicBool::new(false));
    let planner = OperationPlanner::new(
        providers.clone(),
        Arc::clone(platform),
        Arc::clone(settings),
        audit_log_path.clone(),
        Arc::clone(&force_cross_volume_moves),
    )
    .with_file_changes(Arc::clone(&file_changes))
    .with_local_downloads(runtime == RuntimeKindDto::Tauri);
    let transfer_recovery = crate::operations::transfer_recovery::TransferRecoveryCoordinator::new(
        providers.clone(),
        journal.clone(),
        interrupted,
    );
    let operations = Arc::new(OperationsCoordinator::new(
        with_transfer_journal(
            Scheduler::new(concurrency, events.clone()).with_observer(observer),
            journal,
        ),
        history,
        planner,
        force_cross_volume_moves,
    ));
    OperationServices {
        directories,
        file_tags,
        file_changes,
        operations,
        transfer_recovery,
        audit_log_path,
    }
}

/// The optional semantic subsystem's host-side services. None of them starts a worker.
pub(super) struct SemanticServices {
    pub(super) semantic: SemanticService,
    pub(super) indexing: Arc<SemanticIndexingService>,
    pub(super) ocr: SemanticOcrCoordinator,
}

pub(super) fn build_semantic(
    providers: &ProviderRegistry,
    platform: &Arc<dyn PlatformAdapter>,
    settings_directory: &Path,
    events: &EventBus,
) -> SemanticServices {
    let indexing = Arc::new(SemanticIndexingService::new(
        providers.clone(),
        events.clone(),
    ));
    let ocr_directory = settings_directory.join("semantic-ocr");
    let ocr_policy = Arc::new(OcrPolicyStore::load(&ocr_directory));
    let ocr = SemanticOcrCoordinator::new(
        Arc::new(SemanticOcrService::load(
            ocr_directory,
            ocr_policy,
            Arc::new(UnavailableOcrExecutableProbe),
        )),
        Arc::clone(&indexing),
        Arc::clone(platform),
    );
    SemanticServices {
        semantic: SemanticService::unavailable(),
        indexing,
        ocr,
    }
}

/// Which semantic component management a runtime gets.
pub(super) fn build_semantic_components(runtime: RuntimeKindDto) -> SemanticComponentService {
    match runtime {
        RuntimeKindDto::BrowserServer => SemanticComponentService::new(Arc::new(
            AdministratorProvisionedSemanticComponentCapability::new(
                SemanticComponentStatus::absent(None),
                Vec::new(),
            ),
        )),
        RuntimeKindDto::Mock => {
            SemanticComponentService::new(Arc::new(FakeSemanticComponentCapability::new()))
        }
        // Desktop management is injection-ready, but remains unavailable until the host supplies
        // an evaluated signed catalog and real adapters.
        RuntimeKindDto::Tauri => SemanticComponentService::unavailable(),
    }
}

/// Search, comparison, checksum and disk-usage engines, which all publish progress to the bus.
pub(super) struct ScanServices {
    pub(super) search_comparison: SearchComparisonCoordinator,
    pub(super) checksums: ChecksumCoordinator,
    pub(super) disk_usage: DiskUsageCoordinator,
}

pub(super) fn build_scans(
    providers: &Providers,
    accelerator: Arc<dyn fm_search_acceleration::SearchAcceleration>,
    semantic: &SemanticService,
    file_tags: &Arc<crate::files::file_tags::FileTagStore>,
    events: &EventBus,
) -> ScanServices {
    let registry = &providers.registry;
    let search = SearchEngine::with_accelerator(
        Arc::clone(&providers.search_store),
        events.clone(),
        registry.clone(),
        accelerator,
    );
    let comparison_store = Arc::new(ComparisonResultsStore::new());
    let comparison = ComparisonEngine::new(
        Arc::clone(&comparison_store),
        events.clone(),
        registry.clone(),
    );
    let search_comparison = SearchComparisonCoordinator::new(
        search,
        comparison,
        comparison_store,
        events.clone(),
        semantic.clone(),
        registry.clone(),
        Arc::clone(file_tags),
    );
    let checksum_store = Arc::new(ChecksumResultsStore::new());
    let duplicate_store = Arc::new(DuplicateResultsStore::new());
    let checksum = ChecksumEngine::new(
        Arc::clone(&checksum_store),
        Arc::clone(&duplicate_store),
        events.clone(),
        registry.clone(),
    );
    ScanServices {
        search_comparison,
        checksums: ChecksumCoordinator::new(
            checksum,
            checksum_store,
            duplicate_store,
            events.clone(),
        ),
        disk_usage: DiskUsageCoordinator::new(events.clone(), registry.clone()),
    }
}

/// The plugin runtime and the action registry the plugins and menus invoke through.
pub(super) fn build_plugins_and_actions(
    platform: &Arc<dyn PlatformAdapter>,
    runtime: RuntimeKindDto,
    settings: &Arc<Mutex<Settings>>,
    settings_store: &SettingsStore,
    settings_directory: &Path,
    events: &EventBus,
) -> (PluginManager, ActionInvoker) {
    let plugin_manager = PluginManager::new(
        PluginDiscovery::new(settings_directory.join("plugins")).with_bundled_directory(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins"),
        ),
        PluginRuntime::default(),
        Arc::clone(settings),
        settings_store.clone(),
        events.clone(),
    );
    let action_invoker = ActionInvoker::new(
        ActionRegistry::with_core_actions(action_capabilities_for_runtime(
            runtime,
            platform.capabilities(),
        )),
        Arc::clone(platform),
        Arc::clone(settings),
    );
    (plugin_manager, action_invoker)
}
