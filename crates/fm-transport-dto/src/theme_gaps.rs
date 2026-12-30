//! Discovered themes a vocabulary does not cover, and proposing them as concepts (task 0486).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{ConceptCandidateStatusDto, FacetFilterDto, RagScopeDto, ThemePassageDto};

/// Ranks the themes of an analysis by what a vocabulary does not cover.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemeGapsRequestDto {
    /// Visible authorized scope.
    pub scope: RagScopeDto,
    /// Vocabulary to compare with.
    pub vocabulary_id: String,
    /// Fingerprint of the theme analysis being viewed.
    pub fingerprint: String,
    /// Filters used by that analysis.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
}

/// A source holding unmatched passages of a theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemeGapSourceDto {
    /// Authorized source.
    pub source_id: String,
    /// Title, when known.
    pub title: String,
    /// Unmatched passages in it.
    pub passages: u64,
}

/// One theme seen from a vocabulary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemeGapDto {
    /// Theme id in the analysis.
    pub theme: u32,
    /// Passages of the theme.
    pub chunk_count: u64,
    /// Passages without any concept.
    pub unmatched_count: u64,
    /// Representative unmatched passages.
    pub passages: Vec<ThemePassageDto>,
    /// Sources with the most unmatched passages.
    pub sources: Vec<ThemeGapSourceDto>,
}

/// Themes, most unmatched passages first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ThemeGapsDto {
    /// One entry per theme.
    pub gaps: Vec<ThemeGapDto>,
}

/// Proposes one theme as a concept for review.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProposeThemeConceptRequestDto {
    /// The analysis and vocabulary.
    pub analysis: ThemeGapsRequestDto,
    /// Theme to propose.
    pub theme: u32,
    /// Suggested preferred label.
    pub label: String,
}

/// The queued review candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProposedConceptDto {
    /// Candidate to accept or reject.
    pub candidate_id: String,
    /// Not pending when the theme was reviewed before.
    pub status: ConceptCandidateStatusDto,
    /// Label of the suggested broader concept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broader_label: Option<String>,
}
