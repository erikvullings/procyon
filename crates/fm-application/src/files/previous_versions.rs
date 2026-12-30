//! Earlier copies of a file (task 0534): maps what the local provider finds in storage snapshots,
//! backups and shadow copies to transport DTOs, together with the version history a provider keeps
//! (OneDrive, S3) for the other locations, and puts one of them back.

use crate::error::ApplicationError;
use fm_domain::Location;
use fm_platform::PlatformAdapter;
use fm_transport_dto::{
    OperationConflictPolicyDto, OperationKindDto, PreviousVersionDto, PreviousVersionSourceDto,
    PreviousVersionsResponseDto, StartOperationRequestDto, SymlinkPolicyDto,
};
use fm_vfs::{EntryRef, FileVersion, ProviderReadStream, ProviderRegistry, WriteOptions};
use fm_vfs_local::snapshots::{SnapshotKind, SnapshotVersion};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};
use tokio_util::sync::CancellationToken;

/// How the copies of a local path are found; `fm_vfs_local::backups::all_versions` in the
/// application, a narrower one where the machine's own backups must not be consulted.
pub(crate) type VersionFinder = fn(&Path) -> std::io::Result<Vec<SnapshotVersion>>;

/// Lists the earlier copies of a file or folder, newest first: snapshots and backups for a local
/// location, the provider's own history for any other that keeps one.
pub(crate) async fn previous_versions(
    providers: &ProviderRegistry,
    location: Location,
    finder: VersionFinder,
) -> Result<PreviousVersionsResponseDto, ApplicationError> {
    if location.provider_id.as_str() != "local" {
        return cloud_versions(providers, location).await;
    }
    let found = local_versions(&location, finder).await?;
    Ok(PreviousVersionsResponseDto {
        versions: found.into_iter().filter_map(version_dto).collect(),
    })
}

async fn local_versions(
    location: &Location,
    finder: VersionFinder,
) -> Result<Vec<SnapshotVersion>, ApplicationError> {
    let path = location
        .to_native_path()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    tokio::task::spawn_blocking(move || finder(&path))
        .await
        .map_err(|_| ApplicationError::Internal)?
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
}

/// The copy of `location` that `version_id` names. Looking it up again keeps a caller from
/// restoring an arbitrary file over another.
async fn local_version(
    location: &Location,
    version_id: &str,
    finder: VersionFinder,
) -> Result<(Location, PreviousVersionDto), ApplicationError> {
    local_versions(location, finder)
        .await?
        .into_iter()
        .filter_map(version_dto)
        .find(|version| version.version_id.as_deref() == Some(version_id))
        .map(|version| (version.location.clone().into(), version))
        .ok_or_else(|| {
            ApplicationError::InvalidRequest("this version is no longer available".to_owned())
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

/// Puts the version `version_id` of `location` back.
///
/// For a local copy the current file or folder goes to the trash first, and the returned request
/// copies the version into its place through the operation engine.
pub(crate) async fn restore_version(
    providers: &ProviderRegistry,
    platform: &Arc<dyn PlatformAdapter>,
    location: Location,
    version_id: &str,
    finder: VersionFinder,
) -> Result<Option<StartOperationRequestDto>, ApplicationError> {
    let provider = providers.resolve(&location)?;
    if location.provider_id.as_str() != "local" {
        return if provider
            .restore_version(&location, version_id, CancellationToken::new())
            .await?
        {
            Ok(None)
        } else {
            Err(no_history())
        };
    }
    let (copy, version) = local_version(&location, version_id, finder).await?;
    let parent = parent_of(&location)?;
    // The engine names a copy after its source; a File History copy carries its time instead.
    let same_name = copy.name().ok() == location.name().ok();
    let path = location
        .to_native_path()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    if tokio::fs::symlink_metadata(&path).await.is_ok() {
        let platform = Arc::clone(platform);
        tokio::task::spawn_blocking(move || platform.trash(&path))
            .await
            .map_err(|_| ApplicationError::Internal)?
            .map_err(|error| ApplicationError::PlatformOperationFailed(error.to_string()))?;
    }
    if !same_name && !version.is_directory {
        let reader = read_entry(providers, &copy).await?;
        write_new(providers, reader, &location).await?;
        return Ok(None);
    }
    Ok(Some(StartOperationRequestDto {
        operation_type: OperationKindDto::Copy,
        sources: vec![copy.into()],
        destination: Some(parent.into()),
        destinations: Vec::new(),
        conflict_policy: OperationConflictPolicyDto::Ask,
        name: None,
        archive_format: None,
        archive_compression_level: None,
        archive_options: None,
        create_intermediate_directories: false,
        initial_content: None,
        source_url: None,
        skip_space_check: false,
        image_metadata_edit: None,
        photo_write_back: None,
        photo_culling: None,
        attribute_change: None,
        split_file: None,
        geo_transform: None,
        image_transform: None,
        pdf_edit: None,
        audio_tag_edit: None,
        comic_compression: None,
        git_commit: None,
        symlink_policy: SymlinkPolicyDto::default(),
        permanent_delete_confirmed: false,
        override_read_only: false,
        link: None,
        verify_transfer: false,
        keep_modified_times: None,
        keep_windows_metadata: None,
        allow_partial: false,
    }))
}

/// Saves the version `version_id` of a file as a new file beside it, named after the file and the
/// version (`report (version 2.0).txt`), and returns the new file.
pub(crate) async fn save_version_copy(
    providers: &ProviderRegistry,
    location: Location,
    version_id: &str,
    finder: VersionFinder,
) -> Result<Location, ApplicationError> {
    let name = location
        .name()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    let (label, reader) = if location.provider_id.as_str() == "local" {
        let (copy, version) = local_version(&location, version_id, finder).await?;
        (version.snapshot, read_entry(providers, &copy).await?)
    } else {
        let reader = providers
            .resolve(&location)?
            .open_version(&location, version_id, CancellationToken::new())
            .await?
            .ok_or_else(no_history)?;
        (version_id.to_owned(), reader)
    };
    let copy = parent_of(&location)?
        .join(&version_copy_name(&name, &label))
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    write_new(providers, reader, &copy).await?;
    Ok(copy)
}

/// Where this process puts the service versions opened for viewing or comparing.
#[must_use]
pub fn opened_versions_directory() -> PathBuf {
    std::env::temp_dir()
        .join("procyon-versions")
        .join(std::process::id().to_string())
}

/// Removes what [`open_version_copy`] downloaded, on shutdown.
pub(crate) fn discard_opened_versions(directory: &Path) {
    if let Err(error) = std::fs::remove_dir_all(directory)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "opened versions could not be removed");
    }
}

/// Downloads the version `version_id` of a file into `directory`, read-only and under the file's
/// own name so that the viewer picks the right format, and returns the local file.
pub(crate) async fn open_version_copy(
    providers: &ProviderRegistry,
    location: Location,
    version_id: &str,
    directory: &Path,
) -> Result<Location, ApplicationError> {
    let name = location
        .name()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    let reader = providers
        .resolve(&location)?
        .open_version(&location, version_id, CancellationToken::new())
        .await?
        .ok_or_else(no_history)?;
    let failed =
        |error: std::io::Error| ApplicationError::PlatformOperationFailed(error.to_string());
    remove_older_runs(directory);
    let folder = directory.join(uuid::Uuid::new_v4().to_string());
    tokio::fs::create_dir_all(&folder).await.map_err(failed)?;
    let path = folder.join(name);
    let copy = Location::from_native_path(&path)
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    write_new(providers, reader, &copy).await?;
    let mut permissions = tokio::fs::metadata(&path)
        .await
        .map_err(failed)?
        .permissions();
    permissions.set_readonly(true);
    tokio::fs::set_permissions(&path, permissions)
        .await
        .map_err(failed)?;
    Ok(copy)
}

/// A run that ended without shutting down leaves its downloads; drop them after a day.
fn remove_older_runs(own: &Path) {
    let Some(Ok(runs)) = own.parent().map(std::fs::read_dir) else {
        return;
    };
    for run in runs.flatten() {
        let old = run
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age > Duration::from_secs(24 * 60 * 60));
        if old && run.path() != own {
            discard_opened_versions(&run.path());
        }
    }
}

fn no_history() -> ApplicationError {
    ApplicationError::InvalidRequest("this location keeps no version history".to_owned())
}

fn parent_of(location: &Location) -> Result<Location, ApplicationError> {
    location
        .parent()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?
        .ok_or_else(|| ApplicationError::InvalidRequest("a root has no versions".to_owned()))
}

async fn read_entry(
    providers: &ProviderRegistry,
    location: &Location,
) -> Result<ProviderReadStream, ApplicationError> {
    let entry = EntryRef {
        id: fm_domain::EntryId::new(),
        location: location.clone(),
    };
    Ok(providers
        .resolve(location)?
        .open_read(&entry, CancellationToken::new())
        .await?)
}

/// Writes a file that must not exist yet.
async fn write_new(
    providers: &ProviderRegistry,
    mut reader: ProviderReadStream,
    target: &Location,
) -> Result<(), ApplicationError> {
    let failed =
        |error: std::io::Error| ApplicationError::PlatformOperationFailed(error.to_string());
    let mut writer = providers
        .resolve(target)?
        .open_write(
            target,
            WriteOptions {
                overwrite: false,
                ..Default::default()
            },
            CancellationToken::new(),
        )
        .await?;
    tokio::io::copy(&mut reader, &mut writer)
        .await
        .map_err(failed)?;
    tokio::io::AsyncWriteExt::shutdown(&mut writer)
        .await
        .map_err(failed)
}

/// `report.txt` and version `2.0` give `report (version 2.0).txt`. Service ids can be long and
/// snapshot names can hold `:`, which some systems refuse in a file name.
fn version_copy_name(name: &str, label: &str) -> String {
    let label: String = label
        .chars()
        .take(24)
        .map(|c| {
            if matches!(c, ':' | '/' | '\\') {
                '-'
            } else {
                c
            }
        })
        .collect();
    let label = format!(" (version {label})");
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
            SnapshotKind::TimeMachine => PreviousVersionSourceDto::TimeMachine,
            SnapshotKind::LocalSnapshot => PreviousVersionSourceDto::LocalSnapshot,
            SnapshotKind::ShadowCopy => PreviousVersionSourceDto::ShadowCopy,
            SnapshotKind::FileHistory => PreviousVersionSourceDto::FileHistory,
        },
        snapshot: version.snapshot,
        snapshot_time: version.snapshot_time,
        modified: version.modified,
        size: version.size,
        is_directory: version.is_directory,
        version_id: Some(location.uri.clone()),
        location: location.into(),
        current: false,
        modified_by: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_vfs_local::snapshots::snapshot_versions;

    fn platform() -> Arc<dyn PlatformAdapter> {
        Arc::new(fm_platform::FallbackPlatformAdapter)
    }

    fn zfs_file(root: &Path) -> Location {
        let snapshot = root.join(".zfs/snapshot/daily-1");
        std::fs::create_dir_all(&snapshot).expect("snapshot dir");
        std::fs::write(snapshot.join("a.txt"), "then").expect("copy");
        std::fs::write(root.join("a.txt"), "now").expect("file");
        Location::from_native_path(&root.join("a.txt")).expect("location")
    }

    fn local_registry() -> ProviderRegistry {
        let mut providers = ProviderRegistry::new();
        providers.register(Arc::new(fm_vfs_local::LocalFileSystemProvider));
        providers
    }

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

        let found = previous_versions(&ProviderRegistry::new(), location, snapshot_versions)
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

        let found = previous_versions(&providers, file.clone(), snapshot_versions)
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

        let copy = save_version_copy(&providers, file.clone(), "1.0", snapshot_versions)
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

        restore_version(&providers, &platform(), file, "1.0", snapshot_versions)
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
        let found = previous_versions(&ProviderRegistry::new(), location, snapshot_versions)
            .await
            .expect("versions");
        assert!(found.versions.is_empty());
    }

    #[tokio::test]
    async fn a_snapshot_copy_is_saved_beside_the_file() {
        let root = tempfile::tempdir().expect("temp dir");
        let file = zfs_file(root.path());
        let providers = local_registry();
        let listed = previous_versions(&providers, file.clone(), snapshot_versions)
            .await
            .expect("versions");
        let id = listed.versions[0].version_id.clone().expect("an id");

        save_version_copy(&providers, file, &id, snapshot_versions)
            .await
            .expect("saved");

        let saved = std::fs::read_to_string(root.path().join("a (version daily-1).txt"));
        assert_eq!(saved.expect("the copy"), "then");
    }

    #[tokio::test]
    async fn only_a_listed_copy_can_be_restored() {
        let root = tempfile::tempdir().expect("temp dir");
        let file = zfs_file(root.path());
        std::fs::write(root.path().join("other.txt"), "other").expect("file");
        let other = Location::from_native_path(&root.path().join("other.txt")).expect("location");

        let refused = restore_version(
            &local_registry(),
            &platform(),
            file,
            &other.uri,
            snapshot_versions,
        )
        .await;

        assert!(refused.is_err());
        let current = std::fs::read_to_string(root.path().join("a.txt"));
        assert_eq!(current.expect("untouched"), "now");
    }

    #[tokio::test]
    async fn a_deleted_file_is_copied_back_by_the_operation_engine() {
        let root = tempfile::tempdir().expect("temp dir");
        let file = zfs_file(root.path());
        std::fs::remove_file(root.path().join("a.txt")).expect("delete");
        let providers = local_registry();
        let listed = previous_versions(&providers, file.clone(), snapshot_versions)
            .await
            .expect("versions");
        let id = listed.versions[0].version_id.clone().expect("an id");

        let operation = restore_version(&providers, &platform(), file, &id, snapshot_versions)
            .await
            .expect("restore")
            .expect("a copy operation");

        assert_eq!(operation.operation_type, OperationKindDto::Copy);
        assert_eq!(operation.sources[0].uri, id);
        let folder = Location::from_native_path(root.path()).expect("folder");
        let destination = operation.destination.expect("a destination");
        assert_eq!(
            destination.uri.trim_end_matches('/'),
            folder.uri.trim_end_matches('/')
        );
    }

    #[tokio::test]
    async fn a_service_version_is_opened_as_a_read_only_local_file() {
        use crate::photos::test_support::{onedrive, registry};
        use fm_vfs_onedrive::fixture::GraphFixture;

        let fixture = GraphFixture::start().await;
        fixture.create_file("", "report.txt", b"first").await;
        fixture.update_file("report.txt", b"second").await;
        let mut providers = registry(Some(&fixture));
        providers.register(Arc::new(fm_vfs_local::LocalFileSystemProvider));
        let downloads = tempfile::tempdir().expect("temp dir");
        let directory = downloads.path().join("run");

        let copy = open_version_copy(&providers, onedrive("report.txt"), "1.0", &directory)
            .await
            .expect("opened");

        let path = copy.to_native_path().expect("a local file");
        assert!(path.ends_with("report.txt"));
        assert_eq!(std::fs::read(&path).expect("content"), b"first");
        assert!(
            std::fs::metadata(&path)
                .expect("metadata")
                .permissions()
                .readonly()
        );
        discard_opened_versions(&directory);
        assert!(!directory.exists());
    }
}
