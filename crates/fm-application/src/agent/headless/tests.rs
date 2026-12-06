use std::collections::VecDeque;
use std::sync::Mutex;

use async_trait::async_trait;
use fm_agent::{CallOutcome, EditMatch, PermissionMode, TrajectoryEnd, TrajectoryEvent};
use fm_llm::LlmChatGeneration;
use tempfile::tempdir;

use super::*;
use crate::agent::llm_profiles::LlmRole;

/// A model that replies from a script, and keeps what it was sent.
struct Scripted {
    replies: Mutex<VecDeque<String>>,
    seen: Mutex<Vec<LlmChatGeneration>>,
    native: bool,
    delay: Duration,
}

impl Scripted {
    fn new(replies: &[&str]) -> Self {
        Self {
            replies: Mutex::new(replies.iter().map(|reply| (*reply).to_owned()).collect()),
            seen: Mutex::new(Vec::new()),
            native: false,
            delay: Duration::ZERO,
        }
    }

    fn seen(&self) -> Vec<LlmChatGeneration> {
        self.seen.lock().unwrap().clone()
    }
}

#[async_trait]
impl ChatGenerator for Scripted {
    async fn accepts_images(&self, _: LlmRole) -> Result<bool, LlmProfileError> {
        Ok(false)
    }

    async fn native_tool_calling(&self, _: LlmRole) -> bool {
        self.native
    }

    async fn generate_for_role(
        &self,
        role: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<String, LlmProfileError> {
        self.generate_for_role_counted(role, generation, cancellation, on_delta)
            .await
            .map(|(text, _)| text)
    }

    async fn generate_for_role_counted(
        &self,
        _: LlmRole,
        generation: LlmChatGeneration,
        cancellation: &CancellationToken,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<(String, Option<TokenUsage>), LlmProfileError> {
        if !self.delay.is_zero() {
            tokio::select! {
                () = tokio::time::sleep(self.delay) => {}
                () = cancellation.cancelled() => return Err(LlmProfileError::Cancelled),
            }
        }
        let calls = {
            let mut seen = self.seen.lock().unwrap();
            seen.push(generation);
            seen.len() as u64
        };
        let reply = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .ok_or(LlmProfileError::Transport)?;
        on_delta(&reply);
        Ok((
            reply,
            Some(TokenUsage {
                input: 100 * calls,
                output: 7,
                cached: 10,
            }),
        ))
    }
}

fn local_providers() -> ProviderRegistry {
    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(fm_vfs_local::LocalFileSystemProvider::new()));
    providers
}

fn request(folder: &Path, mode: PermissionMode) -> HeadlessRequest {
    HeadlessRequest {
        folder: folder.to_owned(),
        prompt: "What is in a.txt?".to_owned(),
        model: HeadlessModel::SavedProfile("unused".to_owned()),
        policy: Policy::with_mode(mode),
        allow_web: false,
        allow_commands: false,
        auto_approve: false,
        max_steps: None,
        timeout: None,
    }
}

async fn run(
    generator: &Scripted,
    request: &HeadlessRequest,
) -> Result<HeadlessReport, HeadlessError> {
    run_with(
        &local_providers(),
        generator,
        request,
        "scripted",
        &mut |_| {},
    )
    .await
}

const READ: &str = r#"TOOL {"tool":"read_file","path":"a.txt"}"#;
const EDIT: &str =
    r#"TOOL {"tool":"edit_file","path":"a.txt","old_text":"alpha","new_text":"gamma"}"#;

fn calls(report: &HeadlessReport) -> Vec<(String, CallOutcome)> {
    report
        .trajectory
        .events
        .iter()
        .filter_map(|timed| match &timed.event {
            TrajectoryEvent::Call { name, outcome, .. } => Some((name.clone(), *outcome)),
            _ => None,
        })
        .collect()
}

fn folder_with_a() -> tempfile::TempDir {
    let folder = tempdir().unwrap();
    std::fs::write(folder.path().join("a.txt"), "alpha beta").unwrap();
    folder
}

#[tokio::test]
async fn a_read_only_run_reads_answers_and_leaves_a_trajectory() {
    let folder = folder_with_a();
    let model = Scripted::new(&[READ, "It says alpha beta."]);
    let report = run(&model, &request(folder.path(), PermissionMode::Plan))
        .await
        .unwrap();
    assert!(report.ok());
    assert_eq!(report.answer.as_deref(), Some("It says alpha beta."));
    assert_eq!(report.failure, None);
    assert_eq!(calls(&report), [("read_file".to_owned(), CallOutcome::Ok)]);
    assert_eq!(
        report.usage,
        TokenUsage {
            input: 300,
            output: 14,
            cached: 20
        }
    );
    assert!(report.steps.iter().any(|step| step == "Read a.txt"));
    assert!(report.steps.last().unwrap().starts_with("Tokens:"));
    assert_eq!(
        report.trajectory.end(),
        Some(&TrajectoryEnd::Answer("It says alpha beta.".to_owned()))
    );
    let atif = serde_json::to_value(report.trajectory.to_atif()).unwrap();
    assert_eq!(atif["steps"][0]["source"], "user");
    assert_eq!(atif["steps"][0]["message"], "What is in a.txt?");
    assert_eq!(atif["final_metrics"]["total_prompt_tokens"], 300);
}

#[tokio::test]
async fn a_read_only_run_cannot_change_a_file() {
    let folder = folder_with_a();
    let model = Scripted::new(&[EDIT, "I could not."]);
    let report = run(&model, &request(folder.path(), PermissionMode::Plan))
        .await
        .unwrap();
    assert_eq!(
        calls(&report),
        [("edit_file".to_owned(), CallOutcome::Denied)]
    );
    assert_eq!(
        std::fs::read_to_string(folder.path().join("a.txt")).unwrap(),
        "alpha beta"
    );
    assert!(report.changes.is_empty());
}

#[tokio::test]
async fn accepting_edits_changes_the_file_and_reports_how_it_matched() {
    let folder = folder_with_a();
    let model = Scripted::new(&[EDIT, "Done."]);
    let report = run(&model, &request(folder.path(), PermissionMode::AcceptEdits))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.path().join("a.txt")).unwrap(),
        "gamma beta"
    );
    assert_eq!(report.changes, ["a.txt"]);
    let tier = report
        .trajectory
        .events
        .iter()
        .find_map(|timed| match &timed.event {
            TrajectoryEvent::Call { edit_tier, .. } => *edit_tier,
            _ => None,
        });
    assert_eq!(tier, Some(EditMatch::Exact));
}

#[tokio::test]
async fn an_edit_that_does_not_match_is_told_apart_from_other_failures() {
    let folder = folder_with_a();
    let miss = r#"TOOL {"tool":"edit_file","path":"a.txt","old_text":"zeta","new_text":"x"}"#;
    let model = Scripted::new(&[miss, "Could not."]);
    let report = run(&model, &request(folder.path(), PermissionMode::AcceptEdits))
        .await
        .unwrap();
    assert_eq!(
        calls(&report),
        [("edit_file".to_owned(), CallOutcome::EditNoMatch)]
    );
}

#[tokio::test]
async fn without_auto_approve_an_approval_is_declined_and_the_run_goes_on() {
    let folder = folder_with_a();
    let model = Scripted::new(&[EDIT, "Declined, so I stopped."]);
    let report = run(&model, &request(folder.path(), PermissionMode::Ask))
        .await
        .unwrap();
    assert_eq!(
        calls(&report),
        [("edit_file".to_owned(), CallOutcome::Declined)]
    );
    assert!(report.ok(), "the model still answers after a decline");
    assert_eq!(
        std::fs::read_to_string(folder.path().join("a.txt")).unwrap(),
        "alpha beta"
    );
    assert!(
        report
            .trajectory
            .events
            .iter()
            .any(|timed| matches!(timed.event, TrajectoryEvent::Approval { .. }))
    );
}

#[tokio::test]
async fn with_auto_approve_the_same_approval_is_given() {
    let folder = folder_with_a();
    let model = Scripted::new(&[EDIT, "Done."]);
    let asking = HeadlessRequest {
        auto_approve: true,
        ..request(folder.path(), PermissionMode::Ask)
    };
    let report = run(&model, &asking).await.unwrap();
    assert_eq!(calls(&report), [("edit_file".to_owned(), CallOutcome::Ok)]);
    assert_eq!(
        std::fs::read_to_string(folder.path().join("a.txt")).unwrap(),
        "gamma beta"
    );
}

#[tokio::test]
async fn the_step_limit_ends_the_run_without_an_answer() {
    let folder = folder_with_a();
    let model = Scripted::new(&[
        READ,
        r#"TOOL {"tool":"list_dir","path":"."}"#,
        r#"TOOL {"tool":"read_file","path":"a.txt","offset":1}"#,
        "never reached",
    ]);
    let limited = HeadlessRequest {
        max_steps: Some(2),
        ..request(folder.path(), PermissionMode::Plan)
    };
    let report = run(&model, &limited).await.unwrap();
    assert!(!report.ok());
    assert_eq!(report.trajectory.end(), Some(&TrajectoryEnd::StepLimit));
    assert_eq!(report.trajectory.totals().model_calls, 2);
    assert!(report.failure.unwrap().contains("step limit"));
}

#[tokio::test]
async fn a_run_that_takes_too_long_is_stopped() {
    let folder = folder_with_a();
    let mut model = Scripted::new(&["too late"]);
    model.delay = Duration::from_secs(30);
    let impatient = HeadlessRequest {
        timeout: Some(Duration::from_millis(50)),
        ..request(folder.path(), PermissionMode::Plan)
    };
    let started = Instant::now();
    let report = run(&model, &impatient).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(!report.ok());
    assert!(report.failure.unwrap().contains("limit"));
}

#[tokio::test]
async fn native_tools_send_the_tool_list_and_the_text_protocol_does_not() {
    let folder = folder_with_a();
    let mut native = Scripted::new(&["Hi."]);
    native.native = true;
    run(&native, &request(folder.path(), PermissionMode::Plan))
        .await
        .unwrap();
    assert!(!native.seen()[0].tools.is_empty());
    let text = Scripted::new(&["Hi."]);
    run(&text, &request(folder.path(), PermissionMode::Plan))
        .await
        .unwrap();
    let sent = &text.seen()[0];
    assert!(sent.tools.is_empty());
    assert!(sent.system_prompt.contains("read_file"));
}

#[tokio::test]
async fn a_bad_folder_or_an_empty_prompt_is_refused_before_any_model_call() {
    let folder = folder_with_a();
    let model = Scripted::new(&["unused"]);
    let missing = request(&folder.path().join("nope"), PermissionMode::Plan);
    assert!(matches!(
        run(&model, &missing).await,
        Err(HeadlessError::Folder(_))
    ));
    let empty = HeadlessRequest {
        prompt: "  ".to_owned(),
        ..request(folder.path(), PermissionMode::Plan)
    };
    assert!(matches!(
        run(&model, &empty).await,
        Err(HeadlessError::EmptyPrompt)
    ));
    assert!(model.seen().is_empty());
}

#[test]
fn the_api_key_comes_from_the_named_variable_and_a_missing_one_is_named() {
    let settings = |name: &str| EndpointSettings {
        base_url: "http://localhost:11434/v1".to_owned(),
        model: "m".to_owned(),
        api_key_env: Some(name.to_owned()),
        native_tools: false,
        context_window: None,
        timeout: Duration::from_secs(5),
    };
    let error = api_key_of(&settings("PROCYON_TEST_KEY_THAT_IS_NOT_SET")).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("PROCYON_TEST_KEY_THAT_IS_NOT_SET")
    );
    let none = EndpointSettings {
        api_key_env: None,
        ..settings("unused")
    };
    assert_eq!(api_key_of(&none).unwrap(), None);
}
