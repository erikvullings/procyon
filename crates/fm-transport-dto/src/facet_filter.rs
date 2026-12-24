//! Transport-neutral typed record-facet filters.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Operation applied to one persisted record facet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FacetFilterOpDto {
    /// Exact scalar equality.
    Eq,
    /// Membership or source include/exclude selection.
    In,
    /// Inclusive lower and/or upper bound.
    Range,
    /// Greater than or equal to a threshold.
    Gte,
    /// Less than or equal to a threshold.
    Lte,
}

/// Scalar values accepted in lists and range bounds. `Json` preserves malformed
/// nested input for validation instead of silently changing its shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum FacetScalarDto {
    /// Text, category, reference, or date representation.
    Text(String),
    /// Finite numeric threshold or equality value.
    Number(f64),
    /// Other JSON used only to report malformed nested input safely.
    #[schema(value_type = Object)]
    Json(serde_json::Value),
}

/// Inclusive range bounds for a date or numeric facet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FacetRangeDto {
    /// Inclusive lower bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<FacetScalarDto>,
    /// Inclusive upper bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<FacetScalarDto>,
}

/// Source/category include and exclude lists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FacetIncludeExcludeDto {
    /// Values to include; empty means no inclusion restriction.
    #[serde(default)]
    pub include: Vec<FacetScalarDto>,
    /// Values to exclude.
    #[serde(default)]
    pub exclude: Vec<FacetScalarDto>,
}

/// JSON-friendly value used by one facet predicate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum FacetFilterValueDto {
    /// Text, category, reference, or date representation.
    Text(String),
    /// Finite numeric threshold or equality value.
    Number(f64),
    /// Values for `In` membership.
    List(Vec<FacetScalarDto>),
    /// Inclusive range bounds.
    Range(FacetRangeDto),
    /// Source/category include and exclude lists.
    IncludeExclude(FacetIncludeExcludeDto),
}

// The existing DTO request contracts use Eq. Validation rejects non-finite
// numbers before these values reach retrieval.
impl Eq for FacetScalarDto {}
impl Eq for FacetFilterValueDto {}
impl Eq for FacetRangeDto {}
impl Eq for FacetIncludeExcludeDto {}

/// One typed predicate over a persisted record facet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FacetFilterDto {
    /// Canonical or configured facet key.
    pub key: String,
    /// Comparison operation.
    pub op: FacetFilterOpDto,
    /// Operation-specific value. Nested JSON values are validated by the worker.
    pub value: FacetFilterValueDto,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_values_distinguish_ranges_from_include_exclude() {
        let source: FacetFilterDto = serde_json::from_str(
            r#"{"key":"source","op":"in","value":{"include":["news"],"exclude":["social"]}}"#,
        )
        .expect("source filter");
        assert!(matches!(
            source.value,
            FacetFilterValueDto::IncludeExclude(_)
        ));
        let range: FacetFilterDto = serde_json::from_str(
            r#"{"key":"published_at","op":"range","value":{"min":1,"max":2}}"#,
        )
        .expect("range filter");
        assert!(matches!(range.value, FacetFilterValueDto::Range(_)));
    }
}
