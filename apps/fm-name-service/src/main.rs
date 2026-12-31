//! `fm-name-service`: Procyon's optional Windows name service (task 0565).
//!
//! From an elevated prompt, `fm-name-service install` sets it up for the current account and
//! `fm-name-service uninstall` removes it.

#[cfg(windows)]
mod service;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    service::command()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("fm-name-service reads NTFS volumes and only runs on Windows");
    std::process::ExitCode::FAILURE
}
