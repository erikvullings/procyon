//! Copies one local file with cloning, progress, pause and cancel (task 0492).
//!
//! `tokio::fs::copy` cannot report progress and finishes the whole file before a cancel is seen,
//! and `cp -c` costs a process per file. This copies in chunks on a blocking thread instead:
//! first a copy-on-write clone where the filesystem has one (APFS `clonefile`, Btrfs/XFS
//! `FICLONE`), which is instant and needs no loop; otherwise `copy_file_range` in 8 MiB chunks
//! on Linux, `CopyFileExW` on Windows, or a read/write loop with a 4 MiB buffer elsewhere. After every chunk the bytes are
//! reported, a pause waits and a cancel stops, deleting the partial destination.
//!
//! When the control asks for a digest (a verified copy, task 0495), the bytes are hashed as they
//! pass, so the kernel's copy calls, which keep the data to themselves, are not used.

use std::fs::{File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::Path;

use fm_vfs::{CopyControl, CopyDigest};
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
    /// Data copied by the system (`CopyFileExW`).
    #[cfg(windows)]
    System,
}

/// Copies `source` to the new file `destination`. `allow_clone` (off in tests that need the
/// chunked path) permits a clone or, on Windows, the system's own copy. A cancel returns [`io::ErrorKind::Interrupted`] and leaves no destination file.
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
        control.note_clone();
        return Ok(CopyMethod::Clone);
    }
    // A digest needs the bytes to pass through here.
    #[cfg(windows)]
    if allow_clone && !control.wants_digest() {
        crate::windows_copy::copy_file(source, destination, length, control, cancellation)?;
        make_writable(destination)?;
        // `CopyFileExW` always brings every stream, whatever the operation keeps.
        if control.drops_alternate_streams()
            && let Err(error) = crate::carry::strip_extra_streams(destination)
        {
            let _ = std::fs::remove_file(destination);
            return Err(error);
        }
        return Ok(CopyMethod::System);
    }
    let mut output = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(destination)?;
    if allow_clone && try_clone_into(&input, &output) {
        make_writable(destination)?;
        control.add_written(length);
        control.note_clone();
        return Ok(CopyMethod::Clone);
    }
    let mut digest = control.wants_digest().then(Digest::default);
    let result = match copy_sparse(
        &mut input,
        &mut output,
        length,
        control,
        cancellation,
        &mut digest,
    ) {
        Ok(true) => Ok(()),
        Ok(false) => copy_chunks(&mut input, &mut output, control, cancellation, &mut digest),
        Err(error) => Err(error),
    };
    drop(output);
    if let (Ok(()), Some(digest)) = (&result, digest) {
        control.set_digest(digest.finish());
    }
    if result.is_err() {
        // A cancelled or failed copy never leaves a partial file behind.
        let _ = std::fs::remove_file(destination);
    }
    result.map(|()| CopyMethod::Chunked)
}

/// The running hash of the bytes read from the source.
#[derive(Default)]
struct Digest {
    hasher: blake3::Hasher,
    bytes: u64,
}

impl Digest {
    fn update(&mut self, data: &[u8]) {
        self.hasher.update(data);
        self.bytes += data.len() as u64;
    }

    /// A hole reads as zeros.
    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    fn hole(&mut self, mut length: u64) {
        static ZEROS: [u8; 64 * 1024] = [0; 64 * 1024];
        while length > 0 {
            let take = length.min(ZEROS.len() as u64);
            self.update(&ZEROS[..take as usize]);
            length -= take;
        }
    }

    fn finish(self) -> CopyDigest {
        CopyDigest {
            blake3: *self.hasher.finalize().as_bytes(),
            bytes: self.bytes,
        }
    }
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

/// Copies a sparse file extent by extent, so holes stay holes (`SEEK_DATA`/`SEEK_HOLE`). Returns
/// `Ok(false)` without touching the destination when the file is not sparse or the filesystem
/// cannot report extents; the caller then copies every byte.
#[cfg(any(target_os = "linux", target_vendor = "apple"))]
fn copy_sparse(
    input: &mut File,
    output: &mut File,
    length: u64,
    control: &CopyControl,
    cancellation: &CancellationToken,
    digest: &mut Option<Digest>,
) -> io::Result<bool> {
    use rustix::fs::{SeekFrom as Seek, seek};
    use rustix::io::Errno;
    use std::io::{Seek as _, SeekFrom};
    use std::os::unix::fs::MetadataExt as _;

    // Fewer blocks allocated than the length says: there are holes.
    if length == 0 || input.metadata()?.blocks().saturating_mul(512) >= length {
        return Ok(false);
    }
    if seek(&*input, Seek::Data(0)).is_err_and(|error| error != Errno::NXIO) {
        input.rewind()?;
        return Ok(false);
    }
    let mut buffer = vec![0_u8; BUFFER];
    let mut position = 0_u64;
    while position < length {
        check(control, cancellation)?;
        let data = match seek(&*input, Seek::Data(position)) {
            Ok(data) => data,
            // Nothing but a hole is left.
            Err(Errno::NXIO) => break,
            Err(error) => return Err(error.into()),
        };
        let end = seek(&*input, Seek::Hole(data))
            .map_err(io::Error::from)?
            .min(length);
        control.add_written(data - position);
        if let Some(digest) = digest {
            digest.hole(data - position);
        }
        input.seek(SeekFrom::Start(data))?;
        output.seek(SeekFrom::Start(data))?;
        let mut remaining = end - data;
        while remaining > 0 {
            check(control, cancellation)?;
            let want = remaining.min(BUFFER as u64) as usize;
            let read = input.read(&mut buffer[..want])?;
            if read == 0 {
                break;
            }
            output.write_all(&buffer[..read])?;
            if let Some(digest) = digest {
                digest.update(&buffer[..read]);
            }
            control.add_written(read as u64);
            remaining -= read as u64;
        }
        position = end;
    }
    control.add_written(length.saturating_sub(position.min(length)));
    if let Some(digest) = digest {
        digest.hole(length.saturating_sub(position.min(length)));
    }
    // The trailing hole: the length has to be right even with nothing written there.
    output.set_len(length)?;
    Ok(true)
}

#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn copy_sparse(
    _input: &mut File,
    _output: &mut File,
    _length: u64,
    _control: &CopyControl,
    _cancellation: &CancellationToken,
    _digest: &mut Option<Digest>,
) -> io::Result<bool> {
    Ok(false)
}

fn copy_chunks(
    input: &mut File,
    output: &mut File,
    control: &CopyControl,
    cancellation: &CancellationToken,
    digest: &mut Option<Digest>,
) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    let mut kernel_copy = digest.is_none();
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
        if let Some(digest) = digest {
            digest.update(&buffer[..read]);
        }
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

    #[cfg(windows)]
    #[test]
    fn a_system_copy_keeps_only_the_wanted_streams() {
        let dir = tempfile::tempdir().expect("dir");
        let source = fixture(dir.path(), 10);
        let stream = |path: &Path, name: &str| {
            let mut full = path.as_os_str().to_owned();
            full.push(":");
            full.push(name);
            std::path::PathBuf::from(full)
        };
        std::fs::write(stream(&source, "Zone.Identifier"), b"[ZoneTransfer]").expect("zone");
        std::fs::write(stream(&source, "extra"), b"x").expect("extra");

        for drop in [false, true] {
            let destination = dir.path().join(format!("copy-{drop}.bin"));
            let control = CopyControl::default();
            if drop {
                control.drop_alternate_streams();
            }
            copy_file(
                &source,
                &destination,
                &control,
                &CancellationToken::new(),
                true,
            )
            .expect("copied");

            assert!(std::fs::metadata(stream(&destination, "Zone.Identifier")).is_ok());
            assert_eq!(
                std::fs::metadata(stream(&destination, "extra")).is_ok(),
                !drop
            );
        }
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

    #[cfg(any(target_os = "linux", target_vendor = "apple"))]
    #[test]
    fn a_sparse_file_stays_sparse() {
        use std::io::{Seek as _, SeekFrom, Write as _};
        use std::os::unix::fs::MetadataExt as _;
        let dir = tempfile::tempdir().expect("dir");
        let source = dir.path().join("sparse.bin");
        let length = 64 * 1024 * 1024_u64;
        {
            let mut file = File::create(&source).expect("source");
            file.write_all(b"head").expect("head");
            file.seek(SeekFrom::Start(40 * 1024 * 1024)).expect("seek");
            file.write_all(b"middle").expect("middle");
            file.set_len(length).expect("length");
        }
        let source_blocks = std::fs::metadata(&source).expect("meta").blocks() * 512;
        if source_blocks >= length / 2 {
            return; // This filesystem has no holes to keep.
        }
        let destination = dir.path().join("copy.bin");
        let control = CopyControl::default();

        copy_file(
            &source,
            &destination,
            &control,
            &CancellationToken::new(),
            false,
        )
        .expect("copied");

        assert_eq!(std::fs::metadata(&destination).expect("meta").len(), length);
        assert!(std::fs::read(&source).expect("s") == std::fs::read(&destination).expect("d"));
        assert!(
            std::fs::metadata(&destination).expect("meta").blocks() * 512 < length / 2,
            "the copy kept its holes"
        );
        assert_eq!(control.take_new_bytes(), length);
    }

    /// Task 0495: a verified copy hashes what it reads, holes included.
    #[test]
    fn a_requested_digest_covers_the_source() {
        use std::io::{Seek as _, SeekFrom};
        let dir = tempfile::tempdir().expect("dir");
        let dense = fixture(dir.path(), 9 * 1024 * 1024 + 7);
        let holes = dir.path().join("holes.bin");
        {
            let mut file = File::create(&holes).expect("source");
            file.seek(SeekFrom::Start(8 * 1024 * 1024)).expect("seek");
            file.write_all(b"middle").expect("middle");
            file.set_len(16 * 1024 * 1024).expect("length");
        }
        for source in [dense, holes] {
            let destination = source.with_extension("copy");
            let control = CopyControl::default();
            control.request_digest();

            copy_file(
                &source,
                &destination,
                &control,
                &CancellationToken::new(),
                false,
            )
            .expect("copied");

            let bytes = std::fs::read(&source).expect("source");
            assert_eq!(
                control.digest(),
                Some(CopyDigest {
                    blake3: *blake3::hash(&bytes).as_bytes(),
                    bytes: bytes.len() as u64,
                })
            );
            assert!(bytes == std::fs::read(&destination).expect("copy"));
        }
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

    /// Task 0495: verification needs the bytes hashed, so Windows' own copy is not used.
    #[cfg(windows)]
    #[test]
    fn the_system_copy_is_used_unless_a_digest_is_wanted() {
        let dir = tempfile::tempdir().expect("dir");
        let source = fixture(dir.path(), 1024 * 1024);
        for wants_digest in [false, true] {
            let destination = dir.path().join(format!("copy-{wants_digest}.bin"));
            let control = CopyControl::default();
            if wants_digest {
                control.request_digest();
            }

            let method = copy_file(
                &source,
                &destination,
                &control,
                &CancellationToken::new(),
                true,
            )
            .expect("copied");

            assert_eq!(method == CopyMethod::System, !wants_digest, "{method:?}");
            assert_eq!(control.digest().is_some(), wants_digest);
            assert_eq!(control.take_new_bytes(), 1024 * 1024);
        }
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
