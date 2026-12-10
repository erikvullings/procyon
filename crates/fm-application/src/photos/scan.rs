//! Reading a folder listing as photos and sidecars (task 0425).
//!
//! Sidecars are found in the listing the walk already has: no extra request per photo. The result
//! does not depend on the order of the listing, so a sidecar listed before or after its photo, or
//! on a later page, is matched the same.

use std::collections::HashMap;

use fm_domain::{EntryKind, EntrySummary, Location};
use fm_vfs::EntryRevision;

use super::model::PhotoChangeKey;

/// Extensions treated as photos: everything the grid thumbnails decode, plus common camera
/// formats (decoded through their embedded JPEG preview).
const PHOTO_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "tif", "tiff", "heic", "heif", "avif", "dng", "cr2",
    "cr3", "nef", "nrw", "arw", "orf", "rw2", "raf", "pef", "srw",
];

/// Whether `name` is a photo by its extension (case-insensitive).
#[must_use]
pub fn is_photo_name(name: &str) -> bool {
    extension(name).is_some_and(|extension| PHOTO_EXTENSIONS.contains(&extension.as_str()))
}

fn extension(name: &str) -> Option<String> {
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| extension.to_ascii_lowercase())
}

/// A photo found in a listing.
#[derive(Debug, Clone)]
pub(crate) struct ListedPhoto {
    /// The photo.
    pub location: Location,
    /// Its sidecar, if one is listed.
    pub sidecar: Option<Location>,
    /// The change key of photo and sidecar.
    pub key: PhotoChangeKey,
    /// Modification time in milliseconds since the epoch; 0 when the listing has none.
    pub modified_at_ms: i64,
    /// Size in bytes, when the listing has one.
    pub size_bytes: Option<u64>,
}

/// Matches photos with sidecars in the whole listing of one folder. `revisions` are the
/// provider-native revisions of the folder's entries when the provider has them; photos are
/// returned sorted by name.
#[must_use]
pub(crate) fn match_photos(
    entries: &[EntrySummary],
    revisions: &[EntryRevision],
) -> Vec<ListedPhoto> {
    let revision_by_name: HashMap<&str, &str> = revisions
        .iter()
        .map(|revision| (revision.name.as_str(), revision.revision.as_str()))
        .collect();
    let files: Vec<&EntrySummary> = entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File)
        .collect();
    let by_lowercase_name: HashMap<String, &EntrySummary> = files
        .iter()
        .map(|entry| (entry.name.to_ascii_lowercase(), *entry))
        .collect();
    let key_of =
        |entry: &EntrySummary| entry_key(entry, revision_by_name.get(entry.name.as_str()).copied());

    let mut photos: Vec<ListedPhoto> = files
        .iter()
        .filter(|entry| is_photo_name(&entry.name))
        .map(|entry| {
            let sidecar = find_sidecar(&entry.name, &by_lowercase_name);
            ListedPhoto {
                location: entry.location.clone(),
                key: PhotoChangeKey {
                    photo: key_of(entry),
                    sidecar: sidecar.map(&key_of),
                },
                sidecar: sidecar.map(|sidecar| sidecar.location.clone()),
                modified_at_ms: entry.modified_at.map_or(0, |time| time.timestamp_millis()),
                size_bytes: entry.size,
            }
        })
        .collect();
    photos.sort_by(|a, b| a.location.uri.cmp(&b.location.uri));
    photos
}

/// `photo.jpg.xmp` wins over `photo.xmp` when both exist.
fn find_sidecar<'a>(
    photo_name: &str,
    by_lowercase_name: &HashMap<String, &'a EntrySummary>,
) -> Option<&'a EntrySummary> {
    let lowercase = photo_name.to_ascii_lowercase();
    let stem = lowercase
        .rsplit_once('.')
        .map_or(lowercase.as_str(), |(stem, _)| stem);
    by_lowercase_name
        .get(&format!("{lowercase}.xmp"))
        .or_else(|| by_lowercase_name.get(&format!("{stem}.xmp")))
        .copied()
}

/// The change key of one entry: the provider revision, else size and modification time.
fn entry_key(entry: &EntrySummary, revision: Option<&str>) -> String {
    match revision {
        Some(revision) => format!("rev:{revision}"),
        None => format!(
            "stat:{}:{}",
            entry
                .size
                .map_or_else(|| "?".to_owned(), |size| size.to_string()),
            entry.modified_at.map_or_else(
                || "?".to_owned(),
                |time| time.timestamp_millis().to_string()
            )
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photos::test_support::{listed_file, local};

    fn folder() -> Location {
        let dir = tempfile::tempdir().expect("temp dir");
        local(&dir.path().join("album"))
    }

    fn names(photos: &[ListedPhoto]) -> Vec<String> {
        photos
            .iter()
            .map(|photo| {
                photo
                    .location
                    .uri
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }

    fn sidecar_name(photo: &ListedPhoto) -> Option<String> {
        photo.sidecar.as_ref().map(|sidecar| {
            sidecar
                .uri
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_owned()
        })
    }

    #[test]
    fn a_sidecar_is_matched_whether_it_is_listed_before_or_after_its_photo() {
        let folder = folder();
        let before = [
            listed_file(&folder, "a.jpg.xmp", 5, 1),
            listed_file(&folder, "a.jpg", 100, 1),
        ];
        let after = [
            listed_file(&folder, "a.jpg", 100, 1),
            listed_file(&folder, "a.jpg.xmp", 5, 1),
        ];

        for entries in [&before[..], &after[..]] {
            let photos = match_photos(entries, &[]);
            assert_eq!(photos.len(), 1);
            assert_eq!(sidecar_name(&photos[0]).as_deref(), Some("a.jpg.xmp"));
        }
    }

    #[test]
    fn photo_jpg_xmp_wins_over_photo_xmp_when_both_exist() {
        let folder = folder();
        let entries = [
            listed_file(&folder, "photo.xmp", 5, 1),
            listed_file(&folder, "photo.jpg", 100, 1),
            listed_file(&folder, "photo.jpg.xmp", 6, 1),
        ];

        let photos = match_photos(&entries, &[]);

        assert_eq!(names(&photos), ["photo.jpg"]);
        assert_eq!(sidecar_name(&photos[0]).as_deref(), Some("photo.jpg.xmp"));
    }

    #[test]
    fn photo_xmp_is_used_when_there_is_no_photo_jpg_xmp_and_matching_ignores_case() {
        let folder = folder();
        let entries = [
            listed_file(&folder, "IMG_1.JPG", 100, 1),
            listed_file(&folder, "img_1.XMP", 5, 1),
            listed_file(&folder, "lonely.xmp", 5, 1),
            listed_file(&folder, "notes.txt", 5, 1),
        ];

        let photos = match_photos(&entries, &[]);

        assert_eq!(names(&photos), ["IMG_1.JPG"]);
        assert_eq!(sidecar_name(&photos[0]).as_deref(), Some("img_1.XMP"));
    }

    #[test]
    fn photos_are_returned_sorted_whatever_the_listing_order() {
        let folder = folder();
        let entries = [
            listed_file(&folder, "c.png", 1, 1),
            listed_file(&folder, "a.cr2", 1, 1),
            listed_file(&folder, "b.heic", 1, 1),
        ];

        assert_eq!(
            names(&match_photos(&entries, &[])),
            ["a.cr2", "b.heic", "c.png"]
        );
    }

    #[test]
    fn the_key_is_size_and_mtime_and_includes_the_sidecars_key() {
        let folder = folder();
        let first = [
            listed_file(&folder, "a.jpg", 100, 10),
            listed_file(&folder, "a.jpg.xmp", 5, 10),
        ];
        let sidecar_touched = [
            listed_file(&folder, "a.jpg", 100, 10),
            listed_file(&folder, "a.jpg.xmp", 5, 11),
        ];
        let photo_touched = [
            listed_file(&folder, "a.jpg", 100, 12),
            listed_file(&folder, "a.jpg.xmp", 5, 10),
        ];

        let key = |entries: &[EntrySummary]| match_photos(entries, &[]).remove(0).key;

        assert_eq!(key(&first), key(&first));
        assert_eq!(key(&first).photo, key(&sidecar_touched).photo);
        assert_ne!(key(&first).sidecar, key(&sidecar_touched).sidecar);
        assert_ne!(key(&first).photo, key(&photo_touched).photo);
    }

    #[test]
    fn a_provider_revision_replaces_size_and_mtime_in_the_key() {
        let folder = folder();
        let entries = [listed_file(&folder, "a.jpg", 100, 10)];
        let revisions = |revision: &str| {
            [EntryRevision {
                name: "a.jpg".to_owned(),
                revision: revision.to_owned(),
            }]
        };

        let first = match_photos(&entries, &revisions("id1:c1"))
            .remove(0)
            .key
            .photo;
        let second = match_photos(&entries, &revisions("id1:c2"))
            .remove(0)
            .key
            .photo;

        assert_eq!(first, "rev:id1:c1");
        assert_ne!(first, second);
    }

    #[test]
    fn directories_and_non_photo_files_are_not_photos() {
        assert!(is_photo_name("a.JPG"));
        assert!(is_photo_name("raw.NEF"));
        assert!(!is_photo_name("a.xmp"));
        assert!(!is_photo_name(".jpg"));
        assert!(!is_photo_name("readme"));
    }
}
