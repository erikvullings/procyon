//! Stance verification of concept hits (task 0479).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{FacetFilterDto, RagScopeDto};

/// What a passage does with a concept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StanceDto {
    /// Asserts, endorses or spreads it.
    Promotes,
    /// Reports it without taking a side.
    NeutralReport,
    /// Argues against or debunks it.
    Refutes,
    /// Is not about it.
    Unrelated,
}

/// A reading aid on one passage, never a finding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StanceVerdictDto {
    /// What the passage does with the concept.
    pub stance: StanceDto,
    /// The model's confidence in 0 to 1.
    pub confidence: f32,
    /// One sentence quoting the passage.
    pub rationale: String,
    /// Who the message is directed against, when anyone.
    pub target: Option<String>,
    /// Model that produced it.
    pub model: String,
    /// Whether a person replaced the model's stance.
    pub overruled: bool,
}

/// Starts verifying the best passages of a vocabulary's concepts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VerifyConceptHitsRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Vocabulary whose concepts are verified.
    pub vocabulary_id: String,
    /// Concepts to verify; empty means every concept with passages.
    #[serde(default)]
    pub concept_uris: Vec<String>,
    /// Passages per concept; defaults to 50.
    #[serde(default)]
    #[schema(minimum = 1, maximum = 50)]
    pub top_n: Option<usize>,
    /// LLM profile that reads the passages.
    pub profile_id: Uuid,
    /// The person has been told that this hosted provider receives passages.
    #[serde(default)]
    pub acknowledge_provider: bool,
    /// Typed record-facet predicates used to authorize the passages.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
}

/// Whether a verification run started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum VerifyConceptHitsOutcomeDto {
    /// The job runs, or nothing needed verification.
    Started,
    /// Repeat with `acknowledgeProvider` after telling the person about the hosted provider.
    NeedsNotice,
}

/// Answer to a verification request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VerifyConceptHitsResponseDto {
    /// What happened.
    pub outcome: VerifyConceptHitsOutcomeDto,
    /// The hosted provider the notice is about.
    pub provider: Option<String>,
    /// State of the job.
    pub status: StanceJobStatusDto,
}

/// Progress of the latest verification job of a vocabulary.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StanceJobStatusDto {
    /// Vocabulary the job belongs to.
    pub vocabulary_id: String,
    /// Whether it is still running.
    pub running: bool,
    /// Passages the job set out to verify.
    pub total: u64,
    /// Verdicts stored so far.
    pub done: u64,
    /// Passages with no usable reply.
    pub failed: u64,
    /// Whether it was cancelled.
    pub cancelled: bool,
    /// Why it stopped early.
    pub error: Option<String>,
}

/// Asks for, or cancels, the job of one vocabulary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StanceJobRequestDto {
    /// Vocabulary the job belongs to.
    pub vocabulary_id: String,
}

/// Replaces a model's stance with the person's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OverruleStanceRequestDto {
    /// Visible authorized scope; re-authorized on every request.
    pub scope: RagScopeDto,
    /// Typed record-facet predicates used to authorize the passage.
    #[serde(default)]
    pub facets: Vec<FacetFilterDto>,
    /// Vocabulary of the verdict.
    pub vocabulary_id: String,
    /// Original concept of the passage.
    pub concept_uri: String,
    /// SHA-256 of the passage's stored content.
    pub chunk_hash: String,
    /// The person's stance.
    pub stance: StanceDto,
}
