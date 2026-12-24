use serde_json::json;

use super::*;
use crate::edit::EditFile;
use crate::message::ToolCallRecord;
use crate::tools::ReadFile;
use crate::{ToolRegistry, Typed};

fn registry(dialect: &str) -> ToolRegistry<()> {
    let mut registry = ToolRegistry::new();
    registry.register(Typed(ReadFile)).register(Typed(EditFile));
    registry.set_dialect(Dialect::named(dialect).expect("built in"));
    registry
}

#[test]
fn every_built_in_dialect_loads() {
    for name in Dialect::BUILT_IN {
        assert_eq!(Dialect::named(name).expect("loads").name, name);
    }
    assert!(Dialect::named("nope").is_none());
}

#[test]
fn the_model_is_told_the_presented_names() {
    let specs = registry("qwen-code").specs();
    let edit = specs.iter().find(|spec| spec.name == "edit").expect("edit");
    assert!(edit.schema["properties"]["old_string"].is_object());
    assert!(edit.schema["properties"]["path"].is_null());
    let required = edit.schema["required"].as_array().expect("required");
    assert!(required.contains(&json!("file_path")), "{required:?}");
    let prompt = registry("qwen-code").prompt_section();
    assert!(
        prompt.contains("- edit:") && !prompt.contains("edit_file"),
        "{prompt}"
    );
    assert!(
        registry("canonical")
            .specs()
            .iter()
            .any(|spec| spec.name == "edit_file")
    );
}

#[test]
fn presented_and_canonical_calls_both_reach_the_canonical_tool() {
    let reply = "TOOL {\"tool\":\"edit\",\"file_path\":\"a\",\"old_string\":\"x\",\"new_string\":\"y\"}\n\
                 TOOL {\"tool\":\"edit_file\",\"path\":\"b\",\"old_text\":\"x\",\"new_text\":\"y\"}";
    let calls = registry("qwen-code").parse(reply, 8);
    assert_eq!(calls.len(), 2);
    for (call, path) in calls.iter().zip(["a", "b"]) {
        assert_eq!(call.name, "edit_file");
        assert_eq!(call.args["path"], path);
        assert_eq!(call.args["old_text"], "x");
    }
    assert!(registry("canonical").parse(reply, 8).len() == 1);
}

#[test]
fn a_name_no_tool_has_stays_unknown() {
    let calls = registry("qwen-code").parse_turn("TOOL {\"tool\":\"replace\"}", 8);
    assert_eq!(calls[0].name, "replace");
    assert_eq!(calls[0].tool.name(), "unknown");
}

#[test]
fn the_history_reads_back_under_the_presented_names() {
    let dialect = Dialect::named("qwen-code").expect("built in");
    let history = [Message::Assistant {
        text: String::new(),
        calls: vec![ToolCallRecord {
            id: "1".to_owned(),
            name: "edit_file".to_owned(),
            arguments: json!({"path": "a", "old_text": "x"}),
        }],
        reasoning: None,
    }];
    let Message::Assistant { calls, .. } = &dialect.present(&history)[0] else {
        panic!("assistant");
    };
    assert_eq!(calls[0].name, "edit");
    assert_eq!(
        calls[0].arguments,
        json!({"file_path": "a", "old_string": "x"})
    );
}
