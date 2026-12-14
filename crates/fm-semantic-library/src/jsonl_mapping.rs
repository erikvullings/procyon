//! Which keys of a JSON Lines record a user chose to index.

use serde::{Deserialize, Serialize};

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
        let legacy = stored.replace("\"jsonlMapping\"", "\"unrelated\"");
        assert!(serde_json::from_str::<EnrolledRoot>(&legacy).is_ok());
    }
}
