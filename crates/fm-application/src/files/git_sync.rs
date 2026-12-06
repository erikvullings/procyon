//! Git pull and push as cancellable operations (task 0331).
//!
//! Network git work goes through the `git` executable rather than libgit2: it then uses the
//! person's own credential helper, ssh agent and configuration, and Procyon stores no credentials.
//! Prompts are disabled, so a missing credential fails with a clear message instead of hanging.
//! A pull only fast-forwards, so it never creates a merge or touches local changes.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fm_operations::codes::failure;
use fm_operations::{
    CodedFailure, ConflictResolution, ExecutionError, ExecutionOutcome, Operation,
    OperationExecutor, OperationPlan, OperationProgressReporter, PauseToken, PlanItem,
};
use fm_transport_dto::StartOperationRequestDto;
use fm_vfs::{ProviderRegistry, VfsError};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::image_metadata_edit::entry_of;

/// How often a running git process is checked for completion and cancellation.
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// Bytes of git's output kept for the failure message.
const MAX_OUTPUT_BYTES: usize = 8 * 1024;

/// Which direction a sync runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GitSyncKind {
    Pull,
    Push,
}

impl GitSyncKind {
    fn args(self) -> &'static [&'static str] {
        match self {
            Self::Pull => &["pull", "--ff-only"],
            Self::Push => &["push"],
        }
    }
}

/// What a finished process left behind.
#[derive(Debug, PartialEq, Eq)]
enum RunOutcome {
    Succeeded,
    Failed(String),
    Cancelled,
    NotStarted(String),
}

/// Whether git's message says it needed credentials it did not have.
fn is_auth_failure(message: &str) -> bool {
    let message = message.to_lowercase();
    [
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied (publickey",
        "host key verification failed",
        "invalid username or password",
        "http basic: access denied",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

fn read_limited(mut stream: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 4096];
        while let Ok(read) = stream.read(&mut buffer) {
            if read == 0 {
                break;
            }
            if kept.len() < MAX_OUTPUT_BYTES {
                kept.extend_from_slice(&buffer[..read.min(MAX_OUTPUT_BYTES - kept.len())]);
            }
        }
        String::from_utf8_lossy(&kept).into_owned()
    })
}

/// Runs `program args` in `dir`, killing it when `cancellation` fires. Blocking.
fn run_program(
    program: &str,
    args: &[&str],
    dir: &Path,
    cancellation: &CancellationToken,
) -> RunOutcome {
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashes up for a background job.
        command.creation_flags(0x0800_0000);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return RunOutcome::NotStarted(error.to_string()),
    };
    let stdout = child.stdout.take().map(read_limited);
    let stderr = child.stderr.take().map(read_limited);
    let status = loop {
        if cancellation.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return RunOutcome::Cancelled;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(POLL_INTERVAL),
            Err(error) => return RunOutcome::NotStarted(error.to_string()),
        }
    };
    let out = stdout
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    let err = stderr
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();
    if status.success() {
        RunOutcome::Succeeded
    } else {
        let message = if err.trim().is_empty() { out } else { err };
        RunOutcome::Failed(message.trim().to_owned())
    }
}

fn sync_failure(outcome: RunOutcome) -> Option<ExecutionError> {
    match outcome {
        RunOutcome::Succeeded | RunOutcome::Cancelled => None,
        RunOutcome::NotStarted(detail) => Some(ExecutionError::from(
            CodedFailure::new(
                failure::GIT_SYNC_FAILED,
                format!("git could not be started: {detail}"),
            )
            .with_param("detail", detail),
        )),
        RunOutcome::Failed(detail) if is_auth_failure(&detail) => Some(ExecutionError::from(
            CodedFailure::new(
                failure::GIT_AUTH_FAILED,
                "git needs credentials; sign in with your git credential helper or ssh agent",
            )
            .with_param("detail", detail),
        )),
        RunOutcome::Failed(detail) => Some(ExecutionError::from(
            CodedFailure::new(failure::GIT_SYNC_FAILED, detail.clone())
                .with_param("detail", detail),
        )),
    }
}

/// Plans a pull or push for the working tree that owns the single source folder.
pub(crate) fn plan_git_sync(
    providers: &ProviderRegistry,
    request: &StartOperationRequestDto,
    kind: GitSyncKind,
) -> Result<Arc<dyn OperationExecutor>, ApplicationError> {
    let [source] = request.sources.as_slice() else {
        return Err(ApplicationError::InvalidRequest(
            "a git pull or push needs exactly one folder".into(),
        ));
    };
    let location: fm_domain::Location = source.clone().into();
    if location.provider_id.as_str() != "local" {
        return Err(VfsError::UnsupportedCapability {
            capability: fm_vfs::ProviderCapabilities::WRITE,
        }
        .into());
    }
    providers.resolve(&location)?;
    let path = location
        .to_native_path()
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    if fm_vcs_status::list_branches(&path).is_none() {
        return Err(ApplicationError::from(crate::rejection::Rejection::new(
            crate::rejection::reason::NOT_A_GIT_REPOSITORY,
            "the folder is not inside a git working tree",
        )));
    }
    Ok(Arc::new(GitSyncExecutor {
        location,
        path,
        kind,
    }))
}

struct GitSyncExecutor {
    location: fm_domain::Location,
    path: PathBuf,
    kind: GitSyncKind,
}

#[async_trait]
impl OperationExecutor for GitSyncExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        Ok(OperationPlan::new(vec![PlanItem::new(
            entry_of(&self.location),
            0,
        )]))
    }

    async fn execute(
        &self,
        _operation: &Operation,
        _item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        _progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let path = self.path.clone();
        let args = self.kind.args();
        let token = cancellation.clone();
        let outcome = tokio::task::spawn_blocking(move || run_program("git", args, &path, &token))
            .await
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        match sync_failure(outcome) {
            Some(error) => Err(error),
            None => Ok(ExecutionOutcome::Completed),
        }
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_problems_are_told_apart_from_other_failures() {
        assert!(is_auth_failure(
            "fatal: could not read Username for 'https://x': terminal prompts disabled"
        ));
        assert!(is_auth_failure("git@host: Permission denied (publickey)."));
        assert!(!is_auth_failure(
            "error: failed to push some refs (non-fast-forward)"
        ));
    }

    #[test]
    fn an_auth_failure_and_a_plain_failure_carry_different_codes() {
        let code = |outcome| match sync_failure(outcome) {
            Some(ExecutionError::Coded(failure)) => failure.code,
            other => panic!("expected a coded failure, got {other:?}"),
        };
        assert_eq!(
            code(RunOutcome::Failed("Authentication failed for x".into())),
            failure::GIT_AUTH_FAILED
        );
        assert_eq!(
            code(RunOutcome::Failed("non-fast-forward".into())),
            failure::GIT_SYNC_FAILED
        );
        assert_eq!(
            code(RunOutcome::NotStarted("not found".into())),
            failure::GIT_SYNC_FAILED
        );
        assert!(sync_failure(RunOutcome::Succeeded).is_none());
        assert!(sync_failure(RunOutcome::Cancelled).is_none());
    }

    #[test]
    fn a_missing_program_is_reported_not_panicked() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outcome = run_program(
            "definitely-not-a-program-0331",
            &[],
            dir.path(),
            &CancellationToken::new(),
        );
        assert!(matches!(outcome, RunOutcome::NotStarted(_)));
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_kills_the_running_process() {
        let dir = tempfile::tempdir().expect("tempdir");
        let token = CancellationToken::new();
        let canceller = token.clone();
        let started = std::time::Instant::now();
        let handle = std::thread::spawn(move || run_program("sleep", &["30"], dir.path(), &token));
        std::thread::sleep(Duration::from_millis(300));
        canceller.cancel();
        assert_eq!(handle.join().expect("join"), RunOutcome::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_process_reports_its_message() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outcome = run_program(
            "sh",
            &["-c", "echo boom >&2; exit 3"],
            dir.path(),
            &CancellationToken::new(),
        );
        assert_eq!(outcome, RunOutcome::Failed("boom".into()));
    }

    /// Pushes a commit to a local bare remote and pulls it into a second clone, with the real
    /// `git` executable the operations use.
    #[test]
    fn push_then_pull_moves_a_commit_between_two_clones() {
        let root = tempfile::tempdir().expect("tempdir");
        let bare = root.path().join("remote.git");
        git2::Repository::init_bare(&bare).expect("bare");
        let git = |dir: &Path, args: &[&str]| {
            let outcome = run_program("git", args, dir, &CancellationToken::new());
            assert_eq!(outcome, RunOutcome::Succeeded, "git {args:?}");
        };
        let a = root.path().join("a");
        let b = root.path().join("b");
        git(
            root.path(),
            &["clone", "-q", bare.to_str().expect("utf8"), "a"],
        );
        let identity = ["-c", "user.name=T", "-c", "user.email=t@example.com"];
        std::fs::write(a.join("f.txt"), "1").expect("write");
        git(&a, &["add", "."]);
        git(
            &a,
            &[
                identity[0],
                identity[1],
                identity[2],
                identity[3],
                "commit",
                "-qm",
                "one",
            ],
        );
        git(&a, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
        git(
            root.path(),
            &[
                "clone",
                "-q",
                "-b",
                "main",
                bare.to_str().expect("utf8"),
                "b",
            ],
        );
        std::fs::write(a.join("g.txt"), "2").expect("write");
        git(&a, &["add", "."]);
        git(
            &a,
            &[
                identity[0],
                identity[1],
                identity[2],
                identity[3],
                "commit",
                "-qm",
                "two",
            ],
        );
        git(&a, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
        let pull = run_program(
            "git",
            GitSyncKind::Pull.args(),
            &b,
            &CancellationToken::new(),
        );
        assert_eq!(pull, RunOutcome::Succeeded);
        assert!(b.join("g.txt").exists());
    }
}
