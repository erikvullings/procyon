//! Quick capture (task 0531), desktop only by design: a system-wide shortcut opens a small window
//! whose line is appended to the inbox or today's note. The window loads the frontend bundle with
//! `?capture=1`; the writing is `NotesService`'s.

use std::str::FromStr as _;
use std::sync::atomic::{AtomicBool, Ordering};

use fm_transport_dto::{ApplicationErrorDto, NotesPreferencesDto};
use tauri::{AppHandle, Manager as _, Runtime, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt as _, Shortcut, ShortcutState};

use crate::AppState;
use crate::command_failure::CommandFailure;

/// Label of the capture window; also named in `capabilities/default.json`.
pub(crate) const CAPTURE_WINDOW: &str = "capture";

/// Whether another application was in front when the capture window opened, so closing it can
/// give the focus back.
static OPENED_FROM_OUTSIDE: AtomicBool = AtomicBool::new(false);

/// The shortcut plugin, opening the capture window when the registered shortcut is pressed.
pub(crate) fn shortcut_plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed
                && let Err(error) = show(app)
            {
                tracing::warn!(%error, "could not open quick capture");
            }
        })
        .build()
}

/// The shortcut of the preferences; `None` when it is turned off.
fn parse_shortcut(text: &str) -> Result<Option<Shortcut>, CommandFailure> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    Shortcut::from_str(text)
        .ok()
        // A bare key would be taken away from every application.
        .filter(|shortcut| !shortcut.mods.is_empty())
        .map(Some)
        .ok_or_else(|| {
            CommandFailure::new("notesShortcutInvalid", format!("{text} is not a shortcut"))
        })
}

/// Registers `shortcut` instead of any earlier one.
fn register<R: Runtime>(app: &AppHandle<R>, shortcut: &str) -> Result<(), CommandFailure> {
    let shortcut = parse_shortcut(shortcut)?;
    let manager = app.global_shortcut();
    manager.unregister_all().map_err(CommandFailure::platform)?;
    match shortcut {
        Some(shortcut) => manager
            .register(shortcut)
            .map_err(|error| CommandFailure::new("notesShortcutUnavailable", error.to_string())),
        None => Ok(()),
    }
}

/// Registers the saved shortcut at startup; a shortcut another program holds is only logged.
pub(crate) fn register_saved<R: Runtime>(app: &AppHandle<R>) {
    let shortcut = app
        .state::<AppState>()
        .service
        .notes_preferences()
        .capture_shortcut;
    if let Err(error) = register(app, &shortcut) {
        tracing::warn!(%error, "could not register the quick capture shortcut");
    }
}

/// Stores the notes preferences and applies the capture shortcut (task 0531). A shortcut that
/// cannot be parsed stores nothing.
#[tauri::command]
pub(crate) async fn set_notes_preferences<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    request: NotesPreferencesDto,
) -> Result<NotesPreferencesDto, serde_json::Value> {
    let as_value = |failure: CommandFailure| serde_json::to_value(failure).unwrap_or_default();
    parse_shortcut(&request.capture_shortcut).map_err(as_value)?;
    let stored = state
        .service
        .set_notes_preferences(request)
        .map_err(|error| {
            let dto: ApplicationErrorDto = error.into_dto(uuid::Uuid::new_v4());
            serde_json::to_value(dto).unwrap_or_default()
        })?;
    register(&app, &stored.capture_shortcut).map_err(as_value)?;
    Ok(stored)
}

fn show<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let focused = app
        .webview_windows()
        .values()
        .any(|window| window.is_focused().unwrap_or(false));
    if let Some(window) = app.get_webview_window(CAPTURE_WINDOW) {
        window.show()?;
        return window.set_focus();
    }
    OPENED_FROM_OUTSIDE.store(!focused, Ordering::Relaxed);
    let window = tauri::WebviewWindowBuilder::new(
        app,
        CAPTURE_WINDOW,
        tauri::WebviewUrl::App("index.html?capture=1".into()),
    )
    .title("Procyon")
    .inner_size(520.0, 140.0)
    .resizable(false)
    .always_on_top(true)
    .center()
    .focused(true)
    .build()?;
    window.set_focus()
}

/// Opens the capture window from inside the app.
#[tauri::command]
pub(crate) async fn open_quick_capture<R: Runtime>(
    app: AppHandle<R>,
) -> Result<(), CommandFailure> {
    show(&app).map_err(CommandFailure::platform)
}

/// Closes the capture window and hands the focus back to where it came from.
#[tauri::command]
pub(crate) async fn close_quick_capture<R: Runtime>(
    app: AppHandle<R>,
) -> Result<(), CommandFailure> {
    if let Some(window) = app.get_webview_window(CAPTURE_WINDOW) {
        window.close().map_err(CommandFailure::platform)?;
    }
    #[cfg(target_os = "macos")]
    if OPENED_FROM_OUTSIDE.swap(false, Ordering::Relaxed) {
        app.hide().map_err(CommandFailure::platform)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortcut_needs_a_modifier_and_may_be_empty() {
        assert!(matches!(parse_shortcut("  "), Ok(None)));
        assert!(matches!(
            parse_shortcut("CommandOrControl+Alt+N"),
            Ok(Some(_))
        ));
        assert!(parse_shortcut("N").is_err());
        assert!(parse_shortcut("Ctrl+NotAKey").is_err());
    }
}
