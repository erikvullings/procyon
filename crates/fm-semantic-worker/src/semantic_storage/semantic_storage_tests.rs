use std::sync::{Arc, Barrier};

use tempfile::tempdir;

use super::*;
use crate::embedding::EmbeddingModelIdentity;

fn manifest() -> LibraryIndexManifest {
    LibraryIndexManifest {
        zvec_schema_version: 1,
        dimensions: 3,
        distance_metric: DistanceMetric::Cosine,
        model_revision: "model-sha256-abc".into(),
        tokenizer: "tokenizer-r1".into(),
        embedding_preprocessing: "unicode-default-case-fold/1".into(),
        converter_version: "plain/1".into(),
        chunker_version: "structural/2".into(),
        normalization: VectorNormalization::L2,
    }
}

fn key(input: &str) -> EmbeddingCacheKey {
    EmbeddingCacheKey::calculate(
        input,
        &EmbeddingModelIdentity {
            model_id: "model".into(),
            model_revision: "model-sha256-abc".into(),
            tokenizer: "tokenizer-r1".into(),
            dimensions: 3,
            max_input_tokens: 512,
        },
        "settings-r1",
        "structural/2",
    )
}

fn occurrence(id: &str, root: &str) -> Occurrence {
    Occurrence {
        occurrence_id: id.into(),
        source_id: format!("source-{id}"),
        root_id: root.into(),
        workspace_id: Some("workspace-a".into()),
        media_type: "text-plain".into(),
        modified_at_ms: 1_000,
        available: true,
        provenance: format!("page=1;occurrence={id}"),
    }
}

fn generation(
    tenant: &str,
    library: &str,
    document: &str,
    generation: u64,
    occurrences: Vec<Occurrence>,
    body: &str,
) -> StagedGeneration {
    let cache_key = key(body);
    let records = occurrences
        .iter()
        .map(|occurrence| StagedRecord {
            record_id: format!(
                "{tenant}-{library}-{document}-{generation}-{}",
                occurrence.occurrence_id
            ),
            occurrence_id: occurrence.occurrence_id.clone(),
            cache_key,
            vector: vec![0.6, 0.8, 0.0],
            record_kind: "chunk".into(),
            excerpt: "bounded evidence".into(),
            content: body.into(),
            token_count: 3,
            section_path: vec!["Section".into()],
            structural_role: "body".into(),
            record_line: None,
            facets: Vec::new(),
            provenance: r#"{"kind":"textLines","start_line":1,"end_line":2}"#.into(),
            source_position: 0,
            generated: false,
            concept_id: Some("concept-a".into()),
        })
        .collect();
    StagedGeneration {
        tenant_id: tenant.into(),
        library_id: library.into(),
        document_id: document.into(),
        content_hash: format!("hash-{generation}"),
        source_complete: true,
        pdf_image_skipped_pages: None,
        generation,
        occurrences,
        records,
    }
}

fn catalog() -> (tempfile::TempDir, SemanticCatalog) {
    let directory = tempdir().expect("temp directory");
    let catalog = SemanticCatalog::open(directory.path().join("catalog.sqlite")).expect("catalog");
    (directory, catalog)
}

#[test]
fn facet_diagnostics_use_generation_and_signature_without_job_binding_columns() {
    let (_directory, catalog) = catalog();
    let connection = catalog.connection().expect("catalog connection");
    let columns = |table: &str| {
        let mut statement = connection
            .prepare(&format!("PRAGMA table_info({table})"))
            .expect("table info");
        statement
            .query_map([], |row| row.get::<_, String>(1))
            .expect("column names")
            .collect::<Result<Vec<_>, _>>()
            .expect("column names")
    };
    assert_eq!(
        columns("jobs"),
        [
            "job_id",
            "tenant_id",
            "library_id",
            "document_id",
            "stage",
            "attempts",
            "detail",
            "completed",
            "total",
        ]
    );
    assert_eq!(
        columns("generation_facet_errors"),
        [
            "tenant_id",
            "library_id",
            "document_id",
            "generation",
            "ingest_signature",
            "key",
            "count",
        ]
    );
}

#[test]
fn jsonl_facets_and_record_lines_survive_catalog_restart() {
    let (directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .unwrap();
    let mut staged = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "body",
    );
    staged.records[0].record_line = Some(7);
    staged.records[0].facets = vec![
        (
            "published_at".to_owned(),
            fm_semantic_conversion::FacetValue::Date {
                unix_ms: 1_700_000_000_123,
                raw: "2023-11-14T22:13:20.123Z".to_owned(),
            },
        ),
        (
            "views".to_owned(),
            fm_semantic_conversion::FacetValue::Number(12.5),
        ),
        (
            "source".to_owned(),
            fm_semantic_conversion::FacetValue::Category("news 24".to_owned()),
        ),
    ];
    let record_id = staged.records[0].record_id.clone();
    catalog.stage_generation(&staged).unwrap();
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .unwrap();
    let reader = catalog.begin_read().unwrap();
    let filters = QueryFilters {
        tenant_id: "tenant-a".into(),
        ..QueryFilters::default()
    };
    let facets = reader.facets_for_record(&record_id, &filters).unwrap();
    assert_eq!(facets.len(), 3);
    assert!(facets.iter().all(|facet| facet.record_line == 7));
    assert!(facets.iter().any(|facet| {
        facet.key == "published_at"
            && facet.facet_type == fm_semantic_conversion::FacetType::Date
            && facet.value_num == Some(1_700_000_000_123_f64)
            && facet.value_text.as_deref() == Some("2023-11-14T22:13:20.123Z")
    }));
    assert!(facets.iter().any(|facet| {
        facet.key == "views"
            && facet.facet_type == fm_semantic_conversion::FacetType::Number
            && facet.value_num == Some(12.5)
    }));
    assert!(
        reader
            .facets_for_record(
                &record_id,
                &QueryFilters {
                    tenant_id: "tenant-b".into(),
                    ..QueryFilters::default()
                },
            )
            .unwrap()
            .is_empty()
    );
    drop(reader);
    drop(catalog);

    let reopened = SemanticCatalog::open(directory.path().join("catalog.sqlite")).unwrap();
    let reader = reopened.begin_read().unwrap();
    assert_eq!(
        reader.facets_for_record(&record_id, &filters).unwrap(),
        facets
    );
}

#[test]
fn media_revocation_preserves_pdf_text_and_retries_derived_cleanup_after_restart() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("semantic-media-revocation-tests")
        .join(format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("catalog.sqlite");
    let catalog = SemanticCatalog::open(&path).unwrap();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .unwrap();
    let mut image = occurrence("photo", "root-a");
    image.media_type = "image/png".into();
    let mut pdf = occurrence("pdf", "root-a");
    pdf.media_type = "application/pdf".into();
    let mut document = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![image, pdf],
        "body",
    );
    let image_id = document.records[0].record_id.clone();
    let pdf_text_id = document.records[1].record_id.clone();
    let mut page = document.records[1].clone();
    page.record_id = "pdf-page-image".into();
    page.record_kind = "pdf_image".into();
    document.records.push(page.clone());
    catalog.stage_generation(&document).unwrap();
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .unwrap();
    let pending = catalog.revoke_gemma_media(false, true, true).unwrap();
    assert_eq!(pending.len(), 2);
    assert!(pending.contains(&image_id));
    assert!(pending.contains(&page.record_id));
    assert!(!pending.contains(&pdf_text_id));
    drop(catalog);

    let restarted = SemanticCatalog::open(&path).unwrap();
    assert_eq!(
        restarted.revoke_gemma_media(false, true, true).unwrap(),
        pending
    );
    restarted.finish_gemma_media_cleanup(&pending).unwrap();
    assert!(
        restarted
            .revoke_gemma_media(false, true, true)
            .unwrap()
            .is_empty()
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn incompatible_manifest_requires_migration_before_open() {
    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let mut changed = manifest();
    changed.model_revision = "model-sha256-new".into();
    changed.dimensions = 4;

    assert!(matches!(
        catalog.register_library("tenant-a", "library-a", &changed),
        Err(StorageError::MigrationRequired {
            incompatible_fields
        }) if incompatible_fields == vec!["dimensions", "model_revision"]
    ));
}

#[test]
fn legacy_case_sensitive_manifest_requires_embedding_rebuild() {
    let current = manifest();
    let mut legacy_json = serde_json::to_value(&current).expect("serialize manifest");
    legacy_json
        .as_object_mut()
        .expect("manifest object")
        .remove("embedding_preprocessing");
    let legacy: LibraryIndexManifest =
        serde_json::from_value(legacy_json).expect("legacy manifest");
    assert_eq!(legacy.embedding_preprocessing, "preserve-case/1");

    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &legacy)
        .expect("legacy registration");
    assert!(matches!(
        catalog.register_library("tenant-a", "library-a", &current),
        Err(StorageError::MigrationRequired {
            incompatible_fields
        }) if incompatible_fields == vec!["embedding_preprocessing"]
    ));
}

#[test]
fn exposes_authoritative_records_for_a_derived_index_rebuild() {
    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let staged = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![
            occurrence("occurrence-b", "root-b"),
            occurrence("occurrence-a", "root-a"),
        ],
        "searchable structured content",
    );
    catalog.stage_generation(&staged).expect("stage");
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .expect("publish");
    let mut expected_ids = staged
        .records
        .iter()
        .map(|record| record.record_id.clone())
        .collect::<Vec<_>>();
    expected_ids.sort();

    let first = catalog
        .derived_index_record_batch(None, 1)
        .expect("load first rebuild page");

    assert_eq!(first.len(), 1);
    assert_eq!(first[0].record_id, expected_ids[0]);
    assert_eq!(first[0].content, "searchable structured content");
    assert_eq!(first[0].root_id, "root-a");
    assert_eq!(first[0].workspace_id.as_deref(), Some("workspace-a"));
    assert_eq!(first[0].concept_id.as_deref(), Some("concept-a"));
    assert_eq!(first[0].vector, vec![0.6, 0.8, 0.0]);
    let second = catalog
        .derived_index_record_batch(Some(&first[0].record_id), 1)
        .expect("load next rebuild page");
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].record_id, expected_ids[1]);
    assert!(first[0].record_id < second[0].record_id);
    assert!(
        catalog
            .derived_index_record_batch(Some(&second[0].record_id), 1)
            .expect("reach end of rebuild pages")
            .is_empty()
    );
    assert!(matches!(
        catalog.derived_index_record_batch(None, 0),
        Err(StorageError::InvalidLimit)
    ));
}

#[test]
fn changed_content_does_not_return_records_from_the_previous_document() {
    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let previous = generation(
        "tenant-a",
        "library-a",
        "document-old",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "previous content",
    );
    catalog.stage_generation(&previous).expect("stage previous");
    catalog
        .publish_generation("tenant-a", "library-a", "document-old", 1)
        .expect("publish previous");

    let current = generation(
        "tenant-a",
        "library-a",
        "document-current",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "current content",
    );
    catalog.stage_generation(&current).expect("stage current");
    catalog
        .publish_generation("tenant-a", "library-a", "document-current", 1)
        .expect("publish current");

    let candidates = previous
        .records
        .iter()
        .chain(&current.records)
        .map(|record| record.record_id.clone())
        .collect::<Vec<_>>();
    let reader = catalog.begin_read().expect("reader");
    let visible = reader
        .filter_visible_candidates(
            &candidates,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("filter current source evidence");

    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].document_id, "document-current");
    assert_eq!(visible[0].content, "current content");
    drop(reader);
    assert_eq!(
        catalog
            .reclaim_superseded()
            .expect("reclaim replaced content"),
        ReclaimStats {
            records: 1,
            vectors: 1,
            record_ids: vec![previous.records[0].record_id.clone()],
        }
    );
}

#[test]
fn replacing_one_shared_content_occurrence_keeps_the_other_occurrence() {
    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let shared = generation(
        "tenant-a",
        "library-a",
        "document-shared",
        1,
        vec![
            occurrence("occurrence-a", "root-a"),
            occurrence("occurrence-b", "root-b"),
        ],
        "shared content",
    );
    catalog.stage_generation(&shared).expect("stage shared");
    catalog
        .publish_generation("tenant-a", "library-a", "document-shared", 1)
        .expect("publish shared");

    let replacement = generation(
        "tenant-a",
        "library-a",
        "document-replacement",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "replacement content",
    );
    catalog
        .stage_generation(&replacement)
        .expect("stage replacement");
    catalog
        .publish_generation("tenant-a", "library-a", "document-replacement", 1)
        .expect("publish replacement");

    let reader = catalog.begin_read().expect("reader");
    let evidence = reader
        .filter_visible_candidates(
            &shared
                .records
                .iter()
                .chain(&replacement.records)
                .map(|record| record.record_id.clone())
                .collect::<Vec<_>>(),
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("filter shared and replacement evidence");
    assert_eq!(evidence.len(), 2);
    assert!(evidence.iter().any(|item| {
        item.occurrence_id == "occurrence-b" && item.document_id == "document-shared"
    }));
    drop(reader);
    assert_eq!(
        catalog.reclaim_superseded().expect("keep shared content"),
        ReclaimStats {
            records: 0,
            vectors: 0,
            record_ids: vec![],
        }
    );
}

#[test]
fn completes_only_a_schema_only_manifest_migration() {
    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let mut expected = manifest();
    expected.zvec_schema_version = 2;

    catalog
        .complete_zvec_schema_migration(&expected)
        .expect("complete migration");
    catalog
        .validate_registered_library_manifests(&expected)
        .expect("updated manifest");
    assert!(matches!(
        catalog.complete_zvec_schema_migration(&manifest()),
        Err(StorageError::MigrationRequired {
            incompatible_fields
        }) if incompatible_fields == vec!["zvec_schema_version"]
    ));

    let mut incompatible = expected.clone();
    incompatible.model_revision = "different-model".into();
    assert!(matches!(
        catalog.complete_zvec_schema_migration(&incompatible),
        Err(StorageError::MigrationRequired { .. })
    ));
}

#[test]
fn version_three_catalog_adds_complete_structural_chunk_columns() {
    let directory = tempdir().expect("temporary directory");
    let path = directory.path().join("catalog.sqlite");
    let connection = Connection::open(&path).expect("legacy catalog");
    connection
        .execute_batch(
            "CREATE TABLE catalog_meta (schema_version INTEGER NOT NULL);
             INSERT INTO catalog_meta VALUES (3);
             CREATE TABLE document_summaries (record_id TEXT PRIMARY KEY);
             CREATE TABLE records (
               record_id TEXT PRIMARY KEY,
               tenant_id TEXT NOT NULL,
               library_id TEXT NOT NULL,
               document_id TEXT NOT NULL,
               occurrence_id TEXT NOT NULL,
               generation INTEGER NOT NULL,
               cache_key BLOB NOT NULL,
               record_kind TEXT NOT NULL,
               excerpt TEXT NOT NULL,
               provenance TEXT NOT NULL,
               source_position INTEGER NOT NULL,
               generated INTEGER NOT NULL,
               concept_id TEXT
             );",
        )
        .expect("version three schema");
    drop(connection);

    SemanticCatalog::open(&path).expect("migrated catalog");
    let connection = Connection::open(path).expect("migrated database");
    let version: i64 = connection
        .query_row("SELECT schema_version FROM catalog_meta", [], |row| {
            row.get(0)
        })
        .expect("schema version");
    assert_eq!(version, CATALOG_SCHEMA_VERSION);
    let mut statement = connection
        .prepare("PRAGMA table_info(records)")
        .expect("record columns");
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))
        .expect("query columns")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect columns");
    for required in [
        "content",
        "token_count",
        "section_path_json",
        "structural_role",
    ] {
        assert!(columns.iter().any(|column| column == required));
    }
}

#[test]
fn legacy_annotation_json_is_snake_case_and_defaults_evidence_fields() {
    let payload = r#"{"record_id":"chunk-1","concept_uri":"urn:concept:a","confidence":0.75,"supporting_chunk_ids":["chunk-1"]}"#;
    let annotation: ConceptAnnotation = serde_json::from_str(payload).expect("legacy annotation");
    assert_eq!(annotation.record_id, "chunk-1");
    assert_eq!(annotation.concept_uri, "urn:concept:a");
    assert_eq!(annotation.confidence, 0.75);
    assert_eq!(annotation.score, 0.75);
    assert_eq!(annotation.evidence_kind, ConceptEvidenceKind::Vector);
    assert_eq!(annotation.best_label_text, "");
    assert_eq!(annotation.threshold, 0.0);

    let generation_payload = format!(
        r#"{{"tenant_id":"tenant-a","library_id":"library-a","vocabulary_id":"topics","generation":1,"annotations":[{payload}]}}"#
    );
    let generation: ConceptAnnotationGeneration =
        serde_json::from_str(&generation_payload).expect("legacy generation");
    assert_eq!(generation.annotations, vec![annotation]);
    let encoded = serde_json::to_value(generation).expect("encode generation");
    assert!(encoded["annotations"][0].get("record_id").is_some());
    assert!(encoded["annotations"][0].get("recordId").is_none());
    assert_eq!(encoded["annotations"][0]["evidence_kind"], "vector");
    assert_eq!(encoded["annotations"][0]["score"], 0.75);

    let camel_with_zero: ConceptAnnotationGeneration = serde_json::from_str(
        r#"{
            "tenantId":"tenant-a","libraryId":"library-a","vocabularyId":"topics","generation":2,
            "annotations":[{
                "recordId":"chunk-1","conceptUri":"urn:concept:a","confidence":0.0,
                "supportingChunkIds":["chunk-1"],"evidenceKind":"lexical",
                "bestLabelText":"coded","score":0.0,"threshold":0.0
            }]
        }"#,
    )
    .expect("camelCase generation with an explicit zero score");
    assert_eq!(camel_with_zero.tenant_id, "tenant-a");
    assert_eq!(camel_with_zero.annotations[0].score, 0.0);
    assert_eq!(
        camel_with_zero.annotations[0].evidence_kind,
        ConceptEvidenceKind::Lexical
    );
}

#[test]
fn schema_v12_adds_analyst_decisions_on_open() {
    let (directory, catalog) = catalog();
    let path = directory.path().join("catalog.sqlite");
    drop(catalog);
    let connection = Connection::open(&path).expect("schema 12 fixture");
    connection
        .execute_batch(
            "DROP TABLE analyst_decisions;
             UPDATE catalog_meta SET schema_version = 12;",
        )
        .expect("mark schema 12");
    drop(connection);

    let catalog = SemanticCatalog::open(path).expect("migrate schema 13");
    let connection = catalog.connection().expect("catalog connection");
    let version: i64 = connection
        .query_row("SELECT schema_version FROM catalog_meta", [], |row| {
            row.get(0)
        })
        .expect("schema version");
    assert_eq!(version, CATALOG_SCHEMA_VERSION);
    let tables: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'table' AND name = 'analyst_decisions'",
            [],
            |row| row.get(0),
        )
        .expect("decision table");
    assert_eq!(tables, 1);
}

#[test]
fn schema_v12_backfill_preserves_zero_and_nonzero_scores_across_reopens() {
    let (directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let staged = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "machine learning",
    );
    let record_id = staged.records[0].record_id.clone();
    catalog.stage_generation(&staged).expect("stage source");
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .expect("publish source");
    let annotation = |concept_uri: &str, confidence: f32| ConceptAnnotation {
        record_id: record_id.clone(),
        concept_uri: concept_uri.into(),
        confidence,
        supporting_chunk_ids: vec![record_id.clone()],
        evidence_kind: ConceptEvidenceKind::Vector,
        best_label_text: concept_uri.into(),
        score: confidence,
        threshold: 0.2,
    };
    catalog
        .stage_concept_annotations(&ConceptAnnotationGeneration {
            tenant_id: "tenant-a".into(),
            library_id: "library-a".into(),
            vocabulary_id: "topics".into(),
            generation: 1,
            annotations: vec![annotation("urn:zero", 0.0), annotation("urn:nonzero", 0.8)],
        })
        .expect("stage annotations");
    catalog
        .publish_concept_annotations("tenant-a", "library-a", "topics", 1)
        .expect("publish annotations");
    drop(catalog);

    let path = directory.path().join("catalog.sqlite");
    let connection = Connection::open(&path).expect("raw legacy catalog");
    for column in ["evidence_kind", "best_label_text", "score", "threshold"] {
        connection
            .execute_batch(&format!(
                "ALTER TABLE concept_annotations DROP COLUMN {column}"
            ))
            .expect("remove phase C column");
    }
    connection
        .execute_batch("UPDATE catalog_meta SET schema_version = 11")
        .expect("mark legacy schema");
    drop(connection);

    let barrier = Arc::new(Barrier::new(2));
    let mut openers = Vec::new();
    for _ in 0..2 {
        let path = path.clone();
        let barrier = Arc::clone(&barrier);
        openers.push(std::thread::spawn(move || {
            barrier.wait();
            SemanticCatalog::open(path)
        }));
    }
    let migrated = openers
        .remove(0)
        .join()
        .expect("first concurrent opener")
        .expect("first schema v12 migration");
    let second = openers
        .remove(0)
        .join()
        .expect("second concurrent opener")
        .expect("second schema v12 migration");
    drop(second);
    let annotations = migrated
        .active_concept_annotations("tenant-a", "library-a", "topics")
        .expect("read migrated annotations");
    let score = |uri: &str| {
        annotations
            .iter()
            .find(|annotation| annotation.concept_uri == uri)
            .expect("annotation")
            .score
    };
    assert_eq!(score("urn:zero"), 0.0);
    assert_eq!(score("urn:nonzero"), 0.8);
    drop(migrated);

    let connection = Connection::open(&path).expect("raw migrated catalog");
    connection
        .execute_batch(
            "UPDATE concept_annotations SET score = CASE concept_uri
               WHEN 'urn:zero' THEN 0.65 ELSE 0.0 END",
        )
        .expect("set legitimate scores");
    drop(connection);
    let reopened = SemanticCatalog::open(&path).expect("reopen without backfill");
    let annotations = reopened
        .active_concept_annotations("tenant-a", "library-a", "topics")
        .expect("read reopened annotations");
    assert_eq!(
        annotations
            .iter()
            .find(|annotation| annotation.concept_uri == "urn:zero")
            .expect("zero annotation")
            .score,
        0.65
    );
    assert_eq!(
        annotations
            .iter()
            .find(|annotation| annotation.concept_uri == "urn:nonzero")
            .expect("nonzero annotation")
            .score,
        0.0
    );
}

#[test]
fn concept_labels_publish_atomically_and_drive_scoped_virtual_folders() {
    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let staged = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "machine learning",
    );
    let record_id = staged.records[0].record_id.clone();
    catalog.stage_generation(&staged).expect("stage source");
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .expect("publish source");

    let generation_one = ConceptAnnotationGeneration {
        tenant_id: "tenant-a".into(),
        library_id: "library-a".into(),
        vocabulary_id: "research-topics".into(),
        generation: 1,
        annotations: vec![ConceptAnnotation {
            record_id: record_id.clone(),
            concept_uri: "https://example.test/concepts/ml".into(),
            confidence: 0.97,
            supporting_chunk_ids: vec![record_id.clone()],
            evidence_kind: ConceptEvidenceKind::Vector,
            best_label_text: String::new(),
            score: 0.97,
            threshold: 0.2,
        }],
    };
    catalog
        .stage_concept_annotations(&generation_one)
        .expect("stage labels");
    let filters = QueryFilters {
        tenant_id: "tenant-a".into(),
        root_id: Some("root-a".into()),
        workspace_id: Some("workspace-a".into()),
        ..QueryFilters::default()
    };
    let selected = vec!["https://example.test/concepts/ml".into()];
    assert!(
        catalog
            .concept_folder_documents(&filters, "research-topics", &selected, 0, 50)
            .expect("query before publish")
            .is_empty()
    );
    catalog
        .publish_concept_annotations("tenant-a", "library-a", "research-topics", 1)
        .expect("publish labels");
    let visible = catalog
        .concept_folder_documents(&filters, "research-topics", &selected, 0, 50)
        .expect("query folder");
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0].document_id, "document-a");
    assert_eq!(visible[0].confidence, 0.97);
    assert_eq!(visible[0].supporting_chunk_ids, vec![record_id.clone()]);
    for unauthorized in [
        QueryFilters {
            tenant_id: "tenant-b".into(),
            ..filters.clone()
        },
        QueryFilters {
            root_id: Some("root-b".into()),
            ..filters.clone()
        },
        QueryFilters {
            workspace_id: Some("workspace-b".into()),
            ..filters.clone()
        },
    ] {
        assert!(
            catalog
                .concept_folder_documents(&unauthorized, "research-topics", &selected, 0, 50)
                .expect("isolated concept query")
                .is_empty()
        );
    }

    let generation_two = ConceptAnnotationGeneration {
        generation: 2,
        annotations: Vec::new(),
        ..generation_one
    };
    catalog
        .stage_concept_annotations(&generation_two)
        .expect("stage replacement");
    assert_eq!(
        catalog
            .concept_folder_documents(&filters, "research-topics", &selected, 0, 50)
            .expect("old labels remain visible")
            .len(),
        1
    );
    catalog
        .publish_concept_annotations("tenant-a", "library-a", "research-topics", 2)
        .expect("publish replacement");
    assert!(
        catalog
            .concept_folder_documents(&filters, "research-topics", &selected, 0, 50)
            .expect("replaced labels")
            .is_empty()
    );

    catalog
        .stage_concept_annotations(&ConceptAnnotationGeneration {
            tenant_id: "tenant-a".into(),
            library_id: "library-a".into(),
            vocabulary_id: "research-topics".into(),
            generation: 3,
            annotations: vec![ConceptAnnotation {
                record_id: record_id.clone(),
                concept_uri: "https://example.test/concepts/ml".into(),
                confidence: 0.96,
                supporting_chunk_ids: vec![record_id],
                evidence_kind: ConceptEvidenceKind::Vector,
                best_label_text: String::new(),
                score: 0.96,
                threshold: 0.2,
            }],
        })
        .expect("stage labels after threshold change");
    catalog
        .publish_concept_annotations("tenant-a", "library-a", "research-topics", 3)
        .expect("publish labels after threshold change");
    catalog
        .delete_occurrence("occurrence-a")
        .expect("exclude source occurrence");
    assert!(
        catalog
            .concept_folder_documents(&filters, "research-topics", &selected, 0, 50)
            .expect("query after source exclusion")
            .is_empty()
    );
}

#[test]
fn cache_is_shared_while_occurrences_remain_distinct() {
    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let staged = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![
            occurrence("occurrence-a", "root-a"),
            occurrence("occurrence-b", "root-b"),
        ],
        "shared body",
    );
    let shared_key = staged.records[0].cache_key;
    catalog.stage_generation(&staged).expect("stage");
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .expect("publish");

    assert_eq!(
        catalog.vector_reference_count(shared_key).expect("count"),
        Some(2)
    );
    let candidates = staged
        .records
        .iter()
        .map(|record| record.record_id.clone())
        .collect::<Vec<_>>();
    let evidence = catalog
        .begin_read()
        .expect("reader")
        .filter_visible_candidates(
            &candidates,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("evidence");
    assert_eq!(evidence.len(), 2);
    assert_ne!(evidence[0].occurrence_id, evidence[1].occurrence_id);

    let deleted = catalog
        .delete_occurrence("occurrence-a")
        .expect("delete occurrence");
    assert_eq!(
        deleted.record_ids,
        vec!["tenant-a-library-a-document-a-1-occurrence-a"]
    );
    assert_eq!(
        catalog.vector_reference_count(shared_key).expect("count"),
        Some(1)
    );
    let remaining = catalog
        .begin_read()
        .expect("reader")
        .filter_visible_candidates(
            &candidates,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("remaining evidence");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].occurrence_id, "occurrence-b");
}

#[test]
fn deleting_an_occurrence_preserves_unrelated_embedding_checkpoints() {
    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let checkpoint_key = key("unfinished document");
    catalog
        .cache_vectors(&[(checkpoint_key, vec![0.1, 0.2, 0.3])], 3)
        .expect("cache checkpoint");

    catalog
        .delete_occurrence("missing-occurrence")
        .expect("delete absent occurrence");

    assert_eq!(
        catalog
            .cached_vector(checkpoint_key)
            .expect("read checkpoint"),
        Some(vec![0.1, 0.2, 0.3])
    );
}

#[test]
fn ingestion_progress_survives_reopening_and_old_catalog_upgrade() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("catalog.sqlite");
    let catalog = SemanticCatalog::open(&path).unwrap();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .unwrap();
    let generation = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "legacy PDF text",
    );
    let record_id = generation.records[0].record_id.clone();
    catalog.stage_generation(&generation).unwrap();
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .unwrap();
    catalog
        .register_job("job-progress", "tenant-a", "library-a", "document-a")
        .unwrap();
    catalog
        .upsert_job_progress("job-progress", "embedding", 1, None, 3, 8)
        .unwrap();
    drop(catalog);
    let reopened = SemanticCatalog::open(&path).unwrap();
    let job = reopened.job("job-progress").unwrap().unwrap();
    assert_eq!((job.completed, job.total), (3, 8));
    drop(reopened);
    let rollback = Connection::open(&path).unwrap();
    assert_eq!(
        rollback
            .query_row("SELECT schema_version FROM catalog_meta", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        CATALOG_SCHEMA_VERSION,
        "the facet record line is part of the current catalog schema"
    );
    rollback
        .execute(
            "UPDATE jobs SET stage = 'paused', attempts = 1 WHERE job_id = 'job-progress'",
            [],
        )
        .unwrap();
    drop(rollback);

    let legacy = Connection::open(&path).unwrap();
    legacy
        .execute_batch(
            "ALTER TABLE jobs DROP COLUMN completed;
             ALTER TABLE jobs DROP COLUMN total;
             ALTER TABLE generations DROP COLUMN pdf_image_skipped_pages;
             ALTER TABLE generations DROP COLUMN ingest_signature;
             ALTER TABLE generations DROP COLUMN stat_signature;
             UPDATE catalog_meta SET schema_version = 7;",
        )
        .unwrap();
    drop(legacy);
    let upgraded = SemanticCatalog::open(&path).unwrap();
    let job = upgraded.job("job-progress").unwrap().unwrap();
    assert_eq!((job.completed, job.total), (0, 1));
    let evidence = upgraded
        .begin_read()
        .unwrap()
        .filter_visible_candidates(
            &[record_id],
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .unwrap();
    assert_eq!(evidence[0].pdf_image_skipped_pages, None);
    drop(upgraded);

    let facet_rollback = Connection::open(&path).unwrap();
    facet_rollback
        .execute_batch(
            "DROP TABLE generation_facet_errors;
             DROP TABLE job_facet_errors;
             DROP TABLE record_facets;
             ALTER TABLE records DROP COLUMN record_line;
             UPDATE catalog_meta SET schema_version = 10;",
        )
        .unwrap();
    let facet_tables: i64 = facet_rollback
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'table'
               AND name IN ('record_facets', 'job_facet_errors', 'generation_facet_errors')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(facet_tables, 0, "the schema-10 fixture drops facet tables");
    let mut statement = facet_rollback
        .prepare("PRAGMA table_info(records)")
        .unwrap();
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(
        !columns.iter().any(|column| column == "record_line"),
        "the schema-10 fixture drops the facet record line"
    );
    drop(statement);
    drop(facet_rollback);

    let facet_upgraded = SemanticCatalog::open(&path).unwrap();
    let connection = facet_upgraded.connection().unwrap();
    let version: i64 = connection
        .query_row("SELECT schema_version FROM catalog_meta", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(version, CATALOG_SCHEMA_VERSION);
    let facet_tables: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'table'
               AND name IN ('record_facets', 'job_facet_errors', 'generation_facet_errors')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(facet_tables, 3, "the schema-10 migration restores facets");
    let mut statement = connection.prepare("PRAGMA table_info(records)").unwrap();
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(
        columns.iter().any(|column| column == "record_line"),
        "the schema-10 migration restores the facet record line"
    );
}

#[test]
fn publication_is_old_or_new_and_reclamation_waits_for_readers() {
    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let old = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "old body",
    );
    let new = generation(
        "tenant-a",
        "library-a",
        "document-a",
        2,
        vec![occurrence("occurrence-a", "root-a")],
        "new body",
    );
    catalog.stage_generation(&old).expect("stage old");
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .expect("publish old");
    catalog.stage_generation(&new).expect("stage new");
    let candidates = vec![
        old.records[0].record_id.clone(),
        new.records[0].record_id.clone(),
    ];
    let filters = QueryFilters {
        tenant_id: "tenant-a".into(),
        ..QueryFilters::default()
    };

    let snapshot_reader = catalog.begin_read().expect("snapshot reader");
    let before = snapshot_reader
        .filter_visible_candidates(&candidates, &filters)
        .expect("before");
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].generation, 1);

    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 2)
        .expect("publish new");
    let during = snapshot_reader
        .filter_visible_candidates(&candidates, &filters)
        .expect("snapshot remains stable");
    assert_eq!(during.len(), 1);
    assert_eq!(during[0].generation, 1);
    let reader = catalog.begin_read().expect("reader");
    let after = reader
        .filter_visible_candidates(&candidates, &filters)
        .expect("after");
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].generation, 2);
    assert!(matches!(
        catalog.reclaim_superseded(),
        Err(StorageError::ReadersActive)
    ));
    drop(reader);
    drop(snapshot_reader);
    assert_eq!(
        catalog.reclaim_superseded().expect("reclaim"),
        ReclaimStats {
            records: 1,
            vectors: 1,
            record_ids: vec![old.records[0].record_id.clone()],
        }
    );
}

#[test]
fn structured_filters_and_tenant_boundary_are_authoritative() {
    let (_directory, catalog) = catalog();
    for tenant in ["tenant-a", "tenant-b"] {
        catalog
            .register_library(tenant, "library-a", &manifest())
            .expect("register");
    }
    let tenant_a = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "same body",
    );
    let tenant_b = generation(
        "tenant-b",
        "library-a",
        "document-b",
        1,
        vec![occurrence("occurrence-b", "root-b")],
        "same body",
    );
    for staged in [&tenant_a, &tenant_b] {
        catalog.stage_generation(staged).expect("stage");
        catalog
            .publish_generation(
                &staged.tenant_id,
                &staged.library_id,
                &staged.document_id,
                staged.generation,
            )
            .expect("publish");
    }
    let candidates = vec![
        tenant_a.records[0].record_id.clone(),
        tenant_b.records[0].record_id.clone(),
    ];
    let evidence = catalog
        .begin_read()
        .expect("reader")
        .filter_visible_candidates(
            &candidates,
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                root_id: Some("root-a".into()),
                workspace_id: Some("workspace-a".into()),
                media_type: Some("text-plain".into()),
                modified_from_ms: Some(999),
                modified_to_ms: Some(1_001),
                concept_id: Some("concept-a".into()),
                generation: Some(1),
                ..QueryFilters::default()
            },
        )
        .expect("evidence");
    assert_eq!(evidence.len(), 1);
    assert_eq!(evidence[0].document_id, "document-a");
}

#[test]
fn staging_and_jobs_survive_abnormal_worker_restart() {
    let (directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let staged = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "body",
    );
    catalog.stage_generation(&staged).expect("stage");
    catalog
        .upsert_job("job-a", "embedding", 2, Some("resume-token"))
        .expect("job");
    drop(catalog);

    let reopened = SemanticCatalog::open(directory.path().join("catalog.sqlite")).expect("reopen");
    let invisible = reopened
        .begin_read()
        .expect("reader")
        .filter_visible_candidates(
            &[staged.records[0].record_id.clone()],
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("visibility");
    assert!(invisible.is_empty());
    reopened
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .expect("publish recovered stage");
    assert_eq!(
        reopened
            .begin_read()
            .expect("reader")
            .filter_visible_candidates(
                &[staged.records[0].record_id.clone()],
                &QueryFilters {
                    tenant_id: "tenant-a".into(),
                    ..QueryFilters::default()
                },
            )
            .expect("visibility")
            .len(),
        1
    );
}

#[test]
fn summary_selection_reads_complete_source_chunks_and_existing_vectors() {
    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let staged = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "complete source content",
    );
    catalog.stage_generation(&staged).expect("stage");
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .expect("publish");

    let source = catalog
        .summary_source_chunks("tenant-a", "library-a", "document-a")
        .expect("summary source");

    assert_eq!(source.content_hash, "hash-1");
    assert_eq!(source.generation, 1);
    assert!(source.source_complete);
    assert_eq!(source.occurrence_id, "occurrence-a");
    assert_eq!(source.chunks.len(), 1);
    assert_eq!(source.chunks[0].content, "complete source content");
    assert_eq!(source.chunks[0].vector, vec![0.6, 0.8, 0.0]);
    assert_eq!(source.chunks[0].section_path, ["Section"]);
}

#[test]
fn partial_source_is_not_attested_as_complete_for_summary() {
    let (_directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let mut staged = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "visible source fragment",
    );
    staged.source_complete = false;
    catalog.stage_generation(&staged).expect("stage");
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .expect("publish");
    assert!(
        !catalog
            .summary_source_chunks("tenant-a", "library-a", "document-a")
            .expect("summary source")
            .source_complete
    );
}

#[test]
fn generated_summary_retains_supporting_provenance_across_stale_rollover_and_deletion() {
    let (directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let first = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        "first body",
    );
    let supporting_id = first.records[0].record_id.clone();
    catalog.stage_generation(&first).expect("stage first");
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .expect("publish first");
    let summary = StoredDocumentSummary {
        record_id: "summary-document-a-v1".into(),
        source_generation: 1,
        source_content_hash: "hash-1".into(),
        profile_id: "profile-a".into(),
        model_id: "generation-model-a".into(),
        algorithm_version: "representative-kmeans/1".into(),
        prompt_version: "document-summary/1".into(),
        selection_fingerprint: "selection-a".into(),
        supporting_chunk_ids: vec![supporting_id],
        selection_chunk_ids: None,
        supporting_weights: vec![1.0],
        created_at_ms: 1_000,
        brief_text: "Brief.".into(),
        full_text: "Full summary.".into(),
        title: None,
        authors: vec![],
    };
    catalog
        .publish_summary(
            "tenant-a",
            "library-a",
            "document-a",
            &SummaryPublication {
                summary: summary.clone(),
                occurrence_id: "occurrence-a".into(),
                cache_key: key("Full summary."),
                vector: vec![0.0, 0.6, 0.8],
                provenance: r#"{"kind":"textLines","start_line":1,"end_line":2}"#.into(),
            },
        )
        .expect("publish summary");
    assert_eq!(
        catalog
            .document_summary("tenant-a", "library-a", "document-a")
            .expect("summary"),
        Some(summary.clone())
    );
    let legacy = Connection::open(directory.path().join("catalog.sqlite")).unwrap();
    legacy
        .execute_batch(
            "ALTER TABLE document_summaries DROP COLUMN title_json;
             ALTER TABLE document_summaries DROP COLUMN authors_json;
             ALTER TABLE document_summaries DROP COLUMN selection_chunk_ids_json;
             ALTER TABLE generations DROP COLUMN source_complete;
             ALTER TABLE generations DROP COLUMN pdf_image_skipped_pages;
             ALTER TABLE generations DROP COLUMN ingest_signature;
             ALTER TABLE generations DROP COLUMN stat_signature;
             UPDATE catalog_meta SET schema_version = 5;",
        )
        .unwrap();
    drop(legacy);
    let migrated = SemanticCatalog::open(directory.path().join("catalog.sqlite")).unwrap();
    assert_eq!(
        migrated
            .document_summary("tenant-a", "library-a", "document-a")
            .unwrap(),
        Some(summary.clone())
    );

    let second = generation(
        "tenant-a",
        "library-a",
        "document-a",
        2,
        vec![occurrence("occurrence-a", "root-a")],
        "Ada Lovelace",
    );
    catalog.stage_generation(&second).expect("stage second");
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 2)
        .expect("publish second");
    let visible = catalog
        .begin_read()
        .expect("reader")
        .filter_visible_candidates(
            std::slice::from_ref(&summary.record_id),
            &QueryFilters {
                tenant_id: "tenant-a".into(),
                ..QueryFilters::default()
            },
        )
        .expect("summary remains visible");
    assert_eq!(visible.len(), 1);
    assert!(visible[0].generated);
    assert_eq!(
        catalog
            .document_summary("tenant-a", "library-a", "document-a")
            .unwrap()
            .unwrap()
            .source_generation,
        1
    );

    let mut attributed = summary.clone();
    attributed.record_id = "summary-document-a-v2".into();
    attributed.source_generation = 2;
    attributed.source_content_hash = "hash-2".into();
    attributed.supporting_chunk_ids = vec![second.records[0].record_id.clone()];
    attributed.title = Some(SummaryAttribution {
        value: "Document title".into(),
        source: SummaryAttributionSource::Metadata,
        supporting_chunk_id: None,
        provenance: None,
        quote: None,
    });
    attributed.authors = vec![SummaryAttribution {
        value: "Ada Lovelace".into(),
        source: SummaryAttributionSource::Byline,
        supporting_chunk_id: Some(second.records[0].record_id.clone()),
        provenance: Some(second.records[0].provenance.clone()),
        quote: None,
    }];
    let publication = SummaryPublication {
        summary: attributed.clone(),
        occurrence_id: "occurrence-a".into(),
        cache_key: key("Full summary."),
        vector: vec![0.0, 0.6, 0.8],
        provenance: second.records[0].provenance.clone(),
    };
    let mut unsupported = publication.clone();
    unsupported.summary.authors[0].supporting_chunk_id = Some("missing".into());
    assert!(matches!(
        catalog.publish_summary("tenant-a", "library-a", "document-a", &unsupported),
        Err(StorageError::InvalidSummary)
    ));
    let mut invented = publication.clone();
    invented.summary.authors[0].value = " ".into();
    assert!(matches!(
        catalog.publish_summary("tenant-a", "library-a", "document-a", &invented),
        Err(StorageError::InvalidSummary)
    ));
    invented.summary.authors[0].value = "Invented Author".into();
    assert!(matches!(
        catalog.publish_summary("tenant-a", "library-a", "document-a", &invented),
        Err(StorageError::InvalidSummary)
    ));
    let mut extracted = publication.clone();
    extracted.summary.authors[0].source = SummaryAttributionSource::AiExtracted;
    assert!(matches!(
        catalog.publish_summary("tenant-a", "library-a", "document-a", &extracted),
        Err(StorageError::InvalidSummary)
    ));
    extracted.summary.authors[0].quote = Some("Invented Author".into());
    assert!(matches!(
        catalog.publish_summary("tenant-a", "library-a", "document-a", &extracted),
        Err(StorageError::InvalidSummary)
    ));
    extracted.summary.authors[0].quote = Some("Ada Lovelace".into());
    catalog
        .publish_summary("tenant-a", "library-a", "document-a", &extracted)
        .expect("publish supported AI extraction");
    assert_eq!(
        catalog
            .document_summary("tenant-a", "library-a", "document-a")
            .unwrap()
            .unwrap()
            .authors[0]
            .quote
            .as_deref(),
        Some("Ada Lovelace")
    );
    catalog
        .publish_summary("tenant-a", "library-a", "document-a", &publication)
        .expect("publish attributed summary");
    assert_eq!(
        catalog
            .document_summary("tenant-a", "library-a", "document-a")
            .unwrap(),
        Some(attributed)
    );

    catalog
        .delete_occurrence("occurrence-a")
        .expect("delete source occurrence");
    assert!(
        catalog
            .document_summary("tenant-a", "library-a", "document-a")
            .unwrap()
            .is_none()
    );
}

#[test]
fn index_choice_uses_measured_threshold() {
    assert_eq!(choose_index_kind(10_000, 10_000), VectorIndexKind::Flat);
    assert_eq!(choose_index_kind(10_001, 10_000), VectorIndexKind::Hnsw);
}

fn analyst_fixture() -> (
    tempfile::TempDir,
    SemanticCatalog,
    crate::corpus_theme_storage::CorpusScope,
    String,
    Vec<String>,
) {
    let (directory, catalog) = catalog();
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register");
    let body = format!("{}tail", "x".repeat(5_000));
    let mut staged = generation(
        "tenant-a",
        "library-a",
        "document-a",
        1,
        vec![occurrence("occurrence-a", "root-a")],
        &body,
    );
    staged.records[0].record_id = "chunk-1".into();
    for id in ["chunk-2", "chunk-3"] {
        let mut record = staged.records[0].clone();
        record.record_id = id.into();
        staged.records.push(record);
    }
    catalog.stage_generation(&staged).expect("stage source");
    catalog
        .publish_generation("tenant-a", "library-a", "document-a", 1)
        .expect("publish source");
    let annotations = |generation| ConceptAnnotationGeneration {
        tenant_id: "tenant-a".into(),
        library_id: "library-a".into(),
        vocabulary_id: "topics".into(),
        generation,
        annotations: ["chunk-1", "chunk-2", "chunk-3"]
            .into_iter()
            .enumerate()
            .map(|(index, record_id)| ConceptAnnotation {
                record_id: record_id.into(),
                concept_uri: if index < 2 {
                    "urn:concept:a".into()
                } else {
                    "urn:concept:b".into()
                },
                confidence: 0.9,
                supporting_chunk_ids: vec![record_id.into()],
                evidence_kind: ConceptEvidenceKind::Vector,
                best_label_text: String::new(),
                score: 0.9,
                threshold: 0.2,
            })
            .collect(),
    };
    catalog
        .stage_concept_annotations(&annotations(1))
        .expect("stage labels");
    catalog
        .publish_concept_annotations("tenant-a", "library-a", "topics", 1)
        .expect("publish labels");
    // Keep generation 2 staged so the test can publish a real relabelling after recording feedback.
    catalog
        .stage_concept_annotations(&annotations(2))
        .expect("stage replacement labels");
    let scope = crate::corpus_theme_storage::CorpusScope {
        tenant_id: "tenant-a".into(),
        library_id: "library-a".into(),
        source_ids: vec!["source-occurrence-a".into()],
        facet_filters: Vec::new(),
    };
    (
        directory,
        catalog,
        scope,
        body,
        vec!["chunk-1".into(), "chunk-2".into(), "chunk-3".into()],
    )
}

fn analyst_decision(
    scope: &crate::corpus_theme_storage::CorpusScope,
    concept: &str,
    record: &str,
    hash: &str,
    kind: AnalystDecisionKind,
    target: Option<&str>,
    at: i64,
) -> AnalystDecision {
    AnalystDecision {
        tenant_id: scope.tenant_id.clone(),
        library_id: scope.library_id.clone(),
        vocabulary_id: "topics".into(),
        concept_uri: concept.into(),
        record_id: record.into(),
        chunk_hash: hash.into(),
        decision: kind,
        target_concept_uri: target.map(str::to_owned),
        at_ms: at,
        note: None,
    }
}

#[test]
fn analyst_decisions_survive_relabelling_and_override_counts_and_views() {
    let (_directory, catalog, scope, body, records) = analyst_fixture();
    let hash = chunk_hash(&body);
    catalog
        .record_analyst_decision(
            &scope,
            &analyst_decision(
                &scope,
                "urn:concept:a",
                &records[0],
                &hash,
                AnalystDecisionKind::Reject,
                None,
                1,
            ),
        )
        .expect("reject first chunk");
    catalog
        .record_analyst_decision(
            &scope,
            &analyst_decision(
                &scope,
                "urn:concept:a",
                &records[1],
                &hash,
                AnalystDecisionKind::Reassign,
                Some("urn:concept:b"),
                2,
            ),
        )
        .expect("reassign second chunk");
    catalog
        .record_analyst_decision(
            &scope,
            &analyst_decision(
                &scope,
                "urn:concept:b",
                &records[2],
                &hash,
                AnalystDecisionKind::Confirm,
                None,
                3,
            ),
        )
        .expect("confirm third chunk");

    let mut hits = Vec::new();
    catalog
        .visit_concept_hits(&scope, "topics", 0.0, |hit| {
            hits.push(hit);
            true
        })
        .expect("visit overridden hits");
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|hit| hit.concept_uri == "urn:concept:b"));
    assert_eq!(hits[0].decision, Some(AnalystDecisionKind::Reassign));
    assert_eq!(hits[1].decision, Some(AnalystDecisionKind::Confirm));
    assert_eq!(hits[0].original_concept_uri, "urn:concept:a");
    assert_eq!(hits[1].original_concept_uri, "urn:concept:b");
    assert!(hits.iter().all(|hit| hit.chunk_hash == hash));
    assert!(hits.iter().all(|hit| hit.text.chars().count() == 4_096));
    assert_ne!(hash, chunk_hash(&body[..4_096]));

    let identity = EmbeddingModelIdentity {
        model_id: "model".into(),
        model_revision: "model-sha256-abc".into(),
        tokenizer: "tokenizer-sha256-abc".into(),
        dimensions: 3,
        max_input_tokens: 8_192,
    };
    let service = crate::corpus_themes::CorpusThemeService::new(catalog.clone(), identity);
    let hierarchy = vec![
        crate::vocabulary_themes::VocabularyConceptNode {
            uri: "urn:concept:a".into(),
            broader: Vec::new(),
        },
        crate::vocabulary_themes::VocabularyConceptNode {
            uri: "urn:concept:b".into(),
            broader: Vec::new(),
        },
    ];
    let analysed = service
        .analyze_vocabulary(
            &scope,
            "topics",
            &hierarchy,
            &crate::vocabulary_themes::VocabularyThemeConfig::default(),
            &tokio_util::sync::CancellationToken::new(),
        )
        .expect("analyse overrides");
    let concept_a = analysed
        .concepts
        .iter()
        .find(|concept| concept.concept_uri == "urn:concept:a")
        .expect("concept A");
    let concept_b = analysed
        .concepts
        .iter()
        .find(|concept| concept.concept_uri == "urn:concept:b")
        .expect("concept B");
    assert_eq!(concept_a.chunk_count, 0);
    assert_eq!(concept_b.own_chunk_count, 2);
    assert_eq!(analysed.matched_chunk_count, 2);
    assert_eq!(analysed.unmatched_chunk_count, 1);

    let active = catalog
        .active_concept_annotations("tenant-a", "library-a", "topics")
        .expect("active annotations");
    assert_eq!(active.len(), 2);
    assert!(
        active
            .iter()
            .all(|annotation| annotation.concept_uri == "urn:concept:b")
    );
    let selected_b = vec!["urn:concept:b".to_owned()];
    let filters = QueryFilters {
        tenant_id: "tenant-a".into(),
        library_id: Some("library-a".into()),
        ..QueryFilters::default()
    };
    let folder = catalog
        .concept_folder_documents(&filters, "topics", &selected_b, 0, 50)
        .expect("concept folder");
    assert_eq!(folder.len(), 1);
    assert_eq!(folder[0].supporting_chunk_ids.len(), 2);
    let selected_a = vec!["urn:concept:a".to_owned()];
    assert!(
        catalog
            .concept_folder_documents(&filters, "topics", &selected_a, 0, 50)
            .expect("rejected original concept")
            .is_empty()
    );

    // Publishing the already staged second generation must not delete any decision.
    catalog
        .publish_concept_annotations("tenant-a", "library-a", "topics", 2)
        .expect("publish relabelling");
    assert_eq!(
        catalog
            .analyst_decisions_for("tenant-a", "library-a", "topics", "urn:concept:a")
            .expect("decisions survive")
            .len(),
        2
    );
    let mut after = Vec::new();
    catalog
        .visit_concept_hits(&scope, "topics", 0.0, |hit| {
            after.push(hit);
            true
        })
        .expect("visit after relabelling");
    assert_eq!(after.len(), 2);
}

#[test]
fn analyst_decision_upsert_validation_and_verified_full_texts() {
    let (_directory, catalog, scope, body, records) = analyst_fixture();
    let hash = chunk_hash(&body);
    let confirm = analyst_decision(
        &scope,
        "urn:concept:a",
        &records[0],
        &hash,
        AnalystDecisionKind::Confirm,
        None,
        10,
    );
    let first = catalog
        .record_analyst_decision(&scope, &confirm)
        .expect("confirm");
    assert_eq!(first.decisions_for_concept, 1);
    let reject = analyst_decision(
        &scope,
        "urn:concept:a",
        &records[0],
        &hash,
        AnalystDecisionKind::Reject,
        None,
        11,
    );
    let latest = catalog
        .record_analyst_decision(&scope, &reject)
        .expect("replace with reject");
    assert_eq!(latest.decisions_for_concept, 1);
    assert_eq!(latest.decision.at_ms, 11);
    assert_eq!(
        catalog
            .analyst_decisions_for("tenant-a", "library-a", "topics", "urn:concept:a")
            .expect("decisions")
            .len(),
        1
    );

    let mut missing_target = analyst_decision(
        &scope,
        "urn:concept:a",
        &records[1],
        &hash,
        AnalystDecisionKind::Reassign,
        None,
        12,
    );
    assert!(matches!(
        catalog.record_analyst_decision(&scope, &missing_target),
        Err(StorageError::InvalidAnalystDecision)
    ));
    missing_target.target_concept_uri = Some("urn:concept:a".into());
    assert!(matches!(
        catalog.record_analyst_decision(&scope, &missing_target),
        Err(StorageError::InvalidAnalystDecision)
    ));
    let mut unexpected_target = confirm.clone();
    unexpected_target.target_concept_uri = Some("urn:concept:b".into());
    assert!(matches!(
        catalog.record_analyst_decision(&scope, &unexpected_target),
        Err(StorageError::InvalidAnalystDecision)
    ));
    let mut wrong_hash = confirm.clone();
    wrong_hash.chunk_hash = "0".repeat(64);
    assert!(matches!(
        catalog.record_analyst_decision(&scope, &wrong_hash),
        Err(StorageError::AnalystDecisionContentMismatch)
    ));
    let mut unknown_concept = confirm.clone();
    unknown_concept.concept_uri = "urn:concept:missing".into();
    assert!(matches!(
        catalog.record_analyst_decision(&scope, &unknown_concept),
        Err(StorageError::AnalystDecisionSourceNotFound)
    ));
    let mut invalid_record = confirm.clone();
    invalid_record.record_id = "chunk\u{000a}invalid".into();
    assert!(matches!(
        catalog.record_analyst_decision(&scope, &invalid_record),
        Err(StorageError::InvalidAnalystDecision)
    ));
    let mut negative_time = confirm.clone();
    negative_time.at_ms = -1;
    assert!(matches!(
        catalog.record_analyst_decision(&scope, &negative_time),
        Err(StorageError::InvalidAnalystDecision)
    ));
    let mut long_note = confirm.clone();
    long_note.note = Some("n".repeat(1_025));
    assert!(matches!(
        catalog.record_analyst_decision(&scope, &long_note),
        Err(StorageError::InvalidAnalystDecision)
    ));
    assert!(serde_json::from_str::<AnalystDecisionKind>("\"delete\"").is_err());

    let reassign = analyst_decision(
        &scope,
        "urn:concept:a",
        &records[1],
        &hash,
        AnalystDecisionKind::Reassign,
        Some("urn:concept:b"),
        13,
    );
    let reassigned = catalog
        .record_analyst_decision(&scope, &reassign)
        .expect("reassign");
    assert_eq!(reassigned.decisions_for_concept, 2);
    let confirmed = analyst_decision(
        &scope,
        "urn:concept:b",
        &records[2],
        &hash,
        AnalystDecisionKind::Confirm,
        None,
        14,
    );
    catalog
        .record_analyst_decision(&scope, &confirmed)
        .expect("confirm B");
    let positive = catalog
        .verified_analyst_texts(&scope, "topics", "urn:concept:b", 10)
        .expect("positive texts");
    assert_eq!(positive.len(), 1);
    assert_eq!(positive[0].content, body);
    assert_eq!(positive[0].decision, AnalystDecisionKind::Confirm);
    let negative = catalog
        .verified_analyst_texts(&scope, "topics", "urn:concept:a", 10)
        .expect("negative texts");
    assert_eq!(
        negative.len(),
        1,
        "Reassign is not positive or negative evidence"
    );
    assert_eq!(negative[0].decision, AnalystDecisionKind::Reject);
    assert_eq!(negative[0].content, body);
    assert_eq!(
        catalog
            .analyst_decisions_for("tenant-a", "library-a", "topics", "urn:concept:a")
            .expect("all kinds count")
            .len(),
        2
    );
}

#[test]
fn reassigned_annotation_merges_with_existing_target_concept() {
    let (_directory, catalog, scope, body, _) = analyst_fixture();
    let record_id = "chunk-1";
    let annotation = |concept_uri: &str, confidence: f32, supporting: &[&str]| ConceptAnnotation {
        record_id: record_id.into(),
        concept_uri: concept_uri.into(),
        confidence,
        supporting_chunk_ids: supporting.iter().map(|id| (*id).to_owned()).collect(),
        evidence_kind: ConceptEvidenceKind::Vector,
        best_label_text: String::new(),
        score: confidence,
        threshold: 0.2,
    };
    catalog
        .stage_concept_annotations(&ConceptAnnotationGeneration {
            tenant_id: "tenant-a".into(),
            library_id: "library-a".into(),
            vocabulary_id: "topics".into(),
            generation: 3,
            annotations: vec![
                annotation("urn:concept:a", 0.4, &["chunk-3", "chunk-1"]),
                annotation("urn:concept:b", 0.8, &["chunk-2", "chunk-1"]),
            ],
        })
        .expect("stage colliding annotations");
    catalog
        .publish_concept_annotations("tenant-a", "library-a", "topics", 3)
        .expect("publish colliding annotations");
    catalog
        .record_analyst_decision(
            &scope,
            &analyst_decision(
                &scope,
                "urn:concept:a",
                record_id,
                &chunk_hash(&body),
                AnalystDecisionKind::Reassign,
                Some("urn:concept:b"),
                1,
            ),
        )
        .expect("reassign to the existing target concept");

    let active = catalog
        .active_concept_annotations("tenant-a", "library-a", "topics")
        .expect("active annotations");
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].record_id, record_id);
    assert_eq!(active[0].concept_uri, "urn:concept:b");
    assert_eq!(active[0].confidence, 0.8);
    assert_eq!(
        active[0].supporting_chunk_ids,
        vec![
            "chunk-1".to_owned(),
            "chunk-2".to_owned(),
            "chunk-3".to_owned()
        ]
    );
}

#[test]
fn a_rejected_or_reassigned_label_no_longer_names_a_corpus_chunk() {
    let (_directory, catalog, scope, body, records) = analyst_fixture();
    let hash = chunk_hash(&body);
    for (record, kind, target) in [
        (&records[0], AnalystDecisionKind::Reject, None),
        (
            &records[1],
            AnalystDecisionKind::Reassign,
            Some("urn:concept:b"),
        ),
    ] {
        catalog
            .record_analyst_decision(
                &scope,
                &analyst_decision(&scope, "urn:concept:a", record, &hash, kind, target, 1),
            )
            .expect("decide");
    }

    let mut concepts = Vec::new();
    catalog
        .visit_corpus_chunks(&scope, |chunk| {
            concepts.push((chunk.chunk_id, chunk.concept_id));
            true
        })
        .expect("visit");
    concepts.sort();

    assert_ne!(concepts[0].1.as_deref(), Some("urn:concept:a"));
    assert_eq!(concepts[1].1.as_deref(), Some("urn:concept:b"));
    assert_eq!(concepts[2].1.as_deref(), Some("urn:concept:b"));
}

#[test]
fn review_samples_are_seeded_and_precision_uses_only_the_stored_cohort() {
    for (sampled_kind, other_kind, target) in [
        (
            AnalystDecisionKind::Confirm,
            AnalystDecisionKind::Reject,
            None,
        ),
        (
            AnalystDecisionKind::Reject,
            AnalystDecisionKind::Confirm,
            None,
        ),
        (
            AnalystDecisionKind::Reassign,
            AnalystDecisionKind::Confirm,
            Some("urn:concept:b"),
        ),
    ] {
        let (_directory, catalog, scope, body, records) = analyst_fixture();
        let hash = chunk_hash(&body);
        let first = catalog
            .review_concept_sample(&scope, "topics", "urn:concept:a", 1, Some(77))
            .expect("draw review sample");
        assert_eq!(first.seed, 77);
        assert_eq!(first.requested, 1);
        assert_eq!(first.drawn, 1);
        assert_eq!(first.eligible, 2);
        assert_eq!(first.passages.len(), 1);
        assert_eq!(first.precision, None);
        assert!(first.passages.iter().all(|passage| {
            passage.original_concept_uri == "urn:concept:a" && passage.decision.is_none()
        }));
        let repeated = catalog
            .review_concept_sample(&scope, "topics", "urn:concept:a", 1, Some(77))
            .expect("repeat review sample");
        assert_eq!(repeated, first);

        let sampled = &first.passages[0];
        let sampled_record = &sampled.passage.chunk_id;
        catalog
            .record_analyst_decision(
                &scope,
                &analyst_decision(
                    &scope,
                    "urn:concept:a",
                    sampled_record,
                    &sampled.chunk_hash,
                    sampled_kind,
                    target,
                    10,
                ),
            )
            .expect("decide sampled hit");
        let other_record = records
            .iter()
            .find(|record| record.as_str() != sampled_record.as_str())
            .expect("other concept-a hit");
        catalog
            .record_analyst_decision(
                &scope,
                &analyst_decision(
                    &scope,
                    "urn:concept:a",
                    other_record,
                    &hash,
                    other_kind,
                    None,
                    11,
                ),
            )
            .expect("decide non-cohort hit");

        let reviewed = catalog
            .review_concept_sample(&scope, "topics", "urn:concept:a", 1, Some(77))
            .expect("re-read reviewed cohort");
        assert_eq!(reviewed.seed, first.seed);
        assert_eq!(reviewed.passages.len(), 1);
        let precision = reviewed.precision.as_ref().expect("reviewed precision");
        assert_eq!(precision.reviewed, 1);
        assert_eq!(
            precision.confirmed,
            u64::from(sampled_kind == AnalystDecisionKind::Confirm)
        );
        assert_eq!(
            precision.estimate,
            if sampled_kind == AnalystDecisionKind::Confirm {
                1.0
            } else {
                0.0
            }
        );
        assert!(reviewed.passages[0].decision == Some(sampled_kind));

        // Coming back later without a seed re-reads the stored cohort and its precision.
        let reopened = catalog
            .review_concept_sample(&scope, "topics", "urn:concept:a", 30, None)
            .expect("reopen stored cohort");
        assert_eq!(reopened, reviewed);
    }
}

#[test]
fn review_sample_without_a_seed_follows_the_latest_draw() {
    let (_directory, catalog, scope, _body, _records) = analyst_fixture();
    let review = |seed| {
        catalog
            .review_concept_sample(&scope, "topics", "urn:concept:a", 1, seed)
            .expect("review sample")
    };
    let drawn = review(None);
    assert_eq!(drawn.drawn, 1);
    assert_eq!(review(None), drawn);

    let redrawn = review(Some(drawn.seed.wrapping_add(1)));
    assert_eq!(redrawn.seed, drawn.seed.wrapping_add(1));
    assert_eq!(review(None), redrawn);
}

#[test]
fn review_sample_validation_and_schema_13_migration() {
    let (_directory, catalog, scope, _body, _records) = analyst_fixture();
    for size in [0, MAX_REVIEW_SAMPLE + 1] {
        assert!(matches!(
            catalog.review_concept_sample(&scope, "topics", "urn:concept:a", size, None),
            Err(StorageError::InvalidReviewSample)
        ));
    }
    for vocabulary in ["", "bad\nidentifier"] {
        assert!(matches!(
            catalog.review_concept_sample(&scope, vocabulary, "urn:concept:a", 1, None),
            Err(StorageError::InvalidReviewSample)
        ));
    }
    assert!(matches!(
        catalog.review_concept_sample(&scope, "topics", "", 1, None),
        Err(StorageError::InvalidReviewSample)
    ));
    drop(catalog);

    let directory = tempdir().expect("migration directory");
    let path = directory.path().join("catalog.sqlite");
    let catalog = SemanticCatalog::open(&path).expect("current catalog");
    drop(catalog);
    let connection = Connection::open(&path).expect("raw catalog");
    connection
        .execute_batch(
            "DROP TABLE analyst_review_samples;
             UPDATE catalog_meta SET schema_version = 13;",
        )
        .expect("schema-13 fixture");
    drop(connection);
    let migrated = SemanticCatalog::open(&path).expect("migrate schema 13");
    drop(migrated);
    let connection = Connection::open(path).expect("migrated catalog");
    let version = connection
        .query_row("SELECT schema_version FROM catalog_meta", [], |row| {
            row.get::<_, i64>(0)
        })
        .expect("schema version");
    assert_eq!(version, CATALOG_SCHEMA_VERSION);
    let table = connection
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'table' AND name = 'analyst_review_samples'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .expect("review table");
    assert_eq!(table, 1);
}
