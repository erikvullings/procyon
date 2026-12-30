//! Linux (freedesktop) platform adapter (task 0496): trash, open and "Open with…", reveal,
//! terminal, mounted volumes, eject, capacity, icons and comments. It deliberately has no clipboard: that needs the desktop host's
//! windowing connection, so `fm-desktop` composes this adapter with its own clipboard.
//!
//! Opening, revealing and terminals go through the desktop's own tools (`xdg-open`, `gio`,
//! `gdbus`). The OpenURI portal (which takes a file descriptor) and UDisks2 are spoken to over
//! D-Bus with `zbus`, pure Rust, so a missing service is an error at call time, not a link one.
#![cfg(unix)]

mod comment;
mod icons;
mod mounts;
#[cfg(target_os = "linux")]
mod portal;
mod thumbnail;
mod trash;
// Only its D-Bus half is Linux-specific; the decisions are tested everywhere.
#[cfg(any(target_os = "linux", test))]
mod udisks;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use fm_platform::{
    MountedVolume, PlatformAdapter, PlatformCapabilities, PlatformError, TrashedFile,
    VolumeCapacity,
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
            | PlatformCapabilities::TRASH_BROWSING
            | PlatformCapabilities::FILE_ICONS
            | PlatformCapabilities::EXTENDED_ATTRIBUTES
            | thumbnail::capability()
            | if cfg!(target_os = "linux") {
                PlatformCapabilities::EJECT_VOLUME
            } else {
                PlatformCapabilities::empty()
            }
    }

    fn file_icon(&self, path: &Path) -> Result<Vec<u8>, PlatformError> {
        icons::Icons::of_environment().icon(path, path.is_dir())
    }

    fn spotlight_comment(&self, path: &Path) -> Result<Option<String>, PlatformError> {
        comment::read(path)
    }

    fn set_spotlight_comment(&self, path: &Path, text: Option<&str>) -> Result<(), PlatformError> {
        comment::write(path, text)
    }

    fn list_trash(&self) -> Result<Vec<TrashedFile>, PlatformError> {
        Ok(Trash::from_environment()?
            .list()
            .into_iter()
            .map(|entry| {
                let metadata = std::fs::symlink_metadata(&entry.trashed_path).ok();
                TrashedFile {
                    is_directory: metadata.as_ref().is_some_and(std::fs::Metadata::is_dir),
                    size: metadata
                        .filter(std::fs::Metadata::is_file)
                        .map(|found| found.len()),
                    trashed_path: entry.trashed_path,
                    original_path: entry.original_path,
                    deleted_at: entry.deleted_at,
                }
            })
            .collect())
    }

    fn purge_trash(&self, trashed_paths: &[PathBuf]) -> Result<usize, PlatformError> {
        Trash::from_environment()?.purge(trashed_paths)
    }

    #[cfg(target_os = "linux")]
    fn eject_volume(&self, mount_point: &Path) -> Result<(), PlatformError> {
        match udisks::eject(mount_point) {
            Ok(true) => Ok(()),
            Ok(false) => Err(io("this volume cannot be ejected")),
            Err(error) => Err(io(format!("the volume could not be ejected: {error}"))),
        }
    }

    #[cfg(target_os = "linux")]
    fn open_with_chooser(&self, path: &Path) -> Result<(), PlatformError> {
        // The portal chooses applications for files only.
        if path.is_file() && portal::choose_application(path).is_ok() {
            return Ok(());
        }
        // No portal: the default application is what is left.
        self.open_with_default_application(path)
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
        #[allow(unused_mut)]
        let mut volumes = parse_mountinfo(&text);
        // Without UDisks2 nothing is offered for eject.
        #[cfg(target_os = "linux")]
        if let Ok(snapshot) = udisks::snapshot() {
            let ejectable = snapshot.ejectable_mounts();
            for volume in &mut volumes {
                volume.ejectable = ejectable.contains(&volume.mount_point);
            }
        }
        Ok(volumes)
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
            PlatformCapabilities::TRASH_BROWSING,
            PlatformCapabilities::FILE_ICONS,
            PlatformCapabilities::EXTENDED_ATTRIBUTES,
        ] {
            assert!(capabilities.contains(implemented), "{implemented:?}");
        }
        assert_eq!(
            capabilities.contains(PlatformCapabilities::EJECT_VOLUME),
            cfg!(target_os = "linux")
        );
        for missing in [
            PlatformCapabilities::FINDER_TAGS,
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
