//! The system's own file copy, `CopyFileExW`, with progress, pause and cancel (tasks 0492, 0495).
//!
//! It lets Windows move the data without passing it through this process (server-side copy on
//! SMB shares, offload on storage that has it). Neither std nor a maintained safe crate exposes
//! its progress callback, hence this module's `unsafe`.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use fm_vfs::CopyControl;
use tokio_util::sync::CancellationToken;
use windows_sys::Win32::Foundation::{ERROR_REQUEST_ABORTED, HANDLE};
use windows_sys::Win32::Storage::FileSystem::{
    COPY_FILE_ALLOW_DECRYPTED_DESTINATION, COPY_FILE_FAIL_IF_EXISTS, CopyFileExW, PROGRESS_CANCEL,
    PROGRESS_CONTINUE,
};

/// What the progress callback works with for the length of one call.
struct State<'a> {
    control: &'a CopyControl,
    cancellation: &'a CancellationToken,
    length: u64,
    reported: u64,
}

impl State<'_> {
    /// Reports up to `transferred` bytes of the file. Alternate data streams count towards the
    /// system's total but not towards the file's length, so the report stops there.
    fn report(&mut self, transferred: u64) {
        let transferred = transferred.min(self.length);
        self.control
            .add_written(transferred.saturating_sub(self.reported));
        self.reported = self.reported.max(transferred);
    }
}

/// Called by `CopyFileExW` on the copying thread, at the start and after every chunk. Nothing in
/// it panics: unwinding out of it would abort.
unsafe extern "system" fn progress(
    _total_file_size: i64,
    total_bytes_transferred: i64,
    _stream_size: i64,
    _stream_bytes_transferred: i64,
    _stream_number: u32,
    _reason: u32,
    _source: HANDLE,
    _destination: HANDLE,
    data: *const c_void,
) -> u32 {
    // SAFETY: `data` is the `State` that `copy_file` passed to this very call of `CopyFileExW`.
    // It outlives the call, nothing else touches it meanwhile, and the callback runs on the
    // calling thread, one call at a time.
    let state = unsafe { &mut *data.cast_mut().cast::<State<'_>>() };
    state.report(u64::try_from(total_bytes_transferred).unwrap_or(0));
    state.control.wait_while_paused(state.cancellation);
    if state.cancellation.is_cancelled() {
        PROGRESS_CANCEL
    } else {
        PROGRESS_CONTINUE
    }
}

/// Copies `source`, `length` bytes long, to `destination`, which must not exist. A cancel returns
/// [`io::ErrorKind::Interrupted`] and Windows removes the partial.
pub(crate) fn copy_file(
    source: &Path,
    destination: &Path,
    length: u64,
    control: &CopyControl,
    cancellation: &CancellationToken,
) -> io::Result<()> {
    control.wait_while_paused(cancellation);
    if cancellation.is_cancelled() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let source = wide(source)?;
    let destination = wide(destination)?;
    let mut state = State {
        control,
        cancellation,
        length,
        reported: 0,
    };
    let data = (&raw mut state).cast_const().cast::<c_void>();
    // SAFETY: both paths are NUL-terminated and live across the call; `progress` matches
    // `LPPROGRESS_ROUTINE` and `data` points at `state`, which lives across the call and is not
    // used here until it returns; the cancel flag pointer may be null.
    let copied = unsafe {
        CopyFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            Some(progress),
            data,
            std::ptr::null_mut(),
            COPY_FILE_FAIL_IF_EXISTS | COPY_FILE_ALLOW_DECRYPTED_DESTINATION,
        )
    };
    if copied == 0 {
        let error = io::Error::last_os_error();
        return Err(
            if error.raw_os_error() == i32::try_from(ERROR_REQUEST_ABORTED).ok() {
                io::ErrorKind::Interrupted.into()
            } else {
                error
            },
        );
    }
    state.report(length);
    Ok(())
}

/// The NUL-terminated UTF-16 form of `path`, in the `\\?\` form when it is too long for the
/// classic limit.
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let mut units: Vec<u16> = long_form(path)?.as_os_str().encode_wide().collect();
    if units.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    units.push(0);
    Ok(units)
}

fn long_form(path: &Path) -> io::Result<PathBuf> {
    // `MAX_PATH` less the room a directory needs for an 8.3 name.
    const CLASSIC_LIMIT: usize = 248;
    let absolute = std::path::absolute(path)?;
    let text = absolute.as_os_str();
    if text.len() < CLASSIC_LIMIT || text.to_string_lossy().starts_with(r"\\?\") {
        return Ok(absolute);
    }
    let units: Vec<u16> = text.encode_wide().collect();
    let separator = u16::from(b'\\');
    let (prefix, rest) = if units.starts_with(&[separator, separator]) {
        (r"\\?\UNC\", &units[2..])
    } else {
        (r"\\?\", &units[..])
    };
    let mut long: Vec<u16> = prefix.encode_utf16().collect();
    long.extend_from_slice(rest);
    Ok(<std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&long).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(dir: &Path, bytes: usize) -> PathBuf {
        let path = dir.join("source.bin");
        std::fs::write(&path, vec![5_u8; bytes]).expect("source");
        path
    }

    #[test]
    fn copies_and_reports_the_files_length_once() {
        let dir = tempfile::tempdir().expect("dir");
        let source = source(dir.path(), 3 * 1024 * 1024 + 1);
        let destination = dir.path().join("copy.bin");
        let control = CopyControl::default();

        copy_file(
            &source,
            &destination,
            3 * 1024 * 1024 + 1,
            &control,
            &CancellationToken::new(),
        )
        .expect("copied");

        assert!(std::fs::read(&source).expect("s") == std::fs::read(&destination).expect("d"));
        assert_eq!(control.take_new_bytes(), 3 * 1024 * 1024 + 1);
    }

    #[test]
    fn an_existing_destination_is_left_alone() {
        let dir = tempfile::tempdir().expect("dir");
        let source = source(dir.path(), 10);
        let destination = dir.path().join("there.bin");
        std::fs::write(&destination, b"mine").expect("existing");

        let error = copy_file(
            &source,
            &destination,
            10,
            &CopyControl::default(),
            &CancellationToken::new(),
        )
        .expect_err("refused");

        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&destination).expect("kept"), b"mine");
    }

    #[test]
    fn a_cancel_from_the_callback_leaves_no_destination() {
        let dir = tempfile::tempdir().expect("dir");
        let source = source(dir.path(), 64 * 1024 * 1024);
        let destination = dir.path().join("copy.bin");
        let control = std::sync::Arc::new(CopyControl::default());
        // Paused: the first callback holds the copy until it is cancelled.
        control.set_paused(true);
        let cancellation = CancellationToken::new();
        let canceller = {
            let cancellation = cancellation.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(100));
                cancellation.cancel();
            })
        };

        let error = copy_file(
            &source,
            &destination,
            64 * 1024 * 1024,
            &control,
            &cancellation,
        )
        .expect_err("cancelled");
        canceller.join().expect("thread");

        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(!destination.exists());
    }

    #[test]
    fn a_long_path_is_copied() {
        let dir = tempfile::tempdir().expect("dir");
        let source = source(dir.path(), 10);
        let deep = dir.path().join("d".repeat(120)).join("e".repeat(120));
        std::fs::create_dir_all(&deep).expect("deep folder");
        let destination = deep.join("copy.bin");

        copy_file(
            &source,
            &destination,
            10,
            &CopyControl::default(),
            &CancellationToken::new(),
        )
        .expect("copied");

        assert!(destination.exists());
    }
}
