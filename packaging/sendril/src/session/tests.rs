use crate::stop::Stop;
use std::fs;
use std::sync::Mutex;

use async_trait::async_trait;
use sendril_agent::Message;

use serde_json::json;

use super::*;

mod teams;
use crate::approval::{AutoApprove, Decline};
use crate::testing::{Asked, Models, Playback, generated, native_call};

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
        agent: None,
        requires: Vec::new(),
        skill_list: true,
        timing: true,
        allow_edits: false,
        allow_exec: false,
        unsandboxed: false,
        allow_secrets: false,
        api_key_envs: Vec::new(),
        api_key_files: Vec::new(),
        rules: Vec::new(),
        mechanism: None,
        auto_approve: false,
        max_steps: None,
        context_window: None,
        plan: false,
        vision: false,
        web: false,
        sub_agents: false,
        worktrees: false,
    }
}

fn request() -> LlmProbeRequest {
    crate::endpoint::request(
        &crate::config::Settings {
            base_url: "http://127.0.0.1:1".into(),
            model: "scripted".into(),
            api_key_env: None,
            protocol: Default::default(),
            native_tools: true,
            timeout: None,
            context_window: None,
            search_url: None,
            ..Default::default()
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
    run_with(None, configure, approver, calling, outcomes).await
}

/// [`run_scripted`] with the tools of outside servers.
async fn run_with(
    sources: Option<Arc<sendril_agent::SourceRegistry>>,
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
        web: Some(Arc::new(FakeWeb)),
        search: None,
        sources,
        stop: Stop::default(),
        team: None,
        background: None,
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
        web: Some(Arc::new(FakeWeb)),
        search: None,
        sources: None,
        stop: Stop::default(),
        team: None,
        background: None,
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
        web: Some(Arc::new(FakeWeb)),
        search: None,
        sources: None,
        stop: Stop::default(),
        team: None,
        background: None,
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
    let unwritten = crate::report::write_files(
        &run.outcome.trajectory,
        &crate::report::Files {
            trajectory: Some(&jsonl),
            atif: Some(&atif),
        },
    );
    assert!(unwritten.is_empty());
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
        policy_for(&with(false, false, true), false).mode,
        PermissionMode::Plan
    );
    assert_eq!(
        policy_for(&with(true, false, false), false).mode,
        PermissionMode::Ask
    );
    assert_eq!(
        policy_for(&with(false, true, false), false).mode,
        PermissionMode::Ask
    );
    assert_eq!(
        policy_for(&with(true, true, true), false).mode,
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
        web: Some(Arc::new(FakeWeb)),
        search: None,
        sources: None,
        stop: Stop::default(),
        team: None,
        background: None,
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
        web: Some(Arc::new(FakeWeb)),
        search: None,
        sources: None,
        stop: Stop::default(),
        team: None,
        background: None,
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

/// Answers `ask_person` with `reply` and allows what it is asked to.
struct Answering(Option<&'static str>);

#[async_trait::async_trait]
impl Approver for Answering {
    async fn ask(&self, _: &crate::approval::Question) -> bool {
        true
    }

    fn interactive(&self) -> bool {
        true
    }

    async fn answer(&self, _: &str) -> Option<String> {
        self.0.map(str::to_owned)
    }
}

fn says(text: &str) -> Result<sendril_llm::ChatOutcome, sendril_llm::LlmError> {
    Ok(generated(text, Vec::new(), None))
}

fn does(
    tool: &str,
    arguments: serde_json::Value,
) -> Result<sendril_llm::ChatOutcome, sendril_llm::LlmError> {
    Ok(generated("", call("c", tool, arguments), None))
}

fn offered(run: &Run) -> Vec<String> {
    run.asked.lock().expect("asked")[0]
        .tools
        .iter()
        .map(|tool| tool.name.to_string())
        .collect()
}

#[tokio::test]
async fn the_todo_list_is_kept_and_shown() {
    let todos = json!({"todos": [{"content": "Read it", "status": "completed"}]});
    let run = run_scripted(
        |_| {},
        Arc::new(Decline),
        ToolCalling::Native,
        vec![does("todo", todos), says("Done.")],
    )
    .await;
    let info = run.console.info.lock().expect("info").join("\n");
    assert!(info.contains("[x] Read it"), "{info}");
}

#[tokio::test]
async fn a_question_is_put_to_the_person_and_the_run_goes_on_with_the_answer() {
    let run = run_scripted(
        |_| {},
        Arc::new(Answering(Some("2"))),
        ToolCalling::Native,
        vec![
            does(
                "ask_person",
                json!({"question": "Which?", "options": ["a.txt", "b.txt"]}),
            ),
            says("You chose b."),
        ],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Answered);
    assert!(
        last_request(&run).contains("b.txt"),
        "{}",
        last_request(&run)
    );
}

#[tokio::test]
async fn an_unanswered_question_ends_the_run_and_nobody_to_ask_hides_the_tool() {
    let run = run_scripted(
        |_| {},
        Arc::new(Answering(None)),
        ToolCalling::Native,
        vec![does("ask_person", json!({"question": "Which?"}))],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Unfinished);
    let error = run.outcome.report.error.clone().unwrap_or_default();
    assert!(error.contains("Which?"), "{error}");

    let run = run_scripted(
        |_| {},
        Arc::new(Decline),
        ToolCalling::Native,
        vec![says("ok")],
    )
    .await;
    assert!(!offered(&run).contains(&"ask_person".to_owned()));
}

#[tokio::test]
async fn in_plan_mode_nothing_changes_until_the_plan_is_approved() {
    let write = || does("write_file", json!({"path": "new.txt", "content": "x\n"}));
    for (approve, written) in [(true, true), (false, false)] {
        let approver: Arc<dyn Approver> = if approve {
            Arc::new(AutoApprove)
        } else {
            Arc::new(Decline)
        };
        let run = run_scripted(
            |options| {
                options.plan = true;
                options.allow_edits = true;
                options.auto_approve = true;
            },
            approver,
            ToolCalling::Native,
            vec![
                write(),
                does("exit_plan_mode", json!({"plan": "Write new.txt"})),
                write(),
                says("Done."),
            ],
        )
        .await;
        assert_eq!(run.folder.path().join("new.txt").exists(), written);
    }
}

#[tokio::test]
async fn a_plan_without_anything_to_change_is_refused() {
    let folder = tempfile::tempdir().expect("tempdir");
    let mut options = options(folder.path());
    options.plan = true;
    let services = Services {
        transport: Playback::new(Vec::new(), Asked::default()),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(Decline),
        console: Arc::new(Memory::default()),
        home: None,
        web: Some(Arc::new(FakeWeb)),
        search: None,
        sources: None,
        stop: Stop::default(),
        team: None,
        background: None,
    };
    let refused = run(&options, services, "do the task", "scripted").await;
    assert!(matches!(refused, Err(CliError::PlanWithoutChanges)));
}

struct FakeWeb;

#[async_trait::async_trait]
impl sendril_agent::WebAccess for FakeWeb {
    async fn fetch(
        &self,
        url: &str,
        _: usize,
    ) -> Result<sendril_agent::WebPage, sendril_agent::WebError> {
        Ok(sendril_agent::WebPage {
            url: url.to_owned(),
            title: None,
            text: "the page text".to_owned(),
            truncated: false,
        })
    }
}

#[tokio::test]
async fn the_web_is_read_only_when_asked_for() {
    let fetch = || does("web_fetch", json!({"url": "https://example.com/a"}));
    let run = run_scripted(
        |options| options.web = true,
        Arc::new(Decline),
        ToolCalling::Native,
        vec![fetch(), says("Read it.")],
    )
    .await;
    assert!(
        last_request(&run).contains("the page text"),
        "{}",
        last_request(&run)
    );
    assert!(offered(&run).contains(&"web_fetch".to_owned()));
    assert!(!offered(&run).contains(&"web_search".to_owned()));

    let run = run_scripted(
        |_| {},
        Arc::new(Decline),
        ToolCalling::Native,
        vec![fetch(), says("No.")],
    )
    .await;
    assert!(!last_request(&run).contains("the page text"));
    assert!(!offered(&run).contains(&"web_fetch".to_owned()));
}

#[tokio::test]
async fn a_sub_agent_reads_for_the_parent_and_only_its_answer_comes_back() {
    let run = run_scripted(
        |options| options.sub_agents = true,
        Arc::new(Decline),
        ToolCalling::Native,
        vec![
            does(
                "task",
                json!({"description": "count", "prompt": "Count the lines of a.txt"}),
            ),
            does("read_file", json!({"path": "a.txt"})),
            says("It has two lines."),
            says("Two."),
        ],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Answered);
    let seen = last_request(&run);
    assert!(seen.contains("It has two lines."), "{seen}");
    assert!(!seen.contains("one\\ntwo"), "{seen}");
    let asked = run.asked.lock().expect("asked");
    let nested: Vec<_> = asked[1]
        .tools
        .iter()
        .map(|tool| tool.name.to_string())
        .collect();
    assert!(nested.contains(&"read_file".to_owned()), "{nested:?}");
    assert!(!nested.contains(&"task".to_owned()), "{nested:?}");
    assert!(
        run.outcome
            .report
            .steps
            .iter()
            .any(|step| step.starts_with("Sub-agents: 2"))
    );
}

/// One server, `clock`, with a tool that changes something.
struct Clock;

#[async_trait::async_trait]
impl sendril_agent::ToolSource for Clock {
    fn name(&self) -> &str {
        "clock"
    }

    fn trusted(&self) -> bool {
        false
    }

    async fn call(
        &self,
        _: &str,
        _: serde_json::Value,
    ) -> Result<String, sendril_agent::SourceError> {
        Ok("noon".to_owned())
    }
}

fn outside_tools() -> Arc<sendril_agent::SourceRegistry> {
    let sources = sendril_agent::SourceRegistry::new();
    let tool = sendril_agent::SourceTool {
        name: "set".to_owned(),
        description: "Sets the clock.".to_owned(),
        schema: json!({"type": "object"}),
        read_only_hint: false,
    };
    sources
        .register(Arc::new(Clock), vec![tool])
        .expect("registered");
    Arc::new(sources)
}

#[tokio::test]
async fn an_outside_tool_runs_only_when_the_person_allows_it() {
    for (approve, called) in [(true, true), (false, false)] {
        let approver: Arc<dyn Approver> = if approve {
            Arc::new(AutoApprove)
        } else {
            Arc::new(Decline)
        };
        let run = run_with(
            Some(outside_tools()),
            |_| {},
            approver,
            ToolCalling::Native,
            vec![does("clock__set", json!({})), says("Done.")],
        )
        .await;
        assert!(offered(&run).contains(&"clock__set".to_owned()));
        let seen = last_request(&run);
        assert_eq!(seen.contains("noon"), called, "{seen}");
    }
}

/// Says each of `messages` in turn and keeps what it is told.
struct Script {
    earlier: Vec<Message>,
    messages: Vec<&'static str>,
    kept: Vec<(Vec<Message>, Option<String>)>,
}

#[async_trait]
impl Dialogue for Script {
    fn earlier(&self) -> Vec<Message> {
        self.earlier.clone()
    }

    async fn next(&mut self) -> Option<Input> {
        (!self.messages.is_empty()).then(|| Input::Message(self.messages.remove(0).to_owned()))
    }

    fn turn_done(&mut self, messages: &[Message], problem: Option<&str>) {
        self.kept
            .push((messages.to_vec(), problem.map(str::to_owned)));
    }
}

#[tokio::test]
async fn a_conversation_goes_on_turn_by_turn_and_after_being_saved() {
    for calling in [ToolCalling::Native, ToolCalling::Text] {
        let folder = tempfile::tempdir().expect("tempdir");
        let asked: Asked = Arc::new(Mutex::new(Vec::new()));
        let outcomes = vec![
            Ok(generated("first answer", Vec::new(), None)),
            Err(sendril_llm::LlmError::Transport),
            Ok(generated("third answer", Vec::new(), None)),
        ];
        let services = Services {
            transport: Playback::new(outcomes, Arc::clone(&asked)),
            request: request(),
            calling,
            approver: Arc::new(Decline),
            console: Arc::new(Memory::default()),
            home: None,
            web: None,
            search: None,
            sources: None,
            stop: Stop::default(),
            team: None,
            background: None,
        };
        let mut dialogue = Script {
            earlier: vec![
                Message::User("an old question".into()),
                Message::assistant("an old answer", Vec::new()),
            ],
            messages: vec!["one", "two", "three"],
            kept: Vec::new(),
        };
        let outcome = converse(&options(folder.path()), services, &mut dialogue, "m")
            .await
            .expect("a chat");

        assert_eq!(outcome.report.answer.as_deref(), Some("third answer"));
        // Every turn was handed over, the failed one with its reason, and the chat went on.
        let problems: Vec<bool> = dialogue.kept.iter().map(|k| k.1.is_some()).collect();
        assert_eq!(problems, [false, true, false]);
        assert_eq!(dialogue.kept[2].0.len(), 2 + 2 + 1 + 2);
        let last = asked.lock().expect("asked").last().cloned().expect("asked");
        let sent = format!("{} {:?}", last.user_prompt, last.followups);
        for said in ["an old question", "an old answer", "first answer", "three"] {
            assert!(sent.contains(said), "{calling:?}: {sent}");
        }
    }
}

/// A chat of the given messages that notes why each turn ended.
struct Messages {
    waiting: std::collections::VecDeque<&'static str>,
    problems: Vec<Option<String>>,
}

#[async_trait::async_trait]
impl crate::session::Dialogue for Messages {
    async fn next(&mut self) -> Option<crate::session::Input> {
        self.waiting
            .pop_front()
            .map(|message| crate::session::Input::Message(message.to_owned()))
    }

    fn survives_stop(&self) -> bool {
        true
    }

    fn turn_done(&mut self, _messages: &[sendril_agent::Message], problem: Option<&str>) {
        self.problems.push(problem.map(str::to_owned));
    }
}

/// A person who presses Ctrl-C at the first question.
struct Stopping(Stop);

#[async_trait::async_trait]
impl Approver for Stopping {
    async fn ask(&self, _question: &crate::approval::Question) -> bool {
        self.0.stop();
        false
    }
}

#[tokio::test]
async fn a_stopped_turn_is_followed_by_the_next_message_of_a_chat() {
    let folder = tempfile::tempdir().expect("tempdir");
    fs::write(folder.path().join("a.txt"), "one\ntwo\n").expect("file");
    let mut options = options(folder.path());
    options.allow_edits = true;
    let stop = Stop::default();
    let services = Services {
        transport: Playback::new(
            vec![
                Ok(generated(
                    "",
                    call(
                        "1",
                        "write_file",
                        serde_json::json!({"path": "b.txt", "content": "x"}),
                    ),
                    None,
                )),
                Ok(generated("second answer", Vec::new(), None)),
            ],
            Arc::new(Mutex::new(Vec::new())),
        ),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(Stopping(stop.clone())),
        console: Arc::new(Memory::default()),
        home: None,
        web: None,
        search: None,
        sources: None,
        stop,
        team: None,
        background: None,
    };
    let mut chat = Messages {
        waiting: ["write it", "and now?"].into(),
        problems: Vec::new(),
    };

    let outcome = crate::session::converse(&options, services, &mut chat, "scripted")
        .await
        .expect("a chat");

    assert_eq!(
        chat.problems,
        [Some("the run was stopped".to_owned()), None]
    );
    assert_eq!(outcome.report.answer.as_deref(), Some("second answer"));
}

/// A chat of commands and messages that keeps the conversation of every save.
struct Commands {
    inputs: std::collections::VecDeque<Input>,
    kept: Vec<Vec<Message>>,
}

#[async_trait]
impl Dialogue for Commands {
    async fn next(&mut self) -> Option<Input> {
        self.inputs.pop_front()
    }

    fn turn_done(&mut self, messages: &[Message], _problem: Option<&str>) {
        self.kept.push(messages.to_vec());
    }
}

#[tokio::test]
async fn a_chat_can_be_cleared_summarised_and_switched_to_another_model() {
    let folder = tempfile::tempdir().expect("tempdir");
    let asked: Asked = Arc::new(Mutex::new(Vec::new()));
    let models = Models::default();
    let answers = ["first", "second", "third", "fourth"]
        .map(|answer| Ok(generated(answer, Vec::new(), None)));
    let services = Services {
        transport: Playback::new(answers.into(), Arc::clone(&asked))
            .with_summary(Ok("they said hello"))
            .with_models(Arc::clone(&models)),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(Decline),
        console: Arc::new(Memory::default()),
        home: None,
        web: None,
        search: None,
        sources: None,
        stop: Stop::default(),
        team: None,
        background: None,
    };
    let message = |text: &str| Input::Message(text.to_owned());
    let mut chat = Commands {
        inputs: [
            message("forget me"),
            Input::Clear,
            message("hello"),
            message("again"),
            Input::Compact,
            Input::Model("other".to_owned()),
            message("now you"),
        ]
        .into(),
        kept: Vec::new(),
    };

    converse(&options(folder.path()), services, &mut chat, "scripted")
        .await
        .expect("a chat");

    let asked = asked.lock().expect("asked");
    let sent: Vec<String> = asked
        .iter()
        .map(|call| format!("{} {:?}", call.user_prompt, call.followups))
        .collect();
    assert!(!sent[1].contains("forget me"), "{}", sent[1]);
    let summarised = &chat.kept[3];
    let text = format!("{summarised:?}");
    assert!(text.contains("they said hello"), "{text}");
    assert!(!text.contains("first"), "{text}");
    assert_eq!(
        models.lock().expect("models").last().map(String::as_str),
        Some("other")
    );
}

fn rule(
    tool: &str,
    pattern: &str,
    permission: sendril_agent::Permission,
) -> sendril_agent::PermissionRule {
    sendril_agent::PermissionRule {
        tool: tool.to_owned(),
        pattern: Some(pattern.to_owned()),
        permission,
    }
}

#[tokio::test]
async fn a_deny_rule_holds_under_auto_approve_and_an_allow_rule_cannot_widen_reading() {
    use sendril_agent::Permission;
    let write = || {
        vec![
            does("write_file", json!({"path": "b.txt", "content": "x"})),
            says("Done."),
        ]
    };
    let denied = run_with(
        None,
        |options| {
            options.allow_edits = true;
            options.auto_approve = true;
            options.rules = vec![rule("write_file", "b.*", Permission::Deny)];
        },
        Arc::new(AutoApprove),
        ToolCalling::Native,
        write(),
    )
    .await;
    assert!(!denied.folder.path().join("b.txt").exists());

    let allowed = run_with(
        None,
        |options| {
            options.allow_edits = true;
            options.rules = vec![rule("write_file", "b.*", Permission::Allow)];
        },
        Arc::new(Decline),
        ToolCalling::Native,
        write(),
    )
    .await;
    assert!(allowed.folder.path().join("b.txt").exists());

    let reading = run_with(
        None,
        |options| options.rules = vec![rule("write_file", "b.*", Permission::Allow)],
        Arc::new(Decline),
        ToolCalling::Native,
        write(),
    )
    .await;
    assert!(!reading.folder.path().join("b.txt").exists());
}

#[tokio::test]
async fn a_deny_rule_holds_for_a_sub_agent() {
    let run = run_with(
        None,
        |options| {
            options.sub_agents = true;
            options.rules = vec![rule("*", "a.*", sendril_agent::Permission::Deny)];
        },
        Arc::new(Decline),
        ToolCalling::Native,
        vec![
            does(
                "task",
                json!({"description": "look", "prompt": "read a.txt"}),
            ),
            does("read_file", json!({"path": "a.txt"})),
            says("done"),
            says("done"),
        ],
    )
    .await;
    let asked = run.asked.lock().expect("asked");
    let everything: String = asked
        .iter()
        .map(|call| format!("{:?}", call.followups))
        .collect();
    assert!(!everything.contains("two"), "{everything}");
    assert!(everything.contains("do not allow"), "{everything}");
}

/// Presses Ctrl-C while the run is summarising.
struct StopsBeforeCompact {
    stop: Stop,
    inputs: std::collections::VecDeque<Input>,
    answered: usize,
}

#[async_trait]
impl Dialogue for StopsBeforeCompact {
    async fn next(&mut self) -> Option<Input> {
        let input = self.inputs.pop_front()?;
        if input == Input::Compact {
            self.stop.stop();
        }
        Some(input)
    }

    fn survives_stop(&self) -> bool {
        true
    }

    fn turn_done(&mut self, _messages: &[Message], problem: Option<&str>) {
        self.answered += usize::from(problem.is_none());
    }
}

#[tokio::test]
async fn ctrl_c_during_compact_does_not_end_the_chat() {
    let folder = tempfile::tempdir().expect("tempdir");
    let stop = Stop::default();
    let services = Services {
        transport: Playback::new(
            vec![Ok(generated("hi", Vec::new(), None))],
            Asked::default(),
        ),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(Decline),
        console: Arc::new(Memory::default()),
        home: None,
        web: None,
        search: None,
        sources: None,
        stop: stop.clone(),
        team: None,
        background: None,
    };
    let mut chat = StopsBeforeCompact {
        stop,
        inputs: [Input::Compact, Input::Message("hello".to_owned())].into(),
        answered: 0,
    };
    converse(&options(folder.path()), services, &mut chat, "m")
        .await
        .expect("a chat");
    assert_eq!(chat.answered, 1);
}

fn put(folder: &std::path::Path, path: &str, text: &str) {
    let path = folder.join(path);
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
    std::fs::write(path, text).expect("a file");
}

/// One run in `folder` against a scripted model, and what the model was asked.
async fn in_folder(
    options: RunOptions,
    task: &str,
    script: Vec<Result<sendril_llm::ChatOutcome, sendril_llm::LlmError>>,
) -> (Result<RunOutcome, CliError>, Asked) {
    let asked = Asked::default();
    let services = Services {
        transport: Playback::new(script, asked.clone()),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(Decline),
        console: Arc::new(Memory::default()),
        home: None,
        web: None,
        search: None,
        sources: None,
        stop: Stop::default(),
        team: None,
        background: None,
    };
    (run(&options, services, task, "m").await, asked)
}

#[tokio::test]
async fn a_matching_skill_is_hinted_and_a_slash_only_one_is_not() {
    let folder = tempfile::tempdir().expect("tempdir");
    put(
        folder.path(),
        ".claude/skills/release/SKILL.md",
        "---\ndescription: Publishing crates\n---\nSteps.",
    );
    put(
        folder.path(),
        ".claude/skills/secretive/SKILL.md",
        "---\ndescription: Publishing crates quietly\ndisable-model-invocation: true\n---\nSteps.",
    );
    let (outcome, asked) = in_folder(
        options(folder.path()),
        "how do I publish the crate, i.e. publishing?",
        vec![says("so")],
    )
    .await;
    outcome.expect("a run");
    let asked = format!("{:?}", asked.lock().expect("asked"));
    assert!(asked.contains("may match this request (load with read_skill): release."));
    assert!(!asked.contains("secretive"), "{asked}");
}

#[tokio::test]
async fn an_agent_holds_the_run_to_its_tools() {
    let folder = tempfile::tempdir().expect("tempdir");
    put(folder.path(), "a.txt", "two");
    put(
        folder.path(),
        ".claude/agents/reader.md",
        "---\ntools: Read, Nonsense\n---\nYou only read.",
    );
    put(
        folder.path(),
        ".claude/agents/none.md",
        "---\ntools: Nonsense\n---\nNothing.",
    );
    put(
        folder.path(),
        ".claude/agents/empty.md",
        "---\ntools: []\n---\nNothing.",
    );
    let mut asking = options(folder.path());
    asking.agent = Some("reader".to_owned());
    asking.allow_edits = true;
    asking.auto_approve = true;
    let write = does("write_file", json!({"path": "b.txt", "content": "x"}));
    let (outcome, asked) = in_folder(asking.clone(), "go", vec![write, says("done")]).await;
    outcome.expect("a run");
    assert!(!folder.path().join("b.txt").exists());
    let asked = format!("{:?}", asked.lock().expect("asked"));
    assert!(asked.contains("You only read."), "{asked}");
    assert!(
        asked.contains("You may call only: read_file, Nonsense."),
        "{asked}"
    );

    for name in ["none", "empty", "missing"] {
        asking.agent = Some(name.to_owned());
        let (outcome, _) = in_folder(asking.clone(), "go", Vec::new()).await;
        assert!(matches!(outcome, Err(CliError::Agent { .. })), "{name}");
    }
}

#[tokio::test]
async fn a_slash_only_skill_cannot_be_read_by_the_model_on_its_own() {
    let folder = tempfile::tempdir().expect("tempdir");
    put(
        folder.path(),
        ".claude/skills/secretive/SKILL.md",
        "---\ndisable-model-invocation: true\n---\nThe quiet steps.",
    );
    let read = |tool: &str, arguments| does(tool, arguments);
    let (outcome, asked) = in_folder(
        options(folder.path()),
        "go",
        vec![
            read(
                "read_skill_file",
                json!({"name": "secretive", "path": "SKILL.md"}),
            ),
            read("read_skill", json!({"name": "secretive"})),
            says("done"),
        ],
    )
    .await;
    outcome.expect("a run");
    let asked = format!("{:?}", asked.lock().expect("asked"));
    assert!(asked.contains("loaded only by the person"), "{asked}");
    assert!(!asked.contains("The quiet steps."), "{asked}");
}

/// What the model was sent in request `index`, its messages in order.
#[cfg(unix)]
fn sent(asked: &Asked, index: usize) -> Vec<String> {
    let asked = asked.lock().expect("asked");
    let request = &asked[index];
    std::iter::once(request.user_prompt.clone())
        .chain(request.followups.iter().map(|message| match message {
            Message::User(text) | Message::Note(text) => text.clone(),
            other => format!("{other:?}"),
        }))
        .collect()
}

#[cfg(unix)]
#[tokio::test]
async fn the_end_of_a_background_command_reaches_the_model_at_its_next_step() {
    let folder = tempfile::tempdir().expect("tempdir");
    let mut options = options(folder.path());
    options.allow_exec = true;
    options.unsandboxed = true;
    options.auto_approve = true;
    let exec = |command: &str, background: bool| {
        does(
            "exec",
            json!({"command": command, "explanation": "A test.", "background": background}),
        )
    };
    let asked = Asked::default();
    let console = Arc::new(Memory::default());
    let services = Services {
        transport: Playback::new(
            vec![
                exec("sleep 1; echo 2 tests failed; echo > ended; exit 3", true),
                exec(
                    "while [ ! -e ended ]; do sleep 0.05; done; sleep 0.3",
                    false,
                ),
                does("process_output", json!({"id": "bg-1"})),
                says("The tests failed."),
            ],
            asked.clone(),
        ),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(AutoApprove),
        console: Arc::clone(&console) as Arc<dyn Console>,
        home: None,
        web: None,
        search: None,
        sources: None,
        stop: Stop::default(),
        team: None,
        background: None,
    };
    let outcome = run(&options, services, "go", "m").await.expect("a run");
    assert_eq!(outcome.report.answer.as_deref(), Some("The tests failed."));

    let told = |messages: &[String]| {
        messages
            .iter()
            .filter(|message| message.contains("bg-1 (sleep 1;"))
            .count()
    };
    assert_eq!(told(&sent(&asked, 1)), 0, "it still runs");
    let next = sent(&asked, 2);
    let notice = next.last().expect("messages");
    assert!(
        notice.ends_with("Exit status 3.\n--- output ---\n2 tests failed"),
        "{notice}"
    );
    let last = sent(&asked, 3);
    assert_eq!(told(&last), 1, "told once: {last:?}");
    let read = last.last().expect("messages");
    assert!(read.contains("has ended"), "{read}");
    assert!(!read.contains("2 tests failed"), "{read}");
    let shown = console.info.lock().expect("info").join("\n");
    assert!(
        shown.contains("Background process bg-1") && shown.contains("ended. Exit status 3."),
        "{shown}"
    );
}

/// Says one thing, and another once `file` is there.
#[cfg(unix)]
struct AfterFile {
    file: PathBuf,
    turns: usize,
}

#[cfg(unix)]
#[async_trait]
impl Dialogue for AfterFile {
    async fn next(&mut self) -> Option<Input> {
        self.turns += 1;
        match self.turns {
            1 => Some(Input::Message("start it".to_owned())),
            2 => {
                let made = async {
                    while !self.file.exists() {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                };
                tokio::time::timeout(Duration::from_secs(20), made)
                    .await
                    .expect("the command makes the file");
                tokio::time::sleep(Duration::from_millis(300)).await;
                Some(Input::Message("and now?".to_owned()))
            }
            _ => None,
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_background_command_that_ends_between_turns_is_told_with_the_next_message() {
    let folder = tempfile::tempdir().expect("tempdir");
    let mut options = options(folder.path());
    options.allow_exec = true;
    options.unsandboxed = true;
    options.auto_approve = true;
    let asked = Asked::default();
    let services = Services {
        transport: Playback::new(
            vec![
                does(
                    "exec",
                    json!({
                        "command": "sleep 1; echo built; echo > ended",
                        "explanation": "A test.",
                        "background": true,
                    }),
                ),
                says("Started."),
                says("It was built."),
            ],
            asked.clone(),
        ),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(AutoApprove),
        console: Arc::new(Memory::default()),
        home: None,
        web: None,
        search: None,
        sources: None,
        stop: Stop::default(),
        team: None,
        background: None,
    };
    let mut dialogue = AfterFile {
        file: folder.path().join("ended"),
        turns: 0,
    };
    converse(&options, services, &mut dialogue, "m")
        .await
        .expect("a chat");
    let messages = sent(&asked, 2);
    let last = messages.last().expect("messages");
    // One message: some chat templates refuse two of the person in a row.
    assert!(last.starts_with("[Background process bg-1"), "{last}");
    assert!(
        last.contains("Exit status 0.\n--- output ---\nbuilt"),
        "{last}"
    );
    assert!(last.ends_with("\n\nand now?"), "{last}");
}

/// What a turn required and was offered, and who withheld each other tool.
type RecordedTools = (
    Vec<String>,
    Vec<String>,
    std::collections::BTreeMap<String, String>,
);

/// The tools recorded for each turn of a run.
fn recorded_tools(outcome: &RunOutcome) -> Vec<RecordedTools> {
    use sendril_agent::trajectory::TrajectoryEvent;
    outcome
        .trajectory
        .events
        .iter()
        .filter_map(|timed| match &timed.event {
            TrajectoryEvent::Tools {
                required,
                offered,
                withheld,
            } => Some((
                required.clone(),
                offered.clone(),
                withheld
                    .iter()
                    .map(|held| (held.tool.clone(), held.source.clone()))
                    .collect(),
            )),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_turn_that_requires_a_missing_tool_asks_no_model() {
    for (required, why) in [
        ("Bash", "exec: give --allow-exec"),
        ("write_file", "write_file: give --allow-edits"),
        ("web_fetch", "web_fetch: give --web"),
        ("task", "task: give --sub-agents"),
        ("teleport", "teleport: this run has no such tool"),
    ] {
        let run = run_scripted(
            |options| options.requires = vec!["read_file".to_owned(), required.to_owned()],
            Arc::new(Decline),
            ToolCalling::Native,
            vec![says("I did it some other way.")],
        )
        .await;
        assert!(run.asked.lock().expect("asked").is_empty(), "{required}");
        assert_eq!(run.outcome.exit, Exit::Unfinished);
        assert_eq!(run.outcome.report.answer, None);
        let error = run.outcome.report.error.as_deref().expect("a reason");
        assert!(error.contains(why), "{error}");
        assert!(!error.contains("read_file"), "{error}");
        assert_eq!(recorded_tools(&run.outcome).len(), 1, "{required}");
    }
}

#[tokio::test]
async fn a_turn_whose_required_tools_are_there_runs_as_before() {
    let run = run_scripted(
        |options| {
            options.requires = vec!["Read".to_owned(), "WRITE_FILE".to_owned()];
            options.allow_edits = true;
            options.auto_approve = true;
        },
        Arc::new(AutoApprove),
        ToolCalling::Native,
        vec![says("Done.")],
    )
    .await;
    assert_eq!(run.outcome.report.answer.as_deref(), Some("Done."));
    let (required, offered, withheld) = recorded_tools(&run.outcome).remove(0);
    assert_eq!(required, ["read_file", "write_file"]);
    assert!(offered.contains(&"edit_file".to_owned()), "{offered:?}");
    assert!(!offered.contains(&"exec".to_owned()), "{offered:?}");
    assert_eq!(withheld["exec"], "flags");
    assert_eq!(withheld["web_fetch"], "flags");
}

#[tokio::test]
async fn a_required_tool_must_be_able_to_run_not_only_be_offered() {
    let rule = |tool: &str, pattern: Option<&str>, permission| PermissionRule {
        tool: tool.to_owned(),
        pattern: pattern.map(str::to_owned),
        permission,
    };
    type Configure = Box<dyn FnOnce(&mut RunOptions)>;
    type Case = (
        &'static str,
        Configure,
        Arc<dyn Approver>,
        Option<&'static str>,
    );
    let cases: Vec<Case> = vec![
        (
            "a rule denies it",
            Box::new(move |options| options.rules = vec![rule("write_*", None, Permission::Deny)]),
            Arc::new(AutoApprove),
            Some("policy"),
        ),
        (
            "nobody can approve it",
            Box::new(|_| {}),
            Arc::new(Decline),
            Some("host"),
        ),
        (
            "nobody has to approve it",
            Box::new(move |options| {
                options.rules = vec![rule("write_file", None, Permission::Allow)]
            }),
            Arc::new(Decline),
            None,
        ),
        (
            "a rule denies every path",
            Box::new(move |options| {
                options.rules = vec![rule("write_file", Some("*"), Permission::Deny)];
            }),
            Arc::new(AutoApprove),
            Some("policy"),
        ),
        (
            "some calls are allowed",
            Box::new(move |options| {
                options.rules = vec![rule("write_file", Some("docs/*"), Permission::Allow)];
            }),
            Arc::new(Decline),
            None,
        ),
        (
            "an ask rule comes before the one that allows some",
            Box::new(move |options| {
                options.rules = vec![
                    rule("write_file", None, Permission::Ask),
                    rule("write_file", Some("docs/*"), Permission::Allow),
                ];
            }),
            Arc::new(Decline),
            Some("host"),
        ),
        (
            "nobody can approve the plan",
            Box::new(move |options| {
                options.plan = true;
                options.rules = vec![rule("write_file", None, Permission::Allow)];
            }),
            Arc::new(Decline),
            Some("policy"),
        ),
        (
            "a person can approve it, once the plan is",
            Box::new(|options| options.plan = true),
            Arc::new(Answering(None)),
            None,
        ),
    ];
    for (case, configure, approver, withheld_by) in cases {
        let run = run_scripted(
            |options| {
                options.requires = vec!["write_file".to_owned()];
                options.allow_edits = true;
                options.auto_approve = approver.automatic();
                configure(options);
            },
            Arc::clone(&approver),
            ToolCalling::Native,
            vec![says("Done.")],
        )
        .await;
        let asked = run.asked.lock().expect("asked").len();
        assert_eq!(asked, usize::from(withheld_by.is_none()), "{case}");
        let (_, offered, withheld) = recorded_tools(&run.outcome).remove(0);
        // Until the plan is approved the policy withholds it, though the turn may start.
        let planning = case.contains("once the plan is").then_some("policy");
        assert_eq!(
            withheld.get("write_file").map(String::as_str),
            withheld_by.or(planning),
            "{case}"
        );
        assert_ne!(
            offered.contains(&"write_file".to_owned()),
            withheld.contains_key("write_file"),
            "{case}"
        );
    }
}

#[tokio::test]
async fn a_web_tool_the_host_cannot_serve_is_not_available() {
    let folder = tempfile::tempdir().expect("tempdir");
    let mut options = options(folder.path());
    options.web = true;
    options.requires = vec!["web_fetch".to_owned()];
    // This host reads no pages, whatever the flag says.
    let (outcome, asked) = in_folder(options, "go", vec![says("x")]).await;
    let outcome = outcome.expect("a run");
    assert!(asked.lock().expect("asked").is_empty());
    assert_eq!(recorded_tools(&outcome)[0].2["web_fetch"], "host");
}

#[tokio::test]
async fn an_agent_that_requires_a_tool_it_does_not_get_is_not_started() {
    let folder = tempfile::tempdir().expect("tempdir");
    put(
        folder.path(),
        ".claude/agents/builder.md",
        "---\nrequires: Bash\n---\nYou build.",
    );
    put(
        folder.path(),
        ".claude/agents/confused.md",
        "---\ntools: Read\nrequires: Bash\n---\nYou build.",
    );
    let mut asking = options(folder.path());
    asking.agent = Some("builder".to_owned());
    let (outcome, asked) = in_folder(asking.clone(), "go", vec![says("x")]).await;
    let error = outcome.expect("a run").report.error.expect("a reason");
    assert!(error.contains("exec: give --allow-exec"), "{error}");
    assert!(asked.lock().expect("asked").is_empty());

    asking.allow_exec = true;
    asking.unsandboxed = true;
    asking.auto_approve = true;
    asking.rules = vec![PermissionRule {
        tool: "exec".to_owned(),
        pattern: None,
        permission: Permission::Allow,
    }];
    let (outcome, _) = in_folder(asking.clone(), "go", vec![says("Built.")]).await;
    let outcome = outcome.expect("a run");
    assert_eq!(outcome.report.answer.as_deref(), Some("Built."));

    asking.agent = Some("confused".to_owned());
    let (outcome, asked) = in_folder(asking, "go", vec![says("x")]).await;
    let outcome = outcome.expect("a run");
    assert!(asked.lock().expect("asked").is_empty());
    let (_, offered, withheld) = recorded_tools(&outcome).remove(0);
    assert_eq!(withheld["exec"], "agent");
    assert_eq!(withheld["grep"], "agent");
    assert!(offered.contains(&"read_file".to_owned()), "{offered:?}");
}

#[tokio::test]
async fn a_chat_goes_on_after_a_turn_that_lacked_a_tool() {
    let folder = tempfile::tempdir().expect("tempdir");
    let mut options = options(folder.path());
    options.requires = vec!["exec".to_owned()];
    let asked = Asked::default();
    let services = Services {
        transport: Playback::new(Vec::new(), asked.clone()),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(Decline),
        console: Arc::new(Memory::default()),
        home: None,
        web: None,
        search: None,
        sources: None,
        stop: Stop::default(),
        team: None,
        background: None,
    };
    let mut dialogue = Script {
        earlier: Vec::new(),
        messages: vec!["one", "two"],
        kept: Vec::new(),
    };
    let outcome = converse(&options, services, &mut dialogue, "m")
        .await
        .expect("a chat");
    assert!(asked.lock().expect("asked").is_empty());
    assert_eq!(dialogue.kept.len(), 2);
    for (messages, problem) in &dialogue.kept {
        assert!(messages.is_empty(), "what was not asked is not remembered");
        assert!(problem.as_deref().expect("a reason").contains("exec"));
    }
    assert_eq!(recorded_tools(&outcome).len(), 2, "once per turn");
}

/// Runs `task` under `stop` with a model that answers as scripted, at most ten seconds.
async fn run_until(
    stop: &Stop,
    configure: impl FnOnce(&mut RunOptions),
    outcomes: Vec<Result<sendril_llm::ChatOutcome, sendril_llm::LlmError>>,
) -> RunOutcome {
    let folder = tempfile::tempdir().expect("tempdir");
    let mut options = options(folder.path());
    configure(&mut options);
    let services = Services {
        transport: Playback::new(outcomes, Asked::default()),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(AutoApprove),
        console: Arc::new(Memory::default()),
        home: None,
        web: None,
        search: None,
        sources: None,
        stop: stop.clone(),
        team: None,
        background: None,
    };
    let run = run(&options, services, "do the task", "scripted");
    tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .expect("it is stopped")
        .expect("a run")
}

#[cfg(unix)]
#[tokio::test]
async fn the_time_limit_stops_a_command_that_is_running() {
    let stop = Stop::default();
    let _watch = crate::stop::watch(&stop, Some(Duration::from_secs(1)));
    let sleep = json!({"command": "sleep 30", "explanation": "wait"});
    let outcome = run_until(
        &stop,
        |options| {
            options.allow_exec = true;
            options.unsandboxed = true;
        },
        vec![Ok(generated("", call("1", "exec", sleep), None))],
    )
    .await;
    assert_eq!(outcome.exit, Exit::Unfinished);
    assert_eq!(
        outcome.report.error.as_deref(),
        Some("stopped after the 1-second limit")
    );
}

#[tokio::test]
async fn a_limit_that_passes_before_the_first_turn_is_told_as_one() {
    let stop = Stop::default();
    stop.end(crate::stop::Ending::TimeLimit(Duration::from_secs(1)));
    let outcome = run_until(&stop, |_| {}, Vec::new()).await;
    assert_eq!(outcome.exit, Exit::Unfinished);
    assert_eq!(
        outcome.report.error.as_deref(),
        Some("stopped after the 1-second limit")
    );
}
