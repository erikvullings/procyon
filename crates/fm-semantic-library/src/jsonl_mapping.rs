//! Which keys of a JSON Lines record a user chose to index.

use serde::{Deserialize, Serialize};

/// Type of a typed JSON Lines record facet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FacetType {
    /// A date parsed to Unix milliseconds.
    Date,
    /// An opaque string, such as a reference.
    Text,
    /// A numeric value suitable for ranges and thresholds.
    Number,
    /// A normalized string suitable for grouping.
    Category,
}

/// Per-root choice of JSON Lines keys, set when a single `.jsonl` file is
/// enrolled.
///
/// This mirrors the converter's own mapping; the library layer cannot depend on
/// the conversion crate, so the host serialises this value as JSON into the
/// ingestion metadata and the worker parses it into the converter's type. Both
/// share the same field names, which is the whole contract.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct JsonlRecordMapping {
    /// Key holding the record title.
    pub title: Option<String>,
    /// Keys whose text forms the searchable body, in order.
    pub body: Vec<String>,
    /// Key naming where the record came from (channel, site, author).
    pub source: Option<String>,
    /// Key holding a reference back to the original (URL, id).
    pub reference: Option<String>,
    /// Key holding the publication date.
    pub date: Option<String>,
    /// Further keys kept as `key: value` lines after the body.
    pub extra: Vec<String>,
    /// Additional keys stored as typed facets, never added to embedded text.
    pub facets: Vec<(String, FacetType)>,
    /// Keys stored with each record and shown beside its passages, never indexed.
    pub keep: Vec<String>,
}

impl JsonlRecordMapping {
    /// Most keys one mapping may name.
    pub const MAX_KEYS: usize = 64;
    /// Longest key path accepted.
    pub const MAX_KEY_CHARS: usize = 256;

    /// Checks that the mapping is usable and bounded.
    ///
    /// # Errors
    ///
    /// Returns a description of the first problem found.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.title.is_none() && self.body.is_empty() {
            return Err("a mapping needs a title key or at least one body key");
        }
        let keys = self
            .title
            .iter()
            .chain(&self.source)
            .chain(&self.reference)
            .chain(&self.date)
            .chain(&self.body)
            .chain(&self.extra)
            .chain(self.facets.iter().map(|(key, _)| key))
            .chain(&self.keep)
            .collect::<Vec<_>>();
        if keys.len() > Self::MAX_KEYS {
            return Err("a mapping names too many keys");
        }
        if keys.iter().any(|key| key.trim().is_empty()) {
            return Err("a mapped key is blank");
        }
        if keys
            .iter()
            .any(|key| key.chars().count() > Self::MAX_KEY_CHARS)
        {
            return Err("a mapped key is too long");
        }

        let body_or_extra = |key: &str| {
            self.body
                .iter()
                .chain(&self.extra)
                .any(|candidate| candidate == key)
        };
        let facet_searchable = |key: &str| self.title.as_deref() == Some(key) || body_or_extra(key);
        let standard = [
            ("published_at", self.date.as_deref(), FacetType::Date),
            ("source", self.source.as_deref(), FacetType::Category),
            ("reference", self.reference.as_deref(), FacetType::Text),
        ];
        let mut custom_keys = std::collections::BTreeSet::new();
        for (key, _) in &self.facets {
            if key.bytes().any(|byte| byte.is_ascii_control()) {
                return Err("a facet key contains a control character");
            }
            if !custom_keys.insert(key.as_str()) {
                return Err("a facet key is configured more than once");
            }
            if facet_searchable(key) {
                return Err("a facet key cannot also be a title, body or extra key");
            }
            let mut matching_output = None;
            for (output, source_key, _) in standard {
                if source_key == Some(key.as_str()) && matching_output.replace(output).is_some() {
                    return Err("a facet key has overlapping standard mappings");
                }
            }
            if let Some(output) = matching_output {
                if matches!(key.as_str(), "published_at" | "source" | "reference") && output != key
                {
                    return Err("a custom facet key collides with a canonical facet");
                }
                continue;
            }
            if standard
                .iter()
                .any(|(output, source_key, _)| *output == key.as_str() && source_key.is_some())
            {
                return Err("a custom facet key collides with a canonical facet");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mapping_needs_a_title_or_body_and_bounded_non_blank_keys() {
        assert!(JsonlRecordMapping::default().validate().is_err());
        let ok = JsonlRecordMapping {
            body: vec!["text".to_owned()],
            ..JsonlRecordMapping::default()
        };
        assert!(ok.validate().is_ok());
        let blank = JsonlRecordMapping {
            title: Some("  ".to_owned()),
            ..ok.clone()
        };
        assert!(blank.validate().is_err());
        let many = JsonlRecordMapping {
            extra: (0..JsonlRecordMapping::MAX_KEYS)
                .map(|index| format!("k{index}"))
                .collect(),
            ..ok
        };
        assert!(many.validate().is_err());
    }

    #[test]
    fn facet_configuration_round_trips_and_defaults_to_empty_for_legacy_mappings() {
        let mapping = JsonlRecordMapping {
            body: vec!["text".to_owned()],
            facets: vec![
                ("views".to_owned(), FacetType::Number),
                ("channel".to_owned(), FacetType::Category),
            ],
            ..JsonlRecordMapping::default()
        };
        let stored = serde_json::to_string(&mapping).unwrap();
        assert_eq!(
            serde_json::from_str::<JsonlRecordMapping>(&stored).unwrap(),
            mapping
        );
        let legacy = r#"{"title":"title","body":["text"]}"#;
        assert_eq!(
            serde_json::from_str::<JsonlRecordMapping>(legacy)
                .unwrap()
                .facets,
            Vec::new()
        );
    }

    #[test]
    fn facet_mappings_reject_collisions_and_searchable_body_conflicts() {
        let collision = JsonlRecordMapping {
            body: vec!["text".to_owned()],
            source: Some("channel.title".to_owned()),
            facets: vec![("source".to_owned(), FacetType::Category)],
            ..JsonlRecordMapping::default()
        };
        assert!(collision.validate().is_err());

        for conflicting in [
            JsonlRecordMapping {
                body: vec!["text".to_owned()],
                facets: vec![("text".to_owned(), FacetType::Text)],
                ..JsonlRecordMapping::default()
            },
            JsonlRecordMapping {
                title: Some("title".to_owned()),
                body: vec!["text".to_owned()],
                facets: vec![("title".to_owned(), FacetType::Text)],
                ..JsonlRecordMapping::default()
            },
            JsonlRecordMapping {
                body: vec!["text".to_owned()],
                extra: vec!["meta".to_owned()],
                facets: vec![("meta".to_owned(), FacetType::Category)],
                ..JsonlRecordMapping::default()
            },
            JsonlRecordMapping {
                body: vec!["text".to_owned()],
                facets: vec![
                    ("views".to_owned(), FacetType::Number),
                    ("views".to_owned(), FacetType::Category),
                ],
                ..JsonlRecordMapping::default()
            },
        ] {
            assert!(conflicting.validate().is_err(), "{conflicting:?}");
        }

        let explicit_override = JsonlRecordMapping {
            body: vec!["text".to_owned()],
            source: Some("source".to_owned()),
            facets: vec![("source".to_owned(), FacetType::Text)],
            ..JsonlRecordMapping::default()
        };
        assert!(explicit_override.validate().is_ok());
    }

    #[test]
    fn facet_mappings_reject_ascii_controls_before_enrolment() {
        for key in ["bad\0key", "bad\nkey", "bad\tkey", "bad\u{7f}key"] {
            let mapping = JsonlRecordMapping {
                body: vec!["text".to_owned()],
                facets: vec![(key.to_owned(), FacetType::Text)],
                ..JsonlRecordMapping::default()
            };
            assert!(mapping.validate().is_err(), "{key:?}");
        }
    }

    #[test]
    fn persisted_legacy_standard_role_overlaps_and_unconfigured_canonical_facet_are_valid() {
        let legacy: JsonlRecordMapping = serde_json::from_str(
            r#"{"title":"text","body":["text"],"source":"text","reference":"text","date":"text","extra":["text"]}"#,
        )
        .unwrap();
        assert!(legacy.validate().is_ok());

        let custom_canonical = JsonlRecordMapping {
            body: vec!["text".to_owned()],
            facets: vec![("source".to_owned(), FacetType::Category)],
            ..JsonlRecordMapping::default()
        };
        assert!(custom_canonical.validate().is_ok());

        let actual_collision = JsonlRecordMapping {
            body: vec!["text".to_owned()],
            source: Some("channel".to_owned()),
            facets: vec![("source".to_owned(), FacetType::Category)],
            ..JsonlRecordMapping::default()
        };
        assert!(actual_collision.validate().is_err());
    }

    #[test]
    fn a_root_keeps_its_mapping_through_the_persisted_form() {
        use crate::{EnrolledRoot, RootId};
        let mut root = EnrolledRoot::new(
            RootId::from_uuid(uuid::Uuid::from_u128(7)),
            fm_domain::Location::try_new(fm_domain::ProviderId::new("local"), "file:///a/b.jsonl")
                .unwrap(),
            None,
            false,
        );
        let mapping = JsonlRecordMapping {
            title: Some("title".to_owned()),
            body: vec!["text".to_owned()],
            ..JsonlRecordMapping::default()
        };
        root.set_jsonl_mapping(Some(mapping.clone())).unwrap();
        let stored = serde_json::to_string(&root).unwrap();
        let loaded: EnrolledRoot = serde_json::from_str(&stored).unwrap();
        assert_eq!(loaded.jsonl_mapping(), Some(&mapping));
        assert!(
            root.set_jsonl_mapping(Some(JsonlRecordMapping::default()))
                .is_err()
        );
        let invalid_facet = JsonlRecordMapping {
            body: vec!["text".to_owned()],
            facets: vec![("bad\nkey".to_owned(), FacetType::Text)],
            ..JsonlRecordMapping::default()
        };
        assert!(root.set_jsonl_mapping(Some(invalid_facet)).is_err());
        assert_eq!(root.jsonl_mapping(), Some(&mapping));
        let legacy = stored.replace("\"jsonlMapping\"", "\"unrelated\"");
        assert!(serde_json::from_str::<EnrolledRoot>(&legacy).is_ok());
    }
}
