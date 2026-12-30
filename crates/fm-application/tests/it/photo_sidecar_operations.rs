//! Sidecars follow their photo through delete, trash, move, rename and copy (task 0432).
//! Everything happens in temporary roots.
#![expect(clippy::unwrap_used, reason = "temporary-root test setup")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use fm_application::{FileManagerService, ServiceConfig};
use fm_domain::Location;
use fm_platform::{PlatformAdapter, PlatformCapabilities, PlatformError};
use fm_transport_dto::{
    OperationConflictPolicyDto, OperationDto, OperationKindDto, OperationStateDto, RuntimeKindDto,
    StartOperationRequestDto,
};

/// A recycle bin that is a folder: trashing moves the entry there and reports where, so undo
/// can put it back.
struct FolderTrash {
    bin: PathBuf,
}

impl PlatformAdapter for FolderTrash {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities::TRASH
    }

    fn trash(&self, path: &Path) -> Result<(), PlatformError> {
        self.trash_with_restore_location(path).map(|_| ())
    }

    fn trash_with_restore_location(&self, path: &Path) -> Result<Option<PathBuf>, PlatformError> {
        fs::create_dir_all(&self.bin).map_err(|error| PlatformError::Io {
            message: error.to_string(),
        })?;
        let target = self.bin.join(path.file_name().unwrap());
        fs::rename(path, &target).map_err(|error| PlatformError::Io {
            message: error.to_string(),
        })?;
        Ok(Some(target))
    }
}

struct Setup {
    root: tempfile::TempDir,
    service: FileManagerService,
}

impl Setup {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let platform = Arc::new(FolderTrash {
            bin: root.path().join("bin"),
        });
        let service = FileManagerService::from_config(
            ServiceConfig::new(
                RuntimeKindDto::BrowserServer,
                root.path().join("workspaces"),
                root.path().join("settings"),
            )
            .platform(platform),
        );
        fs::create_dir_all(root.path().join("album")).unwrap();
        fs::create_dir_all(root.path().join("other")).unwrap();
        Self { root, service }
    }

    fn album(&self, name: &str) -> PathBuf {
        self.root.path().join("album").join(name)
    }

    fn other(&self, name: &str) -> PathBuf {
        self.root.path().join("other").join(name)
    }

    fn write(&self, names: &[&str]) {
        for name in names {
            fs::write(self.album(name), name.as_bytes()).unwrap();
        }
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.root.path().join(folder))
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn keep_sidecars(&self, keep: bool) {
        let mut settings = self.service.get_settings();
        settings.keep_sidecars_with_photos = keep;
        self.service.update_settings(settings).unwrap();
    }

    async fn run(
        &self,
        kind: OperationKindDto,
        sources: &[PathBuf],
        destination: Option<PathBuf>,
        destinations: &[PathBuf],
    ) -> OperationDto {
        self.run_with(
            kind,
            sources,
            destination,
            destinations,
            OperationConflictPolicyDto::Ask,
        )
        .await
    }

    async fn run_with(
        &self,
        kind: OperationKindDto,
        sources: &[PathBuf],
        destination: Option<PathBuf>,
        destinations: &[PathBuf],
        conflict_policy: OperationConflictPolicyDto,
    ) -> OperationDto {
        let location = |path: &PathBuf| Location::from_native_path(path).unwrap().into();
        let started = self
            .service
            .start_operation(
                StartOperationRequestDto {
                    operation_type: kind,
                    sources: sources.iter().map(location).collect(),
                    destination: destination.as_ref().map(location),
                    destinations: destinations.iter().map(location).collect(),
                    conflict_policy,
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
                    symlink_policy: Default::default(),
                    permanent_delete_confirmed: true,
                    override_read_only: false,
                    link: None,
                    verify_transfer: false,
                    keep_modified_times: None,
                    keep_windows_metadata: None,
                    allow_partial: false,
                },
                None,
            )
            .unwrap();
        self.finish(started.id).await
    }

    async fn finish(&self, id: uuid::Uuid) -> OperationDto {
        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let operation = self.service.get_operation(id.into()).unwrap();
                if matches!(
                    operation.state,
                    OperationStateDto::Completed
                        | OperationStateDto::CompletedWithWarnings
                        | OperationStateDto::Failed
                        | OperationStateDto::Cancelled
                ) {
                    return operation;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the operation finished")
    }

    async fn undo(&self, operation: &OperationDto) -> OperationDto {
        let undo = self.service.undo_operation(operation.id.into()).unwrap();
        self.finish(undo.id).await
    }
}

fn completed(operation: &OperationDto) {
    assert!(
        matches!(operation.state, OperationStateDto::Completed),
        "{:?}: {:?}",
        operation.state,
        operation.errors
    );
}

// ---- delete ----------------------------------------------------------------------------------

#[tokio::test]
async fn deleting_a_photo_deletes_its_photo_jpg_xmp_in_the_same_job() {
    let setup = Setup::new();
    setup.write(&["a.jpg", "a.jpg.xmp", "b.jpg", "b.jpg.xmp"]);

    let operation = setup
        .run(OperationKindDto::Delete, &[setup.album("a.jpg")], None, &[])
        .await;

    completed(&operation);
    assert_eq!(setup.names("album"), ["b.jpg", "b.jpg.xmp"]);
    assert_eq!(operation.progress.completed_items, 2, "counted in progress");
    assert_eq!(operation.sources.len(), 2, "the job lists its companions");
}

#[tokio::test]
async fn deleting_a_photo_deletes_its_photo_xmp() {
    let setup = Setup::new();
    setup.write(&["a.jpg", "a.xmp", "b.xmp"]);

    completed(
        &setup
            .run(OperationKindDto::Delete, &[setup.album("a.jpg")], None, &[])
            .await,
    );

    assert_eq!(setup.names("album"), ["b.xmp"]);
}

#[tokio::test]
async fn deleting_a_photo_with_both_sidecars_deletes_all_three() {
    let setup = Setup::new();
    setup.write(&["a.jpg", "a.jpg.xmp", "a.xmp", "keep.txt"]);

    let operation = setup
        .run(OperationKindDto::Delete, &[setup.album("a.jpg")], None, &[])
        .await;

    completed(&operation);
    assert_eq!(setup.names("album"), ["keep.txt"]);
    assert_eq!(operation.progress.completed_items, 3);
}

#[tokio::test]
async fn deleting_a_photo_without_sidecars_deletes_just_the_photo() {
    let setup = Setup::new();
    setup.write(&["a.jpg", "notes.xmp"]);

    let operation = setup
        .run(OperationKindDto::Delete, &[setup.album("a.jpg")], None, &[])
        .await;

    completed(&operation);
    assert_eq!(setup.names("album"), ["notes.xmp"]);
    assert_eq!(operation.sources.len(), 1);
}

#[tokio::test]
async fn a_shared_stem_sidecar_goes_with_the_last_photo_only() {
    let setup = Setup::new();
    setup.write(&["shot.jpg", "shot.cr2", "shot.xmp"]);

    completed(
        &setup
            .run(
                OperationKindDto::Delete,
                &[setup.album("shot.jpg")],
                None,
                &[],
            )
            .await,
    );
    assert_eq!(
        setup.names("album"),
        ["shot.cr2", "shot.xmp"],
        "cr2 still needs it"
    );

    completed(
        &setup
            .run(
                OperationKindDto::Delete,
                &[setup.album("shot.cr2")],
                None,
                &[],
            )
            .await,
    );
    assert!(setup.names("album").is_empty());
}

#[tokio::test]
async fn deleting_both_photos_of_a_shared_stem_takes_the_sidecar_once() {
    let setup = Setup::new();
    setup.write(&["shot.jpg", "shot.cr2", "shot.xmp"]);

    let operation = setup
        .run(
            OperationKindDto::Delete,
            &[setup.album("shot.jpg"), setup.album("shot.cr2")],
            None,
            &[],
        )
        .await;

    completed(&operation);
    assert!(setup.names("album").is_empty());
    assert_eq!(operation.sources.len(), 3);
}

#[tokio::test]
async fn the_setting_off_leaves_sidecars_alone() {
    let setup = Setup::new();
    setup.keep_sidecars(false);
    setup.write(&["a.jpg", "a.jpg.xmp"]);

    completed(
        &setup
            .run(OperationKindDto::Delete, &[setup.album("a.jpg")], None, &[])
            .await,
    );

    assert_eq!(setup.names("album"), ["a.jpg.xmp"]);
}

#[tokio::test]
async fn a_folder_delete_is_unchanged_because_the_sidecars_are_inside_it() {
    let setup = Setup::new();
    fs::create_dir(setup.album("trip")).unwrap();
    fs::write(setup.album("trip/a.jpg"), b"x").unwrap();
    fs::write(setup.album("trip/a.jpg.xmp"), b"x").unwrap();

    let operation = setup
        .run(OperationKindDto::Delete, &[setup.album("trip")], None, &[])
        .await;

    completed(&operation);
    assert!(setup.names("album").is_empty());
    assert_eq!(operation.sources.len(), 1);
}

// ---- trash and undo ----------------------------------------------------------------------------

#[tokio::test]
async fn trashing_a_photo_trashes_both_sidecars_to_the_same_bin_and_undo_restores_all() {
    let setup = Setup::new();
    setup.write(&["a.jpg", "a.jpg.xmp", "a.xmp", "b.jpg"]);

    let trashed = setup
        .run(OperationKindDto::Trash, &[setup.album("a.jpg")], None, &[])
        .await;

    completed(&trashed);
    assert_eq!(setup.names("album"), ["b.jpg"]);
    assert_eq!(setup.names("bin"), ["a.jpg", "a.jpg.xmp", "a.xmp"]);

    let undone = setup.undo(&trashed).await;

    completed(&undone);
    assert_eq!(
        setup.names("album"),
        ["a.jpg", "a.jpg.xmp", "a.xmp", "b.jpg"]
    );
    assert!(setup.names("bin").is_empty());
}

// ---- move ---------------------------------------------------------------------------------------

#[tokio::test]
async fn moving_a_photo_moves_its_sidecars_and_undo_brings_all_back() {
    let setup = Setup::new();
    setup.write(&["a.jpg", "a.jpg.xmp", "a.xmp", "b.jpg", "b.jpg.xmp"]);

    let moved = setup
        .run(
            OperationKindDto::Move,
            &[setup.album("a.jpg")],
            Some(setup.root.path().join("other")),
            &[],
        )
        .await;

    completed(&moved);
    assert_eq!(setup.names("other"), ["a.jpg", "a.jpg.xmp", "a.xmp"]);
    assert_eq!(setup.names("album"), ["b.jpg", "b.jpg.xmp"]);
    assert_eq!(moved.progress.total_items, Some(3));

    let undone = setup.undo(&moved).await;

    completed(&undone);
    assert!(setup.names("other").is_empty());
    assert_eq!(
        setup.names("album"),
        ["a.jpg", "a.jpg.xmp", "a.xmp", "b.jpg", "b.jpg.xmp"]
    );
}

#[tokio::test]
async fn a_shared_stem_sidecar_stays_when_only_one_of_two_photos_moves() {
    let setup = Setup::new();
    setup.write(&["shot.jpg", "shot.cr2", "shot.xmp", "shot.jpg.xmp"]);

    completed(
        &setup
            .run(
                OperationKindDto::Move,
                &[setup.album("shot.jpg")],
                Some(setup.root.path().join("other")),
                &[],
            )
            .await,
    );

    assert_eq!(setup.names("other"), ["shot.jpg", "shot.jpg.xmp"]);
    assert_eq!(setup.names("album"), ["shot.cr2", "shot.xmp"]);
}

#[tokio::test]
async fn a_move_conflict_on_a_sidecar_follows_the_conflict_policy_of_the_job() {
    let setup = Setup::new();
    setup.write(&["a.jpg", "a.jpg.xmp"]);
    fs::write(setup.other("a.jpg.xmp"), b"existing").unwrap();

    let moved = setup
        .run_with(
            OperationKindDto::Move,
            &[setup.album("a.jpg")],
            Some(setup.root.path().join("other")),
            &[],
            OperationConflictPolicyDto::Skip,
        )
        .await;

    assert!(
        matches!(
            moved.state,
            OperationStateDto::Completed | OperationStateDto::CompletedWithWarnings
        ),
        "{:?}",
        moved.state
    );
    assert_eq!(fs::read(setup.other("a.jpg.xmp")).unwrap(), b"existing");
    assert!(setup.other("a.jpg").exists());
    assert!(
        setup.album("a.jpg.xmp").exists(),
        "the skipped sidecar stays"
    );
}

// ---- rename -------------------------------------------------------------------------------------

#[tokio::test]
async fn renaming_a_photo_renames_both_sidecars_and_undo_restores_all() {
    let setup = Setup::new();
    setup.write(&["a.jpg", "a.jpg.xmp", "a.xmp"]);

    let renamed = setup
        .run(
            OperationKindDto::Rename,
            &[setup.album("a.jpg")],
            Some(setup.album("b.jpg")),
            &[],
        )
        .await;

    completed(&renamed);
    assert_eq!(setup.names("album"), ["b.jpg", "b.jpg.xmp", "b.xmp"]);

    let undone = setup.undo(&renamed).await;

    completed(&undone);
    assert_eq!(setup.names("album"), ["a.jpg", "a.jpg.xmp", "a.xmp"]);
}

#[tokio::test]
async fn a_batch_rename_renames_each_photos_sidecars() {
    let setup = Setup::new();
    setup.write(&["a.jpg", "a.jpg.xmp", "b.jpg", "b.xmp", "c.jpg"]);

    completed(
        &setup
            .run(
                OperationKindDto::Rename,
                &[setup.album("a.jpg"), setup.album("b.jpg")],
                None,
                &[setup.album("x1.jpg"), setup.album("x2.jpg")],
            )
            .await,
    );

    assert_eq!(
        setup.names("album"),
        ["c.jpg", "x1.jpg", "x1.jpg.xmp", "x2.jpg", "x2.xmp"]
    );
}

#[tokio::test]
async fn renaming_one_of_two_photos_sharing_a_stem_sidecar_leaves_that_sidecar() {
    let setup = Setup::new();
    setup.write(&["shot.jpg", "shot.cr2", "shot.xmp", "shot.jpg.xmp"]);

    completed(
        &setup
            .run(
                OperationKindDto::Rename,
                &[setup.album("shot.jpg")],
                Some(setup.album("other.jpg")),
                &[],
            )
            .await,
    );

    assert_eq!(
        setup.names("album"),
        ["other.jpg", "other.jpg.xmp", "shot.cr2", "shot.xmp"]
    );
}

#[tokio::test]
async fn renaming_only_the_extension_keeps_the_stem_sidecar_where_it_is() {
    let setup = Setup::new();
    setup.write(&["a.jpeg", "a.xmp"]);

    completed(
        &setup
            .run(
                OperationKindDto::Rename,
                &[setup.album("a.jpeg")],
                Some(setup.album("a.jpg")),
                &[],
            )
            .await,
    );

    assert_eq!(setup.names("album"), ["a.jpg", "a.xmp"]);
}

// ---- copy ---------------------------------------------------------------------------------------

#[tokio::test]
async fn copying_a_photo_copies_its_sidecars_and_undo_removes_only_the_copies() {
    let setup = Setup::new();
    setup.write(&["a.jpg", "a.jpg.xmp", "a.xmp"]);

    let copied = setup
        .run(
            OperationKindDto::Copy,
            &[setup.album("a.jpg")],
            Some(setup.root.path().join("other")),
            &[],
        )
        .await;

    completed(&copied);
    assert_eq!(setup.names("other"), ["a.jpg", "a.jpg.xmp", "a.xmp"]);
    assert_eq!(setup.names("album"), ["a.jpg", "a.jpg.xmp", "a.xmp"]);
    assert_eq!(fs::read(setup.other("a.xmp")).unwrap(), b"a.xmp");

    completed(&setup.undo(&copied).await);

    assert!(setup.names("other").is_empty());
    assert_eq!(setup.names("album"), ["a.jpg", "a.jpg.xmp", "a.xmp"]);
}

#[tokio::test]
async fn a_shared_stem_sidecar_is_copied_with_either_photo() {
    let setup = Setup::new();
    setup.write(&["shot.jpg", "shot.cr2", "shot.xmp"]);

    completed(
        &setup
            .run(
                OperationKindDto::Copy,
                &[setup.album("shot.cr2")],
                Some(setup.root.path().join("other")),
                &[],
            )
            .await,
    );

    assert_eq!(setup.names("other"), ["shot.cr2", "shot.xmp"]);
    assert_eq!(setup.names("album").len(), 3, "the originals stay");
}

#[tokio::test]
async fn files_that_are_not_photos_never_cause_a_companion_lookup() {
    let setup = Setup::new();
    setup.write(&["notes.txt", "notes.xmp"]);

    let operation = setup
        .run(
            OperationKindDto::Delete,
            &[setup.album("notes.txt")],
            None,
            &[],
        )
        .await;

    completed(&operation);
    assert_eq!(setup.names("album"), ["notes.xmp"]);
}
