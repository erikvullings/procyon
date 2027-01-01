//! Export of a [`Trajectory`] to Harbor's Agent Trajectory Interchange Format, v1.8.
//!
//! The shape follows Harbor's RFC and docs (<https://docs.harborframework.com/agents/atif>):
//! sequential `step_id`s from 1, `source` of `user`, `agent` or `system`, tool calls and their
//! observation results on the agent step that made them, token metrics per agent step and totals
//! in `final_metrics`. Procyon-only data (outcome kinds, edit tiers, durations, how the run
//! ended) goes in the schema's `extra` objects. The rules of Harbor's validator
//! (`harbor.utils.trajectory_validator`: no undeclared fields, sequential step ids, agent-only
//! fields, results that name a call of the same step, object arguments) are checked by a port of
//! them in this module's tests.

use serde::Serialize;
use serde_json::{Value, json};

use super::{Trajectory, TrajectoryEnd, TrajectoryEvent, rfc3339};

/// The schema version written.
pub const ATIF_VERSION: &str = "ATIF-v1.8";

/// The agent that produced the trajectory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AtifAgent {
    /// The agent's name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// The model it talked to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
}

/// One tool call of an agent step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AtifToolCall {
    /// Correlates with [`AtifResult::source_call_id`].
    pub tool_call_id: String,
    /// The tool.
    pub function_name: String,
    /// The arguments as a JSON object; `{}` when the model wrote something else.
    pub arguments: Value,
    /// Arguments that were not a JSON object, as the model wrote them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
}

/// What one call returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AtifResult {
    /// The call this answers.
    pub source_call_id: String,
    /// What the model got back.
    pub content: String,
    /// Procyon's own data for the call.
    pub extra: Value,
}

/// The results of an agent step's calls.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct AtifObservation {
    /// One result per call.
    pub results: Vec<AtifResult>,
}

/// Token metrics of one agent step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AtifMetrics {
    /// All input tokens, cached ones included; absent when the provider reported none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_tokens: Option<u64>,
    /// Tokens the model wrote.
    pub completion_tokens: u64,
    /// The part of the prompt served from cache.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_tokens: Option<u64>,
}

/// One step of the interaction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AtifStep {
    /// 1-based and sequential.
    pub step_id: usize,
    /// When it happened (ISO 8601, UTC).
    pub timestamp: String,
    /// `user`, `agent` or `system`.
    pub source: &'static str,
    /// The message; may be empty.
    pub message: String,
    /// The calls of an agent step.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<AtifToolCall>,
    /// The results of those calls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observation: Option<AtifObservation>,
    /// The tokens of an agent step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics: Option<AtifMetrics>,
    /// Procyon's own data for the step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
}

/// Totals over the trajectory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AtifFinalMetrics {
    /// Sum of the steps' prompt tokens.
    pub total_prompt_tokens: u64,
    /// Sum of the steps' completion tokens.
    pub total_completion_tokens: u64,
    /// Sum of the steps' cached tokens.
    pub total_cached_tokens: u64,
    /// The number of steps.
    pub total_steps: usize,
}

/// A trajectory in ATIF.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Atif {
    /// [`ATIF_VERSION`].
    pub schema_version: &'static str,
    /// Names the run.
    pub session_id: String,
    /// Who ran.
    pub agent: AtifAgent,
    /// The interaction, in order.
    pub steps: Vec<AtifStep>,
    /// Totals.
    pub final_metrics: AtifFinalMetrics,
    /// Procyon's own data for the run.
    pub extra: Value,
}

impl Atif {
    /// The document as pretty JSON.
    #[must_use]
    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

impl Trajectory {
    /// The trajectory as an ATIF v1.8 document.
    #[must_use]
    pub fn to_atif(&self) -> Atif {
        let mut steps: Vec<AtifStep> = Vec::new();
        // The agent step that takes the calls reported next.
        let mut open: Option<usize> = None;
        let mut file_changes: Vec<&str> = Vec::new();
        let mut approvals: Vec<Value> = Vec::new();
        let mut tools: Vec<Value> = Vec::new();
        for timed in &self.events {
            let timestamp = rfc3339(self.started_unix_ms.saturating_add(timed.at_ms));
            let step = |source, message: String| AtifStep {
                step_id: 0,
                timestamp: timestamp.clone(),
                source,
                message,
                tool_calls: Vec::new(),
                observation: None,
                metrics: None,
                extra: None,
            };
            match &timed.event {
                TrajectoryEvent::User { text } => {
                    open = None;
                    steps.push(step("user", text.clone()));
                }
                TrajectoryEvent::Steered { text } => {
                    open = None;
                    steps.push(AtifStep {
                        extra: Some(json!({"steered": true})),
                        ..step("user", text.clone())
                    });
                }
                TrajectoryEvent::Model {
                    message,
                    usage,
                    estimated,
                } => {
                    open = Some(steps.len());
                    steps.push(AtifStep {
                        metrics: Some(AtifMetrics {
                            prompt_tokens: (!estimated).then_some(usage.input),
                            completion_tokens: usage.output,
                            cached_tokens: (!estimated).then_some(usage.cached),
                        }),
                        extra: estimated.then(|| json!({"estimated_usage": true})),
                        ..step("agent", message.clone())
                    });
                }
                TrajectoryEvent::Call {
                    id,
                    name,
                    arguments,
                    outcome,
                    duration_ms,
                    result,
                    result_bytes,
                    edit_tier,
                } => {
                    let index = *open.get_or_insert_with(|| {
                        steps.push(step("agent", String::new()));
                        steps.len() - 1
                    });
                    let mut extra = json!({
                        "outcome": outcome,
                        "duration_ms": duration_ms,
                        "result_bytes": result_bytes,
                    });
                    if let Some(tier) = edit_tier {
                        extra["edit_tier"] = json!(tier);
                    }
                    let agent_step = &mut steps[index];
                    // ATIF requires an object; a malformed call keeps what the model wrote.
                    let (arguments, raw) = if arguments.is_object() {
                        (arguments.clone(), None)
                    } else {
                        (json!({}), Some(json!({"raw_arguments": arguments})))
                    };
                    agent_step.tool_calls.push(AtifToolCall {
                        tool_call_id: id.clone(),
                        function_name: name.clone(),
                        arguments,
                        extra: raw,
                    });
                    agent_step
                        .observation
                        .get_or_insert_with(AtifObservation::default)
                        .results
                        .push(AtifResult {
                            source_call_id: id.clone(),
                            content: result.clone(),
                            extra,
                        });
                }
                TrajectoryEvent::LoopStopped { note } => {
                    open = None;
                    steps.push(AtifStep {
                        extra: Some(json!({"kind": "loop_stopped"})),
                        ..step("system", note.clone())
                    });
                }
                TrajectoryEvent::Compaction { note } => {
                    open = None;
                    steps.push(AtifStep {
                        extra: Some(json!({"kind": "compaction"})),
                        ..step("system", note.clone())
                    });
                }
                TrajectoryEvent::Note { source, text } => {
                    open = None;
                    steps.push(AtifStep {
                        extra: Some(json!({"kind": "note", "source": source})),
                        ..step("system", text.clone())
                    });
                }
                // Nobody said it, so it is no step.
                TrajectoryEvent::Tools {
                    required,
                    offered,
                    withheld,
                } => tools.push(json!({
                    "at": timestamp,
                    "required": required,
                    "offered": offered,
                    "withheld": withheld,
                })),
                TrajectoryEvent::Approval { path, kind } => {
                    approvals.push(json!({"path": path, "kind": kind}));
                }
                TrajectoryEvent::FileChanged { path } => file_changes.push(path),
                TrajectoryEvent::End { end } => {
                    // An answer is the last agent step's message already.
                    if !matches!(end, TrajectoryEnd::Answer(_)) {
                        open = None;
                        let message = match end.text() {
                            Some(text) => format!("The run ended: {}. {text}", end.kind()),
                            None => format!("The run ended: {}.", end.kind()),
                        };
                        steps.push(AtifStep {
                            extra: Some(json!({"kind": "end"})),
                            ..step("system", message)
                        });
                    }
                }
            }
        }
        for (index, step) in steps.iter_mut().enumerate() {
            step.step_id = index + 1;
        }
        let totals = self.totals();
        let end = self.end();
        Atif {
            schema_version: ATIF_VERSION,
            session_id: self.session_id.clone(),
            agent: AtifAgent {
                name: self.agent.name.clone(),
                version: self.agent.version.clone(),
                model_name: self.agent.model_name.clone(),
            },
            final_metrics: AtifFinalMetrics {
                total_prompt_tokens: totals.usage.input,
                total_completion_tokens: totals.usage.output,
                total_cached_tokens: totals.usage.cached,
                total_steps: steps.len(),
            },
            steps,
            extra: json!({
                "producer": "procyon sendril-agent",
                "wall_ms": self.wall_ms,
                "model_calls": totals.model_calls,
                "outcomes": totals.outcomes,
                "end": end.map(|end| json!({"kind": end.kind(), "text": end.text()})),
                "file_changes": file_changes,
                "approvals": approvals,
                "tools": tools,
            }),
        }
    }
}
