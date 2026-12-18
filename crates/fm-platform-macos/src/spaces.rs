//! Mission Control Spaces ("desktops") queries.
//!
//! macOS exposes no public API to read or choose which Space a window lives on, but AppKit does
//! answer one question publicly: whether a given window is on the Space the user is looking at
//! right now (`NSWindow.isOnActiveSpace`). That is all the warm-start logic needs - "does this app
//! already have a window on the current desktop?".

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2_app_kit::NSWindow;

/// `true` when the `NSWindow` behind `ns_window` is on the currently active Space.
///
/// `ns_window` is the pointer a Tauri window hands out from `ns_window()`; it must point at a live
/// `NSWindow`, which holds for as long as the owning window is open. Must be called on the main
/// thread by the caller's contract with AppKit (reading the property is main-thread bound).
#[must_use]
pub fn window_is_on_active_space(ns_window: NonNull<c_void>) -> bool {
    // SAFETY: the pointer comes from a live Tauri window, whose `ns_window()` is an `NSWindow`
    // that the window keeps alive for the duration of this call.
    let window: &NSWindow = unsafe { ns_window.cast::<NSWindow>().as_ref() };
    window.isOnActiveSpace()
}
