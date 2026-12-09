//! Lessons the assistants learned (task 0410): one-line hints kept as notes in `lessons/` of the
//! notes folder, listed for the person to activate, retire or delete.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Where a lesson is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AgentLessonStatusDto {
    /// Learned but not yet given to the model.
    Proposed,
    /// Given to the model when it fits.
    Active,
    /// No longer used.
    Retired,
}

/// How a lesson came about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AgentLessonSourceDto {
    /// Learned from a failed call that a later call of the tool fixed.
    Recovery,
    /// The person chose "Remember this".
    Person,
}

/// One lesson with its statistics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentLessonDto {
    /// Identifies the lesson: its file name without `.md`.
    pub id: String,
    /// The note's path inside the notes folder (`lessons/<id>.md`), for opening it.
    pub path: String,
    /// The situation the lesson applies to.
    pub when: String,
    /// What to do in that situation.
    #[serde(rename = "do")]
    pub do_: String,
    /// The tool the lesson is about, when it is about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// Where the lesson is in its life.
    pub status: AgentLessonStatusDto,
    /// How the lesson came about.
    pub source: AgentLessonSourceDto,
    /// The day the lesson was made, `YYYY-MM-DD`.
    pub created: String,
    /// Turns the lesson was scored on.
    pub uses: u32,
    /// Scored turns that went well.
    pub successes: u32,
}

/// The lessons of the notes folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentLessonsDto {
    /// Whether the assistants learn and use lessons (the setting is on).
    pub enabled: bool,
    /// Whether a notes folder is set; without one there are no lessons.
    pub notes_configured: bool,
    /// The lessons, newest first.
    pub lessons: Vec<AgentLessonDto>,
}

/// Sets the status of one lesson (activate or retire).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SetAgentLessonStatusRequestDto {
    /// The new status.
    pub status: AgentLessonStatusDto,
}

/// "Remember this": a lesson in the person's own words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RememberAgentLessonRequestDto {
    /// The tool the lesson is about, if it is about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// What the person wants remembered, in their words; not empty.
    pub words: String,
}
