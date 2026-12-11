//! Cloud availability and cloud provider of local entries (task 0164), read from metadata only.
//!
//! Classification never reads content:
//! - macOS marks a cloud placeholder (File Provider or iCloud) with the `SF_DATALESS` BSD flag,
//!   visible to `lstat`.
//! - Windows marks one with the `OFFLINE` and `RECALL_ON_DATA_ACCESS` attributes.
//! - A file under an iCloud Drive or OneDrive sync root whose content is on this device can free
//!   its local copy, so it is `LocalEvictable`.

use std::path::{Path, PathBuf};

use fm_domain::{CloudProvider, EntryAvailability};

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

/// The macOS directory holding File Provider sync roots, relative to the home directory. A
/// OneDrive root there is named `OneDrive-<account>`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const CLOUD_STORAGE_RELATIVE: &str = "Library/CloudStorage";

/// Classifies a macOS entry from its BSD flags and the cloud service that owns it. `is_downloading`
/// is only consulted for an iCloud placeholder, so the iCloud query runs for that case alone.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[must_use]
pub(crate) fn classify_macos(
    flags: u32,
    provider: Option<CloudProvider>,
    is_downloading: impl FnOnce() -> bool,
) -> EntryAvailability {
    if flags & SF_DATALESS != 0 {
        if provider == Some(CloudProvider::ICloud) && is_downloading() {
            EntryAvailability::Downloading
        } else {
            EntryAvailability::OnlineOnly
        }
    } else if provider.is_some() {
        EntryAvailability::LocalEvictable
    } else {
        EntryAvailability::Local
    }
}

/// Classifies a Windows entry from its file attributes and the cloud service that owns it.
#[cfg_attr(not(windows), allow(dead_code))]
#[must_use]
pub(crate) fn classify_windows_attributes(
    attributes: u32,
    provider: Option<CloudProvider>,
) -> EntryAvailability {
    if attributes & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) != 0 {
        EntryAvailability::OnlineOnly
    } else if provider.is_some() {
        EntryAvailability::LocalEvictable
    } else {
        EntryAvailability::Local
    }
}

/// The cloud service that owns `path` on macOS: iCloud Drive, or a `OneDrive-*` File Provider root.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[must_use]
pub(crate) fn macos_cloud_provider(path: &Path, home: Option<&Path>) -> Option<CloudProvider> {
    let home = home?;
    if path.starts_with(home.join(ICLOUD_DRIVE_RELATIVE)) {
        return Some(CloudProvider::ICloud);
    }
    let cloud_storage = home.join(CLOUD_STORAGE_RELATIVE);
    let rest = path.strip_prefix(&cloud_storage).ok()?;
    let root = rest.components().next()?.as_os_str().to_string_lossy();
    root.starts_with("OneDrive-")
        .then_some(CloudProvider::OneDrive)
}

/// The cloud service that owns `path` on Windows: a OneDrive account folder named by one of the
/// `OneDrive*` environment variables.
#[cfg_attr(not(windows), allow(dead_code))]
#[must_use]
pub(crate) fn windows_cloud_provider(
    path: &Path,
    onedrive_roots: &[PathBuf],
) -> Option<CloudProvider> {
    onedrive_roots
        .iter()
        .any(|root| path.starts_with(root))
        .then_some(CloudProvider::OneDrive)
}

/// The OneDrive account roots named by the environment, for [`windows_cloud_provider`].
#[cfg(windows)]
fn windows_onedrive_roots() -> Vec<PathBuf> {
    ["OneDrive", "OneDriveCommercial", "OneDriveConsumer"]
        .iter()
        .filter_map(|name| std::env::var_os(name))
        .map(PathBuf::from)
        .collect()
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
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let provider = macos_cloud_provider(path, home.as_deref());
    Some(classify_macos(metadata.st_flags(), provider, || {
        ubiquitous_item_is_downloading(path)
    }))
}

/// Availability of a file, or `None` where the platform does not report it.
#[cfg(windows)]
#[must_use]
pub(crate) fn availability_of(
    path: &Path,
    metadata: &std::fs::Metadata,
) -> Option<EntryAvailability> {
    use std::os::windows::fs::MetadataExt;

    if metadata.is_dir() {
        return None;
    }
    let provider = windows_cloud_provider(path, &windows_onedrive_roots());
    Some(classify_windows_attributes(
        metadata.file_attributes(),
        provider,
    ))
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

/// The cloud service that owns `path`, or `None` outside a recognised cloud root. Reported for
/// files and folders alike, since a folder's root decides where its files' actions go.
#[cfg(target_os = "macos")]
#[must_use]
pub(crate) fn cloud_provider_of(
    path: &Path,
    _metadata: &std::fs::Metadata,
) -> Option<CloudProvider> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    macos_cloud_provider(path, home.as_deref())
}

/// The cloud service that owns `path`, or `None` outside a recognised cloud root.
#[cfg(windows)]
#[must_use]
pub(crate) fn cloud_provider_of(
    path: &Path,
    _metadata: &std::fs::Metadata,
) -> Option<CloudProvider> {
    windows_cloud_provider(path, &windows_onedrive_roots())
}

/// The cloud service that owns `path`, or `None` where this platform has no cloud roots.
#[cfg(not(any(target_os = "macos", windows)))]
#[must_use]
pub(crate) fn cloud_provider_of(
    _path: &Path,
    _metadata: &std::fs::Metadata,
) -> Option<CloudProvider> {
    None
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

#[cfg(test)]
mod tests {
    use super::*;

    fn never_downloading() -> bool {
        false
    }

    #[test]
    fn a_plain_local_file_is_local_and_a_dataless_one_is_online_only() {
        assert_eq!(
            classify_macos(0, None, never_downloading),
            EntryAvailability::Local
        );
        assert_eq!(
            classify_macos(SF_DATALESS, None, never_downloading),
            EntryAvailability::OnlineOnly
        );
    }

    #[test]
    fn dataless_outside_a_cloud_root_is_online_only_even_when_flagged_downloading() {
        assert_eq!(
            classify_macos(SF_DATALESS | 0x8000 | 0x0001_0000, None, || true),
            EntryAvailability::OnlineOnly
        );
        assert_eq!(
            classify_macos(0x8000 | 0x0001_0000, None, never_downloading),
            EntryAvailability::Local
        );
    }

    #[test]
    fn a_local_file_in_a_cloud_root_can_free_its_local_copy() {
        assert_eq!(
            classify_macos(0, Some(CloudProvider::ICloud), never_downloading),
            EntryAvailability::LocalEvictable
        );
        assert_eq!(
            classify_macos(0, Some(CloudProvider::OneDrive), never_downloading),
            EntryAvailability::LocalEvictable
        );
    }

    #[test]
    fn an_icloud_placeholder_that_is_downloading_reports_downloading() {
        assert_eq!(
            classify_macos(SF_DATALESS, Some(CloudProvider::ICloud), || true),
            EntryAvailability::Downloading
        );
        assert_eq!(
            classify_macos(SF_DATALESS, Some(CloudProvider::ICloud), never_downloading),
            EntryAvailability::OnlineOnly
        );
    }

    #[test]
    fn a_onedrive_placeholder_is_online_only_and_never_probes_icloud() {
        let probe = || -> bool { panic!("only iCloud placeholders are probed") };
        assert_eq!(
            classify_macos(SF_DATALESS, Some(CloudProvider::OneDrive), probe),
            EntryAvailability::OnlineOnly
        );
    }

    #[test]
    fn the_downloading_probe_is_not_consulted_when_it_cannot_change_the_answer() {
        let probe = || -> bool { panic!("probe must not run for a local file") };
        assert_eq!(classify_macos(0, None, probe), EntryAvailability::Local);
        assert_eq!(
            classify_macos(0, Some(CloudProvider::ICloud), probe),
            EntryAvailability::LocalEvictable
        );
    }

    #[test]
    fn macos_cloud_roots_are_icloud_drive_and_onedrive_accounts_only() {
        let home = Path::new("/Users/someone");
        assert_eq!(
            macos_cloud_provider(
                Path::new("/Users/someone/Library/Mobile Documents/com~apple~CloudDocs/a.pdf"),
                Some(home)
            ),
            Some(CloudProvider::ICloud)
        );
        assert_eq!(
            macos_cloud_provider(
                Path::new("/Users/someone/Library/CloudStorage/OneDrive-Personal/Pictures/a.jpg"),
                Some(home)
            ),
            Some(CloudProvider::OneDrive)
        );
        assert_eq!(
            macos_cloud_provider(
                Path::new("/Users/someone/Library/CloudStorage/Dropbox/a.pdf"),
                Some(home)
            ),
            None
        );
        assert_eq!(
            macos_cloud_provider(Path::new("/Users/someone/a.pdf"), Some(home)),
            None
        );
        assert_eq!(
            macos_cloud_provider(
                Path::new("/Users/someone/Library/CloudStorage/OneDrive-X"),
                None
            ),
            None
        );
    }

    // Windows path syntax: only meaningful where `\\` separates components.
    #[cfg(windows)]
    #[test]
    fn windows_onedrive_roots_match_only_paths_inside_them() {
        let roots = [PathBuf::from(r"C:\Users\me\OneDrive")];
        assert_eq!(
            windows_cloud_provider(Path::new(r"C:\Users\me\OneDrive\photo.jpg"), &roots),
            Some(CloudProvider::OneDrive)
        );
        assert_eq!(
            windows_cloud_provider(Path::new(r"C:\Users\me\Documents\a.txt"), &roots),
            None
        );
    }

    #[test]
    fn windows_offline_or_recall_attributes_mark_an_online_only_file() {
        assert_eq!(
            classify_windows_attributes(0, None),
            EntryAvailability::Local
        );
        assert_eq!(
            classify_windows_attributes(FILE_ATTRIBUTE_OFFLINE, None),
            EntryAvailability::OnlineOnly
        );
        assert_eq!(
            classify_windows_attributes(
                FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | 0x20,
                Some(CloudProvider::OneDrive)
            ),
            EntryAvailability::OnlineOnly
        );
        assert_eq!(
            classify_windows_attributes(0, Some(CloudProvider::OneDrive)),
            EntryAvailability::LocalEvictable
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
