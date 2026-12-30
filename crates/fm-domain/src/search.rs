//! Provider-neutral structured search queries (task 0162).
#![allow(missing_docs)]

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{GitFileStatus, Location};

/// Current durable query schema.
pub const SEARCH_QUERY_SCHEMA_VERSION: u32 = 3;

/// Explicit interpretation of the user's primary query text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SearchMode {
    /// Literal or glob filename matching.
    #[default]
    Name,
    /// Bounded literal or regular-expression content matching.
    Content,
    /// Dense-vector retrieval using the enrolled library's local model.
    Semantic,
    /// Stable SKOS concept membership from a published labelling generation.
    Concept,
    /// Lists every entry carrying one of the `tags` colours (virtual folder).
    Tag,
}

/// User-visible semantic scope. Search never changes enrolment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum SemanticSearchScope {
    /// Search recursively beneath the current folder.
    #[default]
    CurrentFolder,
    /// Search every ready document in the selected library.
    EntireLibrary,
    /// Search only the explicitly selected enrolled roots.
    EnrolledRoots,
}

/// Durable semantic predicate. Query vectors are deliberately not persisted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchSemanticPredicate {
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similar_to: Option<crate::Location>,
    pub library_id: String,
    pub scope: SemanticSearchScope,
    #[serde(default)]
    pub enrolled_root_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_concept: Option<SearchSemanticConceptSource>,
}

/// Provenance for a similarity query chosen from a vocabulary, not an annotation filter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchSemanticConceptSource {
    pub vocabulary_id: String,
    pub concept_uri: String,
}

/// Relationship expansion applied to a concept virtual folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ConceptHierarchyScope {
    /// Match only the persisted concept URI.
    #[default]
    Exact,
    /// Include all recursively narrower concepts.
    Narrower,
    /// Include all recursively broader concepts.
    Broader,
    /// Include both recursively broader and narrower concepts.
    BroaderAndNarrower,
}

/// Durable concept virtual-folder predicate. Labels remain presentation-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchConceptPredicate {
    pub vocabulary_id: String,
    pub concept_uri: String,
    pub hierarchy: ConceptHierarchyScope,
    pub library_id: String,
    #[serde(default)]
    pub enrolled_root_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchNameMode {
    Substring,
    Glob,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchEntryKind {
    File,
    Directory,
    Symlink,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchNamePredicate {
    pub pattern: String,
    pub mode: SearchNameMode,
    pub case_sensitive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchContentPredicate {
    pub query: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchScope {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_file_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_directory_names: Vec<String>,
    pub locations: Vec<Location>,
    pub recurse: bool,
    pub show_hidden: bool,
    /// Skip what `.gitignore`, `.ignore` and git's exclude files ignore (task 0523).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub respect_ignore_files: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchQuery {
    pub schema_version: u32,
    #[serde(default)]
    pub mode: SearchMode,
    pub scope: SearchScope,
    pub name: Option<SearchNamePredicate>,
    pub entry_kinds: Vec<SearchEntryKind>,
    pub mime_types: Vec<String>,
    pub min_size_bytes: Option<u64>,
    pub max_size_bytes: Option<u64>,
    pub modified_after: Option<DateTime<Utc>>,
    pub modified_before: Option<DateTime<Utc>>,
    pub content: Option<SearchContentPredicate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic: Option<SearchSemanticPredicate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concept: Option<SearchConceptPredicate>,
    pub git_statuses: Vec<GitFileStatus>,
    pub tags: Vec<String>,
    pub metadata: BTreeMap<String, String>,
}

/// A durable smart folder definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSearch {
    pub id: Uuid,
    pub name: String,
    pub pinned: bool,
    pub query: SearchQuery,
}

/// Reads the Document Hub's folder list, accepting the old single-folder value.
pub fn deserialize_hub_base_paths<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum SavedPaths {
        List(Vec<String>),
        Single(String),
    }

    Ok(match SavedPaths::deserialize(deserializer)? {
        SavedPaths::List(paths) => paths,
        SavedPaths::Single(path) => vec![path],
    })
}
