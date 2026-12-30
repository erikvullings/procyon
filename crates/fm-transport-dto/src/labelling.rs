//! Background vocabulary labelling jobs (task 0485).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// State of the labelling job of one vocabulary.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabellingJobDto {
    /// Vocabulary being labelled.
    pub vocabulary_id: String,
    /// Its display name.
    pub name: String,
    /// Whether the job is running or waiting for its turn.
    pub running: bool,
    /// Chunks handled so far in the current pass.
    pub done: u64,
    /// Chunks of the current pass; zero until known.
    pub total: u64,
    /// Whether the person stopped the job; the previous labels stay.
    pub cancelled: bool,
    /// Why the latest job failed.
    #[serde(default)]
    pub error: Option<String>,
    /// Counts publications of new labels, so a view knows when to read them again.
    pub published: u64,
}

/// Every labelling job since the host started.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LabellingJobsDto {
    /// Latest job per vocabulary.
    pub jobs: Vec<LabellingJobDto>,
}

/// Names the labelling job to stop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CancelLabellingJobRequestDto {
    /// Vocabulary being labelled.
    pub vocabulary_id: String,
}
