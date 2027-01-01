//! Vault secrets on the system clipboard (task 0555). The timer and the clearing on exit live
//! here because a webview can be suspended or gone before its own timer fires.

use std::sync::Mutex;
use std::time::Duration;

use clipboard_rs::{Clipboard as _, ClipboardContent, ClipboardContext};
use zeroize::Zeroizing;

const TIMEOUT: Duration = Duration::from_secs(30);

/// The secret last copied and not yet cleared, with the number of that copy.
static PENDING: Mutex<Option<(u64, Zeroizing<String>)>> = Mutex::new(None);

/// A marker that asks clipboard histories not to keep the entry.
#[cfg(target_os = "macos")]
const CONCEALED: Option<&str> = Some("org.nspasteboard.ConcealedType");
#[cfg(windows)]
const CONCEALED: Option<&str> = Some("ExcludeClipboardContentFromMonitorProcessing");
#[cfg(not(any(target_os = "macos", windows)))]
const CONCEALED: Option<&str> = Some("x-kde-passwordManagerHint");

fn pending() -> std::sync::MutexGuard<'static, Option<(u64, Zeroizing<String>)>> {
    PENDING.lock().unwrap_or_else(|error| error.into_inner())
}

pub(crate) fn copy<R: tauri::Runtime>(app: &tauri::AppHandle<R>, text: String) -> Result<(), ()> {
    let clipboard = ClipboardContext::new().map_err(drop)?;
    let mut contents = vec![ClipboardContent::Text(text.clone())];
    contents.extend(CONCEALED.map(|format| ClipboardContent::Other(format.to_owned(), vec![0])));
    clipboard.set(contents).map_err(drop)?;
    let number = {
        let mut pending = pending();
        let number = pending.as_ref().map_or(0, |(number, _)| number + 1);
        *pending = Some((number, Zeroizing::new(text)));
        number
    };
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(TIMEOUT);
        // The clipboard belongs to the main thread on macOS.
        let _ = app.run_on_main_thread(move || clear_copy(Some(number)));
    });
    Ok(())
}

pub(crate) fn clear(expected: &str) -> Result<(), ()> {
    let clipboard = ClipboardContext::new().map_err(drop)?;
    if clipboard
        .get_text()
        .is_ok_and(|current| current == expected)
    {
        clipboard.clear().map_err(drop)?;
    }
    Ok(())
}

fn clear_copy(only: Option<u64>) {
    let mut pending = pending();
    if pending
        .as_ref()
        .is_some_and(|(number, _)| only.is_none_or(|only| only == *number))
        && let Some((_, secret)) = pending.take()
    {
        let _ = clear(&secret);
    }
}

/// Takes a still pending secret off the clipboard, as the app quits.
pub(crate) fn clear_on_exit() {
    clear_copy(None);
}
