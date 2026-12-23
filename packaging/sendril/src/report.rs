//! What a run reports: the JSON object of `--json`, the exit code, and the trajectory files.

use std::path::Path;
use std::time::Duration;

use sendril_agent::TokenUsage;
use sendril_agent::trajectory::Trajectory;
use serde::Serialize;

use crate::error::{CliError, Exit};

/// Token counts as printed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    /// Tokens sent.
    pub input: u64,
    /// Tokens written.
    pub output: u64,
    /// Of the input, tokens the server had cached.
    pub cached: u64,
}

impl From<TokenUsage> for Usage {
    fn from(usage: TokenUsage) -> Self {
        Self {
            input: usage.input,
            output: usage.output,
            cached: usage.cached,
        }
    }
}

impl Usage {
    /// Adds `usage`.
    pub fn add(&mut self, usage: TokenUsage) {
        self.input += usage.input;
        self.output += usage.output;
        self.cached += usage.cached;
    }
}

/// What one sub-agent or member used on one profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemberUse {
    /// The member, or `sub-agent`.
    pub member: String,
    /// The profile it ran on (`lead`: the coordinator's).
    pub profile: String,
    /// The model asked.
    pub model: String,
    /// Where it was asked.
    pub endpoint: String,
    /// Model calls.
    pub calls: u64,
    /// Their tokens.
    pub usage: Usage,
}

/// The object `--json` prints: the shape `fm-cli agent --json` prints, so the benchmark reads both.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct RunReport {
    /// The turn ended with an answer.
    pub ok: bool,
    /// The answer, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// What the agent did, in order.
    pub steps: Vec<String>,
    /// Files the agent changed, relative to the workspace.
    pub changes: Vec<String>,
    /// How many times the older history was summarised to stay inside the context window.
    pub compactions: usize,
    /// The tokens the model calls used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// What each sub-agent or team member used.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<MemberUse>,
    /// How long the run took, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wall_ms: Option<u64>,
    /// Why the turn did not end with an answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl RunReport {
    /// The wall-clock time as the report keeps it.
    pub fn wall(wall: Duration) -> Option<u64> {
        Some(u64::try_from(wall.as_millis()).unwrap_or(u64::MAX))
    }
}

/// A finished run: what to print, how to exit and what to record.
#[derive(Debug)]
pub struct RunOutcome {
    /// The report.
    pub report: RunReport,
    /// The exit the process ends with.
    pub exit: Exit,
    /// The run as the harness recorded it.
    pub trajectory: Trajectory,
}

/// Where a run's files go, as the flags name them.
#[derive(Debug, Clone, Default)]
pub struct Files<'a> {
    /// `--trajectory`: JSON lines.
    pub trajectory: Option<&'a Path>,
    /// `--atif`: a Harbor ATIF document.
    pub atif: Option<&'a Path>,
}

/// Writes the trajectory files the flags ask for.
pub fn write_files(outcome: &RunOutcome, files: &Files<'_>) -> Result<(), CliError> {
    let write = |path: &Path, text: String| {
        std::fs::write(path, text).map_err(|source| CliError::Output {
            path: path.to_path_buf(),
            source,
        })
    };
    if let Some(path) = files.trajectory {
        write(path, outcome.trajectory.to_jsonl())?;
    }
    if let Some(path) = files.atif {
        let document = serde_json::to_string_pretty(&outcome.trajectory.to_atif())
            .unwrap_or_else(|_| "{}".to_owned());
        write(path, document)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_json_has_the_shape_the_benchmark_reads() {
        let report = RunReport {
            ok: true,
            answer: Some("done".into()),
            steps: vec!["Read a.txt".into()],
            changes: vec!["a.txt".into()],
            compactions: 2,
            usage: Some(Usage {
                input: 10,
                output: 2,
                cached: 1,
            }),
            members: Vec::new(),
            wall_ms: RunReport::wall(Duration::from_millis(1500)),
            error: None,
        };
        let json: serde_json::Value = serde_json::to_value(&report).expect("json");
        assert_eq!(json["ok"], true);
        assert_eq!(json["usage"]["input"], 10);
        assert_eq!(json["wall_ms"], 1500);
        assert_eq!(json["compactions"], 2);
        assert!(json.get("error").is_none());
    }
}
