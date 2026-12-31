//! Routing a known source size through `open_write_sized` (resumable uploads).

use super::providers::{
    CountingSourceProvider, NoFileSizeSourceProvider, OpenWriteOnlyDestinationProvider,
    SizeRecordingDestinationProvider,
};
use super::*;

#[tokio::test]
async fn copy_file_routes_the_already_known_source_size_through_open_write_sized() {
    let root = tempfile::tempdir().expect("temp root");
    let source_path = root.path().join("source.bin");
    let source_bytes = b"deterministic fixture content for size routing";
    let expected_len = source_bytes.len() as u64;
    std::fs::write(&source_path, source_bytes).expect("write source");
    let destination_directory_path = root.path().join("destination");
    std::fs::create_dir(&destination_directory_path).expect("create destination dir");

    let source_location = Location::from_native_path(&source_path).expect("source location");
    let destination_directory =
        Location::from_native_path(&destination_directory_path).expect("destination location");

    let recording_provider = Arc::new(SizeRecordingDestinationProvider {
        recorded_expected_size: Mutex::new(None),
    });
    let destination_provider: Arc<dyn FileSystemProvider> = Arc::clone(&recording_provider) as _;
    let source_provider: Arc<dyn FileSystemProvider> =
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new());

    let executor = CopyExecutor {
        check_capacity: true,
        skip_space_check: false,
        archive_reader: None,
        space_note: Arc::new(Mutex::new(None)),
        resume_hints: Arc::default(),
        source_provider,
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
            destination_sized_upload: true,
            tuning: fm_vfs::StreamTuning::DEFAULT,
        },
    };

    let operation = Operation::new(
        fm_operations::OperationKind::Copy,
        Vec::new(),
        Some(destination_directory),
        fm_operations::ConflictPolicy::Ask,
    );
    let cancellation = CancellationToken::new();
    let plan = executor
        .plan(&operation, &cancellation)
        .await
        .expect("plan succeeds");
    let item = plan.items.first().cloned().expect("one planned item");
    assert_eq!(
        item.bytes, expected_len,
        "the plan must already know the source's real size"
    );
    let reported_bytes = AtomicU64::new(0);

    executor
        .execute(
            &operation,
            &item,
            None,
            &|additional_bytes| {
                reported_bytes.fetch_add(additional_bytes, Ordering::Relaxed);
            },
            &PauseToken::default(),
            &cancellation,
        )
        .await
        .expect("execute succeeds");

    assert_eq!(
        *recording_provider.recorded_expected_size.lock().unwrap(),
        Some(expected_len),
        "open_write_sized must receive the plan's already-known source size"
    );
    assert_eq!(reported_bytes.load(Ordering::Relaxed), expected_len);
}

/// Task 0110 review: `PlanItem::bytes` is only a plan-time snapshot,
/// which can go stale if the source changes between planning and this
/// specific item's execution (a batch operation plans everything up
/// front, then executes items one at a time - possibly much later).
/// `copy_file` must re-read the size immediately before opening the
/// destination writer rather than trusting the stale value, so a
/// provider whose native protocol treats the declared size as an
/// immutable contract (Microsoft Graph's resumable upload sessions)
/// never publishes a truncated file for a source that grew, or fails
/// confusingly for one that shrank.
#[tokio::test]
async fn copy_file_uses_the_fresh_execution_time_size_not_a_stale_plan_time_size() {
    let root = tempfile::tempdir().expect("temp root");
    let source_path = root.path().join("source.bin");
    let stale_bytes = b"short";
    std::fs::write(&source_path, stale_bytes).expect("write initial source");
    let destination_directory_path = root.path().join("destination");
    std::fs::create_dir(&destination_directory_path).expect("create destination dir");

    let source_location = Location::from_native_path(&source_path).expect("source location");
    let destination_directory =
        Location::from_native_path(&destination_directory_path).expect("destination location");

    let recording_provider = Arc::new(SizeRecordingDestinationProvider {
        recorded_expected_size: Mutex::new(None),
    });
    let destination_provider: Arc<dyn FileSystemProvider> = Arc::clone(&recording_provider) as _;
    let source_provider: Arc<dyn FileSystemProvider> =
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new());

    let executor = CopyExecutor {
        check_capacity: true,
        skip_space_check: false,
        archive_reader: None,
        space_note: Arc::new(Mutex::new(None)),
        resume_hints: Arc::default(),
        source_provider,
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
            destination_sized_upload: true,
            tuning: fm_vfs::StreamTuning::DEFAULT,
        },
    };

    let operation = Operation::new(
        fm_operations::OperationKind::Copy,
        Vec::new(),
        Some(destination_directory),
        fm_operations::ConflictPolicy::Ask,
    );
    let cancellation = CancellationToken::new();
    let plan = executor
        .plan(&operation, &cancellation)
        .await
        .expect("plan succeeds");
    let item = plan.items.first().cloned().expect("one planned item");
    assert_eq!(
        item.bytes,
        stale_bytes.len() as u64,
        "sanity: plan captured the original size"
    );

    // The source changes *after* planning but *before* this item is
    // executed - e.g. another process appended to it, or a much
    // earlier item in a large batch delayed this one.
    let fresh_bytes = b"a much longer replacement payload written after planning";
    std::fs::write(&source_path, fresh_bytes).expect("mutate source after planning");
    assert_ne!(
        stale_bytes.len(),
        fresh_bytes.len(),
        "the test fixture must actually change size, or this proves nothing"
    );

    executor
        .execute(
            &operation,
            &item,
            None,
            &|_| {},
            &PauseToken::default(),
            &cancellation,
        )
        .await
        .expect("execute succeeds");

    assert_eq!(
        *recording_provider.recorded_expected_size.lock().unwrap(),
        Some(fresh_bytes.len() as u64),
        "open_write_sized must receive the size as of execution time, not the stale plan-time size"
    );
}

/// Task 0110 review: the shared copy path must not unconditionally
/// require or call `file_size` for every destination - only a
/// destination that actually advertised `sized_upload` benefits
/// from a declared size.
#[tokio::test]
async fn copy_file_never_calls_file_size_and_uses_plain_open_write_when_the_destination_is_not_resumable()
 {
    let root = tempfile::tempdir().expect("temp root");
    let source_path = root.path().join("source.bin");
    std::fs::write(&source_path, b"irrelevant content").expect("write source");
    let destination_directory_path = root.path().join("destination");
    std::fs::create_dir(&destination_directory_path).expect("create destination dir");

    let source_location = Location::from_native_path(&source_path).expect("source location");
    let destination_directory =
        Location::from_native_path(&destination_directory_path).expect("destination location");

    let source_provider = Arc::new(CountingSourceProvider {
        file_size_calls: std::sync::atomic::AtomicUsize::new(0),
    });
    let destination_provider = Arc::new(OpenWriteOnlyDestinationProvider {
        open_write_calls: std::sync::atomic::AtomicUsize::new(0),
    });

    let executor = copy_only_executor(
        Arc::clone(&source_provider) as _,
        Arc::clone(&destination_provider) as _,
        source_location,
        destination_directory.clone(),
        false,
    );

    let operation = Operation::new(
        fm_operations::OperationKind::Copy,
        Vec::new(),
        Some(destination_directory),
        fm_operations::ConflictPolicy::Ask,
    );
    let cancellation = CancellationToken::new();
    let plan = executor
        .plan(&operation, &cancellation)
        .await
        .expect("plan succeeds");
    let item = plan.items.first().cloned().expect("one planned item");

    executor
        .execute(
            &operation,
            &item,
            None,
            &|_| {},
            &PauseToken::default(),
            &cancellation,
        )
        .await
        .expect("execute succeeds");

    assert_eq!(
        source_provider.file_size_calls.load(Ordering::SeqCst),
        0,
        "a non-resumable destination must never trigger a file_size call"
    );
    assert_eq!(
        destination_provider.open_write_calls.load(Ordering::SeqCst),
        1,
        "the unknown-size open_write must have been used"
    );
}

/// Task 0110 review: when the destination *is* resumable but the
/// source cannot report a size (`file_size` returns
/// `UnsupportedCapability`), the copy must still succeed by falling
/// back to the unknown-size `open_write`, not fail outright.
#[tokio::test]
async fn copy_file_falls_back_to_open_write_when_the_source_cannot_report_a_file_size() {
    let root = tempfile::tempdir().expect("temp root");
    let source_path = root.path().join("source.bin");
    std::fs::write(&source_path, b"irrelevant content").expect("write source");
    let destination_directory_path = root.path().join("destination");
    std::fs::create_dir(&destination_directory_path).expect("create destination dir");

    let source_location = Location::from_native_path(&source_path).expect("source location");
    let destination_directory =
        Location::from_native_path(&destination_directory_path).expect("destination location");

    let source_provider = Arc::new(NoFileSizeSourceProvider);
    let destination_provider = Arc::new(OpenWriteOnlyDestinationProvider {
        open_write_calls: std::sync::atomic::AtomicUsize::new(0),
    });

    let executor = copy_only_executor(
        source_provider as _,
        Arc::clone(&destination_provider) as _,
        source_location,
        destination_directory.clone(),
        true,
    );

    let operation = Operation::new(
        fm_operations::OperationKind::Copy,
        Vec::new(),
        Some(destination_directory),
        fm_operations::ConflictPolicy::Ask,
    );
    let cancellation = CancellationToken::new();
    let plan = executor
        .plan(&operation, &cancellation)
        .await
        .expect("plan succeeds");
    let item = plan.items.first().cloned().expect("one planned item");

    executor
        .execute(
            &operation,
            &item,
            None,
            &|_| {},
            &PauseToken::default(),
            &cancellation,
        )
        .await
        .expect("execute succeeds even though the source could not report a size");

    assert_eq!(
        destination_provider.open_write_calls.load(Ordering::SeqCst),
        1,
        "a failed file_size lookup must fall back to the unknown-size open_write"
    );
}
