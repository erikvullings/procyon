//! The Windows share sheet (Nearby Share, Mail and so on) for files (task 0539).

use std::cell::RefCell;
use std::path::PathBuf;

use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile, StorageFolder};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::IDataTransferManagerInterop;
use windows::core::{HSTRING, Ref};
use windows_collections::IIterable;

thread_local! {
    /// The handler of the last share, so that the next one replaces it.
    static REQUEST: RefCell<Option<(DataTransferManager, i64)>> = const { RefCell::new(None) };
}

/// Shows the share sheet for `paths`, over the window with handle `window`. Call on the thread
/// that owns the window.
pub fn show_share_sheet(window: isize, paths: Vec<PathBuf>) -> Result<(), String> {
    present(HWND(window as *mut _), paths).map_err(|error| error.message())
}

fn present(window: HWND, paths: Vec<PathBuf>) -> windows::core::Result<()> {
    let interop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
    // SAFETY: the window handle is the caller's live window.
    let manager: DataTransferManager = unsafe { interop.GetForWindow(window)? };
    REQUEST.with(|slot| match slot.borrow_mut().take() {
        Some((previous, token)) => previous.RemoveDataRequested(token),
        None => Ok(()),
    })?;
    let token = manager.DataRequested(&TypedEventHandler::new(
        move |_, arguments: Ref<DataRequestedEventArgs>| {
            let data = arguments.ok()?.Request()?.Data()?;
            let title = paths
                .first()
                .and_then(|path| path.file_name())
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            data.Properties()?.SetTitle(&HSTRING::from(title))?;
            let items = paths
                .iter()
                .map(|path| item(path).map(Some))
                .collect::<windows::core::Result<Vec<_>>>()?;
            data.SetStorageItemsReadOnly(&IIterable::<IStorageItem>::from(items))
        },
    ))?;
    REQUEST.with(|slot| *slot.borrow_mut() = Some((manager, token)));
    // SAFETY: as above.
    unsafe { interop.ShowShareUIForWindow(window) }
}

fn item(path: &std::path::Path) -> windows::core::Result<IStorageItem> {
    use windows::core::Interface;
    let name = HSTRING::from(path.as_os_str());
    if path.is_dir() {
        StorageFolder::GetFolderFromPathAsync(&name)?.get()?.cast()
    } else {
        StorageFile::GetFileFromPathAsync(&name)?.get()?.cast()
    }
}
