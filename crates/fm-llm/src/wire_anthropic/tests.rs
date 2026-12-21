use sendril_agent::{ImagePart, Message, ToolCallRecord, ToolSpec};
use serde_json::json;

use super::*;
use crate::retry::FailureKind;

const TEXT_AND_TOOL: &str = include_str!("../../tests/fixtures/anthropic/text_and_tool.sse");
const CUT_OFF: &str = include_str!("../../tests/fixtures/anthropic/cut_off.sse");

fn request(effort: Option<&'static str>) -> LlmProbeRequest {
    LlmProbeRequest {
        url: "https://api.anthropic.com/v1/messages".into(),
        ollama_generation_url: None,
        model: "claude-sonnet-5-5".into(),
        api_key: Some("sk-ant-test".into()),
        api_key_header: "x-api-key",
        headers: Default::default(),
        timeout: std::time::Duration::from_secs(30),
        reasoning_switch: crate::ReasoningSwitch::Plain,
        reasoning_effort: effort,
        ollama_think: crate::OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::AnthropicMessages,
    }
}

fn generation(followups: Vec<Message>) -> LlmChatGeneration {
    LlmChatGeneration {
        tools: vec![
            ToolSpec {
                name: "read_file".into(),
                description: "Reads".into(),
                schema: json!({"type": "object"}),
            },
            ToolSpec {
                name: "list_dir".into(),
                description: "Lists".into(),
                schema: json!({"type": "object"}),
            },
        ],
        system_prompt: "You help.".into(),
        user_prompt: "Look at src.".into(),
        followups,
        images: vec![],
        maximum_tokens: None,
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
fn the_stream_gives_text_calls_thinking_with_its_signature_and_usage() {
    let reply = parse_anthropic_stream(TEXT_AND_TOOL.as_bytes()).unwrap();
    assert_eq!(reply.text, "Let me look.");
    assert_eq!(reply.finish, FinishReason::ToolCalls);
    assert_eq!(
        reply.calls,
        vec![NativeCall {
            id: "toolu_01".into(),
            name: "list_dir".into(),
            arguments: r#"{"path":"src"}"#.into()
        }]
    );
    assert!(reply.reasoning_seen && !reply.cut_off);
    let reasoning = reply.reasoning.unwrap();
    assert_eq!(reasoning.text, "I should list the folder.");
    assert_eq!(
        reasoning.provider_payload.unwrap()["blocks"][0],
        json!({"type": "thinking", "thinking": "I should list the folder.", "signature": "EqQBCg=="})
    );
    // Input counts what was read from and written to the cache too.
    assert_eq!(
        reply.usage,
        Some(TokenUsage {
            input: 2125,
            output: 42,
            cached: 2000
        })
    );
}

#[test]
fn a_reply_that_stops_at_max_tokens_is_cut_off_and_a_broken_stream_is_refused() {
    let reply = parse_anthropic_stream(CUT_OFF.as_bytes()).unwrap();
    assert!(reply.cut_off);
    assert_eq!(reply.finish, FinishReason::Length);
    assert_eq!(reply.text, "A long ans");
    // No message_stop: the stream broke.
    let broken = CUT_OFF.replace(
        "event: message_stop\ndata: {\"type\":\"message_stop\"}\n",
        "",
    );
    assert_eq!(
        parse_anthropic_stream(broken.as_bytes()).unwrap_err().error,
        LlmError::MalformedResponse
    );
    assert_eq!(
        parse_anthropic_stream(b"data: nope").unwrap_err().error,
        LlmError::MalformedResponse
    );
}

fn error_event(kind: &str) -> String {
    format!("data: {{\"type\":\"error\",\"error\":{{\"type\":\"{kind}\"}}}}\n")
}

#[test]
fn an_error_event_keeps_its_cause_so_a_busy_server_is_asked_again_and_a_refusal_is_not() {
    for busy in ["overloaded_error", "rate_limit_error", "api_error"] {
        let failure = parse_anthropic_stream(error_event(busy).as_bytes()).unwrap_err();
        assert_eq!(failure.error, LlmError::Transport, "{busy}");
        assert_eq!(failure.kind, FailureKind::Server(None), "{busy}");
    }
    for (kind, error) in [
        ("authentication_error", LlmError::Authentication),
        ("permission_error", LlmError::Authentication),
        ("not_found_error", LlmError::ModelUnavailable),
        ("invalid_request_error", LlmError::Transport),
    ] {
        let failure = parse_anthropic_stream(error_event(kind).as_bytes()).unwrap_err();
        assert_eq!(failure.error, error, "{kind}");
        assert_eq!(failure.kind, FailureKind::Final, "{kind}");
    }
}

#[test]
fn a_tool_call_cut_off_in_the_middle_never_reaches_a_tool() {
    let cut = concat!(
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":5}}}\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"t1\",\"name\":\"read_file\"}}\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"path\\\":\\\"a\"}}\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"},\"usage\":{\"output_tokens\":9}}\n",
        "data: {\"type\":\"message_stop\"}\n",
    );
    let reply = parse_anthropic_stream(cut.as_bytes()).unwrap();
    assert!(reply.cut_off);
    assert!(reply.calls.is_empty(), "{:?}", reply.calls);
}

#[test]
fn fragments_are_shown_as_they_stream() {
    let line = r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Hi"}}"#;
    assert_eq!(anthropic_fragment(line).as_deref(), Some("Hi"));
    let thinking = r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#;
    assert_eq!(anthropic_fragment(thinking), None);
    assert_eq!(anthropic_fragment("event: ping"), None);
}

#[test]
fn the_body_has_cache_breakpoints_a_required_max_tokens_and_the_tools() {
    let body = anthropic_generation_body(&request(None), &generation(vec![]));
    assert_eq!(body["model"], "claude-sonnet-5-5");
    assert_eq!(body["stream"], true);
    assert_eq!(body["max_tokens"], 16_384);
    assert_eq!(body["temperature"], 0.5);
    assert!(body.get("thinking").is_none());
    assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
    // Only the last tool carries the breakpoint.
    assert!(body["tools"][0].get("cache_control").is_none());
    assert_eq!(body["tools"][1]["cache_control"]["type"], "ephemeral");
    assert_eq!(body["tools"][1]["input_schema"], json!({"type": "object"}));
    assert_eq!(
        body["messages"][0],
        json!({"role": "user", "content": [{"type": "text", "text": "Look at src."}]})
    );
}

#[test]
fn thinking_sets_a_budget_drops_the_temperature_and_leaves_room_for_the_answer() {
    let body = anthropic_generation_body(&request(Some("high")), &generation(vec![]));
    assert_eq!(
        body["thinking"],
        json!({"type": "enabled", "budget_tokens": 16384})
    );
    assert!(body.get("temperature").is_none());
    assert_eq!(body["max_tokens"], 16384 + 4096);
    let low = anthropic_generation_body(&request(Some("low")), &generation(vec![]));
    assert_eq!(low["thinking"]["budget_tokens"], 2048);
    let unknown = anthropic_generation_body(&request(Some("none")), &generation(vec![]));
    assert!(unknown.get("thinking").is_none());
}

#[test]
fn a_turn_with_calls_replays_thinking_and_merges_results_with_what_follows() {
    let reasoning = Reasoning {
        text: "hm".into(),
        provider_payload: Some(json!({"protocol": "anthropic", "blocks": [
            {"type": "thinking", "thinking": "hm", "signature": "sig"}]})),
    };
    let followups = vec![
        Message::Assistant {
            text: "Looking.\nTOOL {\"id\":\"t1\",\"name\":\"list_dir\",\"arguments\":{\"path\":\"src\"}}".into(),
            calls: vec![call("t1"), call("t2")],
            reasoning: Some(reasoning),
        },
        Message::result(&call("t1"), "a.rs").with_images(vec![ImagePart {
            media_type: "image/png".into(),
            data: vec![1, 2, 3],
        }]),
        Message::result(&call("t2"), "b.rs"),
        Message::Note("Keep going.".into()),
    ];
    let body = anthropic_generation_body(&request(Some("medium")), &generation(followups));
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(
        messages.len(),
        3,
        "user, assistant, one merged user message"
    );
    let assistant = &messages[1]["content"];
    assert_eq!(assistant[0]["type"], "thinking");
    assert_eq!(assistant[0]["signature"], "sig");
    assert_eq!(assistant[1], json!({"type": "text", "text": "Looking."}));
    assert_eq!(assistant[2]["type"], "tool_use");
    assert_eq!(assistant[2]["input"], json!({"path": "src"}));
    assert_eq!(assistant[3]["id"], "t2");
    let results = &messages[2]["content"];
    assert_eq!(results[0]["type"], "tool_result");
    assert_eq!(results[0]["tool_use_id"], "t1");
    assert_eq!(results[0]["content"][1]["source"]["data"], "AQID");
    assert_eq!(results[1]["content"], "b.rs");
    assert_eq!(results[2], json!({"type": "text", "text": "Keep going."}));
}

#[test]
fn thinking_from_another_protocol_is_not_replayed_and_the_summary_is_cached() {
    let foreign = Reasoning {
        text: "x".into(),
        provider_payload: Some(json!({"field": "reasoning_content"})),
    };
    let followups = vec![
        Message::Note(format!(
            "{} we did things",
            sendril_agent::compact::COMPACTED_INTRO
        )),
        Message::Assistant {
            text: "ok".into(),
            calls: vec![],
            reasoning: Some(foreign),
        },
        Message::User("next".into()),
    ];
    let body = anthropic_generation_body(&request(None), &generation(followups));
    let messages = body["messages"].as_array().unwrap();
    // The first user message and the summary note are one message; the cache mark is on its end.
    assert_eq!(
        messages[0]["content"][1]["cache_control"]["type"],
        "ephemeral"
    );
    assert_eq!(
        messages[1]["content"],
        json!([{"type": "text", "text": "ok"}])
    );
}

#[tokio::test]
async fn the_transport_posts_to_the_endpoint_with_its_headers_and_streams_the_reply() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use crate::{LlmProbeTransport as _, ReqwestLlmProbeTransport};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/messages", listener.local_addr().unwrap());
    let captured = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let sink = std::sync::Arc::clone(&captured);
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut received = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            let read = socket.read(&mut buffer).await.unwrap();
            received.extend_from_slice(&buffer[..read]);
            let text = String::from_utf8_lossy(&received).to_string();
            if let Some(end) = text.find("\r\n\r\n") {
                let length: usize = text[..end]
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse().unwrap())
                    })
                    .unwrap_or(0);
                if received.len() >= end + 4 + length {
                    break;
                }
            }
            if read == 0 {
                break;
            }
        }
        *sink.lock().unwrap() = String::from_utf8_lossy(&received).to_string();
        let reply = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{TEXT_AND_TOOL}",
            TEXT_AND_TOOL.len()
        );
        socket.write_all(reply.as_bytes()).await.unwrap();
        socket.shutdown().await.unwrap();
    });
    let mut probe = request(None);
    probe.url = url;
    let mut shown = String::new();
    let outcome = ReqwestLlmProbeTransport::new()
        .generate_chat_streamed(
            &probe,
            &generation(vec![]),
            &tokio_util::sync::CancellationToken::new(),
            &mut |fragment: &str| shown.push_str(fragment),
        )
        .await
        .unwrap();
    assert_eq!(shown, "Let me look.");
    let ChatOutcome::Generated {
        text, calls, usage, ..
    } = outcome
    else {
        panic!("expected a reply");
    };
    assert_eq!(text, "Let me look.");
    assert_eq!(calls[0].name, "list_dir");
    assert_eq!(usage.unwrap().cached, 2000);
    let sent = captured.lock().unwrap().to_ascii_lowercase();
    assert!(sent.starts_with("post /v1/messages"), "{sent}");
    assert!(sent.contains("x-api-key: sk-ant-test"), "{sent}");
    assert!(sent.contains("anthropic-version: 2023-06-01"), "{sent}");
}

#[test]
fn a_done_marker_from_a_gateway_is_ignored() {
    let with_marker = format!("{}\ndata: [DONE]\n", TEXT_AND_TOOL);
    assert_eq!(
        parse_anthropic_stream(with_marker.as_bytes()).unwrap().text,
        parse_anthropic_stream(TEXT_AND_TOOL.as_bytes())
            .unwrap()
            .text
    );
}
