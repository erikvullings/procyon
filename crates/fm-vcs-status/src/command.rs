//! Running the `git` executable for the actions that write.
//!
//! A repository can be hostile: its config can name programs that git runs. Every command here
//! switches the file system monitor off. All but a commit also switch hooks and every transport
//! off, and are refused when the repository itself, or one checked out inside it, has a setting
//! that names a program or a hook, or keeps its working tree somewhere else.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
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
    // `git config` would read this file instead of the repository's.
    "GIT_CONFIG",
];

/// Git's mode for a submodule in the index.
pub(crate) const GITLINK_MODE: u32 = 0o160_000;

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

/// Git LFS settings that only say where and how much to transfer. Everything else under `lfs.` is
/// refused, as some of it names programs (extensions, transfer agents) or where files are written.
const HARMLESS_LFS: &[&str] = &[
    "activitytimeout",
    "allowincompletepush",
    "concurrenttransfers",
    "dialtimeout",
    "fetchexclude",
    "fetchinclude",
    "fetchrecentalways",
    "fetchrecentcommitsdays",
    "fetchrecentrefsdays",
    "fetchrecentremoterefs",
    "gitprotocol",
    "keepalive",
    "locksverify",
    "pruneoffsetdays",
    "pruneremotetocheck",
    "pruneverifyremotealways",
    "pushurl",
    "repositoryformatversion",
    "setlockablereadonly",
    "skipdownloaderrors",
    "tlstimeout",
    "transfer.batchsize",
    "transfer.enablehrefrewrite",
    "transfer.maxretries",
    "transfer.maxretrydelay",
    "transfer.maxverifies",
    "url",
];

/// A `section.subsection.name` key split into its section and the rest.
fn split_key(key: &str) -> (&str, &str) {
    key.split_once('.').unwrap_or((key, ""))
}

fn harmless_lfs(rest: &str) -> bool {
    // `lfs.<url>.access` and `.locksverify` are written by git-lfs itself.
    let per_url = rest
        .rsplit_once('.')
        .is_some_and(|(url, name)| url.contains("://") && matches!(name, "access" | "locksverify"));
    per_url || HARMLESS_LFS.contains(&rest)
}

/// Whether a repository's own setting can make git, or git-lfs for it, run a program.
fn names_a_program(key: &str) -> bool {
    let (section, rest) = split_key(key);
    let name = rest.rsplit('.').next().unwrap_or(rest);
    match section {
        "filter" => matches!(name, "clean" | "smudge" | "process"),
        "lfs" => !harmless_lfs(rest),
        "core" => matches!(
            rest,
            "sshcommand" | "gitproxy" | "askpass" | "alternaterefscommand"
        ),
        "credential" => name == "helper",
        "remote" => matches!(name, "uploadpack" | "receivepack" | "vcs"),
        _ => false,
    }
}

/// Whether a committed `.lfsconfig` may hold this: only harmless settings.
fn allowed_in_lfsconfig(key: &str) -> bool {
    let (section, rest) = split_key(key);
    match section {
        "lfs" => harmless_lfs(rest),
        "remote" => {
            matches!(rest, "lfsdefault" | "lfspushdefault")
                || rest.ends_with(".lfsurl")
                || rest.ends_with(".lfspushurl")
        }
        _ => false,
    }
}

fn config_output(repository: &Repository, arguments: &[&str]) -> Result<String, GitFileError> {
    let output = quiet(repository)
        .arg("config")
        .args(arguments)
        .args(["--null", "--list"])
        .output()?;
    if !output.status.success() {
        return Err(GitFileError::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn key_of(entry: &str) -> &str {
    entry.split('\n').next().unwrap_or(entry)
}

fn refuse_program_settings(repository: &Repository) -> Result<(), GitFileError> {
    let text = config_output(repository, &["--show-scope"])?;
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
    match own.into_iter().find(|entry| {
        let key = key_of(entry);
        // Config hooks (git 2.54) run whatever `core.hooksPath` says. No hook setting of a
        // repository is accepted, not even one that repeats the person's own.
        split_key(key).0 == "hook" || (names_a_program(key) && !trusted.contains(entry))
    }) {
        Some(entry) => Err(GitFileError::UntrustedFilter(key_of(entry).to_owned())),
        None => Ok(()),
    }
}

/// Refuses when git, finding the repository by itself from the folder, as it does for `status` in
/// a submodule, would not arrive at this working tree and git directory: `core.worktree` can send
/// it, and what it writes, anywhere.
fn refuse_redirected_work_tree(repository: &Repository) -> Result<(), GitFileError> {
    let redirected = || GitFileError::UntrustedFilter("core.worktree".to_owned());
    // Without this there is nothing for git to find here.
    if std::fs::symlink_metadata(repository.workdir.join(".git")).is_err() {
        return Err(redirected());
    }
    let output = git(repository)
        .args(["rev-parse", "--show-toplevel", "--absolute-git-dir"])
        .stdin(Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(GitFileError::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut found = text.lines().map(dunce::canonicalize);
    for expected in [&repository.workdir, &repository.git_dir] {
        let expected = dunce::canonicalize(expected)?;
        if !matches!(found.next(), Some(Ok(path)) if path == expected) {
            return Err(redirected());
        }
    }
    Ok(())
}

/// git-lfs reads `.lfsconfig` from the worktree, else the index, else `HEAD`; all are checked.
fn refuse_lfsconfig(repository: &Repository, repo: &git2::Repository) -> Result<(), GitFileError> {
    const NAME: &str = ".lfsconfig";
    let mut sources: Vec<[&str; 2]> = Vec::new();
    if std::fs::symlink_metadata(repository.workdir.join(NAME)).is_ok() {
        sources.push(["--file", NAME]);
    }
    if repo.index()?.get_path(Path::new(NAME), 0).is_some() {
        sources.push(["--blob", ":.lfsconfig"]);
    }
    let committed = repo
        .head()
        .ok()
        .and_then(|head| head.peel_to_tree().ok())
        .is_some_and(|tree| tree.get_name(NAME).is_some());
    if committed {
        sources.push(["--blob", "HEAD:.lfsconfig"]);
    }
    for source in sources {
        let text = config_output(repository, &source)?;
        if let Some(entry) = text
            .split('\0')
            .filter(|entry| !entry.is_empty())
            .find(|entry| !allowed_in_lfsconfig(key_of(entry)))
        {
            return Err(GitFileError::UntrustedFilter(key_of(entry).to_owned()));
        }
    }
    Ok(())
}

/// Refuses when the repository's own settings name a program that the person's settings do not:
/// git would run it on the files it stages or checks out. A working tree that is not where the
/// repository is found is refused too. Every submodule checked out inside is held to the same, at
/// any depth, as git runs `status` in them.
pub(crate) fn refuse_untrusted_settings(repository: &Repository) -> Result<(), GitFileError> {
    let mut pending = vec![repository.clone()];
    let mut seen = HashSet::new();
    while let Some(repository) = pending.pop() {
        if !seen.insert(repository.workdir.clone()) {
            continue;
        }
        refuse_program_settings(&repository)?;
        refuse_redirected_work_tree(&repository)?;
        let repo = git2::Repository::open(&repository.git_dir)?;
        refuse_lfsconfig(&repository, &repo)?;
        for entry in repo.index()?.iter() {
            if entry.mode != GITLINK_MODE {
                continue;
            }
            let path = String::from_utf8_lossy(&entry.path).into_owned();
            let directory = repository.workdir.join(path);
            // Not checked out: git does not look inside.
            if std::fs::symlink_metadata(directory.join(".git")).is_err() {
                continue;
            }
            let inner = git2::Repository::open(&directory)?;
            pending.push(Repository {
                git_dir: inner.path().to_path_buf(),
                workdir: dunce::canonicalize(&directory)?,
            });
        }
    }
    Ok(())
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

/// Whether a lock held at the moment of stopping is one the stopped command made: it was not
/// there before the command started.
fn created_meanwhile(existed_before: bool, exists_now: bool) -> bool {
    !existed_before && exists_now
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
    let lock = repository.git_dir.join("index.lock");
    let locked_before = lock.exists();
    let mut child = command.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // git reads the whole message before anything else; a failure shows in its exit.
        let _ = stdin.write_all(message.as_bytes());
    }
    let status = loop {
        if is_cancelled() {
            let ours = created_meanwhile(locked_before, lock.exists());
            stop(&mut child);
            // taskkill gives git no chance to remove its lock; elsewhere SIGTERM does.
            if cfg!(windows) && ours {
                let _ = std::fs::remove_file(&lock);
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_lock_made_by_the_stopped_command_is_its_own() {
        assert!(created_meanwhile(false, true));
        assert!(!created_meanwhile(true, true), "someone else's");
        assert!(!created_meanwhile(false, false));
    }
}
