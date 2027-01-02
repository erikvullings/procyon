//! What an agent run did, as a neutral record (task 0412).
//!
//! A [`TrajectoryRecorder`] watches the [`TurnEvent`]s of a run (plus what only the host knows:
//! the person's message, a compaction, how the turn ended) and produces a [`Trajectory`]: model
//! calls with their usage, tool calls with typed outcomes, steering, repetition stops. It writes
//! as JSON lines (one event per line, a session header first) and exports to Harbor's ATIF
//! ([`Trajectory::to_atif`]). It holds no endpoint, key or header, only what the conversation
//! held; results were already filtered by the loop's result filter.

mod atif;

use std::collections::BTreeMap;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use self::atif::{
    ATIF_VERSION, Atif, AtifAgent, AtifFinalMetrics, AtifMetrics, AtifObservation, AtifResult,
    AtifStep, AtifToolCall,
};
use crate::edit::EditMatch;
use crate::outcome::CallOutcome;
use crate::turn::{TurnEnd, TurnEvent};
use crate::usage::TokenUsage;

/// Who ran: the agent as the trajectory names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    /// The agent's name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// The model it talked to, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_name: Option<String>,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "text", rename_all = "snake_case")]
#[non_exhaustive]
pub enum TrajectoryEnd {
    /// The model answered; its answer.
    Answer(String),
    /// The model replied with nothing.
    Empty,
    /// The person (or the wall-clock limit) stopped the run.
    Cancelled,
    /// The model kept calling tools until the step limit.
    StepLimit,
    /// The repetition guard stopped the run; its note.
    LoopStopped(String),
    /// A tool stopped the run for the person; the tool's name.
    Interrupted(String),
    /// The model could not be asked or answered with an error; the reason.
    Failed(String),
}

impl TrajectoryEnd {
    /// The end of a turn as the loop reports it.
    #[must_use]
    pub fn of_turn<I>(end: &TurnEnd<I>) -> Self {
        match end {
            TurnEnd::Answer(text) => Self::Answer(text.clone()),
            TurnEnd::EmptyReply => Self::Empty,
            TurnEnd::CutOff => {
                Self::Failed("the model's reply was cut off at its output limit".to_owned())
            }
            TurnEnd::Cancelled => Self::Cancelled,
            TurnEnd::StepLimit => Self::StepLimit,
            TurnEnd::LoopStopped(note) => Self::LoopStopped(note.clone()),
            TurnEnd::Interrupted { call, .. } => Self::Interrupted(call.name.clone()),
        }
    }

    /// The name used in logs and in ATIF's `extra`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Answer(_) => "answer",
            Self::Empty => "empty",
            Self::Cancelled => "cancelled",
            Self::StepLimit => "step_limit",
            Self::LoopStopped(_) => "loop_stopped",
            Self::Interrupted(_) => "interrupted",
            Self::Failed(_) => "failed",
        }
    }

    /// The answer or reason, when there is one.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Answer(text)
            | Self::LoopStopped(text)
            | Self::Interrupted(text)
            | Self::Failed(text) => Some(text),
            Self::Empty | Self::Cancelled | Self::StepLimit => None,
        }
    }
}

/// A tool a turn could not use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WithheldTool {
    /// The tool.
    pub tool: String,
    /// What withheld it, as the host names it: `agent`, `flags`, `policy` or `host`.
    pub source: String,
    /// Why, in words.
    pub reason: String,
}

/// One thing that happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum TrajectoryEvent {
    /// The person's message that started the run.
    User {
        /// The message.
        text: String,
    },
    /// The tools of the turn that starts (task 0573): what answers "why was this tool not used?".
    Tools {
        /// What the turn was declared to need.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        required: Vec<String>,
        /// The tools the model was offered and could run.
        offered: Vec<String>,
        /// The others the host knows of, and why each was not.
        withheld: Vec<WithheldTool>,
    },
    /// One model call: what it wrote and what it used.
    Model {
        /// The lines of the reply shown to the person (tool-call lines are not part of them).
        message: String,
        /// The tokens the call used.
        usage: TokenUsage,
        /// `usage` is the loop's own estimate; the provider reported nothing.
        #[serde(default)]
        estimated: bool,
    },
    /// One tool call and how it ended.
    Call {
        /// The call's id.
        id: String,
        /// The tool.
        name: String,
        /// The arguments as the model wrote them.
        arguments: Value,
        /// How it ended.
        outcome: CallOutcome,
        /// How long the tool ran, in milliseconds.
        duration_ms: u64,
        /// What the model got back.
        result: String,
        /// The size of `result` in bytes.
        result_bytes: usize,
        /// How an applied edit matched.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edit_tier: Option<EditMatch>,
    },
    /// A message the person sent during the run reached the model.
    Steered {
        /// The message.
        text: String,
    },
    /// The repetition guard stopped the run.
    LoopStopped {
        /// What the model was told.
        note: String,
    },
    /// The host shortened the conversation.
    Compaction {
        /// What the host said about it.
        note: String,
    },
    /// A hook or a tool source said something, or a background process ended.
    Note {
        /// `hook`, `source` or `process`.
        source: String,
        /// What it said.
        text: String,
    },
    /// A change waited for the person's approval.
    Approval {
        /// The file.
        path: String,
        /// `edit`, `create` or `tool_call`.
        kind: String,
    },
    /// A call changed a file.
    FileChanged {
        /// The file, relative to the working folder.
        path: String,
    },
    /// How the run ended.
    End {
        /// The end.
        end: TrajectoryEnd,
    },
}

impl TrajectoryEvent {
    /// The event's type name, as written in the JSON lines.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::User { .. } => "user",
            Self::Tools { .. } => "tools",
            Self::Model { .. } => "model",
            Self::Call { .. } => "call",
            Self::Steered { .. } => "steered",
            Self::LoopStopped { .. } => "loop_stopped",
            Self::Compaction { .. } => "compaction",
            Self::Note { .. } => "note",
            Self::Approval { .. } => "approval",
            Self::FileChanged { .. } => "file_changed",
            Self::End { .. } => "end",
        }
    }
}

/// An event and when it happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedEvent {
    /// Milliseconds since the run started.
    pub at_ms: u64,
    /// What happened.
    #[serde(flatten)]
    pub event: TrajectoryEvent,
}

/// What a run used and did, summed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrajectoryTotals {
    /// Tokens of all model calls.
    pub usage: TokenUsage,
    /// Model calls.
    pub model_calls: usize,
    /// Tool calls.
    pub calls: usize,
    /// Tool calls by outcome.
    pub outcomes: BTreeMap<CallOutcome, usize>,
}

/// The first line of a JSON-lines trajectory.
#[derive(Debug, Serialize, Deserialize)]
struct SessionLine {
    #[serde(rename = "type")]
    kind: String,
    session_id: String,
    agent: AgentInfo,
    started_unix_ms: u64,
    wall_ms: u64,
}

/// Why a trajectory could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum TrajectoryError {
    /// The text is not a trajectory.
    #[error("not a trajectory: {0}")]
    Invalid(String),
}

/// What a run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trajectory {
    /// Names the run.
    pub session_id: String,
    /// Who ran.
    pub agent: AgentInfo,
    /// When the run started, in milliseconds since the Unix epoch.
    pub started_unix_ms: u64,
    /// How long the run took, in milliseconds.
    pub wall_ms: u64,
    /// What happened, in order.
    pub events: Vec<TimedEvent>,
}

impl Trajectory {
    /// This run and `later`, which went on with the same conversation, as one. It ends as `later`
    /// did and keeps its own id.
    #[must_use]
    pub fn joined(mut self, later: Self) -> Self {
        if matches!(
            self.events.last().map(|timed| &timed.event),
            Some(TrajectoryEvent::End { .. })
        ) {
            self.events.pop();
        }
        let offset = later.started_unix_ms.saturating_sub(self.started_unix_ms);
        self.events
            .extend(later.events.into_iter().map(|timed| TimedEvent {
                at_ms: timed.at_ms.saturating_add(offset),
                ..timed
            }));
        self.agent = later.agent;
        self.wall_ms = later.wall_ms.saturating_add(offset);
        self
    }

    /// How the run ended, when it did.
    #[must_use]
    pub fn end(&self) -> Option<&TrajectoryEnd> {
        self.events
            .iter()
            .rev()
            .find_map(|timed| match &timed.event {
                TrajectoryEvent::End { end } => Some(end),
                _ => None,
            })
    }

    /// The tokens, calls and outcomes summed.
    #[must_use]
    pub fn totals(&self) -> TrajectoryTotals {
        let mut totals = TrajectoryTotals::default();
        for timed in &self.events {
            match &timed.event {
                TrajectoryEvent::Model { usage, .. } => {
                    totals.usage = totals.usage.plus(*usage);
                    totals.model_calls += 1;
                }
                TrajectoryEvent::Call { outcome, .. } => {
                    totals.calls += 1;
                    *totals.outcomes.entry(*outcome).or_default() += 1;
                }
                _ => {}
            }
        }
        totals
    }

    /// One JSON object per line: a `session` header, then the events in order.
    #[must_use]
    pub fn to_jsonl(&self) -> String {
        let header = SessionLine {
            kind: "session".to_owned(),
            session_id: self.session_id.clone(),
            agent: self.agent.clone(),
            started_unix_ms: self.started_unix_ms,
            wall_ms: self.wall_ms,
        };
        let mut text = serde_json::to_string(&header).unwrap_or_default();
        for event in &self.events {
            text.push('\n');
            text.push_str(&serde_json::to_string(event).unwrap_or_default());
        }
        text.push('\n');
        text
    }

    /// Reads what [`to_jsonl`](Self::to_jsonl) wrote.
    pub fn from_jsonl(text: &str) -> Result<Self, TrajectoryError> {
        let invalid = |error: serde_json::Error| TrajectoryError::Invalid(error.to_string());
        let mut lines = text.lines().filter(|line| !line.trim().is_empty());
        let header: SessionLine = serde_json::from_str(
            lines
                .next()
                .ok_or_else(|| TrajectoryError::Invalid("empty".to_owned()))?,
        )
        .map_err(invalid)?;
        if header.kind != "session" {
            return Err(TrajectoryError::Invalid(
                "the first line is not a session header".to_owned(),
            ));
        }
        let events = lines
            .map(|line| serde_json::from_str(line).map_err(invalid))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            session_id: header.session_id,
            agent: header.agent,
            started_unix_ms: header.started_unix_ms,
            wall_ms: header.wall_ms,
            events,
        })
    }
}

/// Watches a run and builds its [`Trajectory`].
#[derive(Debug)]
pub struct TrajectoryRecorder {
    session_id: String,
    agent: AgentInfo,
    started: Instant,
    started_unix_ms: u64,
    events: Vec<TimedEvent>,
    /// Lines of the reply being written; they become a model event at its usage report.
    pending: Vec<String>,
    /// The last event is a model call, so lines released after its usage belong to it.
    after_model: bool,
}

impl TrajectoryRecorder {
    /// Starts recording a run now.
    #[must_use]
    pub fn new(session_id: impl Into<String>, agent: AgentInfo) -> Self {
        let started_unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
            });
        Self {
            session_id: session_id.into(),
            agent,
            started: Instant::now(),
            started_unix_ms,
            events: Vec::new(),
            pending: Vec::new(),
            after_model: false,
        }
    }

    fn push(&mut self, event: TrajectoryEvent) {
        let at_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.after_model = matches!(event, TrajectoryEvent::Model { .. });
        self.events.push(TimedEvent { at_ms, event });
    }

    /// The person's message that starts the run.
    pub fn user_message(&mut self, text: impl Into<String>) {
        self.push(TrajectoryEvent::User { text: text.into() });
    }

    /// What the turn that starts requires, is offered and is not.
    pub fn tools(
        &mut self,
        required: Vec<String>,
        offered: Vec<String>,
        withheld: Vec<WithheldTool>,
    ) {
        self.push(TrajectoryEvent::Tools {
            required,
            offered,
            withheld,
        });
    }

    /// The host shortened the conversation.
    pub fn compaction(&mut self, note: impl Into<String>) {
        self.push(TrajectoryEvent::Compaction { note: note.into() });
    }

    /// Takes in one event of the loop.
    pub fn observe(&mut self, event: &TurnEvent) {
        match event {
            TurnEvent::Line(text) => {
                if self.after_model
                    && let Some(TimedEvent {
                        event: TrajectoryEvent::Model { message, .. },
                        ..
                    }) = self.events.last_mut()
                {
                    if !message.is_empty() {
                        message.push('\n');
                    }
                    message.push_str(text);
                } else {
                    self.pending.push(text.clone());
                }
            }
            // The attempt that showed these lines is asked again; the new one writes them anew.
            TurnEvent::Nudge { .. } => {}
            TurnEvent::Retrying { restart, .. } => {
                if *restart {
                    self.pending.clear();
                }
            }
            TurnEvent::Compacted { before, after } => self.compaction(format!(
                "Made room in the turn: about {before} tokens became about {after}"
            )),
            TurnEvent::Usage(report) => {
                let message = std::mem::take(&mut self.pending).join("\n");
                self.push(TrajectoryEvent::Model {
                    message,
                    usage: report.call,
                    estimated: report.estimated,
                });
            }
            TurnEvent::Call(report) => self.push(TrajectoryEvent::Call {
                id: report.call.id.clone(),
                name: report.call.name.clone(),
                arguments: report.call.arguments.clone(),
                outcome: report.outcome,
                duration_ms: u64::try_from(report.duration.as_millis()).unwrap_or(u64::MAX),
                result: report.result.clone(),
                result_bytes: report.result_bytes,
                edit_tier: report.edit_tier,
            }),
            TurnEvent::Steered(text) => self.push(TrajectoryEvent::Steered { text: text.clone() }),
            TurnEvent::ProcessEnded { notice, .. } => self.push(TrajectoryEvent::Note {
                source: "process".to_owned(),
                text: notice.clone(),
            }),
            TurnEvent::LoopStopped(note) => {
                self.push(TrajectoryEvent::LoopStopped { note: note.clone() });
            }
            TurnEvent::SourceNote(text) => self.push(TrajectoryEvent::Note {
                source: "source".to_owned(),
                text: text.clone(),
            }),
            TurnEvent::Hook(text) => self.push(TrajectoryEvent::Note {
                source: "hook".to_owned(),
                text: text.clone(),
            }),
            TurnEvent::Approval(approval) => self.push(TrajectoryEvent::Approval {
                path: approval.path.clone(),
                kind: match approval.kind {
                    crate::ApprovalKind::Edit => "edit",
                    crate::ApprovalKind::Create => "create",
                    crate::ApprovalKind::Delete => "delete",
                    crate::ApprovalKind::ToolCall => "tool_call",
                }
                .to_owned(),
            }),
            TurnEvent::FileChanged(change) => self.push(TrajectoryEvent::FileChanged {
                path: change.path.clone(),
            }),
            // The step line is a rendering of the call; the call event holds more.
            TurnEvent::Step(_) | TurnEvent::Progress(_) => {}
        }
    }

    /// Ends the run.
    #[must_use]
    pub fn finish(mut self, end: TrajectoryEnd) -> Trajectory {
        self.push(TrajectoryEvent::End { end });
        Trajectory {
            session_id: self.session_id,
            agent: self.agent,
            started_unix_ms: self.started_unix_ms,
            wall_ms: u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX),
            events: self.events,
        }
    }
}

/// `unix_ms` as an ISO 8601 UTC timestamp with milliseconds.
pub(crate) fn rfc3339(unix_ms: u64) -> String {
    let seconds = unix_ms / 1000;
    let millis = unix_ms % 1000;
    let days = i64::try_from(seconds / 86_400).unwrap_or(i64::MAX / 2);
    let rest = seconds % 86_400;
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests;
