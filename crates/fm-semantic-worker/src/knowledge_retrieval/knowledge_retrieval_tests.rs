//! Shared fixtures for knowledge retrieval tests.

use crate::embedding::EmbeddingCacheKey;
use crate::embedding::EmbeddingError;
use crate::embedding::EmbeddingModelIdentity;
use crate::embedding::VectorNormalization;
use crate::ingestion::EmbeddingProvider;
use crate::semantic_search::ScoredRecord;
use crate::semantic_search::SemanticCandidateIndex;
use crate::semantic_storage::DistanceMetric;
use crate::semantic_storage::LibraryIndexManifest;
use crate::semantic_storage::Occurrence;
use crate::semantic_storage::QueryFilters;
use crate::semantic_storage::SemanticCatalog;
use crate::semantic_storage::StagedGeneration;
use crate::semantic_storage::StagedRecord;
use fm_semantic_conversion::ChunkProvenance;
use fm_semantic_protocol::v1::QueryIntent;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use tempfile::tempdir;
use tokio_util::sync::CancellationToken;

use super::*;

pub(crate) struct FakeEmbedder {
    pub(crate) identity: EmbeddingModelIdentity,
    pub(crate) failure: Option<EmbeddingError>,
    pub(crate) calls: Mutex<usize>,
}

impl FakeEmbedder {
    pub(crate) fn working() -> Arc<Self> {
        Arc::new(Self {
            identity: identity(),
            failure: None,
            calls: Mutex::new(0),
        })
    }

    pub(crate) fn failing(failure: EmbeddingError) -> Arc<Self> {
        Arc::new(Self {
            identity: identity(),
            failure: Some(failure),
            calls: Mutex::new(0),
        })
    }
}

impl EmbeddingProvider for FakeEmbedder {
    fn identity(&self) -> &EmbeddingModelIdentity {
        &self.identity
    }

    fn embed(
        &self,
        inputs: &[String],
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        *self.calls.lock().unwrap() += 1;
        if cancellation.is_cancelled() {
            return Err(EmbeddingError::Cancelled);
        }
        match &self.failure {
            Some(EmbeddingError::Cancelled) => Err(EmbeddingError::Cancelled),
            Some(_) => Err(EmbeddingError::ModelIdentityMismatch),
            None => Ok(inputs.iter().map(|_| vec![0.0, 0.6, 0.8]).collect()),
        }
    }
}

#[derive(Default)]
pub(crate) struct FakeVectorIndex {
    pub(crate) results: Mutex<Vec<Vec<ScoredRecord>>>,
    pub(crate) failure: Option<String>,
}

impl FakeVectorIndex {
    pub(crate) fn returning(results: Vec<Vec<(&str, f32)>>) -> Arc<Self> {
        Arc::new(Self {
            results: Mutex::new(
                results
                    .into_iter()
                    .map(|batch| {
                        batch
                            .into_iter()
                            .map(|(record_id, score)| ScoredRecord {
                                record_id: record_id.into(),
                                score,
                            })
                            .collect()
                    })
                    .collect(),
            ),
            failure: None,
        })
    }
}

impl SemanticCandidateIndex for FakeVectorIndex {
    fn query(
        &self,
        _vector: &[f32],
        _limit: usize,
        _filters: &QueryFilters,
    ) -> Result<Vec<ScoredRecord>, String> {
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        let mut results = self.results.lock().unwrap();
        if results.is_empty() {
            return Ok(Vec::new());
        }
        Ok(results.remove(0))
    }
}

#[derive(Default)]
pub(crate) struct FakeFullTextIndex {
    pub(crate) results: Mutex<Vec<Vec<String>>>,
}

impl FakeFullTextIndex {
    pub(crate) fn returning(results: Vec<Vec<&str>>) -> Arc<Self> {
        Self::returning_owned(
            results
                .into_iter()
                .map(|batch| batch.into_iter().map(str::to_owned).collect())
                .collect(),
        )
    }

    pub(crate) fn returning_owned(results: Vec<Vec<String>>) -> Arc<Self> {
        Arc::new(Self {
            results: Mutex::new(results),
        })
    }
}

impl FullTextCandidateIndex for FakeFullTextIndex {
    fn query_full_text(
        &self,
        _text: &str,
        _limit: usize,
        _filters: &QueryFilters,
    ) -> Result<Vec<String>, String> {
        let mut results = self.results.lock().unwrap();
        if results.is_empty() {
            return Ok(Vec::new());
        }
        Ok(results.remove(0))
    }
}

pub(crate) fn identity() -> EmbeddingModelIdentity {
    EmbeddingModelIdentity {
        model_id: "embed-model".into(),
        model_revision: "embed-revision".into(),
        tokenizer: "tokenizer-revision".into(),
        dimensions: 3,
        max_input_tokens: 8_192,
    }
}

pub(crate) fn manifest() -> LibraryIndexManifest {
    LibraryIndexManifest {
        zvec_schema_version: 2,
        dimensions: 3,
        distance_metric: DistanceMetric::Cosine,
        model_revision: "embed-revision".into(),
        tokenizer: "tokenizer-revision".into(),
        embedding_preprocessing: "unicode-default-case-fold/1".into(),
        normalization: VectorNormalization::L2,
        chunker_version: "structural/2".into(),
        converter_version: "text/1".into(),
    }
}

pub(crate) fn occurrence(
    occurrence_id: &str,
    source_id: &str,
    root_id: &str,
    workspace_id: &str,
    available: bool,
) -> Occurrence {
    Occurrence {
        occurrence_id: occurrence_id.into(),
        source_id: source_id.into(),
        root_id: root_id.into(),
        workspace_id: Some(workspace_id.into()),
        media_type: "text/plain".into(),
        modified_at_ms: 1_000,
        available,
        provenance: "source".into(),
    }
}

pub(crate) fn record(record_id: &str, occurrence_id: &str, position: u32) -> StagedRecord {
    section_record(record_id, occurrence_id, position, "Section")
}

pub(crate) fn section_record(
    record_id: &str,
    occurrence_id: &str,
    position: u32,
    section: &str,
) -> StagedRecord {
    let content = format!("complete text for {record_id}");
    StagedRecord {
        record_id: record_id.into(),
        occurrence_id: occurrence_id.into(),
        cache_key: EmbeddingCacheKey::calculate(
            &content,
            &identity(),
            &identity().tokenizer,
            "structural/2",
        ),
        vector: vec![0.0, 0.6, 0.8],
        record_kind: "chunk".into(),
        excerpt: format!("excerpt {record_id}"),
        content,
        token_count: 10,
        section_path: vec![section.into()],
        structural_role: "body".into(),
        record_line: None,
        facets: Vec::new(),
        provenance: serde_json::to_string(&ChunkProvenance::Exact(
            fm_semantic_conversion::Provenance::TextLines {
                start_line: position + 1,
                end_line: position + 2,
            },
        ))
        .expect("serialize provenance"),
        source_position: position,
        generated: false,
        concept_id: None,
    }
}

pub(crate) fn publish(
    catalog: &SemanticCatalog,
    tenant_id: &str,
    document_id: &str,
    occurrences: Vec<Occurrence>,
    records: Vec<StagedRecord>,
) {
    catalog
        .stage_generation(&StagedGeneration {
            tenant_id: tenant_id.into(),
            library_id: "library-a".into(),
            document_id: document_id.into(),
            content_hash: format!("hash-{document_id}"),
            source_complete: true,
            pdf_image_skipped_pages: None,
            generation: 1,
            occurrences,
            records,
        })
        .expect("stage");
    catalog
        .publish_generation(tenant_id, "library-a", document_id, 1)
        .expect("publish");
}

pub(crate) fn catalog_path() -> std::path::PathBuf {
    tempdir()
        .expect("temporary directory")
        .keep()
        .join("catalog.sqlite")
}

pub(crate) fn fixture(path: &std::path::Path) -> SemanticCatalog {
    let catalog = SemanticCatalog::open(path).expect("catalog");
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register tenant-a");
    catalog
        .register_library("tenant-b", "library-a", &manifest())
        .expect("register tenant-b");
    publish(
        &catalog,
        "tenant-a",
        "document-a",
        vec![
            occurrence("occurrence-a", "source-a", "root-a", "workspace-a", true),
            occurrence(
                "occurrence-a-copy",
                "source-a-copy",
                "root-a",
                "workspace-a",
                true,
            ),
        ],
        vec![
            record("a-0", "occurrence-a", 0),
            record("a-1", "occurrence-a", 1),
            record("a-2", "occurrence-a", 2),
            record("a-0-copy", "occurrence-a-copy", 0),
        ],
    );
    publish(
        &catalog,
        "tenant-a",
        "document-b",
        vec![occurrence(
            "occurrence-b",
            "source-b",
            "root-b",
            "workspace-b",
            true,
        )],
        vec![
            record("b-0", "occurrence-b", 0),
            record("b-1", "occurrence-b", 1),
        ],
    );
    publish(
        &catalog,
        "tenant-a",
        "document-c",
        vec![occurrence(
            "occurrence-c",
            "source-c",
            "root-a",
            "workspace-a",
            false,
        )],
        vec![record("c-0", "occurrence-c", 0)],
    );
    publish(
        &catalog,
        "tenant-a",
        "document-e",
        vec![occurrence(
            "occurrence-e",
            "source-e",
            "root-a",
            "workspace-a",
            true,
        )],
        vec![
            section_record("e-0", "occurrence-e", 0, "Alpha"),
            section_record("e-1", "occurrence-e", 1, "Alpha"),
            section_record("e-2", "occurrence-e", 2, "Beta"),
        ],
    );
    publish(
        &catalog,
        "tenant-b",
        "document-d",
        vec![occurrence(
            "occurrence-d",
            "source-d",
            "root-d",
            "workspace-a",
            true,
        )],
        vec![record("d-0", "occurrence-d", 0)],
    );
    catalog
}

/// A catalog whose authorized scope spans two enrolled roots, including one
/// file that occurs under both of them.
pub(crate) fn multi_root_fixture(path: &std::path::Path) -> SemanticCatalog {
    let catalog = SemanticCatalog::open(path).expect("catalog");
    catalog
        .register_library("tenant-a", "library-a", &manifest())
        .expect("register tenant-a");
    // One file present under both roots, at the same structural position in
    // both, so the two occurrences are one logical chunk.
    publish(
        &catalog,
        "tenant-a",
        "document-x",
        vec![
            occurrence(
                "occurrence-x-a",
                "source-x-a",
                "root-a",
                "workspace-a",
                true,
            ),
            occurrence(
                "occurrence-x-b",
                "source-x-b",
                "root-b",
                "workspace-a",
                true,
            ),
        ],
        vec![
            record("x-0", "occurrence-x-a", 0),
            record("x-0b", "occurrence-x-b", 0),
        ],
    );
    // One file present under both roots whose indexed chunks do not
    // overlap, so its per-file budget can only be honored globally.
    publish(
        &catalog,
        "tenant-a",
        "document-m",
        vec![
            occurrence(
                "occurrence-m-a",
                "source-m-a",
                "root-a",
                "workspace-a",
                true,
            ),
            occurrence(
                "occurrence-m-b",
                "source-m-b",
                "root-b",
                "workspace-a",
                true,
            ),
        ],
        vec![
            record("m-a-0", "occurrence-m-a", 0),
            record("m-a-1", "occurrence-m-a", 1),
            record("m-b-2", "occurrence-m-b", 2),
            record("m-b-3", "occurrence-m-b", 3),
        ],
    );
    publish(
        &catalog,
        "tenant-a",
        "document-d1",
        vec![occurrence(
            "occurrence-d1",
            "source-d1",
            "root-a",
            "workspace-a",
            true,
        )],
        vec![
            record("d1-0", "occurrence-d1", 0),
            record("d1-1", "occurrence-d1", 1),
        ],
    );
    publish(
        &catalog,
        "tenant-a",
        "document-d2",
        vec![occurrence(
            "occurrence-d2",
            "source-d2",
            "root-b",
            "workspace-a",
            true,
        )],
        vec![
            record("d2-0", "occurrence-d2", 0),
            record("d2-1", "occurrence-d2", 1),
        ],
    );
    catalog
}

/// Full-text index answering from a fixed per-root corpus that honors the
/// requested top-k, so overfetching is observable.
pub(crate) struct RootCorpusFullTextIndex {
    pub(crate) corpora: BTreeMap<String, Vec<String>>,
    pub(crate) limits: Mutex<Vec<usize>>,
}

impl RootCorpusFullTextIndex {
    pub(crate) fn new(corpora: &[(&str, &[&str])]) -> Arc<Self> {
        Arc::new(Self {
            corpora: corpora
                .iter()
                .map(|(root, records)| {
                    (
                        (*root).to_owned(),
                        records.iter().map(|record| (*record).to_owned()).collect(),
                    )
                })
                .collect(),
            limits: Mutex::new(Vec::new()),
        })
    }

    pub(crate) fn limits(&self) -> Vec<usize> {
        self.limits.lock().unwrap().clone()
    }
}

impl FullTextCandidateIndex for RootCorpusFullTextIndex {
    fn query_full_text(
        &self,
        _text: &str,
        limit: usize,
        filters: &QueryFilters,
    ) -> Result<Vec<String>, String> {
        self.limits.lock().unwrap().push(limit);
        let root = filters.root_id.clone().unwrap_or_default();
        Ok(self
            .corpora
            .get(&root)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .take(limit)
            .collect())
    }
}

/// Dense index answering from a fixed per-root corpus that honors top-k.
pub(crate) struct RootCorpusVectorIndex {
    pub(crate) corpora: BTreeMap<String, Vec<String>>,
    pub(crate) limits: Mutex<Vec<usize>>,
}

impl RootCorpusVectorIndex {
    pub(crate) fn new(corpora: &[(&str, &[&str])]) -> Arc<Self> {
        Arc::new(Self {
            corpora: corpora
                .iter()
                .map(|(root, records)| {
                    (
                        (*root).to_owned(),
                        records.iter().map(|record| (*record).to_owned()).collect(),
                    )
                })
                .collect(),
            limits: Mutex::new(Vec::new()),
        })
    }

    pub(crate) fn limits(&self) -> Vec<usize> {
        self.limits.lock().unwrap().clone()
    }
}

impl SemanticCandidateIndex for RootCorpusVectorIndex {
    fn query(
        &self,
        _vector: &[f32],
        limit: usize,
        filters: &QueryFilters,
    ) -> Result<Vec<ScoredRecord>, String> {
        self.limits.lock().unwrap().push(limit);
        let root = filters.root_id.clone().unwrap_or_default();
        Ok(self
            .corpora
            .get(&root)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .take(limit)
            .enumerate()
            .map(|(index, record_id)| ScoredRecord {
                record_id,
                score: 1.0 - index as f32 / 100.0,
            })
            .collect())
    }
}
pub(crate) fn filters() -> QueryFilters {
    QueryFilters {
        tenant_id: "tenant-a".into(),
        library_id: Some("library-a".into()),
        ..QueryFilters::default()
    }
}

pub(crate) fn policy() -> KnowledgeRetrievalPolicy {
    KnowledgeRetrievalPolicy {
        adjacent_chunk_radius: 0,
        include_trace: false,
        ..KnowledgeRetrievalPolicy::default_search()
    }
}

pub(crate) fn request(
    route: KnowledgeRoute,
    policy: KnowledgeRetrievalPolicy,
) -> KnowledgeRetrievalRequest {
    scoped_request(route, policy, vec![scope(filters(), &[])])
}

pub(crate) fn scoped_request(
    route: KnowledgeRoute,
    policy: KnowledgeRetrievalPolicy,
    scopes: Vec<KnowledgeRetrievalScope>,
) -> KnowledgeRetrievalRequest {
    KnowledgeRetrievalRequest {
        intent: QueryIntent::Search,
        queries: vec![KnowledgeQuery {
            text: "structured knowledge".into(),
            reason: KnowledgeRetrievalReason::Subject,
        }],
        route,
        scopes,
        current_hashes: HashMap::new(),
        coverage: crate::semantic_search::SearchCoverage::default(),
        policy,
        facet_filters: Vec::new(),
    }
}

pub(crate) fn scope(filters: QueryFilters, allowed: &[&str]) -> KnowledgeRetrievalScope {
    KnowledgeRetrievalScope {
        filters,
        source_restriction: KnowledgeSourceRestriction {
            allowed_source_ids: allowed.iter().map(|source| (*source).to_owned()).collect(),
        },
    }
}

pub(crate) fn root_filters(root_id: &str) -> QueryFilters {
    QueryFilters {
        root_id: Some(root_id.into()),
        ..filters()
    }
}

pub(crate) fn record_ids(retrieval: &KnowledgeRetrieval) -> Vec<&str> {
    retrieval
        .evidence
        .iter()
        .map(|evidence| evidence.record_id.as_str())
        .collect()
}

pub(crate) fn multi_root_scopes() -> Vec<KnowledgeRetrievalScope> {
    vec![
        scope(root_filters("root-a"), &[]),
        scope(root_filters("root-b"), &[]),
    ]
}
