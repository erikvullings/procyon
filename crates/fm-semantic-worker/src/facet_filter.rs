//! Typed structured-record facet filters shared by retrieval and theme analysis.
//!
//! Filters are applied to persisted `record_facets` rows, never to chunk text.
//! SQL is built from bound parameters; keys and values remain data.

use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

/// Maximum filters accepted in one request.
pub const MAX_FACET_FILTERS: usize = 32;
/// Maximum scalar values accepted by one list filter.
pub const MAX_FACET_VALUES: usize = 256;
/// Maximum facet key and scalar text sizes.
pub const MAX_FACET_TEXT_BYTES: usize = 8 * 1024;
/// Highest SQLite bind-variable index supported by the bundled default build.
/// Query base parameters count through the starting index used by `facet_sql`.
pub const MAX_SQLITE_BIND_PARAMETERS: usize = 32_766;
/// First facet bind parameter after the eleven catalog visibility parameters
/// (`?1` through `?11`) in `CatalogReader` knowledge queries.
pub const CATALOG_VISIBILITY_FACET_PARAMETER_START: usize = 12;

/// Operation applied to one stored facet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FacetFilterOp {
    /// Exact scalar equality.
    Eq,
    /// Membership in a list, or source include/exclude selection.
    In,
    /// Inclusive lower and/or upper bound.
    Range,
    /// Greater than or equal to a threshold.
    Gte,
    /// Less than or equal to a threshold.
    Lte,
}

/// JSON-friendly operation value. Dates and numeric thresholds use numbers or
/// parseable text; source selection uses `include`/`exclude` lists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum FacetFilterValue {
    /// Text, category, reference, or date representation.
    Text(String),
    /// Finite numeric threshold or equality value.
    Number(f64),
    /// Values for `In` membership.
    List(Vec<FacetFilterValue>),
    /// Inclusive range bounds; either side may be open.
    Range {
        /// Inclusive lower bound.
        min: Option<Box<FacetFilterValue>>,
        /// Inclusive upper bound.
        max: Option<Box<FacetFilterValue>>,
    },
    /// Include and exclude lists for source/category selection.
    IncludeExclude {
        /// Values to include; empty means no inclusion restriction.
        #[serde(default)]
        include: Vec<FacetFilterValue>,
        /// Values to exclude.
        #[serde(default)]
        exclude: Vec<FacetFilterValue>,
    },
}

/// One typed predicate over a record's persisted facets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FacetFilter {
    /// Canonical or configured facet key.
    pub key: String,
    /// Comparison operation.
    pub op: FacetFilterOp,
    /// Operation-specific value.
    pub value: FacetFilterValue,
}

// Filter values are finite numbers by validation. Eq is needed by the existing
// canonical request/plan contracts; malformed NaN values are rejected before use.
impl Eq for FacetFilterValue {}
impl Eq for FacetFilter {}

/// Invalid filter shape or value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FacetFilterError {
    /// The filter exceeds a bound or has an incompatible value shape.
    #[error("invalid facet filter")]
    Invalid,
}

impl FacetFilter {
    /// Validates this predicate without touching the catalog.
    ///
    /// # Errors
    ///
    /// Returns [`FacetFilterError::Invalid`] for unsafe keys, non-finite
    /// numbers, nested/malformed values, or incompatible operations.
    pub fn validate(&self) -> Result<(), FacetFilterError> {
        if self.key.trim().is_empty()
            || self.key.len() > MAX_FACET_TEXT_BYTES
            || self.key.chars().any(|c| c == '\0' || c.is_control())
        {
            return Err(FacetFilterError::Invalid);
        }
        match self.op {
            FacetFilterOp::Eq => validate_scalar(&self.value)?,
            FacetFilterOp::Gte | FacetFilterOp::Lte => {
                validate_scalar(&self.value)?;
                if numeric_alternatives(&self.value).is_empty() {
                    return Err(FacetFilterError::Invalid);
                }
            }
            FacetFilterOp::Range => {
                let FacetFilterValue::Range { min, max } = &self.value else {
                    return Err(FacetFilterError::Invalid);
                };
                if min.is_none() && max.is_none() {
                    return Err(FacetFilterError::Invalid);
                }
                for bound in [min, max].into_iter().flatten() {
                    validate_scalar(bound)?;
                    if numeric_alternatives(bound).is_empty() {
                        return Err(FacetFilterError::Invalid);
                    }
                }
                validate_range_order(min.as_deref(), max.as_deref())?;
            }
            FacetFilterOp::In => match &self.value {
                FacetFilterValue::List(values) => validate_list(values)?,
                FacetFilterValue::IncludeExclude { include, exclude } => {
                    validate_list(include)?;
                    validate_list(exclude)?;
                    if include.is_empty() && exclude.is_empty() {
                        return Err(FacetFilterError::Invalid);
                    }
                }
                _ => return Err(FacetFilterError::Invalid),
            },
        }
        Ok(())
    }
}

/// Validates a bounded filter list. An empty list means no facet restriction.
///
/// The generic host/worker check uses the highest base-parameter start of any
/// facet-bearing statement. A request accepted here therefore also fits the
/// corpus (4) and vocabulary (6) statements; their exact compilation still
/// checks the actual budget at execution.
///
/// # Errors
///
/// Returns [`FacetFilterError::Invalid`] when a filter or bound is invalid.
pub fn validate_facet_filters(filters: &[FacetFilter]) -> Result<(), FacetFilterError> {
    // Validate the complete generated statement, not only each filter in isolation. Use the
    // strictest base offset (knowledge's eleven visibility parameters) so no host path can
    // accept a filter set that a real statement later rejects for SQLite's variable budget.
    compile_facet_sql("r", filters, CATALOG_VISIBILITY_FACET_PARAMETER_START).map(|_| ())
}

fn validate_scalar(value: &FacetFilterValue) -> Result<(), FacetFilterError> {
    match value {
        FacetFilterValue::Text(text) => {
            if text.trim().is_empty() || text.len() > MAX_FACET_TEXT_BYTES {
                return Err(FacetFilterError::Invalid);
            }
        }
        FacetFilterValue::Number(number) if number.is_finite() => {}
        _ => return Err(FacetFilterError::Invalid),
    }
    Ok(())
}

fn validate_list(values: &[FacetFilterValue]) -> Result<(), FacetFilterError> {
    if values.len() > MAX_FACET_VALUES {
        return Err(FacetFilterError::Invalid);
    }
    for value in values {
        validate_scalar(value)?;
    }
    Ok(())
}

fn numeric_text(text: &str) -> Option<f64> {
    let number = text.trim().parse::<f64>().ok()?;
    number.is_finite().then_some(number)
}

fn date_value(text: &str) -> Option<i64> {
    fm_semantic_conversion::parse_date(text)
}

fn number_as_date(number: f64) -> Option<i64> {
    if number.fract() != 0.0 || number < i64::MIN as f64 || number > i64::MAX as f64 {
        return None;
    }
    date_value(&number.to_string())
}

/// Numeric/date interpretations of one scalar, used for thresholds and ranges.
fn numeric_alternatives(value: &FacetFilterValue) -> Vec<(&'static str, Value)> {
    match value {
        FacetFilterValue::Text(text) => {
            let mut values = Vec::new();
            if let Some(milliseconds) = date_value(text) {
                values.push(("date", Value::Integer(milliseconds)));
            }
            if let Some(number) = numeric_text(text) {
                values.push(("number", Value::Real(number)));
            }
            values
        }
        FacetFilterValue::Number(number) => {
            let mut values = Vec::new();
            if let Some(milliseconds) = number_as_date(*number) {
                values.push(("date", Value::Integer(milliseconds)));
            }
            values.push(("number", Value::Real(*number)));
            values
        }
        _ => Vec::new(),
    }
}

fn validate_range_order(
    min: Option<&FacetFilterValue>,
    max: Option<&FacetFilterValue>,
) -> Result<(), FacetFilterError> {
    let (Some(min), Some(max)) = (min, max) else {
        return Ok(());
    };
    let min_values = numeric_alternatives(min);
    let max_values = numeric_alternatives(max);
    let mut shared_kind = false;
    for (kind, lower) in min_values {
        if let Some((_, upper)) = max_values.iter().find(|(candidate, _)| *candidate == kind) {
            shared_kind = true;
            let lower = match lower {
                Value::Integer(value) => value as f64,
                Value::Real(value) => value,
                _ => continue,
            };
            let upper = match upper {
                Value::Integer(value) => *value as f64,
                Value::Real(value) => *value,
                _ => continue,
            };
            if lower > upper {
                return Err(FacetFilterError::Invalid);
            }
        }
    }
    if !shared_kind {
        return Err(FacetFilterError::Invalid);
    }
    Ok(())
}

fn normalized_category(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

struct SqlBuilder {
    next: usize,
    params: Vec<Value>,
}

impl SqlBuilder {
    fn new(start: usize) -> Self {
        Self {
            next: start,
            params: Vec::new(),
        }
    }

    fn param(&mut self, value: Value) -> String {
        let parameter = format!("?{}", self.next);
        self.next += 1;
        self.params.push(value);
        parameter
    }

    fn ensure_budget(&self) -> Result<(), FacetFilterError> {
        if self.next.saturating_sub(1) > MAX_SQLITE_BIND_PARAMETERS {
            return Err(FacetFilterError::Invalid);
        }
        Ok(())
    }

    fn equality_alternatives(
        &mut self,
        value: &FacetFilterValue,
    ) -> Result<Vec<String>, FacetFilterError> {
        validate_scalar(value)?;
        let mut alternatives = Vec::new();
        for (kind, number) in numeric_alternatives(value) {
            let parameter = self.param(number);
            alternatives.push(format!("(f.type = '{kind}' AND f.value_num = {parameter})"));
        }
        if let FacetFilterValue::Text(text) = value {
            let text_parameter = self.param(Value::Text(text.trim().to_owned()));
            alternatives.push(format!(
                "(f.type = 'text' AND f.value_text = {text_parameter})"
            ));
            let category_parameter = self.param(Value::Text(normalized_category(text)));
            alternatives.push(format!(
                "(f.type = 'category' AND f.value_text = {category_parameter})"
            ));
            if date_value(text).is_some() {
                let raw_parameter = self.param(Value::Text(text.trim().to_owned()));
                alternatives.push(format!(
                    "(f.type = 'date' AND f.value_text = {raw_parameter})"
                ));
            }
        }
        Ok(alternatives)
    }

    fn threshold_alternatives(
        &mut self,
        value: &FacetFilterValue,
        operator: &str,
    ) -> Result<Vec<String>, FacetFilterError> {
        validate_scalar(value)?;
        let alternatives = numeric_alternatives(value)
            .into_iter()
            .map(|(kind, number)| {
                let parameter = self.param(number);
                format!("(f.type = '{kind}' AND f.value_num {operator} {parameter})")
            })
            .collect();
        Ok(alternatives)
    }

    fn range_condition(
        &mut self,
        min: &Option<Box<FacetFilterValue>>,
        max: &Option<Box<FacetFilterValue>>,
    ) -> Result<String, FacetFilterError> {
        let min = min.as_deref();
        let max = max.as_deref();
        if let Some(value) = min {
            validate_scalar(value)?;
        }
        if let Some(value) = max {
            validate_scalar(value)?;
        }
        let min_values = min.map(numeric_alternatives).unwrap_or_default();
        let max_values = max.map(numeric_alternatives).unwrap_or_default();
        let two_sided = min.is_some() && max.is_some();
        let mut kinds = if two_sided {
            // A supplied bound must remain a bound on the same kind on both sides.
            // In particular, an integral number must not acquire a one-sided date
            // predicate merely because the other bound is fractional and numeric-only.
            min_values
                .iter()
                .filter(|(kind, _)| max_values.iter().any(|(candidate, _)| candidate == kind))
                .map(|(kind, _)| *kind)
                .collect::<Vec<_>>()
        } else {
            min_values
                .iter()
                .chain(max_values.iter())
                .map(|(kind, _)| *kind)
                .collect::<Vec<_>>()
        };
        kinds.sort_unstable();
        kinds.dedup();
        let mut conditions = Vec::new();
        for kind in kinds {
            let mut parts = Vec::new();
            for (bound, operator) in [(min_values.as_slice(), ">="), (max_values.as_slice(), "<=")]
            {
                if let Some((_, value)) = bound.iter().find(|(candidate, _)| *candidate == kind) {
                    let parameter = self.param(value.clone());
                    parts.push(format!("f.value_num {operator} {parameter}"));
                }
            }
            if !parts.is_empty() {
                conditions.push(format!("(f.type = '{kind}' AND {})", parts.join(" AND ")));
            }
        }
        if conditions.is_empty() {
            return Err(FacetFilterError::Invalid);
        }
        Ok(format!("({})", conditions.join(" OR ")))
    }

    fn filter(&mut self, alias: &str, filter: &FacetFilter) -> Result<String, FacetFilterError> {
        filter.validate()?;
        // An empty membership list is a valid predicate that matches nothing. Return before
        // allocating the facet key so the SQL and the parameter vector stay in sync.
        if filter.op == FacetFilterOp::In
            && matches!(&filter.value, FacetFilterValue::List(values) if values.is_empty())
        {
            return Ok("0".into());
        }
        let key = self.param(Value::Text(filter.key.clone()));
        let from =
            format!("FROM record_facets f WHERE f.record_id = {alias}.record_id AND f.key = {key}");
        match filter.op {
            FacetFilterOp::Eq => {
                let alternatives = self.equality_alternatives(&filter.value)?;
                Ok(format!(
                    "EXISTS (SELECT 1 {from} AND ({}))",
                    alternatives.join(" OR ")
                ))
            }
            FacetFilterOp::In => match &filter.value {
                FacetFilterValue::List(values) => {
                    let mut alternatives = Vec::new();
                    for value in values {
                        alternatives.extend(self.equality_alternatives(value)?);
                    }
                    Ok(format!(
                        "EXISTS (SELECT 1 {from} AND ({}))",
                        alternatives.join(" OR ")
                    ))
                }
                FacetFilterValue::IncludeExclude { include, exclude } => {
                    let include_condition = if include.is_empty() {
                        "1=1".into()
                    } else {
                        let mut alternatives = Vec::new();
                        for value in include {
                            alternatives.extend(self.equality_alternatives(value)?);
                        }
                        format!(
                            "EXISTS (SELECT 1 {from} AND ({}))",
                            alternatives.join(" OR ")
                        )
                    };
                    let exclude_condition = if exclude.is_empty() {
                        "1=1".into()
                    } else {
                        let mut alternatives = Vec::new();
                        for value in exclude {
                            alternatives.extend(self.equality_alternatives(value)?);
                        }
                        format!(
                            "NOT EXISTS (SELECT 1 {from} AND ({}))",
                            alternatives.join(" OR ")
                        )
                    };
                    Ok(format!("({include_condition} AND {exclude_condition})"))
                }
                _ => Err(FacetFilterError::Invalid),
            },
            FacetFilterOp::Gte | FacetFilterOp::Lte => {
                let operator = if filter.op == FacetFilterOp::Gte {
                    ">="
                } else {
                    "<="
                };
                let alternatives = self.threshold_alternatives(&filter.value, operator)?;
                if alternatives.is_empty() {
                    return Err(FacetFilterError::Invalid);
                }
                Ok(format!(
                    "EXISTS (SELECT 1 {from} AND ({}))",
                    alternatives.join(" OR ")
                ))
            }
            FacetFilterOp::Range => {
                let FacetFilterValue::Range { min, max } = &filter.value else {
                    return Err(FacetFilterError::Invalid);
                };
                let range = self.range_condition(min, max)?;
                Ok(format!("EXISTS (SELECT 1 {from} AND {range})"))
            }
        }
    }
}

/// SQL predicate and its bound values for one record alias.
pub(crate) struct FacetSql {
    /// SQL condition; `1=1` for an empty filter list.
    pub(crate) condition: String,
    /// Values consumed by the numbered parameters in `condition`.
    pub(crate) params: Vec<Value>,
}

/// Compiles filters into a correlated predicate over `record_facets`.
pub(crate) fn facet_sql(
    alias: &str,
    filters: &[FacetFilter],
    start_parameter: usize,
) -> Result<FacetSql, FacetFilterError> {
    compile_facet_sql(alias, filters, start_parameter)
}

fn compile_facet_sql(
    alias: &str,
    filters: &[FacetFilter],
    start_parameter: usize,
) -> Result<FacetSql, FacetFilterError> {
    if filters.len() > MAX_FACET_FILTERS || start_parameter == 0 {
        return Err(FacetFilterError::Invalid);
    }
    let mut builder = SqlBuilder::new(start_parameter);
    let conditions = filters
        .iter()
        .map(|filter| builder.filter(alias, filter))
        .collect::<Result<Vec<_>, _>>()?;
    // `start_parameter - 1` base parameters already occupy lower indexes.
    builder.ensure_budget()?;
    Ok(FacetSql {
        condition: if conditions.is_empty() {
            "1=1".into()
        } else {
            conditions.join(" AND ")
        },
        params: builder.params,
    })
}

pub(crate) fn facet_filter_to_wire(filter: &FacetFilter) -> fm_semantic_protocol::v1::FacetFilter {
    fn value_to_wire(value: &FacetFilterValue) -> fm_semantic_protocol::v1::FacetFilterValue {
        use fm_semantic_protocol::v1::facet_filter_value::Kind;

        let kind = match value {
            FacetFilterValue::Text(value) => Kind::Text(value.clone()),
            FacetFilterValue::Number(value) => Kind::Number(*value),
            FacetFilterValue::List(values) => {
                Kind::List(fm_semantic_protocol::v1::FacetFilterValueList {
                    values: values.iter().map(value_to_wire).collect(),
                })
            }
            FacetFilterValue::Range { min, max } => {
                Kind::Range(Box::new(fm_semantic_protocol::v1::FacetRange {
                    min: min.as_deref().map(|value| Box::new(value_to_wire(value))),
                    max: max.as_deref().map(|value| Box::new(value_to_wire(value))),
                }))
            }
            FacetFilterValue::IncludeExclude { include, exclude } => {
                Kind::IncludeExclude(fm_semantic_protocol::v1::FacetIncludeExclude {
                    include: include.iter().map(value_to_wire).collect(),
                    exclude: exclude.iter().map(value_to_wire).collect(),
                })
            }
        };
        fm_semantic_protocol::v1::FacetFilterValue { kind: Some(kind) }
    }

    fm_semantic_protocol::v1::FacetFilter {
        key: filter.key.clone(),
        op: match filter.op {
            FacetFilterOp::Eq => fm_semantic_protocol::v1::FacetFilterOp::Eq,
            FacetFilterOp::In => fm_semantic_protocol::v1::FacetFilterOp::In,
            FacetFilterOp::Range => fm_semantic_protocol::v1::FacetFilterOp::Range,
            FacetFilterOp::Gte => fm_semantic_protocol::v1::FacetFilterOp::Gte,
            FacetFilterOp::Lte => fm_semantic_protocol::v1::FacetFilterOp::Lte,
        } as i32,
        value: Some(value_to_wire(&filter.value)),
    }
}

pub(crate) fn facet_filter_from_wire(
    filter: fm_semantic_protocol::v1::FacetFilter,
) -> Result<FacetFilter, FacetFilterError> {
    fn value_from_wire(
        value: fm_semantic_protocol::v1::FacetFilterValue,
    ) -> Result<FacetFilterValue, FacetFilterError> {
        use fm_semantic_protocol::v1::facet_filter_value::Kind;

        match value.kind.ok_or(FacetFilterError::Invalid)? {
            Kind::Text(value) => Ok(FacetFilterValue::Text(value)),
            Kind::Number(value) => Ok(FacetFilterValue::Number(value)),
            Kind::List(values) => Ok(FacetFilterValue::List(
                values
                    .values
                    .into_iter()
                    .map(value_from_wire)
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            Kind::Range(range) => Ok(FacetFilterValue::Range {
                min: range
                    .min
                    .map(|value| value_from_wire(*value).map(Box::new))
                    .transpose()?,
                max: range
                    .max
                    .map(|value| value_from_wire(*value).map(Box::new))
                    .transpose()?,
            }),
            Kind::IncludeExclude(selection) => Ok(FacetFilterValue::IncludeExclude {
                include: selection
                    .include
                    .into_iter()
                    .map(value_from_wire)
                    .collect::<Result<Vec<_>, _>>()?,
                exclude: selection
                    .exclude
                    .into_iter()
                    .map(value_from_wire)
                    .collect::<Result<Vec<_>, _>>()?,
            }),
        }
    }

    let op = match fm_semantic_protocol::v1::FacetFilterOp::try_from(filter.op)
        .map_err(|_| FacetFilterError::Invalid)?
    {
        fm_semantic_protocol::v1::FacetFilterOp::Eq => FacetFilterOp::Eq,
        fm_semantic_protocol::v1::FacetFilterOp::In => FacetFilterOp::In,
        fm_semantic_protocol::v1::FacetFilterOp::Range => FacetFilterOp::Range,
        fm_semantic_protocol::v1::FacetFilterOp::Gte => FacetFilterOp::Gte,
        fm_semantic_protocol::v1::FacetFilterOp::Lte => FacetFilterOp::Lte,
        fm_semantic_protocol::v1::FacetFilterOp::Unspecified => {
            return Err(FacetFilterError::Invalid);
        }
    };
    Ok(FacetFilter {
        key: filter.key,
        op,
        value: value_from_wire(filter.value.ok_or(FacetFilterError::Invalid)?)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_and_empty_filter_shapes_without_panicking() {
        let invalid = [
            FacetFilter {
                key: String::new(),
                op: FacetFilterOp::Eq,
                value: FacetFilterValue::Text("x".into()),
            },
            FacetFilter {
                key: "views".into(),
                op: FacetFilterOp::Gte,
                value: FacetFilterValue::Number(f64::NAN),
            },
            FacetFilter {
                key: "published_at".into(),
                op: FacetFilterOp::Range,
                value: FacetFilterValue::Range {
                    min: None,
                    max: None,
                },
            },
            FacetFilter {
                key: "source".into(),
                op: FacetFilterOp::In,
                value: FacetFilterValue::IncludeExclude {
                    include: Vec::new(),
                    exclude: Vec::new(),
                },
            },
        ];
        for filter in invalid {
            assert!(filter.validate().is_err());
        }
        assert!(validate_facet_filters(&[]).is_ok());
        assert_eq!(
            facet_sql("r", &[], 2).expect("empty filters").condition,
            "1=1"
        );
        let empty_in = FacetFilter {
            key: "source".into(),
            op: FacetFilterOp::In,
            value: FacetFilterValue::List(Vec::new()),
        };
        assert!(empty_in.validate().is_ok());
        let sql = facet_sql("r", &[empty_in], 2).expect("empty membership");
        assert_eq!(sql.condition, "0");
        assert!(
            sql.params.is_empty(),
            "empty membership must not bind its key"
        );
    }

    #[test]
    fn json_values_distinguish_ranges_from_include_exclude() {
        let source: FacetFilter = serde_json::from_str(
            r#"{"key":"source","op":"in","value":{"include":["news"],"exclude":["social"]}}"#,
        )
        .expect("source filter");
        assert!(matches!(
            source.value,
            FacetFilterValue::IncludeExclude { .. }
        ));
        let range: FacetFilter = serde_json::from_str(
            r#"{"key":"published_at","op":"range","value":{"min":1,"max":2}}"#,
        )
        .expect("range filter");
        assert!(matches!(range.value, FacetFilterValue::Range { .. }));
    }

    #[test]
    fn include_exclude_json_defaults_missing_sides_and_round_trips() {
        for (source, include_len, exclude_len) in [
            (r#"{"include":["news"]}"#, 1, 0),
            (r#"{"exclude":["social"]}"#, 0, 1),
        ] {
            let value: FacetFilterValue = serde_json::from_str(source).expect("legacy selection");
            let FacetFilterValue::IncludeExclude { include, exclude } = &value else {
                panic!("expected include/exclude selection");
            };
            assert_eq!(include.len(), include_len);
            assert_eq!(exclude.len(), exclude_len);
            let encoded = serde_json::to_string(&value).expect("serialize selection");
            let decoded: FacetFilterValue =
                serde_json::from_str(&encoded).expect("round-trip selection");
            assert_eq!(decoded, value);
        }
    }

    #[test]
    fn fractional_range_bounds_stay_bounded_and_use_one_consistent_interpretation() {
        let filter = FacetFilter {
            key: "views".into(),
            op: FacetFilterOp::Range,
            value: FacetFilterValue::Range {
                min: Some(Box::new(FacetFilterValue::Number(10.0))),
                max: Some(Box::new(FacetFilterValue::Number(100.5))),
            },
        };

        let sql = facet_sql("r", &[filter], 2).expect("compatible numeric bounds");
        assert!(!sql.condition.contains("f.type = 'date'"));
        assert!(sql.condition.contains("f.value_num >="));
        assert!(sql.condition.contains("f.value_num <="));
        assert_eq!(sql.params.len(), 3, "key plus two supplied bounds");
    }

    #[test]
    fn disjoint_mixed_range_bounds_are_rejected_instead_of_opening_either_side() {
        let filter = FacetFilter {
            key: "published_at".into(),
            op: FacetFilterOp::Range,
            value: FacetFilterValue::Range {
                min: Some(Box::new(FacetFilterValue::Text("2024-01-01".into()))),
                max: Some(Box::new(FacetFilterValue::Number(100.5))),
            },
        };

        assert!(filter.validate().is_err());
        assert!(facet_sql("r", &[filter], 2).is_err());
    }

    #[test]
    fn maximum_include_exclude_filters_exceed_the_sqlite_budget_and_are_rejected() {
        let filter = FacetFilter {
            key: "source".into(),
            op: FacetFilterOp::In,
            value: FacetFilterValue::IncludeExclude {
                // Numeric-looking text has date, number, text and category alternatives,
                // producing the worst case of five parameters per scalar.
                include: vec![FacetFilterValue::Text("1".into()); MAX_FACET_VALUES],
                exclude: vec![FacetFilterValue::Text("1".into()); MAX_FACET_VALUES],
            },
        };
        let filters = vec![filter; MAX_FACET_FILTERS];

        assert!(validate_facet_filters(&filters).is_err());
        assert!(facet_sql("r", &filters, 12).is_err());
    }

    #[test]
    fn sqlite_budget_includes_the_query_base_parameters() {
        let filter = FacetFilter {
            key: "source".into(),
            op: FacetFilterOp::Eq,
            value: FacetFilterValue::Text("news".into()),
        };
        // One key plus text and normalized-category values: three parameters.
        assert!(
            facet_sql(
                "r",
                std::slice::from_ref(&filter),
                MAX_SQLITE_BIND_PARAMETERS - 2
            )
            .is_ok()
        );
        assert!(
            facet_sql(
                "r",
                std::slice::from_ref(&filter),
                MAX_SQLITE_BIND_PARAMETERS - 1
            )
            .is_err()
        );
    }

    #[test]
    fn source_include_exclude_and_ranges_compile_with_bound_values() {
        let filters = vec![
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
                    include: vec![FacetFilterValue::Text("news".into())],
                    exclude: vec![FacetFilterValue::Text("social".into())],
                },
            },
        ];
        let sql = facet_sql("r", &filters, 2).expect("valid filters");
        assert!(sql.condition.contains("record_facets"));
        assert!(sql.condition.contains("NOT EXISTS"));
        assert!(!sql.params.is_empty());
    }
}
