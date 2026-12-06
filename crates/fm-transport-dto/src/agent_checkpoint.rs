//! What an agent changed, and putting it back (task 0397).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// One turn of a conversation or terminal session that changed files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentCheckpointDto {
    /// The turn's position in the session; 0 is the first question.
    pub turn: u32,
    /// The question the turn answered.
    pub question: String,
    /// The files the turn changed, relative to the working folder.
    pub files: Vec<String>,
}

/// Undo what the agent changed from one turn on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RewindAgentFilesRequestDto {
    /// The conversation id (chat) or terminal session id the changes belong to.
    pub key: String,
    /// The working folder the agent changed files in (a location URL).
    pub folder: String,
    /// The first turn to undo; later ones are undone too.
    pub turn: u32,
    /// Overwrite files edited since the agent left them. Without it, such a file is reported
    /// and nothing at all is written.
    #[serde(default)]
    pub force: bool,
}

/// A file a rewind did not put back, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentRewindProblemDto {
    /// The file.
    pub path: String,
    /// Why, in words for the person.
    pub reason: String,
}

/// What a rewind did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentRewindReportDto {
    /// Files put back to their earlier text.
    pub restored: Vec<String>,
    /// Files the agent created that are gone again.
    pub removed: Vec<String>,
    /// Files edited since, left alone.
    pub conflicts: Vec<AgentRewindProblemDto>,
    /// Files that could not be written.
    pub failed: Vec<AgentRewindProblemDto>,
    /// Every file was handled; the undone turns are forgotten.
    pub complete: bool,
}
