//! Partial/destination announcements to the transfer journal.

use super::*;

async fn copy_with(reporter: &JournalingReporter) -> (Location, std::path::PathBuf) {
    let root = tempfile::tempdir().expect("temp root");
    let root = root.keep();
    let source_path = root.join("source.bin");
    std::fs::write(&source_path, b"journaled content").expect("write source");
    let destination_path = root.join("destination");
    std::fs::create_dir(&destination_path).expect("create destination dir");
    let source_location = Location::from_native_path(&source_path).expect("source location");
    let destination = Location::from_native_path(&destination_path).expect("destination location");
    let executor = copy_only_executor(
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        source_location.clone(),
        destination.clone(),
        false,
    );
    let operation = Operation::new(
        fm_operations::OperationKind::Copy,
        Vec::new(),
        Some(destination),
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
            reporter,
            &PauseToken::default(),
            &cancellation,
        )
        .await
        .expect("execute succeeds");
    (source_location, destination_path)
}

/// Tasks 0299/0300: while journaling, a copy announces the private `.fm-copy-*`
/// partial it is about to write and where it will publish the result, so a
/// crash leaves a record that owns the partial. A local source skips the
/// revision `stat`: local transfers are never resumed.
#[tokio::test]
async fn copy_file_announces_its_partial_and_destination_when_journaling() {
    let reporter = JournalingReporter {
        enabled: true,
        ..JournalingReporter::default()
    };
    let (source, destination) = copy_with(&reporter).await;

    let partials = reporter.partials.lock().unwrap();
    assert_eq!(partials.len(), 1);
    assert_eq!(partials[0].0, source);
    let partial_uri = &partials[0].1.uri;
    assert!(
        partial_uri.contains("/.fm-copy-"),
        "partial is the private temporary: {partial_uri}"
    );
    assert!(
        partials[0].2.uri.ends_with("/source.bin"),
        "the announced destination is the published name: {}",
        partials[0].2.uri
    );
    assert!(
        destination.join("source.bin").exists(),
        "the copy still publishes its final destination"
    );
    assert!(
        reporter.revisions.lock().unwrap().is_empty(),
        "a local source is not stat-ed for a revision"
    );
}

/// Task 0299: without a journal the copy does no extra work and announces
/// nothing.
#[tokio::test]
async fn copy_file_announces_nothing_when_not_journaling() {
    let reporter = JournalingReporter::default();
    copy_with(&reporter).await;
    assert!(reporter.partials.lock().unwrap().is_empty());
    assert!(reporter.revisions.lock().unwrap().is_empty());
}
