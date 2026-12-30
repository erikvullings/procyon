//! Stable HTTP/Tauri wire types for SKOS vocabularies and concept folders.
#![allow(missing_docs)]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SemanticVocabularyDto {
    pub id: String,
    pub name: String,
    pub concepts: Vec<SkosConceptDto>,
    #[serde(default)]
    #[schema(value_type = Object)]
    pub extensions: BTreeMap<String, Value>,
    pub workspace_ids: Vec<String>,
    pub root_ids: Vec<String>,
    pub review_queue: Vec<ConceptCandidateDto>,
    pub revision: u64,
    #[serde(default)]
    pub labelling_config: LabellingConfigDto,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(default, rename_all = "camelCase")]
pub struct LabellingConfigDto {
    #[serde(alias = "spread_factor")]
    #[schema(minimum = 0.0, maximum = 100.0)]
    pub spread_factor: f32,
    #[serde(alias = "min_score")]
    #[schema(minimum = 0.0, maximum = 1.0)]
    pub min_score: f32,
    #[serde(alias = "max_concepts_per_chunk")]
    #[schema(minimum = 1, maximum = 32)]
    pub max_concepts_per_chunk: usize,
    #[serde(alias = "lexical_fuzzy_distance")]
    #[schema(minimum = 0, maximum = 2)]
    pub lexical_fuzzy_distance: u8,
}

impl Default for LabellingConfigDto {
    fn default() -> Self {
        Self {
            spread_factor: 6.0,
            min_score: 0.2,
            max_concepts_per_chunk: 3,
            lexical_fuzzy_distance: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SkosConceptDto {
    pub uri: String,
    pub pref_labels: BTreeMap<String, String>,
    pub alt_labels: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub exact_alt_labels: BTreeMap<String, Vec<String>>,
    pub definitions: BTreeMap<String, String>,
    pub scope_notes: BTreeMap<String, String>,
    #[serde(rename = "example", default)]
    pub examples: Vec<String>,
    #[serde(rename = "hiddenLabel", default)]
    pub hidden_labels: Vec<String>,
    #[serde(rename = "procyonNegativeExample", default)]
    pub negative_examples: Vec<String>,
    pub broader: Vec<String>,
    pub narrower: Vec<String>,
    pub related: Vec<String>,
    #[schema(value_type = Object)]
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ConceptCandidateStatusDto {
    Pending,
    Accepted,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConceptCandidateDto {
    pub id: String,
    pub label: String,
    pub synonyms: Vec<String>,
    pub supporting_chunk_ids: Vec<String>,
    pub confidence: f32,
    pub corpus_frequency: u64,
    pub status: ConceptCandidateStatusDto,
    /// Passages proposed as examples.
    #[serde(default)]
    pub examples: Vec<String>,
    /// Concept proposed as the broader one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broader: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ImportSemanticVocabularyRequestDto {
    /// Procyon SKOS JSON, Turtle, N-Triples, RDF/XML or JSON-LD.
    pub document: String,
    /// One concept scheme of the file; all of them when absent.
    #[serde(default)]
    pub scheme: Option<String>,
}

/// One concept scheme of a SKOS file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SkosSchemeDto {
    /// Scheme IRI.
    pub uri: String,
    /// Title.
    pub name: String,
    /// Concepts in it.
    pub concepts: u32,
}

/// What a SKOS file holds, before anything is imported.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SkosDocumentDto {
    /// Its concept schemes.
    pub schemes: Vec<SkosSchemeDto>,
    /// Predicates that are kept as extensions without being used.
    pub unknown_predicates: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSemanticVocabularyLabellingRequestDto {
    pub vocabulary_id: String,
    pub labelling_config: LabellingConfigDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VocabularyIdRequestDto {
    pub vocabulary_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteSemanticVocabularyRequestDto {
    pub vocabulary_id: String,
    #[serde(default)]
    pub confirm_affected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AttachSemanticVocabularyRequestDto {
    pub vocabulary_id: String,
    pub workspace_id: Option<String>,
    pub root_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ReviewConceptCandidateActionDto {
    Accept,
    Edit,
    Reject,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReviewConceptCandidateRequestDto {
    pub vocabulary_id: String,
    pub candidate_id: String,
    pub action: ReviewConceptCandidateActionDto,
    pub concept_uri: Option<String>,
    pub preferred_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExportSemanticVocabularyResponseDto {
    pub skos_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DeleteSemanticVocabularyImpactDto {
    pub vocabulary_id: String,
    pub affected_workspace_ids: Vec<String>,
    pub affected_root_ids: Vec<String>,
    pub requires_confirmation: bool,
    pub deleted: bool,
}
