use std::sync::atomic::AtomicBool;

use sendril_agent::SkillCatalogue;

use super::*;

#[cfg(unix)]
const SLEEP: &str = "sleep 30";
#[cfg(windows)]
const SLEEP: &str = "ping -n 31 127.0.0.1 >NUL";

#[cfg(unix)]
const PRINT_THEN_SLEEP: &str = "echo started && sleep 30";
#[cfg(windows)]
const PRINT_THEN_SLEEP: &str = "echo started && ping -n 31 127.0.0.1 >NUL";

fn request(command: &str, timeout_secs: u32, background: bool) -> ExecRequest {
    ExecRequest {
        command: command.to_owned(),
        explanation: "A test.".to_owned(),
        timeout_secs,
        background,
        unsandboxed: false,
        network: false,
    }
}

async fn run(runner: &ProcessRunner<'_>, request: ExecRequest) -> ToolOutput {
    let skills = SkillCatalogue::default();
    runner.run(&ToolContext::new(&skills), request).await
}

fn runner<'a>(table: &'a ProcessTable, root: &Path) -> ProcessRunner<'a> {
    ProcessRunner::new(
        table,
        "conversation",
        Some(root.to_path_buf()),
        CancellationToken::new(),
        None,
    )
}

#[tokio::test]
async fn a_command_runs_in_the_folder_and_reports_its_exit_code() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("marker.txt"), "here").unwrap();
    let table = ProcessTable::default();
    let runner = runner(&table, folder.path());

    #[cfg(unix)]
    let listing = "ls";
    #[cfg(windows)]
    let listing = "dir /b";
    let listed = run(&runner, request(listing, 30, false)).await;
    assert!(listed.text.starts_with("Exit code 0."), "{}", listed.text);
    assert!(listed.text.contains("marker.txt"), "{}", listed.text);

    let failed = run(&runner, request("exit 3", 30, false)).await;
    assert!(failed.text.starts_with("Exit code 3."), "{}", failed.text);
    assert!(failed.step.ends_with("(failed)"), "{}", failed.step);
}

#[tokio::test]
async fn a_command_that_runs_too_long_is_stopped() {
    let folder = tempfile::tempdir().unwrap();
    let table = ProcessTable::default();
    let started = Instant::now();
    let stopped = run(&runner(&table, folder.path()), request(SLEEP, 1, false)).await;
    assert!(
        stopped.text.starts_with("Stopped after 1 seconds"),
        "{}",
        stopped.text
    );
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[tokio::test]
async fn stopping_the_turn_stops_the_command() {
    let folder = tempfile::tempdir().unwrap();
    let table = ProcessTable::default();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let runner = ProcessRunner::new(
        &table,
        "terminal",
        Some(folder.path().to_path_buf()),
        CancellationToken::new(),
        Some(Arc::new(move || flag.load(Ordering::Relaxed))),
    );
    let stopper = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        stop.store(true, Ordering::Relaxed);
    });
    let stopped = run(&runner, request(SLEEP, 60, false)).await;
    stopper.await.unwrap();
    assert!(
        stopped.text.contains("the person stopped the turn"),
        "{}",
        stopped.text
    );
}

#[tokio::test]
async fn a_folder_on_another_machine_is_refused() {
    let table = ProcessTable::default();
    let runner = ProcessRunner::new(&table, "c", None, CancellationToken::new(), None);
    let refused = run(&runner, request("ls", 30, false)).await;
    assert!(
        refused.text.contains("on another machine"),
        "{}",
        refused.text
    );
    assert!(refused.text.contains("run_command"));
}

#[tokio::test]
async fn a_background_process_is_read_and_stopped_by_its_owner_only() {
    let folder = tempfile::tempdir().unwrap();
    let table = ProcessTable::default();
    let mine = runner(&table, folder.path());
    let started = run(&mine, request(PRINT_THEN_SLEEP, 30, true)).await;
    assert!(started.text.contains("as p1"), "{}", started.text);
    assert!(started.text.contains("started"), "{}", started.text);

    let theirs = ProcessRunner::new(
        &table,
        "someone else",
        Some(folder.path().to_path_buf()),
        CancellationToken::new(),
        None,
    );
    assert!(theirs.output("p1").await.text.contains("no process p1"));
    assert!(theirs.stop("p1").await.text.contains("no process p1"));

    let read = mine.output("p1").await;
    assert!(read.text.starts_with("Still running."), "{}", read.text);
    let stopped = mine.stop("p1").await;
    assert!(stopped.text.starts_with("Stopped p1."), "{}", stopped.text);
    assert!(mine.output("p1").await.text.contains("no process p1"));
}

#[tokio::test]
async fn the_end_of_a_background_process_is_reported_to_its_owner_once() {
    #[cfg(unix)]
    const BUILD: &str = "sleep 3; echo built";
    #[cfg(windows)]
    const BUILD: &str = "ping -n 5 127.0.0.1 >NUL & echo built";
    let folder = tempfile::tempdir().unwrap();
    let table = ProcessTable::default();
    let mine = runner(&table, folder.path());
    let started = run(&mine, request(BUILD, 30, true)).await;
    assert!(started.text.contains("as p1"), "{}", started.text);
    assert!(mine.finished().await.is_empty(), "it still runs");

    let until = Instant::now() + Duration::from_secs(20);
    while table
        .processes()
        .get_mut("p1")
        .is_some_and(|process| process.running.finished().is_none())
    {
        assert!(Instant::now() < until, "the command ends");
        tokio::time::sleep(POLL).await;
    }
    let theirs = ProcessRunner::new(
        &table,
        "someone else",
        Some(folder.path().to_path_buf()),
        CancellationToken::new(),
        None,
    );
    assert!(theirs.finished().await.is_empty());
    let finished = mine.finished().await;
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0].id, "p1");
    assert_eq!(finished[0].command, BUILD);
    assert_eq!(finished[0].status, "Exit code 0.");
    assert_eq!(finished[0].output.trim_end(), "Output:\nbuilt");
    assert!(mine.finished().await.is_empty());
    assert!(table.processes().is_empty(), "it makes room for another");

    // The turn that was told failed and is not kept: the next one is told, and keeps it.
    table.forget_turn("conversation");
    table.begin_turn("conversation");
    assert!(theirs.finished().await.is_empty());
    assert_eq!(mine.finished().await, finished);
    table.begin_turn("conversation");
    table.forget_turn("conversation");
    assert!(mine.finished().await.is_empty());
}

#[tokio::test]
async fn background_processes_are_capped_per_owner_and_stopped_with_it() {
    let folder = tempfile::tempdir().unwrap();
    let table = ProcessTable::default();
    let runner = runner(&table, folder.path());
    for _ in 0..MAX_BACKGROUND_PER_OWNER {
        let started = run(&runner, request(SLEEP, 30, true)).await;
        assert!(
            started.text.contains("Running in the background"),
            "{}",
            started.text
        );
    }
    let refused = run(&runner, request(SLEEP, 30, true)).await;
    assert!(
        refused.text.contains("too many background processes"),
        "{}",
        refused.text
    );
    table.stop_owner("conversation");
    assert!(table.processes().is_empty());
}

#[tokio::test]
async fn a_background_command_that_ends_at_once_answers_like_a_foreground_one() {
    let folder = tempfile::tempdir().unwrap();
    let table = ProcessTable::default();
    let ended = run(
        &runner(&table, folder.path()),
        request("echo done", 30, true),
    )
    .await;
    assert!(
        ended.text.starts_with("It already ended. Exit code 0."),
        "{}",
        ended.text
    );
    assert!(table.processes().is_empty());
}

#[test]
fn long_output_keeps_its_start_and_end() {
    let mut captured = Captured::default();
    captured.push(&vec![b'a'; HEAD_BYTES]);
    captured.push(&vec![b'b'; 100_000]);
    captured.push(&vec![b'c'; TAIL_BYTES]);
    let text = captured.take();
    assert!(text.starts_with(&"a".repeat(HEAD_BYTES)));
    assert!(text.ends_with(&"c".repeat(TAIL_BYTES)));
    assert!(
        text.contains("[… 100000 bytes left out …]"),
        "marker missing"
    );
    assert!(captured.take().is_empty());
}

/// A runner that sandboxes where the system can, writing only in `folder`.
#[cfg(unix)]
fn sandboxed_runner<'a>(table: &'a ProcessTable, folder: &Path) -> Option<ProcessRunner<'a>> {
    if !sendril_agent::os_sandbox::mechanism().is_available() {
        eprintln!("no sandbox on this computer");
        return None;
    }
    let profile = SandboxProfile {
        writable: vec![folder.to_path_buf()],
        denied: Vec::new(),
        secrets_in: Vec::new(),
        network: false,
    };
    Some(runner(table, folder).sandboxed(Some(profile)))
}

#[cfg(unix)]
#[tokio::test]
async fn a_sandboxed_command_that_writes_elsewhere_is_told_what_to_do() {
    let folder = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let table = ProcessTable::default();
    let Some(runner) = sandboxed_runner(&table, folder.path()) else {
        return;
    };
    let target = outside.path().join("out.txt");
    let line = format!("echo hi > '{}'", target.display());

    let refused = run(&runner, request(&line, 30, false)).await;
    assert!(!target.exists());
    assert!(refused.step.ends_with("(failed)"), "{}", refused.step);
    assert!(
        refused.text.contains("ran in a sandbox"),
        "{}",
        refused.text
    );
    assert!(refused.text.contains("`unsandboxed`"), "{}", refused.text);

    // Asked for, it runs as the person.
    let mut unsandboxed = request(&line, 30, false);
    unsandboxed.unsandboxed = true;
    let done = run(&runner, unsandboxed).await;
    assert!(done.text.starts_with("Exit code 0."), "{}", done.text);
    assert!(target.is_file());

    // And a command inside the folder needs neither.
    let inside = run(&runner, request("echo hi > here.txt", 30, false)).await;
    assert!(inside.text.starts_with("Exit code 0."), "{}", inside.text);
    assert!(folder.path().join("here.txt").is_file());
}

#[cfg(unix)]
#[test]
fn only_harmless_commands_in_a_sandbox_may_skip_the_question() {
    let folder = tempfile::tempdir().unwrap();
    let table = ProcessTable::default();
    let Some(sandboxed) = sandboxed_runner(&table, folder.path()) else {
        return;
    };
    let harmless = |line: &str| sandboxed.runs_harmless_in_sandbox(line);
    assert!(harmless("cargo test --workspace"));
    assert!(harmless("echo hi > out.txt"));
    // Deleting, writing outside the folder, other users and the network are the person's call.
    assert!(!harmless("rm -rf build"));
    assert!(!harmless("echo hi > /etc/hosts"));
    assert!(!harmless("sudo make install"));
    assert!(!harmless("curl https://example.com"));
    assert!(!harmless("ls; rm x"));
    // A pipeline the sandbox contains is fine.
    assert!(harmless("cargo test 2>&1 | tail -5"));
    // Without a sandbox nothing is vouched for.
    let open = runner(&table, folder.path());
    assert!(!open.runs_harmless_in_sandbox("cargo test"));
}

#[test]
fn the_runner_says_whether_commands_run_in_the_sandbox() {
    let folder = tempfile::tempdir().unwrap();
    let table = ProcessTable::default();
    assert!(!runner(&table, folder.path()).runs_in_sandbox());
    let profile = SandboxProfile {
        writable: vec![folder.path().to_path_buf()],
        denied: Vec::new(),
        secrets_in: Vec::new(),
        network: false,
    };
    // Whether the system can enforce it is the mechanism's business; the runner reports its profile.
    assert!(
        runner(&table, folder.path())
            .sandboxed(Some(profile))
            .runs_in_sandbox()
    );
}

#[test]
fn a_command_does_not_inherit_the_credential_passphrase() {
    let mut command = Command::new("true");
    command.env("FM_CREDENTIALS_PASSPHRASE", "secret");

    forget_secrets(&mut command);

    let value = command
        .get_envs()
        .find(|(name, _)| *name == "FM_CREDENTIALS_PASSPHRASE")
        .and_then(|(_, value)| value);
    assert_eq!(value, None);
}
