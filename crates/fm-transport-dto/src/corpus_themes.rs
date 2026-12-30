//! Transport-neutral corpus theme requests and projections.
//!
//! Embedding vectors never appear here: a theme is described by its label
//! keywords, size, real example passages and a per-document mixture.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::location::LocationDto;
use crate::{FacetFilterDto, RagScopeDto};

/// Requests themes for one authorized scope (library, folder, files, roots).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeCorpusThemesRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Optional upper bound on discovered themes (2 to 24).
    #[serde(default)]
    pub max_themes: Option<u32>,
    /// Typed record-facet predicates applied before theme ranking.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
}

/// Asks which sources contribute to one theme of an analysis the caller is viewing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GetCorpusThemeSourcesRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Theme id, or absent for the "no theme" bucket.
    #[serde(default)]
    pub theme: Option<u32>,
    /// Fingerprint of the analysis being viewed; a mismatch means it is stale.
    pub fingerprint: String,
    /// Filters used by the analysis being viewed.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
}

/// Authorized sources contributing to one theme, strongest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CorpusThemeSourcesDto {
    /// Opaque authorized source identities, usable as a semantic-result search scope.
    pub source_ids: Vec<String>,
    /// Whether weaker sources were left out to respect the limit.
    pub truncated: bool,
}

/// Asks whether the themes of a scope are available and current.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GetCorpusThemeStatusRequestDto {
    /// Visible authorized scope.
    pub scope: RagScopeDto,
    /// Optional facet scope used by a filtered analysis.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
}

/// Why a scope can or cannot show themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum CorpusThemeOutcomeDto {
    /// Themes were computed.
    Ready,
    /// The compact token-hashing profile cannot separate topics meaningfully.
    ProfileTooWeak,
    /// The scope holds too few chunks to form themes.
    InsufficientContent,
    /// The scope has no indexed, available content.
    NoContent,
}

/// Current facts about a scope, without computing themes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CorpusThemeStatusDto {
    /// Digest of the documents and generations currently indexed in the scope.
    pub index_revision: String,
    /// Indexed documents in the scope.
    pub document_count: u32,
    /// Indexed chunks in the scope.
    pub chunk_count: u64,
    /// Active embedding model identity.
    pub model_id: String,
    /// Whether the active profile is too weak for meaningful themes.
    pub profile_too_weak: bool,
}

/// One scored label term.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemeKeywordDto {
    /// Lower-cased term.
    pub term: String,
    /// c-TF-IDF weight.
    pub score: f32,
}

/// A real chunk that exemplifies a theme, with provenance to open it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemePassageDto {
    /// Stable chunk identity.
    pub chunk_id: String,
    /// Opaque authorized source identity; resolve it to open the file.
    pub source_id: String,
    /// User-visible file title.
    pub title: String,
    /// Position of the chunk within its document.
    pub source_position: u32,
    /// Structural heading hierarchy.
    pub section_path: Vec<String>,
    /// Serialized provenance; carries the line number for JSONL records.
    pub provenance: String,
    /// Bounded opening of the chunk text.
    pub excerpt: String,
}

/// A SKOS concept shared by many chunks of a theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemeConceptDto {
    /// Stable concept identity.
    pub concept_id: String,
    /// Chunks of the theme carrying it.
    pub chunk_count: u64,
    /// Preferred label from a device SKOS vocabulary, when one names this concept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// One discovered theme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CorpusThemeDto {
    /// Stable id within this analysis; themes are ordered by size.
    pub id: u32,
    /// Chunks assigned to the theme.
    pub chunk_count: u64,
    /// Documents with at least one chunk in the theme.
    pub document_count: u32,
    /// Share of all analysed chunks.
    pub share: f32,
    /// Top c-TF-IDF terms.
    pub keywords: Vec<ThemeKeywordDto>,
    /// Chunks nearest the theme centroid.
    pub passages: Vec<ThemePassageDto>,
    /// Most common SKOS concepts, when the library is labelled.
    pub concepts: Vec<ThemeConceptDto>,
}

/// Chunks that fit no theme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoThemeDto {
    /// Chunks in the bucket.
    pub chunk_count: u64,
    /// Documents with at least one such chunk.
    pub document_count: u32,
    /// Share of all analysed chunks.
    pub share: f32,
    /// A few examples.
    pub passages: Vec<ThemePassageDto>,
}

/// One slice of a document's theme distribution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemeShareDto {
    /// Theme id, or absent for the "no theme" bucket.
    pub theme: Option<u32>,
    /// Chunks of the document in this bucket.
    pub chunk_count: u32,
    /// Fraction of the document's chunks.
    pub share: f32,
}

/// A document's distribution over themes, largest share first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DocumentThemeMixtureDto {
    /// Opaque authorized source identity.
    pub source_id: String,
    /// User-visible file title.
    pub title: String,
    /// Analysed chunks of the document.
    pub chunk_count: u32,
    /// Buckets with at least one chunk.
    pub shares: Vec<ThemeShareDto>,
}

/// One chunk on the 2D theme map; only projected coordinates are exposed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemeMapPointDto {
    /// Horizontal coordinate in -1 to 1.
    pub x: f32,
    /// Vertical coordinate in -1 to 1.
    pub y: f32,
    /// Theme id, or absent for the "no theme" bucket.
    pub theme: Option<u32>,
    /// The chunk this point stands for, with provenance to open its source.
    pub passage: ThemePassageDto,
}

/// Complete themes of one scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CorpusThemesDto {
    /// Digest of the indexed documents these themes describe; compare with the
    /// status revision to detect a stale analysis.
    pub index_revision: String,
    /// Digest of everything that determines this result.
    pub fingerprint: String,
    /// Versioned algorithm identity.
    pub algorithm_version: String,
    /// Embedding model that produced the clustered vectors.
    pub model_id: String,
    /// Chunks analysed.
    pub chunk_count: u64,
    /// Documents analysed.
    pub document_count: u32,
    /// Whether the clustering used a sample of the chunks.
    pub sampled: bool,
    /// Whether the previous fit was kept because few chunks changed (stable theme ids).
    pub incremental: bool,
    /// Themes, largest first.
    pub themes: Vec<CorpusThemeDto>,
    /// Chunks that fit no theme.
    pub no_theme: NoThemeDto,
    /// Per-document theme distributions, bounded.
    pub document_mixtures: Vec<DocumentThemeMixtureDto>,
    /// Whether further document mixtures were left out.
    pub mixtures_truncated: bool,
    /// Deterministic 2D projection of a bounded sample of chunks.
    pub map_points: Vec<ThemeMapPointDto>,
    /// Whether the map shows a sample rather than every chunk.
    pub map_sampled: bool,
    /// Whether any response content was omitted by a transport bound. This is
    /// independent of the analysis's own sampling and field-specific flags.
    #[serde(default)]
    pub response_truncated: bool,
    /// Whether map-point pages were omitted by a transport bound.
    #[serde(default)]
    pub map_points_truncated: bool,
}

/// Themes of a scope, or the typed reason there are none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CorpusThemesResponseDto {
    /// Typed outcome.
    pub outcome: CorpusThemeOutcomeDto,
    /// Active embedding model identity.
    pub model_id: String,
    /// Present only when the outcome is ready.
    pub themes: Option<CorpusThemesDto>,
}

/// Groups the documents of a scope by the concepts of one SKOS vocabulary (task 0456).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeVocabularyThemesRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Device vocabulary whose concept annotations are read.
    pub vocabulary_id: String,
    /// Annotations weaker than this (0 to 1) are ignored; defaults to 0 (every stored annotation).
    #[serde(default)]
    pub min_confidence: Option<f32>,
    /// Typed record-facet predicates applied before vocabulary ranking.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
    /// Return the labels already published at once and label new text in the background.
    #[serde(default)]
    pub background_labelling: bool,
}

/// One explicit analyst action on a vocabulary passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum AnalystDecisionKindDto {
    /// Positive evidence for the recorded concept.
    Confirm,
    /// Negative evidence for the recorded concept.
    Reject,
    /// Move the passage to another concept without creating examples.
    Reassign,
}

/// Durable analyst feedback, without tenant/library worker identities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnalystDecisionDto {
    /// Vocabulary owning the original annotation.
    pub vocabulary_id: String,
    /// Original machine-assigned concept.
    pub concept_uri: String,
    /// Visible chunk record.
    pub record_id: String,
    /// SHA-256 of the complete stored chunk content.
    pub chunk_hash: String,
    /// Analyst action.
    pub decision: AnalystDecisionKindDto,
    /// Destination concept, required only for Reassign.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_concept_uri: Option<String>,
    /// Decision time in Unix milliseconds.
    pub at_ms: i64,
    /// Optional bounded analyst note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Records one analyst decision on an exact vocabulary/concept/chunk identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecordAnalystDecisionRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Vocabulary owning the original annotation.
    pub vocabulary_id: String,
    /// Original concept of the passage.
    pub concept_uri: String,
    /// Visible chunk record.
    pub record_id: String,
    /// SHA-256 of the complete stored chunk content.
    pub chunk_hash: String,
    /// Analyst action.
    pub decision: AnalystDecisionKindDto,
    /// Destination concept, required only for Reassign.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_concept_uri: Option<String>,
    /// Optional bounded analyst note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Typed record-facet predicates used to authorize the source.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
}

/// The stored decision and all-decision count for its original concept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnalystDecisionAckDto {
    /// Decision as durably stored.
    pub decision: AnalystDecisionDto,
    /// Count of Confirm, Reject and Reassign decisions for the original concept.
    pub decisions_for_concept: u64,
}

/// Draws or re-reads a seeded, stratified sample of one concept's unreviewed hits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SampleConceptHitsRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Vocabulary owning the original annotations.
    pub vocabulary_id: String,
    /// Original concept to review.
    pub concept_uri: String,
    /// Number to draw; defaults to 30 and is bounded by the worker.
    #[serde(default)]
    #[schema(minimum = 1, maximum = 200)]
    pub sample_size: Option<usize>,
    /// Reproducible seed. Omitted re-reads the concept's stored sample, or draws one if there is
    /// none; a new value draws a new sample.
    #[serde(default)]
    pub seed: Option<String>,
    /// Typed record-facet predicates used to authorize the hits.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
}

/// Wilson 95% interval and point estimate for a reviewed sample cohort.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptPrecisionEstimateDto {
    /// Confirmed sampled passages.
    pub confirmed: u64,
    /// Reviewed sampled passages (Confirm, Reject, or Reassign).
    pub reviewed: u64,
    /// Confirmed divided by reviewed.
    pub estimate: f64,
    /// Lower Wilson 95% bound.
    pub lower: f64,
    /// Upper Wilson 95% bound.
    pub upper: f64,
}

/// A reproducible concept review sample and its cohort-only precision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptReviewSampleDto {
    /// Authoritative seed, including a generated seed.
    pub seed: String,
    /// Requested sample size.
    pub requested: u64,
    /// Number of passages in the stored cohort.
    pub drawn: u64,
    /// Current number of eligible unreviewed hits.
    pub eligible: u64,
    /// Sampled passages, strongest confidence first.
    pub passages: Vec<VocabularyConceptPassageDto>,
    /// Precision from decisions on this cohort only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub precision: Option<ConceptPrecisionEstimateDto>,
}

/// Applies confirmed/rejected passages as examples of one concept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApplyAnalystExamplesRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Vocabulary to update.
    pub vocabulary_id: String,
    /// Concept receiving the examples.
    pub concept_uri: String,
    /// Typed record-facet predicates used to authorize the texts.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
}

/// Result of applying analyst examples and bumping the vocabulary revision once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApplyAnalystExamplesResponseDto {
    /// Updated vocabulary.
    pub vocabulary_id: String,
    /// Concept receiving the examples.
    pub concept_uri: String,
    /// Number of positive examples now stored for the concept.
    pub positive_examples: u64,
    /// Number of negative examples now stored for the concept.
    pub negative_examples: u64,
    /// New passages left out because the concept or vocabulary holds no more texts.
    pub skipped_examples: u64,
    /// Vocabulary revision after the single update.
    pub revision: u64,
}

/// A chunk carrying a concept, with the strength of the match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VocabularyConceptPassageDto {
    /// Match confidence in 0 to 1.
    pub confidence: f32,
    /// The matching chunk, with provenance to open its source.
    pub passage: ThemePassageDto,
    /// SHA-256 of the complete stored chunk content.
    #[serde(default)]
    pub chunk_hash: String,
    /// Original annotation concept, before hierarchy roll-up or analyst reassignment.
    #[serde(default)]
    pub original_concept_uri: String,
    /// Analyst decision applied to this original concept/chunk identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<AnalystDecisionKindDto>,
    /// Model verdict on what the passage does with its original concept (task 0479).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stance: Option<crate::StanceVerdictDto>,
}

/// What one vocabulary concept (with its narrower concepts) matched in the scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VocabularyConceptThemeDto {
    /// Stable concept identity.
    pub concept_uri: String,
    /// Preferred label (Dutch first, then English, then any).
    pub label: String,
    /// Broader concepts inside the vocabulary; empty for top concepts.
    pub broader: Vec<String>,
    /// Distinct chunks carrying the concept or a narrower one.
    pub chunk_count: u64,
    /// Distinct documents with such a chunk.
    pub document_count: u32,
    /// Distinct chunks carrying exactly this concept.
    pub own_chunk_count: u64,
    /// Distinct documents with a chunk carrying exactly this concept.
    pub own_document_count: u32,
    /// Share of all analysed chunks.
    pub share: f32,
    /// Strongest match confidence.
    pub max_confidence: f32,
    /// Best matching documents, strongest first, one chunk per document.
    pub passages: Vec<VocabularyConceptPassageDto>,
    /// Opaque sources of the strongest matching documents, for a concept-filtered search.
    pub source_ids: Vec<String>,
    /// Whether more documents matched than `sourceIds` lists.
    pub sources_truncated: bool,
}

/// One chunk on the concept map; only projected coordinates are exposed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VocabularyMapPointDto {
    /// Horizontal coordinate in -1 to 1.
    pub x: f32,
    /// Vertical coordinate in -1 to 1.
    pub y: f32,
    /// The chunk's strongest matching concept, or absent when no concept matched.
    pub concept_uri: Option<String>,
    /// The chunk this point stands for, with provenance to open its source.
    pub passage: ThemePassageDto,
}

/// Concept-driven themes of a scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VocabularyThemesDto {
    /// Vocabulary analysed.
    pub vocabulary_id: String,
    /// Vocabulary display name.
    pub vocabulary_name: String,
    /// Digest of the indexed documents and labelling these counts describe.
    pub index_revision: String,
    /// Chunks analysed.
    pub chunk_count: u64,
    /// Documents analysed.
    pub document_count: u32,
    /// Chunks carrying at least one concept of the vocabulary.
    pub matched_chunk_count: u64,
    /// Documents with at least one such chunk.
    pub matched_document_count: u32,
    /// Chunks carrying no concept of the vocabulary.
    pub unmatched_chunk_count: u64,
    /// Whether the labelling phase has produced annotations for this vocabulary; when false,
    /// attach it to the enrolled folder or file and wait for indexing to finish.
    pub labelled: bool,
    /// Every concept of the vocabulary, matched or not, largest first.
    pub concepts: Vec<VocabularyConceptThemeDto>,
    /// A 2D map of the matched chunks (thinned) among a grey sample of the others.
    pub map_points: Vec<VocabularyMapPointDto>,
    /// Whether the map shows a sample rather than every chunk.
    pub map_sampled: bool,
    /// Whether any response content was omitted by a transport bound.
    #[serde(default)]
    pub response_truncated: bool,
    /// Whether map-point pages were omitted by a transport bound.
    #[serde(default)]
    pub map_points_truncated: bool,
}

/// Concept themes of a scope, or the typed reason there are none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VocabularyThemesResponseDto {
    /// Typed outcome (`ready` or `noContent`).
    pub outcome: CorpusThemeOutcomeDto,
    /// Present only when the outcome is ready.
    pub themes: Option<VocabularyThemesDto>,
}

/// File format of an exported theme report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum CorpusThemeExportFormatDto {
    /// Markdown report.
    Markdown,
    /// Word (`.docx`) report.
    Docx,
    /// SKOS concept scheme in Turtle.
    SkosTurtle,
    /// SKOS concept scheme in RDF/XML.
    SkosRdfXml,
    /// SKOS concept scheme in JSON-LD.
    SkosJsonLd,
}

/// The label the user sees for one theme, so an export reads like the view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemeExportLabelDto {
    /// Theme id within the analysis.
    pub theme: u32,
    /// Display label.
    pub label: String,
}

/// Exports the themes of one authorized scope to a file
/// (`POST /api/v1/semantic/themes/export`).
///
/// The analysis is recomputed (or reused) on the backend for the re-authorized scope, never taken
/// from the caller, and the file is written through the destination provider's audited `WRITE`
/// path like every other file this application creates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportCorpusThemesRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Output format.
    pub format: CorpusThemeExportFormatDto,
    /// Where to write the file, including its filename.
    pub destination: LocationDto,
    /// Permit replacing an existing file. Defaults to `false`.
    #[serde(default)]
    pub overwrite: bool,
    /// Theme ids to export; empty exports every theme.
    #[serde(default)]
    pub themes: Vec<u32>,
    /// Display labels per theme (falls back to the leading keywords).
    #[serde(default)]
    pub labels: Vec<ThemeExportLabelDto>,
    /// Include example passages (document text) in the file. Off by default.
    #[serde(default)]
    pub include_passages: bool,
    /// Include the titles of the documents belonging to each theme.
    #[serde(default)]
    pub include_documents: bool,
    /// Base URI for SKOS concept identifiers; absent uses `urn:uuid:` identifiers.
    #[serde(default)]
    pub base_uri: Option<String>,
    /// Filters used by the exported analysis.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
}

/// Confirms a theme export was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportCorpusThemesResponseDto {
    /// Where the file was written.
    pub location: LocationDto,
    /// Number of bytes written.
    pub bytes_written: u64,
    /// Number of themes in the file.
    pub theme_count: u32,
}
