use std::fs;
use std::sync::Mutex;

use serde_json::json;

use super::*;
use crate::approval::{AutoApprove, Decline};
use crate::testing::{Asked, Playback, generated, native_call};

/// Keeps what a run shows.
#[derive(Default)]
struct Memory {
    answer: Mutex<Vec<String>>,
    info: Mutex<Vec<String>>,
}

impl Console for Memory {
    fn answer(&self, line: &str) {
        self.answer.lock().expect("answer").push(line.to_owned());
    }

    fn info(&self, text: &str) {
        self.info.lock().expect("info").push(text.to_owned());
    }
}

struct Run {
    folder: tempfile::TempDir,
    outcome: RunOutcome,
    asked: Asked,
    console: Arc<Memory>,
}

fn options(folder: &Path) -> RunOptions {
    RunOptions {
        workspace: folder.to_path_buf(),
        allow_edits: false,
        allow_exec: false,
        unsandboxed: false,
        mechanism: None,
        auto_approve: false,
        max_steps: None,
        timeout: None,
        context_window: None,
    }
}

fn request() -> LlmProbeRequest {
    crate::endpoint::request(
        &crate::config::Settings {
            base_url: "http://127.0.0.1:1".into(),
            model: "scripted".into(),
            api_key_env: None,
            native_tools: true,
            timeout: None,
            context_window: None,
        },
        None,
    )
    .expect("request")
}

/// Runs `task` in a fresh folder holding `a.txt`, with the model answering as scripted.
async fn run_scripted(
    configure: impl FnOnce(&mut RunOptions),
    approver: Arc<dyn Approver>,
    calling: ToolCalling,
    outcomes: Vec<Result<sendril_llm::ChatOutcome, sendril_llm::LlmError>>,
) -> Run {
    let folder = tempfile::tempdir().expect("tempdir");
    fs::write(folder.path().join("a.txt"), "one\ntwo\n").expect("file");
    let mut options = options(folder.path());
    configure(&mut options);
    let asked: Asked = Arc::new(Mutex::new(Vec::new()));
    let console = Arc::new(Memory::default());
    let services = Services {
        transport: Playback::new(outcomes, Arc::clone(&asked)),
        request: request(),
        calling,
        approver,
        console: Arc::clone(&console) as Arc<dyn Console>,
        home: None,
    };
    let outcome = run(&options, services, "do the task", "scripted")
        .await
        .expect("a run");
    Run {
        folder,
        outcome,
        asked,
        console,
    }
}

fn call(id: &str, tool: &str, arguments: serde_json::Value) -> Vec<sendril_agent::NativeCall> {
    vec![native_call(id, tool, arguments)]
}

/// Everything the model was sent in its last request, flattened.
fn last_request(run: &Run) -> String {
    let asked = run.asked.lock().expect("asked");
    let last = asked.last().expect("a request");
    format!("{}\n{:?}", last.user_prompt, last.followups)
}

#[tokio::test]
async fn a_read_only_run_reads_and_answers() {
    let run = run_scripted(
        |_| {},
        Arc::new(Decline),
        ToolCalling::Native,
        vec![
            Ok(generated(
                "",
                call("1", "read_file", json!({"path": "a.txt"})),
                None,
            )),
            Ok(generated("a.txt has two lines.", Vec::new(), None)),
        ],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Answered);
    assert_eq!(
        run.outcome.report.answer.as_deref(),
        Some("a.txt has two lines.")
    );
    assert!(
        last_request(&run).contains("one\\ntwo"),
        "{}",
        last_request(&run)
    );
    assert_eq!(
        *run.console.answer.lock().expect("answer"),
        vec!["a.txt has two lines.".to_owned()]
    );
    assert!(
        run.outcome
            .report
            .steps
            .iter()
            .any(|step| step.contains("a.txt"))
    );
}

#[tokio::test]
async fn a_read_only_run_cannot_change_files_even_when_the_model_tries() {
    let run = run_scripted(
        |_| {},
        Arc::new(AutoApprove),
        ToolCalling::Native,
        vec![
            Ok(generated(
                "",
                call(
                    "1",
                    "write_file",
                    json!({"path": "evil.txt", "content": "x"}),
                ),
                None,
            )),
            Ok(generated("I could not.", Vec::new(), None)),
        ],
    )
    .await;
    assert!(!run.folder.path().join("evil.txt").exists());
    assert!(run.outcome.report.changes.is_empty());
    assert!(
        last_request(&run).contains("Error"),
        "{}",
        last_request(&run)
    );
}

#[tokio::test]
async fn edits_apply_with_auto_approve_and_are_reported() {
    let run = run_scripted(
        |options| {
            options.allow_edits = true;
            options.auto_approve = true;
        },
        Arc::new(AutoApprove),
        ToolCalling::Native,
        vec![
            Ok(generated(
                "",
                call(
                    "1",
                    "edit_file",
                    json!({"path": "a.txt", "old_text": "two", "new_text": "2"}),
                ),
                None,
            )),
            Ok(generated(
                "",
                call(
                    "2",
                    "write_file",
                    json!({"path": "sub/b.txt", "content": "new\n"}),
                ),
                None,
            )),
            Ok(generated("Done.", Vec::new(), None)),
        ],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Answered);
    assert_eq!(
        fs::read_to_string(run.folder.path().join("a.txt")).expect("file"),
        "one\n2\n"
    );
    assert_eq!(
        fs::read_to_string(run.folder.path().join("sub/b.txt")).expect("file"),
        "new\n"
    );
    assert_eq!(run.outcome.report.changes, vec!["a.txt", "sub/b.txt"]);
}

#[tokio::test]
async fn a_declined_approval_reaches_the_model_and_changes_nothing() {
    let run = run_scripted(
        |options| options.allow_edits = true,
        Arc::new(Decline),
        ToolCalling::Native,
        vec![
            Ok(generated(
                "",
                call(
                    "1",
                    "edit_file",
                    json!({"path": "a.txt", "old_text": "two", "new_text": "2"}),
                ),
                None,
            )),
            Ok(generated("The change was declined.", Vec::new(), None)),
        ],
    )
    .await;
    assert_eq!(
        fs::read_to_string(run.folder.path().join("a.txt")).expect("file"),
        "one\ntwo\n"
    );
    assert!(
        last_request(&run).contains("declined"),
        "{}",
        last_request(&run)
    );
    assert!(run.outcome.report.changes.is_empty());
}

#[tokio::test]
async fn commands_need_the_flag_and_an_answer() {
    let command = json!({"command": "echo hi > made.txt", "explanation": "makes a file"});
    // Not offered: the tool is unknown.
    let run = run_scripted(
        |_| {},
        Arc::new(AutoApprove),
        ToolCalling::Native,
        vec![
            Ok(generated("", call("1", "exec", command.clone()), None)),
            Ok(generated("No.", Vec::new(), None)),
        ],
    )
    .await;
    assert!(!run.folder.path().join("made.txt").exists());

    // Offered, but nobody to ask.
    let run = run_scripted(
        |options| {
            options.allow_exec = true;
            options.unsandboxed = true;
        },
        Arc::new(Decline),
        ToolCalling::Native,
        vec![
            Ok(generated("", call("1", "exec", command.clone()), None)),
            Ok(generated("Declined.", Vec::new(), None)),
        ],
    )
    .await;
    assert!(!run.folder.path().join("made.txt").exists());
    assert!(
        last_request(&run).contains("did not allow"),
        "{}",
        last_request(&run)
    );

    // Offered and auto-approved.
    let run = run_scripted(
        |options| {
            options.allow_exec = true;
            options.unsandboxed = true;
            options.auto_approve = true;
        },
        Arc::new(AutoApprove),
        ToolCalling::Native,
        vec![
            Ok(generated("", call("1", "exec", command), None)),
            Ok(generated("Made it.", Vec::new(), None)),
        ],
    )
    .await;
    assert!(run.folder.path().join("made.txt").exists());
    assert!(
        run.console
            .info
            .lock()
            .expect("info")
            .iter()
            .any(|line| line.contains("outside any sandbox")),
        "the run says it has no sandbox"
    );
}

#[tokio::test]
async fn the_text_protocol_runs_calls_and_prints_only_the_answer() {
    let run = run_scripted(
        |_| {},
        Arc::new(Decline),
        ToolCalling::Text,
        vec![
            Ok(generated(
                "TOOL {\"tool\":\"list_dir\",\"path\":\".\"}",
                Vec::new(),
                None,
            )),
            Ok(generated("There is one file.", Vec::new(), None)),
        ],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Answered);
    assert_eq!(
        *run.console.answer.lock().expect("answer"),
        vec!["There is one file.".to_owned()]
    );
    assert!(
        last_request(&run).contains("a.txt"),
        "{}",
        last_request(&run)
    );
}

#[tokio::test]
async fn the_step_limit_ends_the_run_unfinished() {
    let looping = |id: &str, path: &str| {
        Ok(generated(
            "",
            call(id, "read_file", json!({"path": path})),
            None,
        ))
    };
    let run = run_scripted(
        |options| options.max_steps = Some(1),
        Arc::new(Decline),
        ToolCalling::Native,
        vec![
            looping("1", "a.txt"),
            looping("2", "a.txt"),
            looping("3", "a.txt"),
        ],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Unfinished);
    assert_eq!(
        run.outcome.report.error.as_deref(),
        Some("stopped at the step limit")
    );
    assert!(!run.outcome.report.ok);
}

#[tokio::test]
async fn an_endpoint_failure_is_its_own_exit() {
    let run = run_scripted(
        |_| {},
        Arc::new(Decline),
        ToolCalling::Native,
        vec![Err(sendril_llm::LlmError::Transport)],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Endpoint);
    let error = run.outcome.report.error.expect("an error");
    assert!(error.contains("could not be reached"), "{error}");
}

#[tokio::test]
async fn project_instructions_and_skills_reach_the_prompt() {
    let folder = tempfile::tempdir().expect("tempdir");
    fs::write(folder.path().join("AGENTS.md"), "Always answer in haiku.").expect("file");
    fs::create_dir_all(folder.path().join(".claude/skills/greet")).expect("folders");
    fs::write(
        folder.path().join(".claude/skills/greet/SKILL.md"),
        "---\nname: greet\ndescription: How to greet people\n---\nSay hello.\n",
    )
    .expect("file");
    let asked: Asked = Arc::new(Mutex::new(Vec::new()));
    let services = Services {
        transport: Playback::new(
            vec![Ok(generated("ok", Vec::new(), None))],
            Arc::clone(&asked),
        ),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(Decline),
        console: Arc::new(Memory::default()),
        home: None,
    };
    run(&options(folder.path()), services, "hi", "scripted")
        .await
        .expect("a run");
    let prompt = asked.lock().expect("asked")[0].system_prompt.clone();
    assert!(prompt.contains("Always answer in haiku."), "{prompt}");
    assert!(prompt.contains("greet"), "{prompt}");
    assert!(prompt.contains("You cannot change files."), "{prompt}");
}

#[tokio::test]
async fn an_empty_task_and_a_bad_workspace_are_usage_errors() {
    let folder = tempfile::tempdir().expect("tempdir");
    let services = |asked: Asked| Services {
        transport: Playback::new(Vec::new(), asked),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(Decline) as Arc<dyn Approver>,
        console: Arc::new(Memory::default()) as Arc<dyn Console>,
        home: None,
    };
    let asked: Asked = Arc::new(Mutex::new(Vec::new()));
    let empty = run(
        &options(folder.path()),
        services(Arc::clone(&asked)),
        "  ",
        "m",
    )
    .await;
    assert!(matches!(empty, Err(CliError::EmptyTask)));
    let missing = options(&folder.path().join("nope"));
    let result = run(&missing, services(asked), "task", "m").await;
    assert!(matches!(result, Err(CliError::Workspace { .. })));
}

#[tokio::test]
async fn the_trajectory_and_atif_files_are_written() {
    let run = run_scripted(
        |_| {},
        Arc::new(Decline),
        ToolCalling::Native,
        vec![
            Ok(generated(
                "",
                call("1", "list_dir", json!({"path": "."})),
                None,
            )),
            Ok(generated("Done.", Vec::new(), None)),
        ],
    )
    .await;
    let out = tempfile::tempdir().expect("tempdir");
    let (jsonl, atif) = (out.path().join("t.jsonl"), out.path().join("t.atif.json"));
    crate::report::write_files(
        &run.outcome,
        &crate::report::Files {
            trajectory: Some(&jsonl),
            atif: Some(&atif),
        },
    )
    .expect("written");
    let lines = fs::read_to_string(&jsonl).expect("jsonl");
    assert!(lines.lines().count() >= 3, "{lines}");
    assert!(lines.contains("\"type\":\"model\""), "{lines}");
    assert!(lines.contains("\"type\":\"call\""), "{lines}");
    let atif: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&atif).expect("atif")).expect("json");
    assert_eq!(atif["agent"]["name"], "sendril");
}

#[test]
fn flags_map_to_the_policy() {
    let base = options(Path::new("."));
    let with = |edits, exec, auto| RunOptions {
        allow_edits: edits,
        allow_exec: exec,
        auto_approve: auto,
        ..base.clone()
    };
    assert_eq!(
        policy_for(&with(false, false, true)).mode,
        PermissionMode::Plan
    );
    assert_eq!(
        policy_for(&with(true, false, false)).mode,
        PermissionMode::Ask
    );
    assert_eq!(
        policy_for(&with(false, true, false)).mode,
        PermissionMode::Ask
    );
    assert_eq!(
        policy_for(&with(true, true, true)).mode,
        PermissionMode::Auto
    );
}

/// `exec` offered on a computer without a sandbox.
fn without_sandbox(folder: &Path, unsandboxed: bool) -> RunOptions {
    RunOptions {
        allow_exec: true,
        unsandboxed,
        mechanism: Some(Mechanism::Unavailable("no sandbox in this test")),
        ..options(folder)
    }
}

async fn start(options: &RunOptions) -> Result<RunOutcome, CliError> {
    let services = Services {
        transport: Playback::new(
            vec![Ok(generated("Done.", Vec::new(), None))],
            Arc::new(Mutex::new(Vec::new())),
        ),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(Decline),
        console: Arc::new(Memory::default()) as Arc<dyn Console>,
        home: None,
    };
    run(options, services, "do the task", "scripted").await
}

#[tokio::test]
async fn exec_without_a_sandbox_is_refused_unless_the_person_opts_out() {
    let folder = tempfile::tempdir().expect("tempdir");
    let refused = start(&without_sandbox(folder.path(), false))
        .await
        .expect_err("refused");
    assert!(matches!(refused, CliError::NoSandbox { .. }), "{refused}");
    assert_eq!(refused.exit(), Exit::Usage);
    assert!(refused.to_string().contains("--unsandboxed"), "{refused}");

    let allowed = start(&without_sandbox(folder.path(), true)).await;
    assert!(allowed.is_ok(), "--unsandboxed runs commands anyway");

    // Without commands there is nothing to sandbox, so no sandbox is needed.
    let read_only = RunOptions {
        allow_exec: false,
        ..without_sandbox(folder.path(), false)
    };
    assert!(start(&read_only).await.is_ok());
}

/// Runs `task` in a folder holding `steps` files of 800 bytes with `transport`, under `window`.
async fn run_long(
    window: Option<u64>,
    transport: Playback,
    steps: usize,
) -> (RunOutcome, Arc<Memory>) {
    let folder = tempfile::tempdir().expect("tempdir");
    for step in 0..steps {
        fs::write(
            folder.path().join(format!("f{step}.txt")),
            format!("file {step}: {}", "word ".repeat(160)),
        )
        .expect("file");
    }
    let mut options = options(folder.path());
    options.context_window = window;
    options.max_steps = Some(steps + 5);
    let console = Arc::new(Memory::default());
    let services = Services {
        transport,
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(Decline),
        console: Arc::clone(&console) as Arc<dyn Console>,
        home: None,
    };
    let outcome = run(&options, services, "do the task", "scripted")
        .await
        .expect("a run");
    (outcome, console)
}

/// `steps` reads of different files, then an answer.
fn long_script(steps: usize) -> Vec<Result<sendril_llm::ChatOutcome, sendril_llm::LlmError>> {
    let mut script: Vec<_> = (0..steps)
        .map(|step| {
            Ok(generated(
                "",
                call(
                    &format!("c{step}"),
                    "read_file",
                    json!({"path": format!("f{step}.txt")}),
                ),
                None,
            ))
        })
        .collect();
    script.push(Ok(generated("All read.", Vec::new(), None)));
    script
}

#[tokio::test]
async fn a_long_run_in_a_tiny_window_is_summarised_and_still_completes_with_its_task() {
    let asked: Asked = Arc::new(Mutex::new(Vec::new()));
    let transport = Playback::new(long_script(12), Arc::clone(&asked)).with_summary(Ok(
        "Read f0.txt to f7.txt; each holds only the word 'word'.",
    ));
    let (outcome, console) = run_long(Some(4096), transport, 12).await;

    assert_eq!(outcome.exit, Exit::Answered, "{:?}", outcome.report.error);
    assert_eq!(outcome.report.answer.as_deref(), Some("All read."));
    assert!(outcome.report.compactions >= 1, "{:?}", outcome.report);
    let info = console.info.lock().expect("info");
    assert!(
        info.iter()
            .any(|line| line.starts_with("compacted history: ") && line.ends_with(" messages")),
        "{info:?}"
    );
    assert!(
        info.iter()
            .any(|line| line.contains("4096 tokens (as set)"))
    );
    assert!(
        outcome
            .trajectory
            .to_jsonl()
            .contains("\"type\":\"compaction\"")
    );
    assert!(
        outcome
            .report
            .steps
            .iter()
            .any(|step| step.starts_with("Compacted the history"))
    );

    let asked = asked.lock().expect("asked");
    let main: Vec<_> = asked.iter().filter(|call| !call.tools.is_empty()).collect();
    assert_eq!(main.len(), 13, "every step still asked the model");
    assert!(
        main.iter().all(|call| call.user_prompt == "do the task"),
        "the task is never dropped"
    );
    let last = main.last().expect("a request");
    let rendered = format!("{:?}", last.followups);
    assert!(
        rendered.contains("Summary of the conversation so far"),
        "{rendered}"
    );
    assert!(rendered.contains("c11"), "the newest result is verbatim");
    let sent: usize = last
        .followups
        .iter()
        .map(sendril_agent::Message::size)
        .sum();
    assert!(
        sent < 12 * 800 / 2,
        "the history stayed small: {sent} bytes"
    );
}

#[tokio::test]
async fn a_roomy_window_never_compacts() {
    let asked: Asked = Arc::new(Mutex::new(Vec::new()));
    let transport = Playback::new(long_script(6), Arc::clone(&asked)).with_summary(Ok("unused"));
    let (outcome, console) = run_long(Some(200_000), transport, 6).await;
    assert_eq!(outcome.exit, Exit::Answered);
    assert_eq!(outcome.report.compactions, 0);
    assert!(
        !console
            .info
            .lock()
            .expect("info")
            .iter()
            .any(|line| line.starts_with("compacted"))
    );
    assert!(
        asked
            .lock()
            .expect("asked")
            .iter()
            .all(|call| !call.tools.is_empty())
    );
}

#[tokio::test]
async fn without_a_setting_the_default_window_applies_and_is_said() {
    let asked: Asked = Arc::new(Mutex::new(Vec::new()));
    let transport = Playback::new(long_script(1), asked);
    let (outcome, console) = run_long(None, transport, 1).await;
    assert_eq!(outcome.exit, Exit::Answered);
    let info = console.info.lock().expect("info");
    assert!(
        info.iter()
            .any(|line| line.contains("context window: 32768 tokens (default")),
        "{info:?}"
    );
}

#[tokio::test]
async fn the_endpoints_own_window_is_used_when_nothing_is_set() {
    let asked: Asked = Arc::new(Mutex::new(Vec::new()));
    let transport = Playback::new(long_script(1), asked).with_limits(sendril_llm::LlmModelLimits {
        context_window: Some(65_536),
        maximum_answer_tokens: None,
    });
    let (_, console) = run_long(None, transport, 1).await;
    let info = console.info.lock().expect("info");
    assert!(
        info.iter()
            .any(|line| line.contains("65536 tokens (reported by the endpoint)")),
        "{info:?}"
    );
}

#[tokio::test]
async fn a_failing_summary_does_not_end_the_run() {
    let asked: Asked = Arc::new(Mutex::new(Vec::new()));
    let transport = Playback::new(long_script(12), Arc::clone(&asked))
        .with_summary(Err(sendril_llm::LlmError::Transport));
    let (outcome, console) = run_long(Some(4096), transport, 12).await;
    assert_eq!(outcome.exit, Exit::Answered, "{:?}", outcome.report.error);
    assert_eq!(outcome.report.compactions, 0);
    assert!(
        console
            .info
            .lock()
            .expect("info")
            .iter()
            .any(|line| line.starts_with("could not summarise the earlier steps"))
    );
    let asked = asked.lock().expect("asked");
    let last = asked
        .iter()
        .rfind(|call| !call.tools.is_empty())
        .expect("a request");
    let sent: usize = last
        .followups
        .iter()
        .map(sendril_agent::Message::size)
        .sum();
    assert!(
        sent < 12 * 800 * 3 / 4,
        "the history was cut down instead: {sent} bytes"
    );
    assert_eq!(last.user_prompt, "do the task");
}
