use serde::Deserialize;

use super::*;

#[derive(Deserialize, JsonSchema)]
#[allow(dead_code)]
struct Plan {
    /// The query.
    query: String,
}

#[test]
fn a_bare_object_and_a_fenced_one_are_read() {
    assert_eq!(
        extract_json_object(" {\"query\": \"a\"} "),
        Some(serde_json::json!({"query": "a"}))
    );
    assert_eq!(
        extract_json_object("Here you go:\n```json\n{\"query\": \"b\"}\n```\nDone."),
        Some(serde_json::json!({"query": "b"}))
    );
    assert_eq!(
        extract_json_object("```\n{\"query\": \"c\"}\n```"),
        Some(serde_json::json!({"query": "c"}))
    );
}

#[test]
fn prose_and_non_objects_are_not_answers() {
    assert_eq!(extract_json_object("The query is a."), None);
    assert_eq!(extract_json_object("```json\n[1, 2]\n```"), None);
    assert_eq!(extract_json_object("{not json}"), None);
}

#[test]
fn a_taken_name_is_an_error_and_the_host_can_pick_another() {
    let mut registry = ToolRegistry::<()>::new();
    let first = registry.register_output::<Plan>().unwrap();
    assert_eq!(first.name(), "final_answer");
    // Nothing is renamed behind the host's back.
    assert_eq!(
        registry.register_output::<Plan>().err(),
        Some(OutputNameTaken)
    );
    let second = registry.register_output_as::<Plan>("finish").unwrap();
    assert_eq!(second.name(), "finish");
    assert!(registry.contains("final_answer") && registry.contains("finish"));
}

#[test]
fn the_prompt_names_the_tool_and_the_schema() {
    let mut registry = ToolRegistry::<()>::new();
    let handle = registry.register_output::<Plan>().unwrap();
    let prompt = handle.prompt();
    assert!(prompt.contains("final_answer"));
    assert!(prompt.contains("\"query\""));
    assert!(registry.prompt_section().contains("- final_answer:"));
}
