//! The Win32 calls of the AppContainer sandbox. Every failure returns before the command starts.

// The one place of this crate that calls the operating system directly; see the parent module.
#![allow(unsafe_code)]

use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
    LocalFree, SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, GetExplicitEntriesFromAclW, GetNamedSecurityInfoW,
    SE_FILE_OBJECT, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
    TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    ACL, CreateWellKnownSid, DACL_SECURITY_INFORMATION, EqualSid, FreeSid, PSECURITY_DESCRIPTOR,
    PSID, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES, SUB_CONTAINERS_AND_OBJECTS_INHERIT,
    WinCapabilityInternetClientSid, WinCapabilityPrivateNetworkClientServerSid,
};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
    GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
    PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::{Invocation, command_line, holds, plain_path};

/// The group attribute that switches a capability on.
const SE_GROUP_ENABLED: u32 = 4;
/// Read, write, execute and delete, but not changing permissions or the owner, which would let a
/// command give access away for good.
const MODIFY: u32 = 0x0013_01FF;
/// Largest security identifier, in bytes.
const SID_BYTES: usize = 68;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

fn last_error(what: &str) -> String {
    format!("{what} failed: {}", std::io::Error::last_os_error())
}

fn code_error(what: &str, code: u32) -> String {
    let code = i32::from_ne_bytes(code.to_ne_bytes());
    format!("{what} failed: {}", std::io::Error::from_raw_os_error(code))
}

/// The name of the container of a workspace: one per folder, so that the access given to one
/// workspace is no access to another.
fn container_name(workspace: &Path) -> String {
    // FNV-1a: stable across runs, which the access entries left on the folder need.
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in workspace.to_string_lossy().to_lowercase().bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("sendril.sandbox.{hash:016x}")
}

/// The identifier of a container, freed with it.
struct ContainerSid(PSID);

impl Drop for ContainerSid {
    fn drop(&mut self) {
        // SAFETY: the pointer came from the profile functions, which ask for `FreeSid`.
        unsafe { FreeSid(self.0) };
    }
}

fn container(name: &str) -> Result<ContainerSid, String> {
    let name = wide(name);
    let mut sid: PSID = null_mut();
    // SAFETY: every string is null-terminated and outlives the call; `sid` receives a pointer.
    let created = unsafe {
        CreateAppContainerProfile(
            name.as_ptr(),
            name.as_ptr(),
            name.as_ptr(),
            null(),
            0,
            &mut sid,
        )
    };
    if created < 0 {
        let exists = created.to_ne_bytes() == (0x8007_0000 | ERROR_ALREADY_EXISTS).to_ne_bytes();
        // SAFETY: as above.
        let derived = exists
            .then(|| unsafe { DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) });
        if derived.is_none_or(|result| result < 0) {
            return Err(format!("creating the AppContainer failed: {created:#x}"));
        }
    }
    if sid.is_null() {
        return Err("the AppContainer has no identifier".to_owned());
    }
    Ok(ContainerSid(sid))
}

/// Whether `list` already gives `sid` what [`grant`] would, inherited by what is inside.
///
/// # Safety
/// `list` is a valid access list or null.
unsafe fn granted_already(list: *const ACL, sid: PSID) -> bool {
    let mut count = 0;
    let mut entries: *mut EXPLICIT_ACCESS_W = null_mut();
    // SAFETY: the caller vouches for `list`; the out pointers are valid.
    if unsafe { GetExplicitEntriesFromAclW(list, &mut count, &mut entries) } != 0
        || entries.is_null()
    {
        return false;
    }
    // SAFETY: `entries` holds `count` entries until freed.
    let found = unsafe { std::slice::from_raw_parts(entries, count as usize) }
        .iter()
        .any(|entry| {
            entry.grfAccessMode == GRANT_ACCESS
                && entry.grfAccessPermissions & MODIFY == MODIFY
                && entry.grfInheritance & SUB_CONTAINERS_AND_OBJECTS_INHERIT
                    == SUB_CONTAINERS_AND_OBJECTS_INHERIT
                && entry.Trustee.TrusteeForm == TRUSTEE_IS_SID
                // SAFETY: a trustee of this form holds an identifier.
                && unsafe { EqualSid(entry.Trustee.ptstrName.cast(), sid) } != 0
        });
    // SAFETY: allocated by `GetExplicitEntriesFromAclW`.
    unsafe { LocalFree(entries.cast()) };
    found
}

/// Adds an inherited entry for `sid` to `folder`, unless it is there: writing it walks the whole
/// tree below.
fn grant(folder: &Path, sid: &ContainerSid) -> Result<(), String> {
    let path = wide(folder);
    let mut old: *mut ACL = null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `path` is null-terminated; the out pointers are valid; `descriptor` owns `old`.
    let read = unsafe {
        GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut old,
            null_mut(),
            &mut descriptor,
        )
    };
    if read != 0 {
        return Err(code_error("reading the folder's permissions", read));
    }
    // SAFETY: `old` was just read and lives as long as `descriptor`.
    if unsafe { granted_already(old, sid.0) } {
        // SAFETY: allocated by `GetNamedSecurityInfoW`.
        unsafe { LocalFree(descriptor) };
        return Ok(());
    }
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: MODIFY,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: 0,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
            ptstrName: sid.0.cast(),
        },
    };
    let mut new: *mut ACL = null_mut();
    // SAFETY: one entry, a valid old list, an out pointer freed below.
    let mut result = unsafe { SetEntriesInAclW(1, &entry, old, &mut new) };
    if result == 0 {
        // SAFETY: `path` is null-terminated and `new` is the list just built.
        result = unsafe {
            SetNamedSecurityInfoW(
                path.as_ptr().cast_mut(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                new,
                null(),
            )
        };
    }
    // SAFETY: both were allocated by the functions above, which ask for `LocalFree`; null is fine.
    unsafe {
        LocalFree(new.cast());
        LocalFree(descriptor);
    }
    if result == 0 {
        Ok(())
    } else {
        Err(code_error("granting access to the folder", result))
    }
}

/// A handle closed when dropped.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is owned and closed once.
        unsafe { CloseHandle(self.0) };
    }
}

/// A job that ends every process in it when the helper ends, however it ends.
fn job() -> Result<Handle, String> {
    // SAFETY: no name and default security.
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return Err(last_error("creating a job"));
    }
    let job = Handle(job);
    // SAFETY: an all-zero limit structure is valid.
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the pointer and length describe `limits`.
    let set = unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if set == 0 {
        return Err(last_error("limiting the job"));
    }
    Ok(job)
}

/// The network capabilities, with the memory their identifiers live in.
fn network_capabilities() -> Result<Vec<[u8; SID_BYTES]>, String> {
    [
        WinCapabilityInternetClientSid,
        WinCapabilityPrivateNetworkClientServerSid,
    ]
    .into_iter()
    .map(|kind| {
        let mut sid = [0_u8; SID_BYTES];
        let mut size = SID_BYTES as u32;
        // SAFETY: the buffer holds the largest identifier and `size` says so.
        let made =
            unsafe { CreateWellKnownSid(kind, null_mut(), sid.as_mut_ptr().cast(), &mut size) };
        (made != 0)
            .then_some(sid)
            .ok_or_else(|| last_error("naming a network capability"))
    })
    .collect()
}

/// The folders to grant, the shared temp folder replaced by one of the sandbox's own.
fn folders(invocation: &Invocation) -> Result<(Vec<PathBuf>, PathBuf), String> {
    let shared = std::env::temp_dir();
    let workspace = invocation
        .profile
        .writable
        .first()
        .ok_or("no folder to work in")?;
    let temp = shared.join(container_name(workspace));
    std::fs::create_dir_all(&temp).map_err(|error| format!("making a temp folder: {error}"))?;
    let mut granted: Vec<PathBuf> = invocation
        .profile
        .writable
        .iter()
        .filter(|folder| folder.components().ne(shared.components()))
        .cloned()
        .collect();
    granted.push(temp.clone());
    // An access entry is inherited: a granted folder must not hold what is denied.
    for folder in &granted {
        if let Some(secret) = invocation.profile.denied.iter().find(|denied| {
            denied.exists()
                && holds(
                    &folder.canonicalize().unwrap_or_else(|_| folder.clone()),
                    &denied.canonicalize().unwrap_or_else(|_| (*denied).clone()),
                )
        }) {
            return Err(format!(
                "{} holds credentials ({}), which the sandbox cannot hide there",
                folder.display(),
                secret.display()
            ));
        }
    }
    Ok((granted, temp))
}

pub(super) fn run(invocation: &Invocation) -> Result<u8, String> {
    let (granted, temp) = folders(invocation)?;
    let sid = container(&container_name(&invocation.profile.writable[0]))?;
    for folder in &granted {
        grant(folder, &sid)?;
    }
    // The command inherits the environment; its temp files go where it may write.
    let text = |value: &OsStr| value.to_string_lossy().into_owned();
    let args: Vec<String> = invocation.args.iter().map(|arg| text(arg)).collect();
    let (application, program) = application(&text(&invocation.program))?;
    let mut line = wide(command_line(&program, &args));
    let directory =
        std::env::current_dir().map_err(|error| format!("finding the working folder: {error}"))?;
    let directory = wide(plain_path(&directory));
    let environment = environment(&temp);
    let launch = Launch {
        application,
        directory,
        environment,
    };
    let spawned = spawn(&mut line, &launch, &sid, invocation.profile.network)?;
    Ok(spawned)
}

/// This process's environment with the temp variables pointing at `temp`, as `CreateProcessW`
/// takes it.
fn environment(temp: &Path) -> Vec<u16> {
    let mut block = Vec::new();
    let replaced =
        |name: &OsStr| name.eq_ignore_ascii_case("TEMP") || name.eq_ignore_ascii_case("TMP");
    let pairs = std::env::vars_os()
        .filter(|(name, _)| !replaced(name))
        .chain(["TEMP", "TMP"].map(|name| (name.into(), temp.as_os_str().to_owned())));
    for (name, value) in pairs {
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

/// The program's file when it must not be searched for, and its name on the command line. A
/// search starts in the current folder, where a `cmd.exe` could be planted.
fn application(program: &str) -> Result<(Option<Vec<u16>>, String), String> {
    if !(program.eq_ignore_ascii_case("cmd") || program.eq_ignore_ascii_case("cmd.exe")) {
        return Ok((None, program.to_owned()));
    }
    let root = std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?;
    let path = PathBuf::from(root).join("System32").join("cmd.exe");
    let name = path.to_string_lossy().into_owned();
    Ok((Some(wide(&path)), name))
}

/// What a process is started with besides its command line, all null-terminated.
struct Launch {
    application: Option<Vec<u16>>,
    directory: Vec<u16>,
    environment: Vec<u16>,
}

/// Runs `line` in the container and waits for it.
fn spawn(
    line: &mut [u16],
    launch: &Launch,
    sid: &ContainerSid,
    network: bool,
) -> Result<u8, String> {
    /// `CREATE_UNICODE_ENVIRONMENT`.
    const UNICODE_ENVIRONMENT: u32 = 0x400;
    let mut names = if network {
        network_capabilities()?
    } else {
        Vec::new()
    };
    let mut capabilities: Vec<SID_AND_ATTRIBUTES> = names
        .iter_mut()
        .map(|sid| SID_AND_ATTRIBUTES {
            Sid: sid.as_mut_ptr().cast(),
            Attributes: SE_GROUP_ENABLED,
        })
        .collect();
    let security = SECURITY_CAPABILITIES {
        AppContainerSid: sid.0,
        Capabilities: capabilities.as_mut_ptr(),
        CapabilityCount: capabilities.len() as u32,
        Reserved: 0,
    };

    let mut size = 0;
    // SAFETY: a null list asks for the size needed.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size) };
    // Pointer-sized units keep the list aligned.
    let mut memory = vec![0_usize; size.div_ceil(size_of::<usize>())];
    let list: LPPROC_THREAD_ATTRIBUTE_LIST = memory.as_mut_ptr().cast();
    // SAFETY: `memory` is at least `size` bytes.
    if unsafe { InitializeProcThreadAttributeList(list, 2, 0, &mut size) } == 0 {
        return Err(last_error("preparing the process"));
    }
    // SAFETY: an all-zero startup structure is valid.
    let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = list;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    // SAFETY: asking for this process's own standard handles.
    unsafe {
        startup.StartupInfo.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
        startup.StartupInfo.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
        startup.StartupInfo.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    }
    // Only these are handed down, whatever else this process was given. The list may not name a
    // handle twice.
    let mut inherited: Vec<HANDLE> = Vec::new();
    for handle in [
        startup.StartupInfo.hStdInput,
        startup.StartupInfo.hStdOutput,
        startup.StartupInfo.hStdError,
    ] {
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE && !inherited.contains(&handle) {
            // SAFETY: marking a handle of this process.
            unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
            inherited.push(handle);
        }
    }
    if inherited.is_empty() {
        return Err("there is nowhere for the command to write".to_owned());
    }
    let job = job()?;
    // SAFETY: an all-zero result structure is valid.
    let mut process: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `security` and what it points to live until the attribute list is deleted.
    let set = unsafe {
        UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
            (&raw const security).cast::<c_void>(),
            size_of::<SECURITY_CAPABILITIES>(),
            null_mut(),
            null(),
        )
    };
    // SAFETY: `inherited` lives until the attribute list is deleted.
    let listed = unsafe {
        UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            inherited.as_ptr().cast::<c_void>(),
            inherited.len() * size_of::<HANDLE>(),
            null_mut(),
            null(),
        )
    };
    let application = launch
        .application
        .as_ref()
        .map_or(null(), |path| path.as_ptr());
    // SAFETY: every string is terminated and `startup` is complete.
    let created = set != 0
        && listed != 0
        && unsafe {
            CreateProcessW(
                application,
                line.as_mut_ptr(),
                null(),
                null(),
                1,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | UNICODE_ENVIRONMENT,
                launch.environment.as_ptr().cast(),
                launch.directory.as_ptr(),
                &startup.StartupInfo,
                &mut process,
            )
        } != 0;
    let failure = (!created).then(|| last_error("starting the sandboxed command"));
    // SAFETY: the list was initialised above and is not used again.
    unsafe { DeleteProcThreadAttributeList(list) };
    if let Some(failure) = failure {
        return Err(failure);
    }
    let (child, thread) = (Handle(process.hProcess), Handle(process.hThread));
    // The process is suspended until it is in the job, so nothing it starts escapes it.
    // SAFETY: both handles are valid.
    if unsafe { AssignProcessToJobObject(job.0, child.0) } == 0 {
        let failure = last_error("putting the command in the job");
        // SAFETY: ending the process just started, which has not run.
        unsafe { TerminateProcess(child.0, 1) };
        return Err(failure);
    }
    // SAFETY: the thread handle is valid.
    unsafe { ResumeThread(thread.0) };
    // SAFETY: the process handle is valid.
    if unsafe { WaitForSingleObject(child.0, INFINITE) } != WAIT_OBJECT_0 {
        return Err(last_error("waiting for the command"));
    }
    let mut code = 0;
    // SAFETY: the process handle is valid and `code` receives the value.
    if unsafe { GetExitCodeProcess(child.0, &mut code) } == 0 {
        return Err(last_error("reading the exit code"));
    }
    Ok(u8::try_from(code).unwrap_or(1))
}
