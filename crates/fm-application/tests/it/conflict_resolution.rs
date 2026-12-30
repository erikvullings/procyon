//! End-to-end conflict policy and decision tests confined to temporary roots.
#![expect(clippy::unwrap_used, reason = "temporary-root test setup")]

use std::{fs, time::Duration};

use fm_application::FileManagerService;
use fm_domain::Location;
use fm_events::{BackendEventPayload, SessionId, SubscriptionEvent};
use fm_transport_dto::{
    ConflictResolutionDto, OperationConflictPolicyDto, OperationKindDto, OperationStateDto,
    ResolveOperationConflictRequestDto, RuntimeKindDto, StartOperationRequestDto,
};

fn service(root: &tempfile::TempDir) -> FileManagerService {
    FileManagerService::new(
        RuntimeKindDto::BrowserServer,
        root.path().join("workspaces"),
        root.path().join("settings"),
    )
}

fn start_copy(
    service: &FileManagerService,
    sources: &[&std::path::Path],
    destination: &std::path::Path,
    policy: OperationConflictPolicyDto,
) -> fm_transport_dto::OperationDto {
    service
        .start_operation(
            StartOperationRequestDto {
                operation_type: OperationKindDto::Copy,
                sources: sources
                    .iter()
                    .map(|path| Location::from_native_path(path).unwrap().into())
                    .collect(),
                destination: Some(Location::from_native_path(destination).unwrap().into()),
                destinations: vec![],
                conflict_policy: policy,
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
        .unwrap()
}

/// How long to tolerate *no progress at all* before giving up. A fixed wall-clock budget for the
/// whole wait was flaky under CPU contention (a 2,000-item operation genuinely still advancing,
/// just slower than usual, would get killed by an unrelated timer) - this only fails when the
/// operation has truly stalled, so it stays fast in the common case and robust under load.
const STALL_TIMEOUT: Duration = Duration::from_secs(20);

async fn wait_for_state(
    service: &FileManagerService,
    id: uuid::Uuid,
    expected: OperationStateDto,
) -> fm_transport_dto::OperationDto {
    let mut last;
    let mut last_progress = None;
    let mut last_progress_change = tokio::time::Instant::now();
    loop {
        let operation = service.get_operation(id.into()).unwrap();
        if operation.state == expected {
            return operation;
        }
        let reached_other_terminal_state = matches!(
            operation.state,
            OperationStateDto::Completed
                | OperationStateDto::CompletedWithWarnings
                | OperationStateDto::Failed
                | OperationStateDto::Cancelled
        );
        let progress = (
            operation.progress.completed_items,
            operation.progress.completed_bytes,
        );
        if last_progress != Some(progress) {
            last_progress = Some(progress);
            last_progress_change = tokio::time::Instant::now();
        }
        last = Some(operation);
        if reached_other_terminal_state || last_progress_change.elapsed() > STALL_TIMEOUT {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let mut sub = service
        .event_bus()
        .subscribe_all_workspaces(SessionId::new("diagnostic"), Some(0));
    let mut failure_message = None;
    while let Ok(Ok(SubscriptionEvent::Event(envelope))) =
        tokio::time::timeout(Duration::from_millis(200), sub.recv()).await
    {
        if let BackendEventPayload::OperationFailed { message, .. } = &envelope.payload {
            failure_message = Some(message.clone());
            break;
        }
    }
    panic!(
        "operation did not reach {expected:?}; last observed: {last:?}; failure_message={failure_message:?}"
    )
}

#[tokio::test]
async fn ask_emits_both_entries_and_applies_the_requested_one_shot_decision() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let source = root.path().join("same.txt");
    fs::write(&source, b"source").unwrap();
    fs::write(destination.join("same.txt"), b"destination").unwrap();
    let service = service(&root);
    let mut events = service
        .event_bus()
        .subscribe_all_workspaces(SessionId::new("test"), None);

    let operation = start_copy(
        &service,
        &[&source],
        &destination,
        OperationConflictPolicyDto::Ask,
    );
    wait_for_state(
        &service,
        operation.id,
        OperationStateDto::WaitingForConflictResolution,
    )
    .await;

    let conflict = loop {
        if let SubscriptionEvent::Event(event) = events.recv().await.unwrap()
            && let BackendEventPayload::OperationConflict { conflict } = event.payload
        {
            break conflict;
        }
    };
    assert_eq!(conflict.source.name, "same.txt");
    assert_eq!(conflict.source.size, Some(6));
    assert!(conflict.source.modified_at.is_some());
    assert_eq!(conflict.destination.name, "same.txt");
    assert_eq!(conflict.destination.size, Some(11));
    assert!(conflict.destination.modified_at.is_some());

    service
        .resolve_operation_conflict(
            operation.id.into(),
            ResolveOperationConflictRequestDto {
                resolution: ConflictResolutionDto::RenameNew,
                apply_to_all_similar: false,
            },
        )
        .unwrap();
    wait_for_state(&service, operation.id, OperationStateDto::Completed).await;
    assert_eq!(
        fs::read(destination.join("same.txt")).unwrap(),
        b"destination"
    );
    assert_eq!(
        fs::read(destination.join("same (copy 1).txt")).unwrap(),
        b"source"
    );
}

#[tokio::test]
async fn skip_and_apply_to_all_leave_every_existing_file_unchanged() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let source = root.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::create_dir(destination.join("source")).unwrap();
    for name in ["first.txt", "second.txt"] {
        fs::write(source.join(name), b"source").unwrap();
        fs::write(destination.join("source").join(name), b"existing").unwrap();
    }
    let service = service(&root);
    let operation = start_copy(
        &service,
        &[&source],
        &destination,
        OperationConflictPolicyDto::Ask,
    );
    wait_for_state(
        &service,
        operation.id,
        OperationStateDto::WaitingForConflictResolution,
    )
    .await;
    service
        .resolve_operation_conflict(
            operation.id.into(),
            ResolveOperationConflictRequestDto {
                resolution: ConflictResolutionDto::Skip,
                apply_to_all_similar: true,
            },
        )
        .unwrap();

    let completed = wait_for_state(&service, operation.id, OperationStateDto::Completed).await;
    // Skipping the conflicting directory skips its entire subtree.
    assert_eq!(completed.progress.completed_items, 1);
    assert_eq!(completed.progress.completed_bytes, 0);
    assert_eq!(
        fs::read(destination.join("source/first.txt")).unwrap(),
        b"existing"
    );
    assert_eq!(
        fs::read(destination.join("source/second.txt")).unwrap(),
        b"existing"
    );
}

#[tokio::test]
async fn a_file_never_replaces_a_directory_even_with_overwrite() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    fs::create_dir_all(destination.join("same")).unwrap();
    let source = root.path().join("same");
    fs::write(&source, b"file").unwrap();
    let service = service(&root);

    let operation = start_copy(
        &service,
        &[&source],
        &destination,
        OperationConflictPolicyDto::Overwrite,
    );
    wait_for_state(&service, operation.id, OperationStateDto::Failed).await;
    assert!(destination.join("same").is_dir());
}

#[tokio::test]
async fn reconnect_republishes_a_pending_conflict_and_cancel_keeps_the_operation_safe() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let source = root.path().join("same.txt");
    fs::write(&source, b"source").unwrap();
    fs::write(destination.join("same.txt"), b"existing").unwrap();
    let service = service(&root);
    let operation = start_copy(
        &service,
        &[&source],
        &destination,
        OperationConflictPolicyDto::Ask,
    );
    wait_for_state(
        &service,
        operation.id,
        OperationStateDto::WaitingForConflictResolution,
    )
    .await;
    let mut reconnected = service
        .event_bus()
        .subscribe_all_workspaces(SessionId::new("reconnected"), None);
    service.republish_pending_operation_conflicts();
    let event = reconnected.recv().await.unwrap();
    assert!(matches!(
        event,
        SubscriptionEvent::Event(event)
            if matches!(event.payload, BackendEventPayload::OperationConflict { .. })
    ));
    service
        .resolve_operation_conflict(
            operation.id.into(),
            ResolveOperationConflictRequestDto {
                resolution: ConflictResolutionDto::CancelOperation,
                apply_to_all_similar: false,
            },
        )
        .unwrap();
    wait_for_state(&service, operation.id, OperationStateDto::Cancelled).await;
    assert_eq!(fs::read(destination.join("same.txt")).unwrap(), b"existing");
}

#[tokio::test]
async fn a_destination_appearing_after_planning_is_resolved_like_an_initial_conflict() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    // The big tree keeps the operation busy, so the conflicting `late` source is still unexecuted
    // when the destination appears, however quickly planning finishes.
    let big = root.path().join("big");
    fs::create_dir(&big).unwrap();
    for index in 0..4_000 {
        fs::write(big.join(format!("{index:04}.txt")), b"data").unwrap();
    }
    let source = root.path().join("late");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("0000.txt"), b"data").unwrap();
    let service = service(&root);
    let operation = start_copy(
        &service,
        &[&big, &source],
        &destination,
        OperationConflictPolicyDto::Ask,
    );
    for _ in 0..10_000 {
        if service.get_operation(operation.id.into()).unwrap().state != OperationStateDto::Queued {
            break;
        }
        tokio::task::yield_now().await;
    }
    fs::create_dir(destination.join("late")).unwrap();
    fs::write(destination.join("late/appeared.txt"), b"appeared late").unwrap();

    wait_for_state(
        &service,
        operation.id,
        OperationStateDto::WaitingForConflictResolution,
    )
    .await;
    service
        .resolve_operation_conflict(
            operation.id.into(),
            ResolveOperationConflictRequestDto {
                resolution: ConflictResolutionDto::Overwrite,
                apply_to_all_similar: false,
            },
        )
        .unwrap();
    wait_for_state(&service, operation.id, OperationStateDto::Completed).await;
    assert_eq!(fs::read_dir(destination.join("late")).unwrap().count(), 2);
}

#[tokio::test]
async fn rename_existing_moves_the_old_file_aside_and_the_new_one_takes_its_name() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let source = root.path().join("same.txt");
    fs::write(&source, b"source").unwrap();
    fs::write(destination.join("same.txt"), b"destination").unwrap();
    let service = service(&root);

    let operation = start_copy(
        &service,
        &[&source],
        &destination,
        OperationConflictPolicyDto::Ask,
    );
    wait_for_state(
        &service,
        operation.id,
        OperationStateDto::WaitingForConflictResolution,
    )
    .await;
    service
        .resolve_operation_conflict(
            operation.id.into(),
            ResolveOperationConflictRequestDto {
                resolution: ConflictResolutionDto::RenameExisting,
                apply_to_all_similar: false,
            },
        )
        .unwrap();
    wait_for_state(&service, operation.id, OperationStateDto::Completed).await;

    assert_eq!(fs::read(destination.join("same.txt")).unwrap(), b"source");
    assert_eq!(
        fs::read(destination.join("same (copy 1).txt")).unwrap(),
        b"destination"
    );
}

fn patterned(len: usize) -> Vec<u8> {
    (0..len).map(|index| (index % 251) as u8).collect()
}

async fn resolve(
    service: &FileManagerService,
    operation: &fm_transport_dto::OperationDto,
    resolution: ConflictResolutionDto,
) {
    service
        .resolve_operation_conflict(
            operation.id.into(),
            ResolveOperationConflictRequestDto {
                resolution,
                apply_to_all_similar: false,
            },
        )
        .unwrap();
}

#[tokio::test]
async fn resume_appends_the_rest_to_a_destination_that_is_the_start_of_the_source() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let source = root.path().join("big.bin");
    let content = patterned(300_000);
    fs::write(&source, &content).unwrap();
    fs::write(destination.join("big.bin"), &content[..120_000]).unwrap();
    let service = service(&root);

    let operation = start_copy(
        &service,
        &[&source],
        &destination,
        OperationConflictPolicyDto::Ask,
    );
    wait_for_state(
        &service,
        operation.id,
        OperationStateDto::WaitingForConflictResolution,
    )
    .await;
    resolve(&service, &operation, ConflictResolutionDto::Resume).await;
    wait_for_state(&service, operation.id, OperationStateDto::Completed).await;
    assert_eq!(fs::read(destination.join("big.bin")).unwrap(), content);

    // Undo cuts the file back to what it was before the copy appended to it.
    let undo = service.undo_operation(operation.id.into()).unwrap();
    wait_for_state(&service, undo.id, OperationStateDto::Completed).await;
    assert_eq!(
        fs::read(destination.join("big.bin")).unwrap(),
        &content[..120_000]
    );
}

#[tokio::test]
async fn resume_refuses_a_destination_that_is_not_the_start_of_the_source_and_asks_again() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let source = root.path().join("big.bin");
    let content = patterned(300_000);
    fs::write(&source, &content).unwrap();
    let mut other = content[..120_000].to_vec();
    other[70_000] ^= 0xff;
    fs::write(destination.join("big.bin"), &other).unwrap();
    let service = service(&root);

    let operation = start_copy(
        &service,
        &[&source],
        &destination,
        OperationConflictPolicyDto::Ask,
    );
    wait_for_state(
        &service,
        operation.id,
        OperationStateDto::WaitingForConflictResolution,
    )
    .await;
    resolve(&service, &operation, ConflictResolutionDto::Resume).await;
    // The prefix differs: the destination is untouched and the question comes back.
    tokio::time::sleep(Duration::from_millis(300)).await;
    wait_for_state(
        &service,
        operation.id,
        OperationStateDto::WaitingForConflictResolution,
    )
    .await;
    assert_eq!(fs::read(destination.join("big.bin")).unwrap(), other);
    resolve(&service, &operation, ConflictResolutionDto::Overwrite).await;
    // The refused resume is reported as a warning on the otherwise finished copy.
    wait_for_state(
        &service,
        operation.id,
        OperationStateDto::CompletedWithWarnings,
    )
    .await;
    assert_eq!(fs::read(destination.join("big.bin")).unwrap(), content);
}

#[tokio::test]
async fn a_merged_directory_takes_a_different_choice_for_each_conflicting_file() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    let existing = destination.join("folder");
    fs::create_dir_all(&existing).unwrap();
    let source = root.path().join("folder");
    fs::create_dir(&source).unwrap();
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        fs::write(source.join(name), format!("new {name}")).unwrap();
    }
    for name in ["a.txt", "b.txt", "c.txt"] {
        fs::write(existing.join(name), format!("old {name}")).unwrap();
    }
    let service = service(&root);
    let mut events = service
        .event_bus()
        .subscribe_all_workspaces(SessionId::new("mixed"), None);

    let operation = start_copy(
        &service,
        &[&source],
        &destination,
        OperationConflictPolicyDto::Ask,
    );
    // Each conflict is answered by name: merge the folder, overwrite a, skip b, keep both of c.
    let mut asked = Vec::new();
    while asked.len() < 4 {
        let SubscriptionEvent::Event(event) = events.recv().await.unwrap() else {
            continue;
        };
        let BackendEventPayload::OperationConflict { conflict } = event.payload else {
            continue;
        };
        let name = conflict.source.name.clone();
        let resolution = match name.as_str() {
            "folder" | "a.txt" => ConflictResolutionDto::Overwrite,
            "b.txt" => ConflictResolutionDto::Skip,
            "c.txt" => ConflictResolutionDto::RenameExisting,
            other => panic!("unexpected conflict on {other}"),
        };
        asked.push(name);
        resolve(&service, &operation, resolution).await;
    }
    wait_for_state(&service, operation.id, OperationStateDto::Completed).await;

    let read = |name: &str| fs::read_to_string(existing.join(name)).unwrap();
    assert_eq!(read("a.txt"), "new a.txt");
    assert_eq!(read("b.txt"), "old b.txt");
    assert_eq!(read("c.txt"), "new c.txt");
    assert_eq!(read("c (copy 1).txt"), "old c.txt");
    assert_eq!(read("d.txt"), "new d.txt");
}

#[tokio::test]
async fn undoing_rename_existing_removes_the_copy_and_puts_the_old_file_back() {
    let root = tempfile::tempdir().unwrap();
    let destination = root.path().join("destination");
    fs::create_dir(&destination).unwrap();
    let source = root.path().join("same.txt");
    fs::write(&source, b"source").unwrap();
    fs::write(destination.join("same.txt"), b"destination").unwrap();
    let service = service(&root);

    let operation = start_copy(
        &service,
        &[&source],
        &destination,
        OperationConflictPolicyDto::Ask,
    );
    wait_for_state(
        &service,
        operation.id,
        OperationStateDto::WaitingForConflictResolution,
    )
    .await;
    resolve(&service, &operation, ConflictResolutionDto::RenameExisting).await;
    wait_for_state(&service, operation.id, OperationStateDto::Completed).await;

    let undo = service.undo_operation(operation.id.into()).unwrap();
    wait_for_state(&service, undo.id, OperationStateDto::Completed).await;
    assert_eq!(
        fs::read(destination.join("same.txt")).unwrap(),
        b"destination"
    );
    assert!(!destination.join("same (copy 1).txt").exists());
}
