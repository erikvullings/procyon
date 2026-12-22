use std::sync::Mutex;

use serde_json::json;

use super::*;
use crate::skills::SkillCatalogue;
use crate::tool::AgentTool;

/// Records what the tools ask for and answers like a host that wrote the file.
#[derive(Default)]
struct Recorder {
    calls: Mutex<Vec<String>>,
}

#[async_trait]
impl FileChanges for Recorder {
    async fn edit(&self, _ctx: &ToolContext<'_>, request: EditRequest) -> ToolOutput {
        self.calls.lock().unwrap().push(format!(
            "edit {} {}->{}",
            request.path, request.old_text, request.new_text
        ));
        ToolOutput::new("Edited", "Edited.")
    }

    async fn create(&self, _ctx: &ToolContext<'_>, name: &str, content: &str) -> ToolOutput {
        self.calls
            .lock()
            .unwrap()
            .push(format!("create {name} {content}"));
        ToolOutput::new("Created", "Created.")
    }

    async fn edit_many(
        &self,
        _ctx: &ToolContext<'_>,
        path: &str,
        edits: Vec<EditRequest>,
    ) -> ToolOutput {
        let shown: Vec<String> = edits
            .iter()
            .map(|edit| format!("{}->{}", edit.old_text, edit.new_text))
            .collect();
        self.calls
            .lock()
            .unwrap()
            .push(format!("edit_many {path} {}", shown.join(",")));
        ToolOutput::new("Edited", "Edited.")
    }

    async fn replace(&self, _ctx: &ToolContext<'_>, path: &str, content: &str) -> ToolOutput {
        self.calls
            .lock()
            .unwrap()
            .push(format!("replace {path} {content}"));
        ToolOutput::new("Replaced", "Replaced.")
    }
}

async fn run_tool(
    tool: &dyn AgentTool<()>,
    changes: Option<&dyn FileChanges>,
    args: serde_json::Value,
) -> ToolOutput {
    let skills = SkillCatalogue::default();
    let ctx = ToolContext {
        changes,
        ..ToolContext::new(&skills)
    };
    match tool.run(&ctx, args).await {
        ToolOutcome::Output(output) => output,
        ToolOutcome::Interrupt(()) => panic!("file tools do not interrupt"),
    }
}

#[tokio::test]
async fn write_file_passes_folders_and_overwrites_only_when_asked() {
    let recorder = Recorder::default();
    run_write(
        Some(&recorder),
        json!({"path": "src/new.rs", "content": "x"}),
    )
    .await;
    run_write(
        Some(&recorder),
        json!({"path": "src/lib.rs", "content": "y", "overwrite": true}),
    )
    .await;
    assert_eq!(
        *recorder.calls.lock().unwrap(),
        ["create src/new.rs x", "replace src/lib.rs y"]
    );
}

#[tokio::test]
async fn multi_edit_hands_all_edits_to_the_host_at_once() {
    let recorder = Recorder::default();
    let output = run_tool(
        &Typed(MultiEdit),
        Some(&recorder),
        json!({"file_path": "a.rs", "edits": [
            {"old_text": "a", "new_text": "b"},
            {"old_text": "c", "new_text": "d", "replace_all": true}
        ]}),
    )
    .await;
    assert_eq!(output.text, "Edited.");
    assert_eq!(
        *recorder.calls.lock().unwrap(),
        ["edit_many a.rs a->b,c->d"]
    );
}

#[tokio::test]
async fn multi_edit_refuses_empty_lists_blank_old_text_and_secret_files() {
    let recorder = Recorder::default();
    let none = run_tool(
        &Typed(MultiEdit),
        Some(&recorder),
        json!({"path": "a.rs", "edits": []}),
    )
    .await;
    assert!(none.text.contains("between 1 and"), "{}", none.text);
    let blank = run_tool(
        &Typed(MultiEdit),
        Some(&recorder),
        json!({"path": "a.rs", "edits": [{"old_text": "a", "new_text": "b"}, {"old_text": "", "new_text": "c"}]}),
    )
    .await;
    assert!(
        blank.text.contains("edit 2: old_text must not be empty"),
        "{}",
        blank.text
    );
    let secret = run_tool(
        &Typed(MultiEdit),
        Some(&recorder),
        json!({"path": ".env", "edits": [{"old_text": "a", "new_text": "b"}]}),
    )
    .await;
    assert!(secret.text.contains("may hold secrets"), "{}", secret.text);
    assert!(recorder.calls.lock().unwrap().is_empty());
}

#[test]
fn edits_apply_in_order_and_all_or_none() {
    let edit = |old: &str, new: &str| EditRequest {
        path: "a".to_owned(),
        old_text: old.to_owned(),
        new_text: new.to_owned(),
        replace_all: false,
    };
    let (text, _) =
        crate::edit::apply_edits("one two", &[edit("one", "1"), edit("1 two", "1 2")]).unwrap();
    assert_eq!(text, "1 2");
    let error =
        crate::edit::apply_edits("one two", &[edit("one", "1"), edit("three", "3")]).unwrap_err();
    assert!(
        error.starts_with("edit 2 of 2: the text to replace was not found"),
        "{error}"
    );
}

async fn run_write(changes: Option<&dyn FileChanges>, args: serde_json::Value) -> ToolOutput {
    let skills = SkillCatalogue::default();
    let ctx = ToolContext {
        changes,
        ..ToolContext::new(&skills)
    };
    match AgentTool::<()>::run(&Typed(WriteFile), &ctx, args).await {
        ToolOutcome::Output(output) => output,
        ToolOutcome::Interrupt(()) => panic!("write_file does not interrupt"),
    }
}

#[tokio::test]
async fn write_file_hands_a_trimmed_name_to_the_host() {
    let recorder = Recorder::default();
    let output = run_write(Some(&recorder), json!({"path": " ./a.md ", "content": "x"})).await;
    assert_eq!(output.text, "Created.");
    assert_eq!(*recorder.calls.lock().unwrap(), ["create a.md x"]);
}

#[tokio::test]
async fn write_file_needs_a_name_and_a_host_that_allows_changes() {
    let recorder = Recorder::default();
    let empty = run_write(Some(&recorder), json!({"path": "  ", "content": "x"})).await;
    assert!(empty.text.contains("path must not be empty"));
    assert!(recorder.calls.lock().unwrap().is_empty());
    let off = run_write(None, json!({"path": "a.md", "content": "x"})).await;
    assert!(off.text.contains("changing files is turned off"));
}

#[test]
fn writing_tools_are_added_together() {
    let mut registry = ToolRegistry::<()>::new();
    register_file_changes(&mut registry, true);
    assert!(registry.contains("write_file") && registry.contains("edit_file"));
    assert!(registry.contains("multi_edit"));
    assert!(registry.prompt_section().contains("- write_file:"));
}

#[test]
fn hidden_writing_tools_are_not_described_but_still_understood() {
    let mut registry = ToolRegistry::<()>::new();
    register_file_changes(&mut registry, false);
    assert!(registry.contains("write_file") && registry.contains("edit_file"));
    assert!(registry.prompt_section().is_empty());
    assert!(registry.specs().is_empty());
    let calls = registry.parse(
        r#"TOOL {"tool":"write_file","path":"a.md","content":"x"}"#,
        4,
    );
    assert_eq!(calls.len(), 1, "the call is still understood");
}

#[tokio::test]
async fn the_file_operations_are_offered_only_when_allowed_and_say_what_a_host_cannot() {
    let mut registry = ToolRegistry::<()>::new();
    register_file_ops(&mut registry, false);
    assert!(registry.contains("move_file"));
    assert!(!registry.prompt_section().contains("move_file"));
    register_file_ops(&mut registry, true);
    let section = registry.prompt_section();
    for name in ["move_file", "copy_file", "delete_file"] {
        assert!(section.contains(name), "{section}");
    }

    let skills = crate::SkillCatalogue::default();
    let ctx = ToolContext::new(&skills);
    let moved = crate::Typed(MoveFile);
    let outcome: ToolOutcome<()> = crate::AgentTool::run(
        &moved,
        &ctx,
        serde_json::json!({"source": "a", "destination": "b"}),
    )
    .await;
    let ToolOutcome::Output(output) = outcome else {
        panic!("no interrupt");
    };
    assert!(output.text.contains("turned off"), "{}", output.text);
}
