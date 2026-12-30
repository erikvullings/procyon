//! Rename operation integration tests confined to temporary roots.

use std::{fs, time::Duration};

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    OperationConflictPolicyDto, OperationKindDto, OperationStateDto, RuntimeKindDto,
    StartOperationRequestDto,
};

fn service(root: &tempfile::TempDir) -> FileManagerService {
    FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    )
}

async fn wait(service: &FileManagerService, id: uuid::Uuid) -> OperationStateDto {
    for _ in 0..100 {
        let state = service.get_operation(id.into()).expect("operation").state;
        if matches!(
            state,
            OperationStateDto::Completed
                | OperationStateDto::CompletedWithWarnings
                | OperationStateDto::Failed
        ) {
            return state;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("operation did not finish")
}

async fn rename(
    service: &FileManagerService,
    source: Location,
    destination: Location,
) -> OperationStateDto {
    let operation = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Rename,
                sources: vec![source.into()],
                destination: Some(destination.into()),
                destinations: vec![],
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
                symlink_policy: Default::default(),
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer: false,
                keep_modified_times: None,
                keep_windows_metadata: None,
                allow_partial: false,
            },
            None,
        )
        .expect("accepted");
    wait(service, operation.id).await
}

async fn rename_batch(
    service: &FileManagerService,
    sources: Vec<Location>,
    destinations: Vec<Location>,
) -> OperationStateDto {
    rename_batch_allowing(service, sources, destinations, false).await
}

async fn rename_batch_allowing(
    service: &FileManagerService,
    sources: Vec<Location>,
    destinations: Vec<Location>,
    allow_partial: bool,
) -> OperationStateDto {
    let operation = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Rename,
                sources: sources.into_iter().map(Into::into).collect(),
                destination: None,
                destinations: destinations.into_iter().map(Into::into).collect(),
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
                symlink_policy: Default::default(),
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer: false,
                keep_modified_times: None,
                keep_windows_metadata: None,
                allow_partial,
            },
            None,
        )
        .expect("accepted");
    wait(service, operation.id).await
}

#[tokio::test]
async fn renames_plain_unicode_and_non_empty_directory_entries() {
    let root = tempfile::tempdir().expect("temporary root");
    fs::write(root.path().join("plain.txt"), b"plain").expect("fixture");
    fs::create_dir(root.path().join("folder")).expect("folder");
    fs::write(root.path().join("folder/child.txt"), b"child").expect("child");
    let service = service(&root);

    assert_eq!(
        rename(
            &service,
            Location::from_native_path(&root.path().join("plain.txt")).unwrap(),
            Location::from_native_path(&root.path().join("資料.txt")).unwrap()
        )
        .await,
        OperationStateDto::Completed
    );
    assert_eq!(
        rename(
            &service,
            Location::from_native_path(&root.path().join("folder")).unwrap(),
            Location::from_native_path(&root.path().join("renamed-folder")).unwrap()
        )
        .await,
        OperationStateDto::Completed
    );
    assert_eq!(fs::read(root.path().join("資料.txt")).unwrap(), b"plain");
    assert_eq!(
        fs::read(root.path().join("renamed-folder/child.txt")).unwrap(),
        b"child"
    );
}

#[tokio::test]
async fn rename_collision_fails_without_overwriting() {
    let root = tempfile::tempdir().expect("temporary root");
    fs::write(root.path().join("source.txt"), b"source").expect("source");
    fs::write(root.path().join("existing.txt"), b"existing").expect("existing");
    let service = service(&root);

    assert_eq!(
        rename(
            &service,
            Location::from_native_path(&root.path().join("source.txt")).unwrap(),
            Location::from_native_path(&root.path().join("existing.txt")).unwrap()
        )
        .await,
        OperationStateDto::Failed
    );
    assert_eq!(fs::read(root.path().join("source.txt")).unwrap(), b"source");
    assert_eq!(
        fs::read(root.path().join("existing.txt")).unwrap(),
        b"existing"
    );
}

#[tokio::test]
async fn renames_multiple_entries_in_one_batch_operation() {
    let root = tempfile::tempdir().expect("temporary root");
    fs::write(root.path().join("a.txt"), b"a").expect("fixture a");
    fs::write(root.path().join("b.txt"), b"b").expect("fixture b");
    fs::create_dir(root.path().join("c")).expect("fixture c");
    fs::write(root.path().join("c/child.txt"), b"child").expect("fixture c child");
    let service = service(&root);

    let state = rename_batch(
        &service,
        vec![
            Location::from_native_path(&root.path().join("a.txt")).unwrap(),
            Location::from_native_path(&root.path().join("b.txt")).unwrap(),
            Location::from_native_path(&root.path().join("c")).unwrap(),
        ],
        vec![
            Location::from_native_path(&root.path().join("a-renamed.txt")).unwrap(),
            Location::from_native_path(&root.path().join("b-renamed.txt")).unwrap(),
            Location::from_native_path(&root.path().join("c-renamed")).unwrap(),
        ],
    )
    .await;

    assert_eq!(state, OperationStateDto::Completed);
    assert_eq!(fs::read(root.path().join("a-renamed.txt")).unwrap(), b"a");
    assert_eq!(fs::read(root.path().join("b-renamed.txt")).unwrap(), b"b");
    assert_eq!(
        fs::read(root.path().join("c-renamed/child.txt")).unwrap(),
        b"child"
    );
    assert!(!root.path().join("a.txt").exists());
    assert!(!root.path().join("b.txt").exists());
    assert!(!root.path().join("c").exists());
}

#[tokio::test]
async fn batch_rename_collision_fails_without_overwriting_other_entries() {
    let root = tempfile::tempdir().expect("temporary root");
    fs::write(root.path().join("a.txt"), b"a").expect("fixture a");
    fs::write(root.path().join("b.txt"), b"b").expect("fixture b");
    fs::write(root.path().join("existing.txt"), b"existing").expect("fixture existing");
    let service = service(&root);

    let state = rename_batch(
        &service,
        vec![
            Location::from_native_path(&root.path().join("a.txt")).unwrap(),
            Location::from_native_path(&root.path().join("b.txt")).unwrap(),
        ],
        vec![
            Location::from_native_path(&root.path().join("a-renamed.txt")).unwrap(),
            // Collides with a pre-existing entry; this pair must fail without silently
            // overwriting it.
            Location::from_native_path(&root.path().join("existing.txt")).unwrap(),
        ],
    )
    .await;

    assert_eq!(state, OperationStateDto::Failed);
    assert_eq!(
        fs::read(root.path().join("existing.txt")).unwrap(),
        b"existing"
    );
}

fn path_location(root: &tempfile::TempDir, name: &str) -> Location {
    Location::from_native_path(&root.path().join(name)).expect("native path")
}

/// Task 0524: renumbering `1 -> 2 -> 3` only works tail first.
#[tokio::test]
async fn a_renumber_chain_renames_every_file() {
    let root = tempfile::tempdir().expect("temporary root");
    for name in ["01.jpg", "02.jpg", "03.jpg"] {
        fs::write(root.path().join(name), name).unwrap();
    }
    let service = service(&root);
    let state = rename_batch(
        &service,
        vec![
            path_location(&root, "01.jpg"),
            path_location(&root, "02.jpg"),
            path_location(&root, "03.jpg"),
        ],
        vec![
            path_location(&root, "02.jpg"),
            path_location(&root, "03.jpg"),
            path_location(&root, "04.jpg"),
        ],
    )
    .await;
    assert_eq!(state, OperationStateDto::Completed);
    assert!(!root.path().join("01.jpg").exists());
    for (name, content) in [
        ("02.jpg", "01.jpg"),
        ("03.jpg", "02.jpg"),
        ("04.jpg", "03.jpg"),
    ] {
        assert_eq!(fs::read_to_string(root.path().join(name)).unwrap(), content);
    }
}

/// Task 0524: a swap and a three-cycle go through a temporary name and leave none behind.
#[tokio::test]
async fn swaps_and_cycles_rename_through_a_temporary_name() {
    let root = tempfile::tempdir().expect("temporary root");
    for name in ["a", "b", "c"] {
        fs::write(root.path().join(name), name).unwrap();
    }
    let service = service(&root);
    let swap = rename_batch(
        &service,
        vec![path_location(&root, "a"), path_location(&root, "b")],
        vec![path_location(&root, "b"), path_location(&root, "a")],
    )
    .await;
    assert_eq!(swap, OperationStateDto::Completed);
    assert_eq!(fs::read_to_string(root.path().join("a")).unwrap(), "b");
    assert_eq!(fs::read_to_string(root.path().join("b")).unwrap(), "a");

    let cycle = rename_batch(
        &service,
        vec![
            path_location(&root, "a"),
            path_location(&root, "b"),
            path_location(&root, "c"),
        ],
        vec![
            path_location(&root, "b"),
            path_location(&root, "c"),
            path_location(&root, "a"),
        ],
    )
    .await;
    assert_eq!(cycle, OperationStateDto::Completed);
    // a held "b", b held "a", c held "c"; each moved one name along.
    assert_eq!(fs::read_to_string(root.path().join("b")).unwrap(), "b");
    assert_eq!(fs::read_to_string(root.path().join("c")).unwrap(), "a");
    assert_eq!(fs::read_to_string(root.path().join("a")).unwrap(), "c");
    let names: Vec<_> = fs::read_dir(root.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".procyon-rename-"))
        .collect();
    assert!(names.is_empty(), "left behind: {names:?}");
}

/// Task 0524: a case-only rename works whether or not the volume is case-sensitive.
#[tokio::test]
async fn a_case_only_rename_changes_the_case() {
    let root = tempfile::tempdir().expect("temporary root");
    fs::write(root.path().join("IMG.JPG"), b"x").unwrap();
    let service = service(&root);
    let state = rename_batch(
        &service,
        vec![path_location(&root, "IMG.JPG")],
        vec![path_location(&root, "img.jpg")],
    )
    .await;
    assert_eq!(state, OperationStateDto::Completed);
    let names: Vec<_> = fs::read_dir(root.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with("workspaces") && !name.starts_with("settings"))
        .collect();
    assert_eq!(names, ["img.jpg"]);
}

/// Task 0524: two renames to one name are refused before anything is renamed.
#[tokio::test]
async fn duplicate_targets_are_refused_before_anything_runs() {
    let root = tempfile::tempdir().expect("temporary root");
    fs::write(root.path().join("a"), b"a").unwrap();
    fs::write(root.path().join("b"), b"b").unwrap();
    let service = service(&root);
    let state = rename_batch(
        &service,
        vec![path_location(&root, "a"), path_location(&root, "b")],
        vec![path_location(&root, "z"), path_location(&root, "z")],
    )
    .await;
    assert_eq!(state, OperationStateDto::Failed);
    assert!(root.path().join("a").exists() && root.path().join("b").exists());
}

/// Task 0524: when a rename in the middle fails, the completed ones are rolled back.
#[tokio::test]
async fn a_failure_in_the_middle_rolls_the_batch_back() {
    let root = tempfile::tempdir().expect("temporary root");
    for name in ["a", "b", "c"] {
        fs::write(root.path().join(name), name).unwrap();
    }
    let service = service(&root);
    let state = rename_batch(
        &service,
        vec![
            path_location(&root, "a"),
            path_location(&root, "b"),
            path_location(&root, "c"),
        ],
        vec![
            path_location(&root, "a2"),
            // The folder does not exist, so this rename fails after the first succeeded.
            path_location(&root, "missing/b2"),
            path_location(&root, "c2"),
        ],
    )
    .await;
    assert_eq!(state, OperationStateDto::Failed);
    for name in ["a", "b", "c"] {
        assert_eq!(fs::read_to_string(root.path().join(name)).unwrap(), name);
    }
    assert!(!root.path().join("a2").exists() && !root.path().join("c2").exists());
}

/// Starts a batch rename and returns its id with the final state.
async fn rename_batch_with_id(
    service: &FileManagerService,
    sources: Vec<Location>,
    destinations: Vec<Location>,
) -> (uuid::Uuid, OperationStateDto) {
    let before = service.list_operations().len();
    let state = rename_batch(service, sources, destinations).await;
    let operations = service.list_operations();
    assert_eq!(operations.len(), before + 1);
    let id = operations
        .iter()
        .max_by_key(|operation| operation.created_at)
        .expect("the batch operation")
        .id;
    (id, state)
}

async fn undo(service: &FileManagerService, id: uuid::Uuid) -> OperationStateDto {
    let undo = service.undo_operation(id.into()).expect("undo accepted");
    wait(service, undo.id).await
}

/// Task 0524: undoing a renumber chain, a swap and a cycle puts every file back as one step.
#[tokio::test]
async fn undoing_a_chain_a_swap_and_a_cycle_restores_every_name() {
    let root = tempfile::tempdir().expect("temporary root");
    for name in ["01", "02", "03", "a", "b", "x", "y", "z"] {
        fs::write(root.path().join(name), name).unwrap();
    }
    let service = service(&root);
    let at = |names: &[&str]| {
        names
            .iter()
            .map(|name| path_location(&root, name))
            .collect::<Vec<_>>()
    };
    let cases: [(&[&str], &[&str]); 3] = [
        (&["01", "02", "03"], &["02", "03", "04"]),
        (&["a", "b"], &["b", "a"]),
        (&["x", "y", "z"], &["y", "z", "x"]),
    ];
    for (sources, targets) in cases {
        let (id, state) = rename_batch_with_id(&service, at(sources), at(targets)).await;
        assert_eq!(state, OperationStateDto::Completed);
        assert_eq!(
            undo(&service, id).await,
            OperationStateDto::Completed,
            "{sources:?}"
        );
        for name in sources {
            assert_eq!(
                fs::read_to_string(root.path().join(name)).unwrap(),
                *name,
                "{name} is back after undoing {sources:?}"
            );
        }
        assert!(!root.path().join("04").exists());
    }
    let left: Vec<_> = fs::read_dir(root.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".procyon-rename-"))
        .collect();
    assert!(left.is_empty(), "left behind: {left:?}");
}

/// Task 0524: undoing a case-only rename restores the old spelling.
#[tokio::test]
async fn undoing_a_case_only_rename_restores_the_old_case() {
    let root = tempfile::tempdir().expect("temporary root");
    fs::write(root.path().join("IMG.JPG"), b"x").unwrap();
    let service = service(&root);
    let (id, state) = rename_batch_with_id(
        &service,
        vec![path_location(&root, "IMG.JPG")],
        vec![path_location(&root, "img.jpg")],
    )
    .await;
    assert_eq!(state, OperationStateDto::Completed);
    assert_eq!(undo(&service, id).await, OperationStateDto::Completed);
    let names: Vec<_> = fs::read_dir(root.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.eq_ignore_ascii_case("img.jpg"))
        .collect();
    assert_eq!(names, ["IMG.JPG"]);
}

/// Task 0524: with "allow partial" the renames that can run do, and the failing one is reported.
#[tokio::test]
async fn allow_partial_keeps_the_renames_that_succeeded() {
    let root = tempfile::tempdir().expect("temporary root");
    for name in ["a", "b", "c"] {
        fs::write(root.path().join(name), name).unwrap();
    }
    let service = service(&root);
    let state = rename_batch_allowing(
        &service,
        vec![
            path_location(&root, "a"),
            path_location(&root, "b"),
            path_location(&root, "c"),
        ],
        vec![
            path_location(&root, "a2"),
            path_location(&root, "missing/b2"),
            path_location(&root, "c2"),
        ],
        true,
    )
    .await;
    assert_eq!(state, OperationStateDto::CompletedWithWarnings);
    assert_eq!(fs::read_to_string(root.path().join("a2")).unwrap(), "a");
    assert_eq!(fs::read_to_string(root.path().join("c2")).unwrap(), "c");
    assert_eq!(fs::read_to_string(root.path().join("b")).unwrap(), "b");
}
