//! Records a fatal Windows exception (stack overflow, access violation, ...) in
//! `procyon-panic.log`.
//!
//! The release build has no console, and a native fault is not a Rust panic: the process just
//! disappears, with nothing in the tracing log. The filter below runs just before Windows ends the
//! process, so the exception code and faulting address survive for the next start. It does not
//! handle the exception; Windows error reporting still sees it.

// The workspace denies `unsafe_code`; installing a Win32 exception filter needs two unsafe items.
#![allow(unsafe_code)]

use std::io::Write as _;

use windows_sys::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, SetUnhandledExceptionFilter,
};

/// `EXCEPTION_CONTINUE_SEARCH`: leave the exception to the system.
const CONTINUE_SEARCH: i32 = 0;

/// Installs the filter. Call once, early.
pub(crate) fn install() {
    // SAFETY: `filter` has the signature Windows expects and lives for the whole process.
    unsafe {
        SetUnhandledExceptionFilter(Some(filter));
    }
}

unsafe extern "system" fn filter(info: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: Windows passes a valid pointer (or null) for the faulting thread's exception.
    let record = unsafe { info.as_ref().and_then(|info| info.ExceptionRecord.as_ref()) };
    if let (Some(record), Some(directory)) = (record, fm_application::data_dirs::data_dir()) {
        let directory = directory.join("procyon");
        let _ = std::fs::create_dir_all(&directory);
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(directory.join("procyon-panic.log"))
        {
            let thread = std::thread::current();
            let _ = writeln!(
                file,
                "fatal exception {:#010x} at {:p} on thread '{}'",
                record.ExceptionCode as u32,
                record.ExceptionAddress,
                thread.name().unwrap_or("<unnamed>"),
            );
        }
    }
    CONTINUE_SEARCH
}
