use chrono::{DateTime, NaiveDate};
use serde_json::Value;

use crate::model::FacetType;

/// Unix values strictly above this cutoff are milliseconds; values at or below
/// it are seconds. Display metadata uses the same boundary.
pub(crate) const UNIX_MS_CUTOFF: i64 = 100_000_000_000;

/// A typed value extracted from one JSON Lines record field.
#[derive(Debug, Clone)]
pub enum FacetValue {
    /// A parsed date in Unix milliseconds, with its original representation.
    Date {
        /// Unix timestamp in milliseconds.
        unix_ms: i64,
        /// Original scalar representation.
        raw: String,
    },
    /// An opaque text value.
    Text(String),
    /// A finite numeric value.
    Number(f64),
    /// A lowercase, whitespace-normalized grouping value.
    Category(String),
}

impl PartialEq for FacetValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Date {
                    unix_ms: left,
                    raw: left_raw,
                },
                Self::Date {
                    unix_ms: right,
                    raw: right_raw,
                },
            ) => left == right && left_raw == right_raw,
            (Self::Text(left), Self::Text(right))
            | (Self::Category(left), Self::Category(right)) => left == right,
            (Self::Number(left), Self::Number(right)) => left.to_bits() == right.to_bits(),
            _ => false,
        }
    }
}

impl Eq for FacetValue {}

fn scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

fn normalized_text(raw: String) -> Option<String> {
    let text = raw.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn normalized_category(raw: String) -> Option<String> {
    let text = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    (!text.is_empty()).then_some(text)
}

/// Converts one JSON scalar to the requested facet type, returning `None` when
/// the value cannot be parsed.
pub(crate) fn parse_facet(value: &Value, facet_type: FacetType) -> Option<FacetValue> {
    match facet_type {
        FacetType::Date => {
            let raw = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                _ => return None,
            };
            Some(FacetValue::Date {
                unix_ms: parse_date(&raw)?,
                raw,
            })
        }
        FacetType::Text | FacetType::Category => {
            let raw = match value {
                Value::Array(items) => {
                    if items.is_empty() {
                        return None;
                    }
                    let mut parts = Vec::with_capacity(items.len());
                    for item in items {
                        let raw = scalar_text(item)?;
                        // Validate every element, including empty values, before joining.
                        match facet_type {
                            FacetType::Text => {
                                normalized_text(raw.clone())?;
                            }
                            FacetType::Category => {
                                normalized_category(raw.clone())?;
                            }
                            _ => unreachable!(),
                        }
                        parts.push(raw);
                    }
                    parts.join(" ")
                }
                _ => scalar_text(value)?,
            };
            let normalized = match facet_type {
                FacetType::Text => normalized_text(raw)?,
                FacetType::Category => normalized_category(raw)?,
                _ => unreachable!(),
            };
            Some(match facet_type {
                FacetType::Text => FacetValue::Text(normalized),
                FacetType::Category => FacetValue::Category(normalized),
                _ => unreachable!(),
            })
        }
        FacetType::Number => {
            let number = match value {
                Value::Number(number) => number.as_f64(),
                Value::String(text) => text.trim().parse::<f64>().ok(),
                _ => None,
            }?;
            number.is_finite().then_some(FacetValue::Number(number))
        }
    }
}

/// Parses a supported date representation to Unix milliseconds.
pub fn parse_date(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    if let Ok(value) = DateTime::parse_from_rfc3339(raw) {
        return Some(value.timestamp_millis());
    }
    if let Ok(value) = DateTime::parse_from_rfc2822(raw) {
        return Some(value.timestamp_millis());
    }
    if let Ok(value) = NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        return value
            .and_hms_opt(0, 0, 0)
            .map(|value| value.and_utc().timestamp_millis());
    }
    let value = raw.parse::<i64>().ok()?;
    if value.unsigned_abs() > UNIX_MS_CUTOFF.unsigned_abs() {
        Some(value)
    } else {
        value.checked_mul(1_000)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{parse_date, parse_facet};
    use crate::facets::FacetValue;
    use crate::model::FacetType;

    #[test]
    fn parses_supported_date_formats_to_unix_milliseconds() {
        let cases = [
            ("2023-11-14T22:13:20Z", 1_700_000_000_000),
            ("Tue, 14 Nov 2023 22:13:20 +0000", 1_700_000_000_000),
            ("2023-11-14", 1_699_920_000_000),
            ("1700000000", 1_700_000_000_000),
            ("1700000000123", 1_700_000_000_123),
        ];
        for (raw, expected) in cases {
            assert_eq!(parse_date(raw), Some(expected), "{raw}");
        }
    }

    #[test]
    fn typed_facets_keep_raw_dates_normalize_categories_and_parse_numbers() {
        assert_eq!(
            parse_facet(&json!("2023-11-14T22:13:20Z"), FacetType::Date),
            Some(FacetValue::Date {
                unix_ms: 1_700_000_000_000,
                raw: "2023-11-14T22:13:20Z".to_owned(),
            })
        );
        assert_eq!(
            parse_facet(&json!("  News   24 "), FacetType::Category),
            Some(FacetValue::Category("news 24".to_owned()))
        );
        assert_eq!(
            parse_facet(&json!(" https://example.test/1 "), FacetType::Text),
            Some(FacetValue::Text("https://example.test/1".to_owned()))
        );
        assert_eq!(
            parse_facet(&json!("12.5"), FacetType::Number),
            Some(FacetValue::Number(12.5))
        );
        assert_eq!(
            parse_facet(&json!([" Sports ", "News"]), FacetType::Category),
            Some(FacetValue::Category("sports news".to_owned()))
        );
        assert_eq!(parse_facet(&json!("not-a-number"), FacetType::Number), None);
    }

    #[test]
    fn arrays_reject_malformed_nested_and_empty_elements() {
        for value in [
            json!(["News", null]),
            json!(["News", {"bad": true}]),
            json!(["News", ["Sports"]]),
            json!(["News", " "]),
            json!([]),
        ] {
            assert_eq!(parse_facet(&value, FacetType::Category), None, "{value}");
        }
        assert_eq!(
            parse_facet(&json!([" Sports ", "News"]), FacetType::Category),
            Some(FacetValue::Category("sports news".to_owned()))
        );
    }

    #[test]
    fn rejects_invalid_dates() {
        for raw in ["", "not-a-date", "2023-02-30"] {
            assert_eq!(parse_date(raw), None, "{raw}");
        }
    }
}
