//! Running the `git` executable for the actions that write.
//!
//! A repository can be hostile: its config can name programs that git runs. Every command here
//! switches the file system monitor off. All but a commit also switch hooks and every transport
//! off, and are refused when the repository itself defines a filter program.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::files::GitFileError;

/// How often a running git process is checked for completion and cancellation.
const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// How long a cancelled process gets to clean up before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(3);
/// Bytes of git's output kept for the failure message.
const MAX_OUTPUT_BYTES: u64 = 8 * 1024;

/// Variables that would point git at another repository than the one asked for.
const REPOSITORY_VARIABLES: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_NAMESPACE",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Repository {
    pub(crate) workdir: PathBuf,
    pub(crate) git_dir: PathBuf,
}

fn git(repository: &Repository) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(&repository.workdir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .args(["-c", "core.fsmonitor=false"]);
    for variable in REPOSITORY_VARIABLES {
        command.env_remove(variable);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashes up.
        command.creation_flags(0x0800_0000);
    }
    command
}

/// A command that runs nothing the repository names, apart from trusted filters.
fn quiet(repository: &Repository) -> Command {
    let mut command = git(repository);
    command
        .arg("--git-dir")
        .arg(&repository.git_dir)
        .arg("--work-tree")
        .arg(&repository.workdir)
        .args(["-c", "core.hooksPath=/dev/null", "--literal-pathspecs"])
        // No transport, so a partial clone cannot start a remote helper to fetch an object.
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdin(Stdio::null());
    command
}

/// Refuses when the repository's own config defines a filter that the person's config does not:
/// git would run it on the files it stages or checks out.
pub(crate) fn refuse_untrusted_filters(repository: &Repository) -> Result<(), GitFileError> {
    let output = quiet(repository)
        .args(["config", "--show-scope", "--null", "--get-regexp"])
        .arg(r"^filter\..*\.(clean|smudge|process)$")
        .output()?;
    // Exit code 1: nothing matched.
    if !output.status.success() && output.status.code() != Some(1) {
        return Err(GitFileError::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut fields = text.split('\0');
    let mut trusted = HashSet::new();
    let mut own = Vec::new();
    while let (Some(scope), Some(entry)) = (fields.next(), fields.next()) {
        if matches!(scope, "local" | "worktree") {
            own.push(entry);
        } else {
            trusted.insert(entry);
        }
    }
    match own.into_iter().find(|entry| !trusted.contains(entry)) {
        Some(entry) => Err(GitFileError::UntrustedFilter(
            entry.lines().next().unwrap_or(entry).to_owned(),
        )),
        None => Ok(()),
    }
}

/// Runs a short command on `paths`, which are passed after `--`.
pub(crate) fn run_quiet(
    repository: &Repository,
    arguments: &[&str],
    paths: &[String],
) -> Result<(), GitFileError> {
    let output = quiet(repository)
        .args(arguments)
        .arg("--")
        .args(paths)
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    Err(GitFileError::Failed(message.trim().to_owned()))
}

fn read_back(mut file: File) -> String {
    let mut bytes = Vec::new();
    if file.rewind().is_ok() {
        let _ = file.take(MAX_OUTPUT_BYTES).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

/// Signals the process group of `child`, so hooks and what they started stop too.
fn signal_tree(child: &Child, force: bool) {
    #[cfg(unix)]
    {
        let signal = if force { "-KILL" } else { "-TERM" };
        let _ = Command::new("kill")
            .args([signal, "--", &format!("-{}", child.id())])
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = force;
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .creation_flags(0x0800_0000)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn stop(child: &mut Child) {
    signal_tree(child, false);
    let asked = Instant::now();
    while asked.elapsed() < STOP_GRACE && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(POLL_INTERVAL);
    }
    // Whatever ignored the request, a hook included.
    signal_tree(child, true);
    let _ = child.kill();
    let _ = child.wait();
}

/// `git commit` as a terminal would run it, hooks included. Output goes to temporary files, so a
/// program a hook leaves running cannot keep this waiting.
pub(crate) fn commit(
    repository: &Repository,
    message: &str,
    amend: bool,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<(), GitFileError> {
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    let mut command = git(repository);
    command.args(["commit", "--cleanup=whitespace", "-F", "-"]);
    if amend {
        command.arg("--amend");
    }
    command
        .stdin(Stdio::piped())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // git reads the whole message before anything else; a failure shows in its exit.
        let _ = stdin.write_all(message.as_bytes());
    }
    let status = loop {
        if is_cancelled() {
            stop(&mut child);
            return Err(GitFileError::Cancelled);
        }
        match child.try_wait()? {
            Some(status) => break status,
            None => std::thread::sleep(POLL_INTERVAL),
        }
    };
    if status.success() {
        return Ok(());
    }
    let message = read_back(stderr);
    Err(GitFileError::Failed(if message.is_empty() {
        read_back(stdout)
    } else {
        message
    }))
}
