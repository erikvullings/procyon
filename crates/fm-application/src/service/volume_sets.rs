//! Folds split and multi-volume archive sets into one listing entry (task 0448).
//!
//! The parts of a set (`.002`, `.z01`, `.part2.rar`, `.r00`, ...) are left out of a local
//! directory listing; the entry that stands for the set (see [`fm_archive::listing_role`]) shows the
//! combined size of all parts and the newest modification time.

use fm_domain::{DirectorySnapshot, EntryKind, EntrySummary};

/// Folds the volume sets of a local snapshot, adjusting the known entry counts.
pub(super) async fn fold_volume_sets(mut snapshot: DirectorySnapshot) -> DirectorySnapshot {
    if snapshot.location.provider_id.as_str() != "local" {
        return snapshot;
    }
    let entries = std::mem::take(&mut snapshot.entries);
    let before = entries.len();
    match tokio::task::spawn_blocking(move || fold_entries(entries)).await {
        Ok(entries) => {
            let removed = (before - entries.len()) as u64;
            snapshot.entries = entries;
            snapshot.total_known_entries = snapshot
                .total_known_entries
                .map(|count| count.saturating_sub(removed));
            snapshot.total_known_file_count = snapshot
                .total_known_file_count
                .map(|count| count.saturating_sub(removed));
        }
        Err(_) => {
            // Only a panic in the blocking task lands here; the listing is then unusable anyway.
        }
    }
    snapshot
}

fn fold_entries(entries: Vec<EntrySummary>) -> Vec<EntrySummary> {
    entries
        .into_iter()
        .filter_map(|mut entry| {
            if entry.kind != EntryKind::File {
                return Some(entry);
            }
            let Ok(path) = entry.location.to_native_path() else {
                return Some(entry);
            };
            match fm_archive::listing_role(&path) {
                fm_archive::ListingRole::Standalone => Some(entry),
                fm_archive::ListingRole::Folded => None,
                fm_archive::ListingRole::Leader { parts } => {
                    let mut size = 0_u64;
                    let mut newest = entry.modified_at;
                    for part in &parts {
                        let Ok(metadata) = std::fs::metadata(part) else {
                            continue;
                        };
                        size = size.saturating_add(metadata.len());
                        if let Ok(modified) = metadata.modified() {
                            let modified = chrono::DateTime::<chrono::Utc>::from(modified);
                            newest = Some(newest.map_or(modified, |known| known.max(modified)));
                        }
                    }
                    entry.size = Some(size);
                    entry.modified_at = newest;
                    Some(entry)
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_domain::Location;

    fn entry_for(path: &std::path::Path) -> EntrySummary {
        let location = Location::from_native_path(path).expect("absolute path");
        let metadata = std::fs::metadata(path).expect("metadata");
        EntrySummary {
            id: fm_domain::EntryId::new(),
            name: path
                .file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned(),
            location,
            kind: EntryKind::File,
            size: Some(metadata.len()),
            modified_at: None,
            created_at: None,
            hidden: false,
            read_only: false,
            extension: path.extension().map(|e| e.to_string_lossy().into_owned()),
            mime_type: None,
            icon_key: None,
            metadata_revision: 0,
            git_status: None,
            availability: None,
            cloud_provider: None,
        }
    }

    #[test]
    fn parts_fold_into_the_first_part_with_the_summed_size() {
        let dir = tempfile::tempdir().expect("temp dir");
        let mut paths = Vec::new();
        for (index, size) in [10_usize, 20, 5].into_iter().enumerate() {
            let path = dir.path().join(format!("data.7z.{:03}", index + 1));
            std::fs::write(&path, vec![0_u8; size]).expect("write part");
            paths.push(path);
        }
        let plain = dir.path().join("notes.txt");
        std::fs::write(&plain, b"hi").expect("write plain");
        let mut all: Vec<_> = paths.iter().map(|path| entry_for(path)).collect();
        all.push(entry_for(&plain));

        let folded = fold_entries(all);

        let names: Vec<_> = folded.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["data.7z.001", "notes.txt"]);
        assert_eq!(folded[0].size, Some(35));
        assert!(folded[0].modified_at.is_some());
        assert_eq!(folded[1].size, Some(2));
    }

    #[test]
    fn a_set_with_a_missing_part_stays_visible() {
        let dir = tempfile::tempdir().expect("temp dir");
        let first = dir.path().join("data.7z.001");
        let third = dir.path().join("data.7z.003");
        std::fs::write(&first, b"a").expect("write");
        std::fs::write(&third, b"c").expect("write");
        let folded = fold_entries(vec![entry_for(&first), entry_for(&third)]);
        assert_eq!(folded.len(), 2);
    }
}
