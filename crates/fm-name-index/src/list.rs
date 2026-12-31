//! One folder's entries, as the platform lists them fastest.

use std::io;
use std::path::Path;

use crate::IndexedKind;

/// One listed entry.
pub(crate) struct Found {
    pub(crate) name: String,
    pub(crate) kind: IndexedKind,
    pub(crate) size: u64,
    /// Nanoseconds since 1970.
    pub(crate) modified: i64,
    /// A folder whose contents must not be listed: another file system is mounted there, or it
    /// is only in the cloud and listing it would download it.
    pub(crate) closed: bool,
}

/// What a folder holds.
pub(crate) struct Listing {
    pub(crate) found: Vec<Found>,
    /// Unset when something could not be listed or named, so a walk may find more.
    pub(crate) complete: bool,
}

/// Lists `directory`. A name that is not text is left out and the listing marked incomplete.
#[cfg(target_os = "macos")]
pub(crate) fn list(directory: &Path) -> io::Result<Listing> {
    use fm_vfs_local::bulk_listing::{BulkEntryKind, list_directory_bulk};
    /// `SF_DATALESS`.
    const DATALESS: u32 = 0x4000_0000;

    let listing = list_directory_bulk(directory)?;
    let mut found = Vec::with_capacity(listing.entries.len());
    let mut complete = listing
        .failures
        .iter()
        .all(|failure| *failure == io::ErrorKind::PermissionDenied);
    for entry in listing.entries {
        let Ok(name) = entry.name.into_string() else {
            complete = false;
            continue;
        };
        match entry.attributes {
            Some(attributes) => found.push(Found {
                kind: match attributes.kind {
                    BulkEntryKind::Directory => IndexedKind::Directory,
                    BulkEntryKind::Symlink => IndexedKind::Link,
                    BulkEntryKind::Other => IndexedKind::File,
                },
                size: attributes.logical_bytes,
                modified: attributes.modified_ns,
                closed: attributes.mount_point || attributes.bsd_flags & DATALESS != 0,
                name,
            }),
            None => {
                if let Ok(metadata) = std::fs::symlink_metadata(directory.join(&name)) {
                    found.push(from_metadata(name, &metadata, false));
                }
            }
        }
    }
    Ok(Listing { found, complete })
}

/// Lists `directory`. A name that is not text is left out and the listing marked incomplete.
#[cfg(not(target_os = "macos"))]
pub(crate) fn list(directory: &Path) -> io::Result<Listing> {
    #[cfg(unix)]
    let device = {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::symlink_metadata(directory)?.dev()
    };
    let mut found = Vec::new();
    let mut complete = true;
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let (Ok(name), Ok(metadata)) = (entry.file_name().into_string(), entry.metadata()) else {
            complete = false;
            continue;
        };
        #[cfg(unix)]
        let closed = {
            use std::os::unix::fs::MetadataExt as _;
            metadata.dev() != device
        };
        #[cfg(windows)]
        let closed = {
            use std::os::windows::fs::MetadataExt as _;
            /// `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`: listing it would download it.
            const CLOUD_ONLY: u32 = 0x0040_0000;
            metadata.file_attributes() & CLOUD_ONLY != 0
        };
        #[cfg(not(any(unix, windows)))]
        let closed = false;
        found.push(from_metadata(name, &metadata, closed));
    }
    Ok(Listing { found, complete })
}

fn from_metadata(name: String, metadata: &std::fs::Metadata, closed: bool) -> Found {
    Found {
        name,
        kind: if metadata.is_symlink() {
            IndexedKind::Link
        } else if metadata.is_dir() {
            IndexedKind::Directory
        } else {
            IndexedKind::File
        },
        size: metadata.len(),
        modified: modified_of(metadata),
        closed,
    }
}

/// The modified time in nanoseconds since 1970, or `0` when there is none.
pub(crate) fn modified_of(metadata: &std::fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|age| i64::try_from(age.as_nanos()).ok())
        .unwrap_or(0)
}
