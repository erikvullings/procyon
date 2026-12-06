//! Continuing interrupted copies from proven partials (task 0303).

use super::*;

struct ResumeRun {
    result: Result<ExecutionOutcome, ExecutionError>,
    destination: std::path::PathBuf,
    source: std::path::PathBuf,
}

/// Copies a ten-byte source after leaving `partial` (when given) as the interrupted
/// partial and hinting the executor at it.
async fn resume_copy(
    destination_provider: Arc<dyn FileSystemProvider>,
    partial: Option<&[u8]>,
    source_content: &[u8],
    verify: bool,
    reporter: &JournalingReporter,
    cancellation: &CancellationToken,
) -> ResumeRun {
    let root = tempfile::tempdir().expect("temp root").keep();
    let source_path = root.join("source.bin");
    std::fs::write(&source_path, source_content).expect("write source");
    let destination_path = root.join("destination");
    std::fs::create_dir(&destination_path).expect("create destination dir");
    let partial_path = destination_path.join(".fm-copy-interrupted");
    if let Some(partial) = partial {
        std::fs::write(&partial_path, partial).expect("write partial");
    }
    let source_location = Location::from_native_path(&source_path).expect("source location");
    let destination = Location::from_native_path(&destination_path).expect("destination location");
    let mut executor = copy_only_executor(
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        destination_provider,
        source_location.clone(),
        destination.clone(),
        false,
    );
    executor.resume_hints = Arc::new(HashMap::from([(
        source_location,
        Location::from_native_path(&partial_path).expect("partial location"),
    )]));
    let operation = Operation::new(
        fm_operations::OperationKind::Copy,
        Vec::new(),
        Some(destination),
        fm_operations::ConflictPolicy::Ask,
    )
    .with_verification(verify);
    // Planning uses its own token so a cancellation under test hits the copy, not the plan.
    let plan = executor
        .plan(&operation, &CancellationToken::new())
        .await
        .expect("plan succeeds");
    let item = plan.items.first().cloned().expect("one planned item");
    let result = executor
        .execute(
            &operation,
            &item,
            None,
            reporter,
            &PauseToken::default(),
            cancellation,
        )
        .await;
    ResumeRun {
        result,
        destination: destination_path,
        source: source_path,
    }
}

fn appendable() -> Arc<dyn FileSystemProvider> {
    Arc::new(
        crate::files::appendable_test_provider::AppendableProvider::new(
            "appendable-destination-test-double",
        ),
    )
}

fn resume_outcomes(reporter: &JournalingReporter) -> Vec<fm_operations::ResumeOutcome> {
    reporter.resumes.lock().unwrap().clone()
}

/// Task 0303: a partial that is provably a prefix of the source is extended, not redone.
#[tokio::test]
async fn an_interrupted_copy_continues_from_its_proven_partial() {
    let reporter = JournalingReporter::default();
    let run = resume_copy(
        appendable(),
        Some(b"01234"),
        b"0123456789",
        false,
        &reporter,
        &CancellationToken::new(),
    )
    .await;
    run.result.expect("copy succeeds");
    assert_eq!(
        std::fs::read(run.destination.join("source.bin")).expect("published"),
        b"0123456789"
    );
    assert_eq!(
        resume_outcomes(&reporter),
        vec![fm_operations::ResumeOutcome::Resumed { bytes: 5 }]
    );
    assert_eq!(
        *reporter.verifications.lock().unwrap(),
        vec![fm_operations::VerificationOutcome::Verified],
        "a resumed file is verified even when the user did not ask for verification"
    );
    assert_eq!(
        reporter
            .reported_bytes
            .load(std::sync::atomic::Ordering::SeqCst),
        10,
        "the resumed prefix counts as done and only the rest is transferred"
    );
    assert_eq!(leftover_partials(&run.destination), 0);
}

/// Task 0303: a partial holding other bytes is never extended; it is discarded and the
/// file is copied from the start, with the reason recorded.
#[tokio::test]
async fn a_partial_that_is_not_a_prefix_of_the_source_is_discarded_and_the_copy_restarts() {
    let reporter = JournalingReporter::default();
    let run = resume_copy(
        appendable(),
        Some(b"XXXXX"),
        b"0123456789",
        false,
        &reporter,
        &CancellationToken::new(),
    )
    .await;
    run.result.expect("copy succeeds");
    assert_eq!(
        std::fs::read(run.destination.join("source.bin")).expect("published"),
        b"0123456789",
        "the published file is the source, not the foreign partial plus an appended tail"
    );
    assert_eq!(
        resume_outcomes(&reporter),
        vec![fm_operations::ResumeOutcome::FellBack(
            fm_operations::ResumeFallback::PartialMismatch
        )]
    );
    assert_eq!(leftover_partials(&run.destination), 0);
}

/// Task 0303: a source that is now shorter than the partial has changed; start over.
#[tokio::test]
async fn a_source_shorter_than_the_partial_falls_back_to_a_full_copy() {
    let reporter = JournalingReporter::default();
    let run = resume_copy(
        appendable(),
        Some(b"0123456789ABCDEF"),
        b"01234",
        false,
        &reporter,
        &CancellationToken::new(),
    )
    .await;
    run.result.expect("copy succeeds");
    assert_eq!(
        std::fs::read(run.destination.join("source.bin")).expect("published"),
        b"01234"
    );
    assert_eq!(
        resume_outcomes(&reporter),
        vec![fm_operations::ResumeOutcome::FellBack(
            fm_operations::ResumeFallback::SourceChanged
        )]
    );
}

/// Task 0303: a partial that has vanished is reported and the copy simply starts over.
#[tokio::test]
async fn a_missing_partial_falls_back_to_a_full_copy() {
    let reporter = JournalingReporter::default();
    let run = resume_copy(
        appendable(),
        None,
        b"0123456789",
        false,
        &reporter,
        &CancellationToken::new(),
    )
    .await;
    run.result.expect("copy succeeds");
    assert_eq!(
        std::fs::read(run.destination.join("source.bin")).expect("published"),
        b"0123456789"
    );
    assert_eq!(
        resume_outcomes(&reporter),
        vec![fm_operations::ResumeOutcome::FellBack(
            fm_operations::ResumeFallback::PartialGone
        )]
    );
}

/// Task 0303: a provider that cannot append never resumes, however plausible the partial.
#[tokio::test]
async fn a_provider_without_offset_writes_never_resumes() {
    let reporter = JournalingReporter::default();
    let run = resume_copy(
        Arc::new(
            crate::files::appendable_test_provider::AppendableProvider::new("no-append")
                .without_offset_writes(),
        ),
        Some(b"01234"),
        b"0123456789",
        false,
        &reporter,
        &CancellationToken::new(),
    )
    .await;
    run.result.expect("copy succeeds");
    assert_eq!(
        resume_outcomes(&reporter),
        vec![fm_operations::ResumeOutcome::FellBack(
            fm_operations::ResumeFallback::Unverifiable
        )]
    );
    assert_eq!(
        std::fs::read(run.destination.join("source.bin")).expect("published"),
        b"0123456789"
    );
    assert_eq!(leftover_partials(&run.destination), 0);
}

/// Task 0303: an empty partial has nothing to continue; it is replaced without comment.
#[tokio::test]
async fn an_empty_partial_is_replaced_quietly() {
    let reporter = JournalingReporter::default();
    let run = resume_copy(
        appendable(),
        Some(b""),
        b"0123456789",
        false,
        &reporter,
        &CancellationToken::new(),
    )
    .await;
    run.result.expect("copy succeeds");
    assert!(resume_outcomes(&reporter).is_empty());
    assert_eq!(
        std::fs::read(run.destination.join("source.bin")).expect("published"),
        b"0123456789"
    );
}

/// Task 0303 with 0302: a resumed copy is still verified end to end before it is published.
#[tokio::test]
async fn a_resumed_copy_is_verified_like_any_other() {
    let reporter = JournalingReporter::default();
    let run = resume_copy(
        appendable(),
        Some(b"01234"),
        b"0123456789",
        true,
        &reporter,
        &CancellationToken::new(),
    )
    .await;
    run.result.expect("copy succeeds");
    assert_eq!(
        *reporter.verifications.lock().unwrap(),
        vec![fm_operations::VerificationOutcome::Verified]
    );
    assert_eq!(std::fs::read(run.source).expect("source"), b"0123456789");
}

/// Task 0303: failing to CHECK a partial is not evidence against it. A transient failure
/// propagates (the retry gets another go) and the possibly-good partial is left in place.
#[tokio::test]
async fn a_transient_failure_while_proving_a_partial_keeps_it() {
    let reporter = JournalingReporter::default();
    let flaky: Arc<dyn FileSystemProvider> = Arc::new(
        crate::files::appendable_test_provider::AppendableProvider::new("appendable-flaky")
            .with_flaky_partial_inspect(),
    );
    let run = resume_copy(
        flaky,
        Some(b"01234"),
        b"0123456789",
        false,
        &reporter,
        &CancellationToken::new(),
    )
    .await;
    let error = run.result.expect_err("a dropped link fails the attempt");
    assert!(
        error.is_transient(),
        "so the retry can try again: {error:?}"
    );
    assert!(
        run.destination.join(".fm-copy-interrupted").exists(),
        "the partial that could not be checked must not be deleted"
    );
    assert!(resume_outcomes(&reporter).is_empty());
    assert!(!run.destination.join("source.bin").exists());
}

/// Task 0303: cancelling while the partial is being proven stops the copy.
#[tokio::test]
async fn cancelling_during_the_resume_proof_cancels_the_copy() {
    let reporter = JournalingReporter::default();
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let run = resume_copy(
        appendable(),
        Some(b"01234"),
        b"0123456789",
        false,
        &reporter,
        &cancellation,
    )
    .await;
    assert!(matches!(
        run.result,
        Err(ExecutionError::Provider(fm_vfs::VfsError::Cancelled))
    ));
    assert!(!run.destination.join("source.bin").exists());
}
