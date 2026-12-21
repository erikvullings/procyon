use sendril_agent::{ImagePart, Message, ToolCallRecord, ToolSpec};
use serde_json::json;

use super::*;
use crate::retry::FailureKind;

const TEXT_AND_CALL: &str = include_str!("../../tests/fixtures/gemini/text_and_call.sse");
const MAX_TOKENS: &str = include_str!("../../tests/fixtures/gemini/max_tokens.sse");

fn request(effort: Option<&'static str>) -> LlmProbeRequest {
    LlmProbeRequest {
        url: "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-pro:streamGenerateContent?alt=sse".into(),
        ollama_generation_url: None,
        model: "gemini-2.5-pro".into(),
        api_key: Some("key".into()),
        api_key_header: "x-goog-api-key",
        headers: Default::default(),
        timeout: std::time::Duration::from_secs(30),
        reasoning_switch: crate::ReasoningSwitch::Plain,
        reasoning_effort: effort,
        ollama_think: crate::OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::Gemini,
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
fn the_stream_gives_text_calls_signatures_thoughts_and_usage() {
    let reply = parse_gemini_stream(TEXT_AND_CALL.as_bytes()).unwrap();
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
    assert_eq!(reasoning.text, "Thinking about it.");
    assert_eq!(
        reasoning.provider_payload.unwrap()["signatures"],
        json!(["sig1"])
    );
    assert_eq!(
        reply.usage,
        Some(TokenUsage {
            input: 50,
            output: 16,
            cached: 40
        })
    );
}

#[test]
fn a_length_stop_is_cut_off_and_a_stream_without_finish_is_refused() {
    let reply = parse_gemini_stream(MAX_TOKENS.as_bytes()).unwrap();
    assert!(reply.cut_off);
    assert_eq!(reply.finish, FinishReason::Length);
    let unfinished = TEXT_AND_CALL.lines().take(3).collect::<Vec<_>>().join("\n");
    assert_eq!(
        parse_gemini_stream(unfinished.as_bytes())
            .unwrap_err()
            .error,
        LlmError::MalformedResponse
    );
}

#[test]
fn an_error_chunk_keeps_its_status_so_only_a_busy_server_is_asked_again() {
    let chunk = |status: &str| format!("data: {{\"error\":{{\"status\":\"{status}\"}}}}\n");
    for busy in ["UNAVAILABLE", "RESOURCE_EXHAUSTED", "INTERNAL"] {
        let failure = parse_gemini_stream(chunk(busy).as_bytes()).unwrap_err();
        assert_eq!(failure.kind, FailureKind::Server(None), "{busy}");
    }
    let refused = parse_gemini_stream(chunk("PERMISSION_DENIED").as_bytes()).unwrap_err();
    assert_eq!(refused.error, LlmError::Authentication);
    assert_eq!(refused.kind, FailureKind::Final);
    let invalid = parse_gemini_stream(chunk("INVALID_ARGUMENT").as_bytes()).unwrap_err();
    assert_eq!(invalid.kind, FailureKind::Final);
}

#[test]
fn a_prompt_the_safety_filter_refused_is_its_own_failure() {
    let blocked = "data: {\"promptFeedback\":{\"blockReason\":\"SAFETY\"}}\n";
    let failure = parse_gemini_stream(blocked.as_bytes()).unwrap_err();
    assert_eq!(failure.error, LlmError::PromptBlocked);
    assert_eq!(failure.kind, FailureKind::Final);
}

#[test]
fn two_calls_of_the_same_tool_get_two_ids() {
    let two = concat!(
        "data: {\"candidates\":[{\"content\":{\"parts\":[",
        "{\"functionCall\":{\"name\":\"read_file\",\"args\":{\"path\":\"a\"}}},",
        "{\"functionCall\":{\"name\":\"read_file\",\"args\":{\"path\":\"b\"}}}]},\"finishReason\":\"STOP\"}]}\n",
    );
    let reply = parse_gemini_stream(two.as_bytes()).unwrap();
    assert_eq!(reply.calls.len(), 2);
    assert_ne!(reply.calls[0].id, reply.calls[1].id);
}

#[test]
fn fragments_leave_out_thoughts() {
    let thought = TEXT_AND_CALL.lines().next().unwrap();
    assert_eq!(gemini_fragment(thought), None);
    let answer = TEXT_AND_CALL.lines().nth(2).unwrap();
    assert_eq!(gemini_fragment(answer).as_deref(), Some("Let me look."));
}

#[test]
fn the_body_has_system_tools_config_and_a_thinking_budget() {
    let body = gemini_generation_body(&request(Some("medium")), &generation(vec![]));
    assert_eq!(body["systemInstruction"]["parts"][0]["text"], "You help.");
    assert_eq!(
        body["contents"][0],
        json!({"role": "user", "parts": [{"text": "Look at src."}]})
    );
    assert_eq!(body["generationConfig"]["maxOutputTokens"], 2000);
    assert_eq!(
        body["generationConfig"]["thinkingConfig"]["thinkingBudget"],
        8192
    );
    assert_eq!(
        body["tools"][0]["functionDeclarations"][0]["name"],
        "list_dir"
    );
    let plain = gemini_generation_body(&request(None), &generation(vec![]));
    assert!(plain["generationConfig"].get("thinkingConfig").is_none());
}

#[test]
fn calls_return_with_their_signature_and_results_merge_with_images() {
    let reasoning = Reasoning {
        text: String::new(),
        provider_payload: Some(json!({"protocol": "gemini", "signatures": ["sig1"]})),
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
    let body = gemini_generation_body(&request(None), &generation(followups));
    let contents = body["contents"].as_array().unwrap();
    assert_eq!(contents[1]["role"], "model");
    assert_eq!(contents[1]["parts"][1]["thoughtSignature"], "sig1");
    assert_eq!(
        contents[1]["parts"][1]["functionCall"]["args"],
        json!({"path": "src"})
    );
    assert_eq!(contents[2]["role"], "user");
    assert_eq!(
        contents[2]["parts"][0]["functionResponse"],
        json!({"name": "list_dir", "response": {"result": "a.rs"}})
    );
    assert_eq!(contents[2]["parts"][1]["inlineData"]["data"], "AQID");
}

#[test]
fn a_done_marker_from_a_gateway_is_ignored() {
    let with_marker = format!("{}\ndata: [DONE]\n", TEXT_AND_CALL);
    assert_eq!(
        parse_gemini_stream(with_marker.as_bytes()).unwrap().text,
        parse_gemini_stream(TEXT_AND_CALL.as_bytes()).unwrap().text
    );
}
