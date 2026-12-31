//! Disk-space preflight for copies (task 0272).

use super::providers::GatedDestinationProvider;
use super::*;

#[tokio::test]
async fn copy_plan_rejects_a_destination_without_enough_available_space() {
    let root = tempfile::tempdir().expect("temp root");
    let source_path = root.path().join("source.bin");
    std::fs::write(&source_path, b"deterministic fixture bytes").expect("write source");
    let destination_directory_path = root.path().join("destination");
    std::fs::create_dir(&destination_directory_path).expect("create destination dir");

    let source_location = Location::from_native_path(&source_path).expect("source location");
    let destination_directory =
        Location::from_native_path(&destination_directory_path).expect("destination location");
    let destination_provider: Arc<dyn FileSystemProvider> = Arc::new(GatedDestinationProvider {
        partial_ready: Mutex::new(None),
        discard_called: AtomicBool::new(false),
        available_bytes: Some(1),
    });
    let executor = CopyExecutor {
        check_capacity: true,
        skip_space_check: false,
        archive_reader: None,
        space_note: Arc::new(Mutex::new(None)),
        resume_hints: Arc::default(),
        source_provider: Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        destination_provider,
        destination_directory: destination_directory.clone(),
        temporary: Mutex::default(),
        planned: Mutex::new(HashMap::new()),
        directories: Mutex::new(Vec::new()),
        symlink_policy: SymlinkPolicyDto::CopyLink,
        root_name: Mutex::new(None),
        source_override: Some(source_location),
        continue_on_error: false,
        completed_root_destination: Mutex::new(None),
        created_destinations: Mutex::new(Vec::new()),
        replaced_existing: AtomicBool::new(false),
        claimed: Default::default(),
        copied_from: Default::default(),
        resumed_destinations: Mutex::new(Vec::new()),
        renamed_existing: Mutex::new(Vec::new()),
        durable: false,
        aliases: Default::default(),
        transfer: TransferPlan {
            strategy: TransferStrategy::DirectStream,
            move_strategy: MoveStrategy::CopyThenDelete,
            same_endpoint: false,
            destination_sized_upload: false,
            tuning: fm_vfs::StreamTuning::DEFAULT,
        },
    };
    let operation = Operation::new(
        fm_operations::OperationKind::Copy,
        Vec::new(),
        Some(destination_directory),
        fm_operations::ConflictPolicy::Ask,
    );

    let error = executor
        .plan(&operation, &CancellationToken::new())
        .await
        .expect_err("capacity preflight must reject the copy");

    assert!(matches!(
        error,
        ExecutionError::Provider(fm_vfs::VfsError::InsufficientSpace {
            available: Some(1),
            required: Some(required),
        }) if required > 1
    ));
}

fn capacity_executor(
    source: &std::path::Path,
    destination_directory: &std::path::Path,
    available_bytes: Option<u64>,
    check_capacity: bool,
) -> CopyExecutor {
    let mut executor = copy_only_executor(
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        Arc::new(GatedDestinationProvider {
            partial_ready: Mutex::new(None),
            discard_called: AtomicBool::new(false),
            available_bytes,
        }),
        Location::from_native_path(source).expect("source location"),
        Location::from_native_path(destination_directory).expect("destination location"),
        false,
    );
    executor.check_capacity = check_capacity;
    executor
}

pub(super) fn copy_operation(
    destination: &std::path::Path,
    policy: fm_operations::ConflictPolicy,
) -> Operation {
    Operation::new(
        fm_operations::OperationKind::Copy,
        Vec::new(),
        Some(Location::from_native_path(destination).expect("destination")),
        policy,
    )
}

#[tokio::test]
async fn skipping_the_space_check_records_a_warning_on_the_first_completed_item() {
    let root = tempfile::tempdir().expect("temp root");
    let source = root.path().join("source.bin");
    std::fs::write(&source, b"0123456789").expect("write source");
    let destination = root.path().join("destination");
    std::fs::create_dir(&destination).expect("create destination dir");
    let mut executor = capacity_executor(&source, &destination, Some(1), true);
    executor.skip_space_check = true;
    let operation = copy_operation(&destination, fm_operations::ConflictPolicy::Ask);

    let plan = executor
        .plan(&operation, &CancellationToken::new())
        .await
        .expect("an explicit override lets the plan through");

    let item = plan.items.first().expect("a planned item");
    let outcome = executor.with_space_note(item, ExecutionOutcome::Completed);
    let ExecutionOutcome::CompletedWithWarnings(warnings) = outcome else {
        panic!("the override must be recorded as a warning");
    };
    assert!(warnings[0].message.contains("Disk-space check skipped"));
    assert!(matches!(
        executor.with_space_note(item, ExecutionOutcome::Completed),
        ExecutionOutcome::Completed
    ));
}

#[tokio::test]
async fn sources_that_fit_alone_are_rejected_when_their_sum_does_not() {
    let root = tempfile::tempdir().expect("temp root");
    let destination = root.path().join("destination");
    std::fs::create_dir(&destination).expect("create destination dir");
    let mut copies = Vec::new();
    for name in ["a.bin", "b.bin"] {
        let source = root.path().join(name);
        std::fs::write(&source, b"0123456789").expect("write source");
        copies.push(capacity_executor(&source, &destination, Some(15), false));
    }
    let group = CopyGroupExecutor {
        copies,
        stale_sources: Mutex::new(HashMap::new()),
    };
    let operation = copy_operation(&destination, fm_operations::ConflictPolicy::Ask);

    let error = group
        .plan(&operation, &CancellationToken::new())
        .await
        .expect_err("20 bytes cannot fit in 15");

    assert!(matches!(
        error,
        ExecutionError::Provider(fm_vfs::VfsError::InsufficientSpace {
            available: Some(15),
            required: Some(20),
        })
    ));
}

#[tokio::test]
async fn overwriting_files_only_needs_the_growth_and_skipping_needs_nothing() {
    let root = tempfile::tempdir().expect("temp root");
    let source = root.path().join("source.bin");
    std::fs::write(&source, b"0123456789AB").expect("write source");
    let destination = root.path().join("destination");
    std::fs::create_dir(&destination).expect("create destination dir");
    std::fs::write(destination.join("source.bin"), b"0123456789").expect("existing file");

    let outcome = |policy| {
        let executor = capacity_executor(&source, &destination, Some(5), true);
        let operation = copy_operation(&destination, policy);
        async move {
            executor
                .plan(&operation, &CancellationToken::new())
                .await
                .map(|_| ())
        }
    };

    // 12 bytes replace 10: only 2 more are needed, which fits in 5.
    outcome(fm_operations::ConflictPolicy::Overwrite)
        .await
        .expect("overwrite only grows by two bytes");
    // Skipped files write nothing.
    outcome(fm_operations::ConflictPolicy::Skip)
        .await
        .expect("skipped files need no space");
    // Asking later may still end up writing all 12 bytes, so the check stays conservative.
    assert!(matches!(
        outcome(fm_operations::ConflictPolicy::Ask).await,
        Err(ExecutionError::Provider(
            fm_vfs::VfsError::InsufficientSpace { .. }
        ))
    ));
}

#[tokio::test]
async fn unknown_capacity_skips_the_check_silently() {
    let root = tempfile::tempdir().expect("temp root");
    let source = root.path().join("source.bin");
    std::fs::write(&source, b"0123456789").expect("write source");
    let destination = root.path().join("destination");
    std::fs::create_dir(&destination).expect("create destination dir");
    let executor = capacity_executor(&source, &destination, None, true);
    let operation = copy_operation(&destination, fm_operations::ConflictPolicy::Ask);

    executor
        .plan(&operation, &CancellationToken::new())
        .await
        .expect("providers without capacity information are never blocked");
}
