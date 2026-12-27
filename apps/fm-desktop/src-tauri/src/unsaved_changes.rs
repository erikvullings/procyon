//! Windows holding unsaved editor text (tasks 0512 and 0513). A desktop window closes without the
//! page's `beforeunload`, so the frontend reports it here and closing or quitting asks first.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use tauri::{AppHandle, Manager, Runtime, State, Window};

use crate::{AppState, exit_dialog};

#[derive(Default)]
pub(crate) struct UnsavedChanges {
    windows: Mutex<HashSet<String>>,
    /// The confirmation is on screen.
    asking: AtomicBool,
}

impl UnsavedChanges {
    pub(crate) fn set(&self, window: &str, dirty: bool) {
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        if dirty {
            windows.insert(window.to_owned());
        } else {
            windows.remove(window);
        }
    }

    pub(crate) fn contains(&self, window: &str) -> bool {
        self.windows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(window)
    }

    pub(crate) fn any(&self) -> bool {
        !self
            .windows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty()
    }

    pub(crate) fn clear(&self) {
        self.windows
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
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

/// Asks whether unsaved text may be thrown away, and runs `discard` if so.
pub(crate) fn confirm_discard<R: Runtime>(
    app: &AppHandle<R>,
    discard: impl FnOnce() + Send + 'static,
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
            if matches!(answer, MessageDialogResult::Custom(ref label) if label == discard_label) {
                discard();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_held_until_it_reports_clean() {
        let unsaved = UnsavedChanges::default();
        assert!(!unsaved.any());
        unsaved.set("main", true);
        unsaved.set("workspace-1", false);
        assert!(unsaved.any() && unsaved.contains("main"));
        assert!(!unsaved.contains("workspace-1"));
        unsaved.set("main", false);
        assert!(!unsaved.any());
        unsaved.set("main", true);
        unsaved.clear();
        assert!(!unsaved.any());
    }
}
