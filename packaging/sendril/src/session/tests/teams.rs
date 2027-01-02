//! Teams, sub-agents that change things, roles and background tasks, through a whole run.

use std::collections::BTreeMap;

use sendril_llm::LlmError;

use super::*;
use crate::team::Seat;

fn seat(model: &str) -> Seat {
    let mut request = request();
    request.model = model.to_owned();
    Seat {
        profile: format!("p/{model}"),
        request,
        calling: ToolCalling::Native,
        context_window: Some(32_768),
        api_key_env: None,
        api_key_file: None,
    }
}

/// A team led by `lead`, with each member on the models named.
fn team(members: &[(&str, &[&str])]) -> Team {
    Team {
        name: "crew".to_owned(),
        lead: seat("lead"),
        members: members
            .iter()
            .map(|(name, models)| {
                let seats = models.iter().map(|model| seat(model)).collect();
                ((*name).to_owned(), seats)
            })
            .collect::<BTreeMap<_, _>>(),
        servers: Vec::new(),
        calls_per_machine: 1,
    }
}

struct Crewed {
    outcome: RunOutcome,
    asked: Asked,
    models: Models,
}

impl Crewed {
    fn models(&self) -> Vec<String> {
        self.models.lock().expect("models").clone()
    }

    /// The request of the model call number `call`, from 0.
    fn call(&self, call: usize) -> sendril_llm::LlmChatGeneration {
        self.asked.lock().expect("asked")[call].clone()
    }

    fn tools(&self, call: usize) -> Vec<String> {
        self.call(call)
            .tools
            .iter()
            .map(|tool| tool.name.to_string())
            .collect()
    }
}

fn services(
    team: Option<Team>,
    outcomes: Vec<Result<sendril_llm::ChatOutcome, LlmError>>,
    asked: &Asked,
    models: &Models,
    background: Option<Arc<Background>>,
) -> Services<Playback> {
    Services {
        transport: Playback::new(outcomes, Arc::clone(asked)).with_models(Arc::clone(models)),
        request: request(),
        calling: ToolCalling::Native,
        approver: Arc::new(AutoApprove),
        console: Arc::new(Memory::default()),
        home: None,
        web: None,
        search: None,
        sources: None,
        stop: Stop::default(),
        team,
        background,
    }
}

async fn crewed(
    folder: &Path,
    configure: impl FnOnce(&mut RunOptions),
    team: Team,
    outcomes: Vec<Result<sendril_llm::ChatOutcome, LlmError>>,
) -> Crewed {
    let mut options = options(folder);
    options.auto_approve = true;
    configure(&mut options);
    let (asked, models) = (Asked::default(), Models::default());
    let services = services(Some(team), outcomes, &asked, &models, None);
    let outcome = run(&options, services, "do the task", "lead")
        .await
        .expect("a run");
    Crewed {
        outcome,
        asked,
        models,
    }
}

fn folder() -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("tempdir");
    fs::write(folder.path().join("a.txt"), "one\ntwo\n").expect("file");
    folder
}

/// Makes `folder` a repository with one commit.
fn commit(folder: &Path) {
    for arguments in [
        &["init", "-q"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "commit",
            "-qm",
            "start",
        ],
    ] {
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(arguments)
            .status()
            .expect("git");
        assert!(done.success());
    }
}

fn hands(agent: &str, job: &str) -> Result<sendril_llm::ChatOutcome, LlmError> {
    does(
        "task",
        json!({"agent": agent, "description": job, "prompt": job}),
    )
}

#[tokio::test]
async fn the_lead_hands_a_job_to_a_member_on_its_own_model() {
    let folder = folder();
    let run = crewed(
        folder.path(),
        |options| options.allow_edits = true,
        team(&[("reviewer", &["careful"])]),
        vec![
            hands("reviewer", "look at a.txt"),
            says("No defects."),
            says("Reviewed."),
        ],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Answered);
    assert_eq!(run.models(), ["scripted", "careful", "scripted"]);
    let lead = run.call(0).system_prompt;
    assert!(lead.contains("You lead the team crew"), "{lead}");
    assert!(lead.contains("- reviewer: reviews changes"), "{lead}");
    assert!(run.tools(0).contains(&"todo".to_owned()));
    // A reviewer cannot write, whatever the run may do.
    let reviewer = run.tools(1);
    assert!(reviewer.contains(&"read_file".to_owned()), "{reviewer:?}");
    for tool in ["write_file", "edit_file", "exec", "task"] {
        assert!(!reviewer.contains(&tool.to_owned()), "{reviewer:?}");
    }
    let used = &run.outcome.report.members;
    assert_eq!(used.len(), 1);
    assert_eq!(
        (
            used[0].member.as_str(),
            used[0].model.as_str(),
            used[0].calls
        ),
        ("reviewer", "careful", 1)
    );
}

#[tokio::test]
async fn an_executor_changes_files_in_a_worktree_and_the_reviewer_sees_the_diff() {
    let folder = folder();
    commit(folder.path());
    let run = crewed(
        folder.path(),
        |options| {
            options.allow_edits = true;
            options.worktrees = true;
        },
        team(&[("executor", &["fast"]), ("reviewer", &["careful"])]),
        vec![
            hands("executor", "write b.txt"),
            does("write_file", json!({"path": "b.txt", "content": "three\n"})),
            says("Wrote b.txt."),
            hands("reviewer", "review it"),
            says("Fine."),
            says("Done."),
        ],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Answered);
    assert_eq!(
        fs::read_to_string(folder.path().join("b.txt")).expect("merged"),
        "three\n"
    );
    assert_eq!(run.outcome.report.changes, ["b.txt"]);
    assert!(run.tools(1).contains(&"write_file".to_owned()));
    let review = format!("{} {:?}", run.call(4).user_prompt, run.call(4).followups);
    assert!(review.contains("+three"), "{review}");
    let lead = format!("{:?}", run.call(3).followups);
    assert!(lead.contains("Merged into the workspace: b.txt"), "{lead}");
}

#[tokio::test]
async fn a_member_that_writes_takes_the_steps_it_needs() {
    let folder = folder();
    let run = crewed(
        folder.path(),
        |options| options.allow_edits = true,
        team(&[("executor", &["fast"])]),
        vec![
            does(
                "task",
                json!({"agent": "executor", "description": "d", "prompt": "p"}),
            ),
            does("write_file", json!({"path": "b.txt", "content": "three\n"})),
            does("write_file", json!({"path": "c.txt", "content": "four\n"})),
            says("Wrote both."),
            says("Done."),
        ],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Answered);
    assert_eq!(run.outcome.report.changes, ["b.txt", "c.txt"]);
    // Both were the member's, whose answer the lead was given.
    let lead = format!("{:?}", run.call(4).followups);
    assert!(
        lead.contains("Wrote both.") && !lead.contains("ran out of steps"),
        "{lead}"
    );
}

#[tokio::test]
async fn a_member_that_only_reads_has_no_step_limit_of_its_own() {
    let folder = folder();
    let mut outcomes = vec![does(
        "task",
        json!({"agent": "reviewer", "description": "d", "prompt": "p"}),
    )];
    for n in 0..30 {
        outcomes.push(does(
            "list_dir",
            json!({"path": format!("./{}", "./".repeat(n))}),
        ));
    }
    outcomes.extend([says("Reviewed."), says("Done.")]);
    let run = crewed(
        folder.path(),
        |_| {},
        team(&[("reviewer", &["fast"])]),
        outcomes,
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Answered);
    let lead = format!("{:?}", run.call(32).followups);
    assert!(
        lead.contains("Reviewed.") && !lead.contains("ran out of steps"),
        "{lead}"
    );
}

#[tokio::test]
async fn members_work_in_the_persons_folder_unless_worktrees_are_asked_for() {
    let folder = folder();
    commit(folder.path());
    let run = crewed(
        folder.path(),
        |options| options.allow_edits = true,
        team(&[("executor", &["fast"])]),
        vec![
            hands("executor", "write b.txt"),
            does("write_file", json!({"path": "b.txt", "content": "three\n"})),
            says("Wrote b.txt."),
            says("Done."),
        ],
    )
    .await;
    assert_eq!(run.outcome.report.changes, ["b.txt"]);
    assert!(folder.path().join("b.txt").is_file());
    let lead = format!("{:?}", run.call(3).followups);
    assert!(!lead.contains("Merged into the workspace"), "{lead}");
}

/// One message, with a note typed before the lead answers.
struct Noted(Option<String>, Arc<crate::steer::Live>);

#[async_trait::async_trait]
impl Dialogue for Noted {
    fn earlier(&self) -> Vec<Message> {
        Vec::new()
    }

    async fn next(&mut self) -> Option<Input> {
        self.0.take().map(Input::Message)
    }

    fn turn_done(&mut self, _messages: &[Message], _problem: Option<&str>) {}

    fn live(&self) -> Arc<crate::steer::Live> {
        Arc::clone(&self.1)
    }
}

#[tokio::test]
async fn what_is_typed_during_a_turn_reaches_the_lead_before_its_next_reply() {
    let folder = folder();
    let live = Arc::new(crate::steer::Live::default());
    live.typed("only the parser");
    let asked = Asked::default();
    let services = services(None, vec![says("Done.")], &asked, &Models::default(), None);
    let mut dialogue = Noted(Some("do the task".to_owned()), live);
    converse(&options(folder.path()), services, &mut dialogue, "lead")
        .await
        .expect("a run");
    let call = asked.lock().expect("asked")[0].clone();
    let sent = format!("{} {:?}", call.user_prompt, call.followups);
    assert!(sent.contains("only the parser"), "{sent}");
}

#[tokio::test]
async fn an_unreachable_member_is_tried_on_its_next_profile_and_never_on_the_leads() {
    let folder = folder();
    let run = crewed(
        folder.path(),
        |_| {},
        team(&[("architect", &["down", "up"])]),
        vec![
            hands("architect", "design it"),
            Err(LlmError::Transport),
            says("A design."),
            says("Done."),
        ],
    )
    .await;
    assert_eq!(run.models(), ["scripted", "down", "up", "scripted"]);
    let lead = format!("{:?}", run.call(3).followups);
    assert!(lead.contains("p/down cannot be reached"), "{lead}");

    let run = crewed(
        folder.path(),
        |_| {},
        team(&[("architect", &["down"])]),
        vec![
            hands("architect", "design it"),
            Err(LlmError::Transport),
            says("Done."),
        ],
    )
    .await;
    assert_eq!(run.models(), ["scripted", "down", "scripted"]);
}

#[tokio::test]
async fn a_member_asked_by_name_answers_into_the_conversation() {
    let folder = folder();
    let mut options = options(folder.path());
    options.agent = Some("architect".to_owned());
    let (asked, models) = (Asked::default(), Models::default());
    let team = team(&[("architect", &["deep"])]);
    let services = services(
        Some(team),
        vec![says("Use a trait.")],
        &asked,
        &models,
        None,
    );
    let outcome = run(&options, services, "how?", "lead")
        .await
        .expect("a run");
    assert_eq!(outcome.report.answer.as_deref(), Some("Use a trait."));
    assert_eq!(*models.lock().expect("models"), ["deep"]);
}

#[tokio::test]
async fn a_member_that_is_no_role_and_has_no_file_refuses_the_team() {
    let folder = folder();
    let (asked, models) = (Asked::default(), Models::default());
    let team = team(&[("plumber", &["m"])]);
    let services = services(Some(team), Vec::new(), &asked, &models, None);
    let error = run(&options(folder.path()), services, "hi", "lead")
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.starts_with("team crew: plumber is neither"),
        "{error}"
    );
}

/// Two messages, the second once no task runs any more.
struct AfterTheTasks {
    inputs: std::collections::VecDeque<Input>,
    board: Arc<Background>,
    seen: Vec<Message>,
}

#[async_trait]
impl Dialogue for AfterTheTasks {
    async fn next(&mut self) -> Option<Input> {
        let next = self.inputs.pop_front()?;
        if !self.seen.is_empty() {
            while !self.board.list().is_empty() {
                tokio::task::yield_now().await;
            }
        }
        Some(next)
    }

    fn turn_done(&mut self, messages: &[Message], _: Option<&str>) {
        self.seen = messages.to_vec();
    }
}

#[tokio::test]
async fn a_background_task_lets_the_turn_end_and_reports_with_the_next_message() {
    let folder = folder();
    let board = Arc::new(Background::default());
    let (asked, models) = (Asked::default(), Models::default());
    let services = services(
        Some(team(&[("architect", &["deep"])])),
        vec![
            does(
                "task",
                json!({"agent": "architect", "description": "design", "prompt": "design",
                       "background": true}),
            ),
            says("Working on it."),
            says("A design."),
            says("Here it is."),
        ],
        &asked,
        &models,
        Some(Arc::clone(&board)),
    );
    let mut dialogue = AfterTheTasks {
        inputs: [
            Input::Message("go".to_owned()),
            Input::Message("and?".to_owned()),
        ]
        .into(),
        board,
        seen: Vec::new(),
    };
    converse(&options(folder.path()), services, &mut dialogue, "lead")
        .await
        .expect("a chat");
    assert_eq!(
        *models.lock().expect("models"),
        ["scripted", "scripted", "deep", "scripted"]
    );
    let users: Vec<&str> = dialogue
        .seen
        .iter()
        .filter_map(|message| match message {
            Message::User(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(users.len(), 2, "{users:?}");
    assert!(
        users[1].contains("Background task 1 (architect: design) finished"),
        "{users:?}"
    );
    assert!(users[1].contains("A design.") && users[1].ends_with("and?"));
}

#[tokio::test]
async fn a_tester_listed_first_still_waits_for_the_executor_of_the_same_reply() {
    let folder = folder();
    commit(folder.path());
    let both = generated(
        "",
        vec![
            native_call(
                "1",
                "task",
                json!({"agent": "tester", "description": "test", "prompt": "test"}),
            ),
            native_call(
                "2",
                "task",
                json!({"agent": "executor", "description": "write", "prompt": "write"}),
            ),
        ],
        None,
    );
    let run = crewed(
        folder.path(),
        |options| {
            {
                options.allow_edits = true;
                options.worktrees = true;
            };
            {
                options.allow_exec = true;
                options.worktrees = true;
            };
            options.unsandboxed = true;
        },
        team(&[("executor", &["fast"]), ("tester", &["careful"])]),
        vec![Ok(both), says("Written."), says("Passed."), says("Done.")],
    )
    .await;
    assert_eq!(run.models(), ["scripted", "fast", "careful", "scripted"]);
}

#[tokio::test]
async fn a_member_is_not_started_without_the_tools_it_requires() {
    let folder = folder();
    put(
        folder.path(),
        ".claude/agents/builder.md",
        "---\nrequires: Bash\n---\nYou build.",
    );
    // Handed over by the lead: it is told, and the member's model is not asked.
    let run = crewed(
        folder.path(),
        |_| {},
        team(&[("builder", &["m1"])]),
        vec![hands("builder", "build it"), says("It cannot build.")],
    )
    .await;
    assert_eq!(run.models(), ["scripted", "scripted"]);
    let told = format!("{:?}", run.call(1).followups);
    assert!(told.contains("builder needs exec"), "{told}");

    // Asked by the person: no model at all.
    let run = crewed(
        folder.path(),
        |options| options.agent = Some("builder".to_owned()),
        team(&[("builder", &["m1"])]),
        vec![says("x")],
    )
    .await;
    assert!(run.models().is_empty(), "{:?}", run.models());
    let error = run.outcome.report.error.as_deref().expect("a reason");
    assert!(error.contains("exec"), "{error}");
    assert_eq!(recorded_tools(&run.outcome)[0].2["exec"], "flags");
}

/// What a command writes has no diff, but the reviewer must know of it.
#[cfg(unix)]
#[tokio::test]
async fn the_reviewer_is_told_of_files_that_commands_wrote() {
    let folder = folder();
    let run = crewed(
        folder.path(),
        |options| {
            options.allow_edits = true;
            options.allow_exec = true;
            options.unsandboxed = true;
        },
        team(&[("executor", &["fast"]), ("reviewer", &["careful"])]),
        vec![
            does(
                "exec",
                json!({"command": "echo x > made.txt", "explanation": "make it"}),
            ),
            hands("reviewer", "review it"),
            says("Fine."),
            says("Done."),
        ],
    )
    .await;
    assert_eq!(run.outcome.exit, Exit::Answered);
    let review = run.call(2).user_prompt;
    assert!(
        review.contains("without a diff") && review.contains("made.txt"),
        "{review}"
    );
}
