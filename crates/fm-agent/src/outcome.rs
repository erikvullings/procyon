//! How one tool call ended, as typed metadata for the host (task 0412).
//!
//! The model still gets only the call's text. The outcome is what a host, an evaluation or a
//! trajectory needs without parsing that text: an `Error: ` prefix is wording, not a contract.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::edit::EditMatch;
use crate::message::ToolCallRecord;
use crate::signal::Repair;

/// How a call ended.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum CallOutcome {
    /// The tool ran and produced a result.
    #[default]
    Ok,
    /// The tool ran and reported a failure it could not name more closely.
    Failed,
    /// The arguments did not fit the tool's schema, so it did not run.
    InvalidArguments,
    /// No tool of that name exists.
    UnknownTool,
    /// An edit's old text was not found in the file.
    EditNoMatch,
    /// An edit's old text occurs more than once.
    EditAmbiguous,
    /// The permission policy, a hook or the sandbox refused the call.
    Denied,
    /// The person was asked and said no.
    Declined,
    /// The call did not run: the turn ended first (cancelled, interrupted, repetition stop).
    Skipped,
    /// The repetition guard refused to run the call a fourth time.
    RepeatLimit,
    /// The call stopped the turn for the person; its result comes later.
    Interrupted,
}

impl CallOutcome {
    /// Whether the call did what it was asked to.
    #[must_use]
    pub fn is_ok(self) -> bool {
        self == Self::Ok
    }

    /// The name used in logs and trajectories.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Failed => "failed",
            Self::InvalidArguments => "invalid_arguments",
            Self::UnknownTool => "unknown_tool",
            Self::EditNoMatch => "edit_no_match",
            Self::EditAmbiguous => "edit_ambiguous",
            Self::Denied => "denied",
            Self::Declined => "declined",
            Self::Skipped => "skipped",
            Self::RepeatLimit => "repeat_limit",
            Self::Interrupted => "interrupted",
        }
    }
}

impl std::fmt::Display for CallOutcome {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One finished call, reported beside its step line ([`TurnEvent::Call`](crate::TurnEvent::Call)).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallReport {
    /// The call as the model made it.
    pub call: ToolCallRecord,
    /// How it ended.
    pub outcome: CallOutcome,
    /// How long the tool ran (zero for a call that did not run).
    pub duration: Duration,
    /// The text the model got for it, after filtering and bounding; empty while the call is
    /// [`Interrupted`](CallOutcome::Interrupted).
    pub result: String,
    /// The size of `result` in bytes.
    pub result_bytes: usize,
    /// How an edit matched, when the call was an edit that was applied.
    pub edit_tier: Option<EditMatch>,
    /// What the harness repaired in the model's call before it ran (task 0408); empty for a call
    /// that never ran.
    pub repairs: Vec<Repair>,
    /// Whether the call has the same tool and (normalised) arguments as the call before it
    /// (task 0408).
    pub repeats_previous: bool,
}
