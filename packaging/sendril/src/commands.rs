//! Running commands for `exec`: one shell line in the workspace, with a timeout and bounded
//! output, or a background process the model reads and stops later.
//!
//! **There is no operating-system sandbox here.** A command runs with the person's own rights, in
//! the workspace as its working folder; what stands between the model and the machine is the
//! permission policy, the person's answer and the harness's command classifier, which refuses the
//! plainly dangerous lines under `--auto-approve`.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use sendril_agent::command_effects::CommandSite;
use sendril_agent::text::newest_bytes;
use sendril_agent::{
    CallOutcome, CommandRunner, ExecRequest, ToolContext, ToolOutput, redact_secrets,
};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::{Child, Command};

use crate::approval::{Approver, danger_text};
use crate::workspace::Workspace;

/// Most bytes of output of one stream the model sees: the end of it.
const MAX_OUTPUT_BYTES: usize = 32 * 1024;
/// Most bytes a background process keeps unread.
const MAX_BACKGROUND_BYTES: usize = 256 * 1024;
/// How long a background process gets to print something before `exec` answers.
const BACKGROUND_SETTLE: Duration = Duration::from_millis(400);

/// A process the model started in the background.
struct Background {
    child: Child,
    output: Arc<Mutex<Vec<u8>>>,
    read: usize,
}

/// `exec` on the local machine.
pub struct LocalCommands {
    workspace: Workspace,
    approver: Arc<dyn Approver>,
    site: CommandSite,
    processes: tokio::sync::Mutex<HashMap<String, Background>>,
    started: AtomicUsize,
}

impl LocalCommands {
    /// A runner in `workspace`; `approver` is consulted only to know whether a person is there
    /// to allow a dangerous line.
    pub fn new(workspace: Workspace, approver: Arc<dyn Approver>, site: CommandSite) -> Self {
        Self {
            workspace,
            approver,
            site,
            processes: tokio::sync::Mutex::new(HashMap::new()),
            started: AtomicUsize::new(0),
        }
    }

    fn shell(&self, line: &str) -> Command {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("cmd");
            command.arg("/C").arg(line);
            command
        } else {
            let mut command = Command::new("sh");
            command.arg("-c").arg(line);
            command
        };
        command
            .current_dir(self.workspace.root())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        command
    }
}

/// Reads a stream to its end, keeping its last [`MAX_OUTPUT_BYTES`]; returns the text and whether
/// the start was dropped.
async fn collect(mut stream: impl AsyncRead + Unpin) -> (String, bool) {
    let mut kept: Vec<u8> = Vec::new();
    let mut dropped = false;
    let mut chunk = [0u8; 8192];
    while let Ok(read) = stream.read(&mut chunk).await {
        if read == 0 {
            break;
        }
        kept.extend_from_slice(&chunk[..read]);
        if kept.len() > MAX_OUTPUT_BYTES * 2 {
            kept.drain(..kept.len() - MAX_OUTPUT_BYTES);
            dropped = true;
        }
    }
    let text = String::from_utf8_lossy(&kept).into_owned();
    if text.len() > MAX_OUTPUT_BYTES {
        return (newest_bytes(&text, MAX_OUTPUT_BYTES).to_owned(), true);
    }
    (text, dropped)
}

/// A stream as the model reads it.
fn section(name: &str, text: &str, dropped: bool) -> String {
    let text = redact_secrets(text.trim_end());
    if text.is_empty() {
        return format!("--- {name}: (empty) ---");
    }
    let note = if dropped {
        " (the start is not shown)"
    } else {
        ""
    };
    format!("--- {name}{note} ---\n{text}")
}

/// Keeps what a background process prints, up to a bound.
fn keep_output(output: &Arc<Mutex<Vec<u8>>>, bytes: &[u8]) {
    let mut kept = output.lock().unwrap_or_else(PoisonError::into_inner);
    kept.extend_from_slice(bytes);
    if kept.len() > MAX_BACKGROUND_BYTES {
        let excess = kept.len() - MAX_BACKGROUND_BYTES;
        kept.drain(..excess);
    }
}

fn pump(mut stream: impl AsyncRead + Unpin + Send + 'static, output: Arc<Mutex<Vec<u8>>>) {
    tokio::spawn(async move {
        let mut chunk = [0u8; 4096];
        while let Ok(read) = stream.read(&mut chunk).await {
            if read == 0 {
                break;
            }
            keep_output(&output, &chunk[..read]);
        }
    });
}

#[async_trait]
impl CommandRunner for LocalCommands {
    async fn run(&self, _ctx: &ToolContext<'_>, request: ExecRequest) -> ToolOutput {
        let step = format!("Ran {}", request.command);
        // The policy may have allowed the line unasked (`--auto-approve`): the plainly dangerous
        // ones still need a person.
        if self.approver.automatic()
            && let Some(danger) = danger_text(&request.command, &self.site)
        {
            return ToolOutput::error_of(
                CallOutcome::Denied,
                format!("Not run: {}", request.command),
                format!(
                    "this command was not run: {danger}, and a run without a person to ask may \
                     not do that. Do not try again."
                ),
            );
        }
        let mut child = match self.shell(&request.command).spawn() {
            Ok(child) => child,
            Err(error) => {
                return ToolOutput::error(step, format!("the command could not start: {error}"));
            }
        };
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return ToolOutput::error(step, "the command's output could not be read.");
        };
        if request.background {
            return self
                .keep_in_background(step, request, child, stdout, stderr)
                .await;
        }
        let (out, err) = (tokio::spawn(collect(stdout)), tokio::spawn(collect(stderr)));
        let limit = Duration::from_secs(u64::from(request.timeout_secs));
        let status = tokio::time::timeout(limit, child.wait()).await;
        let timed_out = status.is_err();
        if timed_out {
            let _ = child.kill().await;
        }
        let (out, err) = (out.await.unwrap_or_default(), err.await.unwrap_or_default());
        let header = match status {
            Err(_) => format!("Timed out after {} s and was killed.", request.timeout_secs),
            Ok(Ok(status)) => match status.code() {
                Some(0) => "Exit status 0.".to_owned(),
                Some(code) => format!("Exit status {code}."),
                None => "Ended by a signal.".to_owned(),
            },
            Ok(Err(error)) => format!("Could not wait for the command: {error}."),
        };
        let text = format!(
            "{header}\n{}\n{}",
            section("stdout", &out.0, out.1),
            section("stderr", &err.0, err.1)
        );
        let output = ToolOutput::new(step, text);
        if timed_out || !header.starts_with("Exit status 0") {
            output.with_kind(CallOutcome::Failed)
        } else {
            output
        }
    }

    async fn output(&self, id: &str) -> ToolOutput {
        let mut processes = self.processes.lock().await;
        let Some(process) = processes.get_mut(id) else {
            return ToolOutput::error("Process output", format!("there is no process {id}."));
        };
        let running = matches!(process.child.try_wait(), Ok(None));
        let text = {
            let kept = process
                .output
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let new = kept.get(process.read..).unwrap_or_default();
            let text = String::from_utf8_lossy(new).into_owned();
            process.read = kept.len();
            text
        };
        let state = if running {
            "still running"
        } else {
            "has ended"
        };
        ToolOutput::new(
            format!("Read the output of {id}"),
            format!("Process {id} {state}.\n{}", section("output", &text, false)),
        )
    }

    async fn stop(&self, id: &str) -> ToolOutput {
        let mut processes = self.processes.lock().await;
        match processes.remove(id) {
            Some(mut process) => {
                let _ = process.child.kill().await;
                ToolOutput::new(format!("Stopped {id}"), format!("Stopped process {id}."))
            }
            None => ToolOutput::error("Stop process", format!("there is no process {id}.")),
        }
    }
}

impl LocalCommands {
    /// Registers a started process and answers with its id and what it printed first.
    async fn keep_in_background(
        &self,
        step: String,
        request: ExecRequest,
        child: Child,
        stdout: impl AsyncRead + Unpin + Send + 'static,
        stderr: impl AsyncRead + Unpin + Send + 'static,
    ) -> ToolOutput {
        let output = Arc::new(Mutex::new(Vec::new()));
        pump(stdout, Arc::clone(&output));
        pump(stderr, Arc::clone(&output));
        let id = format!("bg-{}", self.started.fetch_add(1, Ordering::SeqCst) + 1);
        self.processes.lock().await.insert(
            id.clone(),
            Background {
                child,
                output,
                read: 0,
            },
        );
        tokio::time::sleep(BACKGROUND_SETTLE).await;
        let first = self.output(&id).await;
        ToolOutput::new(
            step,
            format!(
                "Started {} in the background as {id}. Read it with process_output, stop it \
                 with process_stop.\n{}",
                request.command, first.text
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use sendril_agent::SkillCatalogue;

    use super::*;
    use crate::approval::{AutoApprove, Decline};

    fn runner(approver: Arc<dyn Approver>) -> (tempfile::TempDir, LocalCommands) {
        let folder = tempfile::tempdir().expect("tempdir");
        let workspace = Workspace::open(folder.path()).expect("workspace");
        let site = CommandSite {
            cwd: Some(workspace.root().to_string_lossy().into_owned()),
            home: None,
        };
        (folder, LocalCommands::new(workspace, approver, site))
    }

    fn request(command: &str) -> ExecRequest {
        ExecRequest {
            command: command.to_owned(),
            explanation: "test".to_owned(),
            timeout_secs: 30,
            background: false,
            unsandboxed: false,
            network: false,
        }
    }

    async fn run(runner: &LocalCommands, request: ExecRequest) -> ToolOutput {
        let skills = SkillCatalogue::default();
        runner.run(&ToolContext::new(&skills), request).await
    }

    #[tokio::test]
    async fn a_command_runs_in_the_workspace_and_its_output_comes_back() {
        let (folder, runner) = runner(Arc::new(Decline));
        std::fs::write(folder.path().join("marker.txt"), "x").expect("file");
        let listing = if cfg!(windows) { "dir /b" } else { "ls" };
        let output = run(&runner, request(listing)).await;
        assert!(output.text.starts_with("Exit status 0."), "{}", output.text);
        assert!(output.text.contains("marker.txt"), "{}", output.text);
    }

    #[tokio::test]
    async fn a_failing_command_reports_its_status_and_stderr() {
        let (_folder, runner) = runner(Arc::new(Decline));
        let output = run(&runner, request("echo oops 1>&2 && exit 3")).await;
        assert!(output.text.starts_with("Exit status 3."), "{}", output.text);
        assert!(output.text.contains("oops"), "{}", output.text);
        assert_eq!(output.kind, CallOutcome::Failed);
    }

    #[tokio::test]
    async fn secrets_in_the_output_are_redacted() {
        let (_folder, runner) = runner(Arc::new(Decline));
        let output = run(
            &runner,
            request("echo Authorization: Bearer sk-abcdefghijklmnopqrstuvwxyz123456"),
        )
        .await;
        assert!(
            !output.text.contains("abcdefghijklmnopqrstuvwxyz"),
            "{}",
            output.text
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_slow_command_is_killed_at_the_timeout() {
        let (_folder, runner) = runner(Arc::new(Decline));
        let mut slow = request("sleep 20");
        slow.timeout_secs = 1;
        let started = std::time::Instant::now();
        let output = run(&runner, slow).await;
        assert!(
            output.text.starts_with("Timed out after 1 s"),
            "{}",
            output.text
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn long_output_keeps_its_end() {
        let (_folder, runner) = runner(Arc::new(Decline));
        let output = run(
            &runner,
            request("head -c 200000 /dev/zero | tr '\\0' x; echo; echo THE-END"),
        )
        .await;
        assert!(output.text.contains("THE-END"));
        assert!(output.text.contains("the start is not shown"));
        assert!(output.text.len() < MAX_OUTPUT_BYTES * 2);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_dangerous_line_is_not_run_without_a_person() {
        let (folder, runner) = runner(Arc::new(AutoApprove));
        std::fs::write(folder.path().join("keep.txt"), "x").expect("file");
        let output = run(&runner, request("sudo touch dangerous.txt")).await;
        assert_eq!(output.kind, CallOutcome::Denied, "{}", output.text);
        assert!(!folder.path().join("dangerous.txt").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_background_process_is_read_and_stopped() {
        let (_folder, runner) = runner(Arc::new(Decline));
        let mut started = request("echo started; sleep 30");
        started.background = true;
        let output = run(&runner, started).await;
        assert!(output.text.contains("bg-1"), "{}", output.text);
        assert!(output.text.contains("started"), "{}", output.text);
        assert!(runner.output("bg-1").await.text.contains("still running"));
        assert!(runner.stop("bg-1").await.text.contains("Stopped"));
        assert!(runner.output("bg-1").await.text.starts_with("Error: "));
    }
}
