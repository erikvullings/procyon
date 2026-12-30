//! Verified copies and byte comparison (task 0302).

use super::native_copy::NativeCopyProvider;
use super::providers::{ChangingSourceProvider, LaterReads, ReadBack, ReadBackDestinationProvider};
use super::*;

async fn verified_copy(
    source_provider: Arc<dyn FileSystemProvider>,
    content: &[u8],
    reporter: &JournalingReporter,
) -> (Result<ExecutionOutcome, ExecutionError>, std::path::PathBuf) {
    verified_copy_to(
        source_provider,
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        content,
        reporter,
    )
    .await
}

async fn verified_copy_to(
    source_provider: Arc<dyn FileSystemProvider>,
    destination_provider: Arc<dyn FileSystemProvider>,
    content: &[u8],
    reporter: &JournalingReporter,
) -> (Result<ExecutionOutcome, ExecutionError>, std::path::PathBuf) {
    verified_copy_using(
        TransferStrategy::DirectStream,
        source_provider,
        destination_provider,
        content,
        reporter,
    )
    .await
}

async fn verified_copy_using(
    strategy: TransferStrategy,
    source_provider: Arc<dyn FileSystemProvider>,
    destination_provider: Arc<dyn FileSystemProvider>,
    content: &[u8],
    reporter: &JournalingReporter,
) -> (Result<ExecutionOutcome, ExecutionError>, std::path::PathBuf) {
    let root = tempfile::tempdir().expect("temp root").keep();
    let source_path = root.join("source.bin");
    std::fs::write(&source_path, content).expect("write source");
    let destination_path = root.join("destination");
    std::fs::create_dir(&destination_path).expect("create destination dir");
    let source_location = Location::from_native_path(&source_path).expect("source location");
    let destination = Location::from_native_path(&destination_path).expect("destination location");
    let mut executor = copy_only_executor(
        source_provider,
        destination_provider,
        source_location,
        destination.clone(),
        false,
    );
    executor.transfer.strategy = strategy;
    let operation = Operation::new(
        fm_operations::OperationKind::Copy,
        Vec::new(),
        Some(destination),
        fm_operations::ConflictPolicy::Ask,
    )
    .with_verification(true);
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
            reporter,
            &PauseToken::default(),
            &cancellation,
        )
        .await;
    (result, destination_path)
}

/// Task 0302: a copy that matches its source is published and counted as verified.
#[tokio::test]
async fn verified_copy_publishes_an_identical_copy_and_counts_it() {
    let reporter = JournalingReporter::default();
    let (result, destination) = verified_copy(
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        b"verified content",
        &reporter,
    )
    .await;
    result.expect("copy succeeds");
    assert_eq!(
        *reporter.verifications.lock().unwrap(),
        vec![fm_operations::VerificationOutcome::Verified]
    );
    assert_eq!(
        std::fs::read(destination.join("source.bin")).expect("published"),
        b"verified content"
    );
    assert_eq!(leftover_partials(&destination), 0);
}

/// Task 0495: the source is hashed while it streams, so verifying never reads it a second
/// time. This source serves a different last byte from its second read on: a verification that
/// re-read it would report a mismatch.
#[tokio::test]
async fn verification_reads_the_source_only_once() {
    let reporter = JournalingReporter::default();
    let source = Arc::new(ChangingSourceProvider {
        opens: std::sync::atomic::AtomicUsize::new(0),
        later_reads: LaterReads::FlippedLastByte,
    });
    let (result, _) = verified_copy(source.clone(), b"abcdefghij", &reporter).await;
    result.expect("copy succeeds");
    assert_eq!(
        *reporter.verifications.lock().unwrap(),
        vec![fm_operations::VerificationOutcome::Verified]
    );
    assert_eq!(source.opens.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// Task 0495: a destination that reports a true hash of the copy settles verification without
/// reading the copy back (this one refuses to be read).
#[tokio::test]
async fn a_true_provider_hash_verifies_without_reading_the_copy_back() {
    let reporter = JournalingReporter::default();
    let (result, destination) = verified_copy_to(
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        Arc::new(ReadBackDestinationProvider {
            inner: fm_vfs_local::LocalFileSystemProvider::new(),
            mode: ReadBack::TrueHashOnly,
        }),
        b"hashed by the provider",
        &reporter,
    )
    .await;
    result.expect("copy succeeds");
    assert_eq!(
        *reporter.verifications.lock().unwrap(),
        vec![fm_operations::VerificationOutcome::VerifiedByProviderHash]
    );
    assert!(destination.join("source.bin").exists());
}

/// Task 0495: a provider hash that is not the source's is not trusted: the copy is read back, the
/// difference is found and the copy is not published.
#[tokio::test]
async fn a_provider_hash_that_differs_falls_back_to_the_read_back_and_catches_the_mismatch() {
    let reporter = JournalingReporter::default();
    let (result, destination) = verified_copy_to(
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        Arc::new(ReadBackDestinationProvider {
            inner: fm_vfs_local::LocalFileSystemProvider::new(),
            mode: ReadBack::WrongHashAndFlippedBytes,
        }),
        b"abcdefghij",
        &reporter,
    )
    .await;
    assert!(result.is_err());
    assert_eq!(
        *reporter.verifications.lock().unwrap(),
        vec![fm_operations::VerificationOutcome::Mismatch]
    );
    assert!(!destination.join("source.bin").exists());
}

/// Task 0302: a copy that differs from its source fails the item, is never published, keeps
/// its evidence in the entry error and leaves no private partial behind.
#[tokio::test]
async fn verified_copy_that_differs_is_not_published_and_reports_evidence() {
    let reporter = JournalingReporter::default();
    // The destination stores the bytes wrongly: what it reads back differs from what was sent.
    let (result, destination) = verified_copy_to(
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        Arc::new(ReadBackDestinationProvider {
            inner: fm_vfs_local::LocalFileSystemProvider::new(),
            mode: ReadBack::FlippedLastByte,
        }),
        b"abcdefghij",
        &reporter,
    )
    .await;
    let error = result.expect_err("a mismatch fails the item");
    let ExecutionError::Warning { error } = error else {
        panic!("a mismatch is an entry-scoped warning, got {error:?}");
    };
    assert_eq!(error.code.as_deref(), Some("verificationMismatch"));
    assert_eq!(
        error.params.get("sourceSize").map(String::as_str),
        Some("10")
    );
    assert_eq!(error.params.get("copySize").map(String::as_str), Some("10"));
    assert_eq!(error.params.get("offset").map(String::as_str), Some("9"));
    assert_eq!(
        *reporter.verifications.lock().unwrap(),
        vec![fm_operations::VerificationOutcome::Mismatch]
    );
    assert!(
        !destination.join("source.bin").exists(),
        "a copy that failed verification must never look complete"
    );
    assert_eq!(leftover_partials(&destination), 0);
}

/// Task 0302: when a provider cannot be read back, the copy is still published but honestly
/// counted as not verified.
#[tokio::test]
async fn verified_copy_of_an_unreadable_source_is_published_but_not_verified() {
    let reporter = JournalingReporter::default();
    let (result, destination) = verified_copy_to(
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        Arc::new(ReadBackDestinationProvider {
            inner: fm_vfs_local::LocalFileSystemProvider::new(),
            mode: ReadBack::Unsupported,
        }),
        b"payload",
        &reporter,
    )
    .await;
    result.expect("copy succeeds");
    assert_eq!(
        *reporter.verifications.lock().unwrap(),
        vec![fm_operations::VerificationOutcome::NotVerified]
    );
    assert!(destination.join("source.bin").exists());
}

async fn compare_files(left: &[u8], right: &[u8]) -> CopyComparison {
    let root = tempfile::tempdir().expect("temp root");
    let left_path = root.path().join("left.bin");
    let right_path = root.path().join("right.bin");
    std::fs::write(&left_path, left).expect("write left");
    std::fs::write(&right_path, right).expect("write right");
    let provider = fm_vfs_local::LocalFileSystemProvider::new();
    let entry = |path: &std::path::Path| EntryRef {
        id: EntryId::new(),
        location: Location::from_native_path(path).expect("location"),
    };
    compare_copy(
        &provider,
        &entry(&left_path),
        &provider,
        &entry(&right_path),
        None,
        &PauseToken::default(),
        &CancellationToken::new(),
    )
    .await
    .expect("comparison runs")
}

#[tokio::test]
async fn comparison_finds_the_first_difference_across_chunk_boundaries() {
    let left: Vec<u8> = (0..300_000_u32).map(|n| (n % 251) as u8).collect();
    assert_eq!(compare_files(&left, &left).await, CopyComparison::Identical);
    let mut late = left.clone();
    late[200_001] ^= 1;
    late[299_999] ^= 1;
    assert_eq!(
        compare_files(&left, &late).await,
        CopyComparison::Different {
            source_size: 300_000,
            copy_size: 300_000,
            offset: 200_001,
        }
    );
}

#[tokio::test]
async fn comparison_reports_a_truncated_or_extended_copy_with_both_sizes() {
    let full = vec![7_u8; 200_000];
    assert_eq!(
        compare_files(&full, &full[..131_072]).await,
        CopyComparison::Different {
            source_size: 200_000,
            copy_size: 131_072,
            offset: 131_072,
        },
        "a copy cut exactly on a chunk boundary is still caught"
    );
    assert_eq!(
        compare_files(&full[..10], &full).await,
        CopyComparison::Different {
            source_size: 10,
            copy_size: 200_000,
            offset: 10,
        }
    );
    assert_eq!(compare_files(b"", b"").await, CopyComparison::Identical);
    assert_eq!(
        compare_files(b"", b"x").await,
        CopyComparison::Different {
            source_size: 0,
            copy_size: 1,
            offset: 0,
        }
    );
}

#[tokio::test]
async fn a_cancelled_comparison_stops_with_a_cancellation_error() {
    let root = tempfile::tempdir().expect("temp root");
    let path = root.path().join("file.bin");
    std::fs::write(&path, vec![1_u8; 1024]).expect("write");
    let provider = fm_vfs_local::LocalFileSystemProvider::new();
    let entry = EntryRef {
        id: EntryId::new(),
        location: Location::from_native_path(&path).expect("location"),
    };
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let result = compare_copy(
        &provider,
        &entry,
        &provider,
        &entry,
        None,
        &PauseToken::default(),
        &cancellation,
    )
    .await;
    assert!(matches!(
        result,
        Err(ExecutionError::Provider(fm_vfs::VfsError::Cancelled))
    ));
}

/// Task 0494: a destination that refuses the source's modification time keeps the copy, which
/// completes with a warning that says so.
#[tokio::test]
async fn a_refused_modification_time_is_a_warning_and_the_copy_stays() {
    let reporter = JournalingReporter::default();
    let (result, destination) = verified_copy_to(
        Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
        Arc::new(ReadBackDestinationProvider {
            inner: fm_vfs_local::LocalFileSystemProvider::new(),
            mode: ReadBack::RefusesModifiedTime,
        }),
        b"dated",
        &reporter,
    )
    .await;
    let Ok(ExecutionOutcome::CompletedWithWarnings(warnings)) = result else {
        panic!("expected a warning, got {result:?}");
    };
    assert_eq!(warnings.len(), 1);
    assert_eq!(
        warnings[0].code.as_deref(),
        Some(fm_operations::codes::entry_error::MODIFIED_TIME_NOT_KEPT)
    );
    assert_eq!(
        std::fs::read(destination.join("source.bin")).expect("published"),
        b"dated"
    );
}

/// Task 0495: a local copy verifies from the digest taken while copying, so the source is not
/// opened again, and a copy that reads back differently is still caught.
#[tokio::test]
async fn a_native_copy_is_verified_without_reading_the_source_again() {
    for (corrupt, expected) in [
        (false, fm_operations::VerificationOutcome::Verified),
        (true, fm_operations::VerificationOutcome::Mismatch),
    ] {
        let provider = Arc::new(NativeCopyProvider::new(corrupt));
        let reporter = JournalingReporter::default();
        let (result, destination) = verified_copy_using(
            TransferStrategy::ServerSideCopy,
            provider.clone(),
            provider.clone(),
            b"copied by the provider itself",
            &reporter,
        )
        .await;

        assert_eq!(result.is_err(), corrupt);
        // The copy did not ask for Windows streams, so the native copy must not carry them.
        assert!(provider.dropped_streams());
        assert_eq!(*reporter.verifications.lock().unwrap(), vec![expected]);
        assert_eq!(destination.join("source.bin").exists(), !corrupt);
        if !corrupt {
            assert_eq!(provider.plain_reads(), 0, "the source is not read again");
        }
    }
}

/// Task 0495: a server-side copy whose two files the server can hash is verified without
/// downloading either; different hashes fall back to comparing them.
#[tokio::test]
async fn a_server_side_copy_is_verified_by_the_server_hashes() {
    for (corrupt, expected) in [
        (
            false,
            fm_operations::VerificationOutcome::VerifiedByProviderHash,
        ),
        (true, fm_operations::VerificationOutcome::Mismatch),
    ] {
        let provider = Arc::new(NativeCopyProvider::server_side(corrupt));
        let reporter = JournalingReporter::default();
        let (result, _) = verified_copy_using(
            TransferStrategy::ServerSideCopy,
            provider.clone(),
            provider.clone(),
            b"copied on the server",
            &reporter,
        )
        .await;

        assert_eq!(result.is_err(), corrupt);
        assert_eq!(*reporter.verifications.lock().unwrap(), vec![expected]);
        if !corrupt {
            assert_eq!(provider.plain_reads() + provider.verification_reads(), 0);
        }
    }
}

/// Task 0495: once the digest showed a difference, being unable to compare byte for byte does not
/// turn the copy into an unverified one: it is discarded.
#[tokio::test]
async fn a_copy_known_to_differ_is_discarded_even_if_it_cannot_be_compared() {
    let reporter = JournalingReporter::default();
    let (result, destination) = verified_copy_to(
        Arc::new(ChangingSourceProvider {
            opens: std::sync::atomic::AtomicUsize::new(0),
            later_reads: LaterReads::Refused,
        }),
        Arc::new(ReadBackDestinationProvider {
            inner: fm_vfs_local::LocalFileSystemProvider::new(),
            mode: ReadBack::FlippedLastByte,
        }),
        b"abcdefghij",
        &reporter,
    )
    .await;

    let Err(ExecutionError::Warning { error }) = result else {
        panic!("expected a mismatch, got {result:?}");
    };
    assert_eq!(error.code.as_deref(), Some("verificationMismatchUnlocated"));
    assert_eq!(
        *reporter.verifications.lock().unwrap(),
        vec![fm_operations::VerificationOutcome::Mismatch]
    );
    assert!(!destination.join("source.bin").exists());
    assert_eq!(leftover_partials(&destination), 0);
}

/// Task 0495: hashes the server merely stores (recorded at upload, carried along by its own
/// copy) say nothing about the bytes it holds now, so they do not verify a server-side copy.
#[tokio::test]
async fn stored_server_hashes_do_not_verify_a_server_side_copy() {
    let provider = Arc::new(NativeCopyProvider::stale_stored_hashes());
    let reporter = JournalingReporter::default();
    let (result, destination) = verified_copy_using(
        TransferStrategy::ServerSideCopy,
        provider.clone(),
        provider.clone(),
        b"copied on the server",
        &reporter,
    )
    .await;

    assert!(result.is_err(), "{result:?}");
    assert!(!destination.join("source.bin").exists());
}
