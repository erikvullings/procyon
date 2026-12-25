use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One authoritative SKOS concept.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkosConcept {
    pub uri: String,
    #[serde(rename = "prefLabels")]
    pub pref_labels: BTreeMap<String, String>,
    #[serde(rename = "altLabels", default)]
    pub alt_labels: BTreeMap<String, Vec<String>>,
    /// Alternative labels explicitly marked for lexical rather than vector matching.
    #[serde(rename = "exactAltLabels", default, alias = "exact_alt_labels")]
    pub exact_alt_labels: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub definitions: BTreeMap<String, String>,
    #[serde(rename = "scopeNotes", default)]
    pub scope_notes: BTreeMap<String, String>,
    /// Example passages mapped from `skos:example`; embedded as positive evidence.
    #[serde(rename = "example", default)]
    pub examples: Vec<String>,
    /// Hidden labels matched lexically without being embedded.
    #[serde(rename = "hiddenLabel", default)]
    pub hidden_labels: Vec<String>,
    /// Passages that explicitly do not belong to this concept.
    #[serde(rename = "procyonNegativeExample", default)]
    pub negative_examples: Vec<String>,
    #[serde(default)]
    pub broader: BTreeSet<String>,
    #[serde(default)]
    pub narrower: BTreeSet<String>,
    #[serde(default)]
    pub related: BTreeSet<String>,
    /// Unknown safe fields are retained only in this explicit namespaced map.
    #[serde(default)]
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum AltLabelInput {
    Text(String),
    Detailed {
        #[serde(alias = "label")]
        text: String,
        #[serde(default)]
        exact: bool,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SkosConceptWire {
    uri: String,
    #[serde(default)]
    pref_labels: BTreeMap<String, String>,
    #[serde(default)]
    alt_labels: BTreeMap<String, Vec<AltLabelInput>>,
    #[serde(default, alias = "exact_alt_labels")]
    exact_alt_labels: BTreeMap<String, Vec<AltLabelInput>>,
    #[serde(default)]
    definitions: BTreeMap<String, String>,
    #[serde(default)]
    scope_notes: BTreeMap<String, String>,
    #[serde(rename = "example", default)]
    examples: Vec<String>,
    #[serde(rename = "hiddenLabel", default)]
    hidden_labels: Vec<String>,
    #[serde(rename = "procyonNegativeExample", default)]
    negative_examples: Vec<String>,
    #[serde(default)]
    broader: BTreeSet<String>,
    #[serde(default)]
    narrower: BTreeSet<String>,
    #[serde(default)]
    related: BTreeSet<String>,
    #[serde(default)]
    extensions: BTreeMap<String, Value>,
}

impl<'de> Deserialize<'de> for SkosConcept {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = SkosConceptWire::deserialize(deserializer)?;
        let mut alt_labels = BTreeMap::<String, Vec<String>>::new();
        let mut exact_alt_labels = BTreeMap::<String, Vec<String>>::new();
        for (language, labels) in wire.exact_alt_labels {
            exact_alt_labels
                .entry(language)
                .or_default()
                .extend(labels.into_iter().map(|label| match label {
                    AltLabelInput::Text(text) => text,
                    AltLabelInput::Detailed { text, .. } => text,
                }));
        }
        for (language, labels) in wire.alt_labels {
            for label in labels {
                match label {
                    AltLabelInput::Text(text) => {
                        alt_labels.entry(language.clone()).or_default().push(text);
                    }
                    AltLabelInput::Detailed { text, exact: true } => exact_alt_labels
                        .entry(language.clone())
                        .or_default()
                        .push(text),
                    AltLabelInput::Detailed { text, exact: false } => {
                        alt_labels.entry(language.clone()).or_default().push(text);
                    }
                }
            }
        }
        Ok(Self {
            uri: wire.uri,
            pref_labels: wire.pref_labels,
            alt_labels,
            exact_alt_labels,
            definitions: wire.definitions,
            scope_notes: wire.scope_notes,
            examples: wire.examples,
            hidden_labels: wire.hidden_labels,
            negative_examples: wire.negative_examples,
            broader: wire.broader,
            narrower: wire.narrower,
            related: wire.related,
            extensions: wire.extensions,
        })
    }
}
