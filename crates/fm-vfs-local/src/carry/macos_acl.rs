//! macOS access control lists, through `fcopyfile(3)`.
//!
//! `std` has no access to them and the safe crate that does (`exacl`) builds its bindings with
//! `bindgen`; the system's own copy routine and three calls to read a list back need neither.
//! Everything works on open handles, so no link is followed on the way.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd as _;

const ACL_TYPE_EXTENDED: c_uint = 0x100;

// The signatures of `<sys/acl.h>`, which `libc` does not declare.
unsafe extern "C" {
    fn acl_get_fd_np(fd: c_int, kind: c_uint) -> *mut c_void;
    fn acl_to_text(acl: *mut c_void, length: *mut libc::ssize_t) -> *mut c_char;
    fn acl_free(object: *mut c_void) -> c_int;
}

/// The list of `file` as text, one entry a line; empty where it has none or can have none.
fn list_text(file: &File) -> io::Result<String> {
    // SAFETY: the descriptor is open for as long as `file` is borrowed.
    let acl = unsafe { acl_get_fd_np(file.as_raw_fd(), ACL_TYPE_EXTENDED) };
    if acl.is_null() {
        let error = io::Error::last_os_error();
        return match error.raw_os_error() {
            Some(libc::ENOENT | libc::ENOTSUP | libc::EOPNOTSUPP) => Ok(String::new()),
            _ => Err(error),
        };
    }
    // SAFETY: `acl` is the list just returned; the length is not wanted.
    let text = unsafe { acl_to_text(acl, std::ptr::null_mut()) };
    let result = if text.is_null() {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: a non-null result is a NUL-terminated string, alive until freed below.
        let owned = unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: `text` was allocated by `acl_to_text` and is freed exactly once.
        unsafe { acl_free(text.cast()) };
        Ok(owned)
    };
    // SAFETY: `acl` was allocated by `acl_get_fd_np` and is freed exactly once.
    unsafe { acl_free(acl) };
    result
}

/// The entries of a list that are its own: `kind:uuid:name:id:flags:permissions`, where the
/// flags of an entry handed down by a folder say `inherited`.
fn own_entries(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|line| {
        !line.starts_with('!')
            && line
                .split(':')
                .nth(4)
                .is_some_and(|flags| !flags.split(',').any(|flag| flag == "inherited"))
    })
}

/// Whether every entry of `source`'s own is among `destination`'s own.
fn kept(source: &str, destination: &str) -> bool {
    own_entries(source).all(|entry| own_entries(destination).any(|found| found == entry))
}

/// Whether `file` has entries of its own, or may have: a list that cannot be read counts.
pub(super) fn has_own_entries(file: &File) -> bool {
    list_text(file).map_or(true, |text| own_entries(&text).next().is_some())
}

/// Adds `source`'s entries to `destination`, which keeps the ones its folder handed down.
pub(super) fn copy(source: &File, destination: &File) -> io::Result<()> {
    let wanted = list_text(source)?;
    // A filesystem without lists then refuses nothing for a file that has none.
    if own_entries(&wanted).next().is_none() {
        return Ok(());
    }
    // SAFETY: both descriptors are open for the whole call; a null state is permitted.
    let result = unsafe {
        libc::fcopyfile(
            source.as_raw_fd(),
            destination.as_raw_fd(),
            std::ptr::null_mut(),
            libc::COPYFILE_ACL,
        )
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    if kept(&wanted, &list_text(destination)?) {
        Ok(())
    } else {
        Err(io::Error::other("the destination did not keep it"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "!#acl 1\ngroup:AB:everyone:12:allow:readattr\n";
    const HANDED_DOWN: &str = "!#acl 1\ngroup:AB:everyone:12:allow,inherited:readattr\n";

    #[test]
    fn an_inherited_entry_does_not_stand_in_for_the_source_s_own() {
        assert!(kept(OWN, OWN));
        assert!(!kept(OWN, HANDED_DOWN));
        assert!(!kept(OWN, ""));
        assert!(
            kept(HANDED_DOWN, ""),
            "a folder's entry stays with the folder"
        );
    }

    #[test]
    fn the_entries_read_from_the_system_are_told_apart() {
        let root = tempfile::tempdir().expect("temp dir");
        let folder = root.path().join("folder");
        std::fs::create_dir(&folder).expect("folder");
        let chmod = |rule: &str, path: &std::path::Path| {
            let status = std::process::Command::new("/bin/chmod")
                .args(["+a", rule])
                .arg(path)
                .status()
                .expect("chmod");
            assert!(status.success());
        };
        chmod("everyone allow readattr,file_inherit", &folder);
        let child = folder.join("child");
        std::fs::write(&child, b"x").expect("child");
        let child = File::open(&child).expect("open");
        let listed = list_text(&child).expect("list");
        assert!(listed.contains("everyone"), "{listed}");
        assert_eq!(own_entries(&listed).count(), 0, "{listed}");
        let folder = list_text(&File::open(&folder).expect("open")).expect("list");
        assert_eq!(own_entries(&folder).count(), 1, "{folder}");
    }
}
