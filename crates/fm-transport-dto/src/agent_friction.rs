//! Where the agent's tool calls lose time (task 0408): counts per tool, never content.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How often a tool failed in one way, by a stable category code (never a message).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentFrictionCategoryDto {
    /// The category code, such as `unknown_tool` or `field_names`.
    pub category: String,
    /// How many calls failed with it.
    pub count: u32,
}

/// One model profile's share of a tool's calls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentFrictionProfileDto {
    /// The model profile the calls were made with.
    pub profile: String,
    /// Calls with a result or a refusal.
    pub calls: u32,
    /// The friction score of these calls alone.
    pub score: f64,
}

/// The friction of one tool over the window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentToolFrictionDto {
    /// The tool's name.
    pub tool: String,
    /// Calls with a result or a refusal (the sum of the six outcomes below).
    pub calls: u32,
    /// Calls that ran and returned a result.
    pub ok: u32,
    /// Calls whose argument names were repaired (aliases, letter case); not an outcome.
    pub repaired_alias: u32,
    /// Calls whose JSON was repaired; not an outcome.
    pub repaired_json: u32,
    /// Calls whose arguments did not fit the schema.
    pub schema_rejected: u32,
    /// Calls where the tool reported an error.
    pub tool_errors: u32,
    /// Calls the permission policy, a hook or the sandbox refused.
    pub policy_denied: u32,
    /// Calls the person declined.
    pub person_denied: u32,
    /// Calls identical to the call before; not an outcome.
    pub repeated: u32,
    /// The share of calls that did not return a result, 0 to 1.
    pub non_ok_share: f64,
    /// The weighted friction per call: higher is worse. Repeats and repairs count too.
    pub score: f64,
    /// The most common failure categories, most frequent first.
    pub top_errors: Vec<AgentFrictionCategoryDto>,
    /// The same tool by model profile, highest score first.
    pub profiles: Vec<AgentFrictionProfileDto>,
}

/// How many turns ended in one way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurnEndCountDto {
    /// `answer`, `step_limit`, `loop_stopped`, ...
    pub kind: String,
    /// How many turns.
    pub count: u32,
}

/// The ranked friction of the agent's tools over the rolling window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentFrictionReportDto {
    /// How many days the counts cover at most.
    pub window_days: u32,
    /// Whether new calls are being counted (the setting is on).
    pub collecting: bool,
    /// Calls with a result or a refusal, over all tools.
    pub total_calls: u32,
    /// The tools, highest friction first.
    pub tools: Vec<AgentToolFrictionDto>,
    /// How the turns ended, most frequent first.
    pub turn_ends: Vec<AgentTurnEndCountDto>,
    /// Tool names no tool has and argument aliases, per model, most frequent first (task 0423).
    #[serde(default)]
    pub probes: Vec<AgentFrictionProbeDto>,
}

/// What a model reached for that does not exist under that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AgentFrictionProbeKindDto {
    /// A tool name.
    UnknownTool,
    /// An argument name, as `tool.argument`.
    ArgumentAlias,
}

/// One such name, counted per model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AgentFrictionProbeDto {
    /// The model.
    pub profile: String,
    /// What kind of name.
    pub kind: AgentFrictionProbeKindDto,
    /// The name; never a value.
    pub name: String,
    /// How often.
    pub count: u32,
}
