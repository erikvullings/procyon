//! Typed corpus-theme IPC, legacy JSON compatibility, and progress ordering.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use fm_semantic_protocol::{
    MAX_CONCURRENT_REQUESTS, MAX_MESSAGE_BYTES, MAX_STREAM_BYTES, ProtocolLimits, REQUEST_DEADLINE,
    SHUTDOWN_DEADLINE, STREAM_DEADLINE, read_frame, v1, write_frame,
};
use fm_semantic_worker::corpus_theme_ipc::{
    ThemeRequest, ThemeResponse, WorkerCorpusThemeBackend, encode_request, encode_response_bounded,
};
use fm_semantic_worker::corpus_theme_storage::CorpusScope;
use fm_semantic_worker::corpus_themes::{
    CorpusThemeConfig, CorpusThemeError, CorpusThemeStatus, CorpusThemes, MapPoint, NoTheme,
    ThemePassage,
};
use fm_semantic_worker::vocabulary_labelling::{
    ConceptVector, ConceptVectorKind, LabellingConfig, LabellingOutcome,
};
use fm_semantic_worker::vocabulary_themes::{
    ConceptMapPoint, ConceptPassage, ConceptTheme, VocabularyConceptNode, VocabularyThemeConfig,
    VocabularyThemes,
};
use fm_semantic_worker::{Endpoint, LaunchSecret, WorkerClient, WorkerConfig, WorkerServer};
use tokio_util::sync::CancellationToken;

struct TestDirectory(tempfile::TempDir);

impl Deref for TestDirectory {
    type Target = std::path::Path;

    fn deref(&self) -> &Self::Target {
        self.0.path()
    }
}

fn test_directory() -> TestDirectory {
    TestDirectory(
        tempfile::Builder::new()
            .prefix("fm-themed-typed-")
            .tempdir()
            .expect("create isolated worker test directory"),
    )
}

async fn wait_for_endpoint(endpoint: &Endpoint) {
    for _ in 0..200 {
        if endpoint.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("worker endpoint never appeared");
}

fn scope() -> CorpusScope {
    CorpusScope {
        tenant_id: "tenant".to_owned(),
        library_id: "library".to_owned(),
        source_ids: vec!["source-1".to_owned()],
        facet_filters: Vec::new(),
    }
}

fn passage(index: usize) -> ThemePassage {
    ThemePassage {
        chunk_id: format!("chunk-{index}"),
        document_id: "document".to_owned(),
        source_id: "source-1".to_owned(),
        source_position: 0,
        section_path: Vec::new(),
        provenance: String::new(),
        excerpt: "x".repeat(240),
        distance: 0.0,
    }
}

fn themes_with_points(points: usize) -> CorpusThemes {
    CorpusThemes {
        algorithm_version: "test".to_owned(),
        model_tag: "model".to_owned(),
        index_revision: "revision".to_owned(),
        fingerprint: "fingerprint".to_owned(),
        chunk_count: points as u64,
        document_count: 1,
        sampled: false,
        fitted_chunks: 0,
        themes: Vec::new(),
        no_theme: NoTheme {
            chunk_count: 0,
            document_count: 0,
            share: 0.0,
            passages: Vec::new(),
        },
        document_mixtures: Vec::new(),
        mixtures_truncated: false,
        map_points: (0..points)
            .map(|index| MapPoint {
                x: 0.5,
                y: -0.5,
                theme: None,
                passage: passage(index),
            })
            .collect(),
        map_sampled: false,
        response_truncated: false,
        map_points_truncated: false,
        centroids_recomputed: 0,
        centroids_reused: 0,
        from_cache: false,
        incremental: false,
    }
}

fn vocabulary_themes_with_points(points: usize) -> VocabularyThemes {
    VocabularyThemes {
        vocabulary_id: "topics".to_owned(),
        index_revision: "revision".to_owned(),
        chunk_count: points as u64,
        document_count: 1,
        matched_chunk_count: points as u64,
        matched_document_count: 1,
        unmatched_chunk_count: 0,
        labelled: true,
        concepts: vec![ConceptTheme {
            concept_uri: "urn:concept:a".to_owned(),
            chunk_count: points as u64,
            document_count: 1,
            own_chunk_count: points as u64,
            own_document_count: 1,
            share: 1.0,
            max_confidence: 0.9,
            passages: vec![ConceptPassage {
                confidence: 0.9,
                passage: passage(0),
                chunk_hash: String::new(),
                original_concept_uri: String::new(),
                decision: None,
            }],
            source_ids: vec!["source-1".to_owned()],
            sources_truncated: false,
        }],
        map_points: (0..points)
            .map(|index| ConceptMapPoint {
                x: 0.5,
                y: -0.5,
                concept_uri: Some("urn:concept:a".to_owned()),
                passage: passage(index),
            })
            .collect(),
        map_sampled: false,
        response_truncated: false,
        map_points_truncated: false,
    }
}

struct StubBackend;

impl WorkerCorpusThemeBackend for StubBackend {
    fn handle(
        &self,
        request: ThemeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ThemeResponse, CorpusThemeError> {
        match request {
            ThemeRequest::Analyze { .. } => {
                Ok(ThemeResponse::Themes(Box::new(themes_with_points(5_000))))
            }
            ThemeRequest::LabelConcepts { concepts, .. } => {
                Ok(ThemeResponse::Labelled(LabellingOutcome {
                    labelled: 0,
                    generation: 3,
                    unchanged: false,
                    chunks: 7,
                    annotations: concepts.len() as u64,
                    matched_concepts: 1,
                }))
            }
            ThemeRequest::Status { .. } => Ok(ThemeResponse::Status(CorpusThemeStatus {
                index_revision: "revision".to_owned(),
                document_count: 1,
                chunk_count: 7,
                model_id: "model".to_owned(),
                profile_too_weak: false,
            })),
            ThemeRequest::Concepts { .. } => Ok(ThemeResponse::Concepts(Box::new(
                vocabulary_themes_with_points(5_000),
            ))),
            ThemeRequest::Gaps { .. } => Ok(ThemeResponse::Gaps(Vec::new())),
            ThemeRequest::ConceptVectorsStored { .. }
            | ThemeRequest::StoreConceptVectors { .. } => Ok(ThemeResponse::VectorsStored(false)),
            ThemeRequest::ChunkEvidence { .. } => Ok(ThemeResponse::Evidence(None)),
            ThemeRequest::ConceptAnalysis { .. } => Ok(ThemeResponse::Analysis(Box::default())),
            ThemeRequest::ConceptRecords { .. } => Ok(ThemeResponse::Records(Box::default())),
            ThemeRequest::Sources { .. }
            | ThemeRequest::RecordAnalystDecision { .. }
            | ThemeRequest::AnalystExamples { .. }
            | ThemeRequest::ConceptReviewSample { .. } => Err(CorpusThemeError::ThemesStale),
        }
    }

    fn handle_with_progress(
        &self,
        request: ThemeRequest,
        cancellation: &CancellationToken,
        progress: &dyn Fn(u64, u64),
    ) -> Result<ThemeResponse, CorpusThemeError> {
        if matches!(request, ThemeRequest::LabelConcepts { .. }) {
            for done in 1..=3 {
                progress(done, 3);
            }
        }
        self.handle(request, cancellation)
    }
}

struct BlockingBackend {
    release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl BlockingBackend {
    fn outcome() -> ThemeResponse {
        ThemeResponse::Labelled(LabellingOutcome {
            labelled: 0,
            generation: 4,
            unchanged: false,
            chunks: 2,
            annotations: 1,
            matched_concepts: 1,
        })
    }
}

impl WorkerCorpusThemeBackend for BlockingBackend {
    fn handle(
        &self,
        _request: ThemeRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ThemeResponse, CorpusThemeError> {
        Ok(Self::outcome())
    }

    fn handle_with_progress(
        &self,
        _request: ThemeRequest,
        _cancellation: &CancellationToken,
        progress: &dyn Fn(u64, u64),
    ) -> Result<ThemeResponse, CorpusThemeError> {
        progress(0, 2);
        self.release
            .lock()
            .unwrap()
            .recv()
            .expect("test releases blocking backend");
        progress(2, 2);
        Ok(Self::outcome())
    }
}

fn analyze_request() -> ThemeRequest {
    ThemeRequest::Analyze {
        scope: scope(),
        config: CorpusThemeConfig::default(),
    }
}

fn concepts_request() -> ThemeRequest {
    ThemeRequest::Concepts {
        scope: scope(),
        vocabulary_id: "topics".to_owned(),
        hierarchy: vec![VocabularyConceptNode {
            uri: "urn:concept:a".to_owned(),
            broader: Vec::new(),
        }],
        config: VocabularyThemeConfig::default(),
    }
}

fn label_request() -> ThemeRequest {
    ThemeRequest::LabelConcepts {
        scope: scope(),
        vocabulary_id: "topics".to_owned(),
        request_digest: "digest".to_owned(),
        concepts: vec![ConceptVector {
            uri: "urn:concept:a".to_owned(),
            kind: ConceptVectorKind::PrefLabel,
            text: "concept a".to_owned(),
            vector: vec![0.5, 0.5],
        }],
        lexical_labels: Vec::new(),
        config: LabellingConfig::default(),
    }
}

fn typed_label_wire(session: v1::SessionContext) -> v1::CorpusThemesRequest {
    v1::CorpusThemesRequest {
        session: Some(session),
        request_id: "raw-typed-label".to_owned(),
        label_concepts: Some(v1::LabelConceptsRequest {
            scope: Some(v1::ThemeScope {
                tenant_id: "tenant".to_owned(),
                library_id: "library".to_owned(),
                source_ids: vec!["source-1".to_owned()],
                facet_filters: Vec::new(),
            }),
            vocabulary_id: "topics".to_owned(),
            request_digest: "digest".to_owned(),
            concepts: vec![v1::ConceptVector {
                uri: "urn:concept:a".to_owned(),
                vector: vec![0.5, 0.5],
                kind: v1::ConceptVectorKind::PrefLabel as i32,
                text: "concept a".to_owned(),
            }],
            lexical_labels: Vec::new(),
            config: Some(v1::LabellingConfig::default()),
        }),
        ..Default::default()
    }
}

async fn start_server_with_backend(
    backend: Arc<dyn WorkerCorpusThemeBackend>,
) -> (
    TestDirectory,
    Endpoint,
    LaunchSecret,
    tokio::task::JoinHandle<Result<(), fm_semantic_worker::ServerError>>,
) {
    let directory = test_directory();
    let endpoint = Endpoint::for_runtime_directory(&directory);
    let secret = LaunchSecret::from_bytes([53; 32]);
    let task = tokio::spawn(
        WorkerServer::with_corpus_theme_backend(
            WorkerConfig::new(endpoint.clone(), secret.clone()),
            backend,
        )
        .run(),
    );
    wait_for_endpoint(&endpoint).await;
    (directory, endpoint, secret, task)
}

async fn start_server() -> (
    TestDirectory,
    Endpoint,
    LaunchSecret,
    tokio::task::JoinHandle<Result<(), fm_semantic_worker::ServerError>>,
) {
    start_server_with_backend(Arc::new(StubBackend)).await
}

#[tokio::test]
async fn custom_backend_does_not_advertise_lexical_labelling_by_default() {
    let (_directory, endpoint, secret, task) = start_server().await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    assert!(client.supports(v1::Capability::MultiVectorLabelling));
    assert!(!client.supports(v1::Capability::LexicalLabelling));
    drop(client);
    task.abort();
}

#[tokio::test]
async fn typed_analysis_arrives_as_a_complete_five_thousand_point_map() {
    let (_directory, endpoint, secret, task) = start_server().await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();

    let response = client
        .corpus_themes("typed-analyze", &analyze_request())
        .await
        .unwrap();
    let ThemeResponse::Themes(themes) = response else {
        panic!("expected typed themes");
    };
    assert_eq!(themes.map_points.len(), 5_000);
    assert!(!themes.map_sampled, "the new path must not thin the map");

    drop(client);
    task.abort();
}

#[tokio::test]
async fn typed_concept_themes_preserve_nested_fields_and_all_map_points() {
    let (_directory, endpoint, secret, task) = start_server().await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();

    let response = client
        .corpus_themes("typed-concepts", &concepts_request())
        .await
        .unwrap();
    let ThemeResponse::Concepts(themes) = response else {
        panic!("expected concept themes");
    };
    assert_eq!(themes.map_points.len(), 5_000);
    assert!(!themes.map_sampled);
    assert_eq!(themes.concepts.len(), 1);
    assert_eq!(themes.concepts[0].concept_uri, "urn:concept:a");
    assert_eq!(themes.concepts[0].passages[0].passage.chunk_id, "chunk-0");

    drop(client);
    task.abort();
}

#[tokio::test]
async fn typed_labelling_reports_progress_in_order_on_the_response_stream() {
    let (_directory, endpoint, secret, task) = start_server().await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    let mut progress = Vec::new();

    let response = client
        .corpus_themes_with_progress("typed-label", &label_request(), |done, total| {
            progress.push((done, total));
        })
        .await
        .unwrap();
    assert!(matches!(response, ThemeResponse::Labelled(_)));
    assert_eq!(progress, vec![(1, 3), (2, 3), (3, 3)]);

    drop(client);
    task.abort();
}

#[tokio::test]
async fn progress_callbacks_are_live_while_the_backend_is_blocked() {
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let backend = Arc::new(BlockingBackend {
        release: std::sync::Mutex::new(release_rx),
    });
    let (_directory, endpoint, secret, task) = start_server_with_backend(backend).await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    let (progress_tx, mut progress_rx) = tokio::sync::mpsc::unbounded_channel();
    let request = label_request();
    let request_client = client.clone();
    let request_task = tokio::spawn(async move {
        request_client
            .corpus_themes_with_progress("live-label", &request, move |done, total| {
                let _ = progress_tx.send((done, total));
            })
            .await
    });

    let first = tokio::time::timeout(Duration::from_millis(250), progress_rx.recv()).await;
    release_tx.send(()).unwrap();
    let response = request_task.await.unwrap().unwrap();
    assert!(matches!(response, ThemeResponse::Labelled(_)));
    assert!(
        matches!(first, Ok(Some((0, 2)))),
        "progress must arrive before the blocking backend finishes: {first:?}"
    );
    assert_eq!(progress_rx.recv().await, Some((2, 2)));

    drop(client);
    task.abort();
}

#[tokio::test]
async fn typed_rpc_uses_header_progress_page_end_order_on_raw_frames() {
    let (_directory, endpoint, secret, task) = start_server().await;
    let (mut raw, session) = raw_authenticated_stream(&endpoint, &secret).await;
    write_frame(
        &mut raw,
        &v1::ClientFrame {
            correlation_id: 42,
            payload: Some(v1::client_frame::Payload::TypedCorpusThemes(
                typed_label_wire(session),
            )),
        },
        MAX_MESSAGE_BYTES,
    )
    .await
    .unwrap();

    let mut events = Vec::new();
    loop {
        let frame = read_frame::<_, v1::ServerFrame>(&mut raw, MAX_MESSAGE_BYTES)
            .await
            .unwrap();
        match frame.payload {
            Some(v1::server_frame::Payload::ThemeEvent(event)) => events.push(event.payload),
            Some(v1::server_frame::Payload::StreamEnd(_)) => break,
            other => panic!("unexpected typed response frame: {other:?}"),
        }
    }
    assert!(matches!(
        events.first(),
        Some(Some(v1::theme_event::Payload::Header(_)))
    ));
    let progress = events
        .iter()
        .filter_map(|event| match event {
            Some(v1::theme_event::Payload::Progress(progress)) => {
                Some((progress.done, progress.total))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(progress, vec![(1, 3), (2, 3), (3, 3)]);
    assert!(matches!(
        events.last(),
        Some(Some(v1::theme_event::Payload::End(_)))
    ));
    let header = events
        .iter()
        .position(|event| matches!(event, Some(v1::theme_event::Payload::Header(_))));
    let first_progress = events
        .iter()
        .position(|event| matches!(event, Some(v1::theme_event::Payload::Progress(_))));
    let first_page = events
        .iter()
        .position(|event| matches!(event, Some(v1::theme_event::Payload::Page(_))));
    assert!(header < first_progress && first_progress < first_page);

    drop(raw);
    task.abort();
}

#[tokio::test]
async fn stream_bound_truncation_is_reported_instead_of_thinning_silently() {
    let directory = test_directory();
    let endpoint = Endpoint::for_runtime_directory(&directory);
    let secret = LaunchSecret::from_bytes([54; 32]);
    let limits = ProtocolLimits::new(
        64 * 1024,
        128 * 1024,
        MAX_CONCURRENT_REQUESTS,
        REQUEST_DEADLINE,
        STREAM_DEADLINE,
        SHUTDOWN_DEADLINE,
    )
    .unwrap();
    let task = tokio::spawn(
        WorkerServer::with_corpus_theme_backend(
            WorkerConfig::new(endpoint.clone(), secret.clone()).with_limits(limits),
            Arc::new(StubBackend),
        )
        .run(),
    );
    wait_for_endpoint(&endpoint).await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();

    let response = client
        .corpus_themes("bounded-analyze", &analyze_request())
        .await
        .unwrap();
    let ThemeResponse::Themes(themes) = response else {
        panic!("expected themes");
    };
    assert!(themes.map_points.len() < 5_000);
    assert!(themes.response_truncated);
    assert!(themes.map_points_truncated);
    assert!(
        !themes.map_sampled,
        "transport truncation is not analysis sampling"
    );
    assert!(
        !themes.mixtures_truncated,
        "map omission must not mark mixtures"
    );

    drop(client);
    task.abort();
}

#[tokio::test]
async fn old_json_request_still_receives_the_legacy_bounded_json_response() {
    let (_directory, endpoint, secret, task) = start_server().await;
    let (mut raw, session) = raw_authenticated_stream(&endpoint, &secret).await;
    write_frame(
        &mut raw,
        &v1::ClientFrame {
            correlation_id: 42,
            payload: Some(v1::client_frame::Payload::CorpusThemes(
                v1::CorpusThemesRequest {
                    session: Some(session),
                    request_id: "legacy-analyze".to_owned(),
                    payload: encode_request(&analyze_request()).unwrap(),
                    ..Default::default()
                },
            )),
        },
        MAX_MESSAGE_BYTES,
    )
    .await
    .unwrap();

    let mut legacy_response = None;
    loop {
        let frame = read_frame::<_, v1::ServerFrame>(&mut raw, MAX_MESSAGE_BYTES)
            .await
            .unwrap();
        match frame.payload {
            Some(v1::server_frame::Payload::CorpusThemes(response)) => {
                legacy_response = Some(response);
            }
            Some(v1::server_frame::Payload::StreamEnd(_)) => break,
            other => panic!("unexpected legacy response frame: {other:?}"),
        }
    }
    let response = fm_semantic_worker::corpus_theme_ipc::decode_response(
        &legacy_response.expect("legacy response").payload,
    )
    .unwrap();
    let ThemeResponse::Themes(themes) = response else {
        panic!("expected legacy themes");
    };
    assert!(themes.map_sampled);
    assert!(themes.map_points.len() < 5_000);

    drop(raw);
    task.abort();
}

#[tokio::test]
async fn malformed_legacy_theme_requests_are_remote_invalid_requests() {
    use fm_semantic_worker::facet_filter::{FacetFilter, FacetFilterOp, FacetFilterValue};

    let filtered_scope = CorpusScope {
        facet_filters: vec![FacetFilter {
            key: "source".to_owned(),
            op: FacetFilterOp::Eq,
            value: FacetFilterValue::Text("news".to_owned()),
        }],
        ..scope()
    };
    let valid: serde_json::Value = serde_json::from_slice(
        &encode_request(&ThemeRequest::Status {
            scope: filtered_scope,
        })
        .unwrap(),
    )
    .unwrap();
    let mut unknown_operation = valid.clone();
    unknown_operation["operation"] = serde_json::Value::String("unknownOperation".to_owned());
    let mut missing_value = valid.clone();
    missing_value["scope"]["facet_filters"][0]
        .as_object_mut()
        .unwrap()
        .remove("value");
    let mut malformed_filters = valid;
    malformed_filters["scope"]["facet_filters"] =
        serde_json::Value::String("not-a-filter-list".to_owned());

    let (_directory, endpoint, secret, task) = start_server().await;
    let (mut raw, session) = raw_authenticated_stream(&endpoint, &secret).await;
    for (index, payload) in [unknown_operation, missing_value, malformed_filters]
        .into_iter()
        .enumerate()
    {
        let correlation_id = 100 + index as u64;
        write_frame(
            &mut raw,
            &v1::ClientFrame {
                correlation_id,
                payload: Some(v1::client_frame::Payload::CorpusThemes(
                    v1::CorpusThemesRequest {
                        session: Some(session.clone()),
                        request_id: format!("malformed-legacy-{index}"),
                        payload: serde_json::to_vec(&payload).unwrap(),
                        ..Default::default()
                    },
                )),
            },
            MAX_MESSAGE_BYTES,
        )
        .await
        .unwrap();

        loop {
            let frame = read_frame::<_, v1::ServerFrame>(&mut raw, MAX_MESSAGE_BYTES)
                .await
                .unwrap();
            match frame.payload {
                Some(v1::server_frame::Payload::Error(error)) => {
                    assert_eq!(error.code, v1::ErrorCode::InvalidRequest as i32);
                    break;
                }
                // Request registration emits a terminal frame after the error; it may
                // remain queued while the next iteration starts.
                Some(v1::server_frame::Payload::StreamEnd(_)) => {}
                other => panic!("unexpected malformed-request response: {other:?}"),
            }
        }
    }

    drop(raw);
    task.abort();
}

#[tokio::test]
async fn legacy_only_negotiation_still_uses_the_json_rpc() {
    let directory = test_directory();
    let path = directory.join("legacy-worker.sock");
    let endpoint = Endpoint::Unix(path.clone());
    let secret = LaunchSecret::from_bytes([55; 32]);
    use std::os::unix::fs::PermissionsExt;
    let listener = tokio::net::UnixListener::bind(path.clone()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let negotiate = read_frame::<_, v1::ClientFrame>(&mut stream, MAX_MESSAGE_BYTES)
            .await
            .unwrap();
        write_frame(
            &mut stream,
            &v1::ServerFrame {
                correlation_id: negotiate.correlation_id,
                payload: Some(v1::server_frame::Payload::Negotiated(
                    v1::NegotiateResponse {
                        selected_version: 1,
                        capabilities: vec![v1::Capability::CorpusThemes as i32],
                        limits: Some(v1::ProtocolLimits {
                            maximum_message_bytes: MAX_MESSAGE_BYTES as u64,
                            maximum_stream_bytes: MAX_STREAM_BYTES,
                            maximum_concurrent_requests: MAX_CONCURRENT_REQUESTS as u32,
                            request_deadline_ms: REQUEST_DEADLINE.as_millis() as u64,
                            stream_deadline_ms: STREAM_DEADLINE.as_millis() as u64,
                            shutdown_deadline_ms: SHUTDOWN_DEADLINE.as_millis() as u64,
                            maximum_pdf_ingestion_bytes: 0,
                        }),
                    },
                )),
            },
            MAX_MESSAGE_BYTES,
        )
        .await
        .unwrap();
        write_frame(
            &mut stream,
            &v1::ServerFrame {
                correlation_id: negotiate.correlation_id,
                payload: Some(v1::server_frame::Payload::StreamEnd(v1::StreamEnd {})),
            },
            MAX_MESSAGE_BYTES,
        )
        .await
        .unwrap();

        let open = read_frame::<_, v1::ClientFrame>(&mut stream, MAX_MESSAGE_BYTES)
            .await
            .unwrap();
        write_frame(
            &mut stream,
            &v1::ServerFrame {
                correlation_id: open.correlation_id,
                payload: Some(v1::server_frame::Payload::SessionOpened(
                    v1::OpenSessionResponse {
                        session_id: "legacy-session".to_owned(),
                        session_token: vec![7; 32],
                        expires_at_unix_ms: u64::MAX,
                    },
                )),
            },
            MAX_MESSAGE_BYTES,
        )
        .await
        .unwrap();
        write_frame(
            &mut stream,
            &v1::ServerFrame {
                correlation_id: open.correlation_id,
                payload: Some(v1::server_frame::Payload::StreamEnd(v1::StreamEnd {})),
            },
            MAX_MESSAGE_BYTES,
        )
        .await
        .unwrap();

        let request = read_frame::<_, v1::ClientFrame>(&mut stream, MAX_MESSAGE_BYTES)
            .await
            .unwrap();
        let payload = request.payload.clone();
        let response = encode_response_bounded(
            ThemeResponse::Themes(Box::new(themes_with_points(1))),
            MAX_MESSAGE_BYTES,
        )
        .unwrap();
        write_frame(
            &mut stream,
            &v1::ServerFrame {
                correlation_id: request.correlation_id,
                payload: Some(v1::server_frame::Payload::CorpusThemes(
                    v1::CorpusThemesResponse { payload: response },
                )),
            },
            MAX_MESSAGE_BYTES,
        )
        .await
        .unwrap();
        write_frame(
            &mut stream,
            &v1::ServerFrame {
                correlation_id: request.correlation_id,
                payload: Some(v1::server_frame::Payload::StreamEnd(v1::StreamEnd {})),
            },
            MAX_MESSAGE_BYTES,
        )
        .await
        .unwrap();
        payload
    });

    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    let response = client
        .corpus_themes("legacy-fallback", &analyze_request())
        .await
        .unwrap();
    assert!(matches!(response, ThemeResponse::Themes(_)));
    let payload = server.await.unwrap();
    assert!(matches!(
        payload,
        Some(v1::client_frame::Payload::CorpusThemes(request))
            if !request.payload.is_empty() && request.analyze.is_none()
    ));
}

async fn raw_authenticated_stream(
    endpoint: &Endpoint,
    secret: &LaunchSecret,
) -> (tokio::net::UnixStream, v1::SessionContext) {
    let Endpoint::Unix(path) = endpoint;
    let mut stream = tokio::net::UnixStream::connect(path)
        .await
        .expect("connect raw test client");
    write_frame(
        &mut stream,
        &v1::ClientFrame {
            correlation_id: 1,
            payload: Some(v1::client_frame::Payload::Negotiate(v1::NegotiateRequest {
                minimum_version: 1,
                maximum_version: 1,
                requested_capabilities: Vec::new(),
            })),
        },
        MAX_MESSAGE_BYTES,
    )
    .await
    .unwrap();
    let negotiated = read_frame::<_, v1::ServerFrame>(&mut stream, MAX_MESSAGE_BYTES)
        .await
        .unwrap();
    assert!(matches!(
        negotiated.payload,
        Some(v1::server_frame::Payload::Negotiated(_))
    ));
    let _ = read_frame::<_, v1::ServerFrame>(&mut stream, MAX_MESSAGE_BYTES)
        .await
        .unwrap();
    write_frame(
        &mut stream,
        &v1::ClientFrame {
            correlation_id: 2,
            payload: Some(v1::client_frame::Payload::OpenSession(
                v1::OpenSessionRequest {
                    authentication_token: secret.as_bytes().to_vec(),
                },
            )),
        },
        MAX_MESSAGE_BYTES,
    )
    .await
    .unwrap();
    let opened = read_frame::<_, v1::ServerFrame>(&mut stream, MAX_MESSAGE_BYTES)
        .await
        .unwrap();
    let Some(v1::server_frame::Payload::SessionOpened(opened)) = opened.payload else {
        panic!("worker did not open raw test session");
    };
    let _ = read_frame::<_, v1::ServerFrame>(&mut stream, MAX_MESSAGE_BYTES)
        .await
        .unwrap();
    (
        stream,
        v1::SessionContext {
            session_id: opened.session_id,
            session_token: opened.session_token,
        },
    )
}
