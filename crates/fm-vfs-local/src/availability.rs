//! Cloud availability of local entries (task 0164), read from metadata only.
//!
//! macOS marks a cloud placeholder (an online-only File Provider or iCloud item) with the
//! `SF_DATALESS` BSD flag. Reading that flag comes from `lstat`, so listing a folder never
//! downloads content. Other platforms report no availability until their adapters exist.

use fm_domain::EntryAvailability;

/// macOS `SF_DATALESS`: the entry's content is not stored on this device.
pub(crate) const SF_DATALESS: u32 = 0x4000_0000;

/// Classifies an entry from its BSD flags (`st_flags`).
#[must_use]
pub(crate) fn availability_from_bsd_flags(flags: u32) -> EntryAvailability {
    if flags & SF_DATALESS != 0 {
        EntryAvailability::OnlineOnly
    } else {
        EntryAvailability::Local
    }
}

/// Availability of the entry whose metadata is `metadata`, or `None` where the platform adapter
/// does not report it yet.
#[cfg(target_os = "macos")]
#[must_use]
pub(crate) fn availability_of(metadata: &std::fs::Metadata) -> Option<EntryAvailability> {
    use std::os::macos::fs::MetadataExt;

    Some(availability_from_bsd_flags(metadata.st_flags()))
}

/// Availability of the entry whose metadata is `metadata`, or `None` where the platform adapter
/// does not report it yet.
#[cfg(not(target_os = "macos"))]
#[must_use]
pub(crate) fn availability_of(_metadata: &std::fs::Metadata) -> Option<EntryAvailability> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_local_file_reports_local_on_macos_and_no_availability_elsewhere() {
        let path =
            std::env::temp_dir().join(format!("procyon-availability-{}.txt", std::process::id()));
        std::fs::write(&path, b"local").expect("write temp file");
        let metadata = std::fs::symlink_metadata(&path).expect("stat temp file");
        let reported = availability_of(&metadata);
        std::fs::remove_file(&path).ok();

        #[cfg(target_os = "macos")]
        assert_eq!(reported, Some(EntryAvailability::Local));
        #[cfg(not(target_os = "macos"))]
        assert_eq!(reported, None);
    }

    #[test]
    fn entries_without_the_dataless_flag_are_local() {
        assert_eq!(availability_from_bsd_flags(0), EntryAvailability::Local);
    }

    #[test]
    fn dataless_entries_are_online_only_even_with_other_flags_set() {
        assert_eq!(
            availability_from_bsd_flags(SF_DATALESS),
            EntryAvailability::OnlineOnly
        );
        // UF_HIDDEN (0x8000) and SF_ARCHIVED (0x0001_0000) must not change the answer.
        assert_eq!(
            availability_from_bsd_flags(SF_DATALESS | 0x8000 | 0x0001_0000),
            EntryAvailability::OnlineOnly
        );
    }

    #[test]
    fn unrelated_flags_do_not_mark_an_entry_online_only() {
        assert_eq!(
            availability_from_bsd_flags(0x8000 | 0x0001_0000),
            EntryAvailability::Local
        );
    }
}
