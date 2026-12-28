//! The system share sheet (AirDrop, Mail, Messages and so on) for files (task 0539).

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{NSSharingServicePicker, NSWindow};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSRectEdge, NSSize, NSString, NSURL};

thread_local! {
    /// AppKit does not retain the picker while it is shown.
    static PICKER: RefCell<Option<Retained<NSSharingServicePicker>>> = const { RefCell::new(None) };
}

/// Shows the share sheet for `paths` in the middle of the window.
///
/// `window` must point to a live `NSWindow`, as a Tauri window's `ns_window` does.
pub fn show_share_sheet(window: NonNull<c_void>, paths: &[PathBuf]) -> Result<(), String> {
    if MainThreadMarker::new().is_none() {
        return Err("the share sheet can only be shown from the main thread".to_owned());
    }
    // SAFETY: the caller passes a live NSWindow, and this is the main thread.
    let window: &NSWindow = unsafe { window.cast().as_ref() };
    let view = window
        .contentView()
        .ok_or_else(|| "the window has no content".to_owned())?;
    let items: Vec<Retained<AnyObject>> = paths
        .iter()
        .map(|path| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
            Retained::into_super(Retained::into_super(url))
        })
        .collect();
    let items = NSArray::from_retained_slice(&items);
    // SAFETY: every item is an NSURL, which the sharing services accept.
    let picker =
        unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &items) };
    let bounds = view.bounds();
    let middle = NSRect::new(
        NSPoint::new(bounds.size.width / 2.0, bounds.size.height / 2.0),
        NSSize::new(1.0, 1.0),
    );
    picker.showRelativeToRect_ofView_preferredEdge(middle, &view, NSRectEdge::MinY);
    PICKER.with(|slot| *slot.borrow_mut() = Some(picker));
    Ok(())
}
