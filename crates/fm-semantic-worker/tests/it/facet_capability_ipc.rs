//! Fail-closed compatibility for facet-bearing requests on older workers.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use fm_semantic_protocol::{
    MAX_CONCURRENT_REQUESTS, MAX_MESSAGE_BYTES, MAX_STREAM_BYTES, REQUEST_DEADLINE,
    SHUTDOWN_DEADLINE, STREAM_DEADLINE, read_frame, v1, write_frame,
};
use fm_semantic_worker::corpus_theme_ipc::ThemeRequest;
use fm_semantic_worker::corpus_theme_storage::CorpusScope;
use fm_semantic_worker::corpus_themes::CorpusThemeConfig;
use fm_semantic_worker::facet_filter::{FacetFilter, FacetFilterOp, FacetFilterValue};
use fm_semantic_worker::knowledge_retrieval::{
    KnowledgeQuery, KnowledgeRetrievalPolicy, KnowledgeRetrievalReason, KnowledgeRetrievalRequest,
    KnowledgeRetrievalScope, KnowledgeRoute,
};
use fm_semantic_worker::semantic_search::SearchCoverage;
use fm_semantic_worker::semantic_storage::QueryFilters;
use fm_semantic_worker::vocabulary_labelling::{ConceptVector, ConceptVectorKind, LabellingConfig};
use fm_semantic_worker::vocabulary_themes::VocabularyThemeConfig;
use fm_semantic_worker::{ClientError, Endpoint, LaunchSecret, WorkerClient};

fn facet_filter() -> FacetFilter {
    FacetFilter {
        key: "source".to_owned(),
        op: FacetFilterOp::Eq,
        value: FacetFilterValue::Text("news".to_owned()),
    }
}

fn knowledge_request() -> KnowledgeRetrievalRequest {
    KnowledgeRetrievalRequest {
        queries: vec![KnowledgeQuery {
            text: "wind turbines".to_owned(),
            reason: KnowledgeRetrievalReason::Subject,
        }],
        intent: v1::QueryIntent::Search,
        route: KnowledgeRoute::FullText,
        scopes: vec![KnowledgeRetrievalScope {
            filters: QueryFilters {
                tenant_id: "tenant".to_owned(),
                ..QueryFilters::default()
            },
            source_restriction: Default::default(),
        }],
        current_hashes: HashMap::new(),
        coverage: SearchCoverage::default(),
        policy: KnowledgeRetrievalPolicy::default_search(),
        facet_filters: Vec::new(),
    }
}

fn filtered_scope() -> CorpusScope {
    CorpusScope {
        tenant_id: "tenant".to_owned(),
        library_id: "library".to_owned(),
        source_ids: vec!["source-1".to_owned()],
        facet_filters: vec![facet_filter()],
    }
}

fn theme_requests() -> Vec<ThemeRequest> {
    vec![
        ThemeRequest::Status {
            scope: filtered_scope(),
        },
        ThemeRequest::Analyze {
            scope: filtered_scope(),
            config: CorpusThemeConfig::default(),
        },
        ThemeRequest::Sources {
            scope: filtered_scope(),
            theme: Some(0),
            fingerprint: "fingerprint".to_owned(),
            limit: 10,
        },
        ThemeRequest::Concepts {
            scope: filtered_scope(),
            vocabulary_id: "topics".to_owned(),
            hierarchy: Vec::new(),
            config: VocabularyThemeConfig::default(),
        },
        ThemeRequest::LabelConcepts {
            scope: filtered_scope(),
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
        },
    ]
}

fn assert_facet_capability_unavailable<T: std::fmt::Debug>(result: Result<T, ClientError>) {
    match result {
        Err(ClientError::CapabilityUnavailable {
            capability: v1::Capability::StructuredFacetFilters,
        }) => {}
        other => panic!("expected StructuredFacetFilters capability rejection: {other:?}"),
    }
}

fn assert_multi_vector_capability_unavailable<T: std::fmt::Debug>(result: Result<T, ClientError>) {
    match result {
        Err(ClientError::CapabilityUnavailable {
            capability: v1::Capability::MultiVectorLabelling,
        }) => {}
        other => panic!("expected MultiVectorLabelling capability rejection: {other:?}"),
    }
}

fn multi_vector_label_request() -> ThemeRequest {
    ThemeRequest::LabelConcepts {
        scope: CorpusScope {
            facet_filters: Vec::new(),
            ..filtered_scope()
        },
        vocabulary_id: "topics".to_owned(),
        request_digest: "digest".to_owned(),
        concepts: vec![
            ConceptVector {
                uri: "urn:concept:a".to_owned(),
                kind: ConceptVectorKind::PrefLabel,
                text: "concept a".to_owned(),
                vector: vec![0.5, 0.5],
            },
            ConceptVector {
                uri: "urn:concept:a".to_owned(),
                kind: ConceptVectorKind::AltLabel,
                text: "alternative a".to_owned(),
                vector: vec![0.5, 0.5],
            },
        ],
        lexical_labels: Vec::new(),
        config: LabellingConfig::default(),
    }
}

fn lexical_only_response() -> [v1::server_frame::Payload; 3] {
    [
        v1::server_frame::Payload::ThemeEvent(v1::ThemeEvent {
            payload: Some(v1::theme_event::Payload::Header(v1::ThemeResponseHeader {
                kind: v1::ThemeResponseKind::LabelConcepts as i32,
            })),
        }),
        v1::server_frame::Payload::ThemeEvent(v1::ThemeEvent {
            payload: Some(v1::theme_event::Payload::Page(v1::ThemeResponsePage {
                payload: Some(v1::theme_response_page::Payload::LabelConcepts(
                    v1::LabelConceptsResponse {
                        labelled: 0,
                        generation: 1,
                        unchanged: false,
                        chunks: 1,
                        annotations: 0,
                        matched_concepts: 0,
                    },
                )),
            })),
        }),
        v1::server_frame::Payload::ThemeEvent(v1::ThemeEvent {
            payload: Some(v1::theme_event::Payload::End(v1::ThemeResponseEnd {
                truncated: false,
                page_count: 1,
                non_sampleable_truncated: false,
                map_points_truncated: false,
            })),
        }),
    ]
}

async fn start_old_worker() -> (
    tempfile::TempDir,
    Endpoint,
    LaunchSecret,
    Arc<Mutex<Vec<v1::ClientFrame>>>,
    tokio::task::JoinHandle<()>,
) {
    start_old_worker_with_capabilities(vec![
        v1::Capability::KnowledgeSearch,
        v1::Capability::CorpusThemes,
        v1::Capability::TypedCorpusThemes,
    ])
    .await
}

async fn start_old_worker_with_capabilities(
    capabilities: Vec<v1::Capability>,
) -> (
    tempfile::TempDir,
    Endpoint,
    LaunchSecret,
    Arc<Mutex<Vec<v1::ClientFrame>>>,
    tokio::task::JoinHandle<()>,
) {
    let directory = tempfile::Builder::new()
        .prefix("fm-facet-capability-")
        .tempdir()
        .unwrap();
    let path = directory.path().join("old-worker.sock");
    let endpoint = Endpoint::Unix(path.clone());
    let secret = LaunchSecret::from_bytes([91; 32]);
    let listener = tokio::net::UnixListener::bind(path.clone()).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let received = Arc::new(Mutex::new(Vec::new()));
    let server_received = Arc::clone(&received);
    let task = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let negotiate = read_frame::<_, v1::ClientFrame>(&mut stream, MAX_MESSAGE_BYTES)
            .await
            .unwrap();
        assert!(negotiate.payload.as_ref().is_some_and(|payload| matches!(
            payload,
            v1::client_frame::Payload::Negotiate(request)
                if request.requested_capabilities.contains(
                    &(v1::Capability::StructuredFacetFilters as i32)
                )
        )));
        write_frame(
            &mut stream,
            &v1::ServerFrame {
                correlation_id: negotiate.correlation_id,
                payload: Some(v1::server_frame::Payload::Negotiated(
                    v1::NegotiateResponse {
                        selected_version: 1,
                        // Deliberately omit capabilities that an older rolling-compatible
                        // worker would not know about.
                        capabilities: capabilities.into_iter().map(i32::from).collect(),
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
                        session_id: "old-session".to_owned(),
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

        loop {
            let Ok(frame) = read_frame::<_, v1::ClientFrame>(&mut stream, MAX_MESSAGE_BYTES).await
            else {
                break;
            };
            server_received.lock().unwrap().push(frame.clone());
            let lexical_only = match &frame.payload {
                Some(v1::client_frame::Payload::TypedCorpusThemes(request)) => {
                    request.label_concepts.as_ref().is_some_and(|label| {
                        label.concepts.is_empty() && !label.lexical_labels.is_empty()
                    })
                }
                _ => false,
            };
            if lexical_only {
                for payload in lexical_only_response() {
                    write_frame(
                        &mut stream,
                        &v1::ServerFrame {
                            correlation_id: frame.correlation_id,
                            payload: Some(payload),
                        },
                        MAX_MESSAGE_BYTES,
                    )
                    .await
                    .unwrap();
                }
                write_frame(
                    &mut stream,
                    &v1::ServerFrame {
                        correlation_id: frame.correlation_id,
                        payload: Some(v1::server_frame::Payload::StreamEnd(v1::StreamEnd {})),
                    },
                    MAX_MESSAGE_BYTES,
                )
                .await
                .unwrap();
                continue;
            }
            // Unblock a broken client so the regression reports the unexpected remote
            // response rather than hanging until its deadline.
            write_frame(
                &mut stream,
                &v1::ServerFrame {
                    correlation_id: frame.correlation_id,
                    payload: Some(v1::server_frame::Payload::Error(v1::ProtocolError {
                        code: v1::ErrorCode::Internal as i32,
                        message: "an old worker must not receive facet filters".to_owned(),
                        retryable: false,
                        required_protocol_version: 0,
                    })),
                },
                MAX_MESSAGE_BYTES,
            )
            .await
            .unwrap();
        }
    });
    (directory, endpoint, secret, received, task)
}

#[tokio::test]
async fn old_typed_workers_reject_multi_vector_labelling_before_rpc() {
    let (_directory, endpoint, secret, received, task) = start_old_worker().await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    assert!(client.supports(v1::Capability::TypedCorpusThemes));
    assert!(!client.supports(v1::Capability::MultiVectorLabelling));

    assert_multi_vector_capability_unavailable(
        client
            .corpus_themes("old-typed-multi-vector", &multi_vector_label_request())
            .await,
    );

    assert!(received.lock().unwrap().is_empty());
    drop(client);
    task.abort();
}

#[tokio::test]
async fn phase_a_workers_reject_example_aware_labelling_before_rpc() {
    let (_directory, endpoint, secret, received, task) = start_old_worker_with_capabilities(vec![
        v1::Capability::CorpusThemes,
        v1::Capability::TypedCorpusThemes,
        v1::Capability::MultiVectorLabelling,
    ])
    .await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    assert!(client.supports(v1::Capability::MultiVectorLabelling));
    let mut request = multi_vector_label_request();
    let ThemeRequest::LabelConcepts { scope, .. } = &mut request else {
        panic!("expected labelling request");
    };
    scope.facet_filters.clear();

    let result = client
        .corpus_themes("phase-a-example-vectors", &request)
        .await;

    assert!(
        matches!(result, Err(ClientError::CapabilityUnavailable { .. })),
        "a Phase A worker must not receive example or negative-example vectors: {result:?}"
    );
    assert!(received.lock().unwrap().is_empty());
    drop(client);
    task.abort();
}

#[tokio::test]
async fn phase_b_workers_reject_lexical_labels_and_non_default_config_before_rpc() {
    let (_directory, endpoint, secret, received, task) = start_old_worker_with_capabilities(vec![
        v1::Capability::CorpusThemes,
        v1::Capability::TypedCorpusThemes,
        v1::Capability::MultiVectorLabelling,
        v1::Capability::ExampleVectorLabelling,
    ])
    .await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    let mut lexical = multi_vector_label_request();
    let ThemeRequest::LabelConcepts { lexical_labels, .. } = &mut lexical else {
        panic!("expected labelling request");
    };
    *lexical_labels = vec![
        fm_semantic_worker::vocabulary_labelling::ConceptLexicalLabel {
            uri: "urn:concept:a".into(),
            text: "hidden coded".into(),
        },
    ];
    assert!(matches!(
        client.corpus_themes("old-lexical", &lexical).await,
        Err(ClientError::CapabilityUnavailable {
            capability: v1::Capability::LexicalLabelling
        })
    ));

    let mut configured = multi_vector_label_request();
    let ThemeRequest::LabelConcepts { config, .. } = &mut configured else {
        panic!("expected labelling request");
    };
    config.spread_factor = 4.5;
    assert!(matches!(
        client.corpus_themes("old-config", &configured).await,
        Err(ClientError::CapabilityUnavailable {
            capability: v1::Capability::LexicalLabelling
        })
    ));
    assert!(received.lock().unwrap().is_empty());
    drop(client);
    task.abort();
}

#[tokio::test]
async fn invalid_legacy_fuzzy_config_is_invalid_request_before_capability_negotiation() {
    let (_directory, endpoint, secret, received, task) = start_old_worker().await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    let mut request = multi_vector_label_request();
    let ThemeRequest::LabelConcepts { config, .. } = &mut request else {
        panic!("expected labelling request");
    };
    config.lexical_fuzzy_distance = 3;
    assert!(matches!(
        client.corpus_themes("invalid-fuzzy", &request).await,
        Err(ClientError::Remote {
            code: v1::ErrorCode::InvalidRequest,
            ..
        })
    ));
    assert!(received.lock().unwrap().is_empty());
    drop(client);
    task.abort();
}

#[tokio::test]
async fn legacy_only_workers_reject_multi_vector_labelling_before_rpc() {
    let (_directory, endpoint, secret, received, task) =
        start_old_worker_with_capabilities(vec![v1::Capability::CorpusThemes]).await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    assert!(!client.supports(v1::Capability::TypedCorpusThemes));
    assert!(!client.supports(v1::Capability::MultiVectorLabelling));

    assert_multi_vector_capability_unavailable(
        client
            .corpus_themes("old-legacy-multi-vector", &multi_vector_label_request())
            .await,
    );

    assert!(received.lock().unwrap().is_empty());
    drop(client);
    task.abort();
}

#[tokio::test]
async fn lexical_only_old_worker_receives_request_without_vector_capabilities() {
    let (_directory, endpoint, secret, received, task) = start_old_worker_with_capabilities(vec![
        v1::Capability::CorpusThemes,
        v1::Capability::TypedCorpusThemes,
        v1::Capability::LexicalLabelling,
    ])
    .await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    assert!(!client.supports(v1::Capability::MultiVectorLabelling));
    assert!(!client.supports(v1::Capability::ExampleVectorLabelling));

    let mut request = multi_vector_label_request();
    let ThemeRequest::LabelConcepts {
        concepts,
        lexical_labels,
        ..
    } = &mut request
    else {
        panic!("expected labelling request");
    };
    concepts.clear();
    *lexical_labels = vec![
        fm_semantic_worker::vocabulary_labelling::ConceptLexicalLabel {
            uri: "urn:concept:a".into(),
            text: "hidden coded".into(),
        },
    ];

    let response = client
        .corpus_themes("old-lexical-only", &request)
        .await
        .expect("a lexical-only request must not require vector capabilities");
    assert!(matches!(
        response,
        fm_semantic_worker::corpus_theme_ipc::ThemeResponse::Labelled(outcome)
            if outcome.chunks == 1
    ));
    assert_eq!(received.lock().unwrap().len(), 1);
    drop(client);
    task.abort();
}

#[tokio::test]
async fn old_workers_reject_request_and_partition_knowledge_facets_before_rpc() {
    let (_directory, endpoint, secret, received, task) = start_old_worker().await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    assert!(!client.supports(v1::Capability::StructuredFacetFilters));

    let mut request_level = knowledge_request();
    request_level.facet_filters = vec![facet_filter()];
    assert_facet_capability_unavailable(
        client
            .knowledge_search("old-request-level-facets", &request_level)
            .await,
    );

    let mut partition_level = knowledge_request();
    partition_level.scopes[0].filters.facet_filters = vec![facet_filter()];
    assert_facet_capability_unavailable(
        client
            .knowledge_search("old-partition-level-facets", &partition_level)
            .await,
    );

    assert!(received.lock().unwrap().is_empty());
    drop(client);
    task.abort();
}

#[tokio::test]
async fn old_workers_reject_every_filtered_theme_operation_before_typed_or_legacy_rpc() {
    let (_directory, endpoint, secret, received, task) = start_old_worker().await;
    let client = WorkerClient::connect(&endpoint, secret).await.unwrap();
    assert!(client.supports(v1::Capability::TypedCorpusThemes));
    assert!(!client.supports(v1::Capability::StructuredFacetFilters));

    for (index, request) in theme_requests().into_iter().enumerate() {
        assert_facet_capability_unavailable(
            client
                .corpus_themes(&format!("old-filtered-theme-{index}"), &request)
                .await,
        );
    }

    assert!(received.lock().unwrap().is_empty());
    drop(client);
    task.abort();
}
