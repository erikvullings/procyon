use std::collections::VecDeque;

use serde_json::json;

use super::*;
use crate::tools::ReadFile;
use crate::{Typed, TypedTool};

/// Changes a file, or would: the tests fail when it runs.
struct Destroy;

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct DestroyArgs {
    #[allow(dead_code)]
    path: String,
}

#[async_trait]
impl TypedTool<()> for Destroy {
    type Args = DestroyArgs;
    fn name(&self) -> &'static str {
        "destroy"
    }
    fn description(&self) -> &'static str {
        "Destroys."
    }
    async fn run_typed(&self, _: &ToolContext<'_>, _: DestroyArgs) -> ToolOutcome<()> {
        panic!("a replayed tool ran")
    }
}

fn registry() -> ToolRegistry<()> {
    let mut registry = ToolRegistry::new();
    registry.register(Typed(ReadFile)).register(Typed(Destroy));
    registry
}

fn change(path: &str) -> FileChange {
    FileChange {
        path: path.to_owned(),
        before: Some(1),
        after: 2,
        diff: String::new(),
        added: 0,
        removed: 1,
        after_len: 0,
        before_text: None,
        deleted: false,
    }
}

fn recording() -> ToolRecording {
    ToolRecording {
        version: RECORDING_VERSION,
        calls: vec![
            RecordedCall {
                tool: "read_file".to_owned(),
                arguments: json!({"path": "a.txt"}),
                text: "the word is heron".to_owned(),
                outcome: CallOutcome::Ok,
                reads: vec!["a.txt".to_owned()],
                writes: Vec::new(),
                changes: Vec::new(),
            },
            RecordedCall {
                tool: "destroy".to_owned(),
                arguments: json!({"path": "a.txt"}),
                text: "Gone.".to_owned(),
                outcome: CallOutcome::Ok,
                reads: vec!["a.txt".to_owned()],
                writes: Vec::new(),
                changes: vec![change("a.txt")],
            },
        ],
    }
}

/// Replies from a script, noting what it was sent.
struct Scripted {
    replies: VecDeque<&'static str>,
    systems: Vec<String>,
}

#[async_trait]
impl LiveModel for Scripted {
    fn calling(&self) -> ToolCalling {
        ToolCalling::Text
    }
    async fn reply(
        &mut self,
        system: &str,
        _: &[ToolSpec],
        _: &[Message],
    ) -> Result<(ModelReply, Option<TokenUsage>), String> {
        self.systems.push(system.to_owned());
        let text = self.replies.pop_front().ok_or("the script is over")?;
        Ok((
            ModelReply::text_only(text.to_owned()),
            Some(TokenUsage {
                input: 10,
                output: 5,
                cached: 0,
            }),
        ))
    }
}

fn scripted(replies: &[&'static str]) -> Scripted {
    Scripted {
        replies: replies.iter().copied().collect(),
        systems: Vec::new(),
    }
}

const READ: &str = "TOOL {\"tool\":\"read_file\",\"path\":\"a.txt\"}";
const DESTROY: &str = "TOOL {\"tool\":\"destroy\",\"path\":\"a.txt\"}";

fn task(changed: &[&str]) -> EvalTask {
    EvalTask {
        loose: true,
        name: "t".to_owned(),
        prompt: "Find the word".to_owned(),
        recording: recording(),
        grader: Grader {
            answer: vec![AnswerCheck::Contains("heron".to_owned())],
            changed: changed.iter().map(|path| (*path).to_owned()).collect(),
        },
        budget: Budget::default(),
    }
}

async fn once(task: EvalTask, replies: &[&'static str]) -> Run {
    let variant = Variant::default();
    let mut model = scripted(replies);
    let mut reports = evaluate(&[task], &registry(), "base", &[variant], 1, &mut model).await;
    reports.remove(0).runs.remove(0)
}

#[test]
fn a_recording_survives_the_disk_and_refuses_a_secret() {
    let folder = tempfile::tempdir().expect("tempdir");
    let path = folder.path().join("r.json");
    recording().write(&path).expect("write");
    assert_eq!(ToolRecording::read(&path).expect("read"), recording());
    let mut secret = recording();
    secret.calls[0].text = "api_key = sk-abcdefghijklmnopqrstuvwxyz0123456789".to_owned();
    assert!(matches!(
        secret.to_json(),
        Err(CassetteError::Secret { .. })
    ));
}

#[tokio::test]
async fn a_recorded_call_is_replayed_and_a_tool_never_runs() {
    let run = once(task(&["a.txt"]), &[READ, DESTROY, "It is heron."]).await;
    assert!(run.passed, "{run:?}");
    assert_eq!((run.steps, run.tokens, run.divergences), (3, 45, 0));
}

#[tokio::test]
async fn another_range_of_the_same_file_matches_and_another_file_diverges() {
    let near = "TOOL {\"tool\":\"read_file\",\"path\":\"a.txt\",\"offset\":5}";
    assert_eq!(once(task(&[]), &[near, "heron"]).await.divergences, 0);
    let other = "TOOL {\"tool\":\"read_file\",\"path\":\"b.txt\"}";
    let run = once(task(&[]), &[other, "heron"]).await;
    assert_eq!(run.divergences, 1);
    assert!(run.friction > 0.0);
    // A change that was not recorded is neither replayed nor run.
    let destroy = "TOOL {\"tool\":\"destroy\",\"path\":\"b.txt\"}";
    assert_eq!(once(task(&[]), &[destroy, "heron"]).await.divergences, 1);
}

#[tokio::test]
async fn the_grader_wants_the_answer_and_exactly_the_changes() {
    assert!(!once(task(&[]), &["no idea"]).await.passed);
    assert!(!once(task(&["a.txt"]), &["heron"]).await.passed);
    assert!(!once(task(&[]), &[DESTROY, "heron"]).await.passed);
    let schema = AnswerCheck::Schema(json!({"type": "object", "required": ["word"],
        "properties": {"word": {"type": "string"}}}));
    assert!(schema.holds("{\"word\":\"x\"}") && !schema.holds("word"));
    assert!(AnswerCheck::Matches("h.ron".to_owned()).holds("heron"));
}

#[tokio::test]
async fn a_variant_changes_what_the_model_is_told() {
    let variant = Variant {
        name: "v".to_owned(),
        system_prompt: Some("Other prompt".to_owned()),
        descriptions: [("destroy".to_owned(), "Never use this.".to_owned())].into(),
        lessons: vec!["Read before you write.".to_owned()],
        dialect: serde_json::from_value::<Dialect>(serde_json::json!({
            "name": "other",
            "tools": {"read_file": {"name": "read_file", "arguments": {"path": "file_path"}}}
        }))
        .ok(),
        ..Variant::default()
    };
    let mut model = scripted(&[
        "TOOL {\"tool\":\"read_file\",\"file_path\":\"a.txt\"}",
        "heron",
    ]);
    let reports = evaluate(&[task(&[])], &registry(), "base", &[variant], 1, &mut model).await;
    assert!(reports[0].runs[0].passed, "{reports:?}");
    assert_eq!(reports[0].divergences(), 0);
    let system = &model.systems[0];
    for part in [
        "Other prompt",
        "Never use this.",
        "Read before you write.",
        "file_path",
    ] {
        assert!(system.contains(part), "{part} missing in {system}");
    }
}

#[tokio::test]
async fn recording_keeps_what_the_tools_said() {
    let skills = SkillCatalogue::default();
    let (registry, recorded) = record_tools(&{
        let mut registry = ToolRegistry::<()>::new();
        registry.register(Typed(ReadFile));
        registry
    });
    let tool = registry.tool("read_file").expect("read_file");
    tool.run(&ToolContext::new(&skills), json!({"file_path": "a.txt"}))
        .await;
    let calls = locked(&recorded).calls.clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].arguments, json!({"path": "a.txt"}));
    assert_eq!(calls[0].outcome, CallOutcome::Failed);
}

fn report(name: &str, passed: &[bool], steps: u32) -> VariantReport {
    VariantReport {
        name: name.to_owned(),
        runs: passed
            .iter()
            .map(|&passed| Run {
                passed,
                steps,
                tokens: 100,
                ..Run::default()
            })
            .collect(),
    }
}

#[test]
fn a_variant_is_kept_only_when_it_is_not_worse() {
    let base = report("base", &[true, true, false], 10);
    assert!(accept(&base, &report("same", &[true, true, false], 11), 0.1).is_ok());
    assert!(accept(&base, &report("fails", &[true, false, false], 5), 0.1).is_err());
    assert!(accept(&base, &report("slow", &[true, true, true], 12), 0.1).is_err());
    assert!(accept(&base, &report("once", &[true], 1), 0.1).is_err());
    let mut broken = report("broken", &[true, true, true], 10);
    broken.runs[0].error = Some("down".to_owned());
    assert!(accept(&base, &broken, 0.1).is_err());
}

#[test]
fn a_recording_with_a_token_at_the_start_of_a_line_is_refused() {
    let token = format!("ghp_{}", "a1B2".repeat(9));
    let recording = ToolRecording {
        version: RECORDING_VERSION,
        calls: vec![RecordedCall {
            tool: "read_file".to_owned(),
            arguments: serde_json::json!({ "path": "notes.txt" }),
            text: format!("first line\n{token}\n"),
            outcome: CallOutcome::Ok,
            reads: Vec::new(),
            writes: Vec::new(),
            changes: Vec::new(),
        }],
    };
    assert!(matches!(
        recording.to_json(),
        Err(CassetteError::Secret { .. })
    ));
}

#[test]
fn a_password_in_a_recorded_json_file_is_refused() {
    let recording = ToolRecording {
        version: RECORDING_VERSION,
        calls: vec![RecordedCall {
            tool: "read_file".to_owned(),
            arguments: serde_json::json!({ "path": "config.json" }),
            text: "{\"password\": \"hunter2\"}".to_owned(),
            outcome: CallOutcome::Ok,
            reads: Vec::new(),
            writes: Vec::new(),
            changes: Vec::new(),
        }],
    };
    assert!(matches!(
        recording.to_json(),
        Err(CassetteError::Secret { .. })
    ));
}
