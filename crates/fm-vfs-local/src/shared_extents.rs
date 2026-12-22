//! How many of a Linux file's bytes are shared with other files (reflinks and snapshots on Btrfs
//! and XFS), read with the `FIEMAP` ioctl (task 0516).
//!
//! macOS reports the same thing per file through [`crate::bulk_listing`].

use std::fs::OpenOptions;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const FS_IOC_FIEMAP: u64 = 0xC020_660B;
const FIEMAP_EXTENT_LAST: u32 = 0x0000_0001;
const FIEMAP_EXTENT_SHARED: u32 = 0x0000_2000;
const O_NOFOLLOW: i32 = 0o400_000;
const O_NONBLOCK: i32 = 0o4000;
/// Extents asked for per call.
const EXTENTS_PER_CALL: usize = 128;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct Extent {
    logical: u64,
    physical: u64,
    length: u64,
    reserved64: [u64; 2],
    flags: u32,
    reserved: [u32; 3],
}

#[repr(C)]
struct Fiemap {
    start: u64,
    length: u64,
    flags: u32,
    mapped_extents: u32,
    extent_count: u32,
    reserved: u32,
    extents: [Extent; EXTENTS_PER_CALL],
}

#[allow(unsafe_code)]
unsafe extern "C" {
    fn ioctl(fd: i32, request: u64, ...) -> i32;
}

/// Whether the filesystem holding `path` can share extents between files, so that
/// [`shared_bytes`] is worth calling below it.
#[must_use]
pub fn reports_shared_extents(path: &Path) -> bool {
    let Ok(canonical) = std::fs::canonicalize(path) else {
        return false;
    };
    let Ok(mountinfo) = std::fs::read_to_string("/proc/self/mountinfo") else {
        return false;
    };
    matches!(
        filesystem_type(&mountinfo, &canonical),
        Some("btrfs" | "xfs")
    )
}

/// The type of the deepest mount containing `path`, from `/proc/self/mountinfo` text.
fn filesystem_type<'a>(mountinfo: &'a str, path: &Path) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    for line in mountinfo.lines() {
        let Some((mount, rest)) = line.split_once(" - ") else {
            continue;
        };
        let Some(mount_point) = mount.split(' ').nth(4) else {
            continue;
        };
        let mount_point = mount_point.replace("\\040", " ");
        if !path.starts_with(&mount_point) {
            continue;
        }
        // A later mount on the same point hides the earlier one.
        if best.is_none_or(|(length, _)| mount_point.len() >= length) {
            best = rest.split(' ').next().map(|kind| (mount_point.len(), kind));
        }
    }
    best.map(|(_, kind)| kind)
}

/// The bytes of the regular file at `path` that other files also reference.
///
/// # Errors
///
/// Fails when the file cannot be opened or the filesystem does not implement `FIEMAP`.
pub fn shared_bytes(path: &Path) -> io::Result<u64> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK)
        .open(path)?;
    let mut shared = 0_u64;
    let mut start = 0_u64;
    loop {
        let mut request = Fiemap {
            start,
            length: u64::MAX - start,
            flags: 0,
            mapped_extents: 0,
            extent_count: EXTENTS_PER_CALL as u32,
            reserved: 0,
            extents: [Extent::default(); EXTENTS_PER_CALL],
        };
        #[allow(unsafe_code)]
        // SAFETY: `file` is open for the duration of the call and `request` is a live, writable
        // `struct fiemap` with room for the `extent_count` extents it declares.
        let result = unsafe { ioctl(file.as_raw_fd(), FS_IOC_FIEMAP, &raw mut request) };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        let mapped = (request.mapped_extents as usize).min(EXTENTS_PER_CALL);
        let extents = &request.extents[..mapped];
        shared = shared.saturating_add(shared_length(extents));
        match extents.last() {
            Some(last) if last.flags & FIEMAP_EXTENT_LAST == 0 => {
                start = last.logical.saturating_add(last.length);
            }
            _ => return Ok(shared),
        }
    }
}

fn shared_length(extents: &[Extent]) -> u64 {
    extents
        .iter()
        .filter(|extent| extent.flags & FIEMAP_EXTENT_SHARED != 0)
        .fold(0, |total, extent| total.saturating_add(extent.length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_extents_flagged_shared_are_counted() {
        let extent = |length, flags| Extent {
            length,
            flags,
            ..Extent::default()
        };
        assert_eq!(
            shared_length(&[
                extent(4096, 0),
                extent(8192, FIEMAP_EXTENT_SHARED),
                extent(100, FIEMAP_EXTENT_SHARED | FIEMAP_EXTENT_LAST),
            ]),
            8292
        );
    }

    #[test]
    fn the_deepest_mount_decides_the_filesystem_type() {
        let mountinfo = "22 1 8:1 / / rw - ext4 /dev/sda1 rw\n\
                         30 22 8:2 / /data rw shared:1 - btrfs /dev/sdb rw\n\
                         31 30 0:40 / /data/my\\040share rw - nfs server:/x rw";
        let kind = |path: &str| filesystem_type(mountinfo, Path::new(path));
        assert_eq!(kind("/home/a"), Some("ext4"));
        assert_eq!(kind("/data/photos"), Some("btrfs"));
        assert_eq!(kind("/data/my share/file"), Some("nfs"));
    }

    #[test]
    fn an_unshared_file_reports_no_shared_bytes_or_no_support() {
        let file = tempfile::NamedTempFile::new().expect("temp file");
        std::fs::write(file.path(), [7_u8; 8192]).expect("write");
        // tmpfs and some filesystems have no FIEMAP at all.
        assert!(matches!(shared_bytes(file.path()), Ok(0) | Err(_)));
    }
}
