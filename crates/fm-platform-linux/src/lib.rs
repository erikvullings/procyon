//! Linux (freedesktop) platform adapter (task 0496): trash, open, reveal, terminal, mounted
//! volumes and capacity. It deliberately has no clipboard: that needs the desktop host's
//! windowing connection, so `fm-desktop` composes this adapter with its own clipboard.
//!
//! Everything here shells out to the desktop's own tools (`xdg-open`, `gio`, `gdbus`) rather
//! than linking D-Bus, which keeps the crate dependency-light and lets a missing tool degrade
//! to "unsupported at call time" with a typed error instead of a link failure.
#![cfg(unix)]

mod mounts;
mod thumbnail;
mod trash;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use fm_platform::{
    MountedVolume, PlatformAdapter, PlatformCapabilities, PlatformError, VolumeCapacity,
};

pub use mounts::{mount_points, parse_mountinfo};
pub use trash::{Trash, TrashEntry, TrashedItem};

fn io(message: impl Into<String>) -> PlatformError {
    PlatformError::Io {
        message: message.into(),
    }
}

/// Starts `program` detached, with no output attached; `Ok(false)` when it is not installed.
fn spawn_detached(program: &str, args: &[&std::ffi::OsStr]) -> Result<bool, PlatformError> {
    match Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            // Reap in the background so a short-lived helper does not linger as a zombie.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(io(format!("{program} could not be started: {error}"))),
    }
}

/// Runs `program` to completion; `Ok(None)` when not installed, otherwise whether it succeeded.
fn run_quietly(program: &str, args: &[&std::ffi::OsStr]) -> Result<Option<bool>, PlatformError> {
    match Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        Ok(status) => Ok(Some(status.success())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io(format!("{program} could not be run: {error}"))),
    }
}

/// The Linux adapter for hosts without a windowing connection of their own (`fm-server`), and
/// the base the desktop host builds on.
#[derive(Debug, Default, Clone, Copy)]
pub struct LinuxPlatformAdapter;

impl LinuxPlatformAdapter {
    /// A new adapter.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Everything in the current user's trash, across mounted volumes. Not on
    /// [`PlatformAdapter`] yet: no host API consumes it.
    #[must_use]
    pub fn list_trash(&self) -> Vec<TrashEntry> {
        Trash::from_environment().map_or_else(|_| Vec::new(), |trash| trash.list())
    }

    /// Permanently deletes everything in the trash and returns how many items went.
    pub fn empty_trash(&self) -> Result<usize, PlatformError> {
        Trash::from_environment()?.empty()
    }
}

impl PlatformAdapter for LinuxPlatformAdapter {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities::TRASH
            | PlatformCapabilities::OPEN_WITH_DEFAULT_APPLICATION
            | PlatformCapabilities::REVEAL_IN_FILE_MANAGER
            | PlatformCapabilities::OPEN_TERMINAL
            | PlatformCapabilities::MOUNTED_VOLUMES
            | PlatformCapabilities::VOLUME_CAPACITY
            | thumbnail::capability()
    }

    fn can_thumbnail(&self, path: &Path) -> bool {
        thumbnail::is_video(path)
    }

    fn thumbnail(&self, path: &Path, max_size: u32) -> Result<Vec<u8>, PlatformError> {
        thumbnail::video_thumbnail(path, max_size)
    }

    fn trash(&self, path: &Path) -> Result<(), PlatformError> {
        Trash::from_environment()?.trash(path).map(|_| ())
    }

    fn trash_with_restore_location(&self, path: &Path) -> Result<Option<PathBuf>, PlatformError> {
        Trash::from_environment()?
            .trash(path)
            .map(|item| Some(item.trashed_path))
    }

    fn restore_from_trash(
        &self,
        trashed_path: &Path,
        original_path: &Path,
    ) -> Result<(), PlatformError> {
        Trash::from_environment()?.restore(trashed_path, original_path)
    }

    fn open_with_default_application(&self, path: &Path) -> Result<(), PlatformError> {
        let target = path.as_os_str();
        if spawn_detached("xdg-open", &[target])?
            || spawn_detached("gio", &["open".as_ref(), target])?
        {
            Ok(())
        } else {
            Err(io("neither xdg-open nor gio is installed"))
        }
    }

    fn reveal_in_file_manager(&self, path: &Path) -> Result<(), PlatformError> {
        let uri = fm_domain::Location::from_native_path(path)
            .map_err(|error| io(error.to_string()))?
            .uri;
        // The FileManager1 interface selects the item in Nautilus, Dolphin, Nemo and others.
        let items = format!("['{}']", uri.replace('\'', "%27"));
        let shown = run_quietly(
            "gdbus",
            &[
                "call".as_ref(),
                "--session".as_ref(),
                "--dest".as_ref(),
                "org.freedesktop.FileManager1".as_ref(),
                "--object-path".as_ref(),
                "/org/freedesktop/FileManager1".as_ref(),
                "--method".as_ref(),
                "org.freedesktop.FileManager1.ShowItems".as_ref(),
                items.as_ref(),
                "".as_ref(),
            ],
        )?;
        if shown == Some(true) {
            return Ok(());
        }
        // No file manager service: open the containing folder instead.
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        self.open_with_default_application(folder)
    }

    fn open_terminal(
        &self,
        path: &Path,
        command_override: Option<&str>,
    ) -> Result<(), PlatformError> {
        let directory = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        let spawn = |program: &str, args: &[&std::ffi::OsStr]| -> Result<bool, PlatformError> {
            let mut command = Command::new(program);
            command
                .args(args)
                .current_dir(directory)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            match command.spawn() {
                Ok(mut child) => {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                    Ok(true)
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(error) => Err(io(format!("{program} could not be started: {error}"))),
            }
        };
        if let Some(command) = command_override.map(str::trim).filter(|c| !c.is_empty()) {
            return if spawn(command, &[])? {
                Ok(())
            } else {
                Err(io(format!(
                    "the configured terminal {command} is not installed"
                )))
            };
        }
        // Each terminal already starts in the child's working directory; the flag is for
        // emulators that otherwise open at home.
        let dir: &std::ffi::OsStr = directory.as_os_str();
        for (program, flag) in [
            ("x-terminal-emulator", None),
            ("gnome-terminal", Some("--working-directory")),
            ("konsole", Some("--workdir")),
            ("xfce4-terminal", Some("--working-directory")),
            ("alacritty", Some("--working-directory")),
            ("kitty", Some("--directory")),
            ("xterm", None),
        ] {
            let started = match flag {
                Some(flag) => spawn(program, &[flag.as_ref(), dir])?,
                None => spawn(program, &[])?,
            };
            if started {
                return Ok(());
            }
        }
        Err(io("no terminal emulator was found"))
    }

    fn mounted_volumes(&self) -> Result<Vec<MountedVolume>, PlatformError> {
        let text = std::fs::read_to_string("/proc/self/mountinfo")
            .map_err(|error| io(format!("the mount table is unreadable: {error}")))?;
        Ok(parse_mountinfo(&text))
    }

    fn volume_capacity(&self, path: &Path) -> Result<VolumeCapacity, PlatformError> {
        let stats = rustix::fs::statvfs(path).map_err(|_| PlatformError::NotFound {
            path: path.display().to_string(),
        })?;
        Ok(VolumeCapacity {
            total_bytes: stats.f_blocks.saturating_mul(stats.f_frsize),
            // `f_bavail` is what an unprivileged user can use, matching what `df` shows.
            available_bytes: stats.f_bavail.saturating_mul(stats.f_frsize),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_list_exactly_what_is_implemented() {
        let capabilities = LinuxPlatformAdapter::new().capabilities();

        for implemented in [
            PlatformCapabilities::TRASH,
            PlatformCapabilities::OPEN_WITH_DEFAULT_APPLICATION,
            PlatformCapabilities::REVEAL_IN_FILE_MANAGER,
            PlatformCapabilities::OPEN_TERMINAL,
            PlatformCapabilities::MOUNTED_VOLUMES,
            PlatformCapabilities::VOLUME_CAPACITY,
        ] {
            assert!(capabilities.contains(implemented), "{implemented:?}");
        }
        for missing in [
            PlatformCapabilities::FILE_ICONS,
            PlatformCapabilities::EXTENDED_ATTRIBUTES,
            PlatformCapabilities::CLIPBOARD_FILE_REFERENCES,
        ] {
            assert!(!capabilities.contains(missing), "{missing:?}");
        }
    }

    #[test]
    fn capacity_of_a_real_folder_is_plausible() {
        let folder = tempfile::tempdir().expect("folder");

        let capacity = LinuxPlatformAdapter::new()
            .volume_capacity(folder.path())
            .expect("capacity");

        assert!(capacity.total_bytes > 0);
        assert!(capacity.available_bytes <= capacity.total_bytes);
    }

    #[test]
    fn capacity_of_a_missing_path_is_not_found() {
        let folder = tempfile::tempdir().expect("folder");

        assert!(matches!(
            LinuxPlatformAdapter::new().volume_capacity(&folder.path().join("nope")),
            Err(PlatformError::NotFound { .. })
        ));
    }
}
