//! Shadow copies of a local drive (task 0534).
//!
//! A drive's administrative share does not offer previous versions, so Windows is asked for the
//! copies themselves. Their device paths cannot be written as locations, so each copy is reached
//! through a folder link with an ordinary path. Both need an elevated process.

use chrono::{DateTime, NaiveDateTime, Utc};

/// One shadow copy: the device that holds it and when it was made.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
struct ShadowCopy {
    device: String,
    /// `2026.01.02-10.00.00`, UTC: the form `@GMT-` paths use.
    stamp: String,
    time: DateTime<Utc>,
}

/// Reads `device|stamp` lines; anything else is left out.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn parse(listing: &str) -> Vec<ShadowCopy> {
    listing
        .lines()
        .filter_map(|line| {
            let (device, stamp) = line.trim().split_once('|')?;
            let time = NaiveDateTime::parse_from_str(stamp, "%Y.%m.%d-%H.%M.%S").ok()?;
            device
                .starts_with(r"\\?\GLOBALROOT\Device\")
                .then(|| ShadowCopy {
                    device: device.to_owned(),
                    stamp: stamp.to_owned(),
                    time: time.and_utc(),
                })
        })
        .collect()
}

#[cfg(windows)]
pub(crate) use system::{release, versions};

#[cfg(windows)]
mod system {
    use std::{
        fs,
        os::windows::{fs::symlink_dir, process::CommandExt},
        path::{Path, PathBuf},
        process::Command,
        sync::LazyLock,
    };

    use super::{ShadowCopy, parse};
    use crate::snapshots::{SnapshotKind, SnapshotVersion, copy_at};

    /// Keeps the lookup from flashing a console window.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// This process's links. The name cannot be guessed, so nobody can plant a link there for an
    /// elevated process to follow.
    static LINKS: LazyLock<PathBuf> = LazyLock::new(|| {
        std::env::temp_dir().join(format!("procyon-shadows-{}", uuid::Uuid::new_v4().simple()))
    });

    /// The copies of `relative`, a path below the root of drive `letter`.
    pub(crate) fn versions(letter: char, relative: &Path) -> Vec<SnapshotVersion> {
        list(letter)
            .into_iter()
            .filter_map(|copy| {
                let root = link_to(&copy)?;
                copy_at(
                    SnapshotKind::ShadowCopy,
                    copy.stamp,
                    Some(copy.time),
                    root.join(relative),
                )
            })
            .collect()
    }

    /// Removes this process's links (never what they point at).
    pub(crate) fn release() {
        let Ok(entries) = fs::read_dir(LINKS.as_path()) else {
            return;
        };
        for entry in entries.flatten() {
            if let Err(error) = fs::remove_dir(entry.path()) {
                tracing::warn!(%error, "could not remove a shadow copy link");
            }
        }
        let _ = fs::remove_dir(LINKS.as_path());
    }

    /// Asks CIM, whose answer does not depend on the system's language. Empty for a process that
    /// is not elevated.
    fn list(letter: char) -> Vec<ShadowCopy> {
        if !letter.is_ascii_alphabetic() {
            return Vec::new();
        }
        let script = format!(
            "$ErrorActionPreference = 'Stop'; \
             $volume = (Get-CimInstance Win32_Volume -Filter \"DriveLetter='{letter}:'\").DeviceID; \
             Get-CimInstance Win32_ShadowCopy | Where-Object VolumeName -eq $volume | ForEach-Object {{ \
             $_.DeviceObject + '|' + $_.InstallDate.ToUniversalTime().ToString(\
             'yyyy.MM.dd-HH.mm.ss', [Globalization.CultureInfo]::InvariantCulture) }}"
        );
        // By full path: an elevated process must not run whatever `PATH` offers.
        let Some(system) = std::env::var_os("SystemRoot") else {
            return Vec::new();
        };
        let output = Command::new(
            PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        )
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
        match output {
            Ok(output) if output.status.success() => {
                parse(&String::from_utf8_lossy(&output.stdout))
            }
            Ok(output) => {
                tracing::debug!(
                    error = %String::from_utf8_lossy(&output.stderr),
                    "shadow copies could not be listed"
                );
                Vec::new()
            }
            Err(error) => {
                tracing::warn!(%error, "could not start PowerShell to list shadow copies");
                Vec::new()
            }
        }
    }

    /// The link to the root of `copy`, made on first use.
    fn link_to(copy: &ShadowCopy) -> Option<PathBuf> {
        let device = copy.device.rsplit('\\').next()?;
        let link = LINKS.join(format!("{}-{device}", copy.stamp));
        if fs::symlink_metadata(&link).is_ok() {
            return Some(link);
        }
        // The trailing separator makes the target the copy's root folder, not the device.
        let target = format!(r"{}\", copy.device);
        match fs::create_dir_all(LINKS.as_path()).and_then(|()| symlink_dir(target, &link)) {
            Ok(()) => Some(link),
            Err(error) => {
                tracing::warn!(%error, "could not link to a shadow copy");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_gives_each_copy_its_device_and_time() {
        let listing = "\u{feff}\r\n\
            \\\\?\\GLOBALROOT\\Device\\HarddiskVolumeShadowCopy1|2026.01.02-10.00.00\r\n\
            C:\\elsewhere|2026.01.02-10.00.00\r\n\
            \\\\?\\GLOBALROOT\\Device\\HarddiskVolumeShadowCopy2|yesterday\r\n";

        let copies = parse(listing);

        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(
            copies[0].device,
            r"\\?\GLOBALROOT\Device\HarddiskVolumeShadowCopy1"
        );
        assert_eq!(copies[0].stamp, "2026.01.02-10.00.00");
        assert_eq!(copies[0].time.to_rfc3339(), "2026-01-02T10:00:00+00:00");
    }
}
