//! Aggregated concept counts over time, sources and each other (task 0481).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{FacetFilterDto, RagScopeDto};

/// Which passages a verdict may still count: passages judged as something else are left out,
/// unjudged ones stay. `unverified` leaves out every judged passage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StanceFilterDto {
    /// Keep passages judged to promote the concept.
    Promotes,
    /// Keep neutral reports.
    NeutralReport,
    /// Keep refutations.
    Refutes,
    /// Keep passages judged unrelated.
    Unrelated,
    /// Keep only unjudged passages.
    Unverified,
}

/// An inclusive range of Unix milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PeriodDto {
    /// First moment.
    pub from_ms: i64,
    /// Last moment.
    pub to_ms: i64,
}

/// Asks for the aggregates of one scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Vocabulary whose labels are counted.
    pub vocabulary_id: String,
    /// Break this concept down into its narrower ones; otherwise the top concepts.
    #[serde(default)]
    pub focus: Option<String>,
    /// Limit every panel but the timeline to this period.
    #[serde(default)]
    pub period: Option<PeriodDto>,
    /// Numeric facet that weighs records.
    #[serde(default)]
    pub weight_key: Option<String>,
    /// Stance filter of the view.
    #[serde(default)]
    pub stance: Option<StanceFilterDto>,
    /// Typed record-facet predicates.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
}

/// Records and their summed weight.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RecordVolumeDto {
    /// Records.
    pub records: u64,
    /// Sum of the weighing facet.
    pub weight: f64,
}

/// A concept and its volume.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptVolumeDto {
    /// Concept.
    pub concept_uri: String,
    /// Volume.
    pub volume: RecordVolumeDto,
}

/// One concept in one bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TimelinePointDto {
    /// Start of the bucket, Unix milliseconds.
    pub start_ms: i64,
    /// Concept.
    pub concept_uri: String,
    /// Volume.
    pub volume: RecordVolumeDto,
}

/// One source and its concept volumes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceRowDto {
    /// Source facet, absent for records that name none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Records of the source carrying any column concept.
    pub total: RecordVolumeDto,
    /// Non-empty cells.
    pub cells: Vec<ConceptVolumeDto>,
}

/// Two concepts found together more often than chance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptPairDto {
    /// One concept.
    pub first: String,
    /// The other.
    pub second: String,
    /// Records carrying both.
    pub records: u64,
    /// P(both) / (P(first) P(second)).
    pub lift: f64,
}

/// A concept whose share in the latest bucket rose above its baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EmergingConceptDto {
    /// Concept.
    pub concept_uri: String,
    /// Records in the latest bucket.
    pub records: u64,
    /// Share of the bucket's records.
    pub share: f64,
    /// Mean share of the buckets before.
    pub baseline: f64,
}

/// The aggregates of one scope.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisDto {
    /// `day`, `week` or `month`.
    pub bucket: String,
    /// Ordered by bucket.
    pub timeline: Vec<TimelinePointDto>,
    /// Columns, most records first.
    pub concepts: Vec<ConceptVolumeDto>,
    /// Largest sources first.
    pub sources: Vec<SourceRowDto>,
    /// Edges, highest lift first.
    pub pairs: Vec<ConceptPairDto>,
    /// Latest-bucket risers.
    pub emerging: Vec<EmergingConceptDto>,
    /// Start of the latest bucket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_bucket_ms: Option<i64>,
    /// Records carrying a column concept in the period.
    pub matching_records: u64,
    /// Matching records without a date.
    pub undated_records: u64,
    /// Numeric facet keys that can weigh records.
    pub numeric_keys: Vec<String>,
    /// Display label of every concept named above.
    pub labels: BTreeMap<String, String>,
}
