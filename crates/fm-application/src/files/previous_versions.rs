//! Earlier copies of a file that the storage layer keeps (task 0534): maps the snapshot lookup
//! of the local provider to transport DTOs. Only local locations have sources so far; the other
//! sources (Time Machine, shadow copies, cloud versions) join this list as they land.

use crate::error::ApplicationError;
use fm_domain::Location;
use fm_transport_dto::{PreviousVersionDto, PreviousVersionSourceDto, PreviousVersionsResponseDto};
use fm_vfs_local::snapshots::{SnapshotKind, SnapshotVersion, snapshot_versions};

/// Lists the earlier copies of a local file or folder, newest snapshot first. Other providers
/// have none yet and answer an empty list.
pub(crate) async fn previous_versions(
    location: Location,
) -> Result<PreviousVersionsResponseDto, ApplicationError> {
    if location.provider_id.as_str() != "local" {
        return Ok(PreviousVersionsResponseDto::default());
    }
    let path = location
        .to_native_path()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    let found = tokio::task::spawn_blocking(move || snapshot_versions(&path))
        .await
        .map_err(|_| ApplicationError::Internal)?
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    Ok(PreviousVersionsResponseDto {
        versions: found.into_iter().filter_map(version_dto).collect(),
    })
}

fn version_dto(version: SnapshotVersion) -> Option<PreviousVersionDto> {
    let location = Location::from_native_path(&version.path).ok()?;
    Some(PreviousVersionDto {
        source: match version.kind {
            SnapshotKind::Zfs => PreviousVersionSourceDto::Zfs,
            SnapshotKind::Snapper => PreviousVersionSourceDto::Snapper,
            SnapshotKind::Btrfs => PreviousVersionSourceDto::Btrfs,
        },
        snapshot: version.snapshot,
        snapshot_time: version.snapshot_time,
        modified: version.modified,
        size: version.size,
        is_directory: version.is_directory,
        location: location.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn lists_zfs_copies_of_a_local_file_newest_first() {
        let root = tempfile::tempdir().expect("temp dir");
        for name in ["daily-1", "daily-2"] {
            let directory = root.path().join(".zfs/snapshot").join(name);
            std::fs::create_dir_all(&directory).expect("snapshot dir");
            std::fs::write(directory.join("a.txt"), name).expect("copy");
        }
        std::fs::write(root.path().join("a.txt"), "now").expect("file");
        let location = Location::from_native_path(&root.path().join("a.txt")).expect("location");

        let found = previous_versions(location).await.expect("versions");

        assert_eq!(found.versions.len(), 2);
        assert!(
            found
                .versions
                .iter()
                .all(|version| version.source == PreviousVersionSourceDto::Zfs)
        );
        assert!(found.versions.iter().all(|version| !version.is_directory));
    }

    #[tokio::test]
    async fn other_providers_have_no_versions_yet() {
        let location = Location::parse("sftp://host/a.txt").expect("location");
        let found = previous_versions(location).await.expect("versions");
        assert!(found.versions.is_empty());
    }
}
