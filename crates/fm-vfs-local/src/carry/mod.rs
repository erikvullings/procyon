//! What a streamed copy does not carry, put back on the published entry (task 0494).
//!
//! Extended attributes (Finder tags, quarantine, Linux POSIX ACLs), the creation time on macOS
//! and Windows, macOS access control lists, and on Windows the alternate data streams and
//! explicit access control entries. Linux cannot set a creation time. Nothing here fails a copy:
//! whatever is refused is returned as a [`MetadataLoss`].
//!
//! The platform calls that have no safe wrapper are confined to the `macos_acl`,
//! `windows_acl` and `windows_streams` modules.

use std::path::Path;

use fm_vfs::{CarryOptions, MetadataLoss};

#[cfg(target_os = "macos")]
mod macos_acl;
#[cfg(windows)]
mod windows_acl;
#[cfg(windows)]
mod windows_streams;
#[cfg(windows)]
pub(crate) use windows_streams::strip_extra as strip_extra_streams;

fn loss(item: impl Into<String>, reason: &std::io::Error) -> MetadataLoss {
    MetadataLoss {
        item: item.into(),
        reason: reason.to_string(),
    }
}

/// Carries `source`'s metadata onto `destination`, a published copy of it. A link on either
/// side is left alone.
pub(crate) fn carry(source: &Path, destination: &Path, options: CarryOptions) -> Vec<MetadataLoss> {
    let mut losses = Vec::new();
    if std::fs::symlink_metadata(destination).is_ok_and(|found| found.file_type().is_symlink()) {
        return losses;
    }
    // Everything below goes to this handle (or refuses links itself), so a link put in the
    // copy's place meanwhile is not written through.
    let opened = std::fs::metadata(source).and_then(|source| {
        let copy = crate::open_for_metadata(destination)?;
        let found = copy.metadata()?;
        Ok((source, copy, found))
    });
    let (source_metadata, copy, copy_metadata) = match opened {
        Ok(opened) => opened,
        Err(error) => return vec![loss("metadata", &error)],
    };
    // A read-only copy refuses attributes and streams: open it up and close it again.
    let restore = lift_read_only(&copy, &copy_metadata);
    #[cfg(unix)]
    losses.extend(
        crate::extended_attributes::complete_extended_attributes(source, &copy)
            .into_iter()
            .map(|skipped| loss(format!("attribute {}", skipped.name), &skipped.error)),
    );
    #[cfg(windows)]
    losses.extend(windows_streams::copy(
        source,
        destination,
        options.alternate_streams,
    ));
    // After the streams: writing one moves the file's times.
    losses.extend(carry_times(&copy, &source_metadata));
    if let Some(permissions) = restore
        && let Err(error) = copy.set_permissions(permissions)
    {
        losses.push(loss("permissions", &error));
    }
    // Last: an access control list may forbid any of the above.
    #[cfg(target_os = "macos")]
    if let Err(error) = std::fs::File::open(source).and_then(|from| macos_acl::copy(&from, &copy)) {
        losses.push(loss("access control list", &error));
    }
    #[cfg(windows)]
    if options.access_control
        && let Err(error) = windows_acl::copy(source, destination)
    {
        losses.push(loss("access control list", &error));
    }
    #[cfg(not(windows))]
    let _ = options;
    losses
}

/// Makes the copy writable by its owner, returning the permissions to put back.
fn lift_read_only(
    copy: &std::fs::File,
    metadata: &std::fs::Metadata,
) -> Option<std::fs::Permissions> {
    let original = metadata.permissions();
    let mut writable = original.clone();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if original.mode() & 0o200 != 0 {
            return None;
        }
        writable.set_mode(original.mode() | 0o200);
    }
    #[cfg(not(unix))]
    {
        if !original.readonly() {
            return None;
        }
        #[allow(clippy::permissions_set_readonly_false)]
        writable.set_readonly(false);
    }
    copy.set_permissions(writable).is_ok().then_some(original)
}

/// The creation time, and the modification time the streams above may have moved.
#[cfg(any(target_os = "macos", windows))]
fn carry_times(copy: &std::fs::File, source: &std::fs::Metadata) -> Option<MetadataLoss> {
    #[cfg(target_os = "macos")]
    use std::os::macos::fs::FileTimesExt as _;
    #[cfg(windows)]
    use std::os::windows::fs::FileTimesExt as _;

    // A filesystem without creation times has none to offer.
    let created = source.created().ok()?;
    let set = || -> std::io::Result<()> {
        let mut times = std::fs::FileTimes::new().set_created(created);
        if let Ok(modified) = source.modified() {
            times = times.set_modified(modified);
        }
        copy.set_times(times)
    };
    set().err().map(|error| loss("creation time", &error))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn carry_times(_copy: &std::fs::File, _source: &std::fs::Metadata) -> Option<MetadataLoss> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let root = tempfile::tempdir().expect("temp dir");
        let source = root.path().join("source");
        let copy = root.path().join("copy");
        std::fs::write(&source, b"x").expect("source");
        std::fs::write(&copy, b"x").expect("copy");
        (root, source, copy)
    }

    #[test]
    fn a_plain_file_loses_nothing() {
        let (_root, source, copy) = pair();
        assert_eq!(carry(&source, &copy, CarryOptions::default()), Vec::new());
    }

    #[test]
    fn a_missing_copy_is_reported_not_fatal() {
        let (root, source, _) = pair();
        let losses = carry(
            &source,
            &root.path().join("missing"),
            CarryOptions::default(),
        );
        assert_eq!(losses.len(), 1, "{losses:?}");
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn the_creation_time_follows_the_copy() {
        #[cfg(target_os = "macos")]
        use std::os::macos::fs::FileTimesExt as _;
        #[cfg(windows)]
        use std::os::windows::fs::FileTimesExt as _;
        let (root, source, copy) = pair();
        let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let folder = root.path().join("folder");
        let folder_copy = root.path().join("folder copy");
        std::fs::create_dir(&folder).expect("folder");
        std::fs::create_dir(&folder_copy).expect("folder copy");
        for path in [&source, &folder] {
            crate::open_for_metadata(path)
                .and_then(|file| file.set_times(std::fs::FileTimes::new().set_created(long_ago)))
                .expect("source creation time");
        }

        for (from, to) in [(&source, &copy), (&folder, &folder_copy)] {
            assert_eq!(carry(from, to, CarryOptions::default()), Vec::new());
            let created = std::fs::metadata(to)
                .expect("meta")
                .created()
                .expect("created");
            assert_eq!(created, long_ago);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_copy_still_receives_attributes_and_stays_read_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let (_root, source, copy) = pair();
        if xattr::set(&source, "user.procyon.tag", b"red").is_err() {
            return; // This filesystem has no attributes.
        }
        std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o400)).expect("mode");

        assert_eq!(carry(&source, &copy, CarryOptions::default()), Vec::new());

        assert_eq!(
            xattr::get(&copy, "user.procyon.tag")
                .expect("get")
                .as_deref(),
            Some(&b"red"[..])
        );
        let mode = std::fs::metadata(&copy).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o400);
    }

    #[cfg(target_os = "macos")]
    fn access_list(path: &Path) -> String {
        let listed = std::process::Command::new("/bin/ls")
            .arg("-lde")
            .arg(path)
            .output()
            .expect("ls");
        String::from_utf8_lossy(&listed.stdout)
            .lines()
            .skip(1)
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_access_control_list_follows_the_copy() {
        let (_root, source, copy) = pair();
        assert_eq!(carry(&source, &copy, CarryOptions::default()), Vec::new());
        assert_eq!(access_list(&copy), "", "nothing to carry adds nothing");

        let added = std::process::Command::new("/bin/chmod")
            .args(["+a", "everyone allow readattr"])
            .arg(&source)
            .status()
            .expect("chmod");
        assert!(added.success());

        assert_eq!(carry(&source, &copy, CarryOptions::default()), Vec::new());
        assert!(
            access_list(&copy).contains("everyone allow readattr"),
            "{}",
            access_list(&copy)
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_mark_of_the_web_always_follows_and_other_streams_on_request() {
        let stream = |path: &Path, name: &str| {
            let mut full = path.as_os_str().to_owned();
            full.push(format!(":{name}"));
            std::path::PathBuf::from(full)
        };
        for all in [false, true] {
            let (_root, source, copy) = pair();
            std::fs::write(stream(&source, "Zone.Identifier"), b"[ZoneTransfer]").expect("zone");
            std::fs::write(stream(&source, "notes"), b"mine").expect("notes");
            let modified = std::fs::metadata(&source).expect("meta").modified().ok();
            let options = CarryOptions {
                alternate_streams: all,
                access_control: false,
            };

            assert_eq!(carry(&source, &copy, options), Vec::new());

            assert!(std::fs::read(stream(&copy, "Zone.Identifier")).is_ok());
            assert_eq!(std::fs::read(stream(&copy, "notes")).is_ok(), all);
            assert_eq!(
                std::fs::metadata(&copy).expect("meta").modified().ok(),
                modified
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn explicit_access_entries_follow_on_request_only() {
        let icacls = |arguments: &[&std::ffi::OsStr]| {
            let output = std::process::Command::new("icacls")
                .args(arguments)
                .output()
                .expect("icacls");
            assert!(output.status.success());
            String::from_utf8_lossy(&output.stdout).into_owned()
        };
        // S-1-1-0 is Everyone, whatever the system's language calls it.
        for wanted in [false, true] {
            let (_root, source, copy) = pair();
            // A temporary folder can hand out entries that are not marked as inherited (a
            // hosted runner's does), which would count as the file's own.
            for file in [&source, &copy] {
                icacls(&[file.as_os_str(), "/reset".as_ref()]);
            }
            let before = icacls(&[copy.as_os_str()]).lines().count();
            icacls(&[
                source.as_os_str(),
                "/grant".as_ref(),
                "*S-1-1-0:(R)".as_ref(),
            ]);
            let options = CarryOptions {
                alternate_streams: false,
                access_control: wanted,
            };

            assert_eq!(carry(&source, &copy, options), Vec::new());

            let after = icacls(&[copy.as_os_str()]);
            assert_eq!(
                after.lines().count(),
                before + usize::from(wanted),
                "source:\n{}\ncopy:\n{after}",
                icacls(&[source.as_os_str()])
            );
        }
    }
}
