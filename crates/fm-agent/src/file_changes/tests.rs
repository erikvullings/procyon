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
