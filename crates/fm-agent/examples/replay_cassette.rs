//! Testing an agent offline: record a turn once, replay it deterministically.
//!
//! A `Recorder` wraps the live host and keeps every exchange as a small JSON cassette. A
//! `ReplayHost` answers from the cassette and fails, saying where, when the conversation it is
//! sent differs from the recorded one, so a changed prompt, tool list or tool result is noticed.
//! A real test would commit the cassette file; here it goes through a string.
//!
//! ```text
//! cargo run -p sendril-agent --example replay_cassette
//! ```

use async_trait::async_trait;
use schemars::JsonSchema;
use sendril_agent::cassette::{Cassette, Recorder, ReplayHost};
use sendril_agent::{
    Message, ModelReply, Reasoning, ReplySink, SkillCatalogue, ToolCallRecord, ToolContext,
    ToolEffect, ToolOutcome, ToolRegistry, TurnEnd, TurnHost, TurnOptions, Typed, TypedTool,
    run_turn,
};
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
struct Word {
    /// The word to shout.
    word: String,
}

struct Shout;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for Shout {
    type Args = Word;

    fn name(&self) -> &'static str {
        "shout"
    }

    fn description(&self) -> &'static str {
        "Shouts a word."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    async fn run_typed(&self, _: &ToolContext<'_>, args: Word) -> ToolOutcome<I> {
        ToolOutcome::output("Shouted", args.word.to_uppercase())
    }
}

/// The "live" model of the recording: two canned replies, the text protocol's `TOOL` line first.
struct Live(Vec<&'static str>);

#[async_trait]
impl TurnHost for Live {
    type Error = String;

    async fn generate(&mut self, sink: &mut dyn ReplySink) -> Result<ModelReply, String> {
        let reply = self.0.remove(0);
        sink.delta(reply);
        Ok(ModelReply::text_only(reply))
    }

    fn push_assistant(&mut self, _: &str, _: &[ToolCallRecord], _: Option<Reasoning>) {}

    fn push_result(&mut self, _: &ToolCallRecord, _: &str) {}

    fn push_note(&mut self, _: &str) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

const PROMPT: &str = "You are a test agent. Tools: shout.";

async fn turn<H: TurnHost>(host: &mut H) -> Result<TurnEnd<()>, H::Error> {
    let mut registry = ToolRegistry::<()>::new();
    registry.register(Typed(Shout));
    let skills = SkillCatalogue::default();
    run_turn(
        host,
        &registry,
        &ToolContext::new(&skills),
        &TurnOptions::default(),
        &mut |_| {},
    )
    .await
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let start = vec![Message::User("Shout hi, then say done.".into())];

    // Record against the live model...
    let mut recorder = Recorder::new(
        Live(vec![r#"TOOL {"tool":"shout","word":"hi"}"#, "Done."]),
        PROMPT,
        start.clone(),
    );
    println!("recorded: {:?}", turn(&mut recorder).await);
    let json = recorder
        .into_cassette()
        .to_json()
        .expect("a cassette without secrets");
    println!("cassette: {} bytes of JSON", json.len());

    // ...and replay it with no model at all, as a test would.
    let cassette = Cassette::from_json(&json).expect("a cassette this version wrote");
    let mut replay = ReplayHost::new(cassette, PROMPT, start);
    println!("replayed: {:?}", turn(&mut replay).await);
    assert!(replay.is_finished());
}
