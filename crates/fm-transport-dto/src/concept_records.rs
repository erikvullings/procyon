//! A concept's matches per record, with why each passage matched (task 0482).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{FacetFilterDto, PeriodDto, RagScopeDto, StanceFilterDto, VocabularyConceptPassageDto};

/// One record: a JSON Lines line, or a whole document when `record_line` is absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecordKeyDto {
    /// Logical document.
    pub document_id: String,
    /// One-based line of the record inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_line: Option<u64>,
}

/// What the rows are ordered by, largest or newest first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RecordSortDto {
    /// Strongest match.
    #[default]
    Strength,
    /// Number of matching chunks.
    Count,
    /// The record's date.
    Date,
    /// The record's reach.
    Reach,
}

/// Lists the records carrying a concept, or opens one of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptRecordsRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Vocabulary owning the concept.
    pub vocabulary_id: String,
    /// Concept whose matches, and its narrower concepts' matches, count.
    pub concept_uri: String,
    /// Row order.
    #[serde(default)]
    pub sort: RecordSortDto,
    /// Open this record with all its matching passages.
    #[serde(default)]
    pub record: Option<RecordKeyDto>,
    /// Typed record-facet predicates.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
    /// Leave the concept's narrower concepts out.
    #[serde(default)]
    pub exact: bool,
    /// Records must also carry this concept.
    #[serde(default)]
    pub also_concept_uri: Option<String>,
    /// Records of this source; an empty name means records that name none.
    #[serde(default)]
    pub source: Option<String>,
    /// Records dated in this period.
    #[serde(default)]
    pub period: Option<PeriodDto>,
    /// Numeric facet that "reach" sorts by.
    #[serde(default)]
    pub weight_key: Option<String>,
    /// Stance filter of the view.
    #[serde(default)]
    pub stance: Option<StanceFilterDto>,
}

/// One typed facet of a record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecordFacetDto {
    /// Facet name.
    pub key: String,
    /// `date`, `text`, `number` or `category`.
    pub kind: String,
    /// Numeric or date (Unix milliseconds) value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<f64>,
    /// Text value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// A matching passage and why it matched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecordPassageDto {
    /// The passage; an opened record carries the chunk's whole text.
    pub hit: VocabularyConceptPassageDto,
    /// `dense`, `lexical` or `fused`.
    pub evidence_kind: String,
    /// The concept label or example it was closest to.
    pub label: String,
    /// Its score.
    pub score: f32,
    /// The score the concept needs.
    pub threshold: f32,
}

/// One record that carries the concept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptRecordDto {
    /// Record identity.
    pub key: RecordKeyDto,
    /// File title.
    pub title: String,
    /// Authorized source holding it.
    pub source_id: String,
    /// Typed facets.
    pub facets: Vec<RecordFacetDto>,
    /// Chunks of the record carrying the concept.
    pub matching_chunks: u32,
    /// All chunks of the record.
    pub total_chunks: u32,
    /// Strongest match.
    pub confidence: f32,
    /// The strongest passage, or all of them in document order for an opened record.
    pub passages: Vec<RecordPassageDto>,
}

/// The records of one concept.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptRecordsDto {
    /// Rows in the requested order.
    pub records: Vec<ConceptRecordDto>,
    /// Records that matched, including those not listed.
    pub total_records: u64,
}

/// Asks which sentence of a passage is closest to a concept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BestSentenceRequestDto {
    /// Workspace of the caller.
    pub workspace_id: Uuid,
    /// Vocabulary owning the concept.
    pub vocabulary_id: String,
    /// Concept the passage matched.
    pub concept_uri: String,
    /// The passage text.
    pub text: String,
}

/// The closest sentence.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BestSentenceDto {
    /// A substring of the passage, when it has a sentence to choose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sentence: Option<String>,
}
