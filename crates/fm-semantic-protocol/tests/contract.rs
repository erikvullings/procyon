//! Public protobuf contract and authority-boundary tests.

use fm_semantic_protocol::{RequestValidationError, v1, validate_ingestion, validate_query};
use prost::Message;

fn session() -> v1::SessionContext {
    v1::SessionContext {
        session_id: "session-1".to_owned(),
        session_token: b"opaque-token".to_vec(),
    }
}

fn scope() -> v1::ResourceScope {
    v1::ResourceScope {
        tenant_id: "tenant-1".to_owned(),
        library_id: "library-1".to_owned(),
    }
}

fn encoded_len(message: &impl Message) -> usize {
    message.encoded_len()
}

fn assert_ingestion_request_shape(request: v1::IngestionRequest) {
    let v1::IngestionRequest {
        session,
        scope,
        request_id,
        payload,
    } = request;
    assert!(session.is_some());
    assert!(scope.is_some());
    assert!(!request_id.is_empty());
    assert!(payload.is_some());
}

fn assert_query_request_shape(request: v1::QueryRequest) {
    let v1::QueryRequest {
        session,
        scope,
        request_id,
        query,
        maximum_results,
        concept_query,
        intent,
    } = request;
    assert!(session.is_some());
    assert!(scope.is_some());
    assert!(!request_id.is_empty());
    assert!(!query.is_empty());
    assert!(maximum_results > 0);
    assert!(concept_query.is_none());
    assert_eq!(intent, v1::QueryIntent::Search as i32);
}

#[test]
fn ingestion_and_query_are_scoped_and_carry_no_path_authority() {
    let start = v1::IngestionStart {
        document_id: "document-1".to_owned(),
        metadata: vec![v1::MetadataEntry {
            key: "title".to_owned(),
            value: "Quarterly report".to_owned(),
        }],
        media_type: "text/plain".to_owned(),
        expected_content_bytes: 12,
        pdf_images_consented: false,
        expected_sha256: Vec::new(),
    };

    // Exhaustive destructuring makes adding path, root, credential, action, or
    // network authority to this public DTO a compile-time contract change.
    let v1::IngestionStart {
        document_id,
        metadata,
        media_type,
        expected_content_bytes,
        pdf_images_consented,
        expected_sha256,
    } = start.clone();
    assert_eq!(document_id, "document-1");
    assert_eq!(metadata.len(), 1);
    assert_eq!(media_type, "text/plain");
    assert_eq!(expected_content_bytes, 12);
    assert!(!pdf_images_consented);
    assert!(expected_sha256.is_empty());

    let ingestion = v1::IngestionRequest {
        session: Some(session()),
        scope: Some(scope()),
        request_id: "request-1".to_owned(),
        payload: Some(v1::ingestion_request::Payload::Start(start)),
    };
    assert_eq!(validate_ingestion(&ingestion), Ok(()));
    assert_ingestion_request_shape(ingestion);

    let query = v1::QueryRequest {
        session: Some(session()),
        scope: Some(scope()),
        request_id: "request-2".to_owned(),
        query: "revenue".to_owned(),
        maximum_results: 20,
        concept_query: None,
        intent: v1::QueryIntent::Search as i32,
    };
    assert_eq!(validate_query(&query), Ok(()));
    assert_query_request_shape(query.clone());

    let mut unscoped = query;
    unscoped.scope = None;
    assert_eq!(
        validate_query(&unscoped),
        Err(RequestValidationError::MissingScope)
    );
}

#[test]
fn typed_query_intents_round_trip_and_reject_unknown_or_concept_roles() {
    let mut query = v1::QueryRequest {
        session: Some(session()),
        scope: Some(scope()),
        request_id: "intent-query".into(),
        query: "find code".into(),
        maximum_results: 10,
        concept_query: None,
        intent: v1::QueryIntent::CodeRetrieval as i32,
    };
    let decoded = v1::QueryRequest::decode(query.encode_to_vec().as_slice()).unwrap();
    assert_eq!(decoded.intent, query.intent);
    assert_eq!(validate_query(&decoded), Ok(()));
    query.intent = v1::QueryIntent::QuestionAnswering as i32;
    assert_eq!(validate_query(&query), Ok(()));
    query.intent = 99;
    assert_eq!(
        validate_query(&query),
        Err(RequestValidationError::InvalidQueryIntent)
    );
    query.intent = v1::QueryIntent::QuestionAnswering as i32;
    query.concept_query = Some(v1::ConceptQuery {
        vocabulary_id: "v".into(),
        concept_uris: vec!["urn:concept:a".into()],
        ..Default::default()
    });
    assert_eq!(
        validate_query(&query),
        Err(RequestValidationError::InvalidQueryIntent)
    );
}

#[test]
fn concept_queries_are_bounded_and_do_not_require_text() {
    let mut query = v1::QueryRequest {
        session: Some(session()),
        scope: Some(scope()),
        request_id: "request-concepts".to_owned(),
        query: String::new(),
        maximum_results: 20,
        concept_query: Some(v1::ConceptQuery {
            vocabulary_id: "vocabulary-1".to_owned(),
            concept_uris: vec!["urn:concept:revenue".to_owned()],
            root_id: None,
            workspace_id: Some("workspace-1".to_owned()),
            include_unavailable: true,
            offset: 0,
        }),
        intent: v1::QueryIntent::Search as i32,
    };
    assert_eq!(validate_query(&query), Ok(()));

    query.concept_query.as_mut().unwrap().vocabulary_id.clear();
    assert_eq!(
        validate_query(&query),
        Err(RequestValidationError::InvalidConceptQuery)
    );
    query.concept_query.as_mut().unwrap().vocabulary_id = "vocabulary-1".to_owned();
    query.concept_query.as_mut().unwrap().concept_uris.clear();
    assert_eq!(
        validate_query(&query),
        Err(RequestValidationError::InvalidConceptQuery)
    );
    query.concept_query.as_mut().unwrap().concept_uris = (0..257)
        .map(|index| format!("urn:concept:{index}"))
        .collect();
    assert_eq!(
        validate_query(&query),
        Err(RequestValidationError::InvalidConceptQuery)
    );
}

#[test]
fn typed_theme_requests_and_stream_events_round_trip() {
    let request = v1::CorpusThemesRequest {
        session: Some(session()),
        request_id: "theme-1".to_owned(),
        analyze: Some(v1::ThemeAnalyzeRequest {
            scope: Some(v1::ThemeScope {
                tenant_id: "tenant-1".to_owned(),
                library_id: "library-1".to_owned(),
                source_ids: vec!["source-1".to_owned()],
                facet_filters: Vec::new(),
            }),
            config: Some(v1::CorpusThemeConfig {
                max_map_points: 5_000,
                ..Default::default()
            }),
        }),
        ..Default::default()
    };
    let decoded = v1::CorpusThemesRequest::decode(request.encode_to_vec().as_slice()).unwrap();
    assert_eq!(decoded.request_id, "theme-1");
    assert_eq!(
        decoded
            .analyze
            .and_then(|request| request.config)
            .map(|config| config.max_map_points),
        Some(5_000)
    );
    let frame = v1::ClientFrame {
        correlation_id: 42,
        payload: Some(v1::client_frame::Payload::TypedCorpusThemes(request)),
    };
    let decoded = v1::ClientFrame::decode(frame.encode_to_vec().as_slice()).unwrap();
    assert!(matches!(
        decoded.payload,
        Some(v1::client_frame::Payload::TypedCorpusThemes(_))
    ));

    for event in [
        v1::theme_event::Payload::Header(v1::ThemeResponseHeader {
            kind: v1::ThemeResponseKind::Analyze as i32,
        }),
        v1::theme_event::Payload::Page(v1::ThemeResponsePage {
            payload: Some(v1::theme_response_page::Payload::Analyze(
                v1::ThemeAnalyzeResponse::default(),
            )),
        }),
        v1::theme_event::Payload::Progress(v1::ThemeProgress { done: 1, total: 2 }),
        v1::theme_event::Payload::End(v1::ThemeResponseEnd {
            truncated: true,
            page_count: 2,
            non_sampleable_truncated: false,
            map_points_truncated: true,
        }),
    ] {
        let frame = v1::ServerFrame {
            correlation_id: 42,
            payload: Some(v1::server_frame::Payload::ThemeEvent(v1::ThemeEvent {
                payload: Some(event),
            })),
        };
        let decoded = v1::ServerFrame::decode(frame.encode_to_vec().as_slice()).unwrap();
        assert!(matches!(
            decoded.payload,
            Some(v1::server_frame::Payload::ThemeEvent(_))
        ));
    }
}

#[test]
fn contract_exposes_health_jobs_results_events_cancellation_and_shutdown() {
    let lengths = [
        encoded_len(&v1::HealthRequest {
            session: Some(session()),
        }),
        encoded_len(&v1::CancelRequest {
            session: Some(session()),
            request_id: "request-1".to_owned(),
        }),
        encoded_len(&v1::IngestionJobRequest {
            session: Some(session()),
            scope: Some(scope()),
            job_id: "job-1".to_owned(),
        }),
        encoded_len(&v1::QueryEvent {
            payload: Some(v1::query_event::Payload::Completed(v1::QueryCompleted {
                result_count: 0,
            })),
        }),
        encoded_len(&v1::WorkerEvent {
            payload: Some(v1::worker_event::Payload::Progress(v1::Progress {
                operation_id: "job-1".to_owned(),
                phase: "indexing".to_owned(),
                completed_units: 1,
                total_units: 2,
            })),
        }),
        encoded_len(&v1::ShutdownRequest {
            session: Some(session()),
            grace_period_ms: 1_000,
        }),
    ];

    assert!(lengths.into_iter().all(|length| length > 0));
}
