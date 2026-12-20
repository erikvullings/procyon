use std::collections::VecDeque;

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Deserialize;

use super::*;
use crate::{
    ModelReply, Reasoning, SkillCatalogue, ToolContext, ToolEffect, ToolOutcome, ToolRegistry,
    TurnEnd, TurnOptions, Typed, TypedTool, run_turn, tool_call_line,
};

/// The live model of a recording: replies from a script, keeps no conversation of its own.
struct Canned {
    replies: VecDeque<String>,
}

impl Canned {
    fn new(replies: &[&str]) -> Self {
        Self {
            replies: replies.iter().map(|reply| (*reply).to_owned()).collect(),
        }
    }
}

#[async_trait]
impl TurnHost for Canned {
    type Error = String;

    async fn generate(
        &mut self,
        on_delta: &mut (dyn for<'a> FnMut(&'a str) + Send),
    ) -> Result<ModelReply, String> {
        let reply = self.replies.pop_front().ok_or("no more replies")?;
        on_delta(&reply);
        Ok(ModelReply::text_only(reply))
    }

    fn push_assistant(&mut self, _: &str, _: &[ToolCallRecord], _: Option<Reasoning>) {}

    fn push_result(&mut self, _: &ToolCallRecord, _: &str) {}

    fn push_note(&mut self, _: &str) {}

    fn is_cancelled(&self) -> bool {
        false
    }
}

#[derive(Deserialize, JsonSchema)]
struct Word {
    /// The word.
    word: String,
}

struct Shout;

#[async_trait]
impl TypedTool<()> for Shout {
    type Args = Word;

    fn name(&self) -> &'static str {
        "shout"
    }

    fn description(&self) -> &'static str {
        "Shouts."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    async fn run_typed(&self, _: &ToolContext<'_>, args: Word) -> ToolOutcome<()> {
        ToolOutcome::output("Shouted", args.word.to_uppercase())
    }
}

const PROMPT: &str = "You are a test agent. Tools: shout.";

fn start() -> Vec<Message> {
    vec![Message::User("Shout hi, then say done.".into())]
}

async fn run<H: TurnHost>(host: &mut H) -> Result<TurnEnd<()>, H::Error> {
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

/// Records a turn from `replies` and returns the cassette.
async fn record(replies: &[&str]) -> Cassette {
    let mut recorder = Recorder::new(Canned::new(replies), PROMPT, start());
    let end = run(&mut recorder).await;
    assert!(matches!(end, Ok(TurnEnd::Answer(_))), "{end:?}");
    recorder.into_cassette()
}

#[tokio::test]
async fn a_native_turn_round_trips_through_a_cassette_file() {
    let call = tool_call_line(Some("call_1"), "shout", &serde_json::json!({"word": "hi"}));
    let cassette = record(&[call.as_str(), "Done."]).await;
    assert_eq!(cassette.exchanges.len(), 2);
    assert_eq!(cassette.exchanges[0].messages, start());

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.json");
    cassette.write(&path).unwrap();
    let read = Cassette::read(&path).unwrap();
    assert_eq!(read, cassette);

    let mut replay = ReplayHost::new(read, PROMPT, start());
    assert_eq!(run(&mut replay).await, Ok(TurnEnd::Answer("Done.".into())));
    assert!(replay.is_finished());
}

#[tokio::test]
async fn a_text_protocol_turn_round_trips_through_a_cassette() {
    let cassette = record(&[r#"TOOL {"tool":"shout","word":"hi"}"#, "Done."]).await;
    let json = cassette.to_json().unwrap();
    let read = Cassette::from_json(&json).unwrap();

    let mut replay = ReplayHost::new(read, PROMPT, start());
    assert_eq!(run(&mut replay).await, Ok(TurnEnd::Answer("Done.".into())));
}

#[tokio::test]
async fn the_cassette_holds_the_exchange_and_nothing_about_the_endpoint() {
    let cassette = record(&[r#"TOOL {"tool":"shout","word":"hi"}"#, "Done."]).await;
    let json = cassette.to_json().unwrap();
    assert!(json.contains("\"version\""));
    assert!(
        json.contains("HI"),
        "the tool result is part of the second exchange"
    );
    for forbidden in ["http", "Authorization", "api_key", "header"] {
        assert!(!json.contains(forbidden), "{forbidden} leaked into {json}");
    }
}

#[tokio::test]
async fn a_changed_prompt_fails_the_replay_instead_of_replaying_silently() {
    let cassette = record(&[r#"TOOL {"tool":"shout","word":"hi"}"#, "Done."]).await;
    let mut replay = ReplayHost::new(
        cassette,
        "You are a test agent. Tools: shout, whisper.",
        start(),
    );
    let end = run(&mut replay).await;
    assert!(
        matches!(&end, Err(ReplayError::Mismatch { exchange: 0, .. })),
        "{end:?}"
    );
}

#[tokio::test]
async fn a_changed_message_fails_the_replay_and_names_the_exchange() {
    let cassette = record(&[r#"TOOL {"tool":"shout","word":"hi"}"#, "Done."]).await;
    let mut replay = ReplayHost::new(
        cassette,
        PROMPT,
        vec![Message::User("Shout bye, then say done.".into())],
    );
    let Err(ReplayError::Mismatch { exchange, detail }) = run(&mut replay).await else {
        panic!("a changed message must fail the replay");
    };
    assert_eq!(exchange, 0);
    assert!(detail.contains("message 0"), "{detail}");
}

#[tokio::test]
async fn replaying_more_turns_than_were_recorded_is_an_error() {
    let cassette = record(&["Done."]).await;
    let mut replay = ReplayHost::new(cassette, PROMPT, start());
    run(&mut replay).await.unwrap();
    replay.push_note("one more");
    assert!(matches!(
        replay.generate(&mut |_| {}).await,
        Err(ReplayError::Exhausted)
    ));
}

#[tokio::test]
async fn a_cassette_with_a_secret_is_refused_and_not_written() {
    let cassette = record(&["The password=hunter2 is in the file."]).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secret.json");
    let error = cassette.write(&path).unwrap_err();
    assert!(matches!(error, CassetteError::Secret { .. }), "{error}");
    assert!(!error.to_string().contains("hunter2"), "{error}");
    assert!(!path.exists());
}

#[tokio::test]
async fn a_removed_private_key_block_is_refused_not_missed() {
    let key = "-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----";
    let cassette = record(&[key, "Done."]).await;
    assert!(matches!(
        cassette.to_json(),
        Err(CassetteError::Secret { .. })
    ));
}

mod model_calls;

#[test]
fn a_cassette_of_another_version_is_a_clear_error() {
    let json = r#"{"version": 99, "prompt": "", "exchanges": []}"#;
    let error = Cassette::from_json(json).unwrap_err();
    assert_eq!(
        error.to_string(),
        "cassette version 99 is not supported (this build reads versions 1 to 3)"
    );
}

#[test]
fn text_that_is_not_a_cassette_is_a_clear_error() {
    assert!(matches!(
        Cassette::from_json("not json"),
        Err(CassetteError::Invalid(_))
    ));
}

#[test]
fn calls_and_reasoning_round_trip_through_a_cassette() {
    let reply = ModelReply {
        text: "Looking.".to_owned(),
        calls: vec![crate::NativeCall {
            id: "c1".to_owned(),
            name: "shout".to_owned(),
            arguments: r#"{"word":"hi"}"#.to_owned(),
        }],
        reasoning: Some(Reasoning {
            text: "think".to_owned(),
            provider_payload: Some(serde_json::json!({"field": "reasoning"})),
        }),
        finish: crate::FinishReason::ToolCalls,
    };
    let mut cassette = Cassette::new("prompt");
    cassette
        .exchanges
        .push(Exchange::of(vec![Message::User("go".into())], &reply));
    let loaded = Cassette::from_json(&cassette.to_json().unwrap()).unwrap();
    assert_eq!(loaded.version, CASSETTE_VERSION);
    assert_eq!(loaded.exchanges[0].model_reply(loaded.version, true), reply);
}

#[test]
fn an_older_native_cassette_reads_its_call_lines_back_as_calls() {
    let line = tool_call_line(Some("c1"), "shout", &serde_json::json!({"word": "hi"}));
    let exchange = Exchange {
        reply: format!("Looking.\n{line}"),
        ..Exchange::default()
    };
    // Version 2 kept native calls as lines of the text.
    let reply = exchange.model_reply(2, true);
    assert_eq!(reply.text, "Looking.");
    assert_eq!(reply.calls.len(), 1);
    assert_eq!(reply.calls[0].id, "c1");
    assert_eq!(reply.calls[0].arguments, r#"{"word":"hi"}"#);
    // Without a native endpoint the text is what it was.
    assert_eq!(exchange.model_reply(2, false).text, exchange.reply);
}
