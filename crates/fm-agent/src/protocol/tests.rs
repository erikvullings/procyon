use serde_json::json;

use super::*;

fn known(name: &str) -> bool {
    matches!(name, "echo" | "read_file")
}

fn calls(reply: &str) -> Vec<RawCall> {
    parse_calls(reply, &known, 8, false)
}

fn one(reply: &str) -> RawCall {
    let mut found = calls(reply);
    assert_eq!(found.len(), 1, "{reply}: {found:?}");
    found.remove(0)
}

#[test]
fn tool_lines_in_both_object_forms_are_calls_in_order() {
    let found = calls(
        "Let me look.\nTOOL {\"tool\":\"echo\",\"text\":\"a\"}\nTOOL {\"name\":\"read_file\",\
         \"arguments\":{\"path\":\"x\"}}",
    );
    assert_eq!(
        found,
        vec![
            RawCall {
                id: None,
                name: "echo".into(),
                args: json!({"text": "a"}),
                repaired_json: false,
            },
            RawCall {
                id: None,
                name: "read_file".into(),
                args: json!({"path": "x"}),
                repaired_json: false,
            },
        ]
    );
}

#[test]
fn tool_lines_stop_at_the_limit_and_skip_unknown_tools() {
    let reply = (0..12)
        .map(|n| format!("TOOL {{\"tool\":\"echo\",\"text\":\"{n}\"}}"))
        .chain(["TOOL {\"tool\":\"rm\",\"path\":\"/\"}".to_owned()])
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(parse_calls(&reply, &known, 8, false).len(), 8);
    assert!(calls("TOOL {\"tool\":\"rm\",\"path\":\"/\"}").is_empty());
    assert!(calls("TOOLS are nice {\"tool\":\"echo\"} indeed").is_empty());
}

#[test]
fn an_argument_called_tool_or_name_survives_the_name_and_arguments_form() {
    let line = tool_call_line(None, "echo", &json!({"tool": "hammer", "name": "x"}));
    assert_eq!(
        one(&line).args,
        json!({"tool": "hammer", "name": "x"}),
        "{line}"
    );
}

#[test]
fn a_native_call_id_is_kept_and_an_id_argument_of_the_tool_form_stays_an_argument() {
    let line = tool_call_line(Some("call_7"), "echo", &json!({"text": "x"}));
    let object: serde_json::Value = serde_json::from_str(&line[5..]).unwrap();
    assert_eq!(
        object,
        json!({"id": "call_7", "name": "echo", "arguments": {"text": "x"}})
    );
    let call = one(&line);
    assert_eq!(call.id.as_deref(), Some("call_7"));
    assert_eq!(call.args, json!({"text": "x"}));
    let call = one(r#"TOOL {"tool":"echo","id":"42"}"#);
    assert_eq!(call.id, None);
    assert_eq!(call.args, json!({"id": "42"}));
}

#[test]
fn arguments_sent_as_a_json_string_are_decoded() {
    let call = one(r#"{"name":"echo","arguments":"{\"text\":\"hi\"}"}"#);
    assert_eq!(call.args, json!({"text": "hi"}));
}

#[test]
fn tags_fences_and_pretty_printed_objects_on_their_own_line_are_calls() {
    for reply in [
        "<tool_call>{\"name\":\"echo\",\"arguments\":{\"text\":\"x\"}}</tool_call>",
        "```json\n{\"name\":\"echo\",\"arguments\":{\"text\":\"x\"}}\n```",
        "I will look.\n{\n  \"tool\": \"echo\",\n  \"text\": \"x\"\n}",
        "<tool_call>```json {\"tool\":\"echo\",\"text\":\"x\"}```",
        "Let me look: {\"tool\":\"echo\",\"text\":\"x\"}",
    ] {
        assert_eq!(one(reply).name, "echo", "{reply}");
    }
}

#[test]
fn an_example_call_inside_a_sentence_is_not_run() {
    for reply in [
        "You can write {\"tool\":\"echo\",\"text\":\"x\"} to repeat text, as the docs say.",
        "Use `{\"tool\":\"read_file\",\"path\":\"a\"}` and then stop.",
        "The function is `call:echo{text:\"x\"}` in Gemma's syntax.",
    ] {
        assert!(calls(reply).is_empty(), "{reply}");
    }
}

#[test]
fn code_in_an_answer_is_not_a_call() {
    let reply = "Here is the fix:\n```rust\nfn main() {\n    let name = \"x\";\n}\n```";
    assert!(calls(reply).is_empty());
}

#[test]
fn a_models_own_tag_syntax_with_bare_keys_is_a_call() {
    for reply in [
        r#"<|tool_call>call:echo{text:"hi",times:2}<tool_call|>"#,
        r#"<|tool_call>call:echo{text:<|"|>hi<|"|>,times:2}<tool_call|>"#,
    ] {
        assert_eq!(
            one(reply).args,
            json!({"text": "hi", "times": 2}),
            "{reply}"
        );
    }
    assert!(calls("<|tool_call>call:rm{path:\"/\"}<tool_call|>").is_empty());
}

#[test]
fn braces_inside_strings_do_not_end_the_object() {
    assert_eq!(
        balanced_object(r#"{"a":"}{","b":{"c":1}} tail"#),
        Some(r#"{"a":"}{","b":{"c":1}}"#)
    );
    assert_eq!(balanced_object("{unclosed"), None);
    assert_eq!(balanced_object("x{}"), None);
}

#[test]
fn a_call_garbled_after_a_call_tag_is_still_run() {
    let reply = "<|tool_call>_call {\"tool\":\"read_file\",\"path\":\".\"} mission_completed: I will first list.";
    let call = one(reply);
    assert_eq!(call.name, "read_file");
    assert_eq!(call.args, serde_json::json!({ "path": "." }));
    // Without the tag, an object in a sentence is still not a call.
    assert!(calls("I could run _call {\"tool\":\"read_file\",\"path\":\".\"} now.").is_empty());
}

#[test]
fn only_a_call_whose_json_needed_repair_says_so() {
    assert!(!one(r#"TOOL {"tool":"echo","text":"a"}"#).repaired_json);
    assert!(one("TOOL {'tool':'echo','text':'a',}").repaired_json);
    assert!(!one(r#"TOOL {"name":"echo","arguments":"{\"text\":\"a\"}"}"#).repaired_json);
    assert!(one(r#"TOOL {"name":"echo","arguments":"{text:'a',}"}"#).repaired_json);
}

#[test]
fn a_native_call_with_broken_json_is_flagged_by_the_parser_not_by_a_marker() {
    let line = native_tool_call_line(Some("c1"), "echo", "{text:'a',}");
    // The line holds what the endpoint sent and nothing extra, so history and prompts stay clean.
    let body: serde_json::Value =
        serde_json::from_str(line.strip_prefix("TOOL ").unwrap()).unwrap();
    assert_eq!(
        body,
        json!({"id": "c1", "name": "echo", "arguments": "{text:'a',}"})
    );
    assert!(!line.contains("repaired"));
    let call = one(&line);
    assert_eq!(call.args, json!({"text": "a"}));
    assert!(call.repaired_json, "{line}");
    let clean = one(&native_tool_call_line(None, "echo", r#"{"text":"a"}"#));
    assert!(!clean.repaired_json);
    // Unrepairable text stays a string for the tool's validator, unmarked.
    let broken = one(&native_tool_call_line(None, "echo", "not json"));
    assert_eq!(broken.args, json!("not json"));
    assert!(!broken.repaired_json);
}
