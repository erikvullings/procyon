//! Earlier copies of a file that the storage layer keeps (task 0534): maps the snapshot lookup
//! of the local provider to transport DTOs, and the version history a provider keeps (OneDrive,
//! task 0507) for the other locations. The remaining sources (Time Machine, shadow copies) join
//! this list as they land.

use crate::error::ApplicationError;
use fm_domain::Location;
use fm_transport_dto::{PreviousVersionDto, PreviousVersionSourceDto, PreviousVersionsResponseDto};
use fm_vfs::{FileVersion, ProviderRegistry, WriteOptions};
use fm_vfs_local::snapshots::{SnapshotKind, SnapshotVersion, snapshot_versions};
use tokio_util::sync::CancellationToken;

/// Lists the earlier copies of a file or folder, newest first: storage snapshots for a local
/// location, the provider's own history for any other that keeps one.
pub(crate) async fn previous_versions(
    providers: &ProviderRegistry,
    location: Location,
) -> Result<PreviousVersionsResponseDto, ApplicationError> {
    if location.provider_id.as_str() != "local" {
        return cloud_versions(providers, location).await;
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

/// The provider's version history of `location`, empty when it keeps none.
async fn cloud_versions(
    providers: &ProviderRegistry,
    location: Location,
) -> Result<PreviousVersionsResponseDto, ApplicationError> {
    let Ok(provider) = providers.resolve(&location) else {
        return Ok(PreviousVersionsResponseDto::default());
    };
    let Some(found) = provider
        .list_versions(&location, CancellationToken::new())
        .await?
    else {
        return Ok(PreviousVersionsResponseDto::default());
    };
    Ok(PreviousVersionsResponseDto {
        versions: found
            .into_iter()
            .map(|version| cloud_version_dto(&location, version))
            .collect(),
    })
}

fn cloud_version_dto(location: &Location, version: FileVersion) -> PreviousVersionDto {
    PreviousVersionDto {
        source: PreviousVersionSourceDto::Cloud,
        snapshot: version.id.clone(),
        snapshot_time: version.modified,
        modified: version.modified,
        size: version.size,
        is_directory: false,
        location: location.clone().into(),
        version_id: Some(version.id),
        current: version.current,
        modified_by: version.modified_by,
    }
}

/// Makes the cloud version `version_id` the content of `location` again.
pub(crate) async fn restore_version(
    providers: &ProviderRegistry,
    location: Location,
    version_id: &str,
) -> Result<(), ApplicationError> {
    let provider = providers.resolve(&location)?;
    if provider
        .restore_version(&location, version_id, CancellationToken::new())
        .await?
    {
        Ok(())
    } else {
        Err(ApplicationError::InvalidRequest(
            "this location keeps no version history".to_owned(),
        ))
    }
}

/// Saves the cloud version `version_id` of `location` as a new file beside it, named after the
/// file and the version (`report (version 2.0).txt`), and returns the new file.
pub(crate) async fn save_version_copy(
    providers: &ProviderRegistry,
    location: Location,
    version_id: &str,
) -> Result<Location, ApplicationError> {
    let provider = providers.resolve(&location)?;
    let name = location
        .name()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    let parent = location
        .parent()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?
        .ok_or_else(|| ApplicationError::InvalidRequest("a root has no versions".to_owned()))?;
    let copy = parent
        .join(&version_copy_name(&name, version_id))
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    let cancellation = CancellationToken::new();
    let Some(mut reader) = provider
        .open_version(&location, version_id, cancellation.clone())
        .await?
    else {
        return Err(ApplicationError::InvalidRequest(
            "this location keeps no version history".to_owned(),
        ));
    };
    let mut writer = provider
        .open_write(&copy, WriteOptions { overwrite: false }, cancellation)
        .await?;
    tokio::io::copy(&mut reader, &mut writer)
        .await
        .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))?;
    tokio::io::AsyncWriteExt::shutdown(&mut writer)
        .await
        .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))?;
    Ok(copy)
}

/// `report.txt` and version `2.0` give `report (version 2.0).txt`.
fn version_copy_name(name: &str, version_id: &str) -> String {
    let label = format!(" (version {version_id})");
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => format!("{stem}{label}.{extension}"),
        _ => format!("{name}{label}"),
    }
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
        version_id: None,
        current: false,
        modified_by: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_copy_is_named_after_the_file_and_the_version() {
        assert_eq!(
            version_copy_name("report.txt", "2.0"),
            "report (version 2.0).txt"
        );
        assert_eq!(
            version_copy_name("archive.tar.gz", "3.0"),
            "archive.tar (version 3.0).gz"
        );
        assert_eq!(version_copy_name("README", "1.0"), "README (version 1.0)");
        assert_eq!(version_copy_name(".env", "1.0"), ".env (version 1.0)");
    }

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

        let found = previous_versions(&ProviderRegistry::new(), location)
            .await
            .expect("versions");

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
    async fn a_onedrive_history_lists_restores_and_saves_a_copy() {
        use crate::photos::test_support::{onedrive, registry};
        use fm_vfs_onedrive::fixture::GraphFixture;

        let fixture = GraphFixture::start().await;
        fixture.create_file("", "report.txt", b"first").await;
        fixture.update_file("report.txt", b"second").await;
        let providers = registry(Some(&fixture));
        let file = onedrive("report.txt");

        let found = previous_versions(&providers, file.clone())
            .await
            .expect("versions");
        let ids: Vec<_> = found
            .versions
            .iter()
            .map(|version| (version.version_id.as_deref(), version.current))
            .collect();
        assert_eq!(ids, [(Some("2.0"), true), (Some("1.0"), false)]);
        assert!(
            found
                .versions
                .iter()
                .all(|version| version.source == PreviousVersionSourceDto::Cloud)
        );

        let copy = save_version_copy(&providers, file.clone(), "1.0")
            .await
            .expect("a saved copy");
        assert!(
            copy.uri.ends_with("report%20%28version%201.0%29.txt"),
            "{}",
            copy.uri
        );
        assert_eq!(
            fixture.file_content("report (version 1.0).txt").await,
            Some(b"first".to_vec())
        );

        restore_version(&providers, file, "1.0")
            .await
            .expect("restored");
        assert_eq!(
            fixture.file_content("report.txt").await,
            Some(b"first".to_vec())
        );
    }

    #[tokio::test]
    async fn other_providers_have_no_versions_yet() {
        let location = Location::parse("sftp://host/a.txt").expect("location");
        let found = previous_versions(&ProviderRegistry::new(), location)
            .await
            .expect("versions");
        assert!(found.versions.is_empty());
    }
}
