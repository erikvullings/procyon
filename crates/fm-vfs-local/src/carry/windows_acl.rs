//! Explicit Windows access control entries. Inherited ones belong to the folder they come from:
//! the copy takes its new folder's instead.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    GetNamedSecurityInfoW, SE_FILE_OBJECT, SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    ACE_HEADER, ACL, ACL_REVISION_DS, AddAce, DACL_SECURITY_INFORMATION, GetAce,
    GetSecurityDescriptorControl, INHERITED_ACE, InitializeAcl,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED,
    UNPROTECTED_DACL_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, READ_CONTROL, WRITE_DAC,
};

fn wide(path: &Path) -> io::Result<Vec<u16>> {
    Ok(std::fs::canonicalize(path)?
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect())
}

/// A security descriptor the system allocated, freed on drop. `dacl` points into it.
struct Descriptor {
    descriptor: PSECURITY_DESCRIPTOR,
    dacl: *mut ACL,
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: `descriptor` came from `GetNamedSecurityInfoW` and is freed exactly once.
        unsafe { LocalFree(self.descriptor) };
    }
}

fn status(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(i32::try_from(code).map_or_else(io::Error::other, io::Error::from_raw_os_error))
    }
}

fn read(path: &[u16]) -> io::Result<Descriptor> {
    let mut found = Descriptor {
        descriptor: std::ptr::null_mut(),
        dacl: std::ptr::null_mut(),
    };
    // SAFETY: `path` is NUL-terminated; the out pointers live in `found`; the parts not asked
    // for may be null.
    status(unsafe {
        GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut found.dacl,
            std::ptr::null_mut(),
            &mut found.descriptor,
        )
    })?;
    Ok(found)
}

/// A handle to the entry itself whose list can be replaced; a link there is refused.
fn open_entry(path: &Path) -> io::Result<File> {
    let file = std::fs::OpenOptions::new()
        .access_mode(READ_CONTROL | WRITE_DAC)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if file.metadata()?.file_type().is_symlink() {
        return Err(io::Error::other("a symbolic link stands in its place"));
    }
    Ok(file)
}

fn write(file: &File, flags: u32, dacl: *const ACL) -> io::Result<()> {
    // SAFETY: the handle is open for as long as `file` is borrowed and `dacl` is a valid list
    // that outlives the call.
    status(unsafe {
        SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | flags,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null(),
        )
    })
}

/// The entries of `source`'s list that are its own, not handed down.
fn explicit_entries(dacl: *const ACL) -> io::Result<Vec<(*const u8, u16)>> {
    // SAFETY: `dacl` is a valid list inside a live descriptor.
    let count = unsafe { (*dacl).AceCount };
    let mut entries = Vec::new();
    for index in 0..u32::from(count) {
        let mut entry = std::ptr::null_mut();
        // SAFETY: `index` is below the list's count.
        if unsafe { GetAce(dacl, index, &mut entry) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: every entry of a list starts with an `ACE_HEADER`.
        let header = unsafe { entry.cast::<ACE_HEADER>().read_unaligned() };
        if u32::from(header.AceFlags) & INHERITED_ACE == 0 {
            entries.push((entry.cast_const().cast::<u8>(), header.AceSize));
        }
    }
    Ok(entries)
}

/// Gives `destination` the explicit entries of `source`; a list cut off from inheritance is
/// copied whole and stays cut off.
pub(super) fn copy(source: &Path, destination: &Path) -> io::Result<()> {
    let found = read(&wide(source)?)?;
    // No list means everyone may do everything; that is not something to hand on.
    if found.dacl.is_null() {
        return Ok(());
    }
    let mut control = 0;
    let mut revision = 0;
    // SAFETY: the descriptor is live and both outputs are valid.
    if unsafe { GetSecurityDescriptorControl(found.descriptor, &mut control, &mut revision) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let destination = open_entry(destination)?;
    if control & SE_DACL_PROTECTED != 0 {
        return write(
            &destination,
            PROTECTED_DACL_SECURITY_INFORMATION,
            found.dacl,
        );
    }
    let entries = explicit_entries(found.dacl)?;
    if entries.is_empty() {
        return Ok(());
    }
    let size = std::mem::size_of::<ACL>()
        + entries
            .iter()
            .map(|(_, size)| usize::from(*size))
            .sum::<usize>();
    // `u32`s give the alignment a list needs.
    let mut buffer = vec![0_u32; size.div_ceil(4)];
    let length = u32::try_from(buffer.len() * 4).map_err(io::Error::other)?;
    let list = buffer.as_mut_ptr().cast::<ACL>();
    // SAFETY: `list` points to `length` writable, aligned bytes.
    if unsafe { InitializeAcl(list, length, ACL_REVISION_DS) } == 0 {
        return Err(io::Error::last_os_error());
    }
    for (entry, size) in entries {
        // SAFETY: `list` was initialised with room for every entry, and `entry` is `size` bytes
        // inside the live source descriptor.
        let added = unsafe {
            AddAce(
                list,
                ACL_REVISION_DS,
                u32::MAX,
                entry.cast(),
                u32::from(size),
            )
        };
        if added == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    write(&destination, UNPROTECTED_DACL_SECURITY_INFORMATION, list)
}
