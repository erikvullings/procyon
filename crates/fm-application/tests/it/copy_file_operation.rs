//! Single-file copy integration tests confined to temporary roots.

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

async fn copy(
    service: &FileManagerService,
    source: Location,
    destination_directory: Location,
    conflict_policy: OperationConflictPolicyDto,
) -> fm_transport_dto::OperationDto {
    copy_verified(
        service,
        source,
        destination_directory,
        conflict_policy,
        false,
    )
    .await
}

async fn copy_verified(
    service: &FileManagerService,
    source: Location,
    destination_directory: Location,
    conflict_policy: OperationConflictPolicyDto,
    verify_transfer: bool,
) -> fm_transport_dto::OperationDto {
    let operation = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Copy,
                sources: vec![source.into()],
                destination: Some(destination_directory.into()),
                destinations: vec![],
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
                permanent_delete_confirmed: false,
                override_read_only: false,
                link: None,
                verify_transfer,
                keep_modified_times: None,
                keep_windows_metadata: None,
                allow_partial: false,
            },
            None,
        )
        .expect("accepted");
    for _ in 0..200 {
        let current = service
            .get_operation(operation.id.into())
            .expect("operation");
        if matches!(
            current.state,
            OperationStateDto::Completed
                | OperationStateDto::CompletedWithWarnings
                | OperationStateDto::Failed
                | OperationStateDto::WaitingForConflictResolution
        ) {
            return current;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("operation did not finish")
}

#[tokio::test]
async fn copies_zero_and_large_files_with_byte_and_item_totals() {
    let root = tempfile::tempdir().expect("temporary root");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    fs::write(root.path().join("empty.bin"), []).unwrap();
    fs::write(root.path().join("large.bin"), vec![0x5a; 8 * 1024 * 1024]).unwrap();
    let service = service(&root);

    for (name, size) in [("empty.bin", 0_u64), ("large.bin", 8 * 1024 * 1024)] {
        let operation = copy(
            &service,
            Location::from_native_path(&root.path().join(name)).unwrap(),
            Location::from_native_path(&destination).unwrap(),
            OperationConflictPolicyDto::Ask,
        )
        .await;
        assert_eq!(operation.state, OperationStateDto::Completed);
        assert_eq!(operation.progress.total_items, Some(1));
        assert_eq!(operation.progress.completed_items, 1);
        assert_eq!(operation.progress.total_bytes, Some(size));
        assert_eq!(operation.progress.completed_bytes, size);
        assert_eq!(fs::metadata(destination.join(name)).unwrap().len(), size);
    }
}

#[tokio::test]
async fn copies_multiple_selected_sources_in_one_operation() {
    let root = tempfile::tempdir().expect("temporary root");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let first = root.path().join("first.txt");
    let second = root.path().join("second.txt");
    fs::write(&first, b"first").unwrap();
    fs::write(&second, b"second").unwrap();
    let service = service(&root);

    let started = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Copy,
                sources: vec![
                    Location::from_native_path(&first).unwrap().into(),
                    Location::from_native_path(&second).unwrap().into(),
                ],
                destination: Some(Location::from_native_path(&destination).unwrap().into()),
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
    for _ in 0..200 {
        let operation = service.get_operation(started.id.into()).expect("operation");
        if matches!(
            operation.state,
            OperationStateDto::Completed | OperationStateDto::Failed
        ) {
            assert_eq!(operation.state, OperationStateDto::Completed);
            assert_eq!(operation.progress.completed_items, 2);
            assert_eq!(fs::read(destination.join("first.txt")).unwrap(), b"first");
            assert_eq!(fs::read(destination.join("second.txt")).unwrap(), b"second");
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("operation did not finish")
}

#[tokio::test]
async fn skips_a_stale_source_and_copies_the_remaining_selection() {
    let root = tempfile::tempdir().expect("temporary root");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let present = root.path().join("present.txt");
    fs::write(&present, b"present").unwrap();
    let service = service(&root);
    let started = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Copy,
                sources: vec![
                    Location::from_native_path(&present).unwrap().into(),
                    Location::from_native_path(&root.path().join("gone.txt"))
                        .unwrap()
                        .into(),
                ],
                destination: Some(Location::from_native_path(&destination).unwrap().into()),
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
    for _ in 0..200 {
        let operation = service.get_operation(started.id.into()).expect("operation");
        if matches!(
            operation.state,
            OperationStateDto::CompletedWithWarnings | OperationStateDto::Failed
        ) {
            assert_eq!(operation.state, OperationStateDto::CompletedWithWarnings);
            assert_eq!(
                fs::read(destination.join("present.txt")).unwrap(),
                b"present"
            );
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("operation did not finish")
}

#[tokio::test]
async fn ask_collision_waits_without_overwriting_the_destination() {
    let root = tempfile::tempdir().expect("temporary root");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    fs::write(root.path().join("same.txt"), b"source").unwrap();
    fs::write(destination.join("same.txt"), b"existing").unwrap();
    let service = service(&root);

    let operation = copy(
        &service,
        Location::from_native_path(&root.path().join("same.txt")).unwrap(),
        Location::from_native_path(&destination).unwrap(),
        OperationConflictPolicyDto::Ask,
    )
    .await;

    assert_eq!(
        operation.state,
        OperationStateDto::WaitingForConflictResolution
    );
    assert_eq!(fs::read(destination.join("same.txt")).unwrap(), b"existing");
    service.cancel_operation(operation.id.into()).unwrap();
}

#[tokio::test]
async fn explicit_overwrite_and_rename_new_policies_are_safe() {
    let root = tempfile::tempdir().expect("temporary root");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    fs::write(root.path().join("same.txt"), b"source").unwrap();
    fs::write(destination.join("same.txt"), b"existing").unwrap();
    let service = service(&root);
    let source = Location::from_native_path(&root.path().join("same.txt")).unwrap();
    let target = Location::from_native_path(&destination).unwrap();

    assert_eq!(
        copy(
            &service,
            source.clone(),
            target.clone(),
            OperationConflictPolicyDto::RenameNew
        )
        .await
        .state,
        OperationStateDto::Completed
    );
    assert_eq!(
        fs::read(destination.join("same (copy 1).txt")).unwrap(),
        b"source"
    );
    assert_eq!(
        copy(
            &service,
            source,
            target,
            OperationConflictPolicyDto::Overwrite
        )
        .await
        .state,
        OperationStateDto::Completed
    );
    assert_eq!(fs::read(destination.join("same.txt")).unwrap(), b"source");
}

#[tokio::test]
async fn preserves_modified_time_and_unix_permissions() {
    let root = tempfile::tempdir().expect("temporary root");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let source_path = root.path().join("metadata.bin");
    fs::write(&source_path, b"metadata").unwrap();
    let source_file = fs::OpenOptions::new()
        .write(true)
        .open(&source_path)
        .unwrap();
    let modified = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    source_file
        .set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&source_path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    let service = service(&root);

    let operation = copy(
        &service,
        Location::from_native_path(&source_path).unwrap(),
        Location::from_native_path(&destination).unwrap(),
        OperationConflictPolicyDto::Ask,
    )
    .await;

    assert_eq!(operation.state, OperationStateDto::Completed);
    let copied = fs::metadata(destination.join("metadata.bin")).unwrap();
    assert_eq!(copied.modified().unwrap(), modified);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(copied.permissions().mode() & 0o777, 0o640);
    }
}

#[tokio::test]
async fn a_missing_single_source_finishes_with_a_warning_without_creating_a_destination() {
    let root = tempfile::tempdir().expect("temporary root");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let service = service(&root);

    let operation = copy(
        &service,
        Location::from_native_path(&root.path().join("vanished.bin")).unwrap(),
        Location::from_native_path(&destination).unwrap(),
        OperationConflictPolicyDto::Ask,
    )
    .await;

    assert_eq!(operation.state, OperationStateDto::CompletedWithWarnings);
    assert_eq!(fs::read_dir(destination).unwrap().count(), 0);
}

#[tokio::test]
async fn pause_and_resume_large_copy_retains_planned_totals() {
    let root = tempfile::tempdir().expect("temporary root");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let source_path = root.path().join("large-pause.bin");
    fs::File::create(&source_path)
        .unwrap()
        .set_len(128 * 1024 * 1024)
        .unwrap();
    let service = service(&root);
    let operation = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Copy,
                sources: vec![Location::from_native_path(&source_path).unwrap().into()],
                destination: Some(Location::from_native_path(&destination).unwrap().into()),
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
        .unwrap();
    loop {
        let current = service.get_operation(operation.id.into()).unwrap();
        if current.state == OperationStateDto::Running {
            service.pause_operation(operation.id.into()).unwrap();
            break;
        }
        assert!(
            !matches!(
                current.state,
                OperationStateDto::Cancelled
                    | OperationStateDto::Completed
                    | OperationStateDto::CompletedWithWarnings
                    | OperationStateDto::Failed
            ),
            "copy completed before it could pause"
        );
        tokio::task::yield_now().await;
    }

    let paused = service.get_operation(operation.id.into()).unwrap();
    assert_eq!(paused.state, OperationStateDto::Paused);
    assert_eq!(paused.progress.total_items, Some(1));
    assert_eq!(paused.progress.total_bytes, Some(128 * 1024 * 1024));
    // A pause that lands after the last checkpoint does not stop the publish, so the file may
    // already be there on a fast disk; it is never there in part.
    if let Ok(published) = fs::metadata(destination.join("large-pause.bin")) {
        assert_eq!(published.len(), 128 * 1024 * 1024);
    }

    service.resume_operation(operation.id.into()).unwrap();
    loop {
        let current = service.get_operation(operation.id.into()).unwrap();
        if matches!(
            current.state,
            OperationStateDto::Cancelled
                | OperationStateDto::Completed
                | OperationStateDto::CompletedWithWarnings
                | OperationStateDto::Failed
        ) {
            assert_eq!(current.state, OperationStateDto::Completed);
            assert_eq!(current.progress.completed_items, 1);
            assert_eq!(current.progress.total_items, Some(1));
            assert_eq!(current.progress.completed_bytes, 128 * 1024 * 1024);
            assert_eq!(current.progress.total_bytes, Some(128 * 1024 * 1024));
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

#[tokio::test]
async fn verified_copy_reports_how_many_files_matched_in_the_operation_history() {
    let root = tempfile::tempdir().expect("temporary root");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    fs::write(
        root.path().join("photo.bin"),
        vec![0x42; 3 * 1024 * 1024 + 17],
    )
    .unwrap();
    let service = service(&root);

    let verified = copy_verified(
        &service,
        Location::from_native_path(&root.path().join("photo.bin")).unwrap(),
        Location::from_native_path(&destination).unwrap(),
        OperationConflictPolicyDto::Ask,
        true,
    )
    .await;

    assert_eq!(verified.state, OperationStateDto::Completed);
    let summary = verified.verification.expect("verification was requested");
    assert_eq!(
        (summary.verified, summary.mismatched, summary.not_verified),
        (1, 0, 0)
    );
    assert_eq!(
        fs::read(destination.join("photo.bin")).unwrap().len(),
        3 * 1024 * 1024 + 17
    );

    // Not requested: nothing is reported, so history stays quiet for ordinary copies.
    fs::write(root.path().join("plain.bin"), b"plain").unwrap();
    let plain = copy(
        &service,
        Location::from_native_path(&root.path().join("plain.bin")).unwrap(),
        Location::from_native_path(&destination).unwrap(),
        OperationConflictPolicyDto::Ask,
    )
    .await;
    assert!(plain.verification.is_none());
}

/// Task 0492: cancelling a big local copy takes effect inside the file and leaves no partial
/// destination. On a clone-capable volume (APFS) the copy finishes instantly instead, which is the
/// other acceptable outcome: a clone is atomic.
#[tokio::test]
async fn cancelling_a_large_local_copy_stops_it_inside_the_file_and_leaves_nothing() {
    let root = tempfile::tempdir().expect("temporary root");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let source = root.path().join("large.bin");
    fs::write(&source, vec![0x5a; 256 * 1024 * 1024]).unwrap();
    let service = service(&root);
    let started = service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Copy,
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
    tokio::time::sleep(Duration::from_millis(100)).await;
    let cancelled_at = std::time::Instant::now();
    let _ = service.cancel_operation(started.id.into());

    let mut last = None;
    while cancelled_at.elapsed() < Duration::from_secs(5) {
        let current = service.get_operation(started.id.into()).expect("operation");
        if matches!(
            current.state,
            OperationStateDto::Cancelled | OperationStateDto::Completed
        ) {
            last = Some(current);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let finished = last.expect("the operation ended within 5 s of the cancel");

    if finished.state == OperationStateDto::Cancelled {
        assert!(
            cancelled_at.elapsed() < Duration::from_secs(1),
            "cancel took {:?}",
            cancelled_at.elapsed()
        );
    }
    // Whatever the outcome, only the finished file may exist: never a partial or a temporary.
    for entry in fs::read_dir(&destination).unwrap() {
        let entry = entry.unwrap();
        assert_eq!(entry.file_name(), "large.bin", "stray file {entry:?}");
        assert_eq!(entry.metadata().unwrap().len(), 256 * 1024 * 1024);
    }
}

/// Task 0494: a streamed local copy carries the source's extended attributes (Finder tags, the
/// quarantine flag, POSIX ACLs on Linux).
#[cfg(unix)]
#[tokio::test]
async fn a_local_copy_keeps_the_extended_attributes() {
    let root = tempfile::tempdir().expect("temporary root");
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let source = root.path().join("tagged.txt");
    fs::write(&source, vec![0x42; 2 * 1024 * 1024 + 5]).unwrap();
    if xattr::set(&source, "user.procyon.tag", b"red").is_err() {
        return; // This temporary directory's filesystem has no user attributes.
    }
    let service = service(&root);

    let copied = copy(
        &service,
        Location::from_native_path(&source).unwrap(),
        Location::from_native_path(&destination).unwrap(),
        OperationConflictPolicyDto::Ask,
    )
    .await;

    assert_eq!(copied.state, OperationStateDto::Completed);
    assert_eq!(
        xattr::get(destination.join("tagged.txt"), "user.procyon.tag")
            .unwrap()
            .as_deref(),
        Some(&b"red"[..])
    );
}
