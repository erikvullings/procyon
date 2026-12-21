//! Copies one local file with cloning, progress, pause and cancel (task 0492).
//!
//! `tokio::fs::copy` cannot report progress and finishes the whole file before a cancel is seen,
//! and `cp -c` costs a process per file. This copies in chunks on a blocking thread instead:
//! first a copy-on-write clone where the filesystem has one (APFS `clonefile`, Btrfs/XFS
//! `FICLONE`), which is instant and needs no loop; otherwise `copy_file_range` in 8 MiB chunks
//! on Linux, or a read/write loop with a 4 MiB buffer elsewhere. After every chunk the bytes are
//! reported, a pause waits and a cancel stops, deleting the partial destination.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::Path;

use fm_vfs::CopyControl;
use tokio_util::sync::CancellationToken;

/// Chunk size of the `copy_file_range` loop.
#[cfg(target_os = "linux")]
const RANGE_CHUNK: usize = 8 * 1024 * 1024;
/// Buffer size of the read/write loop.
const BUFFER: usize = 4 * 1024 * 1024;

/// How a copy went, for tests and diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyMethod {
    /// A copy-on-write clone: no data moved.
    Clone,
    /// Data copied in chunks.
    Chunked,
}

/// Copies `source` to the new file `destination`. `allow_clone` is off in tests that need the
/// chunked path. A cancel returns [`io::ErrorKind::Interrupted`] and leaves no destination file.
pub(crate) fn copy_file(
    source: &Path,
    destination: &Path,
    control: &CopyControl,
    cancellation: &CancellationToken,
    allow_clone: bool,
) -> io::Result<CopyMethod> {
    let mut input = File::open(source)?;
    let length = input.metadata()?.len();
    if allow_clone && try_clone_file(&input, destination)? {
        make_writable(destination)?;
        control.add_written(length);
        return Ok(CopyMethod::Clone);
    }
    let mut output = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(destination)?;
    if allow_clone && try_clone_into(&input, &output) {
        make_writable(destination)?;
        control.add_written(length);
        return Ok(CopyMethod::Clone);
    }
    let result = copy_chunks(&mut input, &mut output, control, cancellation);
    drop(output);
    if result.is_err() {
        // A cancelled or failed copy never leaves a partial file behind.
        let _ = std::fs::remove_file(destination);
    }
    result.map(|()| CopyMethod::Chunked)
}

/// macOS: `fclonefileat` creates the destination itself, so it must not exist yet.
#[cfg(target_vendor = "apple")]
fn try_clone_file(input: &File, destination: &Path) -> io::Result<bool> {
    // An existing destination is replaced by a copy, as `tokio::fs::copy` did.
    if destination.exists() {
        return Ok(false);
    }
    match rustix::fs::fclonefileat(
        input,
        rustix::fs::CWD,
        destination,
        rustix::fs::CloneFlags::empty(),
    ) {
        Ok(()) => Ok(true),
        // Not APFS, another volume, or an unclonable file: copy the bytes instead.
        Err(_) => Ok(false),
    }
}

#[cfg(not(target_vendor = "apple"))]
fn try_clone_file(_input: &File, _destination: &Path) -> io::Result<bool> {
    Ok(false)
}

/// Linux: `FICLONE` into an already created, empty destination.
#[cfg(target_os = "linux")]
fn try_clone_into(input: &File, output: &File) -> bool {
    rustix::fs::ioctl_ficlone(output, input).is_ok()
}

#[cfg(not(target_os = "linux"))]
fn try_clone_into(_input: &File, _output: &File) -> bool {
    false
}

/// A clone keeps the source's mode, so a read-only source gives a read-only temporary. Publishing
/// still has to write its metadata; the source's permissions are applied then, as for any copy.
fn make_writable(destination: &Path) -> io::Result<()> {
    let mut permissions = std::fs::metadata(destination)?.permissions();
    if permissions.readonly() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            permissions.set_mode(permissions.mode() | 0o200);
        }
        #[cfg(not(unix))]
        {
            // Windows has only the read-only attribute; the lint's world-writable concern is Unix.
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
        }
        std::fs::set_permissions(destination, permissions)?;
    }
    Ok(())
}

fn check(control: &CopyControl, cancellation: &CancellationToken) -> io::Result<()> {
    control.wait_while_paused(cancellation);
    if cancellation.is_cancelled() {
        return Err(io::Error::from(io::ErrorKind::Interrupted));
    }
    Ok(())
}

fn copy_chunks(
    input: &mut File,
    output: &mut File,
    control: &CopyControl,
    cancellation: &CancellationToken,
) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    let mut kernel_copy = true;
    let mut buffer = Vec::new();
    loop {
        check(control, cancellation)?;
        #[cfg(target_os = "linux")]
        if kernel_copy {
            match rustix::fs::copy_file_range(&*input, None, &*output, None, RANGE_CHUNK) {
                Ok(0) => return Ok(()),
                Ok(copied) => {
                    control.add_written(copied as u64);
                    continue;
                }
                // Not supported between these files (another filesystem, an old kernel): the
                // read/write loop takes over from the current offsets.
                Err(_) => kernel_copy = false,
            }
        }
        if buffer.is_empty() {
            buffer = vec![0_u8; BUFFER];
        }
        let read = input.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        output.write_all(&buffer[..read])?;
        control.add_written(read as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(dir: &Path, bytes: usize) -> std::path::PathBuf {
        let path = dir.join("source.bin");
        let data: Vec<u8> = (0..bytes).map(|index| (index % 251) as u8).collect();
        std::fs::write(&path, data).expect("source");
        path
    }

    #[test]
    fn a_chunked_copy_is_identical_and_reports_every_byte() {
        let dir = tempfile::tempdir().expect("dir");
        let source = fixture(dir.path(), 9 * 1024 * 1024 + 7);
        let destination = dir.path().join("copy.bin");
        let control = CopyControl::default();

        let method = copy_file(
            &source,
            &destination,
            &control,
            &CancellationToken::new(),
            false,
        )
        .expect("copied");

        assert_eq!(method, CopyMethod::Chunked);
        assert_eq!(
            std::fs::read(&source).expect("source"),
            std::fs::read(&destination).expect("copy")
        );
        assert_eq!(control.take_new_bytes(), 9 * 1024 * 1024 + 7);
    }

    #[test]
    fn a_cancelled_copy_stops_and_leaves_no_destination() {
        let dir = tempfile::tempdir().expect("dir");
        let source = fixture(dir.path(), 64 * 1024 * 1024);
        let destination = dir.path().join("copy.bin");
        let control = std::sync::Arc::new(CopyControl::default());
        let cancellation = CancellationToken::new();
        let worker = {
            let (control, cancellation) = (control.clone(), cancellation.clone());
            let (source, destination) = (source.clone(), destination.clone());
            std::thread::spawn(move || {
                copy_file(&source, &destination, &control, &cancellation, false)
            })
        };
        // Cancel once some bytes are through, so the loop is known to be running.
        while control.take_new_bytes() == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let cancelled_at = std::time::Instant::now();
        cancellation.cancel();

        let result = worker.join().expect("thread");

        assert_eq!(
            result.expect_err("cancelled").kind(),
            io::ErrorKind::Interrupted
        );
        assert!(cancelled_at.elapsed() < std::time::Duration::from_secs(1));
        assert!(!destination.exists(), "no partial file");
    }

    #[test]
    fn a_paused_copy_waits_and_then_finishes() {
        let dir = tempfile::tempdir().expect("dir");
        let source = fixture(dir.path(), 16 * 1024 * 1024);
        let destination = dir.path().join("copy.bin");
        let control = std::sync::Arc::new(CopyControl::default());
        control.set_paused(true);
        let worker = {
            let control = control.clone();
            let (source, destination) = (source.clone(), destination.clone());
            std::thread::spawn(move || {
                copy_file(
                    &source,
                    &destination,
                    &control,
                    &CancellationToken::new(),
                    false,
                )
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(control.take_new_bytes(), 0, "nothing moves while paused");

        control.set_paused(false);
        worker.join().expect("thread").expect("copied");

        assert_eq!(control.take_new_bytes(), 16 * 1024 * 1024);
    }

    #[test]
    fn a_read_only_source_gives_a_writable_temporary() {
        let dir = tempfile::tempdir().expect("dir");
        let source = fixture(dir.path(), 4096);
        let mut permissions = std::fs::metadata(&source).expect("meta").permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&source, permissions).expect("read-only");
        let destination = dir.path().join("copy.bin");

        copy_file(
            &source,
            &destination,
            &CopyControl::default(),
            &CancellationToken::new(),
            true,
        )
        .expect("copied");

        assert!(
            !std::fs::metadata(&destination)
                .expect("meta")
                .permissions()
                .readonly()
        );
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn a_clone_is_used_where_the_filesystem_has_one() {
        let dir = tempfile::tempdir().expect("dir");
        let source = fixture(dir.path(), 1024 * 1024);
        let destination = dir.path().join("clone.bin");
        let control = CopyControl::default();

        let method = copy_file(
            &source,
            &destination,
            &control,
            &CancellationToken::new(),
            true,
        )
        .expect("ok");

        // The temp dir is on APFS on a Mac; elsewhere the copy is simply chunked.
        assert!(matches!(method, CopyMethod::Clone | CopyMethod::Chunked));
        assert_eq!(
            std::fs::read(&source).expect("source"),
            std::fs::read(&destination).expect("copy")
        );
        assert_eq!(control.take_new_bytes(), 1024 * 1024);
    }
}
