use std::sync::Mutex;

use sendril_agent::{Message, ToolCallRecord, ToolSpec};
use sendril_llm::{LlmError, LlmProbeResponse};
use serde_json::json;

use super::*;

/// An endpoint that answers every generation with `reply` and keeps what it was sent.
struct Echo {
    reply: String,
    sent: Mutex<Vec<(LlmProbeRequest, LlmChatGeneration)>>,
}

#[async_trait]
impl LlmProbeTransport for Echo {
    async fn discover_models(
        &self,
        _: &LlmProbeRequest,
        _: &CancellationToken,
    ) -> Result<Option<Vec<String>>, LlmError> {
        Ok(None)
    }

    async fn stream_chat(
        &self,
        _: &LlmProbeRequest,
        _: &CancellationToken,
    ) -> Result<LlmProbeResponse, LlmError> {
        Err(LlmError::InvalidConfiguration)
    }

    async fn generate_chat(
        &self,
        request: &LlmProbeRequest,
        generation: &LlmChatGeneration,
        _: &CancellationToken,
    ) -> Result<String, LlmError> {
        self.sent
            .lock()
            .unwrap()
            .push((request.clone(), generation.clone()));
        Ok(self.reply.clone())
    }
}

fn settings(native_tools: bool) -> EndpointSettings {
    EndpointSettings {
        base_url: "http://localhost:11434/v1".to_owned(),
        model: "qwen".to_owned(),
        api_key_env: None,
        native_tools,
        vision: false,
        context_window: Some(8192),
        timeout: Duration::from_secs(5),
    }
}

fn generation() -> LlmChatGeneration {
    let call = ToolCallRecord {
        id: "c1".to_owned(),
        name: "read_file".to_owned(),
        arguments: json!({"path": "a.txt"}),
    };
    LlmChatGeneration {
        tools: vec![ToolSpec {
            name: "read_file".into(),
            description: "Reads.".into(),
            schema: json!({"type": "object"}),
        }],
        system_prompt: "system".to_owned(),
        user_prompt: "question".to_owned(),
        followups: vec![
            Message::Assistant {
                text: "looking".to_owned(),
                calls: vec![call.clone()],
                reasoning: None,
            },
            Message::result(&call, "alpha"),
        ],
        images: Vec::new(),
        maximum_tokens: None,
        context_window: None,
        temperature: None,
        reply: sendril_llm::ReplyFormat::Text,
        thinking: sendril_llm::ThinkingRequest::Background,
    }
}

fn echo(reply: &str) -> Arc<Echo> {
    Arc::new(Echo {
        reply: reply.to_owned(),
        sent: Mutex::new(Vec::new()),
    })
}

async fn ask(echo: &Arc<Echo>, settings: &EndpointSettings) -> String {
    let transport: Arc<dyn LlmProbeTransport> = echo.clone();
    let generator = EndpointGenerator::new(transport, settings, Some("sk-test")).unwrap();
    generator
        .generate_for_role(
            LlmRole::Chat,
            generation(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn the_request_goes_to_the_named_model_with_the_key_as_a_bearer_token() {
    let echo = echo("<think>hm</think>Hi.");
    assert_eq!(ask(&echo, &settings(false)).await, "Hi.");
    let sent = echo.sent.lock().unwrap();
    let (request, _) = &sent[0];
    assert_eq!(request.url, "http://localhost:11434/v1/chat/completions");
    assert_eq!(request.model, "qwen");
    assert_eq!(request.api_key.as_deref(), Some("Bearer sk-test"));
    assert!(
        !format!("{request:?}").contains("sk-test"),
        "Debug hides the key"
    );
}

#[tokio::test]
async fn native_tools_keep_the_tool_list_and_the_structured_exchanges() {
    let echo = echo("ok");
    ask(&echo, &settings(true)).await;
    let sent = echo.sent.lock().unwrap();
    assert_eq!(sent[0].1.tools.len(), 1);
    assert_eq!(sent[0].1.followups.len(), 2);
}

#[tokio::test]
async fn without_native_tools_the_exchanges_are_read_as_text() {
    let echo = echo("ok");
    ask(&echo, &settings(false)).await;
    let sent = echo.sent.lock().unwrap();
    assert!(sent[0].1.tools.is_empty() && sent[0].1.followups.is_empty());
    assert!(sent[0].1.user_prompt.starts_with("question"));
    assert!(sent[0].1.user_prompt.contains("alpha"));
}

#[tokio::test]
async fn the_window_comes_from_the_settings_and_a_nameless_model_is_refused() {
    let transport: Arc<dyn LlmProbeTransport> = echo("x");
    let generator = EndpointGenerator::new(Arc::clone(&transport), &settings(false), None).unwrap();
    assert_eq!(generator.context_window(LlmRole::Chat).await, Some(8192));
    let nameless = EndpointSettings {
        model: " ".to_owned(),
        ..settings(false)
    };
    assert!(EndpointGenerator::new(transport, &nameless, None).is_err());
}

/// An endpoint whose model writes everything as reasoning and leaves the content empty.
struct ReasoningOnly;

#[async_trait]
impl LlmProbeTransport for ReasoningOnly {
    async fn discover_models(
        &self,
        _: &LlmProbeRequest,
        _: &CancellationToken,
    ) -> Result<Option<Vec<String>>, LlmError> {
        Ok(None)
    }

    async fn stream_chat(
        &self,
        _: &LlmProbeRequest,
        _: &CancellationToken,
    ) -> Result<LlmProbeResponse, LlmError> {
        Err(LlmError::InvalidConfiguration)
    }

    async fn generate_chat(
        &self,
        _: &LlmProbeRequest,
        _: &LlmChatGeneration,
        _: &CancellationToken,
    ) -> Result<String, LlmError> {
        Err(LlmError::Transport)
    }

    async fn generate_chat_adaptive(
        &self,
        _: &LlmProbeRequest,
        _: &LlmChatGeneration,
        _: &CancellationToken,
    ) -> Result<ChatOutcome, LlmError> {
        Ok(ChatOutcome::Generated {
            calls: Vec::new(),
            reasoning: Some(sendril_agent::Reasoning {
                text: "Let me list the folder.".into(),
                provider_payload: None,
            }),
            finish: FinishReason::Stop,
            text: String::new(),
            reasoning_seen: true,
            usage: None,
        })
    }
}

#[tokio::test]
async fn a_named_endpoint_whose_model_only_reasons_gets_its_reasoning_as_the_reply() {
    let transport: Arc<dyn LlmProbeTransport> = Arc::new(ReasoningOnly);
    let generator = EndpointGenerator::new(transport, &settings(false), None).unwrap();
    let text = generator
        .generate_for_role(
            LlmRole::Chat,
            generation(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .await
        .unwrap();
    assert_eq!(text, "Let me list the folder.");
}
