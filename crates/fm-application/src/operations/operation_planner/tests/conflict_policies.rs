//! Conflict policies that compare the two entries (task 0510).

use super::capacity::copy_operation;
use super::*;

fn set_modified(path: &Path, seconds: u64) {
    let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(time))
        .expect("set mtime");
}

/// Copies `source.bin` (content `source`, mtime `source_time`) into a folder that already has a
/// `source.bin` (content `existing`, mtime `existing_time`), under `policy`. Returns the outcome
/// and what the destination holds afterwards.
async fn copy_over_existing(
    policy: fm_operations::ConflictPolicy,
    source: (&[u8], u64),
    existing: (&[u8], u64),
) -> (Result<ExecutionOutcome, ExecutionError>, Vec<u8>) {
    let root = tempfile::tempdir().expect("temp root");
    let source_path = root.path().join("source.bin");
    std::fs::write(&source_path, source.0).expect("write source");
    set_modified(&source_path, source.1);
    let destination = root.path().join("destination");
    std::fs::create_dir(&destination).expect("create destination dir");
    let existing_path = destination.join("source.bin");
    std::fs::write(&existing_path, existing.0).expect("write existing");
    set_modified(&existing_path, existing.1);

    let executor = copy_only_executor(
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        Location::from_native_path(&source_path).expect("source location"),
        Location::from_native_path(&destination).expect("destination location"),
        false,
    );
    let operation = copy_operation(&destination, policy);
    let cancellation = CancellationToken::new();
    let plan = executor
        .plan(&operation, &cancellation)
        .await
        .expect("plan succeeds");
    let item = plan.items.first().cloned().expect("one planned item");
    let result = executor
        .execute(
            &operation,
            &item,
            None,
            &JournalingReporter::default(),
            &PauseToken::default(),
            &cancellation,
        )
        .await;
    let content = std::fs::read(&existing_path).expect("destination file");
    (result, content)
}

#[tokio::test]
async fn overwrite_older_replaces_only_a_destination_that_is_older() {
    let policy = fm_operations::ConflictPolicy::OverwriteOlder;
    let (result, content) =
        copy_over_existing(policy, (b"new", 2_000_000_000), (b"old", 1_000_000_000)).await;
    assert!(
        matches!(result, Ok(ExecutionOutcome::Completed)),
        "{result:?}"
    );
    assert_eq!(content, b"new");

    let (result, content) =
        copy_over_existing(policy, (b"new", 1_000_000_000), (b"old", 2_000_000_000)).await;
    assert!(
        matches!(result, Ok(ExecutionOutcome::Skipped)),
        "{result:?}"
    );
    assert_eq!(content, b"old");

    // The same moment (within the 2 s tolerance) is not older.
    let (result, content) =
        copy_over_existing(policy, (b"new", 1_000_000_001), (b"old", 1_000_000_000)).await;
    assert!(
        matches!(result, Ok(ExecutionOutcome::Skipped)),
        "{result:?}"
    );
    assert_eq!(content, b"old");
}

#[tokio::test]
async fn overwrite_if_size_differs_re_copies_only_a_file_of_another_size() {
    let policy = fm_operations::ConflictPolicy::OverwriteIfSizeDiffers;
    let (result, content) =
        copy_over_existing(policy, (b"complete", 1_000), (b"part", 2_000)).await;
    assert!(
        matches!(result, Ok(ExecutionOutcome::Completed)),
        "{result:?}"
    );
    assert_eq!(content, b"complete");

    let (result, content) = copy_over_existing(policy, (b"same", 1_000), (b"keep", 2_000)).await;
    assert!(
        matches!(result, Ok(ExecutionOutcome::Skipped)),
        "{result:?}"
    );
    assert_eq!(content, b"keep");
}
