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
#[non_exhaustive]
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

    /// Whether the call was meant to run but did not do its job: the model's mistake, a failing
    /// tool, or a refusal by the rules. A call the person declined, one the turn ended before,
    /// and one waiting for the person are not.
    #[must_use]
    pub fn is_problem(self) -> bool {
        !matches!(
            self,
            Self::Ok | Self::Declined | Self::Skipped | Self::Interrupted
        )
    }

    /// A short phrase for the person, such as `text not found`.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Failed => "failed",
            Self::InvalidArguments => "bad arguments",
            Self::UnknownTool => "unknown tool",
            Self::EditNoMatch => "text not found",
            Self::EditAmbiguous => "text not unique",
            Self::Denied => "denied",
            Self::Declined => "declined",
            Self::Skipped => "skipped",
            Self::RepeatLimit => "repeated",
            Self::Interrupted => "waiting",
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
    /// The argument names the model wrote that the tool knows by another (task 0423). Names
    /// only, never values.
    pub renamed: Vec<String>,
    /// Whether the call has the same tool and (normalised) arguments as the call before it
    /// (task 0408).
    pub repeats_previous: bool,
}

/// The tool calls of one turn, counted from [`CallReport`]s for the line kept with the reply,
/// beside the token line of [`UsageTally`](crate::UsageTally).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallTally {
    /// Calls that ran or were refused; skipped and waiting calls are not counted.
    pub calls: u32,
    /// Calls that did not do their job, by tool and outcome, in first-seen order.
    pub problems: Vec<(String, CallOutcome, u32)>,
}

impl CallTally {
    /// Counts one finished call.
    pub fn add(&mut self, report: &CallReport) {
        if matches!(
            report.outcome,
            CallOutcome::Skipped | CallOutcome::Interrupted
        ) {
            return;
        }
        self.calls += 1;
        if !report.outcome.is_problem() {
            return;
        }
        match self
            .problems
            .iter_mut()
            .find(|(tool, outcome, _)| *tool == report.call.name && *outcome == report.outcome)
        {
            Some((_, _, count)) => *count += 1,
            None => self
                .problems
                .push((report.call.name.clone(), report.outcome, 1)),
        }
    }

    /// The line kept with the reply when calls did not work, such as
    /// `Tools: 2 of 5 calls did not work: edit_file (text not found) ×2`; none when all did.
    #[must_use]
    pub fn line(&self) -> Option<String> {
        if self.problems.is_empty() {
            return None;
        }
        let failed: u32 = self.problems.iter().map(|(_, _, count)| count).sum();
        let problems: Vec<String> = self
            .problems
            .iter()
            .map(|(tool, outcome, count)| {
                let times = if *count > 1 {
                    format!(" ×{count}")
                } else {
                    String::new()
                };
                format!("{tool} ({}){times}", outcome.label())
            })
            .collect();
        Some(format!(
            "Tools: {failed} of {} call{} did not work: {}",
            self.calls,
            if self.calls == 1 { "" } else { "s" },
            problems.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(name: &str, outcome: CallOutcome) -> CallReport {
        CallReport {
            call: ToolCallRecord {
                id: "1".into(),
                name: name.into(),
                arguments: serde_json::json!({}),
            },
            outcome,
            duration: Duration::ZERO,
            result: String::new(),
            result_bytes: 0,
            edit_tier: None,
            repairs: Vec::new(),
            renamed: Vec::new(),
            repeats_previous: false,
        }
    }

    #[test]
    fn calls_that_all_worked_give_no_line() {
        let mut tally = CallTally::default();
        assert_eq!(tally.line(), None);
        tally.add(&report("read_file", CallOutcome::Ok));
        tally.add(&report("write_file", CallOutcome::Declined));
        assert_eq!(tally.line(), None);
    }

    #[test]
    fn problems_are_grouped_by_tool_and_outcome() {
        let mut tally = CallTally::default();
        tally.add(&report("edit_file", CallOutcome::EditNoMatch));
        tally.add(&report("read_file", CallOutcome::Ok));
        tally.add(&report("edit_file", CallOutcome::EditNoMatch));
        tally.add(&report("exec", CallOutcome::Denied));
        assert_eq!(
            tally.line().as_deref(),
            Some("Tools: 3 of 4 calls did not work: edit_file (text not found) ×2, exec (denied)")
        );
    }

    #[test]
    fn skipped_and_waiting_calls_are_not_counted() {
        let mut tally = CallTally::default();
        tally.add(&report("read_file", CallOutcome::Skipped));
        tally.add(&report("write_file", CallOutcome::Interrupted));
        tally.add(&report("bogus", CallOutcome::UnknownTool));
        assert_eq!(
            tally.line().as_deref(),
            Some("Tools: 1 of 1 call did not work: bogus (unknown tool)")
        );
    }
}
