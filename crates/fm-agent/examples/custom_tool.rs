//! Embedding the harness in an app with a tool of your own.
//!
//! The "model" here is a script, so the example runs offline; a real host calls its model in
//! `TurnHost::generate` (see `sendril-llm`'s `local_model` example).
//!
//! ```text
//! cargo run -p sendril-agent --example custom_tool
//! ```

use async_trait::async_trait;
use schemars::JsonSchema;
use sendril_agent::{
    Message, ModelReply, NativeCall, Reasoning, ReplySink, SkillCatalogue, ToolCallRecord,
    ToolCalling, ToolContext, ToolEffect, ToolOutcome, ToolRegistry, TurnEnd, TurnEvent, TurnHost,
    TurnOptions, Typed, TypedTool, run_turn,
};
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
struct TemperatureArgs {
    /// The city to look up.
    city: String,
}

/// A tool of the app's own: the schema the model sees comes from `TemperatureArgs`.
struct Temperature;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for Temperature {
    type Args = TemperatureArgs;

    fn name(&self) -> &'static str {
        "temperature"
    }

    fn description(&self) -> &'static str {
        "The current temperature in a city, in degrees Celsius."
    }

    // Read-only calls of one reply may run together.
    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    async fn run_typed(&self, _: &ToolContext<'_>, args: TemperatureArgs) -> ToolOutcome<I> {
        ToolOutcome::output(
            format!("Looked up {}", args.city),
            format!("{}: 17 degrees", args.city),
        )
    }
}

/// The host: the model (here a script) and the conversation the turn grows.
struct Scripted {
    replies: Vec<ModelReply>,
    conversation: Vec<Message>,
}

#[async_trait]
impl TurnHost for Scripted {
    type Error = String;

    // The model answers with structured tool calls; the default is the text protocol.
    fn calling(&self) -> ToolCalling {
        ToolCalling::Native
    }

    async fn generate(&mut self, sink: &mut dyn ReplySink) -> Result<ModelReply, String> {
        let reply = self.replies.remove(0);
        sink.delta(&reply.text);
        Ok(reply)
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
    let mut registry = ToolRegistry::<()>::new();
    registry.register(Typed(Temperature));
    // What a real host sends the model as its tool list:
    println!("{}\n", registry.prompt_section());

    let mut host = Scripted {
        replies: vec![
            ModelReply {
                text: "Let me check.".into(),
                calls: vec![NativeCall {
                    id: "call_1".into(),
                    name: "temperature".into(),
                    arguments: r#"{"city":"Lisbon"}"#.into(),
                }],
                ..ModelReply::default()
            },
            ModelReply::text_only("It is 17 degrees in Lisbon."),
        ],
        conversation: vec![Message::User("How warm is Lisbon?".into())],
    };
    let skills = SkillCatalogue::default();
    let ctx = ToolContext::new(&skills);
    let end = run_turn(
        &mut host,
        &registry,
        &ctx,
        &TurnOptions::default(),
        &mut |event| {
            if let TurnEvent::Call(report) = event {
                println!("call: {} ({:?})", report.call.name, report.outcome);
            }
        },
    )
    .await;
    match end {
        Ok(TurnEnd::Answer(answer)) => println!("\nanswer: {answer}"),
        other => println!("\nended without an answer: {other:?}"),
    }
}
