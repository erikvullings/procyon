//! Cloud availability of local entries (task 0164), read from metadata only.
//!
//! Classification never reads content:
//! - macOS marks a cloud placeholder (File Provider or iCloud) with the `SF_DATALESS` BSD flag,
//!   visible to `lstat`.
//! - Windows marks one with the `OFFLINE` and `RECALL_ON_DATA_ACCESS` attributes.
//! - A file under the iCloud Drive container on macOS whose content is on this device can free its
//!   local copy, so it is `LocalEvictable`.

use std::path::Path;

use fm_domain::EntryAvailability;

/// macOS `SF_DATALESS`: the entry's content is not stored on this device.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const SF_DATALESS: u32 = 0x4000_0000;

/// Windows `FILE_ATTRIBUTE_OFFLINE`: the content is not available locally.
#[cfg_attr(not(windows), allow(dead_code))]
const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;

/// Windows `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`: reading the file recalls its content.
#[cfg_attr(not(windows), allow(dead_code))]
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

/// The iCloud Drive container, relative to the home directory.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const ICLOUD_DRIVE_RELATIVE: &str = "Library/Mobile Documents/com~apple~CloudDocs";

/// Classifies a macOS entry from its BSD flags and whether it lives under iCloud Drive.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// `is_downloading` is only consulted for an iCloud placeholder, so the iCloud query runs for
/// that case alone.
#[must_use]
pub(crate) fn classify_macos(
    flags: u32,
    in_icloud_drive: bool,
    is_downloading: impl FnOnce() -> bool,
) -> EntryAvailability {
    if flags & SF_DATALESS != 0 {
        if in_icloud_drive && is_downloading() {
            EntryAvailability::Downloading
        } else {
            EntryAvailability::OnlineOnly
        }
    } else if in_icloud_drive {
        EntryAvailability::LocalEvictable
    } else {
        EntryAvailability::Local
    }
}

/// Classifies a Windows entry from its file attributes.
#[cfg_attr(not(windows), allow(dead_code))]
#[must_use]
pub(crate) fn classify_windows_attributes(attributes: u32) -> EntryAvailability {
    if attributes & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) != 0 {
        EntryAvailability::OnlineOnly
    } else {
        EntryAvailability::Local
    }
}

/// Whether `path` is inside the iCloud Drive container of `home`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[must_use]
pub(crate) fn is_in_icloud_drive(path: &Path, home: Option<&Path>) -> bool {
    home.is_some_and(|home| path.starts_with(home.join(ICLOUD_DRIVE_RELATIVE)))
}

/// Availability of a file, or `None` where the platform does not report it. Directories are not
/// classified, since neither platform's placeholder state applies to them here.
#[cfg(target_os = "macos")]
#[must_use]
pub(crate) fn availability_of(
    path: &Path,
    metadata: &std::fs::Metadata,
) -> Option<EntryAvailability> {
    use std::os::macos::fs::MetadataExt;

    if metadata.is_dir() {
        return None;
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let in_icloud = is_in_icloud_drive(path, home.as_deref());
    Some(classify_macos(metadata.st_flags(), in_icloud, || {
        ubiquitous_item_is_downloading(path)
    }))
}

/// Whether iCloud reports `path` as currently downloading. Any failure (not an iCloud item,
/// unreadable key) answers `false`, which keeps the entry online-only.
///
/// The one Foundation call is `unsafe` in `objc2-foundation`; the workspace denies `unsafe_code`,
/// so this single read is the only exception, scoped to this function.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn ubiquitous_item_is_downloading(path: &Path) -> bool {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSNumber, NSString, NSURL, NSURLUbiquitousItemIsDownloadingKey};

    let Some(path) = path.to_str() else {
        return false;
    };
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let mut value: Option<Retained<AnyObject>> = None;
    // SAFETY: the key is a process-wide Foundation constant, and `value` is the out-parameter
    // Foundation fills for it.
    let key = unsafe { NSURLUbiquitousItemIsDownloadingKey };
    if unsafe { url.getResourceValue_forKey_error(&mut value, key) }.is_err() {
        return false;
    }
    value
        .and_then(|value| value.downcast::<NSNumber>().ok())
        .is_some_and(|flag| flag.as_bool())
}

/// Availability of a file, or `None` where the platform does not report it.
#[cfg(windows)]
#[must_use]
pub(crate) fn availability_of(
    _path: &Path,
    metadata: &std::fs::Metadata,
) -> Option<EntryAvailability> {
    use std::os::windows::fs::MetadataExt;

    if metadata.is_dir() {
        return None;
    }
    Some(classify_windows_attributes(metadata.file_attributes()))
}

/// Availability of a file, or `None` where the platform does not report it.
#[cfg(not(any(target_os = "macos", windows)))]
#[must_use]
pub(crate) fn availability_of(
    _path: &Path,
    _metadata: &std::fs::Metadata,
) -> Option<EntryAvailability> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn never_downloading() -> bool {
        false
    }

    #[test]
    fn a_plain_local_file_is_local_and_a_dataless_one_is_online_only() {
        assert_eq!(
            classify_macos(0, false, never_downloading),
            EntryAvailability::Local
        );
        assert_eq!(
            classify_macos(SF_DATALESS, false, never_downloading),
            EntryAvailability::OnlineOnly
        );
    }

    #[test]
    fn dataless_outside_icloud_is_online_only_even_when_flagged_downloading() {
        assert_eq!(
            classify_macos(SF_DATALESS | 0x8000 | 0x0001_0000, false, || true),
            EntryAvailability::OnlineOnly
        );
        assert_eq!(
            classify_macos(0x8000 | 0x0001_0000, false, never_downloading),
            EntryAvailability::Local
        );
    }

    #[test]
    fn a_local_icloud_file_can_free_its_local_copy() {
        assert_eq!(
            classify_macos(0, true, never_downloading),
            EntryAvailability::LocalEvictable
        );
    }

    #[test]
    fn an_icloud_placeholder_that_is_downloading_reports_downloading() {
        assert_eq!(
            classify_macos(SF_DATALESS, true, || true),
            EntryAvailability::Downloading
        );
        assert_eq!(
            classify_macos(SF_DATALESS, true, never_downloading),
            EntryAvailability::OnlineOnly
        );
    }

    #[test]
    fn the_downloading_probe_is_not_consulted_when_it_cannot_change_the_answer() {
        let probe = || -> bool { panic!("probe must not run for a local file") };
        assert_eq!(classify_macos(0, false, probe), EntryAvailability::Local);
        assert_eq!(
            classify_macos(0, true, probe),
            EntryAvailability::LocalEvictable
        );
    }

    #[test]
    fn only_paths_inside_the_icloud_drive_container_count_as_icloud() {
        let home = Path::new("/Users/someone");
        assert!(is_in_icloud_drive(
            Path::new("/Users/someone/Library/Mobile Documents/com~apple~CloudDocs/a.pdf"),
            Some(home)
        ));
        assert!(!is_in_icloud_drive(
            Path::new("/Users/someone/Library/CloudStorage/OneDrive-Personal/a.pdf"),
            Some(home)
        ));
        assert!(!is_in_icloud_drive(Path::new("/Users/someone/a.pdf"), None));
    }

    #[test]
    fn windows_offline_or_recall_attributes_mark_an_online_only_file() {
        assert_eq!(classify_windows_attributes(0), EntryAvailability::Local);
        assert_eq!(
            classify_windows_attributes(FILE_ATTRIBUTE_OFFLINE),
            EntryAvailability::OnlineOnly
        );
        assert_eq!(
            classify_windows_attributes(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | 0x20),
            EntryAvailability::OnlineOnly
        );
    }

    #[test]
    fn a_local_file_reports_local_on_macos_windows_and_nothing_elsewhere() {
        let path =
            std::env::temp_dir().join(format!("procyon-availability-{}.txt", std::process::id()));
        std::fs::write(&path, b"local").expect("write temp file");
        let metadata = std::fs::symlink_metadata(&path).expect("stat temp file");
        let reported = availability_of(&path, &metadata);
        std::fs::remove_file(&path).ok();

        #[cfg(any(target_os = "macos", windows))]
        assert_eq!(reported, Some(EntryAvailability::Local));
        #[cfg(not(any(target_os = "macos", windows)))]
        assert_eq!(reported, None);
    }
}
