//! Knowledge retrieval tests 1.

use crate::facet_filter::{FacetFilter, FacetFilterOp, FacetFilterValue};
use crate::semantic_storage::SemanticCatalog;
use fm_semantic_conversion::FacetValue;
use fm_semantic_protocol::v1::QueryIntent;
use tokio_util::sync::CancellationToken;

use super::knowledge_retrieval_tests::*;
use super::*;

#[test]
fn dense_queries_use_the_selected_text_prompt_role() {
    let path = catalog_path();
    let search = FakeEmbedder::working();
    let question = FakeEmbedder::working();
    let code = FakeEmbedder::working();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        Some(search.clone()),
        Some(FakeVectorIndex::returning(vec![])),
        None,
    )
    .with_intent_embedders(question.clone(), code.clone());
    let reader = service.catalog.begin_read().unwrap();
    let mut request = request(KnowledgeRoute::Semantic, policy());
    for intent in [
        QueryIntent::Search,
        QueryIntent::QuestionAnswering,
        QueryIntent::CodeRetrieval,
    ] {
        request.intent = intent;
        service
            .query_semantic(&reader, &request, &CancellationToken::new())
            .unwrap();
    }
    assert_eq!(*search.calls.lock().unwrap(), 1);
    assert_eq!(*question.calls.lock().unwrap(), 1);
    assert_eq!(*code.calls.lock().unwrap(), 1);
}

#[test]
fn hybrid_fuses_ranks_deterministically_without_mixing_score_domains() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        Some(FakeEmbedder::working()),
        Some(FakeVectorIndex::returning(vec![vec![
            ("a-0", 0.99),
            ("b-0", 0.51),
        ]])),
        Some(FakeFullTextIndex::returning(vec![vec!["b-0", "a-1"]])),
    );

    let retrieval = service
        .retrieve(
            request(KnowledgeRoute::Hybrid, policy()),
            &CancellationToken::new(),
        )
        .expect("hybrid retrieval");

    assert_eq!(retrieval.route.applied, KnowledgeRoute::Hybrid);
    assert_eq!(retrieval.route.fallback_reason, None);
    assert_eq!(record_ids(&retrieval), ["b-0", "a-0", "a-1"]);
    assert_eq!(retrieval.evidence[0].final_rank, 1);
    assert_eq!(retrieval.evidence[2].final_rank, 3);
}

#[test]
fn toc_candidates_keep_navigation_access_without_outranking_body_evidence() {
    let path = catalog_path();
    let catalog = SemanticCatalog::open(&path).expect("catalog");
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("library");
    let mut toc_occurrence = occurrence("toc-occ", "toc-source", "root-a", "workspace-a", true);
    toc_occurrence.media_type = "application/pdf".into();
    let mut body_occurrence = occurrence("body-occ", "body-source", "root-a", "workspace-a", true);
    body_occurrence.media_type = "application/pdf".into();
    let mut toc = record("toc-0", "toc-occ", 0);
    toc.record_kind = "navigation".into();
    toc.excerpt = "........................ Aggression".into();
    toc.content = toc.excerpt.clone();
    publish(&catalog, "tenant-a", "toc", vec![toc_occurrence], vec![toc]);
    publish(
        &catalog,
        "tenant-a",
        "body",
        vec![body_occurrence],
        vec![record("body-0", "body-occ", 0)],
    );
    let service = KnowledgeRetrievalService::new(
        catalog,
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["toc-0", "body-0"]])),
    );
    let mut request = request(KnowledgeRoute::FullText, policy());
    request.policy.include_trace = true;
    let result = service
        .retrieve(request, &CancellationToken::new())
        .expect("retrieve");
    assert_eq!(
        result
            .evidence
            .iter()
            .map(|item| (item.record_id.as_str(), item.content.as_str()))
            .collect::<Vec<_>>(),
        [
            ("body-0", "complete text for body-0"),
            ("toc-0", "Aggression")
        ]
    );
}

#[test]
fn fusion_ignores_candidate_input_order_and_raw_scores() {
    let ranked = fuse_ranked_candidates(
        &[
            RankedCandidateList {
                scope_index: 0,
                query_index: 0,
                route: KnowledgeRoute::Semantic,
                record_ids: vec!["a-0".into(), "b-0".into(), "a-0".into()],
            },
            RankedCandidateList {
                scope_index: 0,
                query_index: 0,
                route: KnowledgeRoute::FullText,
                record_ids: vec!["b-0".into(), "c-0".into()],
            },
        ],
        DEFAULT_RANK_CONSTANT,
    );

    assert_eq!(
        ranked
            .iter()
            .map(|candidate| candidate.record_id.as_str())
            .collect::<Vec<_>>(),
        ["b-0", "a-0", "c-0"]
    );
    assert_eq!(ranked[0].contributions.len(), 2);
    assert_eq!(ranked[0].contributions[0].rank, 2);
    assert_eq!(ranked[0].contributions[1].rank, 1);
}

/// The exact authorized source set must be applied before the result,
/// per-file, and token budgets: an out-of-scope candidate that outranks an
/// authorized one must not consume the scope's only result slot.
#[test]
fn out_of_scope_candidates_never_crowd_out_authorized_ones() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![
            vec!["b-0", "b-1", "a-0"],
            vec!["b-0", "b-1", "a-0"],
        ])),
    );
    let narrow = KnowledgeRetrievalPolicy {
        result_limit: 1,
        ..policy()
    };

    let unrestricted = service
        .retrieve(
            request(KnowledgeRoute::FullText, narrow),
            &CancellationToken::new(),
        )
        .expect("unrestricted retrieval");
    assert_eq!(record_ids(&unrestricted), ["b-0"]);

    let restricted = scoped_request(
        KnowledgeRoute::FullText,
        narrow,
        vec![scope(filters(), &["source-a"])],
    );
    let restricted = service
        .retrieve(restricted, &CancellationToken::new())
        .expect("restricted retrieval");

    assert_eq!(record_ids(&restricted), ["a-0"]);
    assert_eq!(restricted.evidence[0].source_id, "source-a");
}

#[test]
fn corrupted_legacy_pdf_candidate_does_not_consume_the_result_budget() {
    let path = catalog_path();
    let catalog = fixture(&path);
    let mut pdf = occurrence(
        "pdf-occurrence",
        "pdf-source",
        "root-a",
        "workspace-a",
        true,
    );
    pdf.media_type = "application/pdf".into();
    let mut bad = record("bad-pdf", "pdf-occurrence", 0);
    bad.content = "T A R G E T W e n e e d t o i n c r e a s e s a l e s ".repeat(8);
    publish(&catalog, "tenant-a", "pdf-document", vec![pdf], vec![bad]);
    let service = KnowledgeRetrievalService::new(
        catalog,
        Some(FakeEmbedder::working()),
        Some(FakeVectorIndex::returning(vec![vec![
            ("bad-pdf", 0.9),
            ("a-0", 0.7),
        ]])),
        None,
    );
    let retrieval = service
        .retrieve(
            request(
                KnowledgeRoute::Semantic,
                KnowledgeRetrievalPolicy {
                    result_limit: 1,
                    ..policy()
                },
            ),
            &CancellationToken::new(),
        )
        .expect("search retained index");

    assert_eq!(record_ids(&retrieval), ["a-0"]);
    assert_eq!(retrieval.evidence[0].final_rank, 1);
}

#[test]
fn corrupted_legacy_pdf_adjacent_context_is_not_shown() {
    let path = catalog_path();
    let catalog = fixture(&path);
    let mut pdf = occurrence(
        "pdf-occurrence",
        "pdf-source",
        "root-a",
        "workspace-a",
        true,
    );
    pdf.media_type = "application/pdf".into();
    let good = record("good-pdf", "pdf-occurrence", 0);
    let mut bad = record("bad-pdf", "pdf-occurrence", 1);
    bad.content = "T A R G E T W e n e e d t o i n c r e a s e s a l e s ".repeat(8);
    publish(
        &catalog,
        "tenant-a",
        "pdf-document",
        vec![pdf],
        vec![good, bad],
    );
    let service = KnowledgeRetrievalService::new(
        catalog,
        Some(FakeEmbedder::working()),
        Some(FakeVectorIndex::returning(vec![vec![("good-pdf", 0.9)]])),
        None,
    );
    let retrieval = service
        .retrieve(
            request(
                KnowledgeRoute::Semantic,
                KnowledgeRetrievalPolicy {
                    adjacent_chunk_radius: 1,
                    section_bounded_context: false,
                    ..policy()
                },
            ),
            &CancellationToken::new(),
        )
        .expect("search retained index");

    assert_eq!(record_ids(&retrieval), ["good-pdf"]);
}

/// A scope described by an exact source set must still return a full
/// candidate budget of candidates it may actually show. Checking the
/// restriction only after the index's top-k lets unauthorized records
/// consume the budget and silently starves the scope.
#[test]
fn a_restricted_full_text_scope_fills_its_candidate_budget_with_authorized_hits() {
    let path = catalog_path();
    let index =
        RootCorpusFullTextIndex::new(&[("root-a", &["b-0", "b-1", "e-0", "e-1", "a-0", "a-1"])]);
    let service = KnowledgeRetrievalService::new(fixture(&path), None, None, Some(index.clone()));
    let narrow = KnowledgeRetrievalPolicy {
        candidate_limit: 2,
        ..policy()
    };

    let retrieval = service
        .retrieve(
            scoped_request(
                KnowledgeRoute::FullText,
                narrow,
                vec![scope(root_filters("root-a"), &["source-a"])],
            ),
            &CancellationToken::new(),
        )
        .expect("restricted retrieval");

    assert_eq!(record_ids(&retrieval), ["a-0", "a-1"]);
    // The budget is filled by deterministic doubling, never by asking the
    // index for an unbounded page.
    assert_eq!(index.limits(), vec![2, 4, 8]);
}

#[test]
fn a_restricted_semantic_scope_fills_its_candidate_budget_with_authorized_hits() {
    let path = catalog_path();
    let index =
        RootCorpusVectorIndex::new(&[("root-a", &["b-0", "b-1", "e-0", "e-1", "a-0", "a-1"])]);
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        Some(FakeEmbedder::working()),
        Some(index.clone()),
        None,
    );
    let narrow = KnowledgeRetrievalPolicy {
        candidate_limit: 2,
        ..policy()
    };

    let retrieval = service
        .retrieve(
            scoped_request(
                KnowledgeRoute::Semantic,
                narrow,
                vec![scope(root_filters("root-a"), &["source-a"])],
            ),
            &CancellationToken::new(),
        )
        .expect("restricted retrieval");

    assert_eq!(record_ids(&retrieval), ["a-0", "a-1"]);
    assert_eq!(index.limits(), vec![2, 4, 8]);
}

/// Overfetching is bounded: an authorized budget that cannot be filled
/// returns what the scope really has instead of paging without end.
#[test]
fn filling_a_restricted_budget_stops_at_the_bounded_overfetch_ceiling() {
    let path = catalog_path();
    let index =
        RootCorpusFullTextIndex::new(&[("root-a", &["b-0", "b-1", "e-0", "e-1", "e-2", "a-0"])]);
    let service = KnowledgeRetrievalService::new(fixture(&path), None, None, Some(index.clone()));
    let narrow = KnowledgeRetrievalPolicy {
        candidate_limit: 4,
        ..policy()
    };

    let retrieval = service
        .retrieve(
            scoped_request(
                KnowledgeRoute::FullText,
                narrow,
                vec![scope(root_filters("root-a"), &["source-a"])],
            ),
            &CancellationToken::new(),
        )
        .expect("restricted retrieval");

    assert_eq!(record_ids(&retrieval), ["a-0"]);
    assert!(index.limits().len() <= 4, "{:?}", index.limits());
}

/// An unrestricted scope is already exact, so nothing is overfetched.
#[test]
fn an_unrestricted_scope_asks_the_index_for_its_candidate_limit_once() {
    let path = catalog_path();
    let index = RootCorpusFullTextIndex::new(&[("root-a", &["a-0", "a-1", "a-2"])]);
    let service = KnowledgeRetrievalService::new(fixture(&path), None, None, Some(index.clone()));

    service
        .retrieve(
            scoped_request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    candidate_limit: 3,
                    ..policy()
                },
                vec![scope(root_filters("root-a"), &[])],
            ),
            &CancellationToken::new(),
        )
        .expect("unrestricted retrieval");

    assert_eq!(index.limits(), vec![3]);
}

/// The result limit belongs to the search, not to each partition of the
/// scope: two roots must not return two full result sets.
#[test]
fn a_multi_root_scope_spends_one_global_result_limit() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        multi_root_fixture(&path),
        None,
        None,
        Some(RootCorpusFullTextIndex::new(&[
            ("root-a", &["d1-0", "d1-1"]),
            ("root-b", &["d2-0", "d2-1"]),
        ])),
    );

    let retrieval = service
        .retrieve(
            scoped_request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    result_limit: 2,
                    ..policy()
                },
                multi_root_scopes(),
            ),
            &CancellationToken::new(),
        )
        .expect("multi-root retrieval");

    assert_eq!(record_ids(&retrieval), ["d1-0", "d2-0"]);
    assert_eq!(retrieval.evidence[0].final_rank, 1);
    assert_eq!(retrieval.evidence[1].final_rank, 2);
}

/// So does the complete-chunk token budget.
#[test]
fn a_multi_root_scope_spends_one_global_token_budget() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        multi_root_fixture(&path),
        None,
        None,
        Some(RootCorpusFullTextIndex::new(&[
            ("root-a", &["d1-0", "d1-1"]),
            ("root-b", &["d2-0", "d2-1"]),
        ])),
    );

    let retrieval = service
        .retrieve(
            scoped_request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    context_token_budget: 25,
                    ..policy()
                },
                multi_root_scopes(),
            ),
            &CancellationToken::new(),
        )
        .expect("multi-root retrieval");

    assert_eq!(record_ids(&retrieval), ["d1-0", "d2-0"]);
    assert_eq!(retrieval.token_count, 20);
}

/// One file indexed under two roots must not be allowed twice as many
/// results as a file indexed under one.
#[test]
fn a_multi_root_scope_spends_one_global_per_file_limit() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        multi_root_fixture(&path),
        None,
        None,
        Some(RootCorpusFullTextIndex::new(&[
            ("root-a", &["m-a-0", "m-a-1"]),
            ("root-b", &["m-b-2", "m-b-3"]),
        ])),
    );

    let retrieval = service
        .retrieve(
            scoped_request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    maximum_results_per_file: 2,
                    ..policy()
                },
                multi_root_scopes(),
            ),
            &CancellationToken::new(),
        )
        .expect("multi-root retrieval");

    assert_eq!(record_ids(&retrieval), ["m-a-0", "m-b-2"]);
}

#[test]
fn combined_facet_filters_are_validated_with_the_catalog_query_base_parameters() {
    fn selection(include: usize, exclude: usize) -> FacetFilter {
        FacetFilter {
            key: "source".into(),
            op: FacetFilterOp::In,
            value: FacetFilterValue::IncludeExclude {
                include: vec![FacetFilterValue::Text("1".into()); include],
                exclude: vec![FacetFilterValue::Text("1".into()); exclude],
            },
        }
    }

    // Each numeric-looking scalar consumes five bind values. The final mixed
    // selection brings the facet binds to 32,765: the old start-at-1 check
    // accepts them, but every real catalog statement has base parameters.
    let mut filters = (0..12).map(|_| selection(256, 256)).collect::<Vec<_>>();
    filters.extend((0..4).map(|_| selection(100, 0)));
    filters.push(selection(4, 0));
    filters.push(FacetFilter {
        key: "source".into(),
        op: FacetFilterOp::In,
        value: FacetFilterValue::IncludeExclude {
            include: vec![
                FacetFilterValue::Text("1".into()),
                FacetFilterValue::Text("news".into()),
            ],
            exclude: Vec::new(),
        },
    });
    assert_eq!(
        crate::facet_filter::facet_sql("r", &filters, 1)
            .expect("the legacy validation boundary")
            .params
            .len(),
        crate::facet_filter::MAX_SQLITE_BIND_PARAMETERS - 1
    );
    assert!(crate::facet_filter::validate_facet_filters(&filters).is_err());
    assert!(
        crate::facet_filter::facet_sql(
            "r",
            &filters,
            crate::facet_filter::CATALOG_VISIBILITY_FACET_PARAMETER_START,
        )
        .is_err()
    );

    let service = KnowledgeRetrievalService::new(
        fixture(&catalog_path()),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["a-0"]])),
    );
    let mut request = request(KnowledgeRoute::FullText, policy());
    let split = filters.len() / 2;
    request.facet_filters = filters[..split].to_vec();
    request.scopes[0].filters.facet_filters = filters[split..].to_vec();

    let error = service
        .retrieve(request, &CancellationToken::new())
        .expect_err("the actual reader budget must reject the combined filters");
    assert!(matches!(error, KnowledgeRetrievalError::InvalidFacetFilter));
}

#[test]
fn facet_filters_run_before_candidate_ranking_and_result_budgets() {
    let path = catalog_path();
    let catalog = fixture(&path);
    let faceted =
        |record_id: &str, position: u32, date: &str, unix_ms: i64, source: &str, views: f64| {
            let mut record = record(record_id, "faceted-occurrence", position);
            record.record_line = Some(u64::from(position + 1));
            record.facets = vec![
                (
                    "published_at".into(),
                    FacetValue::Date {
                        unix_ms,
                        raw: date.into(),
                    },
                ),
                ("source".into(), FacetValue::Category(source.into())),
                ("views".into(), FacetValue::Number(views)),
            ];
            record
        };
    publish(
        &catalog,
        "tenant-a",
        "faceted-document",
        vec![occurrence(
            "faceted-occurrence",
            "faceted-source",
            "root-a",
            "workspace-a",
            true,
        )],
        vec![
            faceted(
                "faceted-old",
                0,
                "2023-01-01",
                1_672_531_200_000,
                "news",
                500.0,
            ),
            faceted(
                "faceted-blocked",
                1,
                "2024-01-01",
                1_704_067_200_000,
                "blocked",
                500.0,
            ),
            faceted(
                "faceted-low",
                2,
                "2024-01-01",
                1_704_067_200_000,
                "news",
                5.0,
            ),
            faceted(
                "faceted-match",
                3,
                "2024-01-01",
                1_704_067_200_000,
                "news",
                500.0,
            ),
        ],
    );
    let service = KnowledgeRetrievalService::new(
        catalog,
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec![
            "faceted-old",
            "faceted-blocked",
            "faceted-low",
            "faceted-match",
        ]])),
    );
    let mut request = request(
        KnowledgeRoute::FullText,
        KnowledgeRetrievalPolicy {
            candidate_limit: 1,
            ..policy()
        },
    );
    request.facet_filters = vec![
        FacetFilter {
            key: "published_at".into(),
            op: FacetFilterOp::Range,
            value: FacetFilterValue::Range {
                min: Some(Box::new(FacetFilterValue::Text("2024-01-01".into()))),
                max: Some(Box::new(FacetFilterValue::Text("2024-12-31".into()))),
            },
        },
        FacetFilter {
            key: "source".into(),
            op: FacetFilterOp::In,
            value: FacetFilterValue::IncludeExclude {
                include: vec![
                    FacetFilterValue::Text("news".into()),
                    FacetFilterValue::Text("blocked".into()),
                ],
                exclude: vec![FacetFilterValue::Text("blocked".into())],
            },
        },
        FacetFilter {
            key: "views".into(),
            op: FacetFilterOp::Gte,
            value: FacetFilterValue::Number(100.0),
        },
    ];

    let retrieval = service
        .retrieve(request, &CancellationToken::new())
        .expect("faceted retrieval");

    assert_eq!(record_ids(&retrieval), ["faceted-match"]);
}

#[test]
fn empty_membership_facet_returns_no_knowledge_matches() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["a-0", "b-0"]])),
    );
    let mut request = request(KnowledgeRoute::FullText, policy());
    request.facet_filters = vec![FacetFilter {
        key: "source".into(),
        op: FacetFilterOp::In,
        value: FacetFilterValue::List(Vec::new()),
    }];

    let retrieval = service
        .retrieve(request, &CancellationToken::new())
        .expect("empty membership is a valid filter");

    assert!(record_ids(&retrieval).is_empty());
}
