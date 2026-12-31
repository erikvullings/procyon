//! Installing, removing and running the service.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use fm_name_index::ntfs_service::{PIPE_NAME, current_user_sid, is_sid, program_files, serve};
use windows_service::service::{
    ServiceAccess, ServiceControl, ServiceControlAccept, ServiceErrorControl, ServiceExitCode,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

const NAME: &str = "ProcyonNameIndex";
const EXECUTABLE: &str = "fm-name-service.exe";
const USAGE: &str = "usage: fm-name-service install [--user-sid S-1-…] | uninstall | console";

/// Where the service's copy lives: only administrators can change what runs as the system.
fn installed_in() -> Result<PathBuf> {
    Ok(program_files()?.join("Procyon Name Index"))
}

/// `--user-sid` from the command line, or else this process's account.
fn user_sid() -> Result<String> {
    let mut arguments = std::env::args().skip_while(|argument| argument != "--user-sid");
    let sid = match arguments.nth(1) {
        Some(sid) => sid,
        None => current_user_sid()?,
    };
    if !is_sid(&sid) {
        bail!("{sid} is not a security identifier");
    }
    Ok(sid)
}

pub(crate) fn command() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("install") => install(),
        Some("uninstall") => uninstall(),
        Some("console") => Ok(serve(PIPE_NAME, &user_sid()?)?),
        // How the service manager starts it.
        Some("run") => Ok(entry::dispatch()?),
        _ => bail!(USAGE),
    }
}

/// Run as the account that uses Procyon, elevated; give `--user-sid` when elevating meant signing
/// in as another account.
fn install() -> Result<()> {
    let sid = user_sid()?;
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .context("installing needs an elevated prompt")?;
    let folder = installed_in()?;
    std::fs::create_dir_all(&folder)?;
    let executable = folder.join(EXECUTABLE);
    std::fs::copy(std::env::current_exe()?, &executable)
        .context("copying into Program Files; uninstall an earlier version first")?;
    let service = manager.create_service(
        &ServiceInfo {
            name: NAME.into(),
            display_name: "Procyon name index".into(),
            service_type: ServiceType::OWN_PROCESS,
            start_type: ServiceStartType::AutoStart,
            error_control: ServiceErrorControl::Normal,
            executable_path: executable,
            launch_arguments: ["run", "--user-sid", &sid].map(OsString::from).to_vec(),
            dependencies: Vec::new(),
            account_name: None,
            account_password: None,
        },
        ServiceAccess::START,
    )?;
    service.start::<&OsStr>(&[])?;
    println!("Installed and started for {sid}.");
    Ok(())
}

fn uninstall() -> Result<()> {
    let folder = installed_in()?;
    // A running program cannot remove itself.
    if std::env::current_exe()?.starts_with(&folder) {
        bail!(
            "run uninstall from the downloaded copy, not from {}",
            folder.display()
        );
    }
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .context("removing needs an elevated prompt")?;
    let service = manager.open_service(
        NAME,
        ServiceAccess::STOP | ServiceAccess::DELETE | ServiceAccess::QUERY_STATUS,
    )?;
    // Fails when it is not running, which is as good.
    let _ = service.stop();
    for _ in 0..50 {
        if service.query_status()?.current_state == ServiceState::Stopped {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    service.delete()?;
    // The process may need a moment to let go of its file.
    let mut removed = std::fs::remove_dir_all(&folder);
    for _ in 0..50 {
        if removed.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
        removed = std::fs::remove_dir_all(&folder);
    }
    removed.with_context(|| format!("removing {}", folder.display()))?;
    println!("Removed.");
    Ok(())
}

fn status(state: ServiceState, exit_code: u32) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: if state == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        } else {
            ServiceControlAccept::empty()
        },
        exit_code: ServiceExitCode::Win32(exit_code),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    }
}

/// Serves until told to stop; ending the process then ends the serving thread.
fn run() -> Result<()> {
    let (stop, stopped) = channel();
    let failed = stop.clone();
    let handle = service_control_handler::register(NAME, move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stop.send(Ok(()));
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    })?;
    let sid = user_sid()?;
    thread::spawn(move || {
        let _ = failed.send(serve(PIPE_NAME, &sid));
    });
    handle.set_service_status(status(ServiceState::Running, 0))?;
    let outcome = stopped.recv()?;
    // A failure, such as another program holding the pipe's name, is reported as one.
    let exit_code = u32::from(outcome.is_err());
    handle.set_service_status(status(ServiceState::Stopped, exit_code))?;
    Ok(outcome?)
}

/// The entry point the service manager calls, generated with its `unsafe` argument handling.
#[allow(unsafe_code)]
mod entry {
    use std::ffi::OsString;

    windows_service::define_windows_service!(ffi_service_main, service_main);

    /// Hands this process to the service manager.
    pub(super) fn dispatch() -> windows_service::Result<()> {
        windows_service::service_dispatcher::start(super::NAME, ffi_service_main)
    }

    fn service_main(_arguments: Vec<OsString>) {
        // There is nowhere to report to but the service manager, which sees it stop.
        let _ = super::run();
    }
}
