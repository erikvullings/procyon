//! Windows holding unsaved editor text (tasks 0512 and 0513). A desktop window closes without the
//! page's `beforeunload`, so the frontend reports it here and closing or quitting asks first.
//!
//! The frontend only reports changes, so a window stays listed as long as its text is unsaved.
//! Agreeing to discard it is recorded beside that list, and taken back when the close or quit
//! does not happen after all.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Manager, Runtime, State, Window};

use crate::{AppState, exit_dialog};

#[derive(Default)]
struct Windows {
    dirty: HashSet<String>,
    /// Dirty windows whose text may go with the close or quit under way.
    discard: HashSet<String>,
    /// Dirty windows whose text may go with the restart of the update being installed.
    update: HashSet<String>,
}

#[derive(Default)]
pub(crate) struct UnsavedChanges {
    windows: Mutex<Windows>,
    /// The confirmation is on screen.
    asking: AtomicBool,
}

impl UnsavedChanges {
    fn windows(&self) -> MutexGuard<'_, Windows> {
        self.windows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A report from `window`, which also withdraws what was agreed for it.
    pub(crate) fn set(&self, window: &str, dirty: bool) {
        let mut windows = self.windows();
        windows.discard.remove(window);
        windows.update.remove(window);
        if dirty {
            windows.dirty.insert(window.to_owned());
        } else {
            windows.dirty.remove(window);
        }
    }

    /// Whether closing `window` must ask first.
    pub(crate) fn must_ask(&self, window: &str) -> bool {
        let windows = self.windows();
        windows.dirty.contains(window) && !windows.discard.contains(window)
    }

    /// Whether quitting must ask first.
    pub(crate) fn must_ask_any(&self) -> bool {
        let windows = self.windows();
        !windows.dirty.is_subset(&windows.discard)
    }

    pub(crate) fn approve(&self, window: &str) {
        self.windows().discard.insert(window.to_owned());
    }

    pub(crate) fn approve_all(&self) {
        let mut windows = self.windows();
        windows.discard = windows.dirty.clone();
    }

    /// The close or quit did not happen.
    pub(crate) fn revoke(&self) {
        self.windows().discard.clear();
    }

    /// Whether installing an update and restarting must ask first.
    pub(crate) fn must_ask_for_update(&self) -> bool {
        let windows = self.windows();
        windows
            .dirty
            .iter()
            .any(|label| !windows.discard.contains(label) && !windows.update.contains(label))
    }

    /// Kept apart from [`Self::approve_all`]: a download takes long, and a quit meanwhile must
    /// still ask.
    pub(crate) fn approve_update(&self) {
        let mut windows = self.windows();
        windows.update = windows.dirty.clone();
    }

    /// The restart is about to happen: what was agreed for the update now holds for the exit.
    pub(crate) fn approve_restart(&self) {
        let mut windows = self.windows();
        let Windows {
            discard, update, ..
        } = &mut *windows;
        discard.extend(update.drain());
    }

    /// The update was not installed or the app not restarted.
    pub(crate) fn withdraw_update(&self) {
        self.windows().update.clear();
    }
}

/// Records whether the calling window holds unsaved editor text.
#[tauri::command]
pub(crate) fn set_unsaved_changes<R: Runtime>(
    window: Window<R>,
    unsaved: State<'_, UnsavedChanges>,
    dirty: bool,
) {
    unsaved.set(window.label(), dirty);
}

/// Asks whether unsaved text may be thrown away. `answered` is dropped uncalled when the question
/// is already on screen.
pub(crate) fn ask_discard<R: Runtime>(
    app: &AppHandle<R>,
    answered: impl FnOnce(bool) + Send + 'static,
) {
    use tauri_plugin_dialog::{
        DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
    };
    if app
        .state::<UnsavedChanges>()
        .asking
        .swap(true, Ordering::SeqCst)
    {
        return;
    }
    let text = exit_dialog::text_for(app.state::<AppState>().service.get_settings().language);
    let discard_label = text.discard_changes;
    let handle = app.clone();
    app.dialog()
        .message(text.unsaved_message)
        .title(text.unsaved_title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            discard_label.into(),
            text.keep_working.into(),
        ))
        .show_with_result(move |answer| {
            handle
                .state::<UnsavedChanges>()
                .asking
                .store(false, Ordering::SeqCst);
            answered(
                matches!(answer, MessageDialogResult::Custom(ref label) if label == discard_label),
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_held_until_it_reports_clean() {
        let unsaved = UnsavedChanges::default();
        assert!(!unsaved.must_ask_any());
        unsaved.set("main", true);
        unsaved.set("workspace-1", false);
        assert!(unsaved.must_ask_any() && unsaved.must_ask("main"));
        assert!(!unsaved.must_ask("workspace-1"));
        unsaved.set("main", false);
        assert!(!unsaved.must_ask_any());
    }

    #[test]
    fn a_quit_that_does_not_happen_asks_again() {
        let unsaved = UnsavedChanges::default();
        unsaved.set("main", true);
        unsaved.approve_all();
        assert!(!unsaved.must_ask_any() && !unsaved.must_ask("main"));
        unsaved.revoke();
        assert!(unsaved.must_ask_any() && unsaved.must_ask("main"));
    }

    #[test]
    fn closing_one_window_approves_only_its_text() {
        let unsaved = UnsavedChanges::default();
        unsaved.set("main", true);
        unsaved.set("workspace-1", true);
        unsaved.approve("main");
        assert!(!unsaved.must_ask("main"));
        assert!(unsaved.must_ask("workspace-1") && unsaved.must_ask_any());
    }

    #[test]
    fn consent_for_an_update_holds_only_for_its_restart() {
        let unsaved = UnsavedChanges::default();
        unsaved.set("main", true);
        assert!(unsaved.must_ask_for_update());
        unsaved.approve_update();
        assert!(!unsaved.must_ask_for_update());
        assert!(
            unsaved.must_ask_any(),
            "a quit during the download still asks"
        );
        unsaved.set("workspace-1", true);
        assert!(unsaved.must_ask_for_update(), "new text is asked about");
        unsaved.set("workspace-1", false);
        unsaved.withdraw_update();
        assert!(unsaved.must_ask_for_update());
        unsaved.approve_update();
        unsaved.approve_restart();
        assert!(!unsaved.must_ask_any());
    }
}
