//! Move integration tests confined to temporary roots.
#![expect(clippy::unwrap_used, reason = "temporary-root test setup")]

use std::{fs, time::Duration};

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_transport_dto::{
    OperationConflictPolicyDto, OperationKindDto, OperationStateDto, RuntimeKindDto,
    StartOperationRequestDto,
};

async fn wait(service: &FileManagerService, id: uuid::Uuid) -> fm_transport_dto::OperationDto {
    for _ in 0..2000 {
        let operation = service.get_operation(id.into()).unwrap();
        if matches!(
            operation.state,
            OperationStateDto::Cancelled | OperationStateDto::Completed | OperationStateDto::Failed
        ) {
            return operation;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("move did not finish")
}

#[tokio::test]
async fn failed_cross_volume_fallback_never_deletes_the_source() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source.txt");
    let destination = root.path().join("destination");
    fs::write(&source, b"source").unwrap();
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("source.txt"), b"existing").unwrap();
    let service = FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    );
    service.force_cross_volume_moves_for_tests(true);

    let started = start_move(&service, &source, &destination);
    for _ in 0..2000 {
        if service.get_operation(started.id.into()).unwrap().state
            == OperationStateDto::WaitingForConflictResolution
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        service.get_operation(started.id.into()).unwrap().state,
        OperationStateDto::WaitingForConflictResolution
    );
    service.cancel_operation(started.id.into()).unwrap();
    let result = wait(&service, started.id).await;

    assert_eq!(result.state, OperationStateDto::Cancelled);
    assert_eq!(fs::read(&source).unwrap(), b"source");
    assert_eq!(
        fs::read(destination.join("source.txt")).unwrap(),
        b"existing"
    );
}

#[tokio::test]
async fn cancelling_cross_volume_fallback_leaves_the_source_tree() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let destination = root.path().join("destination");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&destination).unwrap();
    for index in 0..2_000 {
        fs::write(source.join(format!("f{index:04}")), b"data").unwrap();
    }
    let service = FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    );
    service.force_cross_volume_moves_for_tests(true);

    let started = start_move(&service, &source, &destination);
    loop {
        let operation = service.get_operation(started.id.into()).unwrap();
        if operation.state == OperationStateDto::Running {
            service.cancel_operation(started.id.into()).unwrap();
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let result = wait(&service, started.id).await;

    assert_eq!(result.state, OperationStateDto::Cancelled);
    assert!(source.is_dir());
    assert_eq!(fs::read_dir(&source).unwrap().count(), 2_000);
}

fn start_move(
    service: &FileManagerService,
    source: &std::path::Path,
    destination: &std::path::Path,
) -> fm_transport_dto::OperationDto {
    start_move_with(
        service,
        source,
        destination,
        OperationConflictPolicyDto::Ask,
    )
}

fn start_move_with(
    service: &FileManagerService,
    source: &std::path::Path,
    destination: &std::path::Path,
    conflict_policy: OperationConflictPolicyDto,
) -> fm_transport_dto::OperationDto {
    service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Move,
                sources: vec![Location::from_native_path(source).unwrap().into()],
                destination: Some(Location::from_native_path(destination).unwrap().into()),
                destinations: vec![],
                conflict_policy,
                name: None,
                archive_format: None,
                archive_compression_level: None,
                archive_options: None,
                create_intermediate_directories: false,
                initial_content: None,
                skip_space_check: false,
                image_metadata_edit: None,
                photo_write_back: None,
                attribute_change: None,
                split_file: None,
                geo_transform: None,
                symlink_policy: Default::default(),
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer: false,
                keep_modified_times: None,
                allow_partial: false,
            },
            None,
        )
        .unwrap()
}

#[tokio::test]
async fn moves_a_unicode_directory_to_another_directory() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("資料");
    let destination = root.path().join("destination");
    fs::create_dir_all(source.join("child")).unwrap();
    fs::write(source.join("child/file.txt"), b"data").unwrap();
    fs::create_dir(&destination).unwrap();
    let service = FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    );

    let started = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Move,
                sources: vec![Location::from_native_path(&source).unwrap().into()],
                destination: Some(Location::from_native_path(&destination).unwrap().into()),
                destinations: vec![],
                conflict_policy: OperationConflictPolicyDto::Ask,
                name: None,
                archive_format: None,
                archive_compression_level: None,
                archive_options: None,
                create_intermediate_directories: false,
                initial_content: None,
                skip_space_check: false,
                image_metadata_edit: None,
                photo_write_back: None,
                attribute_change: None,
                split_file: None,
                geo_transform: None,
                symlink_policy: Default::default(),
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer: false,
                keep_modified_times: None,
                allow_partial: false,
            },
            None,
        )
        .unwrap();

    let result = wait(&service, started.id).await;
    assert_eq!(result.state, OperationStateDto::Completed);
    assert!(!source.exists());
    assert_eq!(
        fs::read(destination.join("資料/child/file.txt")).unwrap(),
        b"data"
    );
}

#[tokio::test]
async fn forced_cross_volume_move_copies_then_deletes_the_source() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source.txt");
    let destination = root.path().join("destination");
    fs::write(&source, b"cross-volume").unwrap();
    fs::create_dir(&destination).unwrap();
    let service = FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    );
    service.force_cross_volume_moves_for_tests(true);

    let started = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Move,
                sources: vec![Location::from_native_path(&source).unwrap().into()],
                destination: Some(Location::from_native_path(&destination).unwrap().into()),
                destinations: vec![],
                conflict_policy: OperationConflictPolicyDto::Ask,
                name: None,
                archive_format: None,
                archive_compression_level: None,
                archive_options: None,
                create_intermediate_directories: false,
                initial_content: None,
                skip_space_check: false,
                image_metadata_edit: None,
                photo_write_back: None,
                attribute_change: None,
                split_file: None,
                geo_transform: None,
                symlink_policy: Default::default(),
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer: false,
                keep_modified_times: None,
                allow_partial: false,
            },
            None,
        )
        .unwrap();

    let result = wait(&service, started.id).await;
    assert_eq!(result.state, OperationStateDto::Completed);
    assert!(!source.exists());
    assert_eq!(
        fs::read(destination.join("source.txt")).unwrap(),
        b"cross-volume"
    );
}

fn forced_service(root: &std::path::Path) -> FileManagerService {
    let service = FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.join("workspaces"),
        root.join("settings"),
    );
    service.force_cross_volume_moves_for_tests(true);
    service
}

#[tokio::test]
async fn fallback_move_keeps_a_root_skipped_at_a_conflict() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("kept.txt");
    let destination = root.path().join("destination");
    fs::write(&source, b"source-kept").unwrap();
    fs::create_dir_all(&destination).unwrap();
    fs::write(destination.join("kept.txt"), b"existing").unwrap();
    let service = forced_service(root.path());

    let started = start_move_with(
        &service,
        &source,
        &destination,
        OperationConflictPolicyDto::Skip,
    );
    let _ = wait(&service, started.id).await;

    assert_eq!(fs::read(&source).unwrap(), b"source-kept");
    assert_eq!(fs::read(destination.join("kept.txt")).unwrap(), b"existing");
}

#[tokio::test]
async fn fallback_move_keeps_a_skipped_directory_tree() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("tree");
    let destination = root.path().join("destination");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("a.txt"), b"a").unwrap();
    fs::create_dir_all(destination.join("tree")).unwrap();
    fs::write(destination.join("tree/other.txt"), b"existing").unwrap();
    let service = forced_service(root.path());

    let started = start_move_with(
        &service,
        &source,
        &destination,
        OperationConflictPolicyDto::Skip,
    );
    let _ = wait(&service, started.id).await;

    // Whatever the destination ended up holding, a source file never copied must remain.
    assert!(
        source.join("a.txt").exists() || destination.join("tree/a.txt").exists(),
        "a.txt exists nowhere"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn fallback_move_keeps_an_unreadable_child() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("tree");
    let destination = root.path().join("destination");
    fs::create_dir_all(&source).unwrap();
    fs::create_dir(&destination).unwrap();
    fs::write(source.join("ok.txt"), b"ok").unwrap();
    fs::write(source.join("secret.txt"), b"secret").unwrap();
    fs::set_permissions(source.join("secret.txt"), fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(source.join("secret.txt")).is_ok() {
        return; // running as a user that ignores permissions
    }
    let service = forced_service(root.path());

    let started = start_move(&service, &source, &destination);
    let _ = wait(&service, started.id).await;

    fs::set_permissions(source.join("secret.txt"), fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(fs::read(source.join("secret.txt")).unwrap(), b"secret");
}

/// Task 0491: the root directory is merged (Overwrite) but one child is skipped at its own
/// conflict; the skipped child was never copied, so its source must survive.
#[tokio::test]
async fn fallback_move_keeps_a_child_the_person_skipped() {
    use fm_transport_dto::{ConflictResolutionDto, ResolveOperationConflictRequestDto};
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("tree");
    let destination = root.path().join("destination");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("kept.txt"), b"source-kept").unwrap();
    fs::write(source.join("moved.txt"), b"source-moved").unwrap();
    fs::create_dir_all(destination.join("tree")).unwrap();
    fs::write(destination.join("tree/kept.txt"), b"existing").unwrap();
    let service = forced_service(root.path());

    let started = start_move(&service, &source, &destination);
    let mut answers = vec![
        ConflictResolutionDto::Skip,
        ConflictResolutionDto::Overwrite,
    ];
    let mut result = None;
    for _ in 0..2000 {
        let operation = service.get_operation(started.id.into()).unwrap();
        match operation.state {
            OperationStateDto::WaitingForConflictResolution => {
                if let Some(resolution) = answers.pop() {
                    service
                        .resolve_operation_conflict(
                            started.id.into(),
                            ResolveOperationConflictRequestDto {
                                resolution,
                                apply_to_all_similar: false,
                            },
                        )
                        .unwrap();
                }
            }
            OperationStateDto::Completed
            | OperationStateDto::Failed
            | OperationStateDto::Cancelled => {
                result = Some(operation);
                break;
            }
            _ => {}
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let result = result.expect("move finished");

    assert_eq!(result.state, OperationStateDto::Completed, "{result:?}");
    assert_eq!(
        fs::read(destination.join("tree/kept.txt")).unwrap(),
        b"existing"
    );
    assert_eq!(
        fs::read(source.join("kept.txt")).unwrap(),
        b"source-kept",
        "a skipped child must stay at the source"
    );
    assert!(!source.join("moved.txt").exists());
    assert_eq!(
        fs::read(destination.join("tree/moved.txt")).unwrap(),
        b"source-moved"
    );
}
