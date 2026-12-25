//! Wire-format, streaming and transport tests (moved from `fm-application`'s `llm_profiles`).

use std::collections::BTreeMap;
use std::time::Duration;

use sendril_agent::{Message, ToolSpec};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::wire::*;
use crate::*;

#[test]
fn local_servers_are_asked_to_skip_thinking_only_when_enabled() {
    let request = LlmProbeRequest {
        url: "http://localhost:8000/v1/chat/completions".into(),
        ollama_generation_url: None,
        model: "m".into(),
        api_key: None,
        api_key_header: "authorization",
        headers: BTreeMap::new(),
        timeout: Duration::from_secs(30),
        reasoning_switch: ReasoningSwitch::Both,
        reasoning_effort: None,
        ollama_think: OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::default(),
    };
    let generation = LlmChatGeneration {
        followups: Vec::new(),
        tools: Vec::new(),
        system_prompt: "s".into(),
        user_prompt: "u".into(),
        images: Vec::new(),
        maximum_tokens: Some(10),
        context_window: None,
        temperature: Some(0.0),
        reply: ReplyFormat::Text,
        thinking: crate::ThinkingRequest::Background,
    };
    let off = openai_generation_body(&request, &generation, ReasoningSwitch::Both);
    assert_eq!(off["chat_template_kwargs"]["enable_thinking"], false);
    assert_eq!(off["reasoning_effort"], "none");
    let plain = openai_generation_body(&request, &generation, ReasoningSwitch::Plain);
    assert!(plain.get("chat_template_kwargs").is_none());
    assert!(plain.get("reasoning_effort").is_none());
    assert!(plain.get("tools").is_none());

    let with_tools = LlmChatGeneration {
        followups: Vec::new(),
        tools: vec![ToolSpec {
            name: "read_file".into(),
            description: "reads a file".into(),
            schema: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
        }],
        ..generation
    };
    let body = openai_generation_body(&request, &with_tools, ReasoningSwitch::Plain);
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(body["tools"][0]["function"]["name"], "read_file");
    assert_eq!(
        body["tools"][0]["function"]["parameters"]["properties"]["path"]["type"],
        "string"
    );
}

#[test]
fn streamed_native_tool_calls_are_values_not_text() {
    let stream = concat!(
        "data: {\"choices\":[{\"delta\":{\"content\":\"Let me look.\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"read_file\",\"arguments\":\"\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"path\\\":\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"a.txt\\\"}\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    let reply = parse_streaming_chat_detailed(stream.as_bytes()).unwrap();
    // The words stay words; the call is a value, never a line of the text (task 0463).
    assert_eq!(reply.text, "Let me look.");
    assert_eq!(
        reply.calls,
        [sendril_agent::NativeCall {
            id: "c1".into(),
            name: "read_file".into(),
            arguments: "{\"path\":\"a.txt\"}".into(),
        }]
    );
    assert_eq!(reply.finish, sendril_agent::FinishReason::ToolCalls);
}

#[test]
fn every_streamed_native_call_is_its_own_value() {
    let stream = concat!(
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"list_dir\",\"arguments\":\"{}\"}},{\"index\":1,\"function\":{\"name\":\"grep\",\"arguments\":\"{\\\"pattern\\\":\\\"x\\\"}\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    let reply = parse_streaming_chat_detailed(stream.as_bytes()).unwrap();
    let names: Vec<&str> = reply.calls.iter().map(|call| call.name.as_str()).collect();
    assert_eq!(names, ["list_dir", "grep"]);
    assert_eq!(reply.text, "");
}

#[test]
fn streamed_reasoning_is_kept_with_its_field_and_the_stop_reason() {
    let stream = concat!(
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Let me \"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"think.\",\"content\":\"Hi\"}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    let reply = parse_streaming_chat_detailed(stream.as_bytes()).unwrap();
    let reasoning = reply.reasoning.expect("reasoning kept");
    assert_eq!(reasoning.text, "Let me think.");
    assert_eq!(
        reasoning.provider_payload,
        Some(json!({"field": "reasoning_content"}))
    );
    assert_eq!(reply.finish, sendril_agent::FinishReason::Stop);
    assert_eq!(reply.text, "Hi");
}

#[test]
fn reasoning_goes_back_only_within_the_turn_that_produced_it() {
    let reasoning = |text: &str| {
        Some(sendril_agent::Reasoning {
            text: text.into(),
            provider_payload: Some(json!({"field": "reasoning_content"})),
        })
    };
    let call = sendril_agent::ToolCallRecord {
        id: "c1".into(),
        name: "read_file".into(),
        arguments: json!({}),
    };
    let generation = LlmChatGeneration {
        user_prompt: "first".into(),
        followups: vec![
            Message::Assistant {
                text: "old".into(),
                calls: Vec::new(),
                reasoning: reasoning("old thoughts"),
            },
            Message::User("second".into()),
            Message::Assistant {
                text: String::new(),
                calls: vec![call.clone()],
                reasoning: reasoning("fresh thoughts"),
            },
            Message::result(&call, "alpha"),
        ],
        ..tiny_generation()
    };
    let body = openai_generation_body(
        &probe_request_for_tests(),
        &generation,
        ReasoningSwitch::Plain,
    );
    let messages = body["messages"].as_array().unwrap();
    // system, first, old reply, second, new reply, result
    assert!(messages[2].get("reasoning_content").is_none());
    assert_eq!(messages[4]["reasoning_content"], "fresh thoughts");
}

fn probe_request_for_tests() -> LlmProbeRequest {
    LlmProbeRequest {
        url: "http://localhost:8000/v1/chat/completions".into(),
        ollama_generation_url: None,
        model: "m".into(),
        api_key: None,
        api_key_header: "authorization",
        headers: BTreeMap::new(),
        timeout: Duration::from_secs(30),
        reasoning_switch: ReasoningSwitch::Plain,
        reasoning_effort: None,
        ollama_think: OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::default(),
    }
}

fn conversation_with_a_call() -> Vec<Message> {
    let call = sendril_agent::ToolCallRecord {
        id: "c1".into(),
        name: "read_file".into(),
        arguments: json!({"path": "a.txt"}),
    };
    vec![
        Message::Assistant {
            text: "Let me look.\nTOOL {\"id\":\"c1\",\"name\":\"read_file\",\"arguments\":{\"path\":\"a.txt\"}}".into(),
            calls: vec![call.clone()],
            reasoning: None,
        },
        Message::result(&call, "alpha"),
        Message::Note("Go on.".into()),
    ]
}

#[test]
fn openai_bodies_carry_calls_and_results_as_tool_messages() {
    let generation = LlmChatGeneration {
        followups: conversation_with_a_call(),
        ..tiny_generation()
    };
    let body = openai_generation_body(
        &probe_request_for_tests(),
        &generation,
        ReasoningSwitch::Plain,
    );
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(messages[2]["role"], "assistant");
    assert_eq!(messages[2]["content"], "Let me look.");
    assert_eq!(messages[2]["tool_calls"][0]["id"], "c1");
    assert_eq!(messages[2]["tool_calls"][0]["type"], "function");
    assert_eq!(
        messages[2]["tool_calls"][0]["function"]["arguments"],
        "{\"path\":\"a.txt\"}"
    );
    assert_eq!(
        messages[3],
        json!({"role": "tool", "tool_call_id": "c1", "content": "alpha"})
    );
    assert_eq!(messages[4], json!({"role": "user", "content": "Go on."}));
}

#[test]
fn ollama_bodies_carry_calls_and_results_by_tool_name() {
    let generation = LlmChatGeneration {
        followups: conversation_with_a_call(),
        tools: vec![ToolSpec {
            name: "read_file".into(),
            description: "Reads.".into(),
            schema: json!({"type": "object"}),
        }],
        ..tiny_generation()
    };
    let body = ollama_generation_body(&probe_request_for_tests(), &generation);
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(
        messages[2]["tool_calls"][0]["function"],
        json!({"name": "read_file", "arguments": {"path": "a.txt"}})
    );
    assert_eq!(
        messages[3],
        json!({"role": "tool", "content": "alpha", "tool_name": "read_file"})
    );
}

#[test]
fn a_native_call_with_only_calls_has_no_text_content() {
    let call = sendril_agent::ToolCallRecord {
        id: "c9".into(),
        name: "list_dir".into(),
        arguments: json!({}),
    };
    let message = openai_message(&Message::Assistant {
        text: "TOOL {\"id\":\"c9\",\"name\":\"list_dir\",\"arguments\":{}}".into(),
        calls: vec![call],
        reasoning: None,
    });
    assert_eq!(message["content"], Value::Null);
}

#[test]
fn tool_result_images_follow_the_result_as_a_user_message_and_ride_along_for_ollama() {
    let call = sendril_agent::ToolCallRecord {
        id: "c1".into(),
        name: "read_file".into(),
        arguments: json!({}),
    };
    let plain = Message::result(&call, "text only");
    assert!(result_images_message(&plain).is_none());
    assert!(ollama_message(&plain).get("images").is_none());

    let with = Message::result(&call, "an image").with_images(vec![sendril_agent::ImagePart {
        media_type: "image/png".into(),
        data: vec![1, 2, 3],
    }]);
    let follow = result_images_message(&with).unwrap();
    assert_eq!(follow["role"], "user");
    assert_eq!(
        follow["content"][1]["image_url"]["url"],
        "data:image/png;base64,AQID"
    );
    // The tool message itself stays text.
    assert_eq!(openai_message(&with)["content"], "an image");
    assert_eq!(ollama_message(&with)["images"][0], "AQID");
}

#[test]
fn reasoning_blocks_are_removed_from_generated_text() {
    assert_eq!(strip_reasoning("<think>hmm</think>{\"a\":1}"), "{\"a\":1}");
    assert_eq!(
        strip_reasoning("x<think>a</think>y<think>b</think>z"),
        "xyz"
    );
    assert_eq!(
        strip_reasoning("reasoning only</think>\n{\"a\":1}"),
        "{\"a\":1}"
    );
    assert_eq!(strip_reasoning("<think>never closed {\"a\":1}"), "");
    assert_eq!(strip_reasoning("plain"), "plain");
}

#[test]
fn provider_model_limits_are_model_specific_and_bounded() {
    let value = json!({"data": [
        {"id": "other", "context_length": 64, "max_output_tokens": 32},
        {"id": "selected", "max_model_len": 2_000_000, "max_completion_tokens": 50_000}
    ]});
    assert_eq!(
        cap_model_limits(parse_openai_model_limits(&value, "selected")),
        LlmModelLimits {
            context_window: Some(MAX_GENERATION_CONTEXT_WINDOW),
            maximum_answer_tokens: Some(50_000),
        }
    );
    assert_eq!(
        parse_openai_model_limits(&value, "missing"),
        LlmModelLimits::default()
    );
    assert_eq!(
        parse_openai_model_limits(
            &json!({"data": [{"id": "selected", "context_length": 0, "max_tokens": -1}]}),
            "selected"
        ),
        LlmModelLimits::default()
    );
}

#[test]
fn ollama_model_info_reports_context_but_not_unadvertised_output() {
    let value = json!({"model_info": {"llama.context_length": 131072, "general.parameter_count": 7_000_000_000u64}});
    assert_eq!(
        parse_ollama_model_limits(&value),
        LlmModelLimits {
            context_window: Some(131_072),
            maximum_answer_tokens: None,
        }
    );
}

#[test]
fn ollama_capabilities_and_generation_preserve_bounded_images() {
    assert!(
        parse_ollama_model_capabilities(br#"{"capabilities":["completion","tools","vision"]}"#)
            .unwrap()
            .vision
    );
    assert!(
        !parse_ollama_model_capabilities(br#"{"capabilities":["completion"]}"#)
            .unwrap()
            .vision
    );
    let request = LlmProbeRequest {
        url: "http://localhost:11434/v1/chat/completions".into(),
        ollama_generation_url: Some("http://localhost:11434/api/chat".into()),
        model: "vision-model".into(),
        api_key: None,
        api_key_header: "authorization",
        headers: BTreeMap::new(),
        timeout: Duration::from_secs(30),
        reasoning_switch: ReasoningSwitch::Plain,
        reasoning_effort: None,
        ollama_think: OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::default(),
    };
    let body = ollama_generation_body(
        &request,
        &LlmChatGeneration {
            followups: Vec::new(),
            tools: Vec::new(),
            system_prompt: "Summarize.".into(),
            user_prompt: "Evidence".into(),
            images: vec![LlmImageAttachment {
                media_type: "image/png".into(),
                data: vec![1, 2, 3],
            }],
            maximum_tokens: Some(512),
            context_window: Some(8_192),
            temperature: Some(0.1),
            reply: ReplyFormat::Json,
            thinking: crate::ThinkingRequest::Background,
        },
    );

    assert_eq!(body["messages"][1]["images"][0], "AQID");
    assert_eq!(body["format"], "json");
    assert_eq!(body["options"]["num_ctx"], 8_192);
}

#[test]
fn an_unset_temperature_is_left_to_the_model_default() {
    let request = LlmProbeRequest {
        url: "http://127.0.0.1:8000/v1/chat/completions".into(),
        ollama_generation_url: None,
        model: "m".into(),
        api_key: None,
        api_key_header: "Authorization",
        headers: BTreeMap::new(),
        timeout: Duration::from_secs(30),
        reasoning_switch: ReasoningSwitch::Plain,
        reasoning_effort: None,
        ollama_think: OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::default(),
    };
    let generation = |temperature| LlmChatGeneration {
        followups: Vec::new(),
        tools: Vec::new(),
        system_prompt: "s".into(),
        user_prompt: "u".into(),
        images: Vec::new(),
        maximum_tokens: Some(8),
        context_window: None,
        temperature,
        reply: ReplyFormat::Text,
        thinking: crate::ThinkingRequest::Background,
    };
    let unset = openai_generation_body(&request, &generation(None), ReasoningSwitch::Plain);
    assert!(unset.get("temperature").is_none());
    let set = openai_generation_body(&request, &generation(Some(0.2)), ReasoningSwitch::Plain);
    assert!((set["temperature"].as_f64().unwrap() - 0.2).abs() < 1e-6);
}

#[test]
fn openai_user_content_puts_each_image_after_the_text() {
    let text_only = openai_user_content(&LlmChatGeneration {
        followups: Vec::new(),
        tools: Vec::new(),
        system_prompt: "s".into(),
        user_prompt: "Describe".into(),
        images: Vec::new(),
        maximum_tokens: Some(8),
        context_window: None,
        temperature: Some(0.0),
        reply: ReplyFormat::Text,
        thinking: crate::ThinkingRequest::Background,
    });
    assert_eq!(text_only, json!("Describe"));

    let with_image = openai_user_content(&LlmChatGeneration {
        followups: Vec::new(),
        tools: Vec::new(),
        system_prompt: "s".into(),
        user_prompt: "Describe".into(),
        images: vec![LlmImageAttachment {
            media_type: "image/png".into(),
            data: vec![1, 2, 3],
        }],
        maximum_tokens: Some(8),
        context_window: None,
        temperature: Some(0.0),
        reply: ReplyFormat::Text,
        thinking: crate::ThinkingRequest::Background,
    });
    assert_eq!(with_image[0], json!({"type": "text", "text": "Describe"}));
    assert_eq!(
        with_image[1]["image_url"]["url"],
        "data:image/png;base64,AQID"
    );
}

#[test]
fn no_cap_is_sent_unless_one_is_set() {
    let request = probe_request_for_tests();
    let uncapped = LlmChatGeneration {
        maximum_tokens: None,
        ..tiny_generation()
    };
    let openai = openai_generation_body(&request, &uncapped, ReasoningSwitch::Plain);
    assert!(openai.get("max_tokens").is_none(), "{openai}");
    let ollama = ollama_generation_body(&request, &uncapped);
    assert!(ollama["options"].get("num_predict").is_none(), "{ollama}");

    let capped = openai_generation_body(&request, &tiny_generation(), ReasoningSwitch::Plain);
    assert_eq!(capped["max_tokens"], 16);
}

#[test]
fn the_token_counts_the_endpoint_reports_are_read() {
    use sendril_agent::TokenUsage;
    let stream = b"data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":120,\"completion_tokens\":5,\"prompt_tokens_details\":{\"cached_tokens\":100}}}\n\ndata: [DONE]\n\n";
    let reply = parse_streaming_chat_detailed(stream).unwrap();
    assert_eq!(reply.text, "Hi");
    assert_eq!(
        reply.usage,
        Some(TokenUsage {
            input: 120,
            output: 5,
            cached: 100
        })
    );
    let ollama = parse_ollama_reply(
        br#"{"message":{"role":"assistant","content":"Hi"},"done":true,"prompt_eval_count":42,"eval_count":3}"#,
    )
    .unwrap();
    assert_eq!(
        ollama.usage,
        Some(TokenUsage {
            input: 42,
            output: 3,
            cached: 0
        })
    );
    let silent =
        parse_ollama_reply(br#"{"message":{"role":"assistant","content":"Hi"},"done":true}"#)
            .unwrap();
    assert_eq!(silent.usage, None);
    let body = openai_generation_body(
        &probe_request_for_tests(),
        &tiny_generation(),
        ReasoningSwitch::Plain,
    );
    assert_eq!(body["stream_options"]["include_usage"], true);
}

#[test]
fn a_cut_off_reply_is_rejected_without_its_calls() {
    let stream = b"data: {\"choices\":[{\"delta\":{\"content\":\"Most of the answer\",\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"pa\"}}]},\"finish_reason\":\"length\"}]}\n\n";
    let reply = parse_streaming_chat_detailed(stream).unwrap();
    assert!(reply.cut_off);
    assert_eq!(reply.text, "Most of the answer", "no half call is run");

    assert_eq!(finish_reply(reply), Err(LlmError::ReplyCutOff));

    let ollama = parse_ollama_reply(
        br#"{"message":{"role":"assistant","content":"Partial"},"done":true,"done_reason":"length"}"#,
    )
    .unwrap();
    assert!(ollama.cut_off);
    assert_eq!(ollama.text, "Partial");
    assert_eq!(finish_reply(ollama), Err(LlmError::ReplyCutOff));
}

#[test]
fn a_complete_reply_can_exceed_the_old_decoded_byte_cap() {
    let text = "a".repeat(1024 * 1024 + 1);
    let event = json!({
        "choices": [{"delta": {"content": text}, "finish_reason": "stop"}],
    });
    let stream = format!("data: {event}\n\n");
    assert_eq!(parse_streaming_chat(stream.as_bytes()).unwrap(), text);
}

#[test]
fn a_long_streamed_reply_is_not_mistaken_for_a_runaway_one() {
    // Thousands of small events: far more raw bytes than text, as real streams send.
    let mut stream = String::new();
    for index in 0..5_000 {
        stream.push_str(&format!(
            "data: {{\"id\":\"chatcmpl-{index}\",\"object\":\"chat.completion.chunk\",\"choices\":[{{\"index\":0,\"delta\":{{\"content\":\"word \"}}}}]}}\n\n"
        ));
    }
    stream.push_str(
        "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
    );
    assert!(stream.len() > 256 * 1024);
    assert!(stream.len() < MAX_STREAM_BODY_BYTES);
    let text = parse_streaming_chat(stream.as_bytes()).unwrap();
    assert_eq!(text.len(), 5_000 * 5);
}

#[test]
fn the_request_bodies_carry_the_thinking_attempt() {
    let mut request = LlmProbeRequest {
        url: "http://localhost:8000/v1/chat/completions".into(),
        ollama_generation_url: None,
        model: "m".into(),
        api_key: None,
        api_key_header: "authorization",
        headers: BTreeMap::new(),
        timeout: Duration::from_secs(5),
        reasoning_switch: ReasoningSwitch::Plain,
        reasoning_effort: None,
        ollama_think: OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::default(),
    };
    let plain = openai_generation_body(&request, &tiny_generation(), ReasoningSwitch::Plain);
    assert!(plain.get("reasoning_effort").is_none());
    request = request.with_thinking(ThinkingAttempt::effort("high"));
    let high = openai_generation_body(&request, &tiny_generation(), request.reasoning_switch);
    assert_eq!(high["reasoning_effort"], "high");
    assert!(high.get("chat_template_kwargs").is_none());
    request = request.with_thinking(ThinkingAttempt::ollama(OllamaThink::Level("low")));
    assert_eq!(
        ollama_generation_body(&request, &tiny_generation())["think"],
        "low"
    );
    request = request.with_thinking(ThinkingAttempt::ollama(OllamaThink::On));
    assert_eq!(
        ollama_generation_body(&request, &tiny_generation())["think"],
        true
    );
    request = request.with_thinking(ThinkingAttempt::PLAIN);
    assert_eq!(
        ollama_generation_body(&request, &tiny_generation())["think"],
        false
    );
}

#[tokio::test]
async fn the_template_is_found_in_the_folder_omlx_names_for_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("org/model-a");
    std::fs::create_dir_all(&folder).unwrap();
    let status = serde_json::json!({"models": [
        {"id": "other", "model_path": "/nowhere"},
        {"id": "model-a", "model_path": folder.to_str().unwrap()}
    ]})
    .to_string();
    assert_eq!(
        model_folder(status.as_bytes(), "model-a"),
        Some(folder.clone())
    );
    assert_eq!(model_folder(status.as_bytes(), "missing"), None);

    // Without chat_template.jinja the tokenizer config's template is used: a string, or the
    // `default` of a named list.
    std::fs::write(
        folder.join("tokenizer_config.json"),
        r#"{"chat_template": [{"name": "tool_use", "template": "t"}, {"name": "default", "template": "d"}]}"#,
    )
    .unwrap();
    assert_eq!(read_chat_template(&folder).await.as_deref(), Some("d"));
    std::fs::write(folder.join("chat_template.jinja"), "j").unwrap();
    assert_eq!(read_chat_template(&folder).await.as_deref(), Some("j"));
    assert_eq!(
        template_from_tokenizer_config(br#"{"chat_template": "s"}"#).as_deref(),
        Some("s")
    );
    assert_eq!(read_chat_template(&dir.path().join("none")).await, None);
}

/// Reads a live oMLX server's templates and prints the analysis:
/// `PROCYON_OMLX_URL=http://127.0.0.1:8000 cargo test -p fm-application live_omlx -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs a running oMLX server in PROCYON_OMLX_URL"]
async fn live_omlx_templates() {
    let Ok(base) = std::env::var("PROCYON_OMLX_URL") else {
        return;
    };
    let transport = ReqwestLlmProbeTransport::new();
    let request = |model: &str| LlmProbeRequest {
        url: format!("{base}/v1/chat/completions"),
        ollama_generation_url: None,
        model: model.to_owned(),
        api_key: None,
        api_key_header: "authorization",
        headers: BTreeMap::new(),
        timeout: Duration::from_secs(10),
        reasoning_switch: ReasoningSwitch::Plain,
        reasoning_effort: None,
        ollama_think: OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::default(),
    };
    let cancel = CancellationToken::new();
    let models = transport
        .discover_models(&request("x"), &cancel)
        .await
        .unwrap()
        .unwrap_or_default();
    for model in models {
        let template = transport
            .chat_template(&request(&model), &cancel)
            .await
            .unwrap();
        let analysed = template
            .as_deref()
            .and_then(crate::model_thinking::template::analyse);
        println!(
            "{model}: template={} -> {:?}",
            template.is_some(),
            analysed.map(|entry| (entry.thinking, entry.switch, entry.default_on, entry.levels))
        );
    }
}

#[test]
fn malformed_streams_are_rejected_and_valid_streams_need_termination() {
    assert!(matches!(
        validate_streaming_chat(b"data: not-json\n\n"),
        Err(LlmError::MalformedResponse)
    ));
    assert!(matches!(
        validate_streaming_chat(b"data: {\"choices\":[]}\n\n"),
        Err(LlmError::MalformedResponse)
    ));
    assert!(
        validate_streaming_chat(
            b"data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n"
        )
        .is_ok()
    );
    assert!(matches!(
        parse_streaming_chat(
            b"data: {\"choices\":[{\"delta\":{\"content\":\"An incomplete answer\"},\"finish_reason\":\"length\"}]}\n\n"
        ),
        Err(LlmError::ReplyCutOff)
    ));
    assert_eq!(
        parse_ollama_chat(
            br#"{"message":{"role":"assistant","content":"A complete answer."},"done":true,"done_reason":"stop"}"#
        )
        .unwrap(),
        "A complete answer."
    );
    assert!(matches!(
        parse_ollama_chat(
            br#"{"message":{"role":"assistant","content":"An incomplete answer"},"done":true,"done_reason":"length"}"#
        ),
        Err(LlmError::ReplyCutOff)
    ));
    let request = LlmProbeRequest {
        url: "http://localhost:11434/v1/chat/completions".into(),
        ollama_generation_url: Some("http://localhost:11434/api/chat".into()),
        model: "reasoning-model".into(),
        api_key: None,
        api_key_header: "authorization",
        headers: BTreeMap::new(),
        timeout: Duration::from_secs(30),
        reasoning_switch: ReasoningSwitch::Plain,
        reasoning_effort: None,
        ollama_think: OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::default(),
    };
    let body = ollama_generation_body(
        &request,
        &LlmChatGeneration {
            followups: Vec::new(),
            tools: Vec::new(),
            system_prompt: "Answer from evidence.".into(),
            user_prompt: "Question".into(),
            images: Vec::new(),
            maximum_tokens: Some(1_024),
            context_window: None,
            temperature: Some(0.2),
            reply: ReplyFormat::Json,
            thinking: crate::ThinkingRequest::Background,
        },
    );
    assert_eq!(body["think"], false);
    assert_eq!(body["stream"], false);
    assert_eq!(body["format"], "json");
    assert_eq!(body["options"]["num_predict"], 1_024);
    assert_eq!(classify_http_status(401), Err(LlmError::Authentication));
    assert_eq!(classify_http_status(404), Err(LlmError::ModelUnavailable));
    assert_eq!(classify_http_status(500), Err(LlmError::Transport));
}

#[test]
fn streamed_content_reports_complete_lines_across_chunks() {
    let mut fragments = Vec::new();
    let mut sink = |piece: StreamPiece<'_>| fragments.push(format!("{piece:?}"));
    let mut stream = StreamedContent {
        pending: Vec::new(),
        protocol: crate::WireProtocol::OpenAiChat,
        on_piece: &mut sink,
    };
    stream.push(b"data: {\"choices\":[{\"delta\":{\"content\":\"He\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"reasoning_content\":\"x\"}}]}\n\nda");
    stream.push(b"ta: {\"choices\":[{\"delta\":{\"content\":\"llo\"}}]}\r\n");
    stream.push(b"data: not-json\n");
    assert_eq!(
        fragments,
        [r#"Text("He")"#, r#"Reasoning("x")"#, r#"Text("llo")"#]
    );
}

#[test]
fn ollama_takes_tools_in_place_of_the_json_constraint_and_returns_a_call() {
    let request = LlmProbeRequest {
        url: "http://localhost:11434/v1/chat/completions".into(),
        ollama_generation_url: Some("http://localhost:11434/api/chat".into()),
        model: "m".into(),
        api_key: None,
        api_key_header: "authorization",
        headers: BTreeMap::new(),
        timeout: Duration::from_secs(30),
        reasoning_switch: ReasoningSwitch::Plain,
        reasoning_effort: None,
        ollama_think: OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::default(),
    };
    let tool = ToolSpec {
        name: "read_file".into(),
        description: "reads".into(),
        schema: json!({"type": "object"}),
    };
    let with_tools = ollama_generation_body(
        &request,
        &LlmChatGeneration {
            followups: Vec::new(),
            tools: vec![tool],
            ..tiny_generation()
        },
    );
    assert!(with_tools.get("format").is_none());
    assert_eq!(with_tools["tools"][0]["function"]["name"], "read_file");
    let json = ollama_generation_body(
        &request,
        &LlmChatGeneration {
            reply: ReplyFormat::Json,
            ..tiny_generation()
        },
    );
    assert_eq!(json["format"], "json");
    assert!(json.get("tools").is_none());
    // Prose (a chat answer, a summary) is never forced into JSON.
    let prose = ollama_generation_body(&request, &tiny_generation());
    assert!(prose.get("format").is_none());

    let reply = parse_ollama_reply(
        br#"{"done":true,"message":{"content":"","tool_calls":[{"function":{"name":"read_file","arguments":{"path":"a.txt"}}}]}}"#,
    )
    .unwrap();
    assert_eq!(reply.text, "");
    assert_eq!(reply.calls.len(), 1);
    assert_eq!(reply.calls[0].name, "read_file");
    assert_eq!(reply.calls[0].arguments, r#"{"path":"a.txt"}"#);
}

#[test]
fn ollama_reports_tool_support_per_model() {
    assert!(
        parse_ollama_model_capabilities(br#"{"capabilities":["completion","tools"]}"#)
            .unwrap()
            .tools
    );
    assert!(
        !parse_ollama_model_capabilities(br#"{"capabilities":["completion"]}"#)
            .unwrap()
            .tools
    );
}

fn tiny_generation() -> LlmChatGeneration {
    LlmChatGeneration {
        followups: Vec::new(),
        tools: Vec::new(),
        system_prompt: "Answer.".into(),
        user_prompt: "Question".into(),
        images: Vec::new(),
        maximum_tokens: Some(16),
        context_window: None,
        temperature: Some(0.0),
        reply: ReplyFormat::Text,
        thinking: ThinkingRequest::Background,
    }
}

#[test]
fn a_template_switch_reaches_the_body_next_to_the_effort() {
    let request = LlmProbeRequest {
        url: "http://localhost:8000/v1/chat/completions".into(),
        ollama_generation_url: None,
        model: "m".into(),
        api_key: None,
        api_key_header: "authorization",
        headers: BTreeMap::new(),
        timeout: Duration::from_secs(5),
        reasoning_switch: ReasoningSwitch::Plain,
        reasoning_effort: None,
        ollama_think: OllamaThink::Off,
        template_switch: None,
        protocol: crate::WireProtocol::default(),
    }
    .with_thinking(ThinkingAttempt {
        effort: Some("xhigh"),
        template: Some(("enable_thinking", true)),
        ..ThinkingAttempt::PLAIN
    });
    let body = openai_generation_body(&request, &tiny_generation(), request.reasoning_switch);
    assert_eq!(body["chat_template_kwargs"]["enable_thinking"], true);
    assert_eq!(body["reasoning_effort"], "xhigh");
}

#[test]
fn a_models_request_carries_the_key_in_its_header() {
    let request = LlmProbeRequest {
        api_key: Some("Bearer draft-test-key".into()),
        ..probe_request_for_tests()
    };
    let built = ReqwestLlmProbeTransport::new()
        .request(
            reqwest::Method::GET,
            &request,
            &models_url("http://127.0.0.1:8000/v1/chat/completions").unwrap(),
        )
        .build()
        .unwrap();
    assert_eq!(built.url().path(), "/v1/models");
    assert_eq!(
        built.headers().get(reqwest::header::AUTHORIZATION).unwrap(),
        "Bearer draft-test-key"
    );
}

#[test]
fn every_protocol_lists_its_models_where_its_vendor_does() {
    use crate::WireProtocol::*;
    assert_eq!(
        models_list_url(OpenAiChat, "https://api.example.com/v1/chat/completions").as_deref(),
        Some("https://api.example.com/v1/models")
    );
    assert_eq!(
        models_list_url(AnthropicMessages, "https://api.anthropic.com/v1/messages").as_deref(),
        Some("https://api.anthropic.com/v1/models?limit=1000")
    );
    assert_eq!(
        models_list_url(OpenAiResponses, "https://api.openai.com/v1/responses").as_deref(),
        Some("https://api.openai.com/v1/models")
    );
    assert_eq!(
        models_list_url(
            Gemini,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-pro:streamGenerateContent?alt=sse"
        )
        .as_deref(),
        Some("https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000")
    );
    assert_eq!(
        models_list_url(Ollama, "http://localhost:11434/api/chat"),
        None
    );
    assert_eq!(models_list_url(AnthropicMessages, "https://x/other"), None);
}

#[test]
fn model_lists_read_ids_or_gemini_names_that_can_generate() {
    use crate::WireProtocol::*;
    let openai = serde_json::json!({"data": [{"id": "a"}, {"id": "b"}, {"object": "x"}]});
    assert_eq!(
        crate::wire::model_list_ids(AnthropicMessages, &openai),
        Some(vec!["a".to_owned(), "b".to_owned()])
    );
    let gemini = serde_json::json!({"models": [
        {"name": "models/gemini-pro", "supportedGenerationMethods": ["generateContent"]},
        {"name": "models/embedding-001", "supportedGenerationMethods": ["embedContent"]},
        {"name": "models/gemini-flash"}
    ]});
    assert_eq!(
        crate::wire::model_list_ids(Gemini, &gemini),
        Some(vec!["gemini-pro".to_owned(), "gemini-flash".to_owned()])
    );
    assert_eq!(crate::wire::model_list_ids(Gemini, &openai), None);
}

#[test]
fn a_refusal_for_length_is_told_apart_from_other_refusals() {
    use crate::wire::says_context_too_long;
    for body in [
        r#"{"error":{"code":"context_length_exceeded"}}"#,
        "prompt is too long: 210000 tokens > 200000 maximum",
        "The input token count (2) exceeds the maximum number of tokens allowed (1).",
        "Prompt too long: 9000 tokens exceeds max context window of 8192",
        "the request exceeds the available context size",
    ] {
        assert!(says_context_too_long(400, body), "{body}");
        assert!(!says_context_too_long(500, body), "{body}");
    }
    assert!(!says_context_too_long(
        400,
        "unsupported parameter: temperature"
    ));
    assert!(says_context_too_long(413, ""));
}

#[test]
fn the_arguments_of_a_tool_call_are_reported_as_they_arrive() {
    let cases = [
        (
            crate::WireProtocol::default(),
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"abc"}}]}}]}"#,
        ),
        (
            crate::WireProtocol::AnthropicMessages,
            r#"data: {"type":"content_block_delta","delta":{"type":"input_json_delta","partial_json":"abc"}}"#,
        ),
        (
            crate::WireProtocol::OpenAiResponses,
            r#"data: {"type":"response.function_call_arguments.delta","delta":"abc"}"#,
        ),
    ];
    for (protocol, line) in cases {
        let mut fragments = Vec::new();
        let mut on_piece = |piece: crate::StreamPiece<'_>| fragments.push(format!("{piece:?}"));
        let mut stream = crate::transport::StreamedContent {
            pending: Vec::new(),
            protocol,
            on_piece: &mut on_piece,
        };
        stream.push(format!("{line}\n").as_bytes());
        assert_eq!(fragments, [r#"ToolInput("abc")"#], "{protocol:?}");
    }
}
