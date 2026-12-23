//! Knowledge retrieval tests 2.

use crate::embedding::EmbeddingError;
use tokio_util::sync::CancellationToken;

use super::knowledge_retrieval_tests::*;
use super::*;

/// The same logical chunk reached through two roots is one result carrying
/// both authorized occurrences, never two competing rows.
#[test]
fn a_chunk_reachable_through_two_roots_collapses_to_one_ranked_result() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        multi_root_fixture(&path),
        None,
        None,
        Some(RootCorpusFullTextIndex::new(&[
            ("root-a", &["x-0"]),
            ("root-b", &["x-0b"]),
        ])),
    );

    let retrieval = service
        .retrieve(
            scoped_request(KnowledgeRoute::FullText, policy(), multi_root_scopes()),
            &CancellationToken::new(),
        )
        .expect("multi-root retrieval");

    assert_eq!(record_ids(&retrieval), ["x-0"]);
    assert_eq!(retrieval.evidence[0].source_id, "source-x-a");
    assert_eq!(
        retrieval.evidence[0].duplicate_source_ids,
        vec!["source-x-b".to_owned()]
    );
    assert_eq!(retrieval.token_count, 10);
}

/// Adjacent context is expanded once, after the global ranking, using the
/// scope that authorized the primary it belongs to.
#[test]
fn adjacent_context_across_roots_stays_bound_to_its_own_scope() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        multi_root_fixture(&path),
        None,
        None,
        Some(RootCorpusFullTextIndex::new(&[
            ("root-a", &["m-a-0"]),
            ("root-b", &["m-b-3"]),
        ])),
    );

    let retrieval = service
        .retrieve(
            scoped_request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    adjacent_chunk_radius: 1,
                    section_bounded_context: false,
                    ..policy()
                },
                multi_root_scopes(),
            ),
            &CancellationToken::new(),
        )
        .expect("multi-root retrieval");

    assert_eq!(record_ids(&retrieval), ["m-a-0", "m-a-1", "m-b-3", "m-b-2"]);
    assert!(!retrieval.evidence[0].adjacent);
    assert!(retrieval.evidence[1].adjacent);
    assert_eq!(retrieval.evidence[1].final_rank, 1);
    assert!(retrieval.evidence[3].adjacent);
    assert_eq!(retrieval.evidence[3].final_rank, 2);
}

/// A retrieval must name at least one scope and no more than the bounded
/// maximum, so an unscoped tenant-wide search cannot be requested.
#[test]
fn an_absent_or_oversized_scope_set_is_rejected_before_retrieval() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["a-0"]])),
    );

    assert!(matches!(
        service.retrieve(
            scoped_request(KnowledgeRoute::FullText, policy(), Vec::new()),
            &CancellationToken::new(),
        ),
        Err(KnowledgeRetrievalError::InvalidScopes { .. })
    ));
    assert!(matches!(
        service.retrieve(
            scoped_request(
                KnowledgeRoute::FullText,
                policy(),
                (0..=MAX_RETRIEVAL_SCOPES)
                    .map(|index| scope(root_filters(&format!("root-{index}")), &[]))
                    .collect(),
            ),
            &CancellationToken::new(),
        ),
        Err(KnowledgeRetrievalError::InvalidScopes { .. })
    ));
}

/// Fusion combines ranks, never partition-local scores: a candidate that
/// two scopes return is credited once per source query and route.
#[test]
fn fusion_credits_a_candidate_once_per_query_and_route_across_scopes() {
    let shared = fuse_ranked_candidates(
        &[
            RankedCandidateList {
                scope_index: 0,
                query_index: 0,
                route: KnowledgeRoute::FullText,
                record_ids: vec!["a-0".into(), "b-0".into()],
            },
            RankedCandidateList {
                scope_index: 1,
                query_index: 0,
                route: KnowledgeRoute::FullText,
                record_ids: vec!["a-0".into()],
            },
        ],
        DEFAULT_RANK_CONSTANT,
    );

    let single = fuse_ranked_candidates(
        &[RankedCandidateList {
            scope_index: 0,
            query_index: 0,
            route: KnowledgeRoute::FullText,
            record_ids: vec!["a-0".into(), "b-0".into()],
        }],
        DEFAULT_RANK_CONSTANT,
    );

    assert_eq!(shared[0].record_id, "a-0");
    assert_eq!(shared[0].contributions.len(), 1);
    assert_eq!(shared[0].score, single[0].score);
    assert_eq!(shared[1].score, single[1].score);
}

#[test]
fn an_unbounded_authorized_source_set_is_rejected_before_retrieval() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["a-0"]])),
    );
    let mut unbounded = request(KnowledgeRoute::FullText, policy());
    unbounded.scopes[0].source_restriction = KnowledgeSourceRestriction {
        allowed_source_ids: (0..=MAX_ALLOWED_SOURCES)
            .map(|index| format!("source-{index}"))
            .collect(),
    };

    let error = service
        .retrieve(unbounded, &CancellationToken::new())
        .expect_err("an unbounded restriction must be rejected");

    assert!(matches!(
        error,
        KnowledgeRetrievalError::UnboundedSourceRestriction { .. }
    ));
}

#[test]
fn full_text_route_needs_no_query_embedding() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["a-1", "b-0"]])),
    );

    assert_eq!(
        service.capabilities(),
        KnowledgeCapabilities {
            full_text: true,
            query_embeddings: false,
        }
    );
    let retrieval = service
        .retrieve(
            request(KnowledgeRoute::FullText, policy()),
            &CancellationToken::new(),
        )
        .expect("full-text retrieval");

    assert_eq!(retrieval.route.applied, KnowledgeRoute::FullText);
    assert_eq!(record_ids(&retrieval), ["a-1", "b-0"]);
}

#[test]
fn hybrid_falls_back_to_full_text_when_query_embeddings_are_unavailable() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["a-1"]])),
    );

    let retrieval = service
        .retrieve(
            request(KnowledgeRoute::Hybrid, policy()),
            &CancellationToken::new(),
        )
        .expect("fallback retrieval");

    assert_eq!(retrieval.route.requested, KnowledgeRoute::Hybrid);
    assert_eq!(retrieval.route.applied, KnowledgeRoute::FullText);
    assert_eq!(
        retrieval.route.fallback_reason,
        Some(RouteFallbackReason::QueryEmbeddingsUnavailable)
    );
    assert_eq!(record_ids(&retrieval), ["a-1"]);
}

#[test]
fn hybrid_falls_back_to_full_text_when_query_embedding_fails() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        Some(FakeEmbedder::failing(EmbeddingError::ModelIdentityMismatch)),
        Some(FakeVectorIndex::returning(vec![vec![("a-0", 0.99)]])),
        Some(FakeFullTextIndex::returning(vec![vec!["b-0"]])),
    );

    let retrieval = service
        .retrieve(
            request(KnowledgeRoute::Hybrid, policy()),
            &CancellationToken::new(),
        )
        .expect("fallback retrieval");

    assert_eq!(retrieval.route.applied, KnowledgeRoute::FullText);
    assert_eq!(
        retrieval.route.fallback_reason,
        Some(RouteFallbackReason::QueryEmbeddingFailed)
    );
    assert_eq!(record_ids(&retrieval), ["b-0"]);
}

#[test]
fn hybrid_falls_back_to_semantic_when_the_full_text_index_is_absent() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        Some(FakeEmbedder::working()),
        Some(FakeVectorIndex::returning(vec![vec![("a-0", 0.99)]])),
        None,
    );

    let retrieval = service
        .retrieve(
            request(KnowledgeRoute::Hybrid, policy()),
            &CancellationToken::new(),
        )
        .expect("fallback retrieval");

    assert_eq!(retrieval.route.applied, KnowledgeRoute::Semantic);
    assert_eq!(
        retrieval.route.fallback_reason,
        Some(RouteFallbackReason::FullTextIndexUnavailable)
    );
}

#[test]
fn unavailable_routes_are_typed_instead_of_silently_empty() {
    let path = catalog_path();
    let semantic_only = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["a-0"]])),
    );
    assert!(matches!(
        semantic_only.retrieve(
            request(KnowledgeRoute::Semantic, policy()),
            &CancellationToken::new()
        ),
        Err(KnowledgeRetrievalError::SemanticUnavailable)
    ));

    let full_text_only = KnowledgeRetrievalService::new(
        fixture(&path),
        Some(FakeEmbedder::working()),
        Some(FakeVectorIndex::returning(vec![vec![("a-0", 0.9)]])),
        None,
    );
    assert!(matches!(
        full_text_only.retrieve(
            request(KnowledgeRoute::FullText, policy()),
            &CancellationToken::new()
        ),
        Err(KnowledgeRetrievalError::FullTextUnavailable)
    ));

    let neither = KnowledgeRetrievalService::new(fixture(&path), None, None, None);
    assert!(matches!(
        neither.retrieve(
            request(KnowledgeRoute::Hybrid, policy()),
            &CancellationToken::new()
        ),
        Err(KnowledgeRetrievalError::RetrievalUnavailable)
    ));
}

#[test]
fn results_respect_per_file_diversity_and_final_limits() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec![
            "a-0", "a-1", "a-2", "b-0", "b-1",
        ]])),
    );

    let retrieval = service
        .retrieve(
            request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    maximum_results_per_file: 2,
                    result_limit: 3,
                    ..policy()
                },
            ),
            &CancellationToken::new(),
        )
        .expect("diverse retrieval");

    assert_eq!(record_ids(&retrieval), ["a-0", "a-1", "b-0"]);
}

#[test]
fn complete_chunk_token_budget_bounds_primary_and_adjacent_context() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec![
            "a-0", "b-0", "b-1",
        ]])),
    );

    let retrieval = service
        .retrieve(
            request(
                KnowledgeRoute::FullText,
                KnowledgeRetrievalPolicy {
                    context_token_budget: 25,
                    ..policy()
                },
            ),
            &CancellationToken::new(),
        )
        .expect("bounded retrieval");

    assert_eq!(record_ids(&retrieval), ["a-0", "b-0"]);
    assert_eq!(retrieval.token_count, 20);
}

#[test]
fn adjacent_context_is_expanded_only_after_ranking() {
    let path = catalog_path();
    let service = KnowledgeRetrievalService::new(
        fixture(&path),
        None,
        None,
        Some(FakeFullTextIndex::returning(vec![vec!["a-1", "b-0"]])),
    );

    let retrieval = service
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
        .expect("expanded retrieval");

    assert_eq!(record_ids(&retrieval), ["a-1", "a-0", "a-2", "b-0", "b-1"]);
    assert_eq!(
        retrieval
            .evidence
            .iter()
            .map(|evidence| (evidence.adjacent, evidence.final_rank))
            .collect::<Vec<_>>(),
        [(false, 1), (true, 1), (true, 1), (false, 2), (true, 2)]
    );
}
