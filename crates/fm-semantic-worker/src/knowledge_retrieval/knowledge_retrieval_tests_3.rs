//! Knowledge retrieval tests 3.

use crate::embedding::EmbeddingError;
use crate::semantic_storage::Occurrence;
use crate::semantic_storage::SemanticCatalog;
use fm_semantic_conversion::ChunkProvenance;
#[cfg(feature = "zvec")]
use std::sync::Arc;
#[cfg(feature = "zvec")]
use tempfile::tempdir;
use tokio_util::sync::CancellationToken;

use super::knowledge_retrieval_tests::*;
use super::*;

#[test]
fn duplicate_occurrences_of_one_chunk_collapse_to_a_stable_identity() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec![
            "a-0", "b-0", "a-0-copy",
        ]])),
    );

    let retrieval = service
        .retrieve(
            request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    result_limit: 1,
                    ..policy()
                },
            ),
            &CancellationToken::new(),
        )
        .expect("deduplicated retrieval");

    assert_eq!(record_ids(&retrieval), ["a-0"]);
    assert_eq!(
        retrieval.evidence[0].duplicate_source_ids,
        ["source-a-copy"]
    );
}

#[test]
fn distinct_pdf_images_on_one_page_remain_visible_across_duplicate_occurrences() {
    let path = catalog_path();
    let catalog = fixture(&path);
    let image_record = |id: &str, occurrence_id: &str, image_index: u32| {
        let mut record = record(id, occurrence_id, 1);
        record.record_kind = "pdf_image".into();
        record.content.clear();
        record.token_count = 0;
        record.provenance = serde_json::to_string(&ChunkProvenance::Exact(
            fm_semantic_conversion::Provenance::PdfImage {
                page_number: 1,
                image_index,
            },
        ))
        .expect("PDF image provenance");
        record
    };
    let pdf_occurrence = |id, source| Occurrence {
        media_type: "application/pdf".into(),
        ..occurrence(id, source, "root-a", "workspace-a", true)
    };
    publish(
        &catalog,
        "tenant-a",
        "document-pdf",
        vec![
            pdf_occurrence("pdf-a", "source-pdf-a"),
            pdf_occurrence("pdf-b", "source-pdf-b"),
        ],
        vec![
            image_record("img-1", "pdf-a", 1),
            image_record("img-2", "pdf-a", 2),
            image_record("img-1-copy", "pdf-b", 1),
            record("pdf-text", "pdf-a", 1),
        ],
    );
    let service = KnowledgeRetrievalService::new(
        catalog,
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec![
            "img-1",
            "img-2",
            "img-1-copy",
        ]])),
    );
    let retrieved = service
        .retrieve(
            request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    result_limit: 3,
                    adjacent_chunk_radius: 1,
                    ..policy()
                },
            ),
            &CancellationToken::new(),
        )
        .expect("page-image evidence");
    assert_eq!(record_ids(&retrieved), ["img-1", "img-2"]);
    assert_eq!(retrieved.evidence[0].duplicate_source_ids, ["source-pdf-b"]);
    let text_service = KnowledgeRetrievalService::new(
        SemanticCatalog::open(&path).expect("reopen catalog"),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["pdf-text"]])),
    );
    let text = text_service
        .retrieve(
            request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    adjacent_chunk_radius: 1,
                    ..policy()
                },
            ),
            &CancellationToken::new(),
        )
        .expect("text evidence");
    assert_eq!(record_ids(&text), ["pdf-text"]);
}

#[test]
fn authorization_continues_in_batches_until_a_visible_result_is_found() {
    let path = catalog_path();
    let mut candidates = (0..AUTHORIZATION_BATCH_SIZE)
        .map(|index| format!("unauthorized-{index}"))
        .collect::<Vec<_>>();
    candidates.push("a-0".into());
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning_owned(vec![candidates])),
    );

    let retrieval = service
        .retrieve(
            request(KnowledgeRoute::FullText, policy()),
            &CancellationToken::new(),
        )
        .expect("batched authorization");

    assert_eq!(record_ids(&retrieval), ["a-0"]);
}

#[test]
fn semantic_route_returns_vector_only_results_without_a_full_text_index() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        Some(FakeEmbedder::working()),
        Some(FakeVectorIndex::returning(vec![vec![
            ("b-0", 0.93),
            ("a-0", 0.91),
        ]])),
        Some(FakeFullTextIndex::returning(vec![vec!["a-1"]])),
    );

    let retrieval = service
        .retrieve(
            request(KnowledgeRoute::Semantic, policy()),
            &CancellationToken::new(),
        )
        .expect("semantic retrieval");

    assert_eq!(retrieval.route.applied, KnowledgeRoute::Semantic);
    assert_eq!(retrieval.route.fallback_reason, None);
    assert_eq!(record_ids(&retrieval), ["b-0", "a-0"]);
}

#[test]
fn hybrid_fusion_is_stable_across_route_execution_order() {
    let lists = [
        RankedCandidateList {
            scope_index: 0,
            query_index: 0,
            route: KnowledgeRoute::Semantic,
            record_ids: vec!["a-0".into(), "b-0".into()],
        },
        RankedCandidateList {
            scope_index: 0,
            query_index: 1,
            route: KnowledgeRoute::FullText,
            record_ids: vec!["b-0".into(), "c-0".into()],
        },
    ];
    let forward = fuse_ranked_candidates(&lists, DEFAULT_RANK_CONSTANT);
    let reversed =
        fuse_ranked_candidates(&[lists[1].clone(), lists[0].clone()], DEFAULT_RANK_CONSTANT);

    assert_eq!(
        forward
            .iter()
            .map(|candidate| (candidate.record_id.as_str(), candidate.score))
            .collect::<Vec<_>>(),
        reversed
            .iter()
            .map(|candidate| (candidate.record_id.as_str(), candidate.score))
            .collect::<Vec<_>>()
    );
    assert_eq!(forward[0].record_id, "b-0");
}

#[test]
fn adjacent_context_stays_inside_the_primary_section_when_requested() {
    let path = catalog_path();
    let bounded = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["e-1"]])),
    )
    .retrieve(
        request(
            KnowledgeRoute::FullText,
            KnowledgeRetrievalPolicy {
                adjacent_chunk_radius: 1,
                section_bounded_context: true,
                ..policy()
            },
        ),
        &CancellationToken::new(),
    )
    .expect("section bounded retrieval");
    assert_eq!(record_ids(&bounded), ["e-1", "e-0"]);

    let unbounded = KnowledgeRetrievalService::new(
        SemanticCatalog::open(&path).expect("reopen catalog"),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["e-1"]])),
    )
    .retrieve(
        request(
            KnowledgeRoute::FullText,
            KnowledgeRetrievalPolicy {
                adjacent_chunk_radius: 1,
                section_bounded_context: false,
                ..policy()
            },
        ),
        &CancellationToken::new(),
    )
    .expect("unbounded retrieval");
    assert_eq!(record_ids(&unbounded), ["e-1", "e-0", "e-2"]);
}

#[test]
fn scope_filters_isolate_tenants_roots_and_workspaces() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![
            vec!["d-0", "a-0"],
            vec!["a-0", "b-0"],
            vec!["a-0", "b-0"],
        ])),
    );

    let tenant_scoped = service
        .retrieve(
            request(KnowledgeRoute::FullText, policy()),
            &CancellationToken::new(),
        )
        .expect("tenant scoped retrieval");
    assert_eq!(record_ids(&tenant_scoped), ["a-0"]);

    let mut root_scoped = request(KnowledgeRoute::FullText, policy());
    root_scoped.scopes[0].filters.root_id = Some("root-b".into());
    let root_scoped = service
        .retrieve(root_scoped, &CancellationToken::new())
        .expect("root scoped retrieval");
    assert_eq!(record_ids(&root_scoped), ["b-0"]);

    let mut workspace_scoped = request(KnowledgeRoute::FullText, policy());
    workspace_scoped.scopes[0].filters.workspace_id = Some("workspace-b".into());
    let workspace_scoped = service
        .retrieve(workspace_scoped, &CancellationToken::new())
        .expect("workspace scoped retrieval");
    assert_eq!(record_ids(&workspace_scoped), ["b-0"]);
}

#[test]
fn stale_and_unavailable_sources_are_reported_rather_than_hidden() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![
            vec!["a-0", "c-0"],
            vec!["c-0"],
        ])),
    );

    let mut stale = request(KnowledgeRoute::FullText, policy());
    stale
        .current_hashes
        .insert("source-a".into(), "hash-changed".into());
    let stale = service
        .retrieve(stale, &CancellationToken::new())
        .expect("stale retrieval");
    assert_eq!(record_ids(&stale), ["a-0"]);
    assert!(stale.evidence[0].stale);
    assert!(!stale.evidence[0].unavailable);

    let mut unavailable = request(KnowledgeRoute::FullText, policy());
    unavailable.scopes[0].filters.include_unavailable = true;
    let unavailable = service
        .retrieve(unavailable, &CancellationToken::new())
        .expect("unavailable retrieval");
    assert_eq!(record_ids(&unavailable), ["c-0"]);
    assert!(unavailable.evidence[0].unavailable);
}

#[test]
fn trace_explains_routing_and_ranks_without_exposing_content() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        Some(FakeEmbedder::working()),
        Some(FakeVectorIndex::returning(vec![vec![("a-0", 0.99)]])),
        Some(FakeFullTextIndex::returning(vec![vec!["b-0", "a-0"]])),
    );

    let retrieval = service
        .retrieve(
            request(
                KnowledgeRoute::Hybrid,
                KnowledgeRetrievalPolicy {
                    include_trace: true,
                    ..policy()
                },
            ),
            &CancellationToken::new(),
        )
        .expect("traced retrieval");

    let trace = retrieval.trace.as_ref().expect("trace");
    assert_eq!(trace.route.applied, KnowledgeRoute::Hybrid);
    assert_eq!(trace.rank_constant, DEFAULT_RANK_CONSTANT);
    assert_eq!(trace.queries[0].text, "structured knowledge");
    assert_eq!(trace.queries[0].reason, KnowledgeRetrievalReason::Subject);
    assert_eq!(trace.entries[0].record_id, "a-0");
    assert_eq!(trace.entries[0].final_rank, 1);
    assert_eq!(
        trace.entries[0]
            .contributions
            .iter()
            .map(|contribution| (contribution.route, contribution.rank))
            .collect::<Vec<_>>(),
        [(KnowledgeRoute::Semantic, 1), (KnowledgeRoute::FullText, 2)]
    );
    assert!(matches!(
        trace.entries[0].provenance,
        fm_semantic_conversion::ChunkProvenance::Exact(_)
    ));

    let serialized = serde_json::to_string(trace).expect("serialize trace");
    assert!(!serialized.contains("complete text"));
    assert!(!serialized.contains("excerpt "));
    assert!(!serialized.contains("Section"));
}

#[test]
fn cancellation_is_typed_before_and_after_candidate_retrieval() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["a-0"], vec!["a-0"]])),
    );

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(
        service.retrieve(request(KnowledgeRoute::FullText, policy()), &cancelled),
        Err(KnowledgeRetrievalError::Cancelled)
    ));

    let embedding_cancelled = KnowledgeRetrievalService::new(
        fixture(&path),
        Some(FakeEmbedder::failing(EmbeddingError::Cancelled)),
        Some(FakeVectorIndex::returning(vec![vec![("a-0", 0.9)]])),
        Some(FakeFullTextIndex::returning(vec![vec!["a-0"]])),
    );
    assert!(matches!(
        embedding_cancelled.retrieve(
            request(KnowledgeRoute::Hybrid, policy()),
            &CancellationToken::new()
        ),
        Err(KnowledgeRetrievalError::Cancelled)
    ));

    let materialization_cancelled = CancellationToken::new();
    materialization_cancelled.cancel();
    let lists = [RankedCandidateList {
        scope_index: 0,
        query_index: 0,
        route: KnowledgeRoute::FullText,
        record_ids: vec!["a-0".into()],
    }];
    let mut fused = fuse_ranked_candidates(&lists, DEFAULT_RANK_CONSTANT);
    assert!(matches!(
        service.materialize(
            &service.catalog.begin_read().expect("read lease"),
            &mut fused,
            &lists,
            &request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    adjacent_chunk_radius: 1,
                    ..policy()
                },
            ),
            &materialization_cancelled,
        ),
        Err(KnowledgeRetrievalError::Cancelled)
    ));
}

#[test]
fn retrieval_is_identical_after_a_worker_restart() {
    let path = catalog_path();
    let first = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["a-1", "b-0"]])),
    )
    .retrieve(
        request(
            KnowledgeRoute::FullText,
            KnowledgeRetrievalPolicy {
                adjacent_chunk_radius: 1,
                ..policy()
            },
        ),
        &CancellationToken::new(),
    )
    .expect("first retrieval");

    let restarted = KnowledgeRetrievalService::new(
        SemanticCatalog::open(&path).expect("reopen catalog"),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["b-0", "a-1"]])),
    )
    .retrieve(
        request(
            KnowledgeRoute::FullText,
            KnowledgeRetrievalPolicy {
                adjacent_chunk_radius: 1,
                ..policy()
            },
        ),
        &CancellationToken::new(),
    )
    .expect("restarted retrieval");

    assert_eq!(record_ids(&first), ["a-1", "a-0", "a-2", "b-0", "b-1"]);
    assert_eq!(record_ids(&restarted), ["b-0", "b-1", "a-1", "a-0", "a-2"]);
    assert_eq!(first.token_count, restarted.token_count);
}

#[cfg(feature = "zvec")]
#[test]
fn hybrid_retrieval_fuses_the_real_native_full_text_and_vector_indexes() {
    use crate::semantic_storage::VectorIndexKind;
    use crate::zvec_storage::{ZvecRecord, ZvecStorage};

    let path = catalog_path();
    let catalog = fixture(&path);
    let index_directory = tempdir().expect("temporary directory");
    let index = Arc::new(
        ZvecStorage::create(
            &index_directory.path().join("zvec"),
            3,
            VectorIndexKind::Flat,
        )
        .expect("create collection"),
    );
    let derived = |record_id: &str, content: &str, embedding: Vec<f32>| ZvecRecord {
        record_id: record_id.into(),
        tenant_id: "tenant-a".into(),
        library_id: "library-a".into(),
        root_id: "root-a".into(),
        workspace_id: Some("workspace-a".into()),
        media_type: "text/plain".into(),
        modified_at_ms: 1_000,
        concept_id: None,
        generation: 1,
        content: content.into(),
        embedding,
    };
    index
        .insert(&[
            derived("a-0", "alpha overview", vec![0.0, 0.7, 0.7]),
            derived("a-1", "beta specialist identifier", vec![0.0, 0.6, 0.8]),
            derived("b-0", "gamma unrelated", vec![1.0, 0.0, 0.0]),
            derived("b-1", "delta phosphorescence", vec![0.0, 0.0, 1.0]),
        ])
        .expect("insert derived records");
    index.flush().expect("flush");

    let service = KnowledgeRetrievalService::new(
        catalog,
        Some(FakeEmbedder::working()),
        Some(index.clone()),
        Some(index),
    );
    let mut request = request(
        KnowledgeRoute::Hybrid,
        KnowledgeRetrievalPolicy {
            include_trace: true,
            ..policy()
        },
    );
    request.queries[0].text = "phosphorescence".into();

    let retrieval = service
        .retrieve(request, &CancellationToken::new())
        .expect("native hybrid retrieval");

    assert_eq!(retrieval.route.applied, KnowledgeRoute::Hybrid);
    assert_eq!(record_ids(&retrieval), ["b-1", "a-1", "a-0", "b-0"]);
    let trace = retrieval.trace.as_ref().expect("trace");
    assert_eq!(trace.queries[0].full_text_candidates, 1);
    assert_eq!(trace.queries[0].semantic_candidates, 4);
    assert_eq!(
        trace.entries[0]
            .contributions
            .iter()
            .map(|contribution| (contribution.route, contribution.rank))
            .collect::<Vec<_>>(),
        [(KnowledgeRoute::Semantic, 3), (KnowledgeRoute::FullText, 1)]
    );
}

#[test]
fn invalid_policies_and_queries_are_rejected() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["a-0"]])),
    );

    let mut blank = request(KnowledgeRoute::FullText, policy());
    blank.queries[0].text = "   ".into();
    assert!(matches!(
        service.retrieve(blank, &CancellationToken::new()),
        Err(KnowledgeRetrievalError::EmptyQuery)
    ));

    let mut empty = request(KnowledgeRoute::FullText, policy());
    empty.queries.clear();
    assert!(matches!(
        service.retrieve(empty, &CancellationToken::new()),
        Err(KnowledgeRetrievalError::EmptyQuery)
    ));

    let mut too_many = request(KnowledgeRoute::FullText, policy());
    too_many.queries = (0..MAX_SOURCE_QUERIES + 1)
        .map(|index| KnowledgeQuery {
            text: format!("query {index}"),
            reason: KnowledgeRetrievalReason::Related,
        })
        .collect();
    assert!(matches!(
        service.retrieve(too_many, &CancellationToken::new()),
        Err(KnowledgeRetrievalError::TooManyQueries { .. })
    ));

    assert!(matches!(
        service.retrieve(
            request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    result_limit: 0,
                    ..policy()
                }
            ),
            &CancellationToken::new()
        ),
        Err(KnowledgeRetrievalError::InvalidPolicy)
    ));
}
