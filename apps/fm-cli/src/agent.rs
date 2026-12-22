//! `fm-cli agent`: one agent turn without the desktop app (tasks 0399, 0413), for scripts, CI and
//! evaluations. It is flag parsing and printing over the headless agent of `fm-application`,
//! which runs the shared agent session; the loop, tools, permissions and token counts are not
//! copied here, and nothing a run is told changes the app's saved settings.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Args;
use fm_application::headless::{
    HeadlessModel, HeadlessReport, HeadlessRequest, PermissionMode, Policy,
};
use fm_application::llm_profiles::EndpointSettings;
use fm_application::{FileManagerService, ServiceConfig};
use serde::Serialize;

/// How long an endpoint may stay silent before the run gives up on it.
const ENDPOINT_IDLE_SECONDS: u64 = 300;

/// The flags of `fm-cli agent`.
#[derive(Debug, Clone, Args)]
pub(crate) struct AgentCommand {
    /// The folder the agent works in
    #[arg(long)]
    pub folder: PathBuf,

    /// The question or task
    #[arg(long)]
    pub prompt: String,

    /// An OpenAI-compatible endpoint for this run only (base URL, with or without /v1); nothing
    /// about it is saved
    #[arg(long, requires = "model", conflicts_with = "profile")]
    pub endpoint: Option<String>,

    /// The model to ask at --endpoint
    #[arg(long, requires = "endpoint")]
    pub model: Option<String>,

    /// The environment variable that holds the endpoint's API key (the key is never printed or
    /// written)
    #[arg(long, requires = "endpoint")]
    pub api_key_env: Option<String>,

    /// The endpoint takes tool calls natively
    #[arg(long, requires = "endpoint", conflicts_with = "text_tools")]
    pub native_tools: bool,

    /// The endpoint gets tools in the prompt (the default for --endpoint)
    #[arg(long, requires = "endpoint")]
    pub text_tools: bool,

    /// The model at --endpoint can look at images
    #[arg(long, requires = "endpoint")]
    pub vision: bool,

    /// Saved profile (name or id) to use as it is; the settings are not changed. Without
    /// --endpoint or --profile the app's chat role is used
    #[arg(long)]
    pub profile: Option<String>,

    /// Let the agent create and edit files in the folder
    #[arg(long)]
    pub allow_edits: bool,

    /// Let the agent run commands (each as the permission mode allows)
    #[arg(long)]
    pub allow_exec: bool,

    /// Let the agent read public web pages
    #[arg(long)]
    pub allow_web: bool,

    /// Answer every approval the agent asks for with yes; without it each is declined, so the run
    /// never waits for a person
    #[arg(long)]
    pub auto_approve: bool,

    /// Most model calls before the run stops
    #[arg(long)]
    pub max_steps: Option<usize>,

    /// Longest the whole run may take, in seconds
    #[arg(long)]
    pub timeout: Option<u64>,

    /// Record every model call of the run to this cassette file, to replay later with --replay
    #[arg(long)]
    pub record: Option<PathBuf>,

    /// Answer from a cassette recorded with --record instead of a model; a request that was not
    /// recorded fails the run, saying where it differs
    #[arg(long, conflicts_with_all = ["endpoint", "profile"])]
    pub replay: Option<PathBuf>,

    /// Write what the run did as JSON lines (one event per line)
    #[arg(long)]
    pub trajectory: Option<PathBuf>,

    /// Write what the run did as a Harbor ATIF v1.8 document
    #[arg(long)]
    pub atif: Option<PathBuf>,

    /// Print one JSON object (ok, answer, steps, changes, usage, wall_ms, error) instead of text
    #[arg(long)]
    pub json: bool,

    /// Where the app keeps its settings and profiles (default: the app's own directory)
    #[arg(long)]
    pub config_dir: Option<PathBuf>,
}

impl AgentCommand {
    /// What the flags ask the headless agent to do.
    pub(crate) fn request(&self) -> HeadlessRequest {
        let model = match (&self.replay, &self.endpoint, &self.profile) {
            (Some(cassette), _, _) => HeadlessModel::Replay(cassette.clone()),
            (None, Some(base_url), _) => HeadlessModel::Endpoint(EndpointSettings {
                base_url: base_url.clone(),
                model: self.model.clone().unwrap_or_default(),
                api_key_env: self.api_key_env.clone(),
                native_tools: self.native_tools,
                vision: self.vision,
                context_window: None,
                timeout: Duration::from_secs(ENDPOINT_IDLE_SECONDS),
            }),
            (None, None, Some(profile)) => HeadlessModel::SavedProfile(profile.clone()),
            (None, None, None) => HeadlessModel::ChatRole,
        };
        HeadlessRequest {
            folder: self.folder.clone(),
            prompt: self.prompt.clone(),
            model,
            policy: Policy::with_mode(if self.allow_edits {
                PermissionMode::AcceptEdits
            } else {
                PermissionMode::Plan
            }),
            allow_web: self.allow_web,
            allow_commands: self.allow_exec,
            auto_approve: self.auto_approve,
            max_steps: self.max_steps,
            timeout: self.timeout.map(Duration::from_secs),
            record: self.record.clone(),
        }
    }
}

/// How a run ended, for printing and for the exit code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct AgentOutcome {
    /// The turn ended with an answer.
    pub ok: bool,
    /// The answer, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// What the agent did, in order; the last line gives the tokens used.
    pub steps: Vec<String>,
    /// Files the agent changed, relative to the folder.
    pub changes: Vec<String>,
    /// The tokens the model calls used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// How long the run took, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wall_ms: Option<u64>,
    /// Why the turn did not end with an answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Why the cassette asked for with --record was not written; the run then counts as failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_error: Option<String>,
}

/// Token counts as printed in JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct Usage {
    pub input: u64,
    pub output: u64,
    pub cached: u64,
}

impl From<&HeadlessReport> for AgentOutcome {
    fn from(report: &HeadlessReport) -> Self {
        Self {
            ok: report.ok() && report.recording_error.is_none(),
            answer: report.answer.clone(),
            steps: report.steps.clone(),
            changes: report.changes.clone(),
            usage: Some(Usage {
                input: report.usage.input,
                output: report.usage.output,
                cached: report.usage.cached,
            }),
            wall_ms: Some(u64::try_from(report.wall.as_millis()).unwrap_or(u64::MAX)),
            error: report.failure.clone(),
            recording_error: report.recording_error.clone(),
        }
    }
}

/// Writes the trajectory files the flags ask for.
fn write_trajectories(command: &AgentCommand, report: &HeadlessReport) -> Result<()> {
    let write = |path: &Path, text: String| {
        std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
    };
    if let Some(path) = &command.trajectory {
        write(path, report.trajectory.to_jsonl())?;
    }
    if let Some(path) = &command.atif {
        write(path, report.trajectory.to_atif().to_json_pretty() + "\n")?;
    }
    Ok(())
}

/// Runs one turn on `service`. `on_step` sees each step as it happens.
pub(crate) async fn run_with(
    service: &FileManagerService,
    command: &AgentCommand,
    on_step: &mut (dyn FnMut(&str) + Send),
) -> Result<AgentOutcome> {
    let report = service
        .run_headless_agent(command.request(), on_step)
        .await?;
    write_trajectories(command, &report)?;
    Ok(AgentOutcome::from(&report))
}

/// Runs one turn against the app's own settings (or `--config-dir`).
pub(crate) async fn run(
    command: &AgentCommand,
    on_step: &mut (dyn FnMut(&str) + Send),
) -> Result<AgentOutcome> {
    let service = open_service(command.config_dir.as_deref());
    run_with(&service, command, on_step).await
}

/// The service on the app's own settings and profiles, or on `config_dir`.
pub(crate) fn open_service(config_dir: Option<&Path>) -> FileManagerService {
    let settings_dir = config_dir.map_or_else(
        || {
            dirs::config_dir()
                .unwrap_or_else(|| PathBuf::from(".procyon-config"))
                .join("procyon")
        },
        Path::to_path_buf,
    );
    let workspace_dir = config_dir.map_or_else(
        fm_application::workspace::JsonFileWorkspaceRepository::default_directory,
        |dir| dir.join("workspaces"),
    );
    FileManagerService::from_config(
        ServiceConfig::new(
            fm_transport_dto::RuntimeKindDto::Mock,
            workspace_dir,
            settings_dir,
        )
        .events(fm_events::EventBus::default()),
    )
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        agent: AgentCommand,
    }

    fn parse(flags: &[&str]) -> Result<AgentCommand, clap::Error> {
        let mut args = vec!["agent", "--folder", ".", "--prompt", "what is here?"];
        args.extend_from_slice(flags);
        Cli::try_parse_from(args).map(|cli| cli.agent)
    }

    fn command(folder: &Path) -> AgentCommand {
        let mut command = parse(&[]).unwrap();
        command.folder = folder.to_owned();
        command
    }

    #[test]
    fn a_turn_is_read_only_and_asks_nobody_unless_told_otherwise() {
        let request = parse(&[]).unwrap().request();
        assert_eq!(request.policy.mode, PermissionMode::Plan);
        assert!(!request.allow_commands && !request.allow_web && !request.auto_approve);
        assert_eq!(request.model, HeadlessModel::ChatRole);
        let editing = parse(&[
            "--allow-edits",
            "--allow-exec",
            "--auto-approve",
            "--max-steps",
            "5",
            "--timeout",
            "30",
        ])
        .unwrap()
        .request();
        assert_eq!(editing.policy.mode, PermissionMode::AcceptEdits);
        assert!(editing.allow_commands && editing.auto_approve);
        assert_eq!(editing.max_steps, Some(5));
        assert_eq!(editing.timeout, Some(Duration::from_secs(30)));
    }

    #[test]
    fn record_and_replay_are_flags_and_replay_excludes_a_live_model() {
        let recording = parse(&["--record", "run.json"]).unwrap().request();
        assert_eq!(recording.record, Some(PathBuf::from("run.json")));
        assert_eq!(recording.model, HeadlessModel::ChatRole);
        let replaying = parse(&["--replay", "run.json", "--record", "again.json"])
            .unwrap()
            .request();
        assert_eq!(
            replaying.model,
            HeadlessModel::Replay(PathBuf::from("run.json"))
        );
        assert!(parse(&["--replay", "run.json", "--profile", "x"]).is_err());
        assert!(parse(&["--replay", "run.json", "--endpoint", "http://localhost:1"]).is_err());
    }

    #[test]
    fn an_endpoint_is_named_for_the_run_and_the_key_stays_in_its_variable() {
        let request = parse(&[
            "--endpoint",
            "http://localhost:11434/v1",
            "--model",
            "qwen",
            "--api-key-env",
            "MY_KEY",
            "--native-tools",
        ])
        .unwrap()
        .request();
        let HeadlessModel::Endpoint(settings) = request.model else {
            panic!("{:?}", request.model);
        };
        assert_eq!(settings.base_url, "http://localhost:11434/v1");
        assert_eq!(settings.model, "qwen");
        assert_eq!(settings.api_key_env.as_deref(), Some("MY_KEY"));
        assert!(settings.native_tools);
    }

    #[test]
    fn a_profile_is_used_as_it_is() {
        let request = parse(&["--profile", "local"]).unwrap().request();
        assert_eq!(request.model, HeadlessModel::SavedProfile("local".into()));
    }

    #[test]
    fn flags_that_do_not_fit_together_are_refused() {
        assert!(parse(&["--endpoint", "http://x"]).is_err(), "needs --model");
        assert!(parse(&["--model", "m"]).is_err(), "needs --endpoint");
        assert!(parse(&["--endpoint", "http://x", "--model", "m", "--profile", "p"]).is_err());
        assert!(
            parse(&[
                "--endpoint",
                "http://x",
                "--model",
                "m",
                "--native-tools",
                "--text-tools"
            ])
            .is_err()
        );
        assert!(parse(&["--api-key-env", "K"]).is_err());
    }

    #[tokio::test]
    async fn without_a_model_the_run_fails_and_says_why() {
        let data = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let service = FileManagerService::from_config(ServiceConfig::new(
            fm_transport_dto::RuntimeKindDto::Mock,
            data.path().join("workspaces"),
            data.path().join("settings"),
        ));
        let outcome = run_with(&service, &command(folder.path()), &mut |_| {})
            .await
            .unwrap();
        assert!(!outcome.ok);
        assert_eq!(outcome.answer, None);
        assert!(outcome.error.unwrap().contains("chat role"));
    }

    #[tokio::test]
    async fn a_bad_folder_prompt_or_profile_is_refused_before_any_model_call() {
        let data = tempfile::tempdir().unwrap();
        let service = FileManagerService::from_config(ServiceConfig::new(
            fm_transport_dto::RuntimeKindDto::Mock,
            data.path().join("workspaces"),
            data.path().join("settings"),
        ));
        let missing = command(&data.path().join("nope"));
        assert!(run_with(&service, &missing, &mut |_| {}).await.is_err());
        let empty = AgentCommand {
            prompt: "  ".into(),
            ..command(data.path())
        };
        assert!(run_with(&service, &empty, &mut |_| {}).await.is_err());
        let unknown = AgentCommand {
            profile: Some("nobody".into()),
            ..command(data.path())
        };
        let error = run_with(&service, &unknown, &mut |_| {}).await.unwrap_err();
        assert!(error.to_string().contains("no profile named"));
    }

    #[test]
    fn the_json_outcome_omits_what_is_absent() {
        let outcome = AgentOutcome {
            ok: true,
            answer: Some("Hi".into()),
            steps: vec!["Read a.txt".into()],
            ..AgentOutcome::default()
        };
        assert_eq!(
            serde_json::to_string(&outcome).unwrap(),
            r#"{"ok":true,"answer":"Hi","steps":["Read a.txt"],"changes":[]}"#
        );
    }
}
