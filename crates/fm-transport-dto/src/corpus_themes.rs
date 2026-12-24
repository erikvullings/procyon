//! Transport-neutral corpus theme requests and projections.
//!
//! Embedding vectors never appear here: a theme is described by its label
//! keywords, size, real example passages and a per-document mixture.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::RagScopeDto;
use crate::location::LocationDto;

/// Requests themes for one authorized scope (library, folder, files, roots).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeCorpusThemesRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Optional upper bound on discovered themes (2 to 24).
    #[serde(default)]
    pub max_themes: Option<u32>,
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
}

/// A chunk carrying a concept, with the strength of the match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VocabularyConceptPassageDto {
    /// Match confidence in 0 to 1.
    pub confidence: f32,
    /// The matching chunk, with provenance to open its source.
    pub passage: ThemePassageDto,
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

/// Aggregates one vocabulary's concept annotations by date, source and concept pair (task 0481).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnalyzeConceptAnalysisRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Device vocabulary whose concept annotations are read.
    pub vocabulary_id: String,
    /// Annotations weaker than this (0 to 1) are ignored; defaults to 0 (every stored annotation).
    #[serde(default)]
    pub min_confidence: Option<f32>,
    /// Inclusive lower bound for the record date, in Unix milliseconds.
    #[serde(default)]
    pub date_from_ms: Option<i64>,
    /// Inclusive upper bound for the record date, in Unix milliseconds.
    #[serde(default)]
    pub date_to_ms: Option<i64>,
    /// Optional allow-list of source identities.
    #[serde(default)]
    pub source_ids: Option<Vec<String>>,
    /// Optional allow-list of concept URIs.
    #[serde(default)]
    pub concepts: Option<Vec<String>>,
    /// Optional numeric provenance facet used to weight counts.
    #[serde(default)]
    pub weight_by: Option<String>,
}

/// UTC bucket size used for a concept-analysis timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ConceptAnalysisGranularityDto {
    /// Calendar day, starting at UTC midnight.
    Day,
    /// Monday-starting week, starting at UTC midnight.
    Week,
    /// Calendar month, starting at UTC midnight on the first day.
    Month,
}

/// One concept's count in one concept-analysis timeline bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisTimelineSeriesDto {
    /// Concept identity.
    pub concept_uri: String,
    /// Preferred label from the vocabulary, falling back to the concept URI.
    pub label: String,
    /// Distinct chunks carrying this concept in the bucket.
    pub count: u64,
    /// Sum of the configured facet weights, defaulting to one per chunk.
    pub weighted: f64,
}

/// Counts for all concepts in one concept-analysis timeline bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisTimelinePointDto {
    /// UTC start of the bucket in Unix milliseconds.
    pub bucket_start_ms: i64,
    /// Own-concept series, sorted by concept URI.
    pub series: Vec<ConceptAnalysisTimelineSeriesDto>,
}

/// One source/concept cell in a concept-analysis source matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisSourceCellDto {
    /// Source identity.
    pub source_id: String,
    /// User-visible source title.
    pub title: String,
    /// Concept identity.
    pub concept_uri: String,
    /// Preferred label from the vocabulary, falling back to the concept URI.
    pub label: String,
    /// Distinct chunks carrying this concept in this source.
    pub count: u64,
    /// Cell count divided by the source's total concept count.
    pub share: f32,
    /// Sum of the configured facet weights for the cell.
    pub weighted: f64,
}

/// Ranked source/concept matrix for a concept analysis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisSourceMatrixDto {
    /// Selected sources, ranked by total count and then by source identity.
    pub sources: Vec<String>,
    /// Concepts observed in the selected sources, sorted by URI.
    pub concepts: Vec<String>,
    /// Observed non-zero cells for the selected sources and concepts.
    pub cells: Vec<ConceptAnalysisSourceCellDto>,
}

/// A statistically associated pair of concepts in the same chunk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisCooccurrenceEdgeDto {
    /// Lexicographically first concept URI.
    pub concept_a: String,
    /// Preferred label for the first concept, falling back to its URI.
    pub concept_a_label: String,
    /// Lexicographically second concept URI.
    pub concept_b: String,
    /// Preferred label for the second concept, falling back to its URI.
    pub concept_b_label: String,
    /// Number of matched chunks containing both concepts.
    pub count: u64,
    /// Pair probability divided by the product of the individual probabilities.
    pub lift: f64,
}

/// A concept whose latest timeline share is rising relative to its baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisEmergingDto {
    /// Concept identity.
    pub concept_uri: String,
    /// Preferred label from the vocabulary, falling back to the concept URI.
    pub label: String,
    /// Start of the latest timeline bucket in Unix milliseconds.
    pub latest_bucket_start_ms: i64,
    /// Distinct chunks carrying the concept in the latest bucket.
    pub latest_count: u64,
    /// Concept count divided by all concept counts in the latest bucket.
    pub latest_share: f32,
    /// Mean concept share over the previous six present timeline buckets.
    pub baseline_share: f32,
    /// Latest share divided by baseline share.
    pub ratio: f32,
}

/// A bounded, high-confidence passage for one concept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisPassageDto {
    /// Concept identity.
    pub concept_uri: String,
    /// Preferred label from the vocabulary, falling back to the concept URI.
    pub label: String,
    /// Match confidence in 0 to 1.
    pub confidence: f32,
    /// The matching chunk, with provenance to open its source.
    pub passage: ThemePassageDto,
    /// Value of the configured `weight_by` facet, when present and numeric.
    pub facet_value: Option<f64>,
}

/// Complete concept analysis of one vocabulary and authorized scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisDto {
    /// Granularity selected from the dated input span.
    pub timeline_granularity: ConceptAnalysisGranularityDto,
    /// Non-empty timeline buckets in ascending UTC order.
    pub timeline: Vec<ConceptAnalysisTimelinePointDto>,
    /// Ranked source/concept matrix.
    pub matrix: ConceptAnalysisSourceMatrixDto,
    /// Strongly associated concept pairs.
    pub edges: Vec<ConceptAnalysisCooccurrenceEdgeDto>,
    /// Concepts flagged as emerging in the latest timeline bucket.
    pub emerging: Vec<ConceptAnalysisEmergingDto>,
    /// Up to five highest-confidence passages per concept.
    pub passages: Vec<ConceptAnalysisPassageDto>,
    /// Numeric provenance facet keys discovered in accepted hits.
    pub numeric_facets: Vec<String>,
    /// Number of distinct matched chunks.
    pub matched_chunks: u64,
    /// Number of distinct matched logical documents.
    pub matched_documents: u64,
    /// Number of accepted, distinct concept/chunk hits without a parsable date.
    pub undated_count: u64,
}

/// Concept analysis of a scope, or the typed reason there is none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisResponseDto {
    /// Typed outcome (`ready` or `noContent`).
    pub outcome: CorpusThemeOutcomeDto,
    /// Present only when the outcome is ready.
    pub analysis: Option<ConceptAnalysisDto>,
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
