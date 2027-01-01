//! Keeps the HTTP API and the Tauri commands in step (task 0488).
//!
//! Every OpenAPI operation must have a Tauri command registered in `generate_handler!`, and every
//! registered command must have an operation, except for the named, reasoned exceptions below. A
//! new endpoint that exists on one host only fails here until it is either added to the other
//! or listed with its reason: parity is a decision, not an accident (spec §3 rule 9).

use std::collections::BTreeSet;

/// OpenAPI operations whose Tauri command has another name.
const RENAMED: &[(&str, &str)] = &[
    (
        "begin_one_drive_authorization",
        "begin_onedrive_authorization",
    ),
    (
        "cancel_one_drive_authorization",
        "cancel_onedrive_authorization",
    ),
    ("generated_image_bytes", "get_generated_image_bytes"),
    ("get_llm_discovery_status", "llm_discovery_status"),
    (
        "get_one_drive_authorization_attempt",
        "get_onedrive_authorization_attempt",
    ),
    ("get_structured_view_status", "structured_view_status"),
    ("image_generation_progress", "get_image_generation_progress"),
    ("list_chat_files", "chat_files"),
    ("list_chat_skills", "chat_skills"),
    ("list_one_drive_drives", "list_onedrive_drives"),
];

/// Operations that exist over HTTP only: browser transfer and pairing/auth (task 0527, 0521)
/// have no desktop counterpart, the desktop uses the tile and media protocols and native paths.
const HTTP_ONLY: &[&str] = &[
    // Links served by fm-server itself (task 0539); the desktop has no server to link to.
    "create_shared_link",
    "list_shared_links",
    "revoke_shared_link",
    "abort_upload",
    "append_upload_chunk",
    "create_upload",
    "download_file",
    "download_zip",
    "finish_upload",
    "get_health",
    "get_map_tile",
    "get_upload",
    "issue_media_token",
    "list_paired_devices",
    "pair_device",
    "revoke_paired_device",
    "stream_media",
    "stream_video_segment",
];

/// Tauri commands without an HTTP operation: windows, terminals, native menus and clipboard,
/// drag-out, the updater, plugin panels and a few semantic/OCR controls that have no REST route
/// yet (those last are parity gaps, not design: `cancel_rag`, `*_semantic_*`, `draft_note`).
/// `cancel_thumbnail` needs no route: a browser simply aborts its request.
const DESKTOP_ONLY: &[&str] = &[
    // The operating system's share sheet (task 0539).
    "share_with_system",
    // Transfer between computers listens on the local network, which a server must not (0453).
    "get_lan_status",
    "configure_lan",
    "open_lan_pairing",
    "close_lan_pairing",
    "pair_lan_device",
    "update_lan_peer",
    "remove_lan_peer",
    "send_to_lan_device",
    "start_lan_share",
    "list_lan_shares",
    "stop_lan_share",
    "accept_lan_offer",
    "decline_lan_offer",
    "cancel_rag",
    "cancel_semantic_ocr_remediation",
    "cancel_thumbnail",
    "check_app_update",
    "clear_clipboard_history",
    "clear_clipboard_text",
    "close_embedded_terminal",
    "close_plugin_panel",
    // Quick capture's own window; the browser shows the same field as a dialog (task 0531).
    "close_quick_capture",
    "open_quick_capture",
    "dismiss_semantic_failed_sources",
    "draft_note",
    "expand_environment_path",
    "get_app_update_channel_version",
    "get_home_directory",
    "get_semantic_gemma_library_setup",
    "get_semantic_ocr_status",
    "initialize_semantic_gemma_library",
    "initialize_window_handle",
    "install_app_update",
    "list_open_with_applications",
    "log_perf_event",
    "native_drag_locations",
    "open_devtools",
    "open_embedded_terminal",
    "open_plugin_panel",
    "open_viewer_window",
    "open_with_any_application",
    "open_with_application",
    "open_workspace_window",
    "perform_native_edit_command",
    "read_clipboard_history",
    "read_os_clipboard_files",
    "relaunch_app",
    "remove_application_data",
    "resize_embedded_terminal",
    "resync_workspace",
    "set_caption_colours",
    "set_clipboard_text",
    "set_native_menu",
    "set_plugin_panel_theme",
    "set_plugin_panel_visible",
    "set_semantic_ocr_consent",
    "set_semantic_ocr_replace_original",
    "set_shell_integration",
    "set_unsaved_changes",
    "set_window_decorations",
    "shell_integrations",
    "take_launch_reveals",
    "show_platform_context_menu",
    "start_native_drag",
    "start_semantic_ocr_remediation",
    "subscribe_native_menu_actions",
    "terminal_assist",
    "terminal_assist_cancel",
    "terminal_assist_close",
    "terminal_assist_compact",
    "terminal_assist_delete_saved",
    "terminal_assist_describe_command",
    "terminal_assist_files",
    "terminal_assist_fork",
    "terminal_assist_questions",
    "terminal_assist_resume",
    "terminal_assist_saved_sessions",
    "terminal_assist_skills",
    "terminal_assist_steer",
    "terminal_assist_stream",
    "terminal_assist_withdraw",
    "terminal_shell_history",
    "unsubscribe_events",
    "update_plugin_panel_bounds",
    "write_embedded_terminal",
    "write_os_clipboard_files",
];

fn snake_case(name: &str) -> String {
    let mut out = String::new();
    for (index, character) in name.chars().enumerate() {
        if character.is_ascii_uppercase() {
            if index > 0 {
                out.push('_');
            }
            out.push(character.to_ascii_lowercase());
        } else {
            out.push(character);
        }
    }
    out
}

/// The `generate_handler![…]` lists in `lib.rs`, as command names.
fn registered_commands() -> BTreeSet<String> {
    let source = include_str!("lib.rs");
    let mut names = BTreeSet::new();
    for part in source.split("generate_handler![").skip(1) {
        let Some(list) = part.split(']').next() else {
            continue;
        };
        for entry in list.split(',') {
            let entry: String = entry
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join(" ");
            let entry = entry.trim();
            // An attribute such as `#[cfg(...)]` may precede the path.
            let path = entry.rsplit(']').next().unwrap_or(entry).trim();
            if let Some(name) = path.rsplit("::").next().filter(|name| !name.is_empty()) {
                names.insert(name.to_owned());
            }
        }
    }
    names
}

fn operation_commands() -> BTreeSet<String> {
    let document: serde_json::Value =
        serde_json::from_str(include_str!("../../../../frontend/openapi/openapi.json"))
            .expect("the OpenAPI document parses");
    let mut names = BTreeSet::new();
    for path in document["paths"].as_object().expect("paths").values() {
        for operation in path.as_object().expect("path item").values() {
            if let Some(id) = operation["operationId"].as_str() {
                let snake = snake_case(id);
                let command = RENAMED
                    .iter()
                    .find(|(from, _)| *from == snake)
                    .map_or(snake, |(_, to)| (*to).to_owned());
                names.insert(command);
            }
        }
    }
    names
}

#[test]
fn every_http_operation_has_a_desktop_command_or_a_reason() {
    let commands = registered_commands();
    let missing: Vec<_> = operation_commands()
        .into_iter()
        .filter(|name| !commands.contains(name) && !HTTP_ONLY.contains(&name.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "HTTP operations without a Tauri command (add one, or list in HTTP_ONLY): {missing:?}"
    );
}

#[test]
fn every_desktop_command_has_an_http_operation_or_a_reason() {
    let operations = operation_commands();
    let extra: Vec<_> = registered_commands()
        .into_iter()
        .filter(|name| !operations.contains(name) && !DESKTOP_ONLY.contains(&name.as_str()))
        .collect();
    assert!(
        extra.is_empty(),
        "Tauri commands without an HTTP operation (add a route, or list in DESKTOP_ONLY): {extra:?}"
    );
}

#[test]
fn the_exception_lists_hold_no_stale_entries() {
    let commands = registered_commands();
    let operations = operation_commands();
    let stale_http: Vec<_> = HTTP_ONLY
        .iter()
        .filter(|name| commands.contains(**name))
        .collect();
    let stale_desktop: Vec<_> = DESKTOP_ONLY
        .iter()
        .filter(|name| operations.contains(**name) || !commands.contains(**name))
        .collect();
    assert!(stale_http.is_empty(), "now on both hosts: {stale_http:?}");
    assert!(
        stale_desktop.is_empty(),
        "no longer exceptions: {stale_desktop:?}"
    );
}

/// Every command defined in this crate: a `#[tauri::command]` function or a `service_command!`
/// entry (`[async result] name(…`).
fn defined_commands() -> BTreeSet<String> {
    fn visit(directory: &std::path::Path, names: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(directory).expect("source directory") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                visit(&path, names);
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && !path.ends_with("command_table.rs")
                && !path.ends_with("command_parity.rs")
            {
                let source = std::fs::read_to_string(&path).expect("source");
                let lines: Vec<_> = source.lines().map(str::trim).collect();
                for (index, line) in lines.iter().enumerate() {
                    if let Some(rest) = line.strip_prefix('[')
                        && let Some((kind, call)) = rest.split_once("] ")
                        && matches!(
                            kind,
                            "async result" | "sync result" | "async plain" | "sync plain"
                        )
                        && let Some(name) = call.split('(').next()
                    {
                        names.insert(name.to_owned());
                    }
                    if *line == "#[tauri::command]" {
                        // The function follows, possibly after other attributes.
                        for next in &lines[index + 1..] {
                            if next.starts_with("#[") || next.starts_with("///") {
                                continue;
                            }
                            let declaration = next
                                .trim_start_matches("pub(crate) ")
                                .trim_start_matches("pub ")
                                .trim_start_matches("async ");
                            if let Some(rest) = declaration.strip_prefix("fn ") {
                                let name: String = rest
                                    .chars()
                                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                                    .collect();
                                names.insert(name);
                            }
                            break;
                        }
                    }
                }
            }
        }
    }
    let mut names = BTreeSet::new();
    visit(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut names,
    );
    names
}

/// `generate_handler!` is a hand-kept list (a macro cannot enumerate functions defined
/// elsewhere), so this is what stops a new command from compiling but never being callable.
#[test]
fn every_defined_command_is_registered_with_the_handler() {
    let registered = registered_commands();
    let unregistered: Vec<_> = defined_commands()
        .difference(&registered)
        .cloned()
        .collect();
    assert!(
        unregistered.is_empty(),
        "commands defined but missing from generate_handler!: {unregistered:?}"
    );
}
