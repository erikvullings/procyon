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

    /// Adds what was counted elsewhere.
    pub fn add_usage(&mut self, usage: Self) {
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

impl std::fmt::Display for MemberUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} on {} ({} at {}): {} calls, {} tokens in, {} out",
            self.member,
            self.profile,
            self.model,
            self.endpoint,
            self.calls,
            self.usage.input,
            self.usage.output
        )
    }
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

fn unwritable(path: &Path) -> impl FnOnce(std::io::Error) -> CliError {
    let path = path.to_path_buf();
    move |source| CliError::Output { path, source }
}

/// Refuses files that cannot be written before the run does its work; makes those that do not
/// exist.
pub fn check_files(files: &Files<'_>) -> Result<(), CliError> {
    for path in [files.trajectory, files.atif].into_iter().flatten() {
        std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .map_err(unwritable(path))?;
    }
    Ok(())
}

/// Writes the trajectory files the flags ask for, each whether or not the other can be.
pub fn write_files(trajectory: &Trajectory, files: &Files<'_>) -> Vec<CliError> {
    let write = |path: &Path, text: String| std::fs::write(path, text).map_err(unwritable(path));
    let atif =
        || serde_json::to_string_pretty(&trajectory.to_atif()).unwrap_or_else(|_| "{}".to_owned());
    [
        files
            .trajectory
            .map(|path| write(path, trajectory.to_jsonl())),
        files.atif.map(|path| write(path, atif())),
    ]
    .into_iter()
    .flatten()
    .filter_map(Result::err)
    .collect()
}

#[cfg(test)]
mod tests {
    use sendril_agent::trajectory::{AgentInfo, TrajectoryEnd, TrajectoryRecorder};

    use super::*;

    #[test]
    fn one_file_that_cannot_be_written_does_not_cost_the_other() {
        let folder = tempfile::tempdir().expect("tempdir");
        let (gone, atif) = (
            folder.path().join("no/such/t"),
            folder.path().join("a.json"),
        );
        let files = Files {
            trajectory: Some(&gone),
            atif: Some(&atif),
        };
        assert!(check_files(&files).is_err(), "known before the run");
        let info = AgentInfo {
            name: "t".into(),
            version: "1".into(),
            model_name: None,
        };
        let trajectory = TrajectoryRecorder::new("id".to_owned(), info)
            .finish(TrajectoryEnd::Answer("a".into()));
        assert_eq!(write_files(&trajectory, &files).len(), 1);
        assert!(atif.is_file());
    }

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
