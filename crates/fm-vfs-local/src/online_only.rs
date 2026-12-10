//! Cloud placeholders: files whose contents live only in the cloud until something reads them.
//!
//! macOS marks them (iCloud Drive and File Provider extensions such as OneDrive and Dropbox) with
//! the `SF_DATALESS` BSD flag. Windows marks Cloud Files placeholders (OneDrive Files On-Demand,
//! Dropbox, iCloud for Windows) with the recall attributes, and legacy offline storage with
//! `FILE_ATTRIBUTE_OFFLINE`. Linux has no such convention.

use std::fs::Metadata;

/// macOS `SF_DATALESS`: the contents must be fetched before they can be read.
const SF_DATALESS: u32 = 0x4000_0000;

/// Windows `FILE_ATTRIBUTE_OFFLINE`: the data was moved to offline storage.
const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
/// Windows `FILE_ATTRIBUTE_RECALL_ON_OPEN`: opening the entry fetches it (directories mostly).
const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
/// Windows `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`: reading the data fetches it.
const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

/// Whether reading the entry described by `metadata` would first download it.
pub(crate) fn is_online_only(metadata: &Metadata) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        bsd_flags_are_online_only(metadata.st_flags())
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        windows_attributes_are_online_only(metadata.file_attributes())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = metadata;
        false
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn bsd_flags_are_online_only(flags: u32) -> bool {
    flags & SF_DATALESS != 0
}

#[cfg_attr(not(windows), allow(dead_code))]
fn windows_attributes_are_online_only(attributes: u32) -> bool {
    attributes
        & (FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
        != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dataless_file_on_macos_is_online_only() {
        assert!(bsd_flags_are_online_only(SF_DATALESS));
        assert!(bsd_flags_are_online_only(SF_DATALESS | 0x8000));
        assert!(!bsd_flags_are_online_only(0));
        // UF_HIDDEN alone says nothing about where the contents are.
        assert!(!bsd_flags_are_online_only(0x8000));
    }

    #[test]
    fn a_windows_cloud_placeholder_is_online_only() {
        // OneDrive "available when online": a sparse, recall-on-data-access file.
        assert!(windows_attributes_are_online_only(0x0040_0220));
        assert!(windows_attributes_are_online_only(
            FILE_ATTRIBUTE_RECALL_ON_OPEN
        ));
        assert!(windows_attributes_are_online_only(FILE_ATTRIBUTE_OFFLINE));
        // "Always keep on this device": pinned (0x0008_0000) and archive, nothing to recall.
        assert!(!windows_attributes_are_online_only(0x0008_0020));
        assert!(!windows_attributes_are_online_only(0x0000_0020));
    }

    #[test]
    fn an_ordinary_local_file_is_not_online_only() {
        let file = tempfile::NamedTempFile::new().expect("temporary file");
        let metadata = std::fs::symlink_metadata(file.path()).expect("metadata");
        assert!(!is_online_only(&metadata));
    }
}
