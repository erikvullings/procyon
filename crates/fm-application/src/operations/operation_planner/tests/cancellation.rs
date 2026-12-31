//! Cancelling a copy after its private partial exists.

use super::providers::GatedDestinationProvider;
use super::*;

#[tokio::test]
async fn cancelling_after_the_private_partial_exists_discards_it_and_reports_cancelled() {
    let root = tempfile::tempdir().expect("temp root");
    let source_path = root.path().join("source.bin");
    std::fs::write(&source_path, b"deterministic fixture bytes").expect("write source");
    let destination_directory_path = root.path().join("destination");
    std::fs::create_dir(&destination_directory_path).expect("create destination dir");

    let source_location = Location::from_native_path(&source_path).expect("source location");
    let destination_directory =
        Location::from_native_path(&destination_directory_path).expect("destination location");

    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    let gated_provider = Arc::new(GatedDestinationProvider {
        partial_ready: Mutex::new(Some(ready_tx)),
        discard_called: AtomicBool::new(false),
        available_bytes: None,
    });
    let destination_provider: Arc<dyn FileSystemProvider> = Arc::clone(&gated_provider) as _;
    let source_provider: Arc<dyn FileSystemProvider> =
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new());

    let executor = Arc::new(CopyExecutor {
        check_capacity: true,
        skip_space_check: false,
        archive_reader: None,
        space_note: Arc::new(Mutex::new(None)),
        resume_hints: Arc::default(),
        source_provider,
        destination_provider: Arc::clone(&destination_provider),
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
    });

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

    let task_executor = Arc::clone(&executor);
    let task_operation = operation.clone();
    let task_item = item.clone();
    let task_cancellation = cancellation.clone();
    let execute_task = tokio::spawn(async move {
        task_executor
            .execute(
                &task_operation,
                &task_item,
                None,
                &|_| {},
                &PauseToken::default(),
                &task_cancellation,
            )
            .await
    });

    // Wait for the partial to exist; no polling, no timing window.
    let partial_path = ready_rx.await.expect("provider reports partial path");
    assert!(
        std::fs::metadata(&partial_path).is_ok(),
        "private partial destination must exist before cancellation"
    );

    cancellation.cancel();

    let outcome = execute_task.await.expect("execute task did not panic");
    assert!(
        matches!(
            outcome,
            Err(ExecutionError::Provider(fm_vfs::VfsError::Cancelled))
        ),
        "cancelling after the private partial exists must report Cancelled, got {outcome:?}"
    );

    executor
        .cleanup_partial(&operation)
        .await
        .expect("cleanup_partial succeeds");

    assert!(
        std::fs::metadata(&partial_path).is_err(),
        "private partial destination must be removed after cancellation"
    );
    assert!(
        gated_provider.discard_called.load(Ordering::SeqCst),
        "discard_copy must actually run during cleanup"
    );
    assert!(
        !destination_directory_path.join("source.bin").exists(),
        "the public destination must never be published"
    );
}
