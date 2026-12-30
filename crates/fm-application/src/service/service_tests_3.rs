//! Platform adapter, action, trash and native-integration tests.

use super::service_tests::*;
use super::*;

use fm_platform::PlatformCapabilities;
use fm_transport_dto::{OperationConflictPolicyDto, OperationKindDto, OperationStateDto};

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
    let location =
        Location::from_native_path(&dir.path().join("Missing.app")).expect("native path location");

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
    let location =
        Location::from_native_path(&dir.path().join("Widget.app")).expect("native path location");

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
    let location = Location::from_native_path(&dir.path().join("Widget.app")).expect("native path");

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
    let location = Location::from_native_path(&dir.path().join("Widget.app")).expect("native path");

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
    let location = Location::from_native_path(&dir.path().join("Widget.app")).expect("native path");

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
        archive_options: None,
        create_intermediate_directories: false,
        initial_content: None,
        source_url: None,
        skip_space_check: false,
        image_metadata_edit: None,
        photo_write_back: None,
        photo_culling: None,
        attribute_change: None,
        split_file: None,
        geo_transform: None,
        image_transform: None,
        pdf_edit: None,
        audio_tag_edit: None,
        comic_compression: None,
        git_commit: None,
        symlink_policy: fm_transport_dto::SymlinkPolicyDto::default(),
        permanent_delete_confirmed: false,
        override_read_only: false,
        link: None,
        verify_transfer: false,
        keep_modified_times: None,
        keep_windows_metadata: None,
        allow_partial: false,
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
