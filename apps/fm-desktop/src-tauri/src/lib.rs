//! Library surface for the Tauri desktop host (spec §11, task 0015).
//!
//! Mirrors `apps/fm-server`'s `lib.rs`/`main.rs` split: `run()` is the real
//! entry point `main.rs` calls, and is also what the mock-runtime smoke test
//! below builds, so both exercise the exact same `Builder`.

mod app_data_removal;
mod app_update;
mod cli_args;
mod clipboard_history;
mod command_failure;
#[cfg(test)]
mod command_parity;
mod command_table;
mod commands;
#[cfg(windows)]
mod crash_log;
mod credentials;
mod event_stream;
mod exit_dialog;
mod lan_share;
mod launch;
mod launch_host;
#[cfg(any(target_os = "linux", all(test, unix)))]
mod linux_clipboard;
mod main_thread_watchdog;
mod media_protocol;
mod native_menu;
mod platform;
mod plugin_spa;
mod quick_capture;
mod secret_clipboard;
#[cfg(debug_assertions)]
mod semantic_developer;
mod semantic_production;
mod shell_history;
mod shell_integration;
mod tile_protocol;
mod unsaved_changes;
/// Other desktops have no key store for the vault yet.
#[cfg(target_os = "macos")]
mod vault_keychain;
mod window_session;
#[cfg(not(target_os = "macos"))]
mod vault_keychain {
    pub(crate) fn attach(
        service: fm_application::FileManagerService,
    ) -> fm_application::FileManagerService {
        service
    }
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use fm_application::FileManagerService;
use fm_events::EventBus;
use fm_transport_dto::RuntimeKindDto;
use main_thread_watchdog::SLOW_SYNC_COMMAND;
use tauri::Manager;
use tauri_plugin_window_state::{AppHandleExt, StateFlags};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// State injected into every Tauri command (spec §7: commands only call the
/// service).
pub struct AppState {
    pub(crate) service: Arc<FileManagerService>,
    pub(crate) diagnostic_errors: fm_application::diagnostics::DiagnosticErrorBuffer,
    pub(crate) semantic_ocr_shutdown: CancellationToken,
}

/// True once the whole app has started quitting (`RunEvent::ExitRequested`/`Exit`), checked by
/// the `Destroyed` window-event handler below so it can tell "the user closed one window" (its
/// ephemeral workspace, if any, should be deleted) apart from "the app is quitting" (every window
/// fires `Destroyed` too, but ephemeral workspaces must survive on disk instead - `setup()`'s
/// `surviving_ephemeral_ids` restores one window per surviving one on the next launch, ephemeral
/// per-window workspaces spec follow-up, phase 2).
#[derive(Default)]
pub(crate) struct QuittingFlag(AtomicBool);

#[derive(Default)]
pub(crate) struct ExitWarning {
    pending: AtomicBool,
    approved: AtomicBool,
}

impl ExitWarning {
    /// Skips the "background work is running" confirmation for the coming exit. An installed
    /// update always restarts the app: the worker processes it owns may ship new code too, so
    /// asking whether to stop them would only be noise.
    pub(crate) fn approve_exit(&self) {
        self.approved.store(true, Ordering::SeqCst);
    }
}

fn is_active_operation(state: fm_transport_dto::OperationStateDto) -> bool {
    use fm_transport_dto::OperationStateDto;
    matches!(
        state,
        OperationStateDto::Queued
            | OperationStateDto::Planning
            | OperationStateDto::Running
            | OperationStateDto::Paused
            | OperationStateDto::WaitingForConflictResolution
            | OperationStateDto::Cancelling
    )
}

pub(crate) fn has_active_operations(service: &FileManagerService) -> bool {
    service
        .list_operations()
        .iter()
        .any(|operation| is_active_operation(operation.state))
}

fn warn_before_quit<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    on_confirm: impl FnOnce() + Send + 'static,
) -> bool {
    // Asked even for an approved exit (an update): the text would be lost just the same.
    if app
        .state::<unsaved_changes::UnsavedChanges>()
        .must_ask_any()
    {
        let handle = app.clone();
        unsaved_changes::ask_discard(app, move |discard| {
            if discard {
                handle
                    .state::<unsaved_changes::UnsavedChanges>()
                    .approve_all();
                on_confirm();
            }
        });
        return true;
    }
    let warning = app.state::<ExitWarning>();
    if warning.approved.load(Ordering::SeqCst) {
        return false;
    }
    if warning.pending.load(Ordering::SeqCst) {
        return true;
    }
    let service = &app.state::<AppState>().service;
    let file_operations = has_active_operations(service);
    let indexing = service.is_semantic_indexing_active();
    if !file_operations && !indexing {
        return false;
    }
    if !warning.pending.swap(true, Ordering::SeqCst) {
        let text = exit_dialog::text_for(service.get_settings().language);
        let message = match (file_operations, indexing) {
            (true, true) => text.operations_and_indexing,
            (true, false) => text.operations,
            (false, true) => text.indexing,
            (false, false) => unreachable!(),
        };
        let quit_anyway = text.quit_anyway;
        let app = app.clone();
        use tauri_plugin_dialog::{
            DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
        };
        app.dialog()
            .message(message)
            .title(text.title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                quit_anyway.into(),
                text.keep_working.into(),
            ))
            .show_with_result(move |answer| {
                let warning = app.state::<ExitWarning>();
                warning.pending.store(false, Ordering::SeqCst);
                if matches!(answer, MessageDialogResult::Custom(ref label) if label == quit_anyway)
                {
                    warning.approved.store(true, Ordering::SeqCst);
                    on_confirm();
                } else {
                    app.state::<unsaved_changes::UnsavedChanges>().revoke();
                }
            });
    }
    true
}

impl QuittingFlag {
    fn mark_quitting(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    fn is_quitting(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct WindowStateSaveDebouncer(Mutex<Option<tauri::async_runtime::JoinHandle<()>>>);

impl WindowStateSaveDebouncer {
    fn schedule<R: tauri::Runtime>(&self, app: tauri::AppHandle<R>) {
        let mut pending = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(task) = pending.take() {
            task.abort();
        }
        *pending = Some(tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            // On the main thread: `save_window_state` holds the plugin's state lock while it asks
            // the window for its geometry. From a worker thread that question waits for the main
            // thread, which may itself be waiting for the lock in the plugin's window-event
            // handler (a move or resize): a deadlock that froze the app. On the main thread the
            // question is answered directly and the two never overlap.
            let handle = app.clone();
            let scheduled = app.run_on_main_thread(move || {
                if let Err(error) = handle.save_window_state(StateFlags::all()) {
                    tracing::warn!(%error, "could not save window geometry");
                }
            });
            if let Err(error) = scheduled {
                tracing::warn!(%error, "could not schedule saving the window geometry");
            }
        }));
    }
}

/// Generates the app's `tauri.conf.json`-derived context.
///
/// `tauri::generate_context!()` must be invoked exactly once per source
/// location in this crate — each textual invocation embeds a fixed-name
/// static (e.g. `_EMBED_INFO_PLIST` on macOS), so calling the macro directly
/// from both [`run`] and the test module would collide. Both call this
/// function instead.
fn build_context<R: tauri::Runtime>() -> tauri::Context<R> {
    tauri::generate_context!()
}

#[cfg(feature = "native-spa-smoke")]
mod native_spa_smoke;

/// Stack size of every async-runtime thread (Tauri's default is the platform's thread default,
/// 2 MiB on Windows).
const RUNTIME_THREAD_STACK_BYTES: usize = 8 * 1024 * 1024;

/// Replaces Tauri's default async runtime with one whose worker and blocking threads have a
/// large stack, so deep call chains that run fine on macOS cannot overflow on Windows.
fn use_large_stack_runtime() {
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(RUNTIME_THREAD_STACK_BYTES)
        .build()
    {
        Ok(runtime) => {
            tauri::async_runtime::set(runtime.handle().clone());
            // The runtime serves the whole process; dropping it at exit would wait on blocking
            // tasks that cannot be cancelled.
            std::mem::forget(runtime);
        }
        Err(error) => eprintln!("could not build the large-stack async runtime: {error}"),
    }
}

/// Builds and runs the desktop application.
///
/// No Axum server is started in-process to reuse HTTP (spec §11) — the
/// Tauri commands in [`commands`] call `FileManagerService` directly.
pub fn run() {
    #[cfg(feature = "native-spa-smoke")]
    native_spa_smoke::stage("process-started");
    use_large_stack_runtime();
    // Before anything, the log included, picks a folder.
    use_portable_mode();
    init_tracing();
    install_panic_log_hook();
    #[cfg(windows)]
    crash_log::install();
    let run_started = std::time::Instant::now();
    let panel_registry = Arc::new(plugin_spa::PanelRegistry::default());
    tile_protocol::register(media_protocol::register(plugin_spa::register_schemes(
        tauri::Builder::default(),
        Arc::clone(&panel_registry),
    )))
        .manage(panel_registry)
        .on_page_load(|webview, payload| {
            #[cfg(feature = "native-spa-smoke")]
            if payload.event() == tauri::webview::PageLoadEvent::Started
                && plugin_spa::trusted_invoke_label(webview.label())
            {
                native_spa_smoke::stage(&format!("trusted-page-started: {}", payload.url()));
            }
            if payload.event() == tauri::webview::PageLoadEvent::Finished
                && plugin_spa::trusted_invoke_label(webview.label())
            {
                let app = webview.app_handle().clone();
                let labels = app
                    .state::<Arc<plugin_spa::PanelRegistry>>()
                    .labels_for_window(webview.window().label());
                tauri::async_runtime::spawn(async move {
                    plugin_spa::close_panels_for_window(&app, labels).await;
                });
                #[cfg(feature = "native-spa-smoke")]
                native_spa_smoke::start_once(webview.app_handle().clone());
            }
        })
        .setup(move |app| {
            clipboard_history::watch(app.handle());
            let stamp = |phase: &str| {
                tracing::debug!(
                    target: "fm_perf",
                    op = "startup",
                    phase,
                    since_run_ms = run_started.elapsed().as_secs_f64() * 1000.0,
                    "startup phase reached"
                );
            };
            stamp("setup-started");
            main_thread_watchdog::start(app.handle().clone());
            #[cfg(feature = "native-spa-smoke")]
            native_spa_smoke::stage("setup-started");
            // Built here rather than eagerly via `.manage()` because bundled plugin discovery
            // needs `app.path().resource_dir()`, which only resolves once the app has finished
            // initializing - not from a plain expression evaluated while assembling the
            // `Builder` chain, and not from `env!("CARGO_MANIFEST_DIR")` (a compile-time path
            // baked into the binary, real only on whichever machine built it - not this host's
            // installed app bundle). `resource_dir()` failing (should not happen for a real
            // bundle; only plausible for an unbundled `cargo tauri dev`/test run) leaves the
            // compile-time-default bundled directory in place rather than panicking - one
            // missing plugin source is not worth aborting startup over.
            if fm_application::data_dirs::portable_root().is_none()
                && let Err(error) = fm_application::app_data::remove_legacy_data(
                    &fm_application::app_data::DataBases::platform(),
                )
            {
                tracing::warn!(%error, "could not fully clean up legacy fm data directories");
            }
            let workspace_directory =
                fm_application::workspace::JsonFileWorkspaceRepository::default_directory();
            let app_data_directory = workspace_directory
                .parent()
                .unwrap_or_else(|| std::path::Path::new(".procyon-config/procyon"))
                .to_path_buf();
            let resource_directory = app.path().resource_dir().ok();
            app.manage(fm_terminal::TerminalRegistry::with_wrapper_dir(
                fm_terminal::wrapper_dir(&app_data_directory),
            ));
            #[cfg(not(debug_assertions))]
            if std::env::var_os("PROCYON_SEMANTIC_DEVELOPER_BUNDLE").is_some() {
                return Err(std::io::Error::other(
                    "semantic developer bundles are rejected by release builds",
                )
                .into());
            }
            let mut service =
                vault_keychain::attach(FileManagerService::from_config(fm_application::ServiceConfig::new(RuntimeKindDto::Tauri, workspace_directory, app_data_directory.clone()).events(EventBus::default()).platform(platform::build_platform_adapter()).credential_store(credentials::build_credential_store(&app_data_directory)).search_accelerator(platform::build_search_accelerator())));
            stamp("service-constructed");
            let mut semantic_managed_components = false;
            let mut semantic_reindex_pending_marker = None;
            #[cfg(debug_assertions)]
            if let Some(bundle_directory) =
                std::env::var_os("PROCYON_SEMANTIC_DEVELOPER_BUNDLE")
            {
                semantic_managed_components = true;
                let bundle = semantic_developer::DeveloperSemanticBundle::load(
                    std::path::Path::new(&bundle_directory),
                    &app_data_directory,
                    &app_data_directory,
                )
                .map_err(|error| std::io::Error::other(error.to_string()))?;
                let semantic =
                    fm_application::semantic::IpcSemanticCapability::desktop_developer_bundle(
                    &bundle.runtime_directory,
                    &bundle.installed_worker,
                    &bundle.worker_data_directory,
                    &bundle.native_library_directory,
                    Some(Arc::clone(&bundle.active_model_pack)),
                    bundle.original_model,
                    bundle.ocr_resolvers,
                );
                tauri::async_runtime::spawn(semantic_developer::refresh_rebuilt_developer_install(
                    Arc::clone(&bundle.components),
                ));
                service = service
                    .with_semantic_component_capability(bundle.components)
                    .with_semantic_capability(Arc::new(semantic))
                    .with_semantic_ocr_service(bundle.ocr);
                semantic_reindex_pending_marker = Some(bundle.reindex_pending_marker);
            }
            if !semantic_managed_components
                && let Some(resource_directory) = resource_directory.as_deref()
                && let Some(bundle) = semantic_production::ProductionSemanticBundle::load(
                    resource_directory,
                    &app_data_directory,
                    &app_data_directory,
                )
                .map_err(|error| std::io::Error::other(error.to_string()))?
            {
                semantic_managed_components = true;
                let semantic = fm_application::semantic::IpcSemanticCapability::desktop_managed(
                    &bundle.runtime_directory,
                    Arc::clone(&bundle.worker),
                );
                service = service
                    .with_semantic_component_capability(bundle.components)
                    .with_semantic_capability(Arc::new(semantic))
                    .with_semantic_ocr_service(bundle.ocr);
                semantic_reindex_pending_marker = Some(bundle.reindex_pending_marker);
            }
            #[cfg(debug_assertions)]
            if !semantic_managed_components
                && std::env::var("PROCYON_SEMANTIC_COMPONENTS").as_deref() == Ok("mock")
            {
                service = service.with_semantic_component_capability(Arc::new(
                    fm_application::semantic_components::FakeSemanticComponentCapability::new(),
                ));
            }
            if let Some(resource_dir) = resource_directory.as_deref() {
                service.set_bundled_plugins_directory(resource_dir.join("plugins"));
            }
            #[cfg(feature = "native-spa-smoke")]
            if std::env::var_os("PROCYON_NATIVE_SPA_SMOKE_FILE").is_some() {
                if let Some(plugins) = std::env::var_os("PROCYON_NATIVE_SPA_SMOKE_PLUGINS") {
                    service.set_bundled_plugins_directory(plugins.into());
                } else {
                    let entrypoint = resource_directory
                        .as_deref()
                        .ok_or_else(|| std::io::Error::other("bundled resources are unavailable"))?
                        .join("plugins/svgo/dist/index.html");
                    if !entrypoint.is_file() {
                        return Err(std::io::Error::other(format!(
                            "bundled SVGO entrypoint is missing: {}",
                            entrypoint.display()
                        ))
                        .into());
                    }
                    native_spa_smoke::stage("bundled-plugin-assets-selected");
                }
                service
                    .set_plugin_enabled("procyon.svgo".to_owned(), true)
                    .map_err(|error| std::io::Error::other(error.to_string()))?;
            }
            stamp("semantic-and-plugin-config-done");
            if semantic_managed_components {
                service = service.with_semantic_indexing_policy(
                    fm_application::SemanticIndexingPolicy::managed(
                        semantic_reindex_pending_marker,
                    ),
                );
            }
            let service = Arc::new(service);
            let filing_service = service.clone();
            tauri::async_runtime::spawn(async move {
                filing_service.start_watched_folder_worker();
                filing_service.start_automation();
                filing_service.start_lan_transfer();
            });
            let semantic_ocr_shutdown = CancellationToken::new();
            app.manage(AppState {
                service: Arc::clone(&service),
                diagnostic_errors: fm_application::diagnostics::DiagnosticErrorBuffer::default(),
                semantic_ocr_shutdown: semantic_ocr_shutdown.clone(),
            });
            quick_capture::register_saved(app.handle());
            let panel_app = app.handle().clone();
            let panel_shutdown = semantic_ocr_shutdown.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::select! {
                        () = panel_shutdown.cancelled() => break,
                        () = tokio::time::sleep(std::time::Duration::from_secs(2)) => {
                            plugin_spa::reconcile_panels(&panel_app);
                        }
                    }
                }
            });
            stamp("before-ocr-recovery");
            if let Err(error) = service.recover_semantic_ocr_remediation_jobs() {
                tracing::error!(%error, "OCR remediation recovery failed");
            }
            // One startup check that enabled OCR still has an OCRmyPDF; settings pages never probe.
            let ocr_service = Arc::clone(&service);
            tauri::async_runtime::spawn(async move {
                ocr_service.verify_semantic_ocr_on_startup().await;
            });
            if semantic_managed_components {
                let startup_service = Arc::clone(&service);
                tauri::async_runtime::spawn(async move {
                    startup_service.resume_semantic_indexing_on_startup().await;
                });
                let labelling_service = Arc::clone(&service);
                let labelling_shutdown = semantic_ocr_shutdown.clone();
                tauri::async_runtime::spawn(async move {
                    labelling_service
                        .label_after_indexing(labelling_shutdown)
                        .await;
                });
                let residency_service = Arc::clone(&service);
                let residency_shutdown = semantic_ocr_shutdown.clone();
                tauri::async_runtime::spawn(async move {
                    residency_service
                        .keep_semantic_worker_resident(residency_shutdown)
                        .await;
                });
            }
            service.enable_automatic_semantic_ocr();
            tauri::async_runtime::spawn(
                Arc::clone(&service)
                    .run_semantic_ocr_remediation_jobs(semantic_ocr_shutdown),
            );
            stamp("before-semantic-library-status");
            // Not awaited here: the first status read of a launch re-hashes every installed
            // semantic payload (model, runtime, worker; several GB, about nine seconds) before it
            // is memoized, and doing that on the main thread froze the app before its first
            // window. The indexing task above already resolves the library the same way.
            let status_service = Arc::clone(&service);
            tauri::async_runtime::spawn(async move {
                if let Err(error) = status_service
                    .semantic_library_status(
                        &fm_application::semantic_library::SemanticAccessContext::Host,
                    )
                    .await
                {
                    tracing::warn!(%error, "semantic library startup reconciliation failed");
                }
            });
            stamp("after-semantic-library-status");

            // Dock icon right/long-click "New Window" item, mirroring the File menu's own item
            // (task 0133) - sends the frontend's `NEW_WORKSPACE_WINDOW_MENU_ID` through the same
            // native-menu-action channel a click on that File menu item uses, so both paths land
            // on `openNewWorkspaceWindow()`. Not localized: this installs once, before the
            // frontend has loaded any translations.
            #[cfg(target_os = "macos")]
            fm_platform_macos::install_dock_menu(
                "Dock Menu",
                "New Window",
                "ui.newWorkspaceWindow",
            );
            // Cmd+Q, the Dock's Quit and logging out terminate without `ExitRequested`.
            #[cfg(target_os = "macos")]
            {
                let handle = app.handle().clone();
                fm_platform_macos::install_terminate_guard(move || {
                    let app = handle.clone();
                    warn_before_quit(&handle, move || app.exit(0))
                });
            }

            // `tauri.conf.json`'s declared window carries `"create": false` so it is never
            // auto-built here: this app must instead check, at every launch, whether one or more
            // ephemeral (per-window) workspaces survived a previous *quit* (as opposed to the
            // user closing each window, which deletes its own ephemeral workspace - see
            // `QuittingFlag`/the `Destroyed` handler below) and restore one window per surviving
            // one, rather than always opening a single default window (ephemeral per-window
            // workspaces spec follow-up, phase 2). `block_on` is safe here: `setup()` runs once,
            // synchronously, before the event loop starts - there is no running async task for
            // this to deadlock against, unlike building a window from inside a Tauri command.
            stamp("before-open-windows");
            tauri::async_runtime::block_on(commands::open_startup_windows(app.handle()))?;
            stamp("windows-created");
            launch_host::handle_first_launch(app.handle());
            #[cfg(target_os = "macos")]
            launch_host::register_system_services(app.handle());
            #[cfg(feature = "native-spa-smoke")]
            native_spa_smoke::stage("trusted-window-created");

            Ok(())
        })
        // Registered first (per the plugin's own docs) so a second launch of the app is caught
        // before any other setup runs: rather than starting a second OS process that would race
        // this one over the same on-disk workspace store (task 0143), the second process hands its
        // launch off to this callback and exits, and this instance just focuses one of its
        // windows instead. There is no longer always a `"main"`-labelled window to reach for
        // (restoring ephemeral workspaces at startup, phase 2, may open only `workspace-<id>`
        // windows) - any currently open window satisfies "the app came back to the foreground",
        // so this just focuses the first one Tauri hands back.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let arguments = argv.into_iter().skip(1).collect();
                let cwd = std::path::PathBuf::from(cwd);
                if !launch_host::handle_arguments(&app, arguments, &cwd).await {
                    bring_forward(&app).await;
                }
            });
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(quick_capture::shortcut_plugin())
        // Persists and restores each window's frame (position, size, maximized state) keyed by
        // its label, using only public Tauri/monitor APIs (task 0143 sub-task (c)). `map_label`
        // reduces a per-workspace window's label (`open_workspace_window`, sub-task (b), gives
        // every window a unique `workspace-<uuid>_<nonce>` label so "Open in New Window" always
        // opens another window rather than deduplicating) back to the stable `workspace-<uuid>`
        // form, so every window ever opened for the same workspace shares one remembered frame
        // instead of each getting its own. `on_window_ready` fires for windows built later via
        // `WebviewWindowBuilder` just as much as the config-declared `"main"` one. Deliberately
        // does not restore which macOS Space/virtual-desktop a window was on: no public API
        // exposes that (see TASKS/0143's Context for why private `CGSSpace*` APIs are out of
        // scope here).
        .plugin(
            tauri_plugin_window_state::Builder::default()
                // Quick capture always opens centred at its own size.
                .with_denylist(&[quick_capture::CAPTURE_WINDOW])
                .map_label(|label| {
                    if label.starts_with("plugin-spa-") {
                        "plugin-spa"
                    } else if label.starts_with(commands::VIEWER_WINDOW_PREFIX) {
                        "viewer"
                    } else {
                        commands::canonical_workspace_window_label(label)
                    }
                })
                .build(),
        )
        .manage(event_stream::EventSubscriptionRegistry::default())
        .manage(native_menu::NativeMenuActionChannel::default())
        .manage(app_update::PendingAppUpdate::default())
        .manage(QuittingFlag::default())
        .manage(window_session::WindowSession::default())
        .manage(lan_share::LanShares::default())
        .manage(launch::PendingReveals::default())
        .manage(ExitWarning::default())
        .manage(unsaved_changes::UnsavedChanges::default())
        .manage(WindowStateSaveDebouncer::default())
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_)) {
                window
                    .state::<WindowStateSaveDebouncer>()
                    .schedule(window.app_handle().clone());
            }
            if matches!(
                event,
                tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
            ) {
                // Lifecycle trail: lets a log show what ended a session that left no crash.
                tracing::info!(label = window.label(), event = ?event, "window lifecycle");
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window
                    .state::<unsaved_changes::UnsavedChanges>()
                    .must_ask(window.label())
                {
                    api.prevent_close();
                    let closing_window = window.clone();
                    unsaved_changes::ask_discard(window.app_handle(), move |discard| {
                        if !discard {
                            return;
                        }
                        closing_window
                            .state::<unsaved_changes::UnsavedChanges>()
                            .approve(closing_window.label());
                        if let Err(error) = closing_window.close() {
                            tracing::warn!(%error, "could not close window after discarding");
                        }
                    });
                    return;
                }
                #[cfg(not(target_os = "macos"))]
                if (window.label() == "main" || window.label().starts_with("workspace-"))
                    && window
                        .app_handle()
                        .webview_windows()
                        .values()
                        .filter(|candidate| {
                            candidate.label() == "main"
                                || candidate.label().starts_with("workspace-")
                        })
                        .count()
                        == 1
                {
                    let closing_window = window.clone();
                    if warn_before_quit(window.app_handle(), move || {
                        if let Err(error) = closing_window.close() {
                            tracing::warn!(%error, "could not close window after quit confirmation");
                        }
                    }) {
                        api.prevent_close();
                        return;
                    }
                }
                let registry = window.state::<Arc<plugin_spa::PanelRegistry>>();
                if registry.begin_window_close(window.label()) {
                    api.prevent_close();
                    let app = window.app_handle().clone();
                    let owner = window.label().to_owned();
                    let labels = registry.labels_for_window(&owner);
                    let closing_window = window.clone();
                    tauri::async_runtime::spawn(async move {
                        plugin_spa::close_panels_for_window(&app, labels).await;
                        app.state::<Arc<plugin_spa::PanelRegistry>>()
                            .end_window_close(&owner);
                        if let Err(error) = closing_window.close() {
                            tracing::warn!(%error, %owner, "could not close host window after plugin teardown");
                        }
                    });
                } else if registry.window_close_pending(window.label()) {
                    api.prevent_close();
                }
            }
            if matches!(event, tauri::WindowEvent::Destroyed) {
                window
                    .state::<unsaved_changes::UnsavedChanges>()
                    .set(window.label(), false);
                let registry = window.state::<Arc<plugin_spa::PanelRegistry>>();
                registry.end_window_close(window.label());
                for label in registry.labels_for_window(window.label()) {
                    registry.release(&label);
                }
                window
                    .state::<event_stream::EventSubscriptionRegistry>()
                    .unsubscribe_window(window.label());
                window
                    .state::<native_menu::NativeMenuActionChannel>()
                    .remove(window.label());

                // Only a genuine single-window close deletes its ephemeral workspace - not every
                // window's `Destroyed` fired as part of the whole app quitting (see
                // `QuittingFlag`'s doc comment). `"main"`/non-`workspace-<id>` labels have no id to
                // parse and are never ephemeral, so this is a no-op for them.
                if !window.state::<QuittingFlag>().is_quitting() {
                    window
                        .state::<window_session::WindowSession>()
                        .forget(window.label());
                }
                if !window.state::<QuittingFlag>().is_quitting()
                    && let Some(workspace_id) = commands::workspace_id_from_label(window.label())
                {
                    let service = window.state::<AppState>().service.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Ok(workspace) = service.get_workspace(workspace_id).await
                            && workspace.ephemeral
                        {
                            let _ = service.delete_workspace(workspace_id, None).await;
                        }
                    });
                }
            }
        })
        .invoke_handler({
            let app_commands: fn(tauri::ipc::Invoke) -> bool = tauri::generate_handler![
            commands::subscribe_events,
            commands::unsubscribe_events,
            commands::get_runtime_capabilities,
            app_update::check_app_update,
            app_update::install_app_update,
            app_update::relaunch_app,
            app_update::get_app_update_channel_version,
            app_data_removal::remove_application_data,
            commands::get_semantic_component_capabilities,
            commands::get_semantic_ocr_status,
            commands::set_semantic_ocr_consent,
            commands::set_semantic_ocr_replace_original,
            commands::start_semantic_ocr_remediation,
            commands::cancel_semantic_ocr_remediation,
            commands::get_semantic_component_status,
            commands::list_semantic_component_profiles,
            commands::create_semantic_component_installation_offer,
            commands::accept_semantic_component_installation_offer,
            commands::pause_semantic_component_indexing,
            commands::resume_semantic_component_indexing,
            commands::create_semantic_component_index_removal_plan,
            commands::confirm_semantic_component_index_removal,
            commands::move_semantic_component_data,
            commands::uninstall_semantic_components,
            commands::install_semantic_component_worker_patch,
            commands::import_semantic_component_local_model,
            commands::plan_semantic_component_model_migration,
            commands::confirm_semantic_component_model_migration,
            commands::checkpoint_semantic_component_model_migration,
            commands::complete_semantic_component_model_migration,
            commands::get_semantic_library_capabilities,
            commands::get_semantic_library_status,
            commands::update_gemma_media,
            commands::initialize_semantic_gemma_library,
            commands::get_semantic_gemma_library_setup,
            commands::list_semantic_vocabularies,
            commands::get_theme_gaps,
            commands::propose_theme_concept,
            commands::inspect_semantic_vocabulary,
            commands::import_semantic_vocabulary,
            commands::update_semantic_vocabulary_labelling,
            commands::export_semantic_vocabulary,
            commands::attach_semantic_vocabulary,
            commands::review_semantic_concept_candidate,
            commands::delete_semantic_vocabulary,
            commands::get_semantic_folder_status,
            commands::inspect_semantic_jsonl_file,
            commands::preview_semantic_enrolment,
            commands::confirm_semantic_enrolment,
            commands::plan_semantic_exclusion,
            commands::confirm_semantic_exclusion,
            commands::resume_semantic_cleanup,
            commands::pause_semantic_library,
            commands::resume_semantic_library,
            commands::update_semantic_eligibility_overrides,
            commands::update_semantic_root_workspaces,
            commands::rescan_semantic_root,
                commands::dismiss_semantic_failed_sources,
            commands::get_system_locations,
            commands::get_volumes,
            commands::eject_volume,
            commands::get_name_index,
            commands::configure_name_index,
            commands::save_session_credentials,
            commands::get_trash,
            commands::restore_trash_items,
            commands::purge_trash_items,
            commands::get_network_hosts,
            commands::mount_network_host,
            commands::get_home_directory,
            commands::expand_environment_path,
            commands::start_native_drag,
            commands::write_os_clipboard_files,
            commands::read_os_clipboard_files,
            commands::show_platform_context_menu,
            commands::perform_native_edit_command,
            commands::list_open_with_applications,
            commands::open_with_application,
            commands::open_with_any_application,
            commands::native_drag_locations,
            commands::get_file_icon,
            commands::get_thumbnail,
            commands::cancel_thumbnail,
            commands::get_image_rendition,
            commands::download_entry,
            commands::free_local_space,
            commands::keep_downloaded,
            commands::get_finder_tags,
            commands::set_finder_tags,
            commands::get_spotlight_comment,
            commands::set_spotlight_comment,
            commands::get_settings,
            commands::update_settings,
            commands::mcp_server_status,
            commands::store_mcp_secret,
            commands::discard_mcp_secret,
            commands::list_directory,
            commands::list_directory_children,
            commands::refresh_directory,
            commands::navigate_pane,
            commands::get_entry_metadata,
            commands::set_pane_activity,
            commands::set_directory_watches,
            commands::read_file_range,
            commands::resolve_metadata_tokens,
            commands::read_image_metadata,
            commands::inspect_attributes,
            commands::preview_attribute_change,
            commands::inspect_split_set,
            commands::read_image_gps,
            commands::read_image_summaries,
            commands::read_photo_culling,
            commands::read_geo_file,
            commands::geocode_places,
            commands::parse_geo_text,
            commands::export_settings,
            commands::preview_settings_import,
            commands::import_settings,
            commands::list_settings_backups,
            commands::restore_settings_backup,
            commands::read_audio_tags,
            commands::read_font_info,
            commands::read_certificates,
            commands::read_mail,
            commands::read_executable,
            commands::get_lan_status,
            commands::configure_lan,
            commands::open_lan_pairing,
            commands::close_lan_pairing,
            commands::pair_lan_device,
            commands::update_lan_peer,
            commands::remove_lan_peer,
            commands::send_to_lan_device,
            commands::accept_lan_offer,
            commands::decline_lan_offer,
            lan_share::commands::start_lan_share,
            lan_share::commands::list_lan_shares,
            lan_share::commands::stop_lan_share,
            lan_share::commands::share_with_system,
            commands::extract_audio_cover,
            commands::preview_geo_conversion,
            commands::list_rules,
            commands::save_rule,
            commands::delete_rule,
            commands::import_rules,
            commands::dry_run_rule,
            commands::rule_activity,
            commands::list_recipes,
            commands::save_recipe,
            commands::delete_recipe,
            commands::import_recipes,
            commands::preview_recipe,
            commands::run_recipe,
            commands::get_recipe_run,
            commands::cancel_recipe_run,
            commands::convert_geo_text,
            commands::preview_geo_minify,
            commands::describe_video,
            commands::read_video_subtitle,
            commands::open_docx_preview,
            commands::read_docx_preview_resource,
            commands::close_docx_preview,
            commands::open_pptx_preview,
            commands::read_pptx_preview_pdf,
            commands::close_pptx_preview,
            commands::open_structured_view,
            commands::structured_view_status,
            commands::update_structured_view,
            commands::read_structured_rows,
            commands::read_structured_json_window,
            commands::search_structured_rows,
            commands::close_structured_view,
            commands::open_sqlite_view,
            commands::query_sqlite_view,
            commands::close_sqlite_view,
            commands::load_editable_file,
            commands::calculate,
            commands::create_favicon,
            commands::create_file_with_content,
            commands::save_editable_file,
            commands::search_in_file,
            commands::calculate_folder_size,
            commands::archive_summary,
            commands::previous_versions,
            commands::create_share_link,
            commands::restore_previous_version,
            commands::save_previous_version_copy,
            commands::open_previous_version,
            commands::validate_rename_batch,
            commands::scan_disk_usage,
            commands::cancel_disk_usage,
            commands::save_disk_usage_scan,
            commands::list_saved_disk_usage_scans,
            commands::delete_saved_disk_usage_scan,
            commands::compare_disk_usage_scan,
            commands::discover_application_uninstall_candidates,
            commands::remove_application_dock_icon,
            commands::get_file_git_history,
            commands::get_git_repository,
            commands::switch_git_branch,
            commands::get_git_file_diff,
            commands::stage_git_files,
            commands::discard_git_changes,
            commands::get_git_staged_changes,
            commands::get_file_tags,
            commands::assign_file_tag,
            commands::list_file_tags,
            commands::create_file_tag,
            commands::update_file_tag,
            commands::delete_file_tag,
            commands::cache_archive_password,
            commands::use_remembered_archive_password,
            commands::list_archive_edits,
            commands::resolve_archive_edit,
            commands::list_workspaces,
            commands::take_launch_reveals,
            commands::shell_integrations,
            commands::set_shell_integration,
            commands::start_workspace,
            commands::open_workspace_window,
            commands::open_viewer_window,
            commands::resync_workspace,
            commands::create_workspace,
            commands::get_workspace,
            commands::delete_workspace,
            commands::open_workspace,
            commands::apply_workspace_command,
            commands::start_operation,
            commands::get_link_options,
            commands::find_transfer_conflicts,
            commands::resolve_link_target,
            commands::list_operations,
            commands::list_interrupted_transfers,
            commands::restart_interrupted_transfer,
            commands::discard_interrupted_transfer,
            commands::get_operation,
            commands::cancel_operation,
            commands::pause_operation,
            commands::resume_operation,
            commands::undo_operation,
            commands::resolve_operation_conflict,
            commands::list_actions,
            commands::invoke_action,
            commands::list_plugins,
            commands::list_file_templates,
            commands::stream_file_assistant_reply,
            commands::cancel_file_assistant_reply,
            commands::list_chat_conversations,
            commands::create_chat_conversation,
            commands::get_chat_conversation,
            commands::rename_chat_conversation,
            commands::fork_chat_conversation,
            commands::rewind_chat_conversation,
            commands::list_agent_checkpoints,
            commands::get_agent_friction,
            commands::list_agent_lessons,
            commands::remember_agent_lesson,
            commands::set_agent_lesson_status,
            commands::delete_agent_lesson,
            commands::rewind_agent_files,
            commands::chat_skills,
            commands::chat_files,
            commands::delete_chat_conversation,
            commands::stream_chat_reply,
            commands::terminal_assist,
            commands::terminal_assist_close,
            commands::terminal_assist_cancel,
            commands::terminal_assist_steer,
            commands::terminal_assist_withdraw,
            commands::terminal_shell_history,
            commands::terminal_assist_saved_sessions,
            commands::terminal_assist_resume,
            commands::terminal_assist_delete_saved,
            commands::terminal_assist_describe_command,
            commands::terminal_assist_questions,
            commands::terminal_assist_fork,
            commands::terminal_assist_files,
            commands::terminal_assist_skills,
            commands::terminal_assist_compact,
            commands::get_notes_setup,
            commands::set_notes_root,
            commands::search_notes,
            commands::read_note,
            commands::get_notes_preferences,
            quick_capture::set_notes_preferences,
            commands::get_note_backlinks,
            commands::preview_note_rename,
            commands::rename_note,
            commands::list_notes,
            commands::open_daily_note,
            commands::capture_note,
            commands::save_note_attachment,
            quick_capture::open_quick_capture,
            quick_capture::close_quick_capture,
            commands::draft_note,
            commands::terminal_assist_stream,
            commands::cancel_chat_reply,
            commands::decide_file_approval,
            commands::list_image_prompts,
            commands::save_image_prompt,
            commands::delete_image_prompt,
            commands::get_toolbar_layout,
            commands::save_toolbar_layout,
            commands::reset_toolbar_layout,
            clipboard_history::read_clipboard_history,
            clipboard_history::clear_clipboard_history,
            commands::set_clipboard_text,
            commands::clear_clipboard_text,
            commands::get_vault_status,
            commands::get_encrypted_folders,
            commands::inspect_encrypted_folder,
            commands::unlock_encrypted_folder,
            commands::create_encrypted_folder,
            commands::change_encrypted_folder_passphrase,
            commands::lock_encrypted_folder,
            commands::set_encrypted_folder_settings,
            commands::lock_vault,
            commands::create_vault,
            commands::unlock_vault,
            commands::probe_vault_file,
            commands::set_vault_settings,
            commands::reload_vault,
            commands::search_vault_items,
            commands::get_vault_item,
            commands::save_vault_item,
            commands::delete_vault_item,
            commands::reveal_vault_secret,
            commands::set_vault_recovery_code_used,
            commands::get_vault_totp_code,
            commands::generate_vault_password,
            commands::change_vault_password,
            commands::unlock_vault_with_keychain,
            commands::set_vault_keychain,
            commands::preview_vault_import,
            commands::import_into_vault,
            commands::clear_thumbnail_cache,
            commands::generate_images,
            commands::cancel_image_generation,
            commands::get_generated_image_bytes,
            commands::save_generated_image,
            commands::get_image_generation_progress,
            commands::discard_image_batch,
                        commands::enable_plugin,
            commands::disable_plugin,
            commands::get_plugin_logs,
            commands::render_plugin_preview,
            commands::get_plugin_icon_theme_asset,
            plugin_spa::open_plugin_panel,
            plugin_spa::update_plugin_panel_bounds,
            plugin_spa::set_plugin_panel_visible,
            plugin_spa::set_plugin_panel_theme,
            plugin_spa::close_plugin_panel,
            commands::start_search,
            commands::cancel_search,
            commands::start_comparison,
            commands::get_comparison,
            commands::cancel_comparison,
            commands::diff_files,
            commands::diff_rows,
            commands::close_diff,
            commands::generate_sync_plan,
            commands::apply_sync_plan,
            commands::start_checksums,
            commands::get_checksums,
            commands::cancel_checksums,
            commands::render_checksum_file,
            commands::save_checksum_file,
            commands::verify_checksum_file,
            commands::start_duplicate_scan,
            commands::start_music_duplicate_scan,
            commands::get_music_duplicate_scan,
            commands::cancel_music_duplicate_scan,
            commands::start_link_doctor_scan,
            commands::get_link_doctor_scan,
            commands::cancel_link_doctor_scan,
            commands::start_photo_job,
            commands::estimate_photo_job,
            commands::get_photo_job,
            commands::get_photo_job_failures,
            commands::cancel_photo_job,
            commands::get_photo_record,
            commands::get_photo_briefs,
            commands::get_photo_clusters,
            commands::exclude_photo_folder,
            commands::get_photo_orphans,
            commands::preview_photo_write_back,
            commands::start_photo_write_back,
            commands::reset_reused_photo_captions,
            commands::list_photos_by_source,
            commands::select_photos_by_source,
            commands::mark_photos_mine,
            commands::get_operation_companions,
            commands::search_photos,
            commands::get_faces_component,
            commands::remove_faces_component,
            commands::enable_faces,
            commands::install_faces,
            commands::list_face_clusters,
            commands::name_face_cluster,
            commands::merge_face_clusters,
            commands::split_face_cluster,
            commands::reject_faces,
            commands::search_photos_of_person,
            commands::get_face_detail,
            commands::get_face_crop,
            commands::find_link_replacements,
            commands::forget_folder_view,
            commands::manage_watched_folders,
            commands::start_snapshot_job,
            commands::get_snapshot_job,
            commands::cancel_snapshot_job,
            commands::get_duplicate_scan,
            commands::cancel_duplicate_scan,
            commands::list_llm_profile_presets,
            commands::llm_discovery_status,
            commands::detect_local_llm_servers,
            commands::choose_llm_discovery,
            commands::list_llm_profiles,
            commands::create_llm_profile,
            commands::update_llm_profile,
            commands::delete_llm_profile,
            commands::clone_llm_profile,
            commands::export_llm_profile,
            commands::activate_llm_profile,
            commands::classify_llm_endpoint,
            commands::list_llm_roles,
            commands::set_llm_role,
            commands::clear_llm_role,
            commands::grant_llm_profile_consent,
            commands::discover_llm_profile_models,
            commands::discover_llm_profile_draft_models,
            commands::discover_llm_profile_draft_model_limits,
            commands::test_llm_profile,
            commands::preview_document_summary,
            commands::generate_document_summary,
            commands::get_document_summary,
            commands::get_corpus_theme_status,
            commands::analyze_corpus_themes,
            commands::analyze_vocabulary_themes,
            commands::get_corpus_theme_sources,
            commands::record_analyst_decision,
            commands::apply_analyst_examples,
            commands::sample_concept_hits,
            commands::verify_concept_hits,
            commands::get_stance_job_status,
            commands::get_labelling_jobs,
            commands::list_cases,
            commands::update_case,
            commands::export_case,
            commands::verify_case_manifest,
            commands::analyze_concept_counts,
            commands::list_concept_records,
            commands::find_best_sentence,
            commands::cancel_labelling_job,
            commands::cancel_stance_job,
            commands::overrule_stance,
            commands::export_corpus_themes,
            commands::preview_rag,
            commands::generate_rag_answer,
            commands::cancel_rag,
            commands::save_rag_conversation,
            commands::list_saved_rag_conversations,
            commands::delete_rag_conversation,
            commands::resolve_rag_citation,
            commands::get_knowledge_capabilities,
            commands::list_knowledge_roots,
            commands::parse_knowledge_query,
            commands::plan_knowledge_search,
            commands::execute_knowledge_search,
            commands::cancel_knowledge_search,
            commands::resolve_knowledge_source,
            commands::generate_knowledge_answer,
            commands::cancel_knowledge_answer,
            commands::list_connections,
            commands::create_connection,
            commands::get_connection,
            commands::update_connection,
            commands::delete_connection,
            commands::connect_connection,
            commands::disconnect_connection,
            commands::test_connection,
            commands::probe_ssh_host_key,
            commands::accept_ssh_host_key,
            commands::answer_ssh_prompt,
            commands::preview_ssh_config_import,
            commands::import_ssh_config,
            commands::begin_onedrive_authorization,
            commands::list_onedrive_drives,
            commands::get_onedrive_authorization_attempt,
            commands::cancel_onedrive_authorization,
            commands::open_embedded_terminal,
            commands::write_embedded_terminal,
            commands::resize_embedded_terminal,
            commands::close_embedded_terminal,
            commands::set_caption_colours,
            unsaved_changes::set_unsaved_changes,
            commands::set_window_decorations,
            commands::get_diagnostics,
            commands::open_devtools,
            commands::record_frontend_diagnostic,
            commands::log_perf_event,
            commands::subscribe_native_menu_actions,
            commands::initialize_window_handle,
            commands::set_native_menu,
            ];
            move |invoke| {
                if !plugin_spa::trusted_invoke_label(invoke.message.webview_ref().label()) {
                    invoke.resolver.reject("plugin SPA windows cannot invoke app commands");
                    true
                } else {
                    // Synchronous commands run on the main thread, so their whole duration is a
                    // window in which the app (and the macOS beachball) is unresponsive. Async
                    // commands return immediately here and are not counted.
                    let command = invoke.message.command().to_owned();
                    // Logged before the command runs, so a process that dies inside it still
                    // leaves its name as the last entry (`RUST_LOG=fm_invoke=debug`).
                    tracing::debug!(target: "fm_invoke", command = %command, "command invoked");
                    let started = std::time::Instant::now();
                    let handled = app_commands(invoke);
                    let elapsed = started.elapsed();
                    if elapsed >= SLOW_SYNC_COMMAND {
                        tracing::warn!(
                            target: "fm_perf",
                            op = "slow_sync_command",
                            command = %command,
                            duration_ms = elapsed.as_secs_f64() * 1000.0,
                            "synchronous command held the main thread"
                        );
                    }
                    handled
                }
            }
        })
        .build({
            let context = build_context();
            #[cfg(feature = "native-spa-smoke")]
            let mut context = context;
            #[cfg(feature = "native-spa-smoke")]
            if std::env::var_os("PROCYON_NATIVE_SPA_SMOKE_FILE").is_some() {
                context.config_mut().identifier =
                    "nl.erikvullings.procyon.native-spa-smoke".to_owned();
            }
            context
        })
        .expect("error while building the Tauri application")
        .run(|app_handle, event| {
            if let tauri::RunEvent::ExitRequested { api, code, .. } = &event {
                tracing::info!(?code, "application exit requested");
                let app = app_handle.clone();
                // A restart cannot be held back; its commands ask before they request it.
                if *code != Some(tauri::RESTART_EXIT_CODE)
                    && warn_before_quit(app_handle, move || app.exit(0))
                {
                    api.prevent_exit();
                    return;
                }
            }
            if matches!(
                event,
                tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
            ) {
                app_handle.state::<QuittingFlag>().mark_quitting();
                app_handle
                    .state::<AppState>()
                    .semantic_ocr_shutdown
                    .cancel();
            }
            // A stdio MCP server is a child process: it stops with the app (task 0370).
            if matches!(event, tauri::RunEvent::Exit) {
                tracing::info!("application exiting");
                secret_clipboard::clear_on_exit();
                flush_logs();
                let service = std::sync::Arc::clone(&app_handle.state::<AppState>().service);
                service.release_version_resources();
                tauri::async_runtime::block_on(async move { service.shutdown_mcp().await });
            }
            // Fires when macOS reactivates the app (Dock icon, `open -a`) while it has no
            // visible windows - the ordinary state after closing the last window without
            // quitting (see `commands::open_startup_windows`'s doc comment for why this matters:
            // without this handler the app silently failed to reopen at all). `has_visible_windows
            // == true` needs no action - the system already brings existing windows forward.
            //
            // Folders dropped on the Dock icon, "Open With" and `procyon://` links.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = &event {
                let app_handle = app_handle.clone();
                let arguments = urls.iter().map(ToString::to_string).collect();
                tauri::async_runtime::spawn(async move {
                    launch_host::handle_arguments(&app_handle, arguments, std::path::Path::new("/"))
                        .await;
                });
            }
            // With visible windows the system normally brings them forward - unless they are all
            // on another Space and the user's Mission Control setting keeps them there; then
            // none is on the active Space and a window is opened here instead.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen {
                has_visible_windows,
                ..
            } = event
            {
                let on_active_space =
                    has_visible_windows && commands::has_workspace_window_on_active_space(app_handle);
                if !on_active_space {
                    let app_handle = app_handle.clone();
                    tauri::async_runtime::spawn(async move {
                        if has_visible_windows {
                            commands::open_window_on_active_space_if_none(&app_handle).await;
                        } else {
                            let _ = commands::open_startup_windows(&app_handle).await;
                        }
                    });
                }
            }
        });
}

/// A second launch that asked for nothing in particular.
async fn bring_forward<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    // macOS: a second launch from another desktop (Space) must not pull the user back to the
    // Space of the running instance, which is what focusing its window does. A new window opens
    // on the desktop the user is looking at.
    #[cfg(target_os = "macos")]
    if let Err(error) = commands::open_forked_window(app, None).await {
        tracing::warn!(%error, "could not open a window for the second launch");
        focus_any_window(app);
    }
    #[cfg(not(target_os = "macos"))]
    focus_any_window(app);
}

fn focus_any_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.webview_windows().values().next() {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Holds the log writer's flush guard for the life of the process; dropping it flushes.
static LOG_GUARD: std::sync::Mutex<Option<tracing_appender::non_blocking::WorkerGuard>> =
    std::sync::Mutex::new(None);

/// Flushes buffered log lines. Called as the process ends, when the writer thread would
/// otherwise be killed with its last lines unwritten.
fn flush_logs() {
    drop(
        LOG_GUARD
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take(),
    );
}

/// Portable mode (task 0525): `--data-dir`, or a `portable` file next to the program.
fn use_portable_mode() {
    let explicit = cli_args::parse(std::env::args().skip(1))
        .ok()
        .and_then(|args| args.data_dir)
        .map(std::path::PathBuf::from);
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    if let Some(root) = fm_application::data_dirs::detect_portable_root(explicit, &executable) {
        fm_application::data_dirs::use_portable_root(root);
    }
}

/// Records panics where they can be found after the process is gone.
///
/// Release builds have no console (`windows_subsystem`), and a panic on the main thread ends the
/// process without any system crash report, so otherwise it leaves no trace at all. The panic is
/// sent to the tracing log and also appended synchronously to `procyon-panic.log` beside it: the
/// log writer is asynchronous and can lose its last lines when the process exits right after.
fn install_panic_log_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("<unnamed>");
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(thread = thread_name, %backtrace, "panic: {info}");
        if let Some(directory) =
            fm_application::data_dirs::data_dir().map(|directory| directory.join("procyon"))
        {
            use std::io::Write as _;
            let _ = std::fs::create_dir_all(&directory);
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(directory.join("procyon-panic.log"))
            {
                let unix_seconds = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs());
                let _ = writeln!(
                    file,
                    "[unix {unix_seconds}] thread '{thread_name}': {info}\n{backtrace}\n"
                );
            }
        }
        flush_logs();
        previous(info);
    }));
}

/// Initialises structured tracing for the desktop host (spec §30).
///
/// - `RUST_LOG` controls level filter (default: `info`).
/// - `FM_LOG_FORMAT` controls output format: `compact` (default) or `pretty`.
/// - `FM_LOG_FILE` writes a rolling daily log to the given path prefix (desktop mode).
fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    let format = std::env::var("FM_LOG_FORMAT").unwrap_or_default();
    let log_file = std::env::var("FM_LOG_FILE").ok().or_else(|| {
        // Default desktop log location: OS data dir / procyon / procyon-desktop.log
        fm_application::data_dirs::data_dir().map(|d| {
            d.join("procyon")
                .join("procyon-desktop.log")
                .to_string_lossy()
                .into_owned()
        })
    });

    match log_file {
        Some(path) => {
            let dir = std::path::Path::new(&path)
                .parent()
                .unwrap_or(std::path::Path::new("."));
            let prefix = std::path::Path::new(&path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("fm-desktop");
            let file_appender = tracing_appender::rolling::daily(dir, prefix);
            let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);
            // Kept (not forgotten) so the last buffered lines can be flushed on exit or panic:
            // they are the ones that explain how a session ended.
            *LOG_GUARD.lock().unwrap_or_else(|error| error.into_inner()) = Some(guard);
            tracing_subscriber::registry()
                .with(filter)
                .with(tracing_subscriber::fmt::layer().with_writer(non_blocking))
                .init();
        }
        None => match format.as_str() {
            "pretty" => tracing_subscriber::registry()
                .with(filter)
                .with(tracing_subscriber::fmt::layer().pretty())
                .init(),
            _ => tracing_subscriber::registry()
                .with(filter)
                .with(tracing_subscriber::fmt::layer().compact())
                .init(),
        },
    }
}

#[cfg(test)]
mod tests {
    use tauri::Manager;
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder};
    use tauri::webview::InvokeRequest;

    use super::*;

    #[test]
    fn quit_warning_distinguishes_inflight_from_interrupted_history() {
        use fm_transport_dto::OperationStateDto;
        for state in [
            OperationStateDto::Queued,
            OperationStateDto::Planning,
            OperationStateDto::Running,
            OperationStateDto::Paused,
            OperationStateDto::WaitingForConflictResolution,
            OperationStateDto::Cancelling,
        ] {
            assert!(is_active_operation(state), "{state:?} must warn");
        }
        for state in [
            OperationStateDto::Completed,
            OperationStateDto::CompletedWithWarnings,
            OperationStateDto::Failed,
            OperationStateDto::Cancelled,
            OperationStateDto::Interrupted,
        ] {
            assert!(!is_active_operation(state), "{state:?} must not warn");
        }
    }

    fn create_app<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::App<R> {
        create_app_with_semantic_developer_bundle(builder, false)
    }

    fn create_app_with_semantic_developer_bundle<R: tauri::Runtime>(
        builder: tauri::Builder<R>,
        semantic_developer_bundle: bool,
    ) -> tauri::App<R> {
        let workspace_directory =
            tempfile::tempdir().expect("must create a temp workspace directory");
        let settings_directory = workspace_directory.path().join("settings");
        let workspace_directory = workspace_directory.keep();
        builder
            .manage(AppState {
                service: Arc::new(
                    vault_keychain::attach(FileManagerService::from_config({ let credentials = credentials::build_credential_store(&settings_directory); fm_application::ServiceConfig::new(RuntimeKindDto::Tauri, workspace_directory, settings_directory).events(EventBus::default()).platform(platform::build_platform_adapter()).credential_store(credentials).search_accelerator(platform::build_search_accelerator()) }))
                    .with_semantic_component_capability(Arc::new(
                        fm_application::semantic_components::FakeSemanticComponentCapability::new(),
                    ))
                    .with_semantic_library_service(
                        fm_application::semantic_library::SemanticLibraryService::deterministic_mock(),
                    )
                    .with_semantic_indexing_policy(if semantic_developer_bundle {
                        fm_application::SemanticIndexingPolicy::managed(None)
                    } else {
                        fm_application::SemanticIndexingPolicy::Unmanaged
                    }),
                ),
                diagnostic_errors: fm_application::diagnostics::DiagnosticErrorBuffer::default(),
                semantic_ocr_shutdown: CancellationToken::new(),
            })
            .manage(event_stream::EventSubscriptionRegistry::default())
            .manage(native_menu::NativeMenuActionChannel::default())
            .manage(app_update::PendingAppUpdate::default())
            .invoke_handler(tauri::generate_handler![
                commands::subscribe_events,
                commands::unsubscribe_events,
                commands::get_runtime_capabilities,
                app_update::check_app_update,
                app_update::install_app_update,
                app_update::relaunch_app,
                app_update::get_app_update_channel_version,
                app_data_removal::remove_application_data,
                commands::get_semantic_component_capabilities,
                commands::get_semantic_ocr_status,
                commands::set_semantic_ocr_consent,
            commands::set_semantic_ocr_replace_original,
                commands::start_semantic_ocr_remediation,
                commands::cancel_semantic_ocr_remediation,
                commands::get_semantic_component_status,
                commands::list_semantic_component_profiles,
                commands::create_semantic_component_installation_offer,
                commands::accept_semantic_component_installation_offer,
                commands::pause_semantic_component_indexing,
                commands::resume_semantic_component_indexing,
                commands::create_semantic_component_index_removal_plan,
                commands::confirm_semantic_component_index_removal,
                commands::move_semantic_component_data,
                commands::uninstall_semantic_components,
                commands::install_semantic_component_worker_patch,
                commands::import_semantic_component_local_model,
                commands::plan_semantic_component_model_migration,
                commands::confirm_semantic_component_model_migration,
                commands::checkpoint_semantic_component_model_migration,
                commands::complete_semantic_component_model_migration,
                commands::get_semantic_library_capabilities,
                commands::get_semantic_library_status,
                commands::update_gemma_media,
                commands::initialize_semantic_gemma_library,
                commands::get_semantic_gemma_library_setup,
                commands::list_semantic_vocabularies,
                commands::get_theme_gaps,
                commands::propose_theme_concept,
                commands::inspect_semantic_vocabulary,
            commands::import_semantic_vocabulary,
                commands::update_semantic_vocabulary_labelling,
                commands::export_semantic_vocabulary,
                commands::attach_semantic_vocabulary,
                commands::review_semantic_concept_candidate,
                commands::delete_semantic_vocabulary,
                commands::get_semantic_folder_status,
                commands::inspect_semantic_jsonl_file,
                commands::preview_semantic_enrolment,
                commands::confirm_semantic_enrolment,
                commands::plan_semantic_exclusion,
                commands::confirm_semantic_exclusion,
                commands::resume_semantic_cleanup,
                commands::pause_semantic_library,
                commands::resume_semantic_library,
                commands::update_semantic_eligibility_overrides,
                commands::update_semantic_root_workspaces,
                commands::rescan_semantic_root,
                commands::dismiss_semantic_failed_sources,
                commands::get_system_locations,
                commands::get_volumes,
                commands::eject_volume,
                commands::get_name_index,
                commands::configure_name_index,
                commands::save_session_credentials,
                commands::get_trash,
                commands::restore_trash_items,
                commands::purge_trash_items,
            commands::get_network_hosts,
            commands::mount_network_host,
                commands::get_home_directory,
                commands::expand_environment_path,
                commands::start_native_drag,
                commands::write_os_clipboard_files,
                commands::read_os_clipboard_files,
                commands::native_drag_locations,
                commands::get_file_icon,
                commands::get_thumbnail,
                commands::cancel_thumbnail,
                commands::get_image_rendition,
                commands::download_entry,
                commands::free_local_space,
                commands::keep_downloaded,
                commands::get_finder_tags,
                commands::set_finder_tags,
                commands::get_spotlight_comment,
                commands::set_spotlight_comment,
                commands::get_settings,
                commands::update_settings,
                commands::mcp_server_status,
                commands::store_mcp_secret,
                commands::discard_mcp_secret,
                commands::list_directory,
                commands::list_directory_children,
                commands::refresh_directory,
                commands::navigate_pane,
                commands::get_entry_metadata,
                commands::set_pane_activity,
                commands::set_directory_watches,
                commands::read_file_range,
                commands::resolve_metadata_tokens,
            commands::read_image_metadata,
            commands::inspect_attributes,
            commands::preview_attribute_change,
            commands::inspect_split_set,
            commands::read_image_gps,
            commands::read_image_summaries,
            commands::read_photo_culling,
            commands::read_geo_file,
            commands::geocode_places,
            commands::parse_geo_text,
            commands::export_settings,
            commands::preview_settings_import,
            commands::import_settings,
            commands::list_settings_backups,
            commands::restore_settings_backup,
            commands::read_audio_tags,
            commands::read_font_info,
            commands::read_certificates,
            commands::read_mail,
            commands::read_executable,
            commands::get_lan_status,
            commands::configure_lan,
            commands::open_lan_pairing,
            commands::close_lan_pairing,
            commands::pair_lan_device,
            commands::update_lan_peer,
            commands::remove_lan_peer,
            commands::send_to_lan_device,
            commands::accept_lan_offer,
            commands::decline_lan_offer,
            lan_share::commands::start_lan_share,
            lan_share::commands::list_lan_shares,
            lan_share::commands::stop_lan_share,
            lan_share::commands::share_with_system,
            commands::extract_audio_cover,
            commands::preview_geo_conversion,
            commands::list_rules,
            commands::save_rule,
            commands::delete_rule,
            commands::import_rules,
            commands::dry_run_rule,
            commands::rule_activity,
            commands::list_recipes,
            commands::save_recipe,
            commands::delete_recipe,
            commands::import_recipes,
            commands::preview_recipe,
            commands::run_recipe,
            commands::get_recipe_run,
            commands::cancel_recipe_run,
            commands::convert_geo_text,
            commands::preview_geo_minify,
                commands::describe_video,
                commands::read_video_subtitle,
                commands::open_docx_preview,
                commands::read_docx_preview_resource,
                commands::close_docx_preview,
                commands::open_pptx_preview,
                commands::read_pptx_preview_pdf,
                commands::close_pptx_preview,
                commands::open_structured_view,
                commands::structured_view_status,
                commands::update_structured_view,
                commands::read_structured_rows,
                commands::read_structured_json_window,
                commands::search_structured_rows,
                commands::close_structured_view,
                commands::open_sqlite_view,
                commands::query_sqlite_view,
                commands::close_sqlite_view,
                commands::load_editable_file,
                commands::calculate,
                commands::create_favicon,
                commands::create_file_with_content,
                commands::save_editable_file,
                commands::search_in_file,
                commands::calculate_folder_size,
                commands::archive_summary,
                commands::previous_versions,
            commands::create_share_link,
            commands::restore_previous_version,
            commands::save_previous_version_copy,
            commands::open_previous_version,
            commands::validate_rename_batch,
                commands::scan_disk_usage,
                commands::cancel_disk_usage,
                commands::save_disk_usage_scan,
                commands::list_saved_disk_usage_scans,
                commands::delete_saved_disk_usage_scan,
                commands::compare_disk_usage_scan,
                commands::discover_application_uninstall_candidates,
                commands::remove_application_dock_icon,
                commands::get_file_git_history,
                commands::get_git_repository,
                commands::switch_git_branch,
                commands::get_git_file_diff,
                commands::stage_git_files,
                commands::discard_git_changes,
                commands::get_git_staged_changes,
                commands::get_file_tags,
                commands::assign_file_tag,
                commands::list_file_tags,
                commands::create_file_tag,
            commands::update_file_tag,
            commands::delete_file_tag,
            commands::get_git_repository,
            commands::switch_git_branch,
            commands::get_git_file_diff,
            commands::stage_git_files,
            commands::discard_git_changes,
            commands::get_git_staged_changes,
            commands::get_file_tags,
            commands::assign_file_tag,
            commands::list_file_tags,
            commands::create_file_tag,
            commands::update_file_tag,
            commands::delete_file_tag,
                commands::cache_archive_password,
            commands::use_remembered_archive_password,
            commands::list_archive_edits,
            commands::resolve_archive_edit,
                commands::list_workspaces,
                commands::start_workspace,
                commands::resync_workspace,
                commands::create_workspace,
                commands::get_workspace,
                commands::delete_workspace,
                commands::open_workspace,
                commands::apply_workspace_command,
                commands::start_operation,
                commands::get_link_options,
                commands::find_transfer_conflicts,
                commands::resolve_link_target,
                commands::list_operations,
            commands::list_interrupted_transfers,
            commands::restart_interrupted_transfer,
            commands::discard_interrupted_transfer,
                commands::get_operation,
                commands::cancel_operation,
                commands::pause_operation,
                commands::resume_operation,
                commands::undo_operation,
                commands::resolve_operation_conflict,
                commands::list_actions,
                commands::invoke_action,
                commands::list_plugins,
            commands::list_file_templates,
            commands::stream_file_assistant_reply,
            commands::cancel_file_assistant_reply,
            commands::list_chat_conversations,
            commands::create_chat_conversation,
            commands::get_chat_conversation,
            commands::rename_chat_conversation,
            commands::fork_chat_conversation,
            commands::rewind_chat_conversation,
            commands::list_agent_checkpoints,
            commands::get_agent_friction,
            commands::list_agent_lessons,
            commands::remember_agent_lesson,
            commands::set_agent_lesson_status,
            commands::delete_agent_lesson,
            commands::rewind_agent_files,
            commands::chat_skills,
            commands::chat_files,
            commands::delete_chat_conversation,
            commands::stream_chat_reply,
            commands::terminal_assist,
            commands::terminal_assist_close,
            commands::terminal_assist_cancel,
            commands::terminal_assist_steer,
            commands::terminal_assist_withdraw,
            commands::terminal_shell_history,
            commands::terminal_assist_saved_sessions,
            commands::terminal_assist_resume,
            commands::terminal_assist_delete_saved,
            commands::terminal_assist_describe_command,
            commands::terminal_assist_questions,
            commands::terminal_assist_fork,
            commands::terminal_assist_files,
            commands::terminal_assist_skills,
            commands::terminal_assist_compact,
            commands::get_notes_setup,
            commands::set_notes_root,
            commands::search_notes,
            commands::read_note,
            commands::get_notes_preferences,
            quick_capture::set_notes_preferences,
            commands::get_note_backlinks,
            commands::preview_note_rename,
            commands::rename_note,
            commands::list_notes,
            commands::open_daily_note,
            commands::capture_note,
            commands::save_note_attachment,
            quick_capture::open_quick_capture,
            quick_capture::close_quick_capture,
            commands::draft_note,
            commands::terminal_assist_stream,
            commands::cancel_chat_reply,
            commands::decide_file_approval,
            commands::list_image_prompts,
            commands::save_image_prompt,
            commands::delete_image_prompt,
            commands::get_toolbar_layout,
            commands::save_toolbar_layout,
            commands::reset_toolbar_layout,
            clipboard_history::read_clipboard_history,
            clipboard_history::clear_clipboard_history,
            commands::set_clipboard_text,
            commands::clear_clipboard_text,
            commands::get_vault_status,
            commands::get_encrypted_folders,
            commands::inspect_encrypted_folder,
            commands::unlock_encrypted_folder,
            commands::create_encrypted_folder,
            commands::change_encrypted_folder_passphrase,
            commands::lock_encrypted_folder,
            commands::set_encrypted_folder_settings,
            commands::lock_vault,
            commands::create_vault,
            commands::unlock_vault,
            commands::probe_vault_file,
            commands::set_vault_settings,
            commands::reload_vault,
            commands::search_vault_items,
            commands::get_vault_item,
            commands::save_vault_item,
            commands::delete_vault_item,
            commands::reveal_vault_secret,
            commands::set_vault_recovery_code_used,
            commands::get_vault_totp_code,
            commands::generate_vault_password,
            commands::change_vault_password,
            commands::unlock_vault_with_keychain,
            commands::set_vault_keychain,
            commands::preview_vault_import,
            commands::import_into_vault,
            commands::clear_thumbnail_cache,
            commands::generate_images,
            commands::cancel_image_generation,
            commands::get_generated_image_bytes,
            commands::save_generated_image,
            commands::get_image_generation_progress,
            commands::discard_image_batch,
                            commands::enable_plugin,
                commands::disable_plugin,
                commands::get_plugin_logs,
            commands::render_plugin_preview,
                commands::get_plugin_icon_theme_asset,
                commands::start_search,
                commands::cancel_search,
                commands::start_comparison,
                commands::get_comparison,
                commands::cancel_comparison,
                commands::diff_files,
                commands::diff_rows,
                commands::close_diff,
                commands::generate_sync_plan,
                commands::apply_sync_plan,
                commands::start_checksums,
                commands::get_checksums,
                commands::cancel_checksums,
                commands::render_checksum_file,
                commands::save_checksum_file,
                commands::verify_checksum_file,
                commands::start_duplicate_scan,
                commands::start_music_duplicate_scan,
                commands::get_music_duplicate_scan,
                commands::cancel_music_duplicate_scan,
                commands::start_link_doctor_scan,
                commands::get_link_doctor_scan,
                commands::cancel_link_doctor_scan,
                commands::start_photo_job,
                commands::estimate_photo_job,
                commands::get_photo_job,
                commands::get_photo_job_failures,
                commands::cancel_photo_job,
                commands::get_photo_record,
                commands::get_photo_briefs,
                commands::get_photo_clusters,
                commands::exclude_photo_folder,
            commands::get_photo_orphans,
            commands::preview_photo_write_back,
            commands::start_photo_write_back,
            commands::reset_reused_photo_captions,
            commands::list_photos_by_source,
            commands::select_photos_by_source,
            commands::mark_photos_mine,
            commands::get_operation_companions,
                commands::search_photos,
                commands::get_faces_component,
                commands::remove_faces_component,
                commands::enable_faces,
                commands::install_faces,
                commands::list_face_clusters,
                commands::name_face_cluster,
                commands::merge_face_clusters,
                commands::split_face_cluster,
                commands::reject_faces,
                commands::search_photos_of_person,
                commands::get_face_detail,
                commands::get_face_crop,
                commands::find_link_replacements,
                commands::forget_folder_view,
                commands::manage_watched_folders,
                commands::start_snapshot_job,
                commands::get_snapshot_job,
                commands::cancel_snapshot_job,
                commands::get_duplicate_scan,
                commands::cancel_duplicate_scan,
                commands::list_llm_profile_presets,
                commands::llm_discovery_status,
                commands::detect_local_llm_servers,
                commands::choose_llm_discovery,
                commands::list_llm_profiles,
                commands::create_llm_profile,
                commands::update_llm_profile,
                commands::delete_llm_profile,
                commands::clone_llm_profile,
                commands::export_llm_profile,
                commands::activate_llm_profile,
                commands::classify_llm_endpoint,
                commands::list_llm_roles,
                commands::set_llm_role,
                commands::clear_llm_role,
                commands::grant_llm_profile_consent,
                commands::discover_llm_profile_models,
                commands::discover_llm_profile_draft_models,
                commands::discover_llm_profile_draft_model_limits,
                commands::test_llm_profile,
                commands::preview_document_summary,
                commands::generate_document_summary,
                commands::get_document_summary,
                commands::get_corpus_theme_status,
                commands::analyze_corpus_themes,
                commands::analyze_vocabulary_themes,
                commands::get_corpus_theme_sources,
                commands::record_analyst_decision,
                commands::apply_analyst_examples,
                commands::sample_concept_hits,
                commands::verify_concept_hits,
                commands::get_stance_job_status,
            commands::get_labelling_jobs,
            commands::list_concept_records,
            commands::find_best_sentence,
            commands::cancel_labelling_job,
                commands::cancel_stance_job,
                commands::overrule_stance,
            commands::export_corpus_themes,
                commands::preview_rag,
                commands::generate_rag_answer,
                commands::cancel_rag,
                commands::save_rag_conversation,
                commands::list_saved_rag_conversations,
                commands::delete_rag_conversation,
                commands::resolve_rag_citation,
                commands::get_knowledge_capabilities,
                commands::list_knowledge_roots,
                commands::parse_knowledge_query,
                commands::plan_knowledge_search,
                commands::execute_knowledge_search,
                commands::cancel_knowledge_search,
                commands::resolve_knowledge_source,
                commands::generate_knowledge_answer,
                commands::cancel_knowledge_answer,
                commands::list_connections,
                commands::create_connection,
                commands::get_connection,
                commands::update_connection,
                commands::delete_connection,
                commands::connect_connection,
                commands::disconnect_connection,
                commands::test_connection,
                commands::probe_ssh_host_key,
                commands::accept_ssh_host_key,
            commands::answer_ssh_prompt,
            commands::preview_ssh_config_import,
            commands::import_ssh_config,
                commands::begin_onedrive_authorization,
            commands::list_onedrive_drives,
                commands::get_onedrive_authorization_attempt,
                commands::cancel_onedrive_authorization,
                commands::set_window_decorations,
                commands::get_diagnostics,
                commands::open_devtools,
                commands::record_frontend_diagnostic,
                commands::subscribe_native_menu_actions,
                commands::initialize_window_handle,
                commands::set_native_menu,
            ])
            // Uses the app's real `tauri.conf.json` config (same as `run()`)
            // rather than `mock_context(noop_assets())`'s empty default config,
            // so `is_local_url` resolves the same dev/prod URLs production does.
            .build(build_context())
            .expect("failed to build mock app")
    }

    /// The URL the webview really serves the frontend from, which is the only
    /// origin the app's ACL grants commands to. Windows and Android use the
    /// `http://tauri.localhost` workaround rather than the `tauri://` scheme
    /// (see `WebviewManager::tauri_protocol_url`).
    fn local_protocol_url() -> tauri::Url {
        let url = if cfg!(any(windows, target_os = "android")) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        url.parse().expect("valid url")
    }

    #[test]
    fn desktop_window_has_a_usable_minimum_on_high_density_displays() {
        let context = build_context::<tauri::test::MockRuntime>();
        let window = context
            .config()
            .app
            .windows
            .first()
            .expect("main window config");
        assert_eq!(window.width, 1280.0);
        assert_eq!(window.height, 800.0);
        assert_eq!(window.min_width, Some(960.0));
        assert_eq!(window.min_height, Some(600.0));
    }

    #[test]
    fn native_permissions_deny_plugin_child_in_trusted_window() {
        let mut context = build_context::<tauri::test::MockRuntime>();
        let authority = context.runtime_authority_mut();
        let origin = tauri::ipc::Origin::Local;
        for command in [
            "plugin:updater|check",
            "plugin:updater|download_and_install",
            "plugin:process|restart",
            "plugin:opener|open_url",
        ] {
            assert!(
                authority
                    .resolve_access(command, "main", "main", &origin)
                    .is_some(),
                "{command} should remain available to the trusted main WebView"
            );
            for window in ["main", "workspace-test"] {
                assert!(
                    authority
                        .resolve_access(command, window, "plugin-spa-test", &origin)
                        .is_none(),
                    "{command} should be denied to a child in {window}"
                );
            }
        }
    }

    /// Smoke test (task 0015's acceptance criteria): the app starts, on a
    /// headless `MockRuntime` (no real window), and `getRuntimeCapabilities`
    /// reports `runtime: "tauri"`.
    #[test]
    fn app_starts_and_reports_the_tauri_runtime() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        let response = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "get_runtime_capabilities".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                // The app's ACL only grants commands to the platform's own local
                // protocol URL; anything else counts as remote and is rejected.
                url: local_protocol_url(),
                body: InvokeBody::default(),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("command must succeed")
        .deserialize::<fm_transport_dto::RuntimeCapabilitiesDto>()
        .expect("response must deserialize");

        assert_eq!(response.runtime, RuntimeKindDto::Tauri);
        app.state::<AppState>();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_panel_fails_closed_without_clipboard_isolation() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");
        let error = tauri::async_runtime::block_on(plugin_spa::open_plugin_panel(
            app.handle().clone(),
            webview.as_ref().window(),
            app.state::<AppState>(),
            plugin_spa::OpenPanelRequest {
                plugin_id: "example.plugin".into(),
                action_id: "example.plugin.edit".into(),
                location: fm_transport_dto::LocationDto {
                    provider_id: "local".into(),
                    uri: "file:///selection.svg".into(),
                },
                bounds: plugin_spa::PanelBounds {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                },
                theme: plugin_spa::PanelTheme::Light,
            },
        ))
        .expect_err("WKWebView cannot deny browser clipboard access");
        assert!(matches!(error, plugin_spa::PanelError::Unavailable));
    }

    #[test]
    fn svgo_panel_rejects_remote_location_before_loading() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");
        let error = tauri::async_runtime::block_on(plugin_spa::open_plugin_panel(
            app.handle().clone(),
            webview.as_ref().window(),
            app.state::<AppState>(),
            plugin_spa::OpenPanelRequest {
                plugin_id: "procyon.svgo".into(),
                action_id: "procyon.svgo.open".into(),
                location: fm_transport_dto::LocationDto {
                    provider_id: "sftp".into(),
                    uri: "sftp://host/drawing.svg".into(),
                },
                bounds: plugin_spa::PanelBounds {
                    x: 0.0,
                    y: 0.0,
                    width: 100.0,
                    height: 100.0,
                },
                theme: plugin_spa::PanelTheme::Light,
            },
        ))
        .expect_err("remote SVG must not load into SVGO");
        assert!(matches!(error, plugin_spa::PanelError::Denied));
    }

    #[test]
    fn frontend_diagnostics_survive_in_the_tauri_host_buffer() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "record_frontend_diagnostic".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({
                    "error": {
                        "timestamp": "2026-09-13T19:36:45Z",
                        "message": "failed at /Users/alice/project/src/main.ts",
                        "code": "FRONTEND_UNCAUGHT_ERROR",
                        "context": "token: secret-value"
                    }
                })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("frontend diagnostic command must be registered");

        let diagnostics = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "get_diagnostics".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::default(),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("diagnostics command must be registered")
        .deserialize::<fm_transport_dto::DiagnosticsDto>()
        .expect("diagnostics response must deserialize");

        assert_eq!(diagnostics.recent_errors.len(), 1);
        assert!(
            !diagnostics.recent_errors[0]
                .message
                .contains("/Users/alice")
        );
        assert!(
            !diagnostics.recent_errors[0]
                .context
                .as_deref()
                .unwrap_or_default()
                .contains("secret-value")
        );
    }

    /// Every knowledge command must be registered and usable on the desktop
    /// host without a generation profile, matching the browser host's routes.
    #[test]
    fn knowledge_commands_are_registered_and_work_without_a_generation_profile() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        let capabilities = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "get_knowledge_capabilities".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::default(),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("capability command must be registered")
        .deserialize::<fm_transport_dto::KnowledgeCapabilitiesDto>()
        .expect("response must deserialize");
        assert!(!capabilities.answer_generation);

        let interpretation = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "parse_knowledge_query".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({
                    "request": { "text": "about: wind turbines\nneed: definition\ndo: explain" }
                })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("parse command must be registered")
        .deserialize::<fm_transport_dto::KnowledgeQueryInterpretationDto>()
        .expect("response must deserialize");
        assert_eq!(interpretation.draft.about, vec!["wind turbines".to_owned()]);
        assert!(
            interpretation
                .excluded_from_retrieval
                .iter()
                .any(|field| field.field == "do")
        );

        get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "cancel_knowledge_search".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(
                    serde_json::json!({ "request": { "requestId": uuid::Uuid::new_v4() } }),
                ),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("cancel command must be registered");

        for command in [
            "list_knowledge_roots",
            "plan_knowledge_search",
            "execute_knowledge_search",
            "resolve_knowledge_source",
            "generate_knowledge_answer",
        ] {
            let error = get_ipc_response(
                &webview,
                InvokeRequest {
                    cmd: command.into(),
                    callback: CallbackFn(0),
                    error: CallbackFn(1),
                    url: local_protocol_url(),
                    body: InvokeBody::Json(serde_json::json!({ "request": {} })),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.to_string(),
                },
            )
            .expect_err("an empty request must be rejected by the registered command");
            assert!(
                !error.to_string().contains("not found"),
                "{command} must be registered: {error}"
            );
        }
    }

    /// The optional answer commands must exist on the desktop host with the
    /// same behavior as their HTTP routes: cancellation always succeeds, and
    /// answering an evidence set this host never produced is refused instead
    /// of quietly running a new retrieval.
    #[test]
    fn knowledge_answer_commands_are_registered_and_never_rerun_retrieval() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "cancel_knowledge_answer".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(
                    serde_json::json!({ "request": { "requestId": uuid::Uuid::new_v4() } }),
                ),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("answer cancellation must be registered");

        let error = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "generate_knowledge_answer".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({
                    "request": {
                        "requestId": uuid::Uuid::new_v4(),
                        "workspaceId": uuid::Uuid::new_v4(),
                        "evidenceFingerprint": "sha256:never-retrieved",
                        "profileId": uuid::Uuid::new_v4(),
                        "allowModelKnowledge": false
                    }
                })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect_err("an unknown evidence set must not be answered");

        let message = error.to_string();
        assert!(!message.contains("not found"), "{message}");
        assert!(
            message.contains("knowledgeEvidenceRefreshRequired")
                || message.contains("providerUnavailable")
                || message.contains("permissionDenied"),
            "answering an unknown evidence set must be refused: {message}"
        );
    }

    #[test]
    fn file_icon_command_returns_a_typed_error_for_an_invalid_location() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        let error = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "get_file_icon".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({ "uri": "not a location" })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect_err("invalid location must reject the command");

        assert!(error.to_string().contains("invalidRequest"));
    }

    #[test]
    fn thumbnail_command_returns_a_typed_error_for_an_invalid_location() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        let error = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "get_thumbnail".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(
                    serde_json::json!({ "uri": "not a location", "size": "small" }),
                ),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect_err("invalid location must reject the command");

        assert!(error.to_string().contains("invalidRequest"));
    }

    #[tokio::test]
    async fn disk_usage_command_accepts_progress_correlation_fields() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "scan_disk_usage".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({
                    "request": {
                        "workspaceId": uuid::Uuid::new_v4(),
                        "scanId": uuid::Uuid::new_v4(),
                        "location": {
                            "providerId": "sftp",
                            "uri": "sftp://example.invalid/root"
                        },
                        "expandRoot": false
                    }
                })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("event-driven disk usage must accept a correlated scan request");
    }

    #[test]
    fn cancel_disk_usage_command_is_idempotent_before_scan_registration() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "cancel_disk_usage".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({
                    "scanId": uuid::Uuid::new_v4(),
                })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("cancelling before registration must succeed");
    }

    #[test]
    fn finder_tags_command_returns_a_typed_error_for_an_invalid_location() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        let error = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "get_finder_tags".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({ "uri": "not a location" })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect_err("invalid location must reject the command");

        assert!(error.to_string().contains("invalidRequest"));
    }

    #[test]
    fn spotlight_comment_command_returns_a_typed_error_for_an_invalid_location() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        let error = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "get_spotlight_comment".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({ "uri": "not a location" })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect_err("invalid location must reject the command");

        assert!(error.to_string().contains("invalidRequest"));
    }

    #[tokio::test]
    async fn begin_onedrive_authorization_command_returns_not_found_for_an_unknown_connection() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        let error = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "begin_onedrive_authorization".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({ "connectionId": uuid::Uuid::new_v4() })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect_err("an unknown connection must reject the command");

        assert!(error.to_string().contains("notFound"));
    }

    /// Parity check (task 0110): the same create/begin/poll/cancel sequence
    /// the HTTP surface exposes (`apps/fm-server/tests/it/onedrive_authorization_routes.rs`)
    /// also works identically through the Tauri IPC surface, over the same
    /// `FileManagerService` methods.
    #[tokio::test]
    async fn onedrive_authorization_commands_round_trip_through_create_begin_poll_and_cancel() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        let created = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "create_connection".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({
                    "request": {
                        "name": "My OneDrive",
                        "kind": "oneDrive",
                        "configuration": { "kind": "oneDrive" },
                        "secret": null,
                    }
                })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("create_connection must succeed")
        .deserialize::<fm_transport_dto::ConnectionDto>()
        .expect("response must deserialize");
        assert!(!created.has_credential);

        let begin = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "begin_onedrive_authorization".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({ "connectionId": created.id })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("begin_onedrive_authorization must succeed")
        .deserialize::<fm_transport_dto::BeginOneDriveAuthorizationResponseDto>()
        .expect("response must deserialize");
        assert!(begin.authorization_url.contains("oauth2/v2.0/authorize"));
        assert!(!begin.authorization_url.contains("client_secret"));

        let pending = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "get_onedrive_authorization_attempt".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({ "attemptId": begin.attempt_id })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("get_onedrive_authorization_attempt must succeed")
        .deserialize::<fm_transport_dto::OneDriveAuthorizationAttemptDto>()
        .expect("response must deserialize");
        assert_eq!(
            pending.status,
            fm_transport_dto::OneDriveAuthorizationStatusDto::Pending
        );

        let cancelled = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "cancel_onedrive_authorization".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({ "attemptId": begin.attempt_id })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("cancel_onedrive_authorization must succeed")
        .deserialize::<fm_transport_dto::OneDriveAuthorizationAttemptDto>()
        .expect("response must deserialize");
        assert_eq!(cancelled.id, begin.attempt_id);
    }

    #[tokio::test]
    async fn llm_profile_commands_round_trip_through_the_shared_service() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        macro_rules! invoke {
            ($command:literal, $body:expr) => {
                get_ipc_response(
                    &webview,
                    InvokeRequest {
                        cmd: $command.into(),
                        callback: CallbackFn(0),
                        error: CallbackFn(1),
                        url: local_protocol_url(),
                        body: InvokeBody::Json($body),
                        headers: Default::default(),
                        invoke_key: INVOKE_KEY.to_string(),
                    },
                )
            };
        }

        let presets = invoke!("list_llm_profile_presets", serde_json::json!({}))
            .expect("profile presets command must succeed")
            .deserialize::<Vec<fm_transport_dto::LlmProfilePresetDto>>()
            .expect("presets response must deserialize");
        assert_eq!(presets.len(), 11);
        assert_eq!(presets[5].preset, fm_transport_dto::LlmPresetDto::MlxServe);
        let unsloth = presets
            .iter()
            .find(|preset| preset.preset == fm_transport_dto::LlmPresetDto::Unsloth)
            .expect(
                "the desktop host offers Unsloth Studio, so the image role can name a local server",
            );
        assert_eq!(unsloth.name, "Unsloth Studio");
        assert_eq!(unsloth.base_url, "http://127.0.0.1:8888");
        let studio = presets
            .iter()
            .find(|preset| preset.preset == fm_transport_dto::LlmPresetDto::ModelStudio)
            .expect("the desktop host offers Model Studio too, as the server does");
        assert_eq!(studio.base_url, "https://dashscope.aliyuncs.com/api/v1");
        assert!(
            studio
                .capabilities
                .contains(&fm_transport_dto::LlmApiCapabilityDto::DashscopeTasks),
            "its images API is the asynchronous task API"
        );
        let qwen = presets
            .iter()
            .find(|preset| preset.preset == fm_transport_dto::LlmPresetDto::QwenImage)
            .expect("the desktop host can fill the image role with one choice");
        assert_eq!(qwen.model, "qwen-image");
        assert!(qwen.redact_filenames);

        let created = invoke!(
            "create_llm_profile",
            serde_json::json!({
                "request": {
                    "name": "Local generation",
                    "preset": "ollama",
                    "baseUrl": "http://127.0.0.1:1",
                    "deployment": null,
                    "apiVersion": null,
                    "model": "model-a",
                    "credential": null,
                    "advanced": {
                        "contextWindow": 8192,
                        "maximumAnswerTokens": 1024,
                        "temperature": 0.2,
                        "timeoutSeconds": 1,
                        "tlsPolicy": "requireValidCertificate",
                        "customHeaders": {}
                    },
                    "capabilities": ["chatCompletions"],
                    "redactFilenames": true
                }
            })
        )
        .expect("create profile command must succeed")
        .deserialize::<fm_transport_dto::LlmProfileDto>()
        .expect("profile response must deserialize");
        assert!(!created.has_credential);

        let listed = invoke!("list_llm_profiles", serde_json::json!({}))
            .expect("list profiles command must succeed")
            .deserialize::<Vec<fm_transport_dto::LlmProfileDto>>()
            .expect("profiles response must deserialize");
        assert_eq!(listed.len(), 1);

        let tested = invoke!(
            "test_llm_profile",
            serde_json::json!({ "profileId": created.id })
        )
        .expect("test profile command must return a normalized result")
        .deserialize::<fm_transport_dto::LlmProfileTestResultDto>()
        .expect("test response must deserialize");
        assert!(!tested.success);

        let cloned = invoke!(
            "clone_llm_profile",
            serde_json::json!({ "profileId": created.id })
        )
        .expect("clone profile command must succeed")
        .deserialize::<fm_transport_dto::LlmProfileDto>()
        .expect("clone response must deserialize");
        assert!(!cloned.has_credential);

        let exported = invoke!(
            "export_llm_profile",
            serde_json::json!({ "profileId": created.id })
        )
        .expect("export profile command must succeed")
        .deserialize::<serde_json::Value>()
        .expect("export response must deserialize");
        let exported = exported.to_string().to_ascii_lowercase();
        assert!(!exported.contains("credential"));
        assert!(!exported.contains("consent"));

        invoke!(
            "delete_llm_profile",
            serde_json::json!({
                "profileId": created.id,
                "request": { "credentialDisposition": "retain" }
            })
        )
        .expect("delete profile command must succeed");
    }

    #[tokio::test]
    async fn semantic_component_commands_round_trip_through_the_shared_service() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        macro_rules! invoke {
            ($command:literal, $body:expr) => {
                get_ipc_response(
                    &webview,
                    InvokeRequest {
                        cmd: $command.into(),
                        callback: CallbackFn(0),
                        error: CallbackFn(1),
                        url: local_protocol_url(),
                        body: InvokeBody::Json($body),
                        headers: Default::default(),
                        invoke_key: INVOKE_KEY.to_string(),
                    },
                )
            };
        }

        let capabilities = invoke!("get_semantic_component_capabilities", serde_json::json!({}))
            .expect("semantic capabilities command must succeed")
            .deserialize::<fm_transport_dto::SemanticComponentCapabilitiesDto>()
            .expect("capabilities response must deserialize");
        assert_eq!(
            capabilities.authority,
            fm_transport_dto::SemanticComponentAuthorityDto::DeterministicMock
        );
        assert_eq!(capabilities.operations.len(), 15);

        let status = invoke!("get_semantic_component_status", serde_json::json!({}))
            .expect("semantic status command must succeed")
            .deserialize::<fm_transport_dto::SemanticComponentStatusDto>()
            .expect("status response must deserialize");
        assert_eq!(
            status.lifecycle,
            fm_transport_dto::SemanticComponentLifecycleDto::Absent
        );

        let profiles = invoke!("list_semantic_component_profiles", serde_json::json!({}))
            .expect("semantic profiles command must succeed")
            .deserialize::<Vec<fm_transport_dto::SemanticModelProfileDto>>()
            .expect("profiles response must deserialize");
        assert_eq!(
            profiles.len(),
            if cfg!(feature = "semantic-gemma") {
                4
            } else {
                3
            }
        );
        assert_eq!(
            profiles.iter().any(|profile| {
                profile.profile == fm_transport_dto::SemanticProfileDto::EmbeddingGemma2
            }),
            cfg!(feature = "semantic-gemma")
        );

        let offer = invoke!(
            "create_semantic_component_installation_offer",
            serde_json::json!({
                "request": { "profile": "compactMultilingual" }
            })
        )
        .expect("semantic installation offer command must succeed")
        .deserialize::<fm_transport_dto::SemanticInstallationOfferDto>()
        .expect("installation offer response must deserialize");
        assert!(offer.embeddings_stay_local);

        let install = invoke!(
            "accept_semantic_component_installation_offer",
            serde_json::json!({
                "request": { "offerId": offer.offer_id }
            })
        )
        .expect("semantic installation command must succeed")
        .deserialize::<fm_transport_dto::SemanticInstallReceiptDto>()
        .expect("installation response must deserialize");
        assert_eq!(install.installed_artifact_ids.len(), 3);

        invoke!("pause_semantic_component_indexing", serde_json::json!({}))
            .expect("pause semantic indexing command must succeed");
        invoke!("resume_semantic_component_indexing", serde_json::json!({}))
            .expect("resume semantic indexing command must succeed");

        let removal_plan = invoke!(
            "create_semantic_component_index_removal_plan",
            serde_json::json!({
                "request": {
                    "enrolmentId": "enrolment-1"
                }
            })
        )
        .expect("semantic index removal plan command must succeed")
        .deserialize::<fm_transport_dto::SemanticIndexRemovalPlanDto>()
        .expect("index removal plan response must deserialize");
        assert_eq!(removal_plan.expected.conversation_evidence, 2);

        let removed = invoke!(
            "confirm_semantic_component_index_removal",
            serde_json::json!({
                "request": {
                    "planId": removal_plan.plan_id
                }
            })
        )
        .expect("semantic index removal confirmation command must succeed")
        .deserialize::<fm_transport_dto::SemanticIndexRemovalReceiptDto>()
        .expect("index removal response must deserialize");
        assert!(removed.conversation_evidence_deleted);

        let moved = invoke!(
            "move_semantic_component_data",
            serde_json::json!({
                "request": { "destination": "mock/moved-semantic" }
            })
        )
        .expect("semantic data move command must succeed")
        .deserialize::<fm_transport_dto::SemanticDataMoveReceiptDto>()
        .expect("data move response must deserialize");
        assert_eq!(moved.destination, "mock/moved-semantic");

        let patch = invoke!(
            "install_semantic_component_worker_patch",
            serde_json::json!({
                "request": {
                    "componentId": "fake-worker"
                }
            })
        )
        .expect("semantic worker patch command must succeed")
        .deserialize::<fm_transport_dto::SemanticWorkerPatchResponseDto>()
        .expect("worker patch response must deserialize");
        assert!(patch.receipt.is_none());

        let imported = invoke!(
            "import_semantic_component_local_model",
            serde_json::json!({
                "request": {
                    "sourcePath": "mock/local-model",
                    "modelId": "expert.local",
                    "upstreamRevision": "revision-1",
                    "licenseSpdx": "Apache-2.0",
                    "licenseNotice": "Local model",
                    "tokenizer": "tokenizer-1",
                    "dimensions": 384,
                    "normalization": "unitLength",
                    "runtimeComponentId": "fake-runtime",
                    "runtimeVersionRequirement": "^1.0",
                    "languageCoverage": ["en"],
                    "estimatedDiskBytes": 100,
                    "estimatedRamBytes": 200,
                    "profile": "compactEnglish",
                    "estimate": { "documents": 1, "sourceBytes": 10 }
                }
            })
        )
        .expect("local semantic model import command must succeed")
        .deserialize::<fm_transport_dto::SemanticModelMigrationPlanDto>()
        .expect("local model import response must deserialize");
        assert!(imported.requires_confirmation);

        let plan = invoke!(
            "plan_semantic_component_model_migration",
            serde_json::json!({
                "request": {
                    "profile": "multilingualQuality",
                    "estimate": { "documents": 2, "sourceBytes": 20 }
                }
            })
        )
        .expect("semantic model migration plan command must succeed")
        .deserialize::<fm_transport_dto::SemanticModelMigrationPlanDto>()
        .expect("model migration plan response must deserialize");

        let progress = invoke!(
            "confirm_semantic_component_model_migration",
            serde_json::json!({
                "request": { "migrationId": plan.migration_id }
            })
        )
        .expect("semantic model migration confirmation command must succeed")
        .deserialize::<fm_transport_dto::SemanticModelMigrationProgressDto>()
        .expect("model migration confirmation response must deserialize");
        assert_eq!(progress.completed_documents, 0);

        let progress = invoke!(
            "checkpoint_semantic_component_model_migration",
            serde_json::json!({
                "request": {
                    "migrationId": progress.migration_id,
                    "completedDocuments": 2,
                    "resumeCursor": "cursor-2"
                }
            })
        )
        .expect("semantic model migration checkpoint command must succeed")
        .deserialize::<fm_transport_dto::SemanticModelMigrationProgressDto>()
        .expect("model migration checkpoint response must deserialize");
        assert_eq!(progress.completed_documents, 2);

        let selection = invoke!(
            "complete_semantic_component_model_migration",
            serde_json::json!({
                "request": { "migrationId": progress.migration_id }
            })
        )
        .expect("semantic model migration completion command must succeed")
        .deserialize::<fm_transport_dto::SemanticModelSelectionDto>()
        .expect("model migration completion response must deserialize");
        assert_eq!(
            selection.profile,
            fm_transport_dto::SemanticProfileDto::MultilingualQuality
        );

        let uninstall = invoke!(
            "uninstall_semantic_components",
            serde_json::json!({
                "request": { "indexDecision": "delete" }
            })
        )
        .expect("semantic component uninstall command must succeed")
        .deserialize::<fm_transport_dto::SemanticUninstallReceiptDto>()
        .expect("semantic component uninstall response must deserialize");
        assert_eq!(
            uninstall.index_decision,
            fm_transport_dto::SemanticIndexRetentionDecisionDto::Delete
        );
    }

    #[test]
    fn semantic_ocr_commands_are_registered_and_return_typed_unavailable_errors() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        let status = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "get_semantic_ocr_status".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({})),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect("OCR status command must succeed")
        .deserialize::<fm_transport_dto::SemanticOcrStatusDto>()
        .expect("OCR status must deserialize");
        assert!(!status.enabled);
        assert!(matches!(
            status.availability,
            fm_transport_dto::SemanticOcrAvailabilityDto::Unavailable {
                reason: fm_transport_dto::SemanticOcrUnavailableReasonDto::HostUnavailable,
                ..
            }
        ));

        let error = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "set_semantic_ocr_consent".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({
                    "request": { "enabled": true }
                })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect_err("unavailable OCR consent must be rejected");
        assert!(error.to_string().contains("\"code\":\"unavailable\""));
        assert!(error.to_string().contains("\"code\":\"hostUnavailable\""));

        let start_error = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "start_semantic_ocr_remediation".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({
                    "request": { "scope": "allReported" }
                })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect_err("disabled OCR remediation must reject a job");
        assert!(start_error.to_string().contains("\"code\":\"disabled\""));

        let cancel_error = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "cancel_semantic_ocr_remediation".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({
                    "request": { "jobId": "not-a-job-id" }
                })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect_err("malformed OCR job id must reject cancellation");
        assert!(
            cancel_error
                .to_string()
                .contains("\"code\":\"invalidRequest\"")
        );
    }

    #[tokio::test]
    async fn semantic_library_commands_round_trip_through_the_shared_service() {
        let app = create_app_with_semantic_developer_bundle(mock_builder(), true);
        let workspace = app
            .state::<AppState>()
            .service
            .start_workspace(None)
            .await
            .expect("start workspace");
        let pane = workspace
            .panes
            .iter()
            .find(|pane| pane.id == workspace.active_pane_id)
            .expect("active pane");
        let tab = pane
            .tabs
            .iter()
            .find(|tab| tab.id == pane.active_tab_id)
            .expect("active tab");
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        let invoke = |command: &'static str, request: serde_json::Value| {
            get_ipc_response(
                &webview,
                InvokeRequest {
                    cmd: command.into(),
                    callback: CallbackFn(0),
                    error: CallbackFn(1),
                    url: local_protocol_url(),
                    body: InvokeBody::Json(request),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.to_string(),
                },
            )
        };

        let capabilities = invoke("get_semantic_library_capabilities", serde_json::json!({}))
            .expect("library capabilities")
            .deserialize::<fm_transport_dto::SemanticLibraryCapabilitiesDto>()
            .expect("capabilities DTO");
        assert_eq!(
            capabilities.authority,
            fm_transport_dto::SemanticLibraryAuthorityDto::DeterministicMock
        );

        let preview = invoke(
            "preview_semantic_enrolment",
            serde_json::json!({
                "request": {
                    "workspaceId": workspace.id,
                    "location": tab.location,
                    "recursive": true
                }
            }),
        )
        .expect("enrolment preview")
        .deserialize::<fm_transport_dto::SemanticEnrolmentPreviewDto>()
        .expect("preview DTO");
        assert!(preview.normalized_excerpts_retained_locally);

        let status = invoke(
            "confirm_semantic_enrolment",
            serde_json::json!({
                "request": {
                    "confirmationId": preview.confirmation_id,
                    "policyRevision": preview.policy_revision,
                    "workspaceId": workspace.id,
                    "location": tab.location
                }
            }),
        )
        .expect("confirm enrolment")
        .deserialize::<fm_transport_dto::SemanticLibraryStatusDto>()
        .expect("status DTO");
        assert_eq!(status.roots.len(), 1);
    }

    #[test]
    fn semantic_component_commands_return_the_shared_typed_error() {
        let app = create_app(mock_builder());
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .expect("failed to build mock webview");

        let error = get_ipc_response(
            &webview,
            InvokeRequest {
                cmd: "accept_semantic_component_installation_offer".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: local_protocol_url(),
                body: InvokeBody::Json(serde_json::json!({
                    "request": { "offerId": "unknown-offer" }
                })),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.to_string(),
            },
        )
        .expect_err("unknown offer must reject the command");

        assert!(error.to_string().contains("consentRequired"));
        assert!(error.to_string().contains("requestId"));
    }
}
