//! Deterministic regression tests for typed theme stream backpressure and cancellation.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fm_semantic_protocol::{
    MAX_CONCURRENT_REQUESTS, MAX_MESSAGE_BYTES, ProtocolLimits, REQUEST_DEADLINE,
    SHUTDOWN_DEADLINE, STREAM_DEADLINE, read_frame, v1,
};
use tokio::io::DuplexStream;
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::corpus_theme_ipc::{ThemeRequest, ThemeResponse, WorkerCorpusThemeBackend};
use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::CorpusThemeError;
use crate::vocabulary_labelling::{
    ConceptVector, ConceptVectorKind, LabellingConfig, LabellingOutcome,
};
use crate::{
    AuthenticatedSession, BoxedIo, ConnectionState, ConnectionWriter, Endpoint, LaunchSecret,
    RequestRegistration, WorkerConfig, WorkerServer,
};

use super::handle_corpus_themes;

const TEST_TIMEOUT: Duration = Duration::from_secs(2);

fn test_outcome() -> ThemeResponse {
    ThemeResponse::Labelled(LabellingOutcome {
        labelled: 0,
        generation: 1,
        unchanged: false,
        chunks: 1,
        annotations: 1,
        matched_concepts: 1,
    })
}

fn label_request() -> ThemeRequest {
    ThemeRequest::LabelConcepts {
        scope: CorpusScope {
            tenant_id: "tenant".to_owned(),
            library_id: "library".to_owned(),
            source_ids: vec!["source".to_owned()],
            facet_filters: Vec::new(),
        },
        vocabulary_id: "topics".to_owned(),
        request_digest: "digest".to_owned(),
        concepts: vec![ConceptVector {
            uri: "urn:concept:a".to_owned(),
            kind: ConceptVectorKind::PrefLabel,
            text: "concept a".to_owned(),
            vector: vec![0.5],
        }],
        lexical_labels: Vec::new(),
        config: LabellingConfig::default(),
    }
}

struct HandlerHarness {
    _directory: tempfile::TempDir,
    _reader: tokio::io::ReadHalf<BoxedIo>,
    _connection: Arc<ConnectionState>,
    _cancellation: CancellationToken,
    client: DuplexStream,
    task: JoinHandle<()>,
}

fn spawn_handler(
    backend: Arc<dyn WorkerCorpusThemeBackend>,
    limits: ProtocolLimits,
    transport_capacity: usize,
) -> HandlerHarness {
    let directory = tempfile::tempdir().expect("create theme dispatch test directory");
    let endpoint = Endpoint::for_runtime_directory(directory.path());
    let config = WorkerConfig::new(endpoint, LaunchSecret::from_bytes([9; 32])).with_limits(limits);
    let state = WorkerServer::with_corpus_theme_backend(config, backend).state;
    let session = v1::SessionContext {
        session_id: "session".to_owned(),
        session_token: vec![7; 32],
    };
    let connection = Arc::new(ConnectionState {
        ingestions: AsyncMutex::new(HashMap::new()),
        cancellations: Mutex::new(HashMap::new()),
        session: Mutex::new(Some(AuthenticatedSession {
            session_id: session.session_id.clone(),
            token: session.session_token.clone(),
            expires_at: None,
        })),
        negotiated: AtomicBool::new(true),
        authenticated: AtomicBool::new(true),
        disconnected: CancellationToken::new(),
    });
    let cancellation = CancellationToken::new();
    let (server, client) = tokio::io::duplex(transport_capacity);
    let (reader, writer) = tokio::io::split(Box::new(server) as BoxedIo);
    let writer = Arc::new(ConnectionWriter {
        transport: AsyncMutex::new(writer),
        disconnected: connection.disconnected.clone(),
    });
    let request = crate::corpus_theme_proto::request_to_wire(
        &label_request(),
        session,
        "theme-dispatch-test".to_owned(),
    )
    .expect("typed label request");
    let task = tokio::spawn(handle_corpus_themes(
        request,
        42,
        state,
        Arc::clone(&connection),
        writer,
        RequestRegistration::Registered(cancellation.clone()),
        true,
    ));
    HandlerHarness {
        _directory: directory,
        _reader: reader,
        _connection: connection,
        _cancellation: cancellation,
        client,
        task,
    }
}

async fn next_frame(client: &mut DuplexStream) -> v1::ServerFrame {
    timeout(
        TEST_TIMEOUT,
        read_frame::<_, v1::ServerFrame>(client, MAX_MESSAGE_BYTES),
    )
    .await
    .expect("timed out waiting for a theme frame")
    .expect("theme transport failed")
}

fn assert_header(frame: &v1::ServerFrame) {
    assert!(matches!(
        &frame.payload,
        Some(v1::server_frame::Payload::ThemeEvent(v1::ThemeEvent {
            payload: Some(v1::theme_event::Payload::Header(_)),
        }))
    ));
}

struct CancelOnBudgetBackend {
    cancelled: tokio::sync::mpsc::UnboundedSender<()>,
    finished: tokio::sync::mpsc::UnboundedSender<()>,
}

impl WorkerCorpusThemeBackend for CancelOnBudgetBackend {
    fn handle(
        &self,
        _request: ThemeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ThemeResponse, CorpusThemeError> {
        Ok(test_outcome())
    }

    fn handle_with_progress(
        &self,
        _request: ThemeRequest,
        cancellation: &CancellationToken,
        progress: &dyn Fn(u64, u64),
    ) -> Result<ThemeResponse, CorpusThemeError> {
        const TOTAL: u64 = 1024;
        let mut was_cancelled = false;
        for done in 1..=TOTAL {
            if cancellation.is_cancelled() {
                was_cancelled = true;
                break;
            }
            progress(done, TOTAL);
        }
        if !was_cancelled {
            for _ in 0..100 {
                if cancellation.is_cancelled() {
                    was_cancelled = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if was_cancelled {
            let _ = self.cancelled.send(());
        }
        // If the writer has already failed, this callback must not result in a
        // later frame on that writer. The bounded send also has to wake up.
        progress(TOTAL, TOTAL);
        let _ = self.finished.send(());
        Ok(test_outcome())
    }
}

#[tokio::test]
async fn failed_progress_send_cancels_the_backend_and_publishes_nothing_later() {
    let limits = ProtocolLimits::new(
        512,
        512,
        MAX_CONCURRENT_REQUESTS,
        REQUEST_DEADLINE,
        STREAM_DEADLINE,
        SHUTDOWN_DEADLINE,
    )
    .expect("valid small theme stream limits");
    let (cancelled_tx, mut cancelled_rx) = tokio::sync::mpsc::unbounded_channel();
    let (finished_tx, mut finished_rx) = tokio::sync::mpsc::unbounded_channel();
    let backend = Arc::new(CancelOnBudgetBackend {
        cancelled: cancelled_tx,
        finished: finished_tx,
    });
    let mut harness = spawn_handler(backend, limits, 1024);
    assert_header(&next_frame(&mut harness.client).await);

    let mut saw_limit_error = false;
    let mut theme_after_error = false;
    loop {
        let frame = next_frame(&mut harness.client).await;
        match frame.payload {
            Some(v1::server_frame::Payload::Error(error))
                if error.code == v1::ErrorCode::LimitExceeded as i32 =>
            {
                saw_limit_error = true;
            }
            Some(v1::server_frame::Payload::StreamEnd(_)) => break,
            Some(v1::server_frame::Payload::ThemeEvent(_)) => {
                theme_after_error |= saw_limit_error;
            }
            other => panic!("unexpected theme stream frame: {other:?}"),
        }
    }
    assert!(saw_limit_error, "the small stream budget was not exercised");
    assert!(
        !theme_after_error,
        "a theme frame followed the stream error"
    );

    timeout(TEST_TIMEOUT, finished_rx.recv())
        .await
        .expect("blocked backend did not finish")
        .expect("backend finished signal channel closed");
    assert!(
        cancelled_rx.try_recv().is_ok(),
        "the backend was not cancelled after the failed progress send"
    );
    timeout(TEST_TIMEOUT, &mut harness.task)
        .await
        .expect("theme handler did not return")
        .expect("theme handler panicked");

    let later = timeout(
        Duration::from_millis(50),
        read_frame::<_, v1::ServerFrame>(&mut harness.client, MAX_MESSAGE_BYTES),
    )
    .await;
    match later {
        Err(_) => {}
        Ok(Ok(frame)) => panic!("backend published a later frame: {frame:?}"),
        Ok(Err(error)) => panic!("theme transport failed while checking for later frames: {error}"),
    }
}

struct BackpressuredBackend {
    emitted: Arc<AtomicUsize>,
    all_emitted: tokio::sync::mpsc::UnboundedSender<()>,
}

impl WorkerCorpusThemeBackend for BackpressuredBackend {
    fn handle(
        &self,
        _request: ThemeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ThemeResponse, CorpusThemeError> {
        Ok(test_outcome())
    }

    fn handle_with_progress(
        &self,
        _request: ThemeRequest,
        _cancellation: &CancellationToken,
        progress: &dyn Fn(u64, u64),
    ) -> Result<ThemeResponse, CorpusThemeError> {
        const TOTAL: u64 = 256;
        for done in 1..=TOTAL {
            progress(done, TOTAL);
            self.emitted.fetch_add(1, Ordering::SeqCst);
        }
        let _ = self.all_emitted.send(());
        Ok(test_outcome())
    }
}

#[tokio::test]
async fn a_blocked_writer_bounds_progress_and_preserves_final_order() {
    const TOTAL: u64 = 256;
    let emitted = Arc::new(AtomicUsize::new(0));
    let (all_emitted_tx, mut all_emitted_rx) = tokio::sync::mpsc::unbounded_channel();
    let backend = Arc::new(BackpressuredBackend {
        emitted: Arc::clone(&emitted),
        all_emitted: all_emitted_tx,
    });
    let mut harness = spawn_handler(backend, ProtocolLimits::default(), 256);
    assert_header(&next_frame(&mut harness.client).await);

    timeout(TEST_TIMEOUT, async {
        while emitted.load(Ordering::SeqCst) < 32 {
            tokio::task::yield_now().await;
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("backend did not start reporting progress");
    let all_emitted = timeout(Duration::from_millis(100), all_emitted_rx.recv()).await;
    assert!(
        all_emitted.is_err(),
        "the backend outran a blocked writer instead of applying backpressure"
    );

    let mut progress = Vec::new();
    let mut saw_page = false;
    let mut saw_end = false;
    loop {
        let frame = next_frame(&mut harness.client).await;
        match frame.payload {
            Some(v1::server_frame::Payload::ThemeEvent(event)) => match event.payload {
                Some(v1::theme_event::Payload::Progress(value)) => {
                    assert!(!saw_page, "progress arrived after a response page");
                    progress.push((value.done, value.total));
                }
                Some(v1::theme_event::Payload::Page(_)) => saw_page = true,
                Some(v1::theme_event::Payload::End(_)) => saw_end = true,
                Some(v1::theme_event::Payload::Header(_)) => {
                    panic!("duplicate theme header")
                }
                None => panic!("theme event without a payload"),
            },
            Some(v1::server_frame::Payload::StreamEnd(_)) => break,
            other => panic!("unexpected theme stream frame: {other:?}"),
        }
    }
    assert!(saw_page && saw_end, "response page/end frames were lost");
    assert_eq!(
        progress,
        (1..=TOTAL).map(|done| (done, TOTAL)).collect::<Vec<_>>(),
        "bounded delivery dropped or reordered progress"
    );
    timeout(TEST_TIMEOUT, &mut harness.task)
        .await
        .expect("theme handler did not finish")
        .expect("theme handler panicked");
}
