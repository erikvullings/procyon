use sendril_agent::{ImagePart, ToolCallRecord, ToolSpec};

use super::*;
use crate::retry::FailureKind;

const REASONING_AND_CALL: &str =
    include_str!("../../tests/fixtures/responses/reasoning_and_call.sse");
const INCOMPLETE: &str = include_str!("../../tests/fixtures/responses/incomplete.sse");

fn request(effort: Option<&'static str>) -> LlmProbeRequest {
    LlmProbeRequest {
        url: "https://api.openai.com/v1/responses".into(),
        ollama_generation_url: None,
        model: "gpt-5".into(),
        api_key: Some("Bearer sk-test".into()),
        api_key_header: "authorization",
        headers: Default::default(),
        timeout: std::time::Duration::from_secs(30),
        reasoning_switch: crate::ReasoningSwitch::Plain,
        reasoning_effort: effort,
        ollama_think: crate::OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::OpenAiResponses,
    }
}

fn generation(followups: Vec<Message>) -> LlmChatGeneration {
    LlmChatGeneration {
        tools: vec![ToolSpec {
            name: "list_dir".into(),
            description: "Lists".into(),
            schema: json!({"type": "object"}),
        }],
        system_prompt: "You help.".into(),
        user_prompt: "Look at src.".into(),
        followups,
        images: vec![],
        maximum_tokens: Some(2000),
        context_window: None,
        temperature: Some(0.5),
        reply: ReplyFormat::Text,
        thinking: crate::ThinkingRequest::Background,
    }
}

fn call(id: &str) -> ToolCallRecord {
    ToolCallRecord {
        id: id.into(),
        name: "list_dir".into(),
        arguments: json!({"path": "src"}),
    }
}

#[test]
fn the_stream_gives_text_calls_encrypted_reasoning_and_usage() {
    let reply = parse_responses_stream(REASONING_AND_CALL.as_bytes()).unwrap();
    assert_eq!(reply.text, "Let me look.");
    assert_eq!(reply.finish, FinishReason::ToolCalls);
    assert_eq!(
        reply.calls,
        vec![NativeCall {
            id: "call_1".into(),
            name: "list_dir".into(),
            arguments: r#"{"path":"src"}"#.into()
        }]
    );
    let reasoning = reply.reasoning.unwrap();
    assert_eq!(reasoning.text, "Need the folder.");
    assert_eq!(
        reasoning.provider_payload.unwrap()["items"][0]["encrypted_content"],
        "gAAAA"
    );
    assert_eq!(
        reply.usage,
        Some(TokenUsage {
            input: 120,
            output: 30,
            cached: 100
        })
    );
}

#[test]
fn an_incomplete_response_is_cut_off_and_a_stream_without_an_end_is_refused() {
    let reply = parse_responses_stream(INCOMPLETE.as_bytes()).unwrap();
    assert!(reply.cut_off);
    assert_eq!(reply.finish, FinishReason::Length);
    assert_eq!(reply.text, "A long");
    let unfinished = INCOMPLETE.lines().take(3).collect::<Vec<_>>().join("\n");
    assert_eq!(
        parse_responses_stream(unfinished.as_bytes())
            .unwrap_err()
            .error,
        LlmError::MalformedResponse
    );
}

#[test]
fn a_failed_response_keeps_its_code_so_only_a_busy_server_is_asked_again() {
    let failed = |code: &str| {
        format!(
            "data: {{\"type\":\"response.failed\",\"response\":{{\"error\":{{\"code\":\"{code}\"}}}}}}\n"
        )
    };
    for busy in ["server_error", "rate_limit_exceeded", "overloaded"] {
        let failure = parse_responses_stream(failed(busy).as_bytes()).unwrap_err();
        assert_eq!(failure.kind, FailureKind::Server(None), "{busy}");
    }
    // A spent quota is billing, not a busy moment.
    for code in ["insufficient_quota", "invalid_prompt"] {
        let failure = parse_responses_stream(failed(code).as_bytes()).unwrap_err();
        assert_eq!(failure.kind, FailureKind::Final, "{code}");
    }
    let error = "data: {\"type\":\"error\",\"code\":\"model_not_found\"}\n";
    assert_eq!(
        parse_responses_stream(error.as_bytes()).unwrap_err().error,
        LlmError::ModelUnavailable
    );
}

#[test]
fn a_function_call_in_an_incomplete_response_never_reaches_a_tool() {
    let cut = concat!(
        "data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"function_call\",\"call_id\":\"c1\",\"name\":\"read_file\",\"arguments\":\"{\\\"pa\"}}\n",
        "data: {\"type\":\"response.incomplete\",\"response\":{\"incomplete_details\":{\"reason\":\"max_output_tokens\"}}}\n",
    );
    let reply = parse_responses_stream(cut.as_bytes()).unwrap();
    assert!(reply.cut_off);
    assert!(reply.calls.is_empty());
}

#[test]
fn fragments_stream_for_display() {
    let line = r#"data: {"type":"response.output_text.delta","delta":"Hi"}"#;
    assert_eq!(responses_fragment(line).as_deref(), Some("Hi"));
    assert_eq!(
        responses_fragment("data: {\"type\":\"response.created\"}"),
        None
    );
}

#[test]
fn the_body_is_stateless_and_asks_for_encrypted_reasoning_when_thinking() {
    let plain = responses_generation_body(&request(None), &generation(vec![]));
    assert_eq!(plain["instructions"], "You help.");
    assert_eq!(plain["store"], false);
    assert_eq!(plain["max_output_tokens"], 2000);
    assert_eq!(plain["temperature"], 0.5);
    assert!(plain.get("reasoning").is_none());
    assert_eq!(
        plain["tools"][0],
        json!({"type": "function", "name": "list_dir",
        "description": "Lists", "parameters": {"type": "object"}})
    );
    assert_eq!(
        plain["input"][0]["content"][0],
        json!({"type": "input_text", "text": "Look at src."})
    );
    let thinking = responses_generation_body(&request(Some("high")), &generation(vec![]));
    assert_eq!(thinking["reasoning"]["effort"], "high");
    assert_eq!(thinking["include"], json!(["reasoning.encrypted_content"]));
    assert!(thinking.get("temperature").is_none());
}

#[test]
fn a_turn_replays_reasoning_items_calls_and_results() {
    let reasoning = Reasoning {
        text: "n".into(),
        provider_payload: Some(json!({"protocol": "openai_responses", "items": [
            {"id": "rs_1", "type": "reasoning", "summary": [], "encrypted_content": "gAAAA"}]})),
    };
    let followups = vec![
        Message::Assistant {
            text: "Looking.".into(),
            calls: vec![call("c1")],
            reasoning: Some(reasoning),
        },
        Message::result(&call("c1"), "a.rs").with_images(vec![ImagePart {
            media_type: "image/png".into(),
            data: vec![1, 2, 3],
        }]),
    ];
    let body = responses_generation_body(&request(Some("low")), &generation(followups));
    let input = body["input"].as_array().unwrap();
    assert_eq!(input[1]["type"], "reasoning");
    assert_eq!(input[1]["encrypted_content"], "gAAAA");
    assert_eq!(
        input[2],
        json!({"role": "assistant", "content": [{"type": "output_text", "text": "Looking."}]})
    );
    assert_eq!(
        input[3],
        json!({"type": "function_call", "call_id": "c1", "name": "list_dir",
        "arguments": "{\"path\":\"src\"}"})
    );
    assert_eq!(
        input[4],
        json!({"type": "function_call_output", "call_id": "c1", "output": "a.rs"})
    );
    assert_eq!(
        input[5]["content"][1]["image_url"],
        "data:image/png;base64,AQID"
    );
}

#[test]
fn reasoning_of_another_protocol_is_not_replayed() {
    let foreign = Reasoning {
        text: "x".into(),
        provider_payload: Some(json!({"protocol": "anthropic", "blocks": [{"type": "thinking"}]})),
    };
    let followups = vec![Message::Assistant {
        text: "ok".into(),
        calls: vec![],
        reasoning: Some(foreign),
    }];
    let body = responses_generation_body(&request(None), &generation(followups));
    assert_eq!(body["input"].as_array().unwrap().len(), 2);
}

#[test]
fn a_done_marker_from_a_gateway_is_ignored() {
    let with_marker = format!("{}\ndata: [DONE]\n", REASONING_AND_CALL);
    assert_eq!(
        parse_responses_stream(with_marker.as_bytes()).unwrap().text,
        parse_responses_stream(REASONING_AND_CALL.as_bytes())
            .unwrap()
            .text
    );
}
