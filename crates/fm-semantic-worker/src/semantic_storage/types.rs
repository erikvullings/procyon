use super::*;

pub(crate) const CATALOG_SCHEMA_VERSION: i64 = 15;
/// Maximum untrusted derived-index candidates re-authorized in one call.
pub(crate) const MAX_VISIBILITY_CANDIDATES: usize = 4_096;

/// Distance metric bound into one library's immutable index manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistanceMetric {
    /// Cosine similarity over consistently normalized FP32 vectors.
    Cosine,
}

/// Complete compatibility contract for one device-local semantic library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryIndexManifest {
    /// Procyon schema version for the derived Zvec collection.
    pub zvec_schema_version: u32,
    /// Fixed embedding dimensions.
    pub dimensions: usize,
    /// Fixed vector distance metric.
    pub distance_metric: DistanceMetric,
    /// Exact immutable model revision.
    pub model_revision: String,
    /// Exact immutable tokenizer identity and revision.
    pub tokenizer: String,
    /// Versioned normalization applied before every passage and query embedding.
    #[serde(default = "legacy_embedding_preprocessing")]
    pub embedding_preprocessing: String,
    /// Conversion contract version.
    pub converter_version: String,
    /// Structural chunking contract version.
    pub chunker_version: String,
    /// Vector normalization contract.
    pub normalization: VectorNormalization,
}

impl LibraryIndexManifest {
    pub(crate) fn validate(&self) -> Result<(), StorageError> {
        if self.zvec_schema_version == 0
            || self.dimensions == 0
            || [
                self.model_revision.as_str(),
                self.tokenizer.as_str(),
                self.embedding_preprocessing.as_str(),
                self.converter_version.as_str(),
                self.chunker_version.as_str(),
            ]
            .iter()
            .any(|value| value.is_empty())
        {
            return Err(StorageError::InvalidManifest);
        }
        Ok(())
    }

    pub(crate) fn incompatible_fields_order() -> [&'static str; 9] {
        [
            "zvec_schema_version",
            "dimensions",
            "distance_metric",
            "model_revision",
            "tokenizer",
            "embedding_preprocessing",
            "converter_version",
            "chunker_version",
            "normalization",
        ]
    }

    pub(crate) fn incompatible_fields(&self, requested: &Self) -> Vec<&'static str> {
        let mut fields = Vec::new();
        if self.zvec_schema_version != requested.zvec_schema_version {
            fields.push("zvec_schema_version");
        }
        if self.dimensions != requested.dimensions {
            fields.push("dimensions");
        }
        if self.distance_metric != requested.distance_metric {
            fields.push("distance_metric");
        }
        if self.model_revision != requested.model_revision {
            fields.push("model_revision");
        }
        if self.tokenizer != requested.tokenizer {
            fields.push("tokenizer");
        }
        if self.embedding_preprocessing != requested.embedding_preprocessing {
            fields.push("embedding_preprocessing");
        }
        if self.converter_version != requested.converter_version {
            fields.push("converter_version");
        }
        if self.chunker_version != requested.chunker_version {
            fields.push("chunker_version");
        }
        if self.normalization != requested.normalization {
            fields.push("normalization");
        }
        fields
    }
}

pub(crate) fn legacy_embedding_preprocessing() -> String {
    "preserve-case/1".into()
}

/// Measured derived-index strategy for a library size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorIndexKind {
    /// Exact scan for small collections.
    Flat,
    /// Approximate HNSW for larger collections.
    Hnsw,
}

/// Chooses an index from an externally measured threshold.
///
/// Task 0188 owns the benchmark that selects the production threshold; this
/// function deliberately does not embed an unevaluated global default.
#[must_use]
pub const fn choose_index_kind(
    searchable_records: u64,
    measured_flat_max_records: u64,
) -> VectorIndexKind {
    if searchable_records <= measured_flat_max_records {
        VectorIndexKind::Flat
    } else {
        VectorIndexKind::Hnsw
    }
}

/// One source occurrence retaining access scope and provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    /// Stable occurrence identity.
    pub occurrence_id: String,
    /// Opaque source locator understood by the host.
    pub source_id: String,
    /// Enrolled root identity.
    pub root_id: String,
    /// Optional workspace scope.
    pub workspace_id: Option<String>,
    /// Structured content type.
    pub media_type: String,
    /// Source modification time in Unix milliseconds.
    pub modified_at_ms: i64,
    /// Whether the source is currently available.
    pub available: bool,
    /// Bounded serialized provenance without source excerpts.
    pub provenance: String,
}

/// A derived chunk or summary record staged for retrieval.
#[derive(Debug, Clone)]
pub struct StagedRecord {
    /// Stable derived record identity.
    pub record_id: String,
    /// Owning occurrence.
    pub occurrence_id: String,
    /// Shared deterministic embedding-cache key.
    pub cache_key: EmbeddingCacheKey,
    /// Normalized FP32 vector.
    pub vector: Vec<f32>,
    /// Structured record kind, such as `chunk` or `summary`.
    pub record_kind: String,
    /// Bounded display excerpt.
    pub excerpt: String,
    /// Complete structurally bounded source content used for downstream local selection.
    pub content: String,
    /// Conservative token estimate of `content`.
    pub token_count: u32,
    /// Serialized section hierarchy.
    pub section_path: Vec<String>,
    /// Structural role used by representative selection.
    pub structural_role: String,
    /// Source line of the JSON Lines record, when this is a record chunk.
    pub record_line: Option<u64>,
    /// Typed facets inherited from that record; never part of `content`.
    pub facets: Vec<(String, fm_semantic_conversion::FacetValue)>,
    /// Serialized strongest available provenance.
    pub provenance: String,
    /// Document-order position used for deterministic evidence ordering.
    pub source_position: u32,
    /// Whether this is generated evidence such as a summary.
    pub generated: bool,
    /// Optional SKOS concept identity.
    pub concept_id: Option<String>,
}

/// One typed facet persisted for a chunk's source record.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredFacet {
    /// Chunk record owning the facet row.
    pub record_id: String,
    /// Source document identity.
    pub document_id: String,
    /// 1-based JSON Lines source record line.
    pub record_line: u64,
    /// Canonical or configured facet key.
    pub key: String,
    /// Stored facet type.
    pub facet_type: fm_semantic_conversion::FacetType,
    /// Numeric value, or Unix milliseconds for a date.
    pub value_num: Option<f64>,
    /// Text/category value, or the original raw date representation.
    pub value_text: Option<String>,
}

/// Authoritative record material used to rebuild the disposable Zvec index.
#[derive(Debug, Clone, PartialEq)]
pub struct DerivedIndexRecord {
    /// Stable Zvec primary key.
    pub record_id: String,
    /// Tenant scope.
    pub tenant_id: String,
    /// Library scope.
    pub library_id: String,
    /// Enrolled root scope.
    pub root_id: String,
    /// Optional workspace scope.
    pub workspace_id: Option<String>,
    /// Indexed media type.
    pub media_type: String,
    /// Source modification time.
    pub modified_at_ms: i64,
    /// Published or staging generation.
    pub generation: u64,
    /// Complete structurally bounded text.
    pub content: String,
    /// Normalized embedding retained by SQLite.
    pub vector: Vec<f32>,
    /// Optional SKOS concept identity.
    pub concept_id: Option<String>,
}

/// Complete extracted chunks and embeddings for one visible document generation.
#[derive(Debug, Clone, PartialEq)]
pub struct SummarySourceSet {
    /// Indexed source-content hash.
    pub content_hash: String,
    /// Visible source generation.
    pub generation: u64,
    /// Source occurrence used for derived summary provenance.
    pub occurrence_id: String,
    /// Enrolled root of the source occurrence.
    pub root_id: String,
    /// Optional workspace scope.
    pub workspace_id: Option<String>,
    /// Source media type.
    pub media_type: String,
    /// Source modification time.
    pub modified_at_ms: i64,
    /// Extracted non-generated source chunks.
    pub chunks: Vec<StoredSourceChunk>,
    /// Whether conversion retained all source text and no unreadable chunks were discarded.
    pub source_complete: bool,
}

/// Durable generated-summary metadata and provenance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SummaryAttributionSource {
    /// Explicit document metadata, not inferred by a model.
    Metadata,
    /// An explicit byline in the extracted document.
    Byline,
    /// A name extracted from document evidence by a model.
    AiExtracted,
}

/// One title or author name with its source identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryAttribution {
    /// Exact document title or person name.
    pub value: String,
    /// Explicit or AI-extracted origin.
    pub source: SummaryAttributionSource,
    /// Source passage identity, required for bylines and AI extraction.
    pub supporting_chunk_id: Option<String>,
    /// Structured source position of that passage.
    pub provenance: Option<String>,
    /// Exact supplied source span establishing an AI-extracted name.
    #[serde(default)]
    pub quote: Option<String>,
}

/// Durable generated-summary metadata and provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredDocumentSummary {
    /// Stable generated record identity.
    pub record_id: String,
    /// Source generation represented by the prose.
    pub source_generation: u64,
    /// Source content hash represented by the prose.
    pub source_content_hash: String,
    /// Generation profile identity.
    pub profile_id: String,
    /// Exact generation model identity.
    pub model_id: String,
    /// Representative-selection version.
    pub algorithm_version: String,
    /// Prompt template version.
    pub prompt_version: String,
    /// Complete representative-selection fingerprint.
    pub selection_fingerprint: String,
    /// Supporting extracted chunk identities.
    pub supporting_chunk_ids: Vec<String>,
    /// Representative identities used for selection reuse, independent of consumed evidence.
    #[serde(default)]
    pub selection_chunk_ids: Option<Vec<String>>,
    /// Population weights aligned with `supporting_chunk_ids`.
    pub supporting_weights: Vec<f32>,
    /// Creation time in Unix milliseconds.
    pub created_at_ms: i64,
    /// Concise generated overview.
    pub brief_text: String,
    /// Full generated structured summary.
    pub full_text: String,
    /// Optional source-backed title; absent rather than invented.
    #[serde(default)]
    pub title: Option<SummaryAttribution>,
    /// Source-backed author names; empty when no author is established.
    #[serde(default)]
    pub authors: Vec<SummaryAttribution>,
}

/// Complete summary publication using a local embedding.
#[derive(Debug, Clone)]
pub struct SummaryPublication {
    /// Durable metadata and generated text.
    pub summary: StoredDocumentSummary,
    /// Owning source occurrence in the current complete generation.
    pub occurrence_id: String,
    /// Local embedding cache identity.
    pub cache_key: EmbeddingCacheKey,
    /// Normalized local summary embedding.
    pub vector: Vec<f32>,
    /// Serialized strongest supporting source provenance.
    pub provenance: String,
}

/// One complete source chunk loaded for representative selection.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredSourceChunk {
    /// Stable record identity.
    pub record_id: String,
    /// Complete structurally bounded content.
    pub content: String,
    /// Existing local embedding.
    pub vector: Vec<f32>,
    /// Conservative token estimate.
    pub token_count: u32,
    /// Original source order.
    pub source_position: u32,
    /// Section hierarchy.
    pub section_path: Vec<String>,
    /// Serialized strongest source provenance.
    pub provenance: String,
    /// Structural role.
    pub structural_role: String,
}

/// One complete staged document generation.
#[derive(Debug, Clone)]
pub struct StagedGeneration {
    /// Tenant boundary.
    pub tenant_id: String,
    /// Enrolled semantic library.
    pub library_id: String,
    /// Globally deduplicated content identity.
    pub document_id: String,
    /// Streamed source-content digest.
    pub content_hash: String,
    /// Old or partially converted documents must never be presented as whole-source summaries.
    pub source_complete: bool,
    /// PDF pages omitted by the configured page-image budget.
    pub pdf_image_skipped_pages: Option<u32>,
    /// Monotonically increasing generation.
    pub generation: u64,
    /// Current source occurrences represented by this generation.
    pub occurrences: Vec<Occurrence>,
    /// Derived searchable records.
    pub records: Vec<StagedRecord>,
}

/// Structured query filters enforced by worker storage.
#[derive(Debug, Clone, Default)]
pub struct QueryFilters {
    /// Mandatory tenant boundary.
    pub tenant_id: String,
    /// Optional library.
    pub library_id: Option<String>,
    /// Optional enrolled root.
    pub root_id: Option<String>,
    /// Optional workspace.
    pub workspace_id: Option<String>,
    /// Optional media type.
    pub media_type: Option<String>,
    /// Optional minimum modification time.
    pub modified_from_ms: Option<i64>,
    /// Optional maximum modification time.
    pub modified_to_ms: Option<i64>,
    /// Optional SKOS concept.
    pub concept_id: Option<String>,
    /// Optional exact generation.
    pub generation: Option<u64>,
    /// Whether unavailable occurrences may be returned.
    pub include_unavailable: bool,
    /// Typed record-facet predicates applied with the visibility scope.
    pub facet_filters: Vec<crate::facet_filter::FacetFilter>,
}

/// The evidence that fired for a concept annotation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConceptEvidenceKind {
    /// Dense-vector evidence only.
    #[default]
    Vector,
    /// Exact or accent-folded lexical evidence only.
    Lexical,
    /// Both dense-vector and lexical evidence fired.
    Both,
}

impl ConceptEvidenceKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Vector => "vector",
            Self::Lexical => "lexical",
            Self::Both => "both",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "vector" => Some(Self::Vector),
            "lexical" => Some(Self::Lexical),
            "both" => Some(Self::Both),
            _ => None,
        }
    }
}

/// One explicit analyst action on a machine-labelled passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalystDecisionKind {
    /// The passage belongs to its recorded concept.
    Confirm,
    /// The passage does not belong to its recorded concept.
    Reject,
    /// The passage belongs to `target_concept_uri` instead.
    Reassign,
}

impl AnalystDecisionKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Confirm => "confirm",
            Self::Reject => "reject",
            Self::Reassign => "reassign",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        match value {
            "confirm" => Some(Self::Confirm),
            "reject" => Some(Self::Reject),
            "reassign" => Some(Self::Reassign),
            _ => None,
        }
    }
}

/// Durable analyst feedback keyed by the original concept and exact chunk content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalystDecision {
    /// Tenant boundary.
    pub tenant_id: String,
    /// Semantic library.
    pub library_id: String,
    /// Vocabulary owning the original annotation.
    pub vocabulary_id: String,
    /// Original machine-assigned concept.
    pub concept_uri: String,
    /// Visible chunk record.
    pub record_id: String,
    /// SHA-256 of the complete stored chunk content.
    pub chunk_hash: String,
    /// Analyst action.
    pub decision: AnalystDecisionKind,
    /// Destination concept, required only for Reassign.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_concept_uri: Option<String>,
    /// Decision time in Unix milliseconds.
    pub at_ms: i64,
    /// Optional bounded analyst note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The stored decision and the number of decisions for its original concept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalystDecisionAck {
    /// Decision as durably stored.
    pub decision: AnalystDecision,
    /// All decision kinds stored for the original concept.
    pub decisions_for_concept: u64,
}

/// Complete text verified against one durable Confirm/Reject decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedAnalystText {
    /// Re-verified full-content hash.
    pub chunk_hash: String,
    /// Complete stored chunk text.
    pub content: String,
    /// Whether this is positive or negative evidence.
    pub decision: AnalystDecisionKind,
}

/// One replaceable concept label derived from an existing source chunk.
///
/// The wire representation remains snake_case for compatibility with the original annotation
/// generations. New fields are optional when reading old JSON; a missing score means the legacy
/// confidence, never a legitimate zero score.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConceptAnnotation {
    /// Existing visible chunk record.
    pub record_id: String,
    /// Stable SKOS concept URI.
    pub concept_uri: String,
    /// Deterministic local similarity score.
    pub confidence: f32,
    /// Bounded supporting chunk identities for explanation.
    pub supporting_chunk_ids: Vec<String>,
    /// Dense, lexical, or fused evidence that produced this annotation.
    pub evidence_kind: ConceptEvidenceKind,
    /// The concept label or example with the strongest contributing score.
    pub best_label_text: String,
    /// Fused confidence in the same normalized scale as `confidence`.
    pub score: f32,
    /// Background/vector threshold used for this annotation.
    pub threshold: f32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
struct ConceptAnnotationWire {
    #[serde(alias = "recordId")]
    record_id: String,
    #[serde(alias = "conceptUri")]
    concept_uri: String,
    confidence: f32,
    #[serde(alias = "supportingChunkIds")]
    supporting_chunk_ids: Vec<String>,
    #[serde(default, alias = "evidenceKind")]
    evidence_kind: ConceptEvidenceKind,
    #[serde(default, alias = "bestLabelText")]
    best_label_text: String,
    #[serde(default, alias = "score")]
    score: Option<f32>,
    #[serde(default, alias = "threshold")]
    threshold: Option<f32>,
}

impl<'de> Deserialize<'de> for ConceptAnnotation {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = ConceptAnnotationWire::deserialize(deserializer)?;
        Ok(Self {
            record_id: wire.record_id,
            concept_uri: wire.concept_uri,
            confidence: wire.confidence,
            supporting_chunk_ids: wire.supporting_chunk_ids,
            evidence_kind: wire.evidence_kind,
            best_label_text: wire.best_label_text,
            score: wire.score.unwrap_or(wire.confidence),
            threshold: wire.threshold.unwrap_or(0.0),
        })
    }
}

/// One complete relabelling generation staged for atomic publication.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConceptAnnotationGeneration {
    /// Tenant boundary.
    #[serde(alias = "tenantId")]
    pub tenant_id: String,
    /// Semantic library.
    #[serde(alias = "libraryId")]
    pub library_id: String,
    /// Attached vocabulary identity.
    #[serde(alias = "vocabularyId")]
    pub vocabulary_id: String,
    /// Monotonically increasing relabelling generation.
    pub generation: u64,
    /// Complete set of active labels for this generation.
    pub annotations: Vec<ConceptAnnotation>,
}

/// One document returned by a concept virtual folder.
#[derive(Debug, Clone, PartialEq)]
pub struct ConceptFolderDocument {
    /// Content identity.
    pub document_id: String,
    /// Authorized source identity.
    pub source_id: String,
    /// Source availability.
    pub available: bool,
    /// Highest matching confidence across the selected concepts.
    pub confidence: f32,
    /// Bounded source chunks explaining the active labels.
    pub supporting_chunk_ids: Vec<String>,
    /// Published source generation.
    pub source_generation: u64,
}

/// Occurrence-level evidence authorized by the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryEvidence {
    /// Derived record selected by the vector index.
    pub record_id: String,
    /// Owning semantic library.
    pub library_id: String,
    /// Content identity.
    pub document_id: String,
    /// Source occurrence.
    pub occurrence_id: String,
    /// Opaque host source identity.
    pub source_id: String,
    /// Bounded serialized provenance.
    pub provenance: String,
    /// Published generation.
    pub generation: u64,
    /// PDF pages omitted by the configured page-image budget.
    pub pdf_image_skipped_pages: Option<u32>,
    /// Semantic record kind (`chunk`, `summary`, or a future versioned kind).
    pub record_kind: String,
    /// Bounded display excerpt.
    pub excerpt: String,
    /// Complete structurally bounded source content.
    pub content: String,
    /// Token count from the active local tokenizer.
    pub token_count: usize,
    /// Bounded structural heading hierarchy.
    pub section_path: Vec<String>,
    /// Position in source order.
    pub source_position: u32,
    /// Whether this evidence was generated rather than extracted.
    pub generated: bool,
    /// Hash of the indexed source bytes.
    pub content_hash: String,
    /// Current source availability recorded by reconciliation.
    pub available: bool,
    /// Source media type.
    pub media_type: String,
    /// Source modification time in Unix milliseconds.
    pub modified_at_ms: i64,
}
