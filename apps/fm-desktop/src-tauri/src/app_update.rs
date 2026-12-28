//! Desktop application updates for the Settings update controls.
//!
//! Stable builds poll the endpoint configured in `tauri.conf.json`. Builds that opted in to beta
//! releases poll the beta endpoint instead; its manifest is a superset of the stable one (every
//! stable release is published to both), so a beta user never lags behind the stable channel.
//! The check keeps the offered update here so the install step downloads exactly what the
//! user was shown, whichever channel offered it.

use crate::command_failure::CommandFailure;
use crate::unsaved_changes::{self, UnsavedChanges};
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime, State};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};
use tauri_plugin_updater::{Update, UpdaterBuilder, UpdaterExt};
use tokio::sync::oneshot;

/// Signed update manifest that carries beta releases as well as stable ones.
const BETA_ENDPOINT: &str =
    "https://github.com/erikvullings/procyon/releases/download/updater-beta/latest.json";
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// The update offered by the last check, awaiting installation.
#[derive(Default)]
pub(crate) struct PendingAppUpdate(Mutex<Option<Update>>);

/// What the Settings UI shows about an offered update.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppUpdateMetadata {
    current_version: String,
    version: String,
    body: Option<String>,
}

/// Download progress, shaped like the updater plugin's own events.
#[derive(Clone, Serialize)]
#[serde(tag = "event", content = "data")]
pub(crate) enum AppUpdateDownloadEvent {
    #[serde(rename_all = "camelCase")]
    Started {
        content_length: Option<u64>,
    },
    #[serde(rename_all = "camelCase")]
    Progress {
        chunk_length: usize,
    },
    Finished,
}

/// A pre-release build (`0.7.0-6`) always follows the beta channel: the stable channel only offers
/// older versions, which would strand a beta tester without ever reporting a newer build.
fn use_beta_channel(include_beta: bool, current: &str) -> bool {
    include_beta || current.contains('-')
}

fn updater_builder<R: Runtime>(
    app: &AppHandle<R>,
    include_beta: bool,
) -> Result<UpdaterBuilder, CommandFailure> {
    let mut builder = app.updater_builder().timeout(CHECK_TIMEOUT);
    if use_beta_channel(include_beta, &app.package_info().version.to_string()) {
        let endpoint = BETA_ENDPOINT
            .parse::<tauri::Url>()
            .map_err(CommandFailure::platform)?;
        builder = builder
            .endpoints(vec![endpoint])
            .map_err(CommandFailure::platform)?;
    }
    Ok(builder)
}

/// Checks the stable (or, when opted in, the beta) channel and remembers any newer release.
#[tauri::command]
pub(crate) async fn check_app_update<R: Runtime>(
    app: AppHandle<R>,
    pending: State<'_, PendingAppUpdate>,
    include_beta: bool,
) -> Result<Option<AppUpdateMetadata>, CommandFailure> {
    let update = updater_builder(&app, include_beta)?
        .build()
        .map_err(CommandFailure::platform)?
        .check()
        .await
        .map_err(CommandFailure::platform)?;
    let metadata = update.as_ref().map(|update| AppUpdateMetadata {
        current_version: update.current_version.clone(),
        version: update.version.clone(),
        body: update.body.clone(),
    });
    *pending.0.lock().map_err(|_| poisoned())? = update;
    Ok(metadata)
}

/// Asks before an update restart throws away unsaved text and, when `operations` is set, stops
/// running file operations. False when the person keeps working.
async fn may_restart<R: Runtime>(app: &AppHandle<R>, operations: bool) -> bool {
    let unsaved = app.state::<UnsavedChanges>();
    if unsaved.must_ask_for_update() {
        let (answer, answered) = oneshot::channel();
        unsaved_changes::ask_discard(app, move |discard| {
            let _ = answer.send(discard);
        });
        if !answered.await.unwrap_or(false) {
            return false;
        }
        unsaved.approve_update();
    }
    if operations && crate::has_active_operations(&app.state::<crate::AppState>().service) {
        let language = app
            .state::<crate::AppState>()
            .service
            .get_settings()
            .language;
        let text = crate::exit_dialog::text_for(language);
        let (answer, answered) = oneshot::channel();
        let quit_anyway = text.quit_anyway;
        app.dialog()
            .message(text.operations)
            .title(text.title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                quit_anyway.into(),
                text.keep_working.into(),
            ))
            .show_with_result(move |result| {
                let _ = answer.send(
                    matches!(result, MessageDialogResult::Custom(label) if label == quit_anyway),
                );
            });
        if !answered.await.unwrap_or(false) {
            unsaved.withdraw_update();
            return false;
        }
    }
    true
}

fn cancelled() -> CommandFailure {
    CommandFailure::new(
        "appUpdateCancelled",
        "The app was not restarted because you chose to keep working.",
    )
}

/// Downloads and installs the update the last check offered, reporting progress on `on_event`.
///
/// Asks about unsaved text and file operations first: on Windows installing ends the process.
#[tauri::command]
pub(crate) async fn install_app_update<R: Runtime>(
    app: AppHandle<R>,
    pending: State<'_, PendingAppUpdate>,
    on_event: Channel<AppUpdateDownloadEvent>,
) -> Result<(), CommandFailure> {
    let asked_operations = crate::has_active_operations(&app.state::<crate::AppState>().service);
    if !may_restart(&app, true).await {
        return Err(cancelled());
    }
    let installed = download_and_install(&app, &pending, on_event, asked_operations).await;
    if installed.is_err() {
        app.state::<UnsavedChanges>().withdraw_update();
    }
    installed
}

async fn download_and_install<R: Runtime>(
    app: &AppHandle<R>,
    pending: &PendingAppUpdate,
    on_event: Channel<AppUpdateDownloadEvent>,
    asked_operations: bool,
) -> Result<(), CommandFailure> {
    let mut update = pending
        .0
        .lock()
        .map_err(|_| poisoned())?
        .take()
        .ok_or_else(|| {
            CommandFailure::new(
                "appUpdateUnavailable",
                "The selected application update is no longer available.",
            )
        })?;
    // The check's short timeout must not cut off a long download.
    update.timeout = None;
    let mut first_chunk = true;
    let finished = on_event.clone();
    let bytes = update
        .download(
            |chunk_length, content_length| {
                if std::mem::take(&mut first_chunk) {
                    let _ = on_event.send(AppUpdateDownloadEvent::Started { content_length });
                }
                let _ = on_event.send(AppUpdateDownloadEvent::Progress { chunk_length });
            },
            || {
                let _ = finished.send(AppUpdateDownloadEvent::Finished);
            },
        )
        .await
        .map_err(CommandFailure::platform)?;
    // Work may have appeared during the download.
    if !may_restart(app, !asked_operations).await {
        *pending.0.lock().map_err(|_| poisoned())? = Some(update);
        return Err(cancelled());
    }
    update.install(bytes).map_err(CommandFailure::platform)
}

/// Returns the version offered by the channel, newer than this build or not.
#[tauri::command]
pub(crate) async fn get_app_update_channel_version<R: Runtime>(
    app: AppHandle<R>,
    include_beta: bool,
) -> Result<String, CommandFailure> {
    use std::sync::Arc;
    let offered = Arc::new(Mutex::new(None::<String>));
    let captured = Arc::clone(&offered);
    let mut builder = updater_builder(&app, include_beta)?;
    builder = builder.version_comparator(move |current, release| {
        let newer = release.version > current;
        if let Ok(mut version) = captured.lock() {
            *version = Some(release.version.to_string());
        }
        newer
    });
    builder
        .build()
        .map_err(CommandFailure::platform)?
        .check()
        .await
        .map_err(CommandFailure::platform)?;
    let version = offered.lock().map_err(|_| poisoned())?.clone();
    version.ok_or_else(|| {
        CommandFailure::new(
            "appUpdateChannelSilent",
            "the update channel did not report a version",
        )
    })
}

fn poisoned() -> CommandFailure {
    CommandFailure::new(
        "appUpdateStateUnavailable",
        "application update state is unavailable",
    )
}

#[cfg(test)]
mod tests {
    use super::use_beta_channel;
    #[test]
    fn pre_release_builds_follow_the_beta_channel_even_when_not_opted_in() {
        assert!(use_beta_channel(false, "0.7.0-5"));
        assert!(use_beta_channel(true, "0.7.0-5"));
    }

    #[test]
    fn stable_builds_follow_the_beta_channel_only_when_opted_in() {
        assert!(!use_beta_channel(false, "0.7.0"));
        assert!(use_beta_channel(true, "0.7.0"));
    }
}

/// Restarts the app after an installed update.
///
/// The process plugin's `relaunch()` starts the new binary directly while this process is still
/// alive, so macOS shows a second Dock icon for the new process and leaves the first one behind
/// with no windows. On macOS this therefore waits for this process to end and then starts the
/// bundle through LaunchServices (`open`), like a launch from Finder; elsewhere it restarts
/// in place.
#[tauri::command]
pub(crate) async fn relaunch_app<R: Runtime>(app: AppHandle<R>) -> Result<(), CommandFailure> {
    // Before the helper below is spawned: it reopens the app whenever this process ends.
    if !may_restart(&app, false).await {
        return Err(cancelled());
    }
    app.state::<UnsavedChanges>().approve_restart();
    let restarted = restart(&app);
    if restarted.is_err() {
        app.state::<UnsavedChanges>().revoke();
    }
    restarted
}

fn restart<R: Runtime>(app: &AppHandle<R>) -> Result<(), CommandFailure> {
    #[cfg(target_os = "macos")]
    let helper = std::env::current_exe()
        .map_err(CommandFailure::platform)?
        .ancestors()
        .nth(3)
        .filter(|path| path.extension().is_some_and(|extension| extension == "app"))
        .map(std::path::Path::to_path_buf);
    #[cfg(target_os = "macos")]
    if let Some(bundle) = helper {
        std::process::Command::new("/bin/sh")
            .arg("-c")
            // Arguments, not interpolation: the bundle path never passes through the shell.
            .arg("while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open \"$2\"")
            .arg("relaunch")
            .arg(std::process::id().to_string())
            .arg(bundle)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(CommandFailure::platform)?;
        // The restart must not ask about background work: asked already, and the workers may
        // ship new code.
        app.state::<crate::ExitWarning>().approve_exit();
        app.exit(0);
        return Ok(());
    }
    app.state::<crate::ExitWarning>().approve_exit();
    app.restart()
}
