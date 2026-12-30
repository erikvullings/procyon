use tempfile::tempdir;

use super::*;
use crate::corpus_theme_ipc::WorkerCorpusThemeBackend;
use crate::embedding::EmbeddingCacheKey;
use crate::facet_filter::{FacetFilter, FacetFilterOp, FacetFilterValue};
use crate::semantic_storage::{
    ConceptAnnotation, ConceptAnnotationGeneration, DistanceMetric, LibraryIndexManifest,
    Occurrence, StagedGeneration, StagedRecord,
};
use crate::vocabulary_themes::{
    ConceptTheme, VocabularyConceptNode, VocabularyThemeConfig, VocabularyThemes,
};
use fm_semantic_conversion::FacetValue;
use tokio_util::sync::CancellationToken;

const DIMENSIONS: usize = 8;
const TENANT: &str = "tenant-a";
const LIBRARY: &str = "library-a";

#[test]
fn corpus_theme_service_explicitly_opts_into_lexical_backend_capability() {
    let service = CorpusThemeService::new(open_catalog(), identity());
    assert!(service.supports_lexical_labelling());
}

#[test]
fn analyst_examples_reject_invalid_identity_with_typed_configuration_error() {
    let service = CorpusThemeService::new(open_catalog(), identity());
    let scope = scope_of(&["doc-a"]);
    for (vocabulary_id, concept_uri) in [("", "urn:concept:a"), ("topics", "")] {
        let error = service
            .analyst_examples(&scope, vocabulary_id, concept_uri, 0, 16)
            .unwrap_err();
        assert!(matches!(&error, CorpusThemeError::InvalidConfiguration));
        assert_eq!(
            crate::corpus_theme_ipc::failure_of(error).unwrap(),
            crate::corpus_theme_ipc::ThemeFailure::InvalidConfiguration
        );
    }
}

fn identity() -> EmbeddingModelIdentity {
    EmbeddingModelIdentity {
        model_id: "embed-model".into(),
        model_revision: "embed-revision".into(),
        tokenizer: "tokenizer-revision".into(),
        dimensions: DIMENSIONS,
        max_input_tokens: 8_192,
    }
}

/// Deterministic pseudo-noise in `[-0.05, 0.05]`.
fn noise(seed: u64) -> f32 {
    let mixed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((mixed >> 33) % 1_000) as f32 / 10_000.0 - 0.05
}

/// Unit vector near `topic`'s axis.
fn topic_vector(topic: usize, seed: u64) -> Vec<f32> {
    let mut vector = (0..DIMENSIONS)
        .map(|dimension| noise(seed * 31 + dimension as u64))
        .collect::<Vec<_>>();
    vector[topic] += 1.0;
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    vector.iter().map(|value| value / norm).collect()
}

#[derive(Clone, Copy)]
struct ChunkSpec {
    topic: usize,
    word: &'static str,
    /// Overrides the structural heading of the chunk.
    section: Option<&'static str>,
    /// Overrides the complete chunk content while retaining the standard vector fixture.
    content: Option<&'static str>,
    /// Record line shared by several chunks; each chunk is its own record otherwise.
    line: Option<u64>,
}

const TOPIC_WORDS: [&str; 4] = ["harbour", "mortgage", "volcano", "violin"];

fn spec(topic: usize) -> ChunkSpec {
    ChunkSpec {
        topic,
        word: TOPIC_WORDS[topic],
        section: None,
        content: None,
        line: None,
    }
}

fn open_catalog() -> SemanticCatalog {
    let directory = tempdir().unwrap().keep();
    let catalog = SemanticCatalog::open(directory.join("catalog.sqlite")).unwrap();
    let identity = identity();
    catalog
        .register_library(
            TENANT,
            LIBRARY,
            &LibraryIndexManifest {
                zvec_schema_version: 1,
                dimensions: DIMENSIONS,
                distance_metric: DistanceMetric::Cosine,
                model_revision: identity.model_revision.clone(),
                tokenizer: identity.tokenizer.clone(),
                embedding_preprocessing: "unicode-default-case-fold/1".into(),
                normalization: VectorNormalization::L2,
                chunker_version: "structural/2".into(),
                converter_version: "text/1".into(),
            },
        )
        .unwrap();
    catalog
}

fn stage_document(
    catalog: &SemanticCatalog,
    document: &str,
    generation: u64,
    chunks: &[ChunkSpec],
) {
    let identity = identity();
    let occurrence = Occurrence {
        occurrence_id: format!("occurrence-{document}"),
        source_id: format!("source-{document}"),
        root_id: "root-a".into(),
        workspace_id: Some("workspace-a".into()),
        media_type: "text/plain".into(),
        modified_at_ms: 1_000,
        available: true,
        provenance: "source".into(),
    };
    let records = chunks
        .iter()
        .enumerate()
        .map(|(position, chunk)| {
            let content = chunk.content.map_or_else(
                || {
                    format!(
                        "{} {} notes {document} part {position} generation {generation}",
                        chunk.word, chunk.word
                    )
                },
                str::to_owned,
            );
            let (unix_ms, raw_date, source, views) = match document {
                "doc-a" => (1_672_531_200_000, "2023-01-01", "news", 5.0),
                "doc-c" => (1_704_067_200_000, "2024-01-01", "social", 500.0),
                _ => (1_704_067_200_000, "2024-01-01", "news", 500.0),
            };
            StagedRecord {
                record_id: format!("{document}-g{generation}-c{position}"),
                occurrence_id: occurrence.occurrence_id.clone(),
                cache_key: EmbeddingCacheKey::calculate(
                    &content,
                    &identity,
                    &identity.tokenizer,
                    "structural/2",
                ),
                vector: topic_vector(
                    chunk.topic,
                    document.bytes().map(u64::from).sum::<u64>() * 97
                        + position as u64
                        // Explicit text keeps its vector across generations, as a real model would.
                        + chunk.content.map_or(generation * 7, |_| 0),
                ),
                record_kind: "chunk".into(),
                excerpt: content.clone(),
                content,
                token_count: 10,
                section_path: vec![
                    chunk
                        .section
                        .map_or_else(|| format!("section {position}"), str::to_owned),
                ],
                structural_role: "body".into(),
                record_line: Some(chunk.line.unwrap_or(position as u64 + 1)),
                facets: vec![
                    (
                        "published_at".into(),
                        FacetValue::Date {
                            unix_ms,
                            raw: raw_date.into(),
                        },
                    ),
                    ("source".into(), FacetValue::Category(source.into())),
                    ("views".into(), FacetValue::Number(views)),
                ],
                provenance: format!(
                    "{{\"kind\":\"textLines\",\"start_line\":{},\"end_line\":{}}}",
                    position + 1,
                    position + 1
                ),
                source_position: u32::try_from(position).unwrap(),
                generated: false,
                concept_id: None,
            }
        })
        .collect();
    catalog
        .stage_generation(&StagedGeneration {
            tenant_id: TENANT.into(),
            library_id: LIBRARY.into(),
            document_id: document.into(),
            content_hash: format!("hash-{document}-{generation}"),
            source_complete: true,
            pdf_image_skipped_pages: None,
            generation,
            occurrences: vec![occurrence],
            records,
        })
        .unwrap();
    catalog
        .publish_generation(TENANT, LIBRARY, document, generation)
        .unwrap();
}

/// Single-topic and two-topic files over four topics, staged in `order`.
fn stage_corpus(catalog: &SemanticCatalog, order: &[&str]) {
    for document in order {
        let topics: &[usize] = match *document {
            "doc-a" => &[0, 0, 0, 0],
            "doc-b" => &[1, 1, 1, 1],
            "doc-c" => &[2, 2, 2, 2],
            "doc-d" => &[3, 3, 3, 3],
            "doc-e" => &[0, 1, 0, 1, 0, 1],
            "doc-f" => &[2, 3, 2, 3, 2, 3],
            "doc-g" => &[0, 0, 1, 1],
            _ => &[2, 2, 3, 3],
        };
        let chunks = topics.iter().map(|topic| spec(*topic)).collect::<Vec<_>>();
        stage_document(catalog, document, 1, &chunks);
    }
}

const ALL_DOCS: [&str; 8] = [
    "doc-a", "doc-b", "doc-c", "doc-d", "doc-e", "doc-f", "doc-g", "doc-h",
];

fn scope_of(documents: &[&str]) -> CorpusScope {
    CorpusScope {
        tenant_id: TENANT.into(),
        library_id: LIBRARY.into(),
        source_ids: documents
            .iter()
            .map(|document| format!("source-{document}"))
            .collect(),
        facet_filters: Vec::new(),
    }
}

fn analyze(service: &CorpusThemeService, scope: &CorpusScope) -> CorpusThemes {
    service
        .analyze(
            scope,
            &CorpusThemeConfig::default(),
            &CancellationToken::new(),
        )
        .unwrap()
}

fn theme_for(themes: &CorpusThemes, word: &str) -> u32 {
    themes
        .themes
        .iter()
        .find(|theme| theme.keywords.iter().any(|keyword| keyword.term == word))
        .unwrap_or_else(|| panic!("no theme labelled {word}: {themes:#?}"))
        .id
}

#[test]
fn recovers_known_topics_from_interleaved_multi_topic_documents() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let themes = analyze(&service, &scope_of(&ALL_DOCS));

    assert_eq!(themes.themes.len(), 4, "{themes:#?}");
    assert_eq!(themes.no_theme.chunk_count, 0);
    assert_eq!(themes.chunk_count, 4 * 4 + 6 + 6 + 4 + 4);
    let ids = TOPIC_WORDS.map(|word| theme_for(&themes, word));
    assert_eq!(
        ids.iter().collect::<std::collections::BTreeSet<_>>().len(),
        4
    );
    for theme in &themes.themes {
        assert!(!theme.passages.is_empty());
        assert!(theme.passages.iter().all(|passage| {
            passage.provenance.contains("start_line") && !passage.excerpt.is_empty()
        }));
    }
    assert!(
        themes
            .themes
            .windows(2)
            .all(|pair| pair[0].chunk_count >= pair[1].chunk_count)
    );

    let mixture = |document: &str| {
        themes
            .document_mixtures
            .iter()
            .find(|mixture| mixture.document_id == document)
            .unwrap()
    };
    let single = mixture("doc-a");
    assert_eq!(single.shares.len(), 1);
    assert_eq!(single.shares[0].theme, Some(theme_for(&themes, "harbour")));
    let mixed = mixture("doc-e");
    assert_eq!(mixed.shares.len(), 2);
    assert!((mixed.shares.iter().map(|share| share.share).sum::<f32>() - 1.0).abs() < 1e-5);
    let mixed_themes = mixed
        .shares
        .iter()
        .map(|share| share.theme)
        .collect::<std::collections::BTreeSet<_>>();
    assert!(mixed_themes.contains(&Some(theme_for(&themes, "harbour"))));
    assert!(mixed_themes.contains(&Some(theme_for(&themes, "mortgage"))));
}

#[test]
fn result_is_independent_of_insertion_order_and_repeatable() {
    let forward = open_catalog();
    stage_corpus(&forward, &ALL_DOCS);
    let reversed = open_catalog();
    let mut backwards = ALL_DOCS;
    backwards.reverse();
    stage_corpus(&reversed, &backwards);

    let scope = scope_of(&ALL_DOCS);
    let mut shuffled_scope = scope.clone();
    shuffled_scope.source_ids.reverse();
    let first = analyze(&CorpusThemeService::new(forward, identity()), &scope);
    let second = analyze(
        &CorpusThemeService::new(reversed, identity()),
        &shuffled_scope,
    );
    assert_eq!(first, second);
}

#[test]
fn repeated_request_is_served_from_the_persisted_run() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let scope = scope_of(&ALL_DOCS);
    let first = analyze(&service, &scope);
    assert!(!first.from_cache);
    let second = analyze(&service, &scope);
    assert!(second.from_cache);
    assert_eq!(first.themes, second.themes);
}

#[test]
fn far_away_chunks_fall_into_the_no_theme_bucket() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a", "doc-b", "doc-c", "doc-d"]);
    // A chunk on an axis none of the four topics use.
    let identity = identity();
    let content =
        "stray remark about nothing in particular, entirely unrelated to the rest".to_owned();
    catalog
        .stage_generation(&StagedGeneration {
            tenant_id: TENANT.into(),
            library_id: LIBRARY.into(),
            document_id: "doc-stray".into(),
            content_hash: "hash-stray".into(),
            source_complete: true,
            pdf_image_skipped_pages: None,
            generation: 1,
            occurrences: vec![Occurrence {
                occurrence_id: "occurrence-doc-stray".into(),
                source_id: "source-doc-stray".into(),
                root_id: "root-a".into(),
                workspace_id: None,
                media_type: "text/plain".into(),
                modified_at_ms: 1_000,
                available: true,
                provenance: "source".into(),
            }],
            records: vec![StagedRecord {
                record_id: "stray-0".into(),
                occurrence_id: "occurrence-doc-stray".into(),
                cache_key: EmbeddingCacheKey::calculate(
                    &content,
                    &identity,
                    &identity.tokenizer,
                    "structural/2",
                ),
                vector: topic_vector(6, 5),
                record_kind: "chunk".into(),
                excerpt: content.clone(),
                content,
                token_count: 5,
                section_path: vec![],
                structural_role: "body".into(),
                record_line: None,
                facets: Vec::new(),
                provenance: "{}".into(),
                source_position: 0,
                generated: false,
                concept_id: None,
            }],
        })
        .unwrap();
    catalog
        .publish_generation(TENANT, LIBRARY, "doc-stray", 1)
        .unwrap();
    let service = CorpusThemeService::new(catalog, identity);
    let themes = analyze(
        &service,
        &scope_of(&["doc-a", "doc-b", "doc-c", "doc-d", "doc-stray"]),
    );
    assert_eq!(themes.themes.len(), 4, "{themes:#?}");
    assert_eq!(themes.no_theme.chunk_count, 1);
    assert_eq!(themes.no_theme.passages[0].chunk_id, "stray-0");
    let stray = themes
        .document_mixtures
        .iter()
        .find(|mixture| mixture.document_id == "doc-stray")
        .unwrap();
    assert_eq!(stray.shares[0].theme, None);
}

#[test]
fn compact_hashing_profile_gets_a_typed_refusal() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let mut weak = identity();
    weak.model_id = TOKEN_HASHING_MODEL_ID.into();
    let service = CorpusThemeService::new(catalog, weak);
    let error = service
        .analyze(
            &scope_of(&ALL_DOCS),
            &CorpusThemeConfig::default(),
            &CancellationToken::new(),
        )
        .unwrap_err();
    assert!(matches!(
        error,
        CorpusThemeError::ProfileTooWeak { ref model_id } if model_id == TOKEN_HASHING_MODEL_ID
    ));
}

#[test]
fn vectors_of_another_profile_are_refused_not_mixed() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let mut other = identity();
    other.model_revision = "another-revision".into();
    let service = CorpusThemeService::new(catalog.clone(), other);
    assert!(matches!(
        service.analyze(
            &scope_of(&ALL_DOCS),
            &CorpusThemeConfig::default(),
            &CancellationToken::new()
        ),
        Err(CorpusThemeError::ProfileMismatch)
    ));
    // A centroid written under one profile is invisible to another.
    let native = CorpusThemeService::new(catalog, identity());
    let scope = scope_of(&ALL_DOCS);
    analyze(&native, &scope);
    assert!(native.document_centroid(&scope, "doc-a").unwrap().is_some());
    assert!(
        service
            .document_centroid(&scope, "doc-a")
            .unwrap()
            .is_none()
    );
}

#[test]
fn empty_tiny_and_invalid_scopes_are_typed() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a"]);
    let service = CorpusThemeService::new(catalog, identity());
    let config = CorpusThemeConfig::default();
    let token = CancellationToken::new();
    assert!(matches!(
        service.analyze(&scope_of(&[]), &config, &token),
        Err(CorpusThemeError::EmptyScope)
    ));
    let mut few = config.clone();
    few.min_chunks = 4;
    assert!(service.analyze(&scope_of(&["doc-a"]), &few, &token).is_ok());
    few.min_chunks = 9;
    assert!(matches!(
        service.analyze(&scope_of(&["doc-a"]), &few, &token),
        Err(CorpusThemeError::InsufficientContent { chunks: 4 })
    ));
    let mut invalid = config;
    invalid.max_themes = 1;
    invalid.min_themes = 2;
    assert!(matches!(
        service.analyze(&scope_of(&["doc-a"]), &invalid, &token),
        Err(CorpusThemeError::InvalidConfiguration)
    ));
}

#[test]
fn cancelled_run_leaves_no_run_and_a_rerun_matches_an_uninterrupted_one() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let scope = scope_of(&ALL_DOCS);
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(
        service.analyze(&scope, &CorpusThemeConfig::default(), &cancelled),
        Err(CorpusThemeError::Cancelled)
    ));
    assert!(catalog.corpus_theme_run(&scope).unwrap().is_none());
    let rerun = analyze(&service, &scope);

    let fresh_catalog = open_catalog();
    stage_corpus(&fresh_catalog, &ALL_DOCS);
    let fresh = analyze(&CorpusThemeService::new(fresh_catalog, identity()), &scope);
    assert_eq!(rerun, fresh);
}

#[test]
fn large_corpora_fit_a_sample_but_assign_every_chunk() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let config = CorpusThemeConfig {
        max_fit_chunks: 20,
        ..CorpusThemeConfig::default()
    };
    let themes = service
        .analyze(&scope_of(&ALL_DOCS), &config, &CancellationToken::new())
        .unwrap();
    assert!(themes.sampled);
    assert!(themes.fitted_chunks <= 20);
    let assigned = themes
        .themes
        .iter()
        .map(|theme| theme.chunk_count)
        .sum::<u64>()
        + themes.no_theme.chunk_count;
    assert_eq!(assigned, themes.chunk_count);
    assert_eq!(themes.themes.len(), 4, "{themes:#?}");
}

#[test]
fn centroids_are_normalized_means_invalidated_per_changed_document() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let scope = scope_of(&ALL_DOCS);
    let first = analyze(&service, &scope);
    assert_eq!(first.centroids_recomputed, 8);
    assert_eq!(first.centroids_reused, 0);

    let centroid = service.document_centroid(&scope, "doc-b").unwrap().unwrap();
    let norm = centroid
        .vector
        .iter()
        .map(|value| value * value)
        .sum::<f32>();
    assert!((norm - 1.0).abs() < 1e-4);
    assert_eq!(centroid.model_tag, service.model_tag());
    assert_eq!(centroid.chunk_count, 4);
    assert!(centroid.vector[1] > 0.9, "doc-b is the topic-1 document");

    // A different seed bypasses the run cache; nothing changed, so every
    // centroid is reused.
    let reseeded = CorpusThemeConfig {
        seed: 7,
        ..CorpusThemeConfig::default()
    };
    let second = service
        .analyze(&scope, &reseeded, &CancellationToken::new())
        .unwrap();
    assert_eq!(second.centroids_recomputed, 0);
    assert_eq!(second.centroids_reused, 8);

    // One document changes topic: only its centroid is recomputed.
    stage_document(&catalog, "doc-b", 2, &[spec(3), spec(3), spec(3), spec(3)]);
    let third = analyze(&service, &scope);
    assert_eq!(third.centroids_recomputed, 1);
    assert_eq!(third.centroids_reused, 7);
    let changed = service.document_centroid(&scope, "doc-b").unwrap().unwrap();
    assert_eq!(changed.generation, 2);
    assert!(changed.vector[3] > 0.9);
}

#[test]
fn excluded_sources_stay_out_and_deleted_occurrences_drop_derived_state() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let everything = scope_of(&ALL_DOCS);
    analyze(&service, &everything);

    // Consent narrowed: the excluded document never appears.
    let remaining = ALL_DOCS
        .iter()
        .copied()
        .filter(|document| *document != "doc-d")
        .collect::<Vec<_>>();
    let narrowed = analyze(&service, &scope_of(&remaining));
    assert!(
        narrowed
            .document_mixtures
            .iter()
            .all(|mixture| mixture.document_id != "doc-d")
    );
    assert!(
        narrowed
            .themes
            .iter()
            .flat_map(|theme| &theme.passages)
            .all(|passage| passage.document_id != "doc-d")
    );

    // Revocation deletes the occurrence: centroid and cached runs go too.
    assert!(
        service
            .document_centroid(&everything, "doc-d")
            .unwrap()
            .is_some()
    );
    catalog.delete_occurrence("occurrence-doc-d").unwrap();
    assert!(
        service
            .document_centroid(&everything, "doc-d")
            .unwrap()
            .is_none()
    );
    assert!(catalog.corpus_theme_run(&everything).unwrap().is_none());
    assert!(
        catalog
            .corpus_theme_run(&scope_of(&remaining))
            .unwrap()
            .is_none()
    );
    let after = analyze(&service, &everything);
    assert!(
        after
            .document_mixtures
            .iter()
            .all(|mixture| mixture.document_id != "doc-d")
    );
}

#[test]
fn index_revision_tracks_the_visible_documents() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let documents = catalog.corpus_documents(&scope_of(&ALL_DOCS)).unwrap();
    assert_eq!(documents.len(), 8);
    assert!(
        documents
            .windows(2)
            .all(|pair| pair[0].document_id < pair[1].document_id)
    );
    let before = service.index_revision(&scope_of(&ALL_DOCS)).unwrap();
    assert_eq!(before.len(), 64);
    assert_ne!(
        before,
        service.index_revision(&scope_of(&["doc-a"])).unwrap()
    );
    stage_document(&catalog, "doc-a", 2, &[spec(0), spec(0)]);
    assert_ne!(
        before,
        service.index_revision(&scope_of(&ALL_DOCS)).unwrap()
    );
}

fn ids_by_word(themes: &CorpusThemes) -> Vec<u32> {
    TOPIC_WORDS.map(|word| theme_for(themes, word)).to_vec()
}

#[test]
fn small_changes_keep_the_fit_and_the_theme_ids_stable() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let scope = scope_of(&ALL_DOCS);
    let first = analyze(&service, &scope);
    assert!(!first.incremental);

    // doc-g (4 of 40 chunks) is rewritten with the same topics.
    stage_document(&catalog, "doc-g", 2, &[spec(0), spec(0), spec(1), spec(1)]);
    let second = analyze(&service, &scope);
    assert!(second.incremental, "a 10% change keeps the fitted themes");
    assert!(!second.from_cache);
    assert_ne!(second.index_revision, first.index_revision);
    assert_eq!(ids_by_word(&second), ids_by_word(&first));
    assert_eq!(second.fitted_chunks, first.fitted_chunks);
    assert_eq!(second.centroids_recomputed, 1);
    assert_eq!(second.centroids_reused, 7);
    assert_eq!(second.chunk_count, first.chunk_count);
    // The new generation is what the labels and mixtures describe.
    assert!(
        second
            .themes
            .iter()
            .flat_map(|theme| &theme.passages)
            .all(|passage| !passage.chunk_id.starts_with("doc-g-g1"))
    );
}

#[test]
fn large_changes_or_a_different_configuration_refit_from_scratch() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let scope = scope_of(&ALL_DOCS);
    analyze(&service, &scope);

    for document in ["doc-a", "doc-b", "doc-c", "doc-d", "doc-e"] {
        stage_document(&catalog, document, 2, &[spec(0), spec(1), spec(2), spec(3)]);
    }
    let refit = analyze(&service, &scope);
    assert!(!refit.incremental, "most chunks changed");

    stage_document(&catalog, "doc-g", 2, &[spec(0), spec(0), spec(1), spec(1)]);
    let reseeded = CorpusThemeConfig {
        seed: 3,
        ..CorpusThemeConfig::default()
    };
    let other = service
        .analyze(&scope, &reseeded, &CancellationToken::new())
        .unwrap();
    assert!(!other.incremental, "another configuration is another fit");
}

#[test]
fn theme_sources_feed_search_with_the_contributing_sources_only() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let scope = scope_of(&ALL_DOCS);
    let themes = analyze(&service, &scope);
    let token = CancellationToken::new();
    let harbour = theme_for(&themes, "harbour");

    let sources = service
        .theme_sources(&scope, Some(harbour), &themes.fingerprint, 50, &token)
        .unwrap();
    // doc-a (4 chunks) leads; the mixed docs follow by their harbour share.
    assert_eq!(sources.source_ids[0], "source-doc-a");
    let found = sources
        .source_ids
        .iter()
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        found,
        ["source-doc-a", "source-doc-e", "source-doc-g"]
            .into_iter()
            .collect()
    );
    assert!(!sources.truncated);

    let limited = service
        .theme_sources(&scope, Some(harbour), &themes.fingerprint, 2, &token)
        .unwrap();
    assert_eq!(limited.source_ids.len(), 2);
    assert!(limited.truncated);

    let none = service
        .theme_sources(&scope, None, &themes.fingerprint, 50, &token)
        .unwrap();
    assert!(none.source_ids.is_empty());
}

#[test]
fn theme_sources_refuse_stale_or_foreign_analyses_and_revoked_sources() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let scope = scope_of(&ALL_DOCS);
    let themes = analyze(&service, &scope);
    let token = CancellationToken::new();
    assert!(matches!(
        service.theme_sources(&scope, Some(0), "someone-elses-fingerprint", 10, &token),
        Err(CorpusThemeError::ThemesStale)
    ));
    // A narrower scope has no analysis of its own.
    assert!(matches!(
        service.theme_sources(
            &scope_of(&["doc-a"]),
            Some(0),
            &themes.fingerprint,
            10,
            &token
        ),
        Err(CorpusThemeError::ThemesStale)
    ));
    // The index moved on after the analysis.
    stage_document(&catalog, "doc-a", 2, &[spec(0), spec(0)]);
    assert!(matches!(
        service.theme_sources(&scope, Some(0), &themes.fingerprint, 10, &token),
        Err(CorpusThemeError::ThemesStale)
    ));
    // Revocation drops the cached run altogether.
    let fresh = analyze(&service, &scope);
    catalog.delete_occurrence("occurrence-doc-b").unwrap();
    assert!(matches!(
        service.theme_sources(&scope, Some(0), &fresh.fingerprint, 10, &token),
        Err(CorpusThemeError::ThemesStale)
    ));
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let again = analyze(&service, &scope);
    assert!(matches!(
        service.theme_sources(&scope, Some(0), &again.fingerprint, 10, &cancelled),
        Err(CorpusThemeError::Cancelled)
    ));
}

fn mean_point(themes: &CorpusThemes, theme: u32) -> (f32, f32) {
    let points = themes
        .map_points
        .iter()
        .filter(|point| point.theme == Some(theme))
        .collect::<Vec<_>>();
    assert!(!points.is_empty(), "theme {theme} has no map points");
    (
        points.iter().map(|point| point.x).sum::<f32>() / points.len() as f32,
        points.iter().map(|point| point.y).sum::<f32>() / points.len() as f32,
    )
}

#[test]
fn map_projects_every_chunk_within_bounds_and_separates_themes() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let themes = analyze(&service, &scope_of(&ALL_DOCS));
    assert_eq!(themes.map_points.len() as u64, themes.chunk_count);
    assert!(!themes.map_sampled);
    assert!(
        themes
            .map_points
            .iter()
            .all(|point| point.x.abs() <= 1.0 && point.y.abs() <= 1.0)
    );
    assert!(themes.map_points.iter().all(|point| {
        point.passage.provenance.contains("start_line")
            && point.passage.excerpt.chars().count() <= 120
    }));
    for left in &themes.themes {
        for right in &themes.themes {
            if left.id < right.id {
                let a = mean_point(&themes, left.id);
                let b = mean_point(&themes, right.id);
                let distance = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
                assert!(
                    distance > 0.2,
                    "themes {} and {} overlap",
                    left.id,
                    right.id
                );
            }
        }
    }
    assert_eq!(
        themes.map_points,
        analyze(&service, &scope_of(&ALL_DOCS)).map_points
    );
}

#[test]
fn map_is_bounded_by_a_stride_sample_that_still_covers_every_theme() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let config = CorpusThemeConfig {
        max_map_points: 12,
        ..CorpusThemeConfig::default()
    };
    let themes = service
        .analyze(&scope_of(&ALL_DOCS), &config, &CancellationToken::new())
        .unwrap();
    assert!(themes.map_sampled);
    assert!(themes.map_points.len() <= 12, "{}", themes.map_points.len());
    assert!(themes.map_points.len() >= 6);
    // Counts still describe all chunks, only the map is thinned.
    assert_eq!(themes.chunk_count, 4 * 4 + 6 + 6 + 4 + 4);
    let covered = themes
        .map_points
        .iter()
        .filter_map(|point| point.theme)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(covered.len(), themes.themes.len());
    let invalid = CorpusThemeConfig {
        max_map_points: 0,
        ..CorpusThemeConfig::default()
    };
    assert!(matches!(
        service.analyze(&scope_of(&ALL_DOCS), &invalid, &CancellationToken::new()),
        Err(CorpusThemeError::InvalidConfiguration)
    ));
}

#[test]
fn labels_ignore_stopwords_and_rank_distinctive_terms() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let themes = analyze(&service, &scope_of(&ALL_DOCS));
    for theme in &themes.themes {
        assert!(theme.keywords.len() <= 6);
        assert!(
            theme
                .keywords
                .windows(2)
                .all(|pair| pair[0].score >= pair[1].score)
        );
        assert!(theme.keywords.iter().all(|keyword| keyword.term != "the"));
    }
    assert!(terms("The harbour and 1234 of 42 harbours").eq(["harbour", "harbours"]));
}

#[test]
fn references_and_contents_do_not_shape_the_themes() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let reference = ChunkSpec {
        section: Some("7. References"),
        ..spec(0)
    };
    let contents = ChunkSpec {
        section: Some("Contents"),
        ..spec(1)
    };
    stage_document(
        &catalog,
        "doc-a",
        2,
        &[spec(0), spec(0), spec(0), spec(0), reference, contents],
    );
    let service = CorpusThemeService::new(catalog, identity());
    let themes = analyze(&service, &scope_of(&ALL_DOCS));
    // doc-a keeps its four body chunks; the two back-matter chunks are not counted.
    assert_eq!(
        themes.chunk_count,
        4 + 4 + 4 + 4 + 6 + 6 + 4 + 4,
        "{themes:#?}"
    );
}

#[test]
fn an_index_without_the_library_reports_that_it_is_not_built_yet() {
    let service = CorpusThemeService::new(open_catalog(), identity());
    let scope = CorpusScope {
        tenant_id: TENANT.into(),
        library_id: "library-never-registered".into(),
        source_ids: vec!["source-a".into()],
        facet_filters: Vec::new(),
    };
    let error = service
        .analyze(
            &scope,
            &CorpusThemeConfig::default(),
            &CancellationToken::new(),
        )
        .unwrap_err();
    assert!(
        matches!(error, CorpusThemeError::IndexNotBuilt),
        "{error:?}"
    );
    assert_eq!(
        crate::corpus_theme_ipc::failure_of(error).unwrap(),
        crate::corpus_theme_ipc::ThemeFailure::IndexNotBuilt
    );
}

fn annotate(catalog: &SemanticCatalog, generation: u64, labels: &[(&str, &str, f32)]) {
    catalog
        .stage_concept_annotations(&ConceptAnnotationGeneration {
            tenant_id: TENANT.into(),
            library_id: LIBRARY.into(),
            vocabulary_id: "topics".into(),
            generation,
            annotations: labels
                .iter()
                .map(|(record_id, concept_uri, confidence)| ConceptAnnotation {
                    record_id: (*record_id).into(),
                    concept_uri: (*concept_uri).into(),
                    confidence: *confidence,
                    supporting_chunk_ids: vec![(*record_id).into()],
                    evidence_kind: crate::semantic_storage::ConceptEvidenceKind::Vector,
                    best_label_text: String::new(),
                    score: *confidence,
                    threshold: 0.2,
                })
                .collect(),
        })
        .unwrap();
    catalog
        .publish_concept_annotations(TENANT, LIBRARY, "topics", generation)
        .unwrap();
}

#[test]
fn themes_report_the_active_skos_concepts_of_their_chunks() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    // doc-a is all harbour; doc-b is all mortgage. The harbour chunks carry two concepts, the
    // strongest of which names the chunk; the mortgage ones carry one.
    let harbour = "https://example.test/concepts/harbour";
    let port = "https://example.test/concepts/port";
    let finance = "https://example.test/concepts/finance";
    let mut labels = Vec::new();
    for position in 0..4 {
        labels.push((format!("doc-a-g1-c{position}"), harbour, 0.9));
        labels.push((format!("doc-a-g1-c{position}"), port, 0.4));
        labels.push((format!("doc-b-g1-c{position}"), finance, 0.8));
    }
    let labels = labels
        .iter()
        .map(|(record, concept, confidence)| (record.as_str(), *concept, *confidence))
        .collect::<Vec<_>>();
    annotate(&catalog, 1, &labels);

    let service = CorpusThemeService::new(catalog, identity());
    let themes = analyze(&service, &scope_of(&ALL_DOCS));

    let concepts_of = |word: &str| {
        themes
            .themes
            .iter()
            .find(|theme| theme.id == theme_for(&themes, word))
            .unwrap()
            .concepts
            .clone()
    };
    let harbour_concepts = concepts_of("harbour");
    assert_eq!(
        harbour_concepts.first().map(|c| c.concept_id.as_str()),
        Some(harbour)
    );
    assert!(
        harbour_concepts.iter().all(|c| c.concept_id != port),
        "only the strongest label"
    );
    assert_eq!(concepts_of("mortgage")[0].concept_id, finance);
    assert!(concepts_of("volcano").is_empty());
}

#[test]
fn superseded_concept_labels_no_longer_name_chunks() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let old = "https://example.test/concepts/old";
    let new = "https://example.test/concepts/new";
    let records = (0..4)
        .map(|position| format!("doc-a-g1-c{position}"))
        .collect::<Vec<_>>();
    let with = |concept: &'static str| {
        records
            .iter()
            .map(|record| (record.as_str(), concept, 0.9))
            .collect::<Vec<_>>()
    };
    annotate(&catalog, 1, &with(old));
    annotate(&catalog, 2, &with(new));

    let service = CorpusThemeService::new(catalog, identity());
    let themes = analyze(&service, &scope_of(&ALL_DOCS));
    let harbour = themes
        .themes
        .iter()
        .find(|theme| theme.id == theme_for(&themes, "harbour"))
        .unwrap();
    assert_eq!(harbour.concepts.len(), 1);
    assert_eq!(harbour.concepts[0].concept_id, new);
}

#[test]
fn relabelling_makes_a_cached_analysis_stale_and_recomputes_the_concepts() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let scope = scope_of(&ALL_DOCS);
    let before = analyze(&service, &scope);
    assert!(before.themes.iter().all(|theme| theme.concepts.is_empty()));

    let concept = "https://example.test/concepts/harbour";
    let records = (0..4)
        .map(|position| format!("doc-a-g1-c{position}"))
        .collect::<Vec<_>>();
    let labels = records
        .iter()
        .map(|record| (record.as_str(), concept, 0.9))
        .collect::<Vec<_>>();
    annotate(&catalog, 1, &labels);

    assert_ne!(
        service.index_revision(&scope).unwrap(),
        before.index_revision
    );
    let after = analyze(&service, &scope);
    let harbour = after
        .themes
        .iter()
        .find(|theme| theme.id == theme_for(&after, "harbour"))
        .unwrap();
    assert_eq!(harbour.concepts[0].concept_id, concept);
}

const CONCEPT_ROOT: &str = "https://example.test/concepts/root";
const CONCEPT_A: &str = "https://example.test/concepts/a";
const CONCEPT_B: &str = "https://example.test/concepts/b";
const CONCEPT_UNUSED: &str = "https://example.test/concepts/unused";

fn hierarchy() -> Vec<VocabularyConceptNode> {
    let node = |uri: &str, broader: &[&str]| VocabularyConceptNode {
        uri: uri.into(),
        broader: broader.iter().map(|b| (*b).to_owned()).collect(),
    };
    vec![
        node(CONCEPT_ROOT, &[]),
        node(CONCEPT_A, &[CONCEPT_ROOT]),
        node(CONCEPT_B, &[CONCEPT_ROOT]),
        node(CONCEPT_UNUSED, &[]),
    ]
}

fn vocabulary_themes(
    service: &CorpusThemeService,
    config: &VocabularyThemeConfig,
) -> Result<VocabularyThemes, CorpusThemeError> {
    service.analyze_vocabulary(
        &scope_of(&ALL_DOCS),
        "topics",
        &hierarchy(),
        config,
        &CancellationToken::new(),
    )
}

fn concept<'a>(themes: &'a VocabularyThemes, uri: &str) -> &'a ConceptTheme {
    themes
        .concepts
        .iter()
        .find(|c| c.concept_uri == uri)
        .unwrap()
}

#[test]
fn vocabulary_themes_count_distinct_chunks_and_documents_and_roll_up() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    // doc-a: all four chunks carry A (two also B); doc-b: one chunk carries B.
    let mut labels = vec![
        ("doc-a-g1-c0", CONCEPT_A, 0.9),
        ("doc-a-g1-c1", CONCEPT_A, 0.8),
        ("doc-a-g1-c2", CONCEPT_A, 0.7),
        ("doc-a-g1-c3", CONCEPT_A, 0.6),
        ("doc-a-g1-c0", CONCEPT_B, 0.5),
        ("doc-a-g1-c1", CONCEPT_B, 0.5),
        ("doc-b-g1-c2", CONCEPT_B, 0.95),
    ];
    labels.sort_by_key(|label| label.0);
    annotate(&catalog, 1, &labels);
    let service = CorpusThemeService::new(catalog, identity());
    let themes = vocabulary_themes(&service, &VocabularyThemeConfig::default()).unwrap();

    assert!(themes.labelled);
    assert_eq!(themes.document_count, 8);
    assert_eq!(themes.matched_chunk_count, 5);
    assert_eq!(themes.matched_document_count, 2);
    assert_eq!(
        themes.unmatched_chunk_count,
        themes.chunk_count - themes.matched_chunk_count
    );
    let a = concept(&themes, CONCEPT_A);
    assert_eq!((a.chunk_count, a.document_count), (4, 1));
    let b = concept(&themes, CONCEPT_B);
    assert_eq!((b.chunk_count, b.document_count), (3, 2));
    // Roll-up counts a chunk once even when both children matched it.
    let root = concept(&themes, CONCEPT_ROOT);
    assert_eq!((root.chunk_count, root.document_count), (5, 2));
    assert_eq!((root.own_chunk_count, root.own_document_count), (0, 0));
    assert!((root.max_confidence - 0.95).abs() < 1e-6);
    // One passage per distinct document, strongest first.
    assert_eq!(root.passages.len(), 2);
    assert_eq!(root.passages[0].passage.document_id, "doc-b");
    assert_eq!(root.source_ids, vec!["source-doc-b", "source-doc-a"]);
    assert!(!root.sources_truncated);
    // Concepts with no match are still listed, sorted after the matched ones.
    let unused = concept(&themes, CONCEPT_UNUSED);
    assert_eq!(unused.chunk_count, 0);
    assert!(unused.passages.is_empty());
    assert_eq!(themes.concepts.len(), 4);
    assert_eq!(themes.concepts[0].concept_uri, CONCEPT_ROOT);
}

#[test]
fn vocabulary_themes_honour_the_confidence_floor_and_bound_the_lists() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    annotate(
        &catalog,
        1,
        &[
            ("doc-a-g1-c0", CONCEPT_A, 0.9),
            ("doc-b-g1-c0", CONCEPT_A, 0.8),
            ("doc-c-g1-c0", CONCEPT_A, 0.3),
        ],
    );
    let service = CorpusThemeService::new(catalog, identity());
    let floor = VocabularyThemeConfig {
        min_confidence: 0.5,
        passages_per_concept: 1,
        sources_per_concept: 1,
    };
    let themes = vocabulary_themes(&service, &floor).unwrap();
    let a = concept(&themes, CONCEPT_A);
    assert_eq!(a.document_count, 2);
    assert_eq!(a.passages.len(), 1);
    assert_eq!(a.source_ids, vec!["source-doc-a"]);
    assert!(a.sources_truncated);
}

#[test]
fn vocabulary_themes_ignore_superseded_labels_and_report_an_unlabelled_library() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let before = vocabulary_themes(&service, &VocabularyThemeConfig::default()).unwrap();
    assert!(!before.labelled);
    assert_eq!(before.matched_chunk_count, 0);

    annotate(&catalog, 1, &[("doc-a-g1-c0", CONCEPT_A, 0.9)]);
    annotate(&catalog, 2, &[("doc-b-g1-c0", CONCEPT_B, 0.9)]);
    let after = vocabulary_themes(&service, &VocabularyThemeConfig::default()).unwrap();
    assert!(after.labelled);
    assert_eq!(concept(&after, CONCEPT_A).chunk_count, 0);
    assert_eq!(concept(&after, CONCEPT_B).chunk_count, 1);
}

#[test]
fn vocabulary_themes_refuse_bad_input_and_cancellation() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let bad = VocabularyThemeConfig {
        min_confidence: 2.0,
        ..VocabularyThemeConfig::default()
    };
    assert!(matches!(
        vocabulary_themes(&service, &bad),
        Err(CorpusThemeError::InvalidConfiguration)
    ));
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(
        service.analyze_vocabulary(
            &scope_of(&ALL_DOCS),
            "topics",
            &hierarchy(),
            &VocabularyThemeConfig::default(),
            &cancelled
        ),
        Err(CorpusThemeError::Cancelled)
    ));
}

use crate::vocabulary_labelling::{
    ConceptLexicalLabel, ConceptVector, ConceptVectorKind, LabellingConfig, LabellingOutcome,
    MAX_LABEL_CONCEPTS, MAX_LABEL_VECTORS, MAX_LABEL_VECTORS_PER_CONCEPT,
};

fn concept_vector(uri: &str, topic: usize) -> ConceptVector {
    ConceptVector {
        uri: uri.into(),
        kind: ConceptVectorKind::PrefLabel,
        text: format!("{uri} label"),
        vector: topic_vector(topic, 4_242),
    }
}

fn label(
    service: &CorpusThemeService,
    digest: &str,
    concepts: &[ConceptVector],
) -> Result<LabellingOutcome, CorpusThemeError> {
    service.label_vocabulary(
        &scope_of(&ALL_DOCS),
        "topics",
        digest,
        concepts,
        &LabellingConfig::default(),
        &CancellationToken::new(),
    )
}

#[test]
fn labelling_names_the_chunks_that_sit_near_a_concept_and_nothing_else() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let concepts = [
        concept_vector(CONCEPT_A, 0),
        concept_vector(CONCEPT_B, 1),
        // Nothing in the corpus sits on this axis.
        concept_vector(CONCEPT_UNUSED, 6),
    ];
    let outcome = label(&service, "digest-1", &concepts).unwrap();
    assert_eq!((outcome.generation, outcome.unchanged), (1, false));
    assert_eq!(outcome.matched_concepts, 2);

    let themes = vocabulary_themes(&service, &VocabularyThemeConfig::default()).unwrap();
    assert!(themes.labelled);
    // Topic 0: doc-a (4) + doc-e (3) + doc-g (2); topic 1: doc-b (4) + doc-e (3) + doc-g (2).
    assert_eq!(concept(&themes, CONCEPT_A).chunk_count, 9);
    assert_eq!(concept(&themes, CONCEPT_B).chunk_count, 9);
    assert_eq!(concept(&themes, CONCEPT_UNUSED).chunk_count, 0);
    assert_eq!(themes.matched_chunk_count, 18);
    assert!(concept(&themes, CONCEPT_A).max_confidence > 0.9);
}

#[test]
fn labelling_negative_example_vetoes_a_chunk_that_otherwise_meets_the_threshold() {
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    let service = CorpusThemeService::new(catalog, identity());
    let scope = scope_of(&["doc-a"]);
    let positive = ConceptVector {
        uri: CONCEPT_A.into(),
        kind: ConceptVectorKind::PrefLabel,
        text: "positive label".into(),
        vector: vec![0.8, 0.6, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    };
    let config = LabellingConfig {
        spread_factor: 0.0,
        ..LabellingConfig::default()
    };
    let control = service
        .label_vocabulary(
            &scope,
            "topics",
            "positive-only",
            std::slice::from_ref(&positive),
            &config,
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(control.annotations, 1);

    // This is exactly the vector staged for doc-a's first chunk, so its negative cosine is one.
    let chunk_seed = "doc-a".bytes().map(u64::from).sum::<u64>() * 97 + 7;
    let negative = ConceptVector {
        uri: CONCEPT_A.into(),
        kind: ConceptVectorKind::NegativeExample,
        text: "explicit non-example".into(),
        vector: topic_vector(0, chunk_seed),
    };
    let suppressed = service
        .label_vocabulary(
            &scope,
            "topics",
            "with-negative",
            &[positive, negative],
            &config,
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(suppressed.annotations, 0);
}

#[test]
fn repeating_a_labelling_on_an_unchanged_index_keeps_it_and_a_change_relabels() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a", "doc-b"]);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let concepts = [concept_vector(CONCEPT_A, 0)];
    let scope = scope_of(&["doc-a", "doc-b"]);
    let run = |digest: &str| {
        service.label_vocabulary(
            &scope,
            "topics",
            digest,
            &concepts,
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
    };
    assert_eq!(run("digest-1").unwrap().generation, 1);
    let again = run("digest-1").unwrap();
    assert_eq!((again.generation, again.unchanged), (1, true));

    // The vocabulary changed: same documents, other input digest.
    let changed = run("digest-2").unwrap();
    assert_eq!((changed.generation, changed.unchanged), (2, false));

    // A document was added: the labelling covers it.
    stage_document(&catalog, "doc-c", 1, &[spec(0), spec(0)]);
    let scope = scope_of(&["doc-a", "doc-b", "doc-c"]);
    let grown = service
        .label_vocabulary(
            &scope,
            "topics",
            "digest-2",
            &concepts,
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!((grown.generation, grown.unchanged), (3, false));
}

#[test]
fn labelling_relabels_when_only_spread_factor_changes_with_same_request_digest() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a", "doc-b"]);
    let service = CorpusThemeService::new(catalog, identity());
    let concepts = [concept_vector(CONCEPT_A, 0)];
    let scope = scope_of(&["doc-a", "doc-b"]);

    for spread_factor in 3_u64..=9 {
        let outcome = service
            .label_vocabulary(
                &scope,
                "topics",
                "same-host-request-digest",
                &concepts,
                &LabellingConfig {
                    spread_factor: spread_factor as f32,
                    ..LabellingConfig::default()
                },
                &CancellationToken::new(),
            )
            .unwrap();
        assert_eq!(outcome.generation, spread_factor - 2);
        assert!(!outcome.unchanged);
    }

    let repeated = service
        .label_vocabulary(
            &scope,
            "topics",
            "same-host-request-digest",
            &concepts,
            &LabellingConfig {
                spread_factor: 9.0,
                ..LabellingConfig::default()
            },
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!((repeated.generation, repeated.unchanged), (7, true));
}

#[test]
fn filtered_labelling_still_publishes_the_complete_authorized_generation() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let documents = ALL_DOCS;
    let filtered = CorpusScope {
        facet_filters: vec![FacetFilter {
            key: "published_at".into(),
            op: FacetFilterOp::Gte,
            value: FacetFilterValue::Text("2024-01-01".into()),
        }],
        ..scope_of(&documents)
    };
    let concepts = [concept_vector(CONCEPT_A, 0), concept_vector(CONCEPT_B, 1)];

    let outcome = service
        .label_vocabulary(
            &filtered,
            "topics",
            "digest-1",
            &concepts,
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(outcome.chunks, 36);

    // A subsequent unfiltered analysis must retain labels outside the filtered population.
    let themes = service
        .analyze_vocabulary(
            &scope_of(&documents),
            "topics",
            &hierarchy(),
            &VocabularyThemeConfig::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(concept(&themes, CONCEPT_A).chunk_count, 9);
    assert_eq!(concept(&themes, CONCEPT_B).chunk_count, 9);
}

#[test]
fn labelling_refuses_bad_input_and_cancellation_without_publishing() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let good = [concept_vector(CONCEPT_A, 0)];
    let wrong_dimensions = [ConceptVector {
        uri: CONCEPT_A.into(),
        kind: ConceptVectorKind::PrefLabel,
        text: "wrong dimensions".into(),
        vector: vec![1.0, 0.0],
    }];
    let zero = [ConceptVector {
        uri: CONCEPT_A.into(),
        kind: ConceptVectorKind::PrefLabel,
        text: "zero".into(),
        vector: vec![0.0; DIMENSIONS],
    }];
    assert!(matches!(
        label(&service, "d", &[]),
        Err(CorpusThemeError::InvalidConfiguration)
    ));
    assert!(matches!(
        label(&service, "d", &zero),
        Err(CorpusThemeError::InvalidConfiguration)
    ));
    assert!(matches!(
        label(&service, "d", &wrong_dimensions),
        Err(CorpusThemeError::InvalidEmbeddings)
    ));
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(
        service.label_vocabulary(
            &scope_of(&ALL_DOCS),
            "topics",
            "d",
            &good,
            &LabellingConfig::default(),
            &cancelled,
        ),
        Err(CorpusThemeError::Cancelled)
    ));
    let empty = CorpusScope {
        source_ids: Vec::new(),
        ..scope_of(&ALL_DOCS)
    };
    assert!(matches!(
        service.label_vocabulary(
            &empty,
            "topics",
            "d",
            &good,
            &LabellingConfig::default(),
            &CancellationToken::new(),
        ),
        Err(CorpusThemeError::EmptyScope)
    ));
    // Nothing was published by any of the failures.
    let themes = vocabulary_themes(&service, &VocabularyThemeConfig::default()).unwrap();
    assert!(!themes.labelled);
}

#[test]
fn labelling_rejects_repeated_uri_over_total_and_per_concept_vector_bounds() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());

    // The total bound is checked before grouping, even when every vector has one URI.
    let over_total = vec![concept_vector(CONCEPT_A, 0); MAX_LABEL_VECTORS + 1];
    assert!(matches!(
        label(&service, "over-total", &over_total),
        Err(CorpusThemeError::InvalidConfiguration)
    ));

    // A smaller request still cannot give one concept an unbounded matching pass.
    let over_per_concept = vec![concept_vector(CONCEPT_A, 0); MAX_LABEL_VECTORS_PER_CONCEPT + 1];
    assert!(matches!(
        label(&service, "over-per-concept", &over_per_concept),
        Err(CorpusThemeError::InvalidConfiguration)
    ));

    let themes = vocabulary_themes(&service, &VocabularyThemeConfig::default()).unwrap();
    assert!(!themes.labelled);
}

#[test]
fn labelling_rejects_total_vector_bound_with_distinct_uris() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let per_concept = MAX_LABEL_VECTORS_PER_CONCEPT - 1;
    let concept_count = MAX_LABEL_VECTORS / per_concept + 1;
    let mut over_total = Vec::new();
    for concept in 0..concept_count {
        for _ in 0..per_concept {
            over_total.push(concept_vector(&format!("urn:concept:{concept}"), 0));
        }
    }
    assert!(concept_count <= MAX_LABEL_CONCEPTS);
    assert!(over_total.len() > MAX_LABEL_VECTORS);

    assert!(matches!(
        label(&service, "over-total-distinct-uris", &over_total),
        Err(CorpusThemeError::InvalidConfiguration)
    ));
    let themes = vocabulary_themes(&service, &VocabularyThemeConfig::default()).unwrap();
    assert!(!themes.labelled);
}

#[test]
fn the_concept_map_colours_matched_chunks_and_keeps_the_rest_as_grey_context() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    label(
        &service,
        "digest-1",
        &[
            concept_vector(CONCEPT_A, 0),
            concept_vector(CONCEPT_B, 1),
            concept_vector(CONCEPT_UNUSED, 6),
        ],
    )
    .unwrap();
    let themes = vocabulary_themes(&service, &VocabularyThemeConfig::default()).unwrap();

    // Every chunk fits the bounds, so nothing is thinned.
    assert!(!themes.map_sampled);
    assert_eq!(themes.map_points.len() as u64, themes.chunk_count);
    let count = |concept: Option<&str>| {
        themes
            .map_points
            .iter()
            .filter(|point| point.concept_uri.as_deref() == concept)
            .count()
    };
    assert_eq!(count(Some(CONCEPT_A)), 9);
    assert_eq!(count(Some(CONCEPT_B)), 9);
    assert_eq!(count(None) as u64, themes.unmatched_chunk_count);
    assert!(
        themes
            .map_points
            .iter()
            .all(|point| point.x.abs() <= 1.0 && point.y.abs() <= 1.0)
    );
    // Chunks of one concept sit together: their spread is smaller than the map.
    let mean = |concept: &str| {
        let points = themes
            .map_points
            .iter()
            .filter(|point| point.concept_uri.as_deref() == Some(concept))
            .collect::<Vec<_>>();
        let n = points.len() as f32;
        (
            points.iter().map(|p| p.x).sum::<f32>() / n,
            points.iter().map(|p| p.y).sum::<f32>() / n,
        )
    };
    let (a, b) = (mean(CONCEPT_A), mean(CONCEPT_B));
    assert!((a.0 - b.0).hypot(a.1 - b.1) > 0.1);
}

#[test]
fn facet_filters_limit_theme_population_before_ranking() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a", "doc-b", "doc-c"]);
    let service = CorpusThemeService::new(catalog, identity());
    let mut scope = scope_of(&["doc-a", "doc-b", "doc-c"]);
    scope.facet_filters = vec![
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
                    FacetFilterValue::Text("social".into()),
                ],
                exclude: vec![FacetFilterValue::Text("social".into())],
            },
        },
        FacetFilter {
            key: "views".into(),
            op: FacetFilterOp::Gte,
            value: FacetFilterValue::Number(100.0),
        },
    ];
    let themes = service
        .analyze(
            &scope,
            &CorpusThemeConfig {
                min_chunks: 2,
                min_themes: 1,
                max_themes: 1,
                min_theme_chunks: 1,
                ..CorpusThemeConfig::default()
            },
            &CancellationToken::new(),
        )
        .expect("filtered themes");

    assert_eq!(themes.chunk_count, 4);
    assert_eq!(themes.document_count, 1);
    assert!(
        themes
            .themes
            .iter()
            .flat_map(|theme| &theme.passages)
            .all(|passage| passage.source_id == "source-doc-b")
    );
}

/// Filters at the legacy start-at-1 boundary: the actual corpus and vocabulary
/// statements have three and five base parameters respectively.
fn sqlite_boundary_filters() -> Vec<FacetFilter> {
    fn selection(include: Vec<FacetFilterValue>, exclude: Vec<FacetFilterValue>) -> FacetFilter {
        FacetFilter {
            key: "source".into(),
            op: FacetFilterOp::In,
            value: FacetFilterValue::IncludeExclude { include, exclude },
        }
    }
    let numeric = || FacetFilterValue::Text("1".into());
    let mut filters = (0..12)
        .map(|_| selection(vec![numeric(); 256], vec![numeric(); 256]))
        .collect::<Vec<_>>();
    filters.extend((0..4).map(|_| selection(vec![numeric(); 100], Vec::new())));
    filters.push(selection(vec![numeric(); 4], Vec::new()));
    filters.push(selection(
        vec![numeric(), FacetFilterValue::Text("news".into())],
        Vec::new(),
    ));
    assert_eq!(
        crate::facet_filter::facet_sql("r", &filters, 1)
            .expect("the legacy validation boundary")
            .params
            .len(),
        crate::facet_filter::MAX_SQLITE_BIND_PARAMETERS - 1
    );
    assert!(crate::facet_filter::facet_sql("r", &filters, 4).is_err());
    assert!(crate::facet_filter::facet_sql("r", &filters, 6).is_err());
    filters
}

#[test]
fn oversized_facet_budget_is_rejected_before_theme_cache_lookup() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a"]);
    let service = CorpusThemeService::new(catalog, identity());
    let mut scope = scope_of(&["doc-a"]);
    scope.facet_filters = sqlite_boundary_filters();

    let error = service
        .theme_sources(&scope, None, "missing-run", 10, &CancellationToken::new())
        .expect_err("invalid filters must precede a stale-cache result");
    assert!(matches!(error, CorpusThemeError::InvalidFacetFilter));
}

#[test]
fn oversized_facet_budget_is_rejected_before_labelling() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a"]);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let mut scope = scope_of(&["doc-a"]);
    scope.facet_filters = sqlite_boundary_filters();

    let result = service.label_vocabulary(
        &scope,
        "topics",
        "digest",
        &[concept_vector(CONCEPT_A, 0)],
        &LabellingConfig::default(),
        &CancellationToken::new(),
    );
    assert!(matches!(result, Err(CorpusThemeError::InvalidFacetFilter)));
    assert!(
        !catalog
            .vocabulary_is_labelled(TENANT, LIBRARY, "topics")
            .expect("labelling state")
    );
}

#[test]
fn oversized_facet_budget_is_rejected_before_empty_scope_return() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a"]);
    let service = CorpusThemeService::new(catalog, identity());
    let mut scope = scope_of(&["doc-a"]);
    scope.source_ids.clear();
    scope.facet_filters = sqlite_boundary_filters();

    let error = service
        .analyze_vocabulary(
            &scope,
            "topics",
            &hierarchy(),
            &VocabularyThemeConfig::default(),
            &CancellationToken::new(),
        )
        .expect_err("invalid filters must precede an empty-scope result");
    assert!(matches!(error, CorpusThemeError::InvalidFacetFilter));
}

#[test]
fn invalid_facet_filters_are_rejected_without_reading_chunks() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a"]);
    let service = CorpusThemeService::new(catalog, identity());
    let mut scope = scope_of(&["doc-a"]);
    scope.facet_filters.push(FacetFilter {
        key: String::new(),
        op: FacetFilterOp::Eq,
        value: FacetFilterValue::Text("news".into()),
    });
    assert!(
        service
            .analyze(
                &scope,
                &CorpusThemeConfig::default(),
                &CancellationToken::new(),
            )
            .is_err()
    );
}

#[test]
fn vocabulary_theme_filters_use_the_same_faceted_population() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a", "doc-b", "doc-c"]);
    annotate(
        &catalog,
        1,
        &[
            ("doc-a-g1-c0", CONCEPT_A, 0.9),
            ("doc-b-g1-c0", CONCEPT_A, 0.9),
            ("doc-c-g1-c0", CONCEPT_A, 0.9),
        ],
    );
    let service = CorpusThemeService::new(catalog, identity());
    let mut scope = scope_of(&["doc-a", "doc-b", "doc-c"]);
    scope.facet_filters = vec![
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
                    FacetFilterValue::Text("social".into()),
                ],
                exclude: vec![FacetFilterValue::Text("social".into())],
            },
        },
        FacetFilter {
            key: "views".into(),
            op: FacetFilterOp::Gte,
            value: FacetFilterValue::Number(100.0),
        },
    ];
    let themes = service
        .analyze_vocabulary(
            &scope,
            "topics",
            &hierarchy(),
            &VocabularyThemeConfig::default(),
            &CancellationToken::new(),
        )
        .expect("filtered vocabulary themes");

    assert_eq!(themes.chunk_count, 4);
    assert_eq!(themes.document_count, 1);
    assert_eq!(themes.matched_chunk_count, 1);
    assert_eq!(themes.matched_document_count, 1);
    assert!(
        concept(&themes, CONCEPT_A)
            .passages
            .iter()
            .all(|passage| { passage.passage.document_id == "doc-b" })
    );
}

#[test]
fn empty_membership_facet_returns_no_corpus_theme_population() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a"]);
    let service = CorpusThemeService::new(catalog, identity());
    let mut scope = scope_of(&["doc-a"]);
    scope.facet_filters = vec![FacetFilter {
        key: "source".into(),
        op: FacetFilterOp::In,
        value: FacetFilterValue::List(Vec::new()),
    }];

    assert!(matches!(
        service.analyze(
            &scope,
            &CorpusThemeConfig::default(),
            &CancellationToken::new(),
        ),
        Err(CorpusThemeError::EmptyScope)
    ));
}

#[test]
fn empty_membership_facet_returns_no_vocabulary_theme_population() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &["doc-a"]);
    let service = CorpusThemeService::new(catalog, identity());
    let mut scope = scope_of(&["doc-a"]);
    scope.facet_filters = vec![FacetFilter {
        key: "source".into(),
        op: FacetFilterOp::In,
        value: FacetFilterValue::List(Vec::new()),
    }];

    assert!(matches!(
        service.analyze_vocabulary(
            &scope,
            "topics",
            &hierarchy(),
            &VocabularyThemeConfig::default(),
            &CancellationToken::new(),
        ),
        Err(CorpusThemeError::EmptyScope)
    ));
}

#[test]
fn lexical_hidden_label_matches_without_vector_evidence_and_records_provenance() {
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let vector = ConceptVector {
        uri: CONCEPT_A.into(),
        kind: ConceptVectorKind::PrefLabel,
        text: "vector label".into(),
        vector: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    };
    let config = LabellingConfig {
        spread_factor: 0.0,
        min_score: 1.0,
        ..LabellingConfig::default()
    };
    let outcome = service
        .label_vocabulary_with_lexical(
            &scope_of(&["doc-a"]),
            "topics",
            "lexical-digest",
            &[vector],
            &[crate::vocabulary_labelling::ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "harbour".into(),
            }],
            &config,
            &CancellationToken::new(),
        )
        .expect("lexical hit labels the chunk");

    assert_eq!(outcome.annotations, 1);
    let annotations = catalog
        .active_concept_annotations(TENANT, LIBRARY, "topics")
        .expect("stored annotations");
    assert_eq!(annotations.len(), 1);
    let annotation = &annotations[0];
    assert_eq!(
        annotation.evidence_kind,
        crate::semantic_storage::ConceptEvidenceKind::Lexical
    );
    assert_eq!(annotation.best_label_text, "harbour");
    assert_eq!(annotation.score, 1.0);
    assert_eq!(annotation.confidence, annotation.score);
}

fn lexical_annotations_for_word(
    word: &'static str,
    label: &str,
    fuzzy_distance: u8,
) -> Vec<ConceptAnnotation> {
    let catalog = open_catalog();
    stage_document(
        &catalog,
        "doc-a",
        1,
        &[ChunkSpec {
            line: None,
            topic: 0,
            word,
            section: None,
            content: None,
        }],
    );
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let vector = ConceptVector {
        uri: CONCEPT_A.into(),
        kind: ConceptVectorKind::PrefLabel,
        text: "vector label".into(),
        vector: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    };
    let config = LabellingConfig {
        spread_factor: 0.0,
        min_score: 1.0,
        lexical_fuzzy_distance: fuzzy_distance,
        ..LabellingConfig::default()
    };
    service
        .label_vocabulary_with_lexical(
            &scope_of(&["doc-a"]),
            "topics",
            "lexical-word-digest",
            &[vector],
            &[crate::vocabulary_labelling::ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: label.into(),
            }],
            &config,
            &CancellationToken::new(),
        )
        .unwrap_or_else(|error| panic!("lexical labelling for {word:?}: {error:?}"));
    catalog
        .active_concept_annotations(TENANT, LIBRARY, "topics")
        .expect("stored annotations")
}

#[test]
fn lexical_scan_only_visits_authorized_sources() {
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    stage_document(
        &catalog,
        "doc-b",
        1,
        &[ChunkSpec {
            line: None,
            topic: 0,
            word: "harbour",
            section: None,
            content: None,
        }],
    );
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let vector = ConceptVector {
        uri: CONCEPT_A.into(),
        kind: ConceptVectorKind::PrefLabel,
        text: "vector label".into(),
        vector: vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    };
    let config = LabellingConfig {
        spread_factor: 0.0,
        min_score: 1.0,
        ..LabellingConfig::default()
    };
    service
        .label_vocabulary_with_lexical(
            &scope_of(&["doc-a"]),
            "topics",
            "authorized-lexical-digest",
            &[vector],
            &[crate::vocabulary_labelling::ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "harbour".into(),
            }],
            &config,
            &CancellationToken::new(),
        )
        .expect("authorized lexical labelling");

    let annotations = catalog
        .active_concept_annotations(TENANT, LIBRARY, "topics")
        .expect("stored annotations");
    assert_eq!(annotations.len(), 1);
    assert_eq!(annotations[0].record_id, "doc-a-g1-c0");
    assert_eq!(annotations[0].score, 1.0);
}

#[test]
fn lexical_label_beyond_4096_characters_is_verified_over_complete_chunk_text() {
    let word = Box::leak(format!("{} harbour", "x".repeat(5_000)).into_boxed_str());
    let annotations = lexical_annotations_for_word(word, "harbour", 0);
    assert_eq!(annotations.len(), 1);
    assert_eq!(annotations[0].best_label_text, "harbour");
}

#[test]
fn snapshot_labelling_preserves_prefix_eligibility_and_full_text_lexical_matching() {
    let content: &'static str = Box::leak(
        format!(
            "{}(1986). Kelly, J. Title one. (1987). Pittman, K. Title two. (1988). Rutter, M. Title three. zyxcal",
            "The harbour study describes enough ordinary prose for corpus analysis. ".repeat(150)
        )
        .into_boxed_str(),
    );
    let catalog = open_catalog();
    stage_document(
        &catalog,
        "doc-a",
        1,
        &[ChunkSpec {
            line: None,
            content: Some(content),
            ..spec(0)
        }],
    );
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let scope = scope_of(&["doc-a"]);
    assert_eq!(
        service.status(&scope).expect("legacy counts").chunk_count,
        1
    );

    let outcome = service
        .label_vocabulary_with_lexical(
            &scope,
            "topics",
            "prefix-eligibility-digest",
            &[],
            &[ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "zyxcal".into(),
            }],
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
        .expect("the prefix remains eligible and later text remains lexical evidence");
    assert_eq!(outcome.chunks, 1);
    assert_eq!(outcome.annotations, 1);
    let annotations = catalog
        .active_concept_annotations(TENANT, LIBRARY, "topics")
        .expect("stored annotations");
    assert_eq!(annotations[0].best_label_text, "zyxcal");
}

#[test]
fn lexical_matching_handles_accents_boundaries_and_symbols_without_fuzzy_fallback() {
    assert_eq!(lexical_annotations_for_word("CAFÉ", "cafe", 0).len(), 1);
    assert!(lexical_annotations_for_word("harbourfront", "harbour", 0).is_empty());
    assert!(lexical_annotations_for_word("harbour", "harbou", 0).is_empty());
    assert!(
        lexical_annotations_for_word("harbour", "harbou", 2).is_empty(),
        "the legacy fuzzy setting must not enable edit-distance matching"
    );
    assert_eq!(lexical_annotations_for_word("C++", "C++", 0).len(), 1);
    assert!(lexical_annotations_for_word("C", "C++", 0).is_empty());
    assert!(lexical_annotations_for_word("C++", "C", 0).is_empty());
    assert!(lexical_annotations_for_word("C#", "C", 0).is_empty());
    assert!(lexical_annotations_for_word("C", "C#", 0).is_empty());
    assert_eq!(
        lexical_annotations_for_word(
            "🕵️ coded signals in a sufficiently long prose passage",
            "🕵️",
            0,
        )
        .len(),
        1
    );
}

#[test]
fn vector_only_labelling_does_not_require_lexical_labels() {
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    let service = CorpusThemeService::new(catalog, identity());
    let vector = ConceptVector {
        uri: CONCEPT_A.into(),
        kind: ConceptVectorKind::PrefLabel,
        text: "vector label".into(),
        vector: vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    };
    service
        .label_vocabulary(
            &scope_of(&["doc-a"]),
            "topics",
            "vector-only-digest",
            &[vector],
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
        .expect("vector-only labelling");
}

#[test]
fn combined_vector_and_lexical_bounds_are_checked_before_scan() {
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    let service = CorpusThemeService::new(catalog, identity());
    let vectors = (0..MAX_LABEL_VECTORS_PER_CONCEPT)
        .map(|_| ConceptVector {
            uri: CONCEPT_A.into(),
            kind: ConceptVectorKind::PrefLabel,
            text: "vector label".into(),
            vector: vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        })
        .collect::<Vec<_>>();
    let error = service
        .label_vocabulary_with_lexical(
            &scope_of(&["doc-a"]),
            "topics",
            "combined-bound-digest",
            &vectors,
            &[crate::vocabulary_labelling::ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "hidden coded".into(),
            }],
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
        .expect_err("the combined per-concept bound must be enforced");
    assert!(matches!(error, CorpusThemeError::InvalidConfiguration));
}

#[test]
fn document_enumeration_observes_cancellation_between_rows() {
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    stage_document(&catalog, "doc-b", 1, &[spec(0)]);
    let reader = catalog.begin_read().expect("read snapshot");
    let mut checks = 0;
    let error = reader
        .corpus_documents_snapshot(&scope_of(&["doc-a", "doc-b"]), || {
            checks += 1;
            checks > 2
        })
        .expect_err("cancellation must interrupt document enumeration");
    assert!(matches!(
        error,
        crate::semantic_storage::StorageError::Cancelled
    ));
    assert_eq!(checks, 3, "the second row must be observed");
}

#[test]
fn cancellation_prevents_a_memo_early_return() {
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let concepts = [concept_vector(CONCEPT_A, 0)];
    service
        .label_vocabulary(
            &scope_of(&["doc-a"]),
            "topics",
            "memo-cancellation",
            &concepts,
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
        .expect("initial labelling");
    let cancellation = CancellationToken::new();
    let error = service
        .label_vocabulary_with_progress(
            &scope_of(&["doc-a"]),
            "topics",
            "memo-cancellation",
            &concepts,
            &LabellingConfig::default(),
            &cancellation,
            &|completed, _| {
                if completed == 0 {
                    cancellation.cancel();
                }
            },
        )
        .expect_err("cancellation must precede the unchanged return");
    assert!(matches!(error, CorpusThemeError::Cancelled));
}

#[test]
fn cancellation_after_the_final_memo_progress_callback_is_an_error() {
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    let service = CorpusThemeService::new(catalog, identity());
    let concepts = [concept_vector(CONCEPT_A, 0)];
    let scope = scope_of(&["doc-a"]);
    service
        .label_vocabulary(
            &scope,
            "topics",
            "memo-final-cancellation",
            &concepts,
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
        .expect("initial labelling");
    let cancellation = CancellationToken::new();
    let error = service
        .label_vocabulary_with_progress(
            &scope,
            "topics",
            "memo-final-cancellation",
            &concepts,
            &LabellingConfig::default(),
            &cancellation,
            &|completed, total| {
                if completed == total && total > 0 {
                    cancellation.cancel();
                }
            },
        )
        .expect_err("the final callback must be observed before the memo return");
    assert!(matches!(error, CorpusThemeError::Cancelled));
}

#[test]
fn cancellation_after_the_final_new_generation_progress_callback_is_an_error() {
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    let service = CorpusThemeService::new(catalog, identity());
    let cancellation = CancellationToken::new();
    let error = service
        .label_vocabulary_with_progress(
            &scope_of(&["doc-a"]),
            "topics",
            "new-final-cancellation",
            &[concept_vector(CONCEPT_A, 0)],
            &LabellingConfig::default(),
            &cancellation,
            &|completed, total| {
                if completed == total && total > 0 {
                    cancellation.cancel();
                }
            },
        )
        .expect_err("the final callback must be observed before the success return");
    assert!(matches!(error, CorpusThemeError::Cancelled));
}

#[test]
fn vector_and_lexical_evidence_fuses_with_the_maximum_score() {
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let vector = ConceptVector {
        uri: CONCEPT_A.into(),
        kind: ConceptVectorKind::PrefLabel,
        text: "vector label".into(),
        vector: vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    };
    let config = LabellingConfig {
        spread_factor: 0.0,
        min_score: 0.0,
        ..LabellingConfig::default()
    };
    service
        .label_vocabulary_with_lexical(
            &scope_of(&["doc-a"]),
            "topics",
            "fused-digest",
            &[vector],
            &[crate::vocabulary_labelling::ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "harbour".into(),
            }],
            &config,
            &CancellationToken::new(),
        )
        .expect("fused labelling");
    let annotations = catalog
        .active_concept_annotations(TENANT, LIBRARY, "topics")
        .expect("stored annotations");
    assert_eq!(annotations.len(), 1);
    let annotation = &annotations[0];
    assert_eq!(
        annotation.evidence_kind,
        crate::semantic_storage::ConceptEvidenceKind::Both
    );
    assert_eq!(annotation.score, 1.0);
    assert_eq!(annotation.confidence, 1.0);
    assert_eq!(annotation.best_label_text, "harbour");
    assert!(annotation.threshold > 0.0);
}

#[test]
fn negative_example_vetoes_an_otherwise_matching_lexical_hit() {
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let positive = ConceptVector {
        uri: CONCEPT_A.into(),
        kind: ConceptVectorKind::PrefLabel,
        text: "positive label".into(),
        vector: vec![0.8, 0.6, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    };
    let chunk_seed = "doc-a".bytes().map(u64::from).sum::<u64>() * 97 + 7;
    let negative = ConceptVector {
        uri: CONCEPT_A.into(),
        kind: ConceptVectorKind::NegativeExample,
        text: "explicit non-example".into(),
        vector: topic_vector(0, chunk_seed),
    };
    let outcome = service
        .label_vocabulary_with_lexical(
            &scope_of(&["doc-a"]),
            "topics",
            "negative-lexical-digest",
            &[positive, negative],
            &[crate::vocabulary_labelling::ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "harbour".into(),
            }],
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
        .expect("negative veto labelling");
    assert_eq!(outcome.annotations, 0);
}

fn lexical_only_annotations(
    word: &'static str,
    labels: &[ConceptLexicalLabel],
    fuzzy_distance: u8,
) -> Vec<ConceptAnnotation> {
    let catalog = open_catalog();
    stage_document(
        &catalog,
        "doc-a",
        1,
        &[ChunkSpec {
            line: None,
            topic: 0,
            word,
            section: None,
            content: None,
        }],
    );
    let service = CorpusThemeService::new(catalog.clone(), identity());
    service
        .label_vocabulary_with_lexical(
            &scope_of(&["doc-a"]),
            "topics",
            "lexical-only-digest",
            &[],
            labels,
            &LabellingConfig {
                lexical_fuzzy_distance: fuzzy_distance,
                ..LabellingConfig::default()
            },
            &CancellationToken::new(),
        )
        .expect("lexical-only labelling");
    catalog
        .active_concept_annotations(TENANT, LIBRARY, "topics")
        .expect("stored annotations")
}

#[test]
fn exact_and_accent_folded_only_lexical_evidence_reaches_annotations() {
    let exact = lexical_only_annotations(
        "harbour",
        &[ConceptLexicalLabel {
            uri: CONCEPT_A.into(),
            text: "harbour".into(),
        }],
        0,
    );
    assert_eq!(exact.len(), 1);
    assert_eq!(exact[0].score, 1.0);
    assert_eq!(
        exact[0].evidence_kind,
        crate::semantic_storage::ConceptEvidenceKind::Lexical
    );

    let accent = lexical_only_annotations(
        "CAFÉ",
        &[ConceptLexicalLabel {
            uri: CONCEPT_A.into(),
            text: "cafe".into(),
        }],
        0,
    );
    assert_eq!(accent.len(), 1);
    assert_eq!(accent[0].score, 0.9);
    assert_eq!(accent[0].best_label_text, "cafe");

    let near = lexical_only_annotations(
        "harbour",
        &[ConceptLexicalLabel {
            uri: CONCEPT_A.into(),
            text: "harbou".into(),
        }],
        2,
    );
    assert!(near.is_empty());
}

#[test]
fn lexical_relevance_order_is_not_label_or_document_order() {
    let annotations = lexical_only_annotations(
        "harbour",
        &[
            ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "harbou".into(),
            },
            ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "harbour".into(),
            },
        ],
        1,
    );
    assert_eq!(annotations.len(), 1);
    assert_eq!(annotations[0].best_label_text, "harbour");
    assert_eq!(annotations[0].score, 1.0);

    let accent = lexical_only_annotations(
        "CAFÉ",
        &[
            ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "cafe".into(),
            },
            ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "CAFÉ".into(),
            },
        ],
        0,
    );
    assert_eq!(accent[0].best_label_text, "CAFÉ");
    assert_eq!(accent[0].score, 1.0);
}

#[test]
fn every_authorized_lexical_hit_is_annotated_beyond_the_old_cap() {
    let catalog = open_catalog();
    let documents = (0..70)
        .map(|index| format!("doc-{index:02}"))
        .collect::<Vec<_>>();
    for document in &documents {
        stage_document(
            &catalog,
            document,
            1,
            &[ChunkSpec {
                line: None,
                topic: 0,
                word: "harbour",
                section: None,
                content: None,
            }],
        );
    }
    let document_refs = documents.iter().map(String::as_str).collect::<Vec<_>>();
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let outcome = service
        .label_vocabulary_with_lexical(
            &scope_of(&document_refs),
            "topics",
            "all-authorized-hits",
            &[],
            &[ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "harbour".into(),
            }],
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
        .expect("complete lexical generation");
    assert_eq!(outcome.annotations, 70);
    let annotations = catalog
        .active_concept_annotations(TENANT, LIBRARY, "topics")
        .expect("stored annotations");
    assert_eq!(annotations.len(), 70);
    assert!(annotations.iter().all(|annotation| annotation.score == 1.0));
}

#[test]
fn below_threshold_vector_cannot_supply_score_for_a_weaker_lexical_hit() {
    let catalog = open_catalog();
    for document in ["doc-a", "doc-b"] {
        stage_document(
            &catalog,
            document,
            1,
            &[ChunkSpec {
                line: None,
                topic: 0,
                word: "CAFÉ",
                section: None,
                content: None,
            }],
        );
    }
    let service = CorpusThemeService::new(catalog.clone(), identity());
    service
        .label_vocabulary_with_lexical(
            &scope_of(&["doc-a", "doc-b"]),
            "topics",
            "below-threshold-vector",
            &[concept_vector(CONCEPT_A, 0)],
            &[ConceptLexicalLabel {
                uri: CONCEPT_A.into(),
                text: "cafe".into(),
            }],
            &LabellingConfig {
                spread_factor: 0.0,
                min_score: 1.0,
                ..LabellingConfig::default()
            },
            &CancellationToken::new(),
        )
        .expect("accent-folded lexical generation");
    let annotations = catalog
        .active_concept_annotations(TENANT, LIBRARY, "topics")
        .expect("stored annotations");
    assert_eq!(annotations.len(), 2);
    let first = annotations
        .iter()
        .find(|annotation| annotation.record_id == "doc-a-g1-c0")
        .expect("first hit");
    let second = annotations
        .iter()
        .find(|annotation| annotation.record_id == "doc-b-g1-c0")
        .expect("second hit");
    assert_eq!(first.score, 0.9);
    assert_eq!(second.score, 0.9);
    for annotation in [first, second] {
        assert_eq!(annotation.best_label_text, "cafe");
        assert_eq!(
            annotation.evidence_kind,
            crate::semantic_storage::ConceptEvidenceKind::Lexical
        );
    }
}

#[test]
fn only_new_text_is_compared_and_a_restart_labels_nothing_again() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let concepts = [concept_vector(CONCEPT_A, 0), concept_vector(CONCEPT_B, 1)];
    let scope = scope_of(&ALL_DOCS);
    let label = |service: &CorpusThemeService, scope: &CorpusScope, digest: &str| {
        service
            .label_vocabulary(
                scope,
                "topics",
                digest,
                &concepts,
                &LabellingConfig::default(),
                &CancellationToken::new(),
            )
            .unwrap()
    };
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let first = label(&service, &scope, "digest-1");
    assert!(first.labelled > 0);

    // A new service stands for a restarted worker.
    let restarted = CorpusThemeService::new(catalog.clone(), identity());
    let again = label(&restarted, &scope, "digest-1");
    assert!(again.unchanged);
    assert_eq!((again.labelled, again.generation), (0, first.generation));

    // Appending text labels the appended text only, although every chunk gets a new identity.
    let feed = |texts: &[&'static str]| {
        texts
            .iter()
            .map(|text| ChunkSpec {
                content: Some(text),
                ..spec(0)
            })
            .collect::<Vec<_>>()
    };
    stage_document(
        &catalog,
        "doc-a",
        2,
        &feed(&[
            "harbour harbour notes of the first appended record",
            "harbour harbour notes of the second appended record",
        ]),
    );
    assert_eq!(label(&restarted, &scope, "digest-1").labelled, 2);
    stage_document(
        &catalog,
        "doc-a",
        3,
        &feed(&[
            "harbour harbour notes of the first appended record",
            "harbour harbour notes of the second appended record",
            "harbour harbour notes of the third appended record",
        ]),
    );
    let appended = label(&restarted, &scope, "digest-1");
    assert_eq!((appended.unchanged, appended.labelled), (false, 1));

    // Changed concepts compare everything again.
    let changed = label(&restarted, &scope, "digest-2");
    assert_eq!(changed.labelled, changed.chunks);
}

#[test]
fn a_narrower_scope_adds_to_the_labels_instead_of_replacing_them() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let concepts = [concept_vector(CONCEPT_A, 0), concept_vector(CONCEPT_B, 1)];
    label(&service, "digest-1", &concepts).unwrap();
    let before = vocabulary_themes(&service, &VocabularyThemeConfig::default())
        .unwrap()
        .matched_chunk_count;
    service
        .label_vocabulary(
            &scope_of(&["doc-a"]),
            "topics",
            "digest-1",
            &concepts,
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    let after = vocabulary_themes(&service, &VocabularyThemeConfig::default())
        .unwrap()
        .matched_chunk_count;
    assert_eq!(after, before);

    // Changed concepts relabel everything labelled before, not only the scope asked for.
    let changed = service
        .label_vocabulary(
            &scope_of(&["doc-a"]),
            "topics",
            "digest-2",
            &concepts,
            &LabellingConfig::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    assert!(changed.chunks > 4, "relabelled {}", changed.chunks);
    let relabelled = vocabulary_themes(&service, &VocabularyThemeConfig::default())
        .unwrap()
        .matched_chunk_count;
    assert_eq!(relabelled, before);
}

#[test]
fn a_record_with_three_matching_chunks_is_one_row_that_says_why() {
    use crate::concept_records::{ConceptRecordsQuery, RecordKey, RecordNarrowing, RecordSort};

    let catalog = open_catalog();
    let one_record = |topic| ChunkSpec {
        line: Some(1),
        ..spec(topic)
    };
    stage_document(
        &catalog,
        "doc-a",
        1,
        &[one_record(0), one_record(0), one_record(0), one_record(1)],
    );
    stage_document(&catalog, "doc-b", 1, &[spec(0), spec(1), spec(1), spec(1)]);
    let service = CorpusThemeService::new(catalog, identity());
    let concepts = [concept_vector(CONCEPT_A, 0), concept_vector(CONCEPT_B, 1)];
    let scope = scope_of(&["doc-a", "doc-b"]);
    service
        .label_vocabulary(
            &scope,
            "topics",
            "digest-1",
            &concepts,
            &LabellingConfig {
                spread_factor: 0.0,
                min_score: 0.9,
                ..LabellingConfig::default()
            },
            &CancellationToken::new(),
        )
        .unwrap();
    let query = ConceptRecordsQuery {
        narrow: RecordNarrowing::default(),
        concept_uri: CONCEPT_A.into(),
        sort: RecordSort::Count,
        record: None,
    };
    let listed = service
        .concept_records(&scope, "topics", &[], &query)
        .unwrap();
    assert_eq!(listed.total_records, 2);
    let first = &listed.records[0];
    assert_eq!(
        (
            first.key.document_id.as_str(),
            first.matching_chunks,
            first.total_chunks
        ),
        ("doc-a", 3, 4)
    );
    assert_eq!(first.passages.len(), 1);
    assert_eq!(
        first.passages[0].evidence.label,
        format!("{CONCEPT_A} label")
    );
    assert!(first.passages[0].evidence.score >= first.passages[0].evidence.threshold);

    let opened = service
        .concept_records(
            &scope,
            "topics",
            &[],
            &ConceptRecordsQuery {
                record: Some(RecordKey {
                    document_id: "doc-a".into(),
                    record_line: first.key.record_line,
                }),
                ..query
            },
        )
        .unwrap();
    assert_eq!(opened.records.len(), 1);
    let pinned = opened.records[0].passages[0].hit.passage.chunk_id.clone();
    let evidence = service
        .chunk_evidence(&scope, &pinned, Some(("topics", CONCEPT_A)))
        .unwrap()
        .unwrap();
    assert!(evidence.content.contains("harbour") && evidence.confidence.is_some());
    assert!(
        evidence
            .facets
            .iter()
            .any(|facet| facet.key == "published_at")
    );
    // A passage outside the authorized sources does not exist.
    assert_eq!(
        service
            .chunk_evidence(&scope_of(&["doc-b"]), &pinned, None)
            .unwrap(),
        None
    );
    let positions = opened.records[0]
        .passages
        .iter()
        .map(|passage| passage.hit.passage.source_position)
        .collect::<Vec<_>>();
    assert_eq!(positions, [0, 1, 2]);
}

#[test]
fn analysis_counts_concepts_by_time_source_and_each_other() {
    use std::collections::{BTreeMap, BTreeSet};

    use crate::concept_analysis::{ConceptAnalysisQuery, EXCLUDED_HASH_CHARS, TimeBucket};
    use crate::concept_records::{ConceptRecordsQuery, RecordNarrowing, RecordSort};

    let catalog = open_catalog();
    let on_line = |topic, line| ChunkSpec {
        line: Some(line),
        ..spec(topic)
    };
    // Five old news records carrying both concepts, five newer social ones carrying neither,
    // and three newer news records carrying only the first.
    let both = (1..=5)
        .flat_map(|line| [on_line(0, line), on_line(1, line)])
        .collect::<Vec<_>>();
    stage_document(&catalog, "doc-a", 1, &both);
    stage_document(&catalog, "doc-b", 1, &[spec(0), spec(0), spec(0)]);
    stage_document(
        &catalog,
        "doc-c",
        1,
        &[spec(2), spec(2), spec(2), spec(2), spec(2)],
    );
    let service = CorpusThemeService::new(catalog, identity());
    let concepts = [concept_vector(CONCEPT_A, 0), concept_vector(CONCEPT_B, 1)];
    let scope = scope_of(&["doc-a", "doc-b", "doc-c"]);
    service
        .label_vocabulary(
            &scope,
            "topics",
            "digest-1",
            &concepts,
            &LabellingConfig {
                spread_factor: 0.0,
                min_score: 0.9,
                ..LabellingConfig::default()
            },
            &CancellationToken::new(),
        )
        .unwrap();
    let hierarchy = [CONCEPT_A, CONCEPT_B].map(|uri| VocabularyConceptNode {
        uri: uri.into(),
        broader: Vec::new(),
    });
    let analyse = |query: &ConceptAnalysisQuery| {
        service
            .concept_analysis(&scope, "topics", &hierarchy, query)
            .unwrap()
    };

    let found = analyse(&ConceptAnalysisQuery::default());
    assert_eq!(found.matching_records, 8);
    assert_eq!(found.bucket, TimeBucket::Week);
    assert_eq!(found.concepts[0].concept_uri, CONCEPT_A);
    assert_eq!(found.concepts[0].volume.records, 8);
    assert!((found.concepts[0].volume.weight - 1_525.0).abs() < f64::EPSILON);
    assert_eq!(found.timeline.len(), 3);
    assert_eq!(found.sources.len(), 1);
    assert_eq!(found.sources[0].source.as_deref(), Some("news"));
    assert_eq!(found.sources[0].total.records, 8);
    assert_eq!(found.numeric_keys, ["views"]);
    let pair = &found.pairs[0];
    assert_eq!(
        (pair.first.as_str(), pair.second.as_str(), pair.records),
        (CONCEPT_A, CONCEPT_B, 5)
    );
    assert!((pair.lift - 13.0 / 8.0).abs() < 1e-9);

    let recent = analyse(&ConceptAnalysisQuery {
        period: Some((1_700_000_000_000, i64::MAX)),
        ..ConceptAnalysisQuery::default()
    });
    assert_eq!(recent.matching_records, 3);
    assert!(recent.pairs.is_empty());
    assert_eq!(recent.timeline.len(), 3, "the timeline keeps every period");

    // The cell and the edge a panel showed open the same records.
    let records = service
        .concept_records(
            &scope,
            "topics",
            &hierarchy,
            &ConceptRecordsQuery {
                concept_uri: CONCEPT_A.into(),
                sort: RecordSort::Reach,
                record: None,
                narrow: RecordNarrowing {
                    also: Some(CONCEPT_B.into()),
                    source: Some("news".into()),
                    ..RecordNarrowing::default()
                },
            },
        )
        .unwrap();
    assert_eq!(records.total_records, 5);

    let ruled_out = records.records[0].passages[0].hit.chunk_hash.clone();
    let after = analyse(&ConceptAnalysisQuery {
        excluded: BTreeMap::from([(
            CONCEPT_A.to_owned(),
            BTreeSet::from([ruled_out[..EXCLUDED_HASH_CHARS].to_owned()]),
        )]),
        ..ConceptAnalysisQuery::default()
    });
    assert_eq!(after.concepts[0].volume.records, 7);
}

#[test]
fn two_thousand_concepts_label_from_a_set_uploaded_in_parts() {
    use crate::concept_vector_sets::{ConceptVectorSet, VectorSetKey};
    let catalog = open_catalog();
    stage_document(&catalog, "doc-a", 1, &[spec(0)]);
    let service = CorpusThemeService::new(catalog.clone(), identity());
    let scope = scope_of(&["doc-a"]);
    let key = VectorSetKey {
        vocabulary_id: "topics".into(),
        digest: "large-digest".into(),
    };
    // Concept 0 matches the chunk; the other 1999 point elsewhere.
    let concepts = (0..2_000)
        .map(|index| ConceptVector {
            uri: format!("urn:concept:{index:04}"),
            kind: ConceptVectorKind::PrefLabel,
            text: format!("concept {index}"),
            vector: if index == 0 {
                vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
            } else {
                vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]
            },
        })
        .collect::<Vec<_>>();
    let config = LabellingConfig {
        spread_factor: 0.0,
        min_score: 0.5,
        ..LabellingConfig::default()
    };
    let label = || {
        service.label_vocabulary_with_lexical(
            &scope,
            "topics",
            &key.digest,
            &[],
            &[],
            &config,
            &CancellationToken::new(),
        )
    };
    // Nothing is stored yet, and half a set is not a set.
    assert!(label().is_err());
    let (first, second) = concepts.split_at(1_000);
    for (part, half) in [first, second].into_iter().enumerate() {
        assert!(!service.has_concept_vectors(&scope, &key).unwrap());
        let set = ConceptVectorSet {
            concepts: half.to_vec(),
            lexical_labels: Vec::new(),
        };
        service
            .store_concept_vectors(&scope, &key, u32::try_from(part).unwrap(), 2, &set)
            .unwrap();
    }
    assert!(service.has_concept_vectors(&scope, &key).unwrap());
    assert_eq!(label().unwrap().annotations, 1);
    catalog
        .remove_vocabulary_annotations(TENANT, LIBRARY, "topics")
        .unwrap();
    assert!(!service.has_concept_vectors(&scope, &key).unwrap());
}

#[test]
fn the_theme_a_vocabulary_does_not_cover_ranks_above_the_one_it_does() {
    let catalog = open_catalog();
    stage_corpus(&catalog, &ALL_DOCS);
    let service = CorpusThemeService::new(catalog, identity());
    let scope = scope_of(&ALL_DOCS);
    let themes = analyze(&service, &scope);
    let token = CancellationToken::new();
    // The vocabulary knows harbours only.
    let mut vector = vec![0.0; DIMENSIONS];
    vector[0] = 1.0;
    service
        .label_vocabulary(
            &scope,
            "topics",
            "gaps-digest",
            &[ConceptVector {
                uri: CONCEPT_A.into(),
                kind: ConceptVectorKind::PrefLabel,
                text: "harbour".into(),
                vector,
            }],
            &LabellingConfig {
                spread_factor: 0.0,
                min_score: 0.8,
                ..LabellingConfig::default()
            },
            &token,
        )
        .unwrap();

    let gaps = service
        .theme_gaps(&scope, "topics", &themes.fingerprint, &token)
        .unwrap();

    let harbour = theme_for(&themes, "harbour");
    assert_eq!(gaps.len(), themes.themes.len());
    let covered = gaps.last().unwrap();
    assert_eq!((covered.theme, covered.unmatched_count), (harbour, 0));
    let top = &gaps[0];
    assert_eq!(top.unmatched_count, top.chunk_count);
    assert!(!top.passages.is_empty() && !top.sources.is_empty());
    // Labelling made after the analysis leaves its passages where they were.
    assert!(
        service
            .theme_sources(&scope, Some(harbour), &themes.fingerprint, 10, &token)
            .is_ok()
    );
    assert!(matches!(
        service.theme_gaps(&scope, "topics", "another", &token),
        Err(CorpusThemeError::ThemesStale)
    ));
}
