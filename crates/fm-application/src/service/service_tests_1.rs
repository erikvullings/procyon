//! General facade, plugin, operation, semantic, settings and workspace tests.

use super::service_tests::*;
use super::*;

use fm_events::{SessionId, SubscriptionEvent};
use fm_operations::Operation;
use fm_transport_dto::{OperationStateDto, PlatformKindDto};

use crate::settings::platform_mapping::detect_platform;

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

#[test]
fn an_accepted_learned_rule_is_saved_as_a_marked_allow_rule_the_next_call_sees() {
    use crate::agent::learned_rules::RuleSink;
    use sendril_agent::{Permission, PermissionRule};

    let (_root, service) = service();
    // The threshold ships at three approvals.
    assert_eq!(
        service
            .get_settings()
            .agent_permissions
            .rule_suggestion_threshold,
        3
    );
    let allow = PermissionRule {
        tool: "exec".to_owned(),
        pattern: Some("git status*".to_owned()),
        permission: Permission::Allow,
    };
    assert!(service.accept(&allow));
    // Accepting twice adds nothing; a rule that is not an `allow` is never written.
    assert!(service.accept(&allow));
    assert!(!service.accept(&PermissionRule {
        permission: Permission::Deny,
        ..allow.clone()
    }));
    let saved = service.get_settings().agent_permissions.rules;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].pattern.as_deref(), Some("git status*"));
    assert!(saved[0].learned);
    // The settings a request reads for its policy include the rule from now on.
    let rules = service.agent_permissions().rules;
    assert_eq!(rules.len(), 1);
    assert!(rules[0].learned);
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
fn the_tool_search_threshold_is_saved_through_the_settings_dto() {
    let (_root, service) = service();
    let mut settings = service.get_settings();
    assert_eq!(settings.mcp_tool_search_threshold, 40);
    settings.mcp_tool_search_threshold = 7;
    let saved = service.update_settings(settings).expect("saved");
    assert_eq!(saved.mcp_tool_search_threshold, 7);
    assert_eq!(service.mcp_tool_search_threshold(), 7);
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
        settings_directory.join(crate::operations::operation_history::OPERATION_HISTORY_FILE_NAME),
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
    let mut events = service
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
        let BackendEventPayload::SemanticIngestionProgress { job_id, stage, .. } = envelope.payload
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

#[test]
fn runtime_capabilities_say_where_credentials_are_kept() {
    let (_dir, service) = service();
    assert_eq!(
        service.runtime_capabilities().credential_storage,
        CredentialStorageDto::Session,
        "the default in-memory store is never presented as protected"
    );

    struct Protected;
    #[async_trait::async_trait]
    impl CredentialStore for Protected {
        async fn store(
            &self,
            _: fm_credentials::StoreCredentialRequest,
        ) -> Result<fm_credentials::CredentialRef, fm_credentials::CredentialError> {
            unreachable!("not stored in this test")
        }
        async fn resolve(
            &self,
            _: &fm_credentials::CredentialRef,
        ) -> Result<fm_credentials::ResolvedCredential, fm_credentials::CredentialError> {
            unreachable!("not resolved in this test")
        }
        async fn delete(
            &self,
            _: &fm_credentials::CredentialRef,
        ) -> Result<(), fm_credentials::CredentialError> {
            unreachable!("not deleted in this test")
        }
        fn storage_kind(&self) -> CredentialStorageKind {
            CredentialStorageKind::EncryptedFile
        }
    }
    let dir = tempfile::tempdir().expect("temp dir");
    let service = FileManagerService::from_config(
        ServiceConfig::new(
            RuntimeKindDto::BrowserServer,
            dir.path(),
            dir.path().join("settings"),
        )
        .credential_store(Arc::new(Protected)),
    );
    assert_eq!(
        service.runtime_capabilities().credential_storage,
        CredentialStorageDto::EncryptedFile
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
async fn directory_watches_end_with_their_workspace() {
    let (dir, service) = service();
    let workspace = service
        .create_workspace(None)
        .await
        .expect("create must succeed");
    let watch = fm_transport_dto::SetDirectoryWatchesRequest {
        workspace_id: workspace.id,
        locations: vec![location_dto_for(dir.path())],
    };

    service
        .set_directory_watches(watch.clone())
        .await
        .expect("watch must succeed");
    assert_eq!(service.directories.tree_watch_count().await, 1);
    service.clear_directory_watches().await;
    assert_eq!(service.directories.tree_watch_count().await, 0);

    service
        .set_directory_watches(watch.clone())
        .await
        .expect("watch must succeed");
    service
        .delete_workspace(workspace.id, None)
        .await
        .expect("delete must succeed");
    assert_eq!(service.directories.tree_watch_count().await, 0);
    assert!(service.set_directory_watches(watch).await.is_err());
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
