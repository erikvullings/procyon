//! Running the harness against a local model: Ollama, llama.cpp's `llama-server`, LM Studio or any
//! other OpenAI-compatible endpoint.
//!
//! ```text
//! MODEL=qwen3:30b cargo run -p sendril-llm --example local_model -- "What time is it?"
//! BASE_URL=http://127.0.0.1:8080/v1/chat/completions MODEL=any NATIVE_TOOLS=1 \
//!     cargo run -p sendril-llm --example local_model -- "What time is it?"
//! ```
//!
//! `BASE_URL` defaults to Ollama's OpenAI-compatible route. Without `NATIVE_TOOLS=1` the tools are
//! described in the prompt (the text protocol, which weaker models handle best); with it they are
//! sent as the endpoint's native tool specs.

use std::time::Duration;

use async_trait::async_trait;
use schemars::JsonSchema;
use sendril_agent::{
    Message, ModelReply, Reasoning, ReplySink, SkillCatalogue, ToolCallRecord, ToolCalling,
    ToolContext, ToolEffect, ToolOutcome, ToolRegistry, TurnEnd, TurnHost, TurnOptions, Typed,
    TypedTool, compose_system_prompt, run_turn,
};
use sendril_llm::{
    ChatOutcome, LlmChatGeneration, LlmProbeRequest, LlmProbeTransport, OllamaThink,
    ReasoningSwitch, ReplyFormat, ReqwestLlmProbeTransport, ThinkingRequest, WireProtocol,
};
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

#[derive(Deserialize, JsonSchema)]
struct NoArgs {}

/// A tool of the example's own.
struct Now;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for Now {
    type Args = NoArgs;

    fn name(&self) -> &'static str {
        "now"
    }

    fn description(&self) -> &'static str {
        "The current UTC time as seconds since 1970."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    async fn run_typed(&self, _: &ToolContext<'_>, _: NoArgs) -> ToolOutcome<I> {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        ToolOutcome::output("Read the clock", seconds.to_string())
    }
}

/// The host: an endpoint to call and the conversation the turn grows.
struct Local {
    transport: ReqwestLlmProbeTransport,
    request: LlmProbeRequest,
    system_prompt: String,
    tools: Vec<sendril_agent::ToolSpec>,
    native: bool,
    conversation: Vec<Message>,
}

#[async_trait]
impl TurnHost for Local {
    type Error = String;

    fn calling(&self) -> ToolCalling {
        if self.native {
            ToolCalling::Native
        } else {
            ToolCalling::Text
        }
    }

    async fn generate(&mut self, sink: &mut dyn ReplySink) -> Result<ModelReply, String> {
        let generation = LlmChatGeneration {
            tools: if self.native {
                self.tools.clone()
            } else {
                Vec::new()
            },
            system_prompt: self.system_prompt.clone(),
            user_prompt: String::new(),
            followups: self.conversation.clone(),
            images: Vec::new(),
            maximum_tokens: None,
            context_window: None,
            temperature: Some(0.2),
            reply: ReplyFormat::Text,
            thinking: ThinkingRequest::Background,
        };
        let outcome = self
            .transport
            .generate_chat_streamed(
                &self.request,
                &generation,
                &CancellationToken::new(),
                &mut |fragment: &str| sink.delta(fragment),
            )
            .await
            .map_err(|error| format!("the model call failed: {error:?}"))?;
        match outcome {
            ChatOutcome::Generated {
                text,
                calls,
                reasoning,
                finish,
                ..
            } => Ok(ModelReply {
                text,
                calls,
                reasoning,
                finish,
            }),
            ChatOutcome::Rejected => Err("the server rejected the request".to_owned()),
        }
    }

    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    ) {
        self.conversation.push(Message::Assistant {
            text: text.to_owned(),
            calls: calls.to_vec(),
            reasoning,
        });
    }

    fn push_result(&mut self, call: &ToolCallRecord, text: &str) {
        self.conversation.push(Message::result(call, text));
    }

    fn push_note(&mut self, text: &str) {
        self.conversation.push(Message::Note(text.to_owned()));
    }

    fn is_cancelled(&self) -> bool {
        false
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let question = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "What time is it?".into());
    let native = std::env::var("NATIVE_TOOLS").is_ok_and(|value| value == "1");
    let mut registry = ToolRegistry::<()>::new();
    registry.register(Typed(Now));
    let skills = SkillCatalogue::default();
    let calling = if native {
        ToolCalling::Native
    } else {
        ToolCalling::Text
    };
    let mut host = Local {
        transport: ReqwestLlmProbeTransport::new(),
        request: LlmProbeRequest {
            url: std::env::var("BASE_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:11434/v1/chat/completions".into()),
            ollama_generation_url: None,
            model: std::env::var("MODEL").unwrap_or_else(|_| "qwen3:30b".into()),
            api_key: std::env::var("API_KEY")
                .ok()
                .map(|key| format!("Bearer {key}")),
            api_key_header: "authorization",
            headers: Default::default(),
            timeout: Duration::from_secs(300),
            reasoning_switch: ReasoningSwitch::Plain,
            reasoning_effort: None,
            ollama_think: OllamaThink::Off,
            template_switch: None,
            protocol: WireProtocol::OpenAiChat,
        },
        system_prompt: compose_system_prompt(
            "You are a helpful assistant.",
            &registry,
            calling,
            &skills,
        ),
        tools: registry.specs(),
        native,
        conversation: vec![Message::User(question)],
    };
    let end = run_turn(
        &mut host,
        &registry,
        &ToolContext::new(&skills),
        &TurnOptions::default(),
        &mut |_| {},
    )
    .await;
    match end {
        Ok(TurnEnd::Answer(answer)) => println!("\n\nanswer: {answer}"),
        other => eprintln!("\nthe turn ended without an answer: {other:?}"),
    }
}
