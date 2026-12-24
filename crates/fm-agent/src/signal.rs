//! Content-free facts about how each tool call went (task 0408), derived from the typed
//! [`CallReport`]s of a turn (task 0412).
//!
//! A [`TurnSignal`] carries a tool's name and, for a failure, a *category*: the stable name of the
//! call's [`CallOutcome`], never the arguments, the result, a path or the free-text message, which
//! can quote any of them. [`TurnSignal::of_call`] turns one report into its signals, in this
//! order: one [`Repaired`](TurnSignal::Repaired) for each repair the harness made to the model's
//! call, [`RepeatedCall`](TurnSignal::RepeatedCall) when it repeats the call before, then at most
//! one outcome. A call that interrupted the turn for the person has no outcome yet (the host
//! settles it later); a call the loop never ran (skipped, cancelled) has no signals at all. A host
//! adds [`TurnEnd`](TurnSignal::TurnEnd) after the last call, from
//! [`TurnEnd::kind`](crate::TurnEnd::kind).

use crate::outcome::{CallOutcome, CallReport};

/// How the harness repaired a call so it could run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Repair {
    /// An argument was written under an alias or another spelling of its name (task 0360).
    Alias,
    /// The arguments were not valid JSON and were repaired (task 0360).
    Json,
}

impl Repair {
    /// The stable code of the repair.
    pub fn code(self) -> &'static str {
        match self {
            Self::Alias => "alias",
            Self::Json => "json",
        }
    }
}

/// One fact about a tool call or the end of a turn. See the module docs for the order.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TurnSignal {
    /// The call ran and returned a result.
    Ok {
        /// The tool's name as the model called it.
        tool: String,
    },
    /// The harness repaired the call before it ran.
    Repaired {
        /// The tool's name as the model called it.
        tool: String,
        /// What was repaired.
        kind: Repair,
    },
    /// The model called a tool that does not exist (task 0423). The name is the model's, cleaned
    /// by [`probe_name`].
    UnknownName {
        /// The name it wrote.
        name: String,
    },
    /// The model wrote an argument under another name than the tool declares (task 0423).
    ArgumentAlias {
        /// The tool.
        tool: String,
        /// The argument name as written, cleaned by [`probe_name`].
        written: String,
    },
    /// The arguments did not fit the tool's schema, so it never ran.
    SchemaRejected {
        /// The tool's name as the model called it.
        tool: String,
        /// The outcome's stable name.
        category: &'static str,
    },
    /// The tool failed, or the call was stopped by the repetition guard.
    ToolError {
        /// The tool's name as the model called it; `unknown` for a name no tool has.
        tool: String,
        /// The outcome's stable name (`failed`, `edit_no_match`, `unknown_tool`, ...).
        category: &'static str,
    },
    /// The permission policy, a hook or the sandbox refused the call.
    PolicyDenied {
        /// The tool's name as the model called it.
        tool: String,
    },
    /// The person was asked and declined the call.
    PersonDenied {
        /// The tool's name as the model called it.
        tool: String,
    },
    /// The call has the same tool and (normalised) arguments as the call before it.
    RepeatedCall {
        /// The tool's name as the model called it.
        tool: String,
    },
    /// The loop asked the model to go on after a reply without calls (task 0471): `kind` is
    /// `open_items`, `complete` or `phrase`.
    Nudged {
        /// Why.
        kind: &'static str,
    },
    /// The reply after a nudge made calls: the nudge led somewhere.
    NudgeFollowed {
        /// The nudge's kind.
        kind: &'static str,
    },
    /// The turn ended.
    TurnEnd {
        /// [`TurnEnd::kind`](crate::TurnEnd::kind): `answer`, `step_limit`, ...
        kind: &'static str,
    },
}

/// The tool name signals use for a call of a tool that does not exist, so a made-up name never
/// becomes a row of its own.
pub const UNKNOWN_TOOL: &str = "unknown";

/// How much a failed call counts as friction.
pub const WEIGHT_FAILURE: f64 = 1.0;
/// How much a call that repeats the one before counts.
pub const WEIGHT_REPEAT: f64 = 1.5;
/// How much a repair counts.
pub const WEIGHT_REPAIR: f64 = 0.5;
/// How much a refused call counts.
pub const WEIGHT_DENIAL: f64 = 0.25;

/// Longest name a model made up that is kept, in characters.
const MAX_PROBE_NAME: usize = 40;

/// A name the model wrote, when it looks like a name; `other` when it does not, so that no free
/// text the model puts there is ever kept.
pub fn probe_name(name: &str) -> String {
    let plain = !name.is_empty()
        && name.len() <= MAX_PROBE_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if plain { name } else { "other" }.to_owned()
}

impl TurnSignal {
    /// The signals of one finished call, in the order of the module docs.
    pub fn of_call(report: &CallReport) -> Vec<Self> {
        let tool = if report.outcome == CallOutcome::UnknownTool {
            UNKNOWN_TOOL.to_owned()
        } else {
            report.call.name.clone()
        };
        let outcome = match report.outcome {
            CallOutcome::Skipped => return Vec::new(),
            CallOutcome::Interrupted => None,
            CallOutcome::Ok => Some(Self::Ok { tool: tool.clone() }),
            CallOutcome::InvalidArguments => Some(Self::SchemaRejected {
                tool: tool.clone(),
                category: report.outcome.as_str(),
            }),
            CallOutcome::Denied => Some(Self::PolicyDenied { tool: tool.clone() }),
            CallOutcome::Declined => Some(Self::PersonDenied { tool: tool.clone() }),
            CallOutcome::Failed
            | CallOutcome::UnknownTool
            | CallOutcome::EditNoMatch
            | CallOutcome::EditAmbiguous
            | CallOutcome::RepeatLimit => Some(Self::ToolError {
                tool: tool.clone(),
                category: report.outcome.as_str(),
            }),
        };
        let mut signals: Vec<Self> = report
            .repairs
            .iter()
            .map(|kind| Self::Repaired {
                tool: tool.clone(),
                kind: *kind,
            })
            .collect();
        if report.outcome == CallOutcome::UnknownTool {
            signals.push(Self::UnknownName {
                name: probe_name(&report.call.name),
            });
        }
        signals.extend(report.renamed.iter().map(|written| Self::ArgumentAlias {
            tool: tool.clone(),
            written: probe_name(written),
        }));
        if report.repeats_previous {
            signals.push(Self::RepeatedCall { tool: tool.clone() });
        }
        signals.extend(outcome);
        signals
    }

    /// The tool the signal is about; `None` for the end of the turn.
    pub fn tool(&self) -> Option<&str> {
        match self {
            Self::Ok { tool }
            | Self::Repaired { tool, .. }
            | Self::SchemaRejected { tool, .. }
            | Self::ToolError { tool, .. }
            | Self::PolicyDenied { tool }
            | Self::PersonDenied { tool }
            | Self::RepeatedCall { tool } => Some(tool),
            // A probe says something about the model, not about a tool's friction.
            Self::UnknownName { .. }
            | Self::ArgumentAlias { .. }
            | Self::Nudged { .. }
            | Self::NudgeFollowed { .. }
            | Self::TurnEnd { .. } => None,
        }
    }

    /// Whether this is the outcome of a call (as opposed to a note about it or the turn's end).
    pub fn is_outcome(&self) -> bool {
        !matches!(
            self,
            Self::Repaired { .. }
                | Self::UnknownName { .. }
                | Self::ArgumentAlias { .. }
                | Self::RepeatedCall { .. }
                | Self::Nudged { .. }
                | Self::NudgeFollowed { .. }
                | Self::TurnEnd { .. }
        )
    }

    /// How much the signal counts as friction. A refusal by the person or a rule is not the
    /// model's fault, so it weighs least.
    pub fn friction_weight(&self) -> f64 {
        match self {
            Self::SchemaRejected { .. } | Self::ToolError { .. } => WEIGHT_FAILURE,
            Self::RepeatedCall { .. } => WEIGHT_REPEAT,
            Self::Repaired { .. } => WEIGHT_REPAIR,
            Self::PolicyDenied { .. } | Self::PersonDenied { .. } => WEIGHT_DENIAL,
            Self::Ok { .. }
            | Self::UnknownName { .. }
            | Self::ArgumentAlias { .. }
            | Self::Nudged { .. }
            | Self::NudgeFollowed { .. }
            | Self::TurnEnd { .. } => 0.0,
        }
    }

    /// Whether the call failed to produce a result.
    pub fn is_failure(&self) -> bool {
        self.is_outcome() && !matches!(self, Self::Ok { .. })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::message::ToolCallRecord;

    fn report(name: &str, outcome: CallOutcome, repairs: Vec<Repair>, repeats: bool) -> CallReport {
        CallReport {
            call: ToolCallRecord {
                id: "c1".to_owned(),
                name: name.to_owned(),
                arguments: json!({"path": "secret/a.txt"}),
            },
            outcome,
            duration: Duration::ZERO,
            result: "Error: secret/a.txt not found".to_owned(),
            result_bytes: 0,
            edit_tier: None,
            repairs,
            renamed: Vec::new(),
            repeats_previous: repeats,
        }
    }

    #[test]
    fn a_call_gives_its_repairs_then_a_repeat_then_its_outcome() {
        let signals = TurnSignal::of_call(&report(
            "edit_file",
            CallOutcome::EditNoMatch,
            vec![Repair::Json, Repair::Alias],
            true,
        ));
        assert_eq!(
            signals,
            vec![
                TurnSignal::Repaired {
                    tool: "edit_file".into(),
                    kind: Repair::Json
                },
                TurnSignal::Repaired {
                    tool: "edit_file".into(),
                    kind: Repair::Alias
                },
                TurnSignal::RepeatedCall {
                    tool: "edit_file".into()
                },
                TurnSignal::ToolError {
                    tool: "edit_file".into(),
                    category: "edit_no_match"
                },
            ]
        );
        assert!(!format!("{signals:?}").contains("secret"));
    }

    #[test]
    fn a_made_up_name_and_an_alias_are_probed_by_name_only() {
        let mut unknown = report("replace", CallOutcome::UnknownTool, Vec::new(), false);
        unknown.renamed = vec!["file_path".into(), "not a name: secret/a.txt".into()];
        let signals = TurnSignal::of_call(&unknown);
        assert!(signals.contains(&TurnSignal::UnknownName {
            name: "replace".into()
        }));
        assert!(signals.contains(&TurnSignal::ArgumentAlias {
            tool: UNKNOWN_TOOL.into(),
            written: "other".into()
        }));
        assert_eq!(probe_name("a b"), "other");
        assert_eq!(probe_name(&"x".repeat(41)), "other");
    }

    #[test]
    fn each_outcome_maps_to_one_signal_and_skipped_or_interrupted_calls_to_none() {
        let one = |outcome| TurnSignal::of_call(&report("exec", outcome, Vec::new(), false));
        assert_eq!(
            one(CallOutcome::Ok),
            vec![TurnSignal::Ok {
                tool: "exec".into()
            }]
        );
        assert_eq!(
            one(CallOutcome::InvalidArguments),
            vec![TurnSignal::SchemaRejected {
                tool: "exec".into(),
                category: "invalid_arguments"
            }]
        );
        assert_eq!(
            one(CallOutcome::Denied),
            vec![TurnSignal::PolicyDenied {
                tool: "exec".into()
            }]
        );
        assert_eq!(
            one(CallOutcome::Declined),
            vec![TurnSignal::PersonDenied {
                tool: "exec".into()
            }]
        );
        assert_eq!(
            one(CallOutcome::UnknownTool),
            vec![
                TurnSignal::UnknownName {
                    name: "exec".into()
                },
                TurnSignal::ToolError {
                    tool: UNKNOWN_TOOL.into(),
                    category: "unknown_tool"
                }
            ]
        );
        assert!(one(CallOutcome::Skipped).is_empty());
        assert!(one(CallOutcome::Interrupted).is_empty());
    }
}
