//! Running commands for `exec`: one shell line in the workspace, with a timeout and bounded
//! output, or a background process the model reads and stops later.
//!
//! A command runs in the operating-system sandbox of [`sendril_agent::os_sandbox`] (Seatbelt on
//! macOS, bubblewrap on Linux): it writes only in the workspace and the temp folder, cannot read
//! credential folders and has no network. A call may ask for the network or to leave the sandbox;
//! the person is asked, and under `--auto-approve` such a call is refused. Without a sandbox (the
//! person gave `--unsandboxed`) a command runs with the person's own rights; what stands between
//! the model and the machine is then the permission policy, the person's answer and the harness's
//! command classifier, which refuses the plainly dangerous lines under `--auto-approve`.

use std::collections::HashMap;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use sendril_agent::command_effects::CommandSite;
use sendril_agent::kill_process_tree;
use sendril_agent::os_sandbox::{self, Mechanism};
use sendril_agent::paths::is_secret_name;
use sendril_agent::text::newest_bytes;
use sendril_agent::{
    CallOutcome, CommandRunner, ExecRequest, FinishedProcess, Permission, PermissionRule,
    SandboxProfile, ToolContext, ToolOutput, redact_secrets,
};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::{Child, Command};
use tokio::task::JoinHandle;

use crate::approval::{Approver, Question, Reach, command_question, danger_text};
use crate::workspace::Workspace;

/// Most folders above the workspace looked into for secret files.
const MAX_FOLDERS_ABOVE: usize = 8;
/// Shorter than this, a value is too common a text to take out of output.
const MIN_KEY_BYTES: usize = 8;
/// Most bytes of output of one stream the model sees: the end of it.
const MAX_OUTPUT_BYTES: usize = 32 * 1024;
/// Most bytes a background process keeps unread.
const MAX_BACKGROUND_BYTES: usize = 256 * 1024;
/// How long a background process gets to print something before `exec` answers.
const BACKGROUND_SETTLE: Duration = Duration::from_millis(400);
/// How long the rest of its output gets to arrive once a background process has ended: something
/// it left behind may hold the pipes.
const PIPE_GRACE: Duration = Duration::from_millis(500);

/// The same for a command that is waited for, whose output is not read again later.
const OUTPUT_GRACE: Duration = Duration::from_secs(2);

/// What a background process printed and the model has not read: the end of it, up to
/// [`MAX_BACKGROUND_BYTES`].
#[derive(Default)]
struct Unread {
    bytes: Vec<u8>,
    dropped: bool,
}

impl Unread {
    fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
        let excess = self.bytes.len().saturating_sub(MAX_BACKGROUND_BYTES);
        if excess > 0 {
            self.bytes.drain(..excess);
            self.dropped = true;
        }
    }

    /// The text and whether its start was dropped; nothing is left.
    fn take(&mut self) -> (String, bool) {
        let Self { bytes, dropped } = std::mem::take(self);
        (String::from_utf8_lossy(&bytes).into_owned(), dropped)
    }
}

/// A process the model started in the background.
struct Background {
    /// Ends the process and what it started when the run is over.
    _tree: Tree,
    command: String,
    /// Its place in the order they were started.
    number: usize,
    child: Child,
    output: Arc<Mutex<Unread>>,
    /// The readers of its output that have not been seen to finish.
    pumps: Vec<JoinHandle<()>>,
    /// The model knows that it ended.
    told: bool,
}

impl Background {
    /// How the process ended, its last output in; `None` while it runs.
    async fn ended(&mut self) -> Option<String> {
        let status = match self.child.try_wait() {
            Ok(None) => return None,
            Ok(Some(status)) => describe_status(status),
            Err(error) => format!("Could not read how it ended: {error}."),
        };
        // Output that comes later still is there for `process_output`.
        drained(&mut self.pumps, PIPE_GRACE).await;
        Some(status)
    }

    fn unread(&self) -> (String, bool) {
        self.output
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
}

/// An exit status as the model reads it.
fn describe_status(status: ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("Exit status {code}."),
        None => "Ended by a signal.".to_owned(),
    }
}

/// The operating-system sandbox commands run in: the mechanism and what it allows.
#[derive(Debug, Clone)]
pub struct Sandbox {
    mechanism: Mechanism,
    profile: SandboxProfile,
}

impl Sandbox {
    /// A sandbox that writes only in `workspace` and `temp` and hides the credential folders of
    /// `home`, or why this computer has none.
    pub fn for_workspace(
        workspace: &Workspace,
        temp: &Path,
        home: Option<&Path>,
        mechanism: Mechanism,
    ) -> Result<Self, &'static str> {
        if let Mechanism::Unavailable(reason) = mechanism {
            return Err(reason);
        }
        Ok(Self {
            mechanism,
            profile: SandboxProfile::for_workspace(workspace.root(), temp, home),
        })
    }

    /// Also hides the content of secret-named files of the workspace, and the secret files at the
    /// top of the folders above it and of `home`.
    #[must_use]
    pub fn hiding_secrets(mut self, workspace: &Workspace, home: Option<&Path>) -> Self {
        self = self.hiding_secrets_of(workspace.root());
        if let Some(folder) = home {
            self.deny_secrets_in(folder);
        }
        self
    }

    /// Also hides the secrets of `root` and of the folders above it, as for a folder whose files
    /// a sub-agent's worktree holds.
    #[must_use]
    pub fn hiding_secrets_of(mut self, root: &Path) -> Self {
        self.profile.secrets_in.push(root.to_path_buf());
        let above = root.ancestors().skip(1).take(MAX_FOLDERS_ABOVE);
        for folder in above {
            self.deny_secrets_in(folder);
        }
        self
    }

    /// Denies the secret files at the top of `folder`.
    fn deny_secrets_in(&mut self, folder: &Path) {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        self.profile.denied.extend(
            entries
                .filter(|entry| {
                    entry.file_name().to_str().is_some_and(is_secret_name)
                        && entry.file_type().is_ok_and(|kind| !kind.is_dir())
                })
                // What a link leads to is as secret as the link.
                .flat_map(|entry| {
                    let path = entry.path();
                    let target = std::fs::canonicalize(&path).ok();
                    std::iter::once(path).chain(target)
                }),
        );
    }

    /// A short description for the person: what the sandbox is and allows.
    pub fn describe(&self) -> String {
        let name = match &self.mechanism {
            Mechanism::Seatbelt => "macOS Seatbelt".to_owned(),
            Mechanism::Bubblewrap(program) => format!("bubblewrap ({})", program.display()),
            Mechanism::AppContainer(_) => "Windows AppContainer".to_owned(),
            _ => "an operating-system sandbox".to_owned(),
        };
        format!(
            "commands run in a sandbox ({name}): they write only in the workspace and the temp \
             folder, cannot read credential folders{} and have no network",
            if self.profile.secrets_in.is_empty()
                || matches!(self.mechanism, Mechanism::AppContainer(_))
            {
                ""
            } else {
                " or secret files such as .env"
            }
        )
    }
}

/// A running command: ends it, and what it started, when dropped before it has finished (a
/// timeout, a stopped run).
struct Tree(Option<u32>);

impl Tree {
    /// The command finished by itself. What it left running would go on unseen, so that ends
    /// too; on Windows there is no telling what it was once the command is gone.
    fn leader_ended(mut self) {
        if cfg!(windows) {
            self.0 = None;
        }
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            kill_process_tree(pid);
        }
    }
}

/// `exec` on the local machine.
pub struct LocalCommands {
    workspace: Workspace,
    approver: Arc<dyn Approver>,
    site: CommandSite,
    sandbox: Option<Sandbox>,
    keeps_secrets: bool,
    withheld: Vec<String>,
    keys: Vec<String>,
    rules: Vec<PermissionRule>,
    processes: tokio::sync::Mutex<HashMap<String, Background>>,
    started: AtomicUsize,
}

impl LocalCommands {
    /// A runner in `workspace`; `approver` is consulted only to know whether a person is there
    /// to allow a dangerous line. Commands run in `sandbox`, or as the person when it is `None`.
    pub fn new(
        workspace: Workspace,
        approver: Arc<dyn Approver>,
        site: CommandSite,
        sandbox: Option<Sandbox>,
    ) -> Self {
        Self {
            workspace,
            approver,
            site,
            sandbox,
            keeps_secrets: false,
            withheld: Vec::new(),
            keys: Vec::new(),
            rules: Vec::new(),
            processes: tokio::sync::Mutex::new(HashMap::new()),
            started: AtomicUsize::new(0),
        }
    }

    /// Keeps secrets from commands: the variables of `api_key_envs` are not passed on, and where
    /// the sandbox cannot hide files, a line that names an existing secret file is refused.
    #[must_use]
    pub fn keeping_secrets(mut self, api_key_envs: impl IntoIterator<Item = String>) -> Self {
        self.keeps_secrets = true;
        self.withheld = api_key_envs.into_iter().collect();
        // A command can still find a key in this process's memory (macOS shows it), so it is
        // also taken out of what commands print.
        self.keys = self
            .withheld
            .iter()
            .filter_map(|name| std::env::var(name).ok())
            .filter(|key| key.len() >= MIN_KEY_BYTES)
            .collect();
        self
    }

    /// Keeps the key files from commands: the sandbox hides them, and the keys they hold are
    /// taken out of what commands print. Call after [`Self::keeping_secrets`].
    #[must_use]
    pub fn hiding_key_files(mut self, files: &[std::path::PathBuf]) -> Self {
        for file in files {
            if let Some(sandbox) = &mut self.sandbox {
                sandbox.profile.denied.push(file.clone());
                // What a link leads to is as secret as the link.
                if let Ok(target) = std::fs::canonicalize(file) {
                    sandbox.profile.denied.push(target);
                }
            }
            if let Ok(text) = std::fs::read_to_string(file) {
                let key = text.trim();
                if key.len() >= MIN_KEY_BYTES {
                    self.keys.push(key.to_owned());
                }
            }
        }
        self
    }

    /// `text` without the API keys.
    fn scrubbed(&self, text: String) -> String {
        self.keys
            .iter()
            .fold(text, |text, key| text.replace(key.as_str(), "[redacted]"))
    }

    /// The permission rules of the run: a line an `allow` rule lets through unasked is still
    /// asked about when it is dangerous or leaves the sandbox.
    #[must_use]
    pub fn with_rules(mut self, rules: Vec<PermissionRule>) -> Self {
        self.rules = rules;
        self
    }

    /// The question a person must still answer for a line that a rule allows.
    fn still_to_ask(&self, request: &ExecRequest) -> Option<Question> {
        let line = std::slice::from_ref(&request.command);
        let covered = |permission| {
            self.rules
                .iter()
                .any(|rule| rule.permission == permission && rule.matches("exec", line))
        };
        // With an `ask` rule the person was asked already.
        if self.approver.automatic() || !covered(Permission::Allow) || covered(Permission::Ask) {
            return None;
        }
        let sandboxed = self.sandbox.is_some();
        let reach = Reach {
            unsandboxed: sandboxed && request.unsandboxed,
            network: sandboxed && request.network,
            background: request.background,
        };
        let danger = danger_text(&request.command, &self.site);
        let question = command_question(&request.command, &request.explanation, reach, danger);
        question.danger.is_some().then_some(question)
    }

    /// The existing secret file `line` names, when nothing else would keep the command from it.
    /// A guard against accidents: a glob or a variable gets past it.
    fn named_secret(&self, line: &str, profile: Option<&SandboxProfile>) -> Option<String> {
        let enforced = profile.is_some()
            && !self
                .sandbox
                .as_ref()
                .is_some_and(|sandbox| matches!(sandbox.mechanism, Mechanism::AppContainer(_)));
        if !self.keeps_secrets || enforced {
            return None;
        }
        line.split(|c: char| c.is_whitespace() || "=<>|;&()\"'`".contains(c))
            .find(|word| {
                let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
                is_secret_name(name) && self.workspace.root().join(word).is_file()
            })
            .map(str::to_owned)
    }

    /// The profile `request` runs under, or `None` to run as the person.
    fn profile_for(&self, request: &ExecRequest) -> Option<SandboxProfile> {
        if request.unsandboxed {
            return None;
        }
        self.sandbox.as_ref().map(|sandbox| {
            let mut profile = sandbox.profile.clone();
            profile.network |= request.network;
            profile
        })
    }

    /// The command that runs `line`, inside `profile` when there is one.
    fn shell(&self, line: &str, profile: Option<&SandboxProfile>) -> Result<Command, String> {
        let sandbox = profile.zip(self.sandbox.as_ref());
        let mut shell = if cfg!(windows) {
            let mut command = std::process::Command::new("cmd");
            // The sandbox's helper takes the line as one argument; cmd itself must get it
            // untouched, since it does not read the quoting `arg` writes.
            match sandbox {
                Some(_) => {
                    command.arg("/C").arg(line);
                }
                None => whole_line(&mut command, line),
            }
            command
        } else {
            let mut command = std::process::Command::new("sh");
            command.arg("-c").arg(line);
            command
        };
        if let Some((profile, sandbox)) = sandbox {
            shell = os_sandbox::wrap(profile, &shell, &sandbox.mechanism).map_err(str::to_owned)?;
        }
        let mut command = Command::from(shell);
        for variable in &self.withheld {
            command.env_remove(variable);
        }
        command
            .current_dir(os_sandbox::plain_path(self.workspace.root()))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        // Its own process group, so stopping it stops what it started too.
        #[cfg(unix)]
        command.process_group(0);
        Ok(command)
    }
}

/// Gives `cmd` the line as typed.
#[cfg(windows)]
fn whole_line(command: &mut std::process::Command, line: &str) {
    use std::os::windows::process::CommandExt as _;
    command.raw_arg(format!("/D /S /C \"{line}\""));
}

#[cfg(not(windows))]
fn whole_line(command: &mut std::process::Command, line: &str) {
    command.arg("/C").arg(line);
}

/// Waits for the readers of a process that ended, as long as `grace`: something it left behind may
/// hold its output open. What they read stays with them.
async fn drained(readers: &mut Vec<JoinHandle<()>>, grace: Duration) {
    let _ = tokio::time::timeout(grace, async {
        while let Some(reader) = readers.last_mut() {
            // A reader that failed has nothing more to give.
            let _ = reader.await;
            readers.pop();
        }
    })
    .await;
}

/// The newest [`MAX_OUTPUT_BYTES`] of what was read, and whether the start was dropped.
fn newest(output: &Mutex<Unread>) -> (String, bool) {
    let (text, dropped) = output.lock().unwrap_or_else(PoisonError::into_inner).take();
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

/// Keeps what a background process prints on `stream`.
fn pump(
    mut stream: impl AsyncRead + Unpin + Send + 'static,
    output: Arc<Mutex<Unread>>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut chunk = [0u8; 4096];
        while let Ok(read) = stream.read(&mut chunk).await {
            if read == 0 {
                break;
            }
            output
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(&chunk[..read]);
        }
    })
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
        // Leaving the sandbox or opening the network is the person's to allow, never an automatic
        // yes.
        if self.approver.automatic()
            && self.sandbox.is_some()
            && (request.unsandboxed || request.network)
        {
            return ToolOutput::error_of(
                CallOutcome::Denied,
                format!("Not run: {}", request.command),
                "this command asked to leave the sandbox or to use the network, and a run \
                 without a person to ask may not allow that. Do not try again; the person can \
                 start the run with --unsandboxed."
                    .to_owned(),
            );
        }
        if let Some(question) = self.still_to_ask(&request)
            && !self.approver.ask(&question).await
        {
            return ToolOutput::error_of(
                CallOutcome::Declined,
                format!("Not run: {}", request.command),
                "the person did not allow this command.".to_owned(),
            );
        }
        let profile = self.profile_for(&request);
        if let Some(file) = self.named_secret(&request.command, profile.as_ref()) {
            return ToolOutput::error_of(
                CallOutcome::Denied,
                format!("Not run: {}", request.command),
                format!(
                    "this command was not run: {file} is a secret file, which commands may not \
                     read or change. Do not try another way; the person can start the run with \
                     --allow-secrets."
                ),
            );
        }
        let spawned = self
            .shell(&request.command, profile.as_ref())
            .and_then(|mut command| command.spawn().map_err(|error| error.to_string()));
        let mut child = match spawned {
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
        let tree = Tree(child.id());
        let (out, err) = (Arc::default(), Arc::default());
        let mut readers = vec![
            pump(stdout, Arc::clone(&out)),
            pump(stderr, Arc::clone(&err)),
        ];
        let limit = Duration::from_secs(u64::from(request.timeout_secs));
        let status = tokio::time::timeout(limit, child.wait()).await;
        let timed_out = status.is_err();
        if timed_out {
            drop(tree);
            let _ = child.kill().await;
        } else {
            tree.leader_ended();
        }
        drained(&mut readers, OUTPUT_GRACE).await;
        for reader in readers {
            reader.abort();
        }
        let (out, err) = (newest(&out), newest(&err));
        let succeeded = matches!(&status, Ok(Ok(status)) if status.success());
        let header = match status {
            Err(_) => format!("Timed out after {} s and was killed.", request.timeout_secs),
            Ok(Ok(status)) => describe_status(status),
            Ok(Err(error)) => format!("Could not wait for the command: {error}."),
        };
        let text = format!(
            "{header}\n{}\n{}",
            section("stdout", &self.scrubbed(out.0), out.1),
            section("stderr", &self.scrubbed(err.0), err.1)
        );
        if !succeeded {
            let hint = if profile.is_some() {
                os_sandbox::refusal_hint(&text)
            } else {
                ""
            };
            ToolOutput::new(step, format!("{text}{hint}")).with_kind(CallOutcome::Failed)
        } else {
            ToolOutput::new(step, text)
        }
    }

    fn runs_in_sandbox(&self) -> bool {
        self.sandbox.is_some()
    }

    async fn output(&self, id: &str) -> ToolOutput {
        let mut processes = self.processes.lock().await;
        let Some(process) = processes.get_mut(id) else {
            return ToolOutput::error("Process output", format!("there is no process {id}."));
        };
        let state = match process.ended().await {
            Some(status) => {
                process.told = true;
                format!("has ended. {status}")
            }
            None => "still running.".to_owned(),
        };
        let (text, dropped) = process.unread();
        ToolOutput::new(
            format!("Read the output of {id}"),
            format!(
                "Process {id} {state}\n{}",
                section("output", &self.scrubbed(text), dropped)
            ),
        )
    }

    async fn finished(&self) -> Vec<FinishedProcess> {
        let mut processes = self.processes.lock().await;
        let mut finished = Vec::new();
        for (id, process) in processes.iter_mut().filter(|(_, process)| !process.told) {
            let Some(status) = process.ended().await else {
                continue;
            };
            process.told = true;
            let (text, dropped) = process.unread();
            let report = FinishedProcess {
                id: id.clone(),
                command: process.command.clone(),
                status,
                output: section("output", &self.scrubbed(text), dropped),
            };
            finished.push((process.number, report));
        }
        finished.sort_by_key(|(number, _)| *number);
        finished.into_iter().map(|(_, report)| report).collect()
    }

    async fn stop(&self, id: &str) -> ToolOutput {
        let mut processes = self.processes.lock().await;
        match processes.remove(id) {
            Some(mut process) => {
                drop(Tree(process.child.id()));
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
        let output = Arc::new(Mutex::new(Unread::default()));
        let pumps = vec![
            pump(stdout, Arc::clone(&output)),
            pump(stderr, Arc::clone(&output)),
        ];
        let number = self.started.fetch_add(1, Ordering::SeqCst) + 1;
        let id = format!("bg-{number}");
        self.processes.lock().await.insert(
            id.clone(),
            Background {
                _tree: Tree(child.id()),
                command: request.command.clone(),
                number,
                child,
                output,
                pumps,
                told: false,
            },
        );
        tokio::time::sleep(BACKGROUND_SETTLE).await;
        let first = self.output(&id).await;
        ToolOutput::new(
            step,
            format!(
                "Started {} in the background as {id}. Read it with process_output, stop it \
                 with process_stop; you are told when it ends.\n{}",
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
        (folder, LocalCommands::new(workspace, approver, site, None))
    }

    /// A sandboxed runner whose home folder is a fake one inside a temp folder, or `None` where
    /// this computer has no sandbox (the test then proves nothing and says so).
    fn sandboxed(approver: Arc<dyn Approver>) -> Option<Sandboxed> {
        let mechanism = os_sandbox::mechanism();
        if !mechanism.is_available() {
            eprintln!("no sandbox on this computer: {mechanism:?}");
            return None;
        }
        let folder = tempfile::tempdir().expect("tempdir");
        let home = Home::new();
        let workspace = Workspace::open(folder.path()).expect("workspace");
        let site = CommandSite {
            cwd: Some(workspace.root().to_string_lossy().into_owned()),
            home: None,
        };
        // The temp folder of the sandbox is another one, so that `outside` really is outside.
        let temp = tempfile::tempdir().expect("temp");
        let outside = tempfile::tempdir().expect("outside");
        let sandbox = Sandbox::for_workspace(
            &workspace,
            temp.path(),
            Some(home.path()),
            mechanism.clone(),
        )
        .expect("a sandbox");
        Some(Sandboxed {
            folder,
            home,
            outside,
            _temp: temp,
            runner: LocalCommands::new(workspace, approver, site, Some(sandbox)),
        })
    }

    /// A sandboxed runner and the folders its test looks at.
    struct Sandboxed {
        folder: tempfile::TempDir,
        home: Home,
        outside: tempfile::TempDir,
        _temp: tempfile::TempDir,
        runner: LocalCommands,
    }

    /// A fake home folder with a `.ssh` folder holding a key.
    struct Home(tempfile::TempDir);

    impl Home {
        fn new() -> Self {
            let home = tempfile::tempdir().expect("home");
            let ssh = home.path().join(".ssh");
            std::fs::create_dir(&ssh).expect(".ssh");
            std::fs::write(ssh.join("id_ed25519"), "PRIVATE-KEY").expect("key");
            Self(home)
        }

        fn path(&self) -> &Path {
            self.0.path()
        }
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

    /// A daemon leaves the process group, so it cannot be ended; it also cannot be waited for.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_daemon_that_holds_the_output_open_does_not_hold_up_the_command() {
        let (_folder, runner) = runner(Arc::new(Decline));
        let daemon = "perl -MPOSIX -e 'POSIX::setsid(); sleep 12'";
        let started = std::time::Instant::now();
        let output = run(&runner, request(&format!("echo up; {daemon} &"))).await;
        assert!(output.text.starts_with("Exit status 0."), "{}", output.text);
        assert!(output.text.contains("up"), "{}", output.text);
        let limited = ExecRequest {
            timeout_secs: 1,
            ..request(&format!("echo on; {daemon} & sleep 12"))
        };
        let output = run(&runner, limited).await;
        assert!(output.text.starts_with("Timed out"), "{}", output.text);
        assert!(output.text.contains("on"), "{}", output.text);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn what_a_finished_command_left_running_ends_too() {
        let (folder, commands) = runner(Arc::new(Decline));
        let line = "(sleep 1; touch late) >/dev/null 2>&1 & echo started";
        let output = run(&commands, request(line)).await;
        assert!(output.text.contains("started"), "{}", output.text);
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert!(!folder.path().join("late").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_slow_command_is_killed_at_the_timeout() {
        let (_folder, runner) = runner(Arc::new(Decline));
        let mut slow = request("sleep 20; true");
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
    async fn what_a_command_leaves_behind_does_not_outlast_the_timeout() {
        let (_folder, runner) = runner(Arc::new(Decline));
        let mut leaves = request("sleep 20 &");
        leaves.timeout_secs = 1;
        let started = std::time::Instant::now();
        run(&runner, leaves).await;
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

    /// Waits until the command under test has made `name`, and a little for its output.
    #[cfg(unix)]
    async fn appears(folder: &tempfile::TempDir, name: &str) {
        let file = folder.path().join(name);
        let made = async {
            while !file.exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), made)
            .await
            .expect("the command makes the file");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    /// Starts `line` in the background and waits until it has ended.
    #[cfg(unix)]
    async fn start_and_see_the_end(
        runner: &LocalCommands,
        folder: &tempfile::TempDir,
        line: &str,
    ) -> ToolOutput {
        let mut starting = request(&format!("sleep 1; {line}; echo > ended"));
        starting.background = true;
        let started = run(runner, starting).await;
        appears(folder, "ended").await;
        started
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_background_process_reports_its_end_once() {
        let (folder, runner) = runner(Arc::new(Decline));
        let mut failing = request("echo begun; sleep 1; echo 2 tests failed; echo > ended; exit 3");
        failing.background = true;
        let started = run(&runner, failing).await;
        assert!(started.text.contains("begun"), "{}", started.text);
        assert!(runner.finished().await.is_empty(), "it still runs");

        appears(&folder, "ended").await;
        let finished = runner.finished().await;
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].id, "bg-1");
        assert_eq!(finished[0].status, "Exit status 3.");
        assert_eq!(finished[0].output, "--- output ---\n2 tests failed");
        assert!(runner.finished().await.is_empty(), "told already");
        let rest = runner.output("bg-1").await.text;
        assert!(rest.contains("has ended. Exit status 3."), "{rest}");
        assert!(!rest.contains("tests failed"), "{rest}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_end_the_model_read_itself_is_not_reported_again() {
        let (folder, runner) = runner(Arc::new(Decline));
        start_and_see_the_end(&runner, &folder, "echo result").await;
        let read = runner.output("bg-1").await.text;
        assert!(
            read.contains("result") && read.contains("has ended"),
            "{read}"
        );
        assert!(runner.finished().await.is_empty());

        // So is one that ended before `exec` answered.
        let mut quick = request("echo quick");
        quick.background = true;
        let started = run(&runner, quick).await;
        assert!(started.text.contains("has ended"), "{}", started.text);
        assert!(runner.finished().await.is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn much_background_output_keeps_its_newest_part_and_says_so() {
        let (folder, runner) = runner(Arc::new(Decline));
        let much = "head -c 300000 /dev/zero | tr '\\0' x; echo; echo FIRST-END";
        start_and_see_the_end(&runner, &folder, &format!("{much}; echo THE-END")).await;
        let finished = runner.finished().await;
        assert!(finished[0].output.ends_with("FIRST-END\nTHE-END"));
        assert!(finished[0].output.contains("the start is not shown"));
        assert!(finished[0].output.len() <= MAX_BACKGROUND_BYTES + 100);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn output_after_the_bound_was_reached_is_still_read() {
        let (folder, runner) = runner(Arc::new(Decline));
        let mut noisy = request(
            "head -c 300000 /dev/zero | tr '\\0' x; echo > full; \
             while [ ! -e go ]; do sleep 0.05; done; echo LATER; echo > later; sleep 30",
        );
        noisy.background = true;
        run(&runner, noisy).await;
        appears(&folder, "full").await;
        runner.output("bg-1").await;
        std::fs::write(folder.path().join("go"), "").expect("file");
        appears(&folder, "later").await;
        let read = runner.output("bg-1").await.text;
        assert!(read.contains("LATER"), "{read}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_sandboxed_command_writes_in_the_workspace_but_not_outside_it() {
        let Some(sandboxed) = sandboxed(Arc::new(Decline)) else {
            return;
        };
        let output = run(&sandboxed.runner, request("echo hi > inside.txt")).await;
        assert!(output.text.starts_with("Exit status 0."), "{}", output.text);
        assert!(sandboxed.folder.path().join("inside.txt").is_file());

        let target = sandboxed.outside.path().join("nope.txt");
        let output = run(
            &sandboxed.runner,
            request(&format!("echo hi > '{}'", target.display())),
        )
        .await;
        assert_eq!(output.kind, CallOutcome::Failed, "{}", output.text);
        assert!(!target.exists(), "the write was refused");
        assert!(
            output.text.contains("ran in a sandbox"),
            "the model is told how to go on: {}",
            output.text
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_sandboxed_command_cannot_read_a_credential_folder() {
        let Some(sandboxed) = sandboxed(Arc::new(Decline)) else {
            return;
        };
        let key = sandboxed.home.path().join(".ssh/id_ed25519");
        let output = run(
            &sandboxed.runner,
            request(&format!("cat '{}'", key.display())),
        )
        .await;
        assert_eq!(output.kind, CallOutcome::Failed, "{}", output.text);
        assert!(!output.text.contains("PRIVATE-KEY"), "{}", output.text);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_sandboxed_command_cannot_read_a_secret_file_of_the_workspace() {
        let Some(mut sandboxed) = sandboxed(Arc::new(Decline)) else {
            return;
        };
        let workspace = Workspace::open(sandboxed.folder.path()).expect("workspace");
        sandboxed.runner.sandbox = sandboxed
            .runner
            .sandbox
            .take()
            .map(|sandbox| sandbox.hiding_secrets(&workspace, Some(sandboxed.home.path())));
        let folder = sandboxed.folder.path();
        std::fs::create_dir(folder.join("app")).expect("folder");
        std::fs::write(folder.join("app/.env"), "TOKEN=hunter2").expect("secret");
        std::fs::write(folder.join(".env.example"), "NAME=shared-template").expect("example");
        for command in [
            "cat app/.env",
            "cat app/.ENV",
            "mv app/.env app/notes; cat app/notes",
            "mv app moved; cat moved/.env",
            "ln app/.env linked; cat linked",
            "cp app/.env copied; cat copied",
            "ln -s app/.env soft; cat soft",
        ] {
            let output = run(&sandboxed.runner, request(command)).await;
            assert!(
                !output.text.contains("hunter2"),
                "{command}: {}",
                output.text
            );
        }
        // A folder moved to the other writable place, and a secret at the top of the home folder.
        let temp = sandboxed._temp.path().display().to_string();
        // The secret file of the home folder is a link, as dotfile folders are set up.
        let dotfiles = sandboxed.home.path().join("dotfiles");
        std::fs::create_dir(&dotfiles).expect("folder");
        std::fs::write(dotfiles.join("envfile"), "TOKEN=hunter2").expect("home");
        std::os::unix::fs::symlink(dotfiles.join("envfile"), sandboxed.home.path().join(".env"))
            .expect("link");
        std::fs::create_dir(folder.join("more")).expect("folder");
        std::fs::write(folder.join("more/.env"), "TOKEN=hunter2").expect("secret");
        for command in [
            format!("mv more '{temp}/more'; cat '{temp}/more/.env'"),
            format!("cat '{}'", sandboxed.home.path().join(".env").display()),
            format!("cat '{}'", dotfiles.join("envfile").display()),
        ] {
            let output = run(&sandboxed.runner, request(&command)).await;
            assert!(
                !output.text.contains("hunter2"),
                "{command}: {}",
                output.text
            );
        }
        let output = run(&sandboxed.runner, request("cat .env.example && ls -a")).await;
        assert!(output.text.contains("shared-template"), "{}", output.text);
        assert!(output.text.starts_with("Exit status 0."), "{}", output.text);
    }

    #[tokio::test]
    async fn a_dangerous_line_a_rule_allows_is_still_asked_about() {
        let (_folder, runner) = runner(Arc::new(Decline));
        let runner = runner.with_rules(vec![PermissionRule {
            tool: "exec".to_owned(),
            pattern: None,
            permission: Permission::Allow,
        }]);
        let output = run(&runner, request("sudo true")).await;
        assert_eq!(output.kind, CallOutcome::Declined, "{}", output.text);
        let output = run(&runner, request("echo fine")).await;
        assert!(output.text.starts_with("Exit status 0."), "{}", output.text);
    }

    #[tokio::test]
    async fn without_a_sandbox_a_line_naming_a_secret_file_is_refused() {
        let (folder, runner) = runner(Arc::new(Decline));
        let runner = runner.keeping_secrets(None);
        std::fs::write(folder.path().join(".env"), "TOKEN=hunter2").expect("secret");
        for command in ["cat .env", "grep TOKEN './.env' | head", "wc -c <.env"] {
            let output = run(&runner, request(command)).await;
            assert_eq!(output.kind, CallOutcome::Denied, "{command}");
        }
        let output = run(&runner, request("echo process.env server.key")).await;
        assert!(output.text.starts_with("Exit status 0."), "{}", output.text);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_sandbox_hides_a_key_file() {
        let Some(mut sandboxed) = sandboxed(Arc::new(Decline)) else {
            return;
        };
        let outside = tempfile::tempdir().expect("temp folder");
        let file = outside.path().join("spark-api-key");
        std::fs::write(&file, "key-from-a-file\n").expect("key file");
        sandboxed.runner = sandboxed
            .runner
            .keeping_secrets(None)
            .hiding_key_files(std::slice::from_ref(&file));
        // Encoded, so that taking the key out of the output does not hide a leak.
        let command = format!("base64 < '{}'", file.display());
        let output = run(&sandboxed.runner, request(&command)).await;
        assert!(
            !output.text.contains("a2V5LWZyb20tYS1maWxl"),
            "{}",
            output.text
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_key_from_a_file_is_taken_out_of_what_commands_print() {
        let (_folder, runner) = runner(Arc::new(Decline));
        let outside = tempfile::tempdir().expect("temp folder");
        let file = outside.path().join("spark-api-key");
        std::fs::write(&file, "key-from-a-file\n").expect("key file");
        let runner = runner
            .keeping_secrets(None)
            .hiding_key_files(std::slice::from_ref(&file));
        let output = run(&runner, request(&format!("cat '{}'", file.display()))).await;
        assert!(!output.text.contains("key-from-a-file"), "{}", output.text);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_api_key_variable_is_not_passed_to_commands() {
        let (_folder, runner) = runner(Arc::new(Decline));
        // HOME stands in for the key: every test process has it.
        let runner = runner.keeping_secrets(Some("HOME".to_owned()));
        let output = run(&runner, request("echo \"[${HOME:-unset}]\"")).await;
        assert!(output.text.contains("[unset]"), "{}", output.text);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn the_network_is_blocked_unless_the_call_asks_and_a_person_is_there() {
        let Some(sandboxed) = sandboxed(Arc::new(Decline)) else {
            return;
        };
        // Something is listening, so a connection that fails was refused by the sandbox.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener");
        let port = listener.local_addr().expect("address").port();
        let line = format!("/usr/bin/nc -z -w 2 127.0.0.1 {port}");

        let blocked = run(&sandboxed.runner, request(&line)).await;
        assert_eq!(blocked.kind, CallOutcome::Failed, "{}", blocked.text);

        let mut online = request(&line);
        online.network = true;
        let connected = run(&sandboxed.runner, online).await;
        assert!(
            connected.text.starts_with("Exit status 0."),
            "{}",
            connected.text
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn without_a_person_the_network_and_leaving_the_sandbox_are_refused() {
        let Some(sandboxed) = sandboxed(Arc::new(AutoApprove)) else {
            return;
        };
        for (network, unsandboxed) in [(true, false), (false, true)] {
            let mut asking = request("echo hi > made.txt");
            asking.network = network;
            asking.unsandboxed = unsandboxed;
            let output = run(&sandboxed.runner, asking).await;
            assert_eq!(output.kind, CallOutcome::Denied, "{}", output.text);
        }
        assert!(!sandboxed.folder.path().join("made.txt").exists());
    }

    #[test]
    fn a_sandbox_needs_a_mechanism() {
        let folder = tempfile::tempdir().expect("tempdir");
        let workspace = Workspace::open(folder.path()).expect("workspace");
        let none = Sandbox::for_workspace(
            &workspace,
            Path::new("/t"),
            None,
            Mechanism::Unavailable("none here"),
        );
        assert_eq!(none.err(), Some("none here"));
        let seatbelt =
            Sandbox::for_workspace(&workspace, Path::new("/t"), None, Mechanism::Seatbelt)
                .expect("ok");
        assert!(seatbelt.describe().contains("macOS Seatbelt"));
        assert!(seatbelt.describe().contains("no network"));
    }
}
