//! Carries out a launch request in the running app (task 0540): the first launch, a second launch
//! handed over by the single-instance plugin, and links or folders the system asks us to open.

use std::path::Path;

use fm_transport_dto::LanguageDto;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use uuid::Uuid;

use crate::launch::{self, LaunchTarget, NamedConnection, PendingReveals};
use crate::window_session::{WindowSession, is_workspace_window};
use crate::{AppState, cli_args, commands};

/// Tells a window that reveals are waiting for it.
const REVEALS_EVENT: &str = "launch-reveals";

/// Where the tabs of a launch go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Destination {
    /// The focused (else the newest) window, or a new one when there is none to use.
    CurrentWindow,
    /// A window of their own.
    NewWindow,
}

/// Opens what `argv` (without the program name) asks for. Does nothing and returns `false` when
/// it asks for nothing or cannot be understood, leaving the caller's ordinary behaviour.
pub(crate) async fn handle_arguments<R: Runtime>(
    app: &AppHandle<R>,
    argv: Vec<String>,
    cwd: &Path,
) -> bool {
    let args = match cli_args::parse(argv) {
        Ok(args) if !args.is_empty() => args,
        Ok(args) if args.new_window => {
            open(app, Vec::new(), Destination::NewWindow).await;
            return true;
        }
        Ok(_) => return false,
        Err(error) => {
            tracing::warn!(%error, "ignoring launch arguments");
            return false;
        }
    };
    let service = app.state::<AppState>().service.clone();
    let connections: Vec<NamedConnection> = service
        .list_connections()
        .await
        .unwrap_or_default()
        .iter()
        .map(NamedConnection::from)
        .collect();
    let resolution = launch::resolve(&args, cwd, &connections);
    for problem in &resolution.problems {
        tracing::warn!("{problem}");
    }
    if resolution.targets.is_empty() {
        return false;
    }
    let destination = if args.new_window {
        Destination::NewWindow
    } else {
        Destination::CurrentWindow
    };
    let (needs_consent, immediate): (Vec<_>, Vec<_>) = resolution
        .targets
        .into_iter()
        .partition(|target| args.untrusted && target.remote);
    if !immediate.is_empty() {
        open(app, immediate, destination).await;
    }
    if !needs_consent.is_empty() {
        confirm_then_open(app, needs_consent, destination);
    }
    true
}

/// Asks before connecting anywhere on behalf of another application's link.
fn confirm_then_open<R: Runtime>(
    app: &AppHandle<R>,
    targets: Vec<LaunchTarget>,
    destination: Destination,
) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

    let text = consent_text_for(app.state::<AppState>().service.get_settings().language);
    let locations: Vec<&str> = targets
        .iter()
        .map(|target| target.folder.uri.as_str())
        .collect();
    let message = format!("{}\n\n{}", text.message, locations.join("\n"));
    let app = app.clone();
    app.clone()
        .dialog()
        .message(message)
        .title(text.title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            text.connect.to_owned(),
            text.cancel.to_owned(),
        ))
        .show(move |accepted| {
            if accepted {
                tauri::async_runtime::spawn(async move {
                    open(&app, targets, destination).await;
                });
            }
        });
}

async fn open<R: Runtime>(
    app: &AppHandle<R>,
    targets: Vec<LaunchTarget>,
    destination: Destination,
) {
    if let Err(error) = try_open(app, &targets, destination).await {
        tracing::warn!(%error, "could not open what the launch asked for");
    }
}

async fn try_open<R: Runtime>(
    app: &AppHandle<R>,
    targets: &[LaunchTarget],
    destination: Destination,
) -> Result<(), String> {
    let service = app.state::<AppState>().service.clone();
    let current = current_window_workspace(app);
    // macOS: a window on another desktop is not the one the user is looking at.
    #[cfg(target_os = "macos")]
    let destination = if current.is_some() && !commands::has_workspace_window_on_active_space(app) {
        Destination::NewWindow
    } else {
        destination
    };

    let (label, workspace_id) = match (destination, current) {
        (Destination::CurrentWindow, Some(current)) => current,
        (_, current) => {
            let forked = service
                .fork_workspace(current.map(|(_, id)| id))
                .await
                .map_err(|error| error.to_string())?;
            let window = commands::build_workspace_window(app, forked.id)
                .map_err(|error| error.to_string())?;
            (window.label().to_owned(), forked.id)
        }
    };
    let reveals = launch::open_targets(&service, workspace_id, targets)
        .await
        .map_err(|error| error.message)?;
    app.state::<PendingReveals>().add(workspace_id, reveals);
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = app.emit_to(label.as_str(), REVEALS_EVENT, ());
    }
    Ok(())
}

/// The workspace window in use: the focused one, else the newest.
fn current_window_workspace<R: Runtime>(app: &AppHandle<R>) -> Option<(String, Uuid)> {
    let session = app.state::<WindowSession>();
    app.webview_windows()
        .into_iter()
        .filter(|(label, window)| {
            is_workspace_window(label) && window.is_focused().unwrap_or(false)
        })
        .find_map(|(label, _)| {
            let workspace_id = session.workspace_of(&label)?;
            Some((label, workspace_id))
        })
        .or_else(|| {
            session
                .latest()
                .filter(|(label, _)| app.get_webview_window(label).is_some())
        })
}

/// Registers Finder's "Open in Procyon" service.
#[cfg(target_os = "macos")]
pub(crate) fn register_system_services<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    fm_platform_macos::register_open_service(move |paths| {
        let arguments = paths
            .into_iter()
            .filter_map(|path| path.into_os_string().into_string().ok())
            .collect();
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            handle_arguments(&app, arguments, Path::new("/")).await;
        });
    });
}

/// Handles the launch this process was started with. Called from `setup`, after the startup
/// windows exist and before their frontends run.
pub(crate) fn handle_first_launch<R: Runtime>(app: &AppHandle<R>) {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .filter_map(|arg| arg.into_string().ok())
        .collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    tauri::async_runtime::block_on(async {
        record_default_window(app).await;
        if !argv.is_empty() {
            handle_arguments(app, argv, &cwd).await;
        }
    });
}

/// A fresh install has one window that has not said which workspace it shows yet. It will ask for
/// the one this returns, so a launch (or an "Open With" arriving now) can already open tabs in it.
async fn record_default_window<R: Runtime>(app: &AppHandle<R>) {
    let session = app.state::<WindowSession>();
    if session.latest().is_some() {
        return;
    }
    let service = app.state::<AppState>().service.clone();
    if let Some(label) = app.webview_windows().keys().next()
        && let Ok(workspace) = service.start_workspace(None).await
    {
        session.record(label, workspace.id);
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ConsentText {
    title: &'static str,
    message: &'static str,
    connect: &'static str,
    cancel: &'static str,
}

const fn consent_text(
    title: &'static str,
    message: &'static str,
    connect: &'static str,
    cancel: &'static str,
) -> ConsentText {
    ConsentText {
        title,
        message,
        connect,
        cancel,
    }
}

const fn consent_text_for(language: LanguageDto) -> &'static ConsentText {
    match language {
        LanguageDto::En => {
            &const {
                consent_text(
                    "Open a remote location?",
                    "A link from another application asks Procyon to connect to:",
                    "Connect",
                    "Cancel",
                )
            }
        }
        LanguageDto::Nl => {
            &const {
                consent_text(
                    "Externe locatie openen?",
                    "Een link van een andere toepassing vraagt Procyon verbinding te maken met:",
                    "Verbinden",
                    "Annuleren",
                )
            }
        }
        LanguageDto::De => {
            &const {
                consent_text(
                    "Entfernten Ort öffnen?",
                    "Ein Link aus einer anderen Anwendung bittet Procyon, eine Verbindung herzustellen zu:",
                    "Verbinden",
                    "Abbrechen",
                )
            }
        }
        LanguageDto::Fr => {
            &const {
                consent_text(
                    "Ouvrir un emplacement distant ?",
                    "Un lien d'une autre application demande à Procyon de se connecter à :",
                    "Se connecter",
                    "Annuler",
                )
            }
        }
        LanguageDto::Es => {
            &const {
                consent_text(
                    "¿Abrir una ubicación remota?",
                    "Un enlace de otra aplicación pide a Procyon que se conecte a:",
                    "Conectar",
                    "Cancelar",
                )
            }
        }
        LanguageDto::It => {
            &const {
                consent_text(
                    "Aprire una posizione remota?",
                    "Un collegamento di un'altra applicazione chiede a Procyon di connettersi a:",
                    "Connetti",
                    "Annulla",
                )
            }
        }
        LanguageDto::Pt => {
            &const {
                consent_text(
                    "Abrir uma localização remota?",
                    "Uma ligação de outra aplicação pede ao Procyon que se ligue a:",
                    "Ligar",
                    "Cancelar",
                )
            }
        }
        LanguageDto::Pl => {
            &const {
                consent_text(
                    "Otworzyć lokalizację zdalną?",
                    "Odnośnik z innej aplikacji prosi Procyon o połączenie z:",
                    "Połącz",
                    "Anuluj",
                )
            }
        }
    }
}
