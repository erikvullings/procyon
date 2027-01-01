//! Commands the assistant runs itself (task 0392): one command line in the local working folder,
//! with a time limit, an output cap, cancellation and the exit code in the result; or a background
//! process the model reads and stops later.
//!
//! Where the system has one, a command runs in an operating-system sandbox (task 0476): it writes
//! only in the working folder and the temp folder, cannot read credential folders and has no
//! network unless the call asks. Without a sandbox it runs as the person, with their rights. What
//! keeps it in check besides is the permission policy (task 0391), decided before every call (under
//! the default mode every command is shown to the person first), and the opt-in setting that
//! offers the tools at all. Commands run only in local folders; a folder on another machine is refused,
//! with `run_command` (which suggests the line for the person's own terminal) as the way there.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use sendril_agent::command_effects::{CommandSite, harmless_in_sandbox};
use sendril_agent::{
    CommandRunner, ExecRequest, FinishedProcess, SandboxProfile, ToolContext, ToolOutput,
};
use tokio_util::sync::CancellationToken;

/// Output kept from the start of what a command printed, in bytes.
const HEAD_BYTES: usize = 8 * 1024;
/// Output kept from the end of what a command printed, in bytes.
const TAIL_BYTES: usize = 24 * 1024;
/// Background processes one conversation or terminal session may keep.
const MAX_BACKGROUND_PER_OWNER: usize = 4;
/// Background processes all conversations together may keep.
const MAX_BACKGROUND: usize = 16;
/// How long a background process may run before it is stopped.
const MAX_BACKGROUND_LIFETIME: Duration = Duration::from_secs(60 * 60);
/// How long `exec` waits for a background process's first output.
const BACKGROUND_FIRST_OUTPUT: Duration = Duration::from_secs(2);
/// How often a running command is checked.
const POLL: Duration = Duration::from_millis(25);
/// How long the output readers get after the process ended (a child it left may hold the pipes).
const READER_GRACE: Duration = Duration::from_millis(500);

/// What a process printed (standard output and error together) and has not been read yet: the
/// first [`HEAD_BYTES`] and last [`TAIL_BYTES`], with what lies between counted.
#[derive(Default)]
struct Captured {
    unread: Vec<u8>,
    dropped: u64,
    /// Output streams still open.
    open: u8,
}

impl Captured {
    fn push(&mut self, bytes: &[u8]) {
        self.unread.extend_from_slice(bytes);
        let excess = self.unread.len().saturating_sub(HEAD_BYTES + TAIL_BYTES);
        if excess > 0 {
            self.unread.drain(HEAD_BYTES..HEAD_BYTES + excess);
            self.dropped += excess as u64;
        }
    }

    /// The unread output as text, emptied.
    fn take(&mut self) -> String {
        let bytes = std::mem::take(&mut self.unread);
        let dropped = std::mem::take(&mut self.dropped);
        if dropped == 0 {
            return String::from_utf8_lossy(&bytes).into_owned();
        }
        let split = HEAD_BYTES.min(bytes.len());
        format!(
            "{}\n[… {dropped} bytes left out …]\n{}",
            String::from_utf8_lossy(&bytes[..split]),
            String::from_utf8_lossy(&bytes[split..])
        )
    }
}

type SharedOutput = Arc<Mutex<Captured>>;

fn lock(output: &SharedOutput) -> MutexGuard<'_, Captured> {
    output
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Copies `stream` into `output` until it closes.
fn read_into(mut stream: impl Read + Send + 'static, output: SharedOutput) {
    lock(&output).open += 1;
    std::thread::spawn(move || {
        let mut buffer = [0u8; 4096];
        while let Ok(read) = stream.read(&mut buffer) {
            if read == 0 {
                break;
            }
            lock(&output).push(&buffer[..read]);
        }
        lock(&output).open -= 1;
    });
}

/// The profile commands in `root` run under on this computer, or `None` when there is no sandbox
/// or the person turned it off with `PROCYON_COMMAND_SANDBOX=off` (for a system where it gets in
/// the way; there is no setting for it yet).
pub(super) fn default_sandbox_profile(root: &Path) -> Option<SandboxProfile> {
    if std::env::var("PROCYON_COMMAND_SANDBOX").is_ok_and(|value| value.eq_ignore_ascii_case("off"))
        || !sendril_agent::os_sandbox::mechanism().is_available()
    {
        return None;
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    Some(SandboxProfile::for_workspace(
        root,
        &std::env::temp_dir(),
        home.as_deref().map(Path::new),
    ))
}

/// A started command: the process and what it prints.
/// The model reads what a command prints, so it must not inherit this process's secrets.
fn forget_secrets(command: &mut Command) {
    for variable in fm_credentials::SECRET_ENVIRONMENT_VARIABLES {
        command.env_remove(variable);
    }
}

struct Running {
    child: Child,
    output: SharedOutput,
}

impl Running {
    fn start(
        root: &Path,
        command_line: &str,
        sandbox: Option<&SandboxProfile>,
    ) -> std::io::Result<Self> {
        let mut command = shell_command(command_line);
        if let Some(profile) = sandbox {
            command = sendril_agent::os_sandbox::wrap(
                profile,
                &command,
                sendril_agent::os_sandbox::mechanism(),
            )
            .map_err(std::io::Error::other)?;
        }
        command
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Nothing may wait for a person at a prompt or a pager.
            .env("CI", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env("PAGER", "cat")
            .env("GIT_PAGER", "cat")
            .env("NO_COLOR", "1")
            .env("TERM", "dumb");
        forget_secrets(&mut command);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Its own process group, so stopping it stops what it started too.
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: no console flashes up.
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn()?;
        let output = SharedOutput::default();
        if let Some(stdout) = child.stdout.take() {
            read_into(stdout, Arc::clone(&output));
        }
        if let Some(stderr) = child.stderr.take() {
            read_into(stderr, Arc::clone(&output));
        }
        Ok(Self { child, output })
    }

    /// The exit status once the process ended.
    fn finished(&mut self) -> Option<std::process::ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// Stops the process and everything it started.
    fn kill(&mut self) {
        sendril_agent::kill_process_tree(self.child.id());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Waits a little for the output readers after the process ended.
    async fn drain(&self) {
        let until = Instant::now() + READER_GRACE;
        while lock(&self.output).open > 0 && Instant::now() < until {
            tokio::time::sleep(POLL).await;
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.finished().is_none() {
            self.kill();
        }
    }
}

#[cfg(unix)]
fn shell_command(command_line: &str) -> Command {
    // A login shell, so the person's PATH holds even when the app was started from the desktop.
    let shell = std::env::var_os("SHELL")
        .filter(|shell| Path::new(shell).is_absolute())
        .unwrap_or_else(|| "/bin/sh".into());
    let mut command = Command::new(shell);
    command.arg("-lc").arg(command_line);
    command
}

#[cfg(windows)]
fn shell_command(command_line: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("cmd");
    command
        .arg("/D")
        .arg("/S")
        .arg("/C")
        .raw_arg(format!("\"{command_line}\""));
    command
}

fn describe_status(status: std::process::ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("Exit code {code}."),
        None => "Ended by a signal.".to_owned(),
    }
}

fn describe_output(output: &str) -> String {
    if output.trim().is_empty() {
        "No output.".to_owned()
    } else {
        format!("Output:\n{output}")
    }
}

/// What the model reads about an ended command.
fn ended(status: std::process::ExitStatus, output: String) -> String {
    with_output(describe_status(status), output)
}

fn with_output(status: String, output: String) -> String {
    format!("{status} {}", describe_output(&output))
}

/// One background process.
struct Background {
    owner: String,
    command: String,
    started: Instant,
    running: Running,
}

/// The ends of an owner's processes, which are out of the table by then.
#[derive(Default)]
struct Reports {
    /// Told in the turn that runs: given back when that turn is not kept.
    told: Vec<FinishedProcess>,
    /// To be told again.
    waiting: Vec<FinishedProcess>,
}

/// The background processes of every conversation, stopped when the app ends.
#[derive(Default)]
pub(crate) struct ProcessTable {
    processes: Mutex<HashMap<String, Background>>,
    reports: Mutex<HashMap<String, Reports>>,
    next: AtomicU64,
}

impl ProcessTable {
    fn processes(&self) -> MutexGuard<'_, HashMap<String, Background>> {
        let mut processes = self
            .processes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        processes.retain(|_, process| process.started.elapsed() < MAX_BACKGROUND_LIFETIME);
        processes
    }

    /// Stops every background process `owner` started.
    pub(crate) fn stop_owner(&self, owner: &str) {
        self.processes().retain(|_, process| process.owner != owner);
        self.reports().remove(owner);
    }

    fn reports(&self) -> MutexGuard<'_, HashMap<String, Reports>> {
        self.reports
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A turn of `owner` starts: what the one before was told stays told.
    pub(crate) fn begin_turn(&self, owner: &str) {
        if let Some(reports) = self.reports().get_mut(owner) {
            reports.told.clear();
        }
    }

    /// The running turn of `owner` is thrown away with what it was told (a failed or stopped
    /// reply): its next turn is told again.
    pub(crate) fn forget_turn(&self, owner: &str) {
        if let Some(reports) = self.reports().get_mut(owner) {
            let told = std::mem::take(&mut reports.told);
            reports.waiting.extend(told);
        }
    }
}

/// The [`CommandRunner`] of one turn: the folder commands run in, and whose processes these are.
pub(crate) struct ProcessRunner<'a> {
    table: &'a ProcessTable,
    owner: &'a str,
    /// `None` for a folder on another machine.
    root: Option<PathBuf>,
    cancellation: CancellationToken,
    /// Whether the person stopped the turn, for hosts that track it outside the token.
    stopped: Option<Stopped<'a>>,
    /// What commands may touch; `None` runs them as the person (task 0476).
    sandbox: Option<SandboxProfile>,
}

/// A host's own check whether the person stopped the turn.
pub(crate) type Stopped<'a> = Arc<dyn Fn() -> bool + Send + Sync + 'a>;

impl<'a> ProcessRunner<'a> {
    pub(crate) fn new(
        table: &'a ProcessTable,
        owner: &'a str,
        root: Option<PathBuf>,
        cancellation: CancellationToken,
        stopped: Option<Stopped<'a>>,
    ) -> Self {
        Self {
            table,
            owner,
            root,
            cancellation,
            stopped,
            sandbox: None,
        }
    }

    /// Runs commands under `profile`, unless a call asks to run without it.
    pub(crate) fn sandboxed(mut self, profile: Option<SandboxProfile>) -> Self {
        self.sandbox = profile;
        self
    }

    /// The profile `request` runs under, or `None` to run as the person.
    fn profile_for(&self, request: &ExecRequest) -> Option<SandboxProfile> {
        if request.unsandboxed {
            return None;
        }
        self.sandbox.clone().map(|mut profile| {
            profile.network |= request.network;
            profile
        })
    }

    fn is_stopped(&self) -> bool {
        self.cancellation.is_cancelled() || self.stopped.as_ref().is_some_and(|stopped| stopped())
    }

    async fn foreground(&self, root: &Path, request: &ExecRequest) -> ToolOutput {
        let step = format!("Ran {}", request.command);
        let profile = self.profile_for(request);
        let mut running = match Running::start(root, &request.command, profile.as_ref()) {
            Ok(running) => running,
            Err(error) => {
                return ToolOutput::error(&step, format!("the command did not start: {error}."));
            }
        };
        let deadline = Instant::now() + Duration::from_secs(u64::from(request.timeout_secs));
        loop {
            if let Some(status) = running.finished() {
                running.drain().await;
                let output = lock(&running.output).take();
                let step = if status.success() {
                    step
                } else {
                    format!("{step} (failed)")
                };
                let hint = if profile.is_some() && !status.success() {
                    sendril_agent::os_sandbox::refusal_hint(&output)
                } else {
                    ""
                };
                return ToolOutput::new(step, format!("{}{hint}", ended(status, output)));
            }
            let stopped = if self.is_stopped() {
                Some("Stopped: the person stopped the turn.".to_owned())
            } else if Instant::now() >= deadline {
                Some(format!(
                    "Stopped after {} seconds without finishing. Use a longer timeout_seconds, or \
                     background for something that keeps running.",
                    request.timeout_secs
                ))
            } else {
                None
            };
            if let Some(stopped) = stopped {
                running.kill();
                running.drain().await;
                let output = lock(&running.output).take();
                return ToolOutput::new(format!("{step} (stopped)"), with_output(stopped, output));
            }
            tokio::time::sleep(POLL).await;
        }
    }

    async fn background(&self, root: &Path, request: &ExecRequest) -> ToolOutput {
        let step = format!("Started {}", request.command);
        {
            let processes = self.table.processes();
            let mine = processes
                .values()
                .filter(|process| process.owner == self.owner)
                .count();
            if mine >= MAX_BACKGROUND_PER_OWNER || processes.len() >= MAX_BACKGROUND {
                return ToolOutput::error(
                    &step,
                    "too many background processes run; stop one with process_stop first.",
                );
            }
        }
        let profile = self.profile_for(request);
        let mut running = match Running::start(root, &request.command, profile.as_ref()) {
            Ok(running) => running,
            Err(error) => {
                return ToolOutput::error(&step, format!("the command did not start: {error}."));
            }
        };
        let until = Instant::now() + BACKGROUND_FIRST_OUTPUT;
        while Instant::now() < until && running.finished().is_none() {
            tokio::time::sleep(POLL).await;
        }
        if let Some(status) = running.finished() {
            running.drain().await;
            let output = lock(&running.output).take();
            return ToolOutput::new(
                format!("Ran {}", request.command),
                format!("It already ended. {}", ended(status, output)),
            );
        }
        let output = lock(&running.output).take();
        let id = format!("p{}", self.table.next.fetch_add(1, Ordering::Relaxed) + 1);
        self.table.processes().insert(
            id.clone(),
            Background {
                owner: self.owner.to_owned(),
                command: request.command.clone(),
                started: Instant::now(),
                running,
            },
        );
        ToolOutput::new(
            step,
            with_output(
                format!(
                    "Running in the background as {id}; read it with process_output and stop it \
                     with process_stop. You are told when it ends."
                ),
                output,
            ),
        )
    }
}

#[async_trait]
impl CommandRunner for ProcessRunner<'_> {
    async fn run(&self, _ctx: &ToolContext<'_>, request: ExecRequest) -> ToolOutput {
        let Some(root) = self.root.as_deref() else {
            return ToolOutput::error(
                "Run command",
                "commands run only in folders on this computer; this one is on another machine. \
                 Use run_command to suggest the line for the person's terminal instead.",
            );
        };
        if request.background {
            self.background(root, &request).await
        } else {
            self.foreground(root, &request).await
        }
    }

    fn runs_in_sandbox(&self) -> bool {
        self.sandbox.is_some()
    }

    fn runs_harmless_in_sandbox(&self, command: &str) -> bool {
        let (Some(root), Some(_)) = (self.root.as_deref(), &self.sandbox) else {
            return false;
        };
        let site = CommandSite {
            cwd: Some(root.to_string_lossy().into_owned()),
            ..CommandSite::default()
        };
        harmless_in_sandbox(command, &site)
    }

    async fn output(&self, id: &str) -> ToolOutput {
        let mut processes = self.table.processes();
        let Some(process) = processes
            .get_mut(id)
            .filter(|process| process.owner == self.owner)
        else {
            return ToolOutput::error("Process output", format!("there is no process {id}."));
        };
        let step = format!("Read {}", process.command);
        match process.running.finished() {
            Some(status) => {
                let output = lock(&process.running.output).take();
                processes.remove(id);
                ToolOutput::new(step, format!("It ended. {}", ended(status, output)))
            }
            None => {
                let output = lock(&process.running.output).take();
                ToolOutput::new(step, with_output("Still running.".to_owned(), output))
            }
        }
    }

    async fn finished(&self) -> Vec<FinishedProcess> {
        // Taken out of the table, as `output` does once it has told of an end.
        let mut ended: Vec<(String, std::process::ExitStatus, Background)> = {
            let mut processes = self.table.processes();
            let over: Vec<(String, std::process::ExitStatus)> = processes
                .iter_mut()
                .filter(|(_, process)| process.owner == self.owner)
                .filter_map(|(id, process)| Some((id.clone(), process.running.finished()?)))
                .collect();
            over.into_iter()
                .filter_map(|(id, status)| {
                    let process = processes.remove(&id)?;
                    Some((id, status, process))
                })
                .collect()
        };
        ended.sort_by_key(|(_, _, process)| process.started);
        let mut finished = self
            .table
            .reports()
            .get_mut(self.owner)
            .map(|reports| std::mem::take(&mut reports.waiting))
            .unwrap_or_default();
        for (id, status, process) in ended {
            process.running.drain().await;
            let output = lock(&process.running.output).take();
            finished.push(FinishedProcess {
                id,
                command: process.command,
                status: describe_status(status),
                output: describe_output(&output),
            });
        }
        if !finished.is_empty() {
            self.table
                .reports()
                .entry(self.owner.to_owned())
                .or_default()
                .told
                .extend(finished.iter().cloned());
        }
        finished
    }

    async fn stop(&self, id: &str) -> ToolOutput {
        let found = {
            let mut processes = self.table.processes();
            let mine = processes
                .get(id)
                .is_some_and(|process| process.owner == self.owner);
            mine.then(|| processes.remove(id)).flatten()
        };
        let Some(mut process) = found else {
            return ToolOutput::error("Stop process", format!("there is no process {id}."));
        };
        let step = format!("Stopped {}", process.command);
        process.running.kill();
        let output = lock(&process.running.output).take();
        ToolOutput::new(step, with_output(format!("Stopped {id}."), output))
    }
}

#[cfg(test)]
mod tests;
