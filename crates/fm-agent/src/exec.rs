//! Running commands from a turn (task 0392): `exec` runs one command line in the working folder and
//! returns its exit status and output; with `background` it starts a process the model reads with
//! `process_output` and stops with `process_stop`.
//!
//! The harness only checks the request; the host's [`CommandRunner`] runs it, bounds time and
//! output, and decides where (a local folder) it can run at all. Whether a call may run is the
//! permission policy's decision (task 0391): `exec` is an [`Execute`](crate::ToolClass::Execute)
//! tool that does not ask by itself, so under the default mode every call goes to the person
//! through the host's [`PermissionGate`](crate::PermissionGate), with the command and its
//! explanation on the card.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::policy::ToolClass;
use crate::registry::ToolRegistry;
use crate::tool::{ToolContext, ToolEffect, ToolOutcome, ToolOutput, Typed, TypedTool};

/// Default time a command may run before it is stopped, in seconds.
pub const DEFAULT_EXEC_TIMEOUT_SECS: u32 = 120;
/// Longest time a foreground command may run, in seconds.
pub const MAX_EXEC_TIMEOUT_SECS: u32 = 600;
/// Longest command line, in characters.
pub const MAX_COMMAND_CHARS: usize = 4096;
/// Longest explanation kept, in characters.
const MAX_EXPLANATION_CHARS: usize = 600;

/// One command the model asked to run, checked: one line, an explanation, a bounded timeout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecRequest {
    /// The command line, trimmed.
    pub command: String,
    /// What it does and why, for the person.
    pub explanation: String,
    /// How long it may run, in seconds (foreground only).
    pub timeout_secs: u32,
    /// Whether it keeps running in the background after the call returns.
    pub background: bool,
    /// Whether the model asks to run outside the operating-system sandbox (task 0476). Under the
    /// default mode the person is asked, as for any command.
    pub unsandboxed: bool,
    /// Whether the model asks for network access inside the sandbox.
    pub network: bool,
}

/// What a sandboxed command may touch (task 0476): the host applies it with the operating
/// system's own mechanism (Seatbelt on macOS, bubblewrap on Linux). Reading is open except for
/// `denied`: toolchains live in many places and a command that cannot read its own compiler is
/// no use; what must stay private is named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxProfile {
    /// Folders the command may write in, besides the devices a shell needs.
    pub writable: Vec<PathBuf>,
    /// Folders and files the command can neither read nor write: credentials.
    pub denied: Vec<PathBuf>,
    /// Folders in which the content of files with a secret name
    /// ([`is_secret_name`](crate::paths::is_secret_name)) can be neither read nor changed. macOS
    /// and Linux enforce it; Windows does not.
    pub secrets_in: Vec<PathBuf>,
    /// Whether the command may use the network.
    pub network: bool,
}

/// Folders of a home folder that hold credentials, beyond the names `is_credential_folder` knows.
const CREDENTIAL_PATHS: &[&str] = &[
    ".ssh",
    ".aws",
    ".kube",
    ".gnupg",
    ".docker",
    ".azure",
    ".config/gcloud",
    ".config/gh",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".pgpass",
    ".git-credentials",
    "Library/Keychains",
];

impl SandboxProfile {
    /// The default profile: write in `workspace` and `temp`, no credential folders of `home`,
    /// no network.
    pub fn for_workspace(workspace: &Path, temp: &Path, home: Option<&Path>) -> Self {
        Self {
            writable: vec![workspace.to_path_buf(), temp.to_path_buf()],
            denied: home
                .map(|home| {
                    CREDENTIAL_PATHS
                        .iter()
                        .map(|path| home.join(path))
                        .collect()
                })
                .unwrap_or_default(),
            secrets_in: Vec::new(),
            network: false,
        }
    }
}

/// A background process that ended, with what the model has not read of it yet (task 0572).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedProcess {
    /// The id `exec` returned for it.
    pub id: String,
    /// The command line.
    pub command: String,
    /// How it ended, as a sentence: `Exit status 0.`
    pub status: String,
    /// What it printed since the last read, bounded as `process_output` bounds it.
    pub output: String,
}

impl FinishedProcess {
    /// What the model is told.
    pub fn message(&self) -> String {
        format!(
            "[Background process {} ({}) ended; this is its report, not a message of the \
             person.]\n{}\n{}",
            self.id, self.command, self.status, self.output
        )
    }

    /// The step line for the person.
    pub fn step(&self) -> String {
        format!(
            "Background process {} ({}) ended. {}",
            self.id, self.command, self.status
        )
    }
}

/// The host's way to run commands in the working folder. Every answer is a step line and text for
/// the model; a refusal, a timeout and a failure are texts like any other result.
#[async_trait]
pub trait CommandRunner: Send + Sync {
    /// Runs `request`; a background request answers with the process id and its first output.
    async fn run(&self, ctx: &ToolContext<'_>, request: ExecRequest) -> ToolOutput;
    /// What background process `id` printed since the last read, and whether it still runs.
    async fn output(&self, id: &str) -> ToolOutput;
    /// Stops background process `id`.
    async fn stop(&self, id: &str) -> ToolOutput;
    /// The background processes that ended and whose end the model has not been told, each once:
    /// not again after this, nor after [`output`](Self::output) said it ended (task 0572). The
    /// turn loop asks before every step and gives the model what it gets. The default reports
    /// nothing, and the model then finds out with `process_output`.
    async fn finished(&self) -> Vec<FinishedProcess> {
        Vec::new()
    }
    /// Whether `command` would run in the host's sandbox and does nothing the sandbox would not
    /// contain, so the policy may let it run without asking (task 0476). Hosts without a sandbox
    /// answer no.
    fn runs_harmless_in_sandbox(&self, _command: &str) -> bool {
        false
    }
    /// Whether this host runs commands in an operating-system sandbox unless a call asks to leave
    /// it, for the approval card to say so (task 0476).
    fn runs_in_sandbox(&self) -> bool {
        false
    }
}

/// The arguments of `exec`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExecArgs {
    /// One shell command line, run in the working folder.
    command: String,
    /// One or two sentences for the person: what the command does and why, naming what it
    /// reads, changes, deletes or downloads.
    explanation: String,
    /// Seconds it may run before it is stopped (default 120, at most 600). Ignored for
    /// background processes.
    timeout_seconds: Option<u32>,
    /// Keep it running after this call (a dev server, a watcher, a long build); read it with
    /// process_output and stop it with process_stop. You are told when it ends.
    background: Option<bool>,
    /// Commands run in a sandbox that writes only in the working folder and the temp folder, hides
    /// credential folders and has no network. Set this only after the sandbox refused something
    /// the command must do, and say why in `explanation`: the person is asked.
    unsandboxed: Option<bool>,
    /// Allows the network inside the sandbox, for a command that must download or call a server.
    network: Option<bool>,
}

/// The bounds of one `exec` call. The defaults are [`DEFAULT_EXEC_TIMEOUT_SECS`],
/// [`MAX_EXEC_TIMEOUT_SECS`] and [`MAX_COMMAND_CHARS`]; build one with [`ExecLimits::new`] and the
/// `with_` methods, since the struct may gain fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExecLimits {
    /// The timeout when the model gives none, in seconds.
    pub default_timeout_secs: u32,
    /// The longest timeout a call may ask for, in seconds.
    pub max_timeout_secs: u32,
    /// The longest command line, in characters.
    pub max_command_chars: usize,
}

impl Default for ExecLimits {
    fn default() -> Self {
        Self {
            default_timeout_secs: DEFAULT_EXEC_TIMEOUT_SECS,
            max_timeout_secs: MAX_EXEC_TIMEOUT_SECS,
            max_command_chars: MAX_COMMAND_CHARS,
        }
    }
}

impl ExecLimits {
    /// The defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the default and the longest timeout; the default never exceeds the longest.
    pub fn with_timeouts(mut self, default_secs: u32, max_secs: u32) -> Self {
        self.max_timeout_secs = max_secs.max(1);
        self.default_timeout_secs = default_secs.clamp(1, self.max_timeout_secs);
        self
    }

    /// Sets the longest command line, in characters.
    pub fn with_max_command_chars(mut self, chars: usize) -> Self {
        self.max_command_chars = chars.max(1);
        self
    }
}

/// `exec`: runs one command line through the host.
#[derive(Debug, Default, Clone, Copy)]
pub struct Exec {
    limits: ExecLimits,
}

impl Exec {
    /// The tool with the given bounds.
    pub fn new(limits: ExecLimits) -> Self {
        Self { limits }
    }
}

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for Exec {
    type Args = ExecArgs;

    fn name(&self) -> &'static str {
        "exec"
    }

    fn description(&self) -> &'static str {
        "Runs one shell command line in the working folder and returns its exit status and \
         output, for builds, tests, linters and scripts. Prefer the file tools for listing, \
         reading and searching files. Always give `explanation`: one or two plain sentences on \
         what the command does and why. Set `background` for something that keeps running (a \
         server, a watcher), then read it with process_output and stop it with process_stop. \
         While you work you are told when it ends, with its exit status and output; if your \
         answer depends on it, do not finish before it has ended."
    }

    fn argument_aliases(&self) -> &'static [(&'static str, &'static [&'static str])] {
        &[("command", &["cmd"]), ("timeout_seconds", &["timeout"])]
    }

    fn class(&self) -> ToolClass {
        ToolClass::Execute
    }

    fn subject(&self, args: &ExecArgs) -> Option<String> {
        Some(args.command.trim().to_owned())
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: ExecArgs) -> ToolOutcome<I> {
        let Some(runner) = ctx.commands else {
            return ToolOutcome::error("Run command", "running commands is not available here.");
        };
        let command = args.command.trim();
        // One approval runs exactly one line: a newline or control byte would run more.
        if command.is_empty()
            || command.chars().any(char::is_control)
            || command.chars().count() > self.limits.max_command_chars
        {
            return ToolOutcome::error(
                "Run command",
                format!(
                    "the command must be one non-empty line without control characters, at most \
                     {} characters.",
                    self.limits.max_command_chars
                ),
            );
        }
        let explanation = args.explanation.trim();
        if explanation.is_empty() {
            return ToolOutcome::error(
                "Run command",
                "give `explanation`: one or two sentences on what the command does and why.",
            );
        }
        let request = ExecRequest {
            command: command.to_owned(),
            explanation: explanation.chars().take(MAX_EXPLANATION_CHARS).collect(),
            timeout_secs: args
                .timeout_seconds
                .unwrap_or(self.limits.default_timeout_secs)
                .clamp(1, self.limits.max_timeout_secs),
            background: args.background.unwrap_or(false),
            unsandboxed: args.unsandboxed.unwrap_or(false),
            network: args.network.unwrap_or(false),
        };
        runner.run(ctx, request).await.into()
    }
}

/// The arguments of `process_output` and `process_stop`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProcessArgs {
    /// The id exec returned for the background process.
    id: String,
}

/// `process_output`: what a background process printed since the last read.
pub struct ProcessOutput;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for ProcessOutput {
    type Args = ProcessArgs;

    fn name(&self) -> &'static str {
        "process_output"
    }

    fn description(&self) -> &'static str {
        "Returns what a background process started with exec printed since the last read, and \
         whether it still runs."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: ProcessArgs) -> ToolOutcome<I> {
        match ctx.commands {
            Some(runner) => runner.output(args.id.trim()).await.into(),
            None => ToolOutcome::error("Process output", "there are no processes here."),
        }
    }
}

/// `process_stop`: stops a background process the model started.
pub struct ProcessStop;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for ProcessStop {
    type Args = ProcessArgs;

    fn name(&self) -> &'static str {
        "process_stop"
    }

    fn description(&self) -> &'static str {
        "Stops a background process started with exec."
    }

    fn class(&self) -> ToolClass {
        // It only ends what this conversation itself started.
        ToolClass::Read
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: ProcessArgs) -> ToolOutcome<I> {
        match ctx.commands {
            Some(runner) => runner.stop(args.id.trim()).await.into(),
            None => ToolOutcome::error("Stop process", "there are no processes here."),
        }
    }
}

/// Adds `exec`, `process_output` and `process_stop` to a registry.
pub fn register_exec<I: Send + 'static>(registry: &mut ToolRegistry<I>) {
    register_exec_with(registry, ExecLimits::default());
}

/// Like [`register_exec`], with the bounds in `limits`.
pub fn register_exec_with<I: Send + 'static>(registry: &mut ToolRegistry<I>, limits: ExecLimits) {
    registry
        .register(Typed(Exec::new(limits)))
        .register(Typed(ProcessOutput))
        .register(Typed(ProcessStop));
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;

    use super::*;
    use crate::{AgentTool, SkillCatalogue};

    #[derive(Default)]
    struct Recorded(Mutex<Vec<ExecRequest>>);

    #[async_trait]
    impl CommandRunner for Recorded {
        async fn run(&self, _ctx: &ToolContext<'_>, request: ExecRequest) -> ToolOutput {
            let text = format!("ran {}", request.command);
            self.0.lock().unwrap().push(request);
            ToolOutput::new("Ran", text)
        }
        async fn output(&self, id: &str) -> ToolOutput {
            ToolOutput::new("Output", format!("output of {id}"))
        }
        async fn stop(&self, id: &str) -> ToolOutput {
            ToolOutput::new("Stopped", format!("stopped {id}"))
        }
    }

    async fn call(
        runner: Option<&Recorded>,
        tool: &dyn AgentTool<()>,
        args: serde_json::Value,
    ) -> String {
        let skills = SkillCatalogue::default();
        let ctx = ToolContext {
            commands: runner.map(|runner| runner as &dyn CommandRunner),
            ..ToolContext::new(&skills)
        };
        tool.run(&ctx, args).await.expect_text()
    }

    #[tokio::test]
    async fn exec_checks_the_line_and_bounds_the_timeout() {
        let runner = Recorded::default();
        let exec = Typed(Exec::default());
        let text = call(
            Some(&runner),
            &exec,
            json!({"cmd": " cargo test ", "explanation": "Runs the tests.", "timeout": 9999}),
        )
        .await;
        assert_eq!(text, "ran cargo test");
        assert_eq!(
            runner.0.lock().unwrap()[0],
            ExecRequest {
                command: "cargo test".to_owned(),
                explanation: "Runs the tests.".to_owned(),
                timeout_secs: MAX_EXEC_TIMEOUT_SECS,
                background: false,
                unsandboxed: false,
                network: false,
            }
        );
        let two_lines = call(
            Some(&runner),
            &exec,
            json!({"command": "ls\nrm -rf x", "explanation": "x"}),
        )
        .await;
        assert!(two_lines.contains("one non-empty line"), "{two_lines}");
        let unexplained = call(
            Some(&runner),
            &exec,
            json!({"command": "ls", "explanation": " "}),
        )
        .await;
        assert!(unexplained.contains("give `explanation`"));
        assert_eq!(runner.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn without_a_runner_nothing_runs() {
        let text = call(
            None,
            &Typed(Exec::default()),
            json!({"command": "ls", "explanation": "Lists."}),
        )
        .await;
        assert!(text.contains("not available"));
        let text = call(None, &Typed(ProcessStop), json!({"id": "p1"})).await;
        assert!(text.contains("no processes"));
    }

    #[tokio::test]
    async fn background_processes_are_read_and_stopped_by_id() {
        let runner = Recorded::default();
        assert_eq!(
            call(Some(&runner), &Typed(ProcessOutput), json!({"id": " p1 "})).await,
            "output of p1"
        );
        assert_eq!(
            call(Some(&runner), &Typed(ProcessStop), json!({"id": "p1"})).await,
            "stopped p1"
        );
    }

    #[test]
    fn exec_is_an_execute_tool_whose_subject_is_the_command() {
        let exec: &dyn AgentTool<()> = &Typed(Exec::default());
        assert_eq!(exec.class(), ToolClass::Execute);
        assert!(!exec.asks_person());
        assert_eq!(
            exec.subjects(&json!({"command": " git status ", "explanation": "x"})),
            ["git status"]
        );
    }

    #[tokio::test]
    async fn limits_replace_the_defaults() {
        let runner = Recorded::default();
        let exec = Typed(Exec::new(
            ExecLimits::new()
                .with_timeouts(5, 30)
                .with_max_command_chars(10),
        ));
        let ran = call(
            Some(&runner),
            &exec,
            json!({"command": "ls", "explanation": "Lists.", "timeout": 999}),
        )
        .await;
        assert_eq!(ran, "ran ls");
        assert_eq!(runner.0.lock().unwrap()[0].timeout_secs, 30);
        let long = call(
            Some(&runner),
            &exec,
            json!({"command": "echo 12345678901", "explanation": "Too long."}),
        )
        .await;
        assert!(long.contains("at most 10 characters"), "{long}");
        assert_eq!(runner.0.lock().unwrap().len(), 1);
    }
}
