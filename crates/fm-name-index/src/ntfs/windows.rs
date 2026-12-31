//! The Windows calls of the name service: the only `unsafe` in this crate (task 0565). Everything
//! handed out here is safe to use; buffers are plain bytes, laid out by the callers.

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{
    ERROR_PIPE_CONNECTED, ERROR_SEM_TIMEOUT, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    RevertToSelf, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, ImpersonateNamedPipeClient, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_UNLIMITED_INSTANCES, WaitNamedPipeW,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath};

/// The pipe the installed service listens on.
pub const PIPE_NAME: &str = r"\\.\pipe\procyon-name-index";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// # Safety
/// `text` must point to a NUL-terminated UTF-16 string.
unsafe fn from_wide(text: *const u16) -> String {
    // SAFETY: the caller promises a terminator, so every unit up to it may be read.
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

fn check(succeeded: i32) -> io::Result<()> {
    if succeeded == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// A volume opened for its file table and journal. Needs administrator rights.
pub(super) struct Volume(File);

impl Volume {
    pub(super) fn open(letter: char) -> io::Result<Self> {
        File::open(format!(r"\\.\{letter}:")).map(Self)
    }

    /// One control call; returns how much of `output` was filled.
    pub(super) fn control(&self, code: u32, input: &[u8], output: &mut [u8]) -> io::Result<usize> {
        let mut returned = 0;
        // SAFETY: both buffers live across this synchronous call and their lengths are passed
        // with them; no overlapped structure is used.
        check(unsafe {
            DeviceIoControl(
                self.0.as_raw_handle(),
                code,
                input.as_ptr().cast::<c_void>(),
                input.len() as u32,
                output.as_mut_ptr().cast::<c_void>(),
                output.len() as u32,
                &mut returned,
                null_mut(),
            )
        })?;
        Ok(returned as usize)
    }
}

/// One instance of the server's end of the pipe.
pub(super) struct PipeInstance(File);

impl PipeInstance {
    /// Creates an instance that only those named in `sddl` can open, never from another machine.
    /// The first one fails if the name is already taken.
    pub(super) fn create(name: &str, sddl: &str, first: bool) -> io::Result<Self> {
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: a terminated string in, one allocation out, freed below.
        check(unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide(sddl).as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        })?;
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let first = if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
        // SAFETY: the name and the descriptor outlive the call, which copies both.
        let handle = unsafe {
            CreateNamedPipeW(
                wide(name).as_ptr(),
                PIPE_ACCESS_DUPLEX | first,
                PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                &security,
            )
        };
        let failed = (handle == INVALID_HANDLE_VALUE).then(io::Error::last_os_error);
        // SAFETY: allocated by the conversion above and no longer referred to.
        unsafe { LocalFree(descriptor) };
        match failed {
            Some(error) => Err(error),
            // SAFETY: a new handle that nothing else owns.
            None => Ok(Self(unsafe { OwnedHandle::from_raw_handle(handle) }.into())),
        }
    }

    /// Waits for a client.
    pub(super) fn connect(&self) -> io::Result<()> {
        // SAFETY: our own pipe handle, opened without overlapped input and output.
        let connected = unsafe { ConnectNamedPipe(self.0.as_raw_handle(), null_mut()) };
        match check(connected) {
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) => Ok(()),
            other => other,
        }
    }

    pub(super) fn stream(&mut self) -> &mut File {
        &mut self.0
    }

    /// Runs `work` with the rights of the connected client, on this thread only. Something must
    /// have been read from the client first.
    pub(super) fn as_client<T>(&self, work: impl FnOnce() -> T) -> io::Result<T> {
        struct Revert;
        impl Drop for Revert {
            fn drop(&mut self) {
                // SAFETY: takes nothing. Carrying on as the client is not an option.
                if unsafe { RevertToSelf() } == 0 {
                    std::process::abort();
                }
            }
        }
        // SAFETY: our own connected pipe handle.
        check(unsafe { ImpersonateNamedPipeClient(self.0.as_raw_handle()) })?;
        let _revert = Revert;
        Ok(work())
    }
}

/// Whether anyone is listening, without connecting.
pub(super) fn pipe_exists(name: &str) -> bool {
    // SAFETY: a terminated string that outlives the call.
    let ready = unsafe { WaitNamedPipeW(wide(name).as_ptr(), 1) };
    ready != 0 || io::Error::last_os_error().raw_os_error() == Some(ERROR_SEM_TIMEOUT as i32)
}

/// Whether the pipe was created by the system account or an elevated process, and so not by
/// another program posing as the service.
pub(super) fn owned_by_administrator(pipe: &File) -> bool {
    let mut owner: PSID = null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: an open handle; `owner` points into `descriptor`, which is freed after its use.
    unsafe {
        let status = GetSecurityInfo(
            pipe.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        if status != 0 {
            return false;
        }
        let trusted = IsWellKnownSid(owner, WinLocalSystemSid) != 0
            || IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0;
        LocalFree(descriptor);
        trusted
    }
}

/// The security identifier of the account this process runs as, `S-1-…`.
pub fn current_user_sid() -> io::Result<String> {
    let mut token: HANDLE = null_mut();
    // SAFETY: the pseudo handle of this process; a new token handle comes out.
    check(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) })?;
    // SAFETY: just opened and owned by nothing else.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    // Words, so the structure written into it is aligned.
    let mut buffer = [0_u64; 64];
    let mut length = 0;
    // SAFETY: the buffer's size is passed with it, and on success it starts with a `TOKEN_USER`
    // whose identifier points into the buffer. The string is allocated for us and freed here.
    unsafe {
        check(GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut length,
        ))?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = null_mut();
        check(ConvertSidToStringSidW(user.User.Sid, &mut text))?;
        let sid = from_wide(text);
        LocalFree(text.cast());
        Ok(sid)
    }
}

/// `C:\Program Files`, from the system and not from an environment variable anyone can set.
pub fn program_files() -> io::Result<PathBuf> {
    let mut text = null_mut();
    // SAFETY: a constant folder id; the string is allocated for us and freed here, also on
    // failure as documented.
    unsafe {
        let status = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut text);
        let path = (status == 0).then(|| PathBuf::from(from_wide(text)));
        CoTaskMemFree(text.cast_const().cast());
        path.ok_or_else(|| io::Error::other("the Program Files folder is unknown"))
    }
}
