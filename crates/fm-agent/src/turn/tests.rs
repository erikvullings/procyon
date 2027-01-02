use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use schemars::JsonSchema;
use serde::Deserialize;

use super::*;
use crate::{FileChange, Footprint, Message, SkillCatalogue, ToolEffect, Typed, TypedTool};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Failure;

/// A side model that summarises everything the same way.
struct TurnSummary;

#[async_trait::async_trait]
impl crate::SideModel for TurnSummary {
    fn input_bytes(&self) -> usize {
        64 * 1024
    }
    async fn complete(&self, _: &str, _: &str) -> Result<String, crate::SideModelError> {
        Ok("Commands run: shout, many times.".to_owned())
    }
}

/// A model that replies from a script; it can also answer as if the endpoint called tools
/// natively (the host writes native calls back as `TOOL {"name":..,"arguments":..}` lines).
struct ScriptedModel {
    replies: VecDeque<ModelReply>,
    /// Whether the endpoint calls tools natively.
    native: bool,
    log: Vec<String>,
    /// The conversation as the loop recorded it.
    messages: Vec<Message>,
    /// The conversation as each model call saw it (task 0465).
    seen: Vec<Vec<Message>>,
    /// When set, the host reports the size of its conversation as the call's input tokens and
    /// makes room with [`crate::compact::shrink_turn`] within this many bytes (task 0467).
    room: Option<usize>,
    /// When set, the reply is streamed a line at a time with this pause after each (task 0468).
    line_delay: Option<Duration>,
    /// When the reply last finished streaming.
    stream_ended: Vec<std::time::Instant>,
    /// How many lines of replies were streamed.
    lines_sent: usize,
    /// How many calls had been made at each compaction.
    compacted_at: Vec<usize>,
    cancelled: bool,
    /// Messages the person sends, each once this many replies were generated.
    steering: Vec<(usize, String)>,
    generated: usize,
    /// A recording being replayed: the system prompt and the exchanges the sent conversation must
    /// match, and the first difference found (task 0366).
    recording: Option<(crate::cassette::Cassette, String)>,
    mismatch: Option<String>,
    /// What the provider reports for each call, in order.
    usage: VecDeque<crate::TokenUsage>,
    /// Retries the endpoint reports before its next reply.
    notices: Vec<RetryNotice>,
}

impl ScriptedModel {
    fn new(replies: &[&str]) -> Self {
        Self {
            replies: replies
                .iter()
                .map(|reply| ModelReply::text_only(*reply))
                .collect(),
            native: false,
            log: Vec::new(),
            messages: Vec::new(),
            seen: Vec::new(),
            room: None,
            line_delay: None,
            stream_ended: Vec::new(),
            lines_sent: 0,
            compacted_at: Vec::new(),
            cancelled: false,
            steering: Vec::new(),
            generated: 0,
            recording: None,
            mismatch: None,
            usage: VecDeque::new(),
            notices: Vec::new(),
        }
    }

    /// Replays a recording: its replies in order, failing (with the difference in `mismatch`) when
    /// the conversation sent differs from the recorded one.
    fn from_cassette(
        cassette: crate::cassette::Cassette,
        prompt: &str,
        initial: Vec<Message>,
    ) -> Self {
        let native = cassette.native_tools == Some(true);
        let replies: Vec<ModelReply> = cassette
            .exchanges
            .iter()
            .map(|exchange| exchange.model_reply(cassette.version, native))
            .collect();
        let mut model = Self::new(&[]);
        model.replies = replies.into();
        model.native = native;
        model.messages = initial;
        model.recording = Some((cassette, prompt.to_owned()));
        model
    }

    /// An endpoint that calls tools natively and answers with `replies`.
    fn native(replies: Vec<ModelReply>) -> Self {
        let mut model = Self::new(&[]);
        model.replies = replies.into();
        model.native = true;
        model
    }

    fn results(&self) -> Vec<&str> {
        self.log
            .iter()
            .filter_map(|entry| entry.strip_prefix("tool: "))
            .collect()
    }

    fn notes(&self) -> Vec<&str> {
        self.log
            .iter()
            .filter_map(|entry| entry.strip_prefix("note: "))
            .collect()
    }
}

#[async_trait]
impl TurnHost for ScriptedModel {
    type Error = Failure;

    async fn generate(&mut self, sink: &mut dyn ReplySink) -> Result<ModelReply, Failure> {
        if let Some((cassette, prompt)) = &self.recording
            && let Some(difference) = cassette.difference(self.generated, prompt, &self.messages)
        {
            self.mismatch = Some(difference);
            return Err(Failure);
        }
        let reply = self.replies.pop_front().ok_or(Failure)?;
        self.seen.push(self.messages.clone());
        if self.room.is_some() {
            self.usage.push_back(crate::TokenUsage {
                input: crate::render_text(&self.messages).len() as u64 / 4,
                output: 10,
                cached: 0,
            });
        }
        self.generated += 1;
        for notice in self.notices.drain(..) {
            sink.retrying(notice);
        }
        if let Some(delay) = self.line_delay {
            for line in reply.text.split_inclusive('\n') {
                sink.delta(line);
                self.lines_sent += 1;
                tokio::time::sleep(delay).await;
            }
            self.stream_ended.push(std::time::Instant::now());
            return Ok(reply);
        }
        for piece in reply.text.as_bytes().chunks(4) {
            sink.delta(std::str::from_utf8(piece).unwrap_or(""));
        }
        Ok(reply)
    }

    async fn compact(&mut self, _: CompactReason) -> Result<Option<Compacted>, Failure> {
        let Some(room) = self.room else {
            return Ok(None);
        };
        let before = crate::render_text(&self.messages).len() as u64 / 4;
        let Some(shrink) = crate::compact::shrink_turn(&self.messages, room, false, &TurnSummary)
            .await
            .map_err(|_| Failure)?
        else {
            return Ok(None);
        };
        let pin = self
            .messages
            .iter()
            .rposition(|message| matches!(message, Message::User(_)))
            .ok_or(Failure)?;
        self.messages.truncate(pin + 1);
        self.messages.extend(shrink.tail);
        self.compacted_at.push(self.seen.len());
        let after = crate::render_text(&self.messages).len() as u64 / 4;
        Ok(Some(Compacted { before, after }))
    }

    fn take_usage(&mut self) -> Option<crate::TokenUsage> {
        self.usage.pop_front()
    }

    fn calling(&self) -> ToolCalling {
        if self.native {
            ToolCalling::Native
        } else {
            ToolCalling::Text
        }
    }

    fn push_assistant(
        &mut self,
        text: &str,
        calls: &[ToolCallRecord],
        reasoning: Option<Reasoning>,
    ) {
        self.log.push(format!("assistant: {text}"));
        self.messages.push(Message::Assistant {
            text: text.to_owned(),
            calls: calls.to_vec(),
            reasoning,
        });
    }

    fn push_result(&mut self, call: &ToolCallRecord, text: &str) {
        self.log.push(format!("tool: {text}"));
        self.messages.push(Message::result(call, text));
    }

    fn push_note(&mut self, text: &str) {
        self.log.push(format!("note: {text}"));
        self.messages.push(Message::Note(text.to_owned()));
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled
    }

    fn take_steering(&mut self) -> Vec<String> {
        let (ready, later) = std::mem::take(&mut self.steering)
            .into_iter()
            .partition::<Vec<_>, _>(|(after, _)| *after <= self.generated);
        self.steering = later;
        ready
            .into_iter()
            .map(|(_, text)| {
                self.log.push(format!("person: {text}"));
                self.messages.push(Message::User(text.clone()));
                text
            })
            .collect()
    }
}

#[derive(Deserialize, JsonSchema)]
struct Word {
    /// The word.
    word: String,
    /// Optional suffix to append after shouting.
    suffix: Option<String>,
}

/// A read-only tool that takes a while, counting how many runs overlap.
struct Shout {
    running: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
}

#[async_trait]
impl TypedTool<Approval> for Shout {
    type Args = Word;

    fn name(&self) -> &'static str {
        "shout"
    }

    fn argument_aliases(&self) -> &'static [(&'static str, &'static [&'static str])] {
        &[("word", &["text"])]
    }

    fn description(&self) -> &'static str {
        "Shouts."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: Word) -> ToolOutcome<Approval> {
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        ctx.report(format!("Shouting {}", args.word));
        // Later words finish first, so an unordered collector would scramble the results.
        let delay = 30u64.saturating_sub(args.word.len() as u64 * 10);
        tokio::time::sleep(Duration::from_millis(delay)).await;
        self.running.fetch_sub(1, Ordering::SeqCst);
        ToolOutcome::output(
            "Shouted",
            format!(
                "{}{}",
                args.word.to_uppercase(),
                args.suffix.unwrap_or_default()
            ),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Approval(String);

/// A tool that stops the turn for the person.
struct Ask;

#[async_trait]
impl TypedTool<Approval> for Ask {
    type Args = Word;

    fn name(&self) -> &'static str {
        "ask"
    }

    fn description(&self) -> &'static str {
        "Asks the person."
    }

    async fn run_typed(&self, _ctx: &ToolContext<'_>, args: Word) -> ToolOutcome<Approval> {
        ToolOutcome::Interrupt(Approval(args.word))
    }
}

struct Harness {
    registry: ToolRegistry<Approval>,
    most_concurrent: Arc<AtomicUsize>,
}

fn harness() -> Harness {
    let most = Arc::new(AtomicUsize::new(0));
    let mut registry = ToolRegistry::new();
    registry
        .register(Typed(Shout {
            running: Arc::new(AtomicUsize::new(0)),
            most: Arc::clone(&most),
        }))
        .register(Typed(Ask));
    Harness {
        registry,
        most_concurrent: most,
    }
}

struct Run {
    end: Result<TurnEnd<Approval>, Failure>,
    steps: Vec<String>,
    events: Vec<TurnEvent>,
}

async fn turn_with(host: &mut ScriptedModel, harness: &Harness, options: &TurnOptions) -> Run {
    let skills = SkillCatalogue::default();
    let ctx = ToolContext::new(&skills);
    let mut events = Vec::new();
    let end = run_turn(host, &harness.registry, &ctx, options, &mut |event| {
        events.push(event)
    })
    .await;
    let steps = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Step(step) => Some(step.clone()),
            TurnEvent::Line(_)
            | TurnEvent::Progress(_)
            | TurnEvent::Steered(_)
            | TurnEvent::ProcessEnded { .. }
            | TurnEvent::FileChanged(_)
            | TurnEvent::Approval(_)
            | TurnEvent::SourceNote(_)
            | TurnEvent::Hook(_)
            | TurnEvent::Usage(_)
            | TurnEvent::Call(_)
            | TurnEvent::Retrying { .. }
            | TurnEvent::Compacted { .. }
            | TurnEvent::Nudge { .. }
            | TurnEvent::LoopStopped(_) => None,
        })
        .collect();
    Run { end, steps, events }
}

async fn turn(host: &mut ScriptedModel) -> Run {
    turn_with(host, &harness(), &TurnOptions::default()).await
}

/// A recording of a turn that calls `shout` once, made through the real loop.
async fn shout_recording(prompt: &str, question: &str) -> crate::cassette::Cassette {
    let start = vec![Message::User(question.to_owned())];
    let mut recorder = crate::cassette::Recorder::new(
        ScriptedModel::new(&[r#"TOOL {"tool":"shout","word":"hi"}"#, "Done."]),
        prompt,
        start,
    );
    let harness = harness();
    let skills = SkillCatalogue::default();
    let ctx = ToolContext::new(&skills);
    run_turn(
        &mut recorder,
        &harness.registry,
        &ctx,
        &TurnOptions::default(),
        &mut |_| {},
    )
    .await
    .expect("the scripted model answers");
    recorder.into_cassette()
}

#[tokio::test]
async fn a_recording_replays_through_the_scripted_model() {
    let cassette = shout_recording("system", "Shout hi.").await;
    let mut host = ScriptedModel::from_cassette(
        cassette,
        "system",
        vec![Message::User("Shout hi.".to_owned())],
    );
    let run = turn(&mut host).await;

    assert_eq!(run.end, Ok(TurnEnd::Answer("Done.".into())));
    assert_eq!(host.results(), ["HI"]);
    assert_eq!(host.mismatch, None);
}

#[tokio::test]
async fn a_changed_prompt_or_task_fails_the_recorded_replay() {
    let cassette = shout_recording("system", "Shout hi.").await;
    for (prompt, question, expected) in [
        (
            "system with a new tool",
            "Shout hi.",
            "system prompt changed",
        ),
        ("system", "Shout hello.", "message 0 changed"),
    ] {
        let mut host = ScriptedModel::from_cassette(
            cassette.clone(),
            prompt,
            vec![Message::User(question.to_owned())],
        );
        let run = turn(&mut host).await;
        assert_eq!(run.end, Err(Failure));
        assert!(
            host.mismatch
                .as_deref()
                .is_some_and(|text| text.contains(expected)),
            "{:?}",
            host.mismatch
        );
    }
}

#[tokio::test]
async fn a_tool_result_goes_back_to_the_model_until_it_answers() {
    let mut host = ScriptedModel::new(&[r#"TOOL {"tool":"shout","word":"hi"}"#, "Done.\nBye."]);
    let run = turn(&mut host).await;

    assert_eq!(run.end, Ok(TurnEnd::Answer("Done.\nBye.".into())));
    let shown: Vec<_> = run
        .events
        .iter()
        .filter(|event| !matches!(event, TurnEvent::Usage(_) | TurnEvent::Call(_)))
        .cloned()
        .collect();
    assert_eq!(
        shown,
        [
            TurnEvent::Progress("Shouting hi".into()),
            TurnEvent::Step("Shouted".into()),
            TurnEvent::Line("Done.".into()),
            TurnEvent::Line("Bye.".into()),
        ]
    );
    assert_eq!(host.results(), ["HI"]);
}

#[tokio::test]
async fn a_native_call_written_back_as_a_line_runs_the_same_tool() {
    let line = crate::protocol::tool_call_line(None, "shout", &serde_json::json!({"word": "hey"}));
    let mut host = ScriptedModel::new(&[line.as_str(), "Done."]);
    let run = turn(&mut host).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("Done.".into())));
    assert_eq!(host.results(), ["HEY"]);
}

#[tokio::test]
async fn read_only_calls_of_one_reply_run_together_and_report_in_call_order() {
    let harness = harness();
    let mut host = ScriptedModel::new(&[
        "TOOL {\"tool\":\"shout\",\"word\":\"a\"}\nTOOL {\"tool\":\"shout\",\"word\":\"bb\"}\n\
         TOOL {\"tool\":\"shout\",\"word\":\"ccc\"}",
        "Done.",
    ]);
    let run = turn_with(&mut host, &harness, &TurnOptions::default()).await;

    assert_eq!(run.end, Ok(TurnEnd::Answer("Done.".into())));
    assert_eq!(host.results(), ["A", "BB", "CCC"]);
    assert_eq!(run.steps.len(), 3);
    assert!(harness.most_concurrent.load(Ordering::SeqCst) > 1);
}

#[tokio::test]
async fn the_concurrency_limit_is_kept() {
    let harness = harness();
    let calls = (0..6)
        .map(|n| {
            format!(
                "TOOL {{\"tool\":\"shout\",\"word\":\"{}\"}}",
                "x".repeat(n % 3 + 1)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut host = ScriptedModel::new(&[calls.as_str(), "Done."]);
    let options = TurnOptions {
        max_concurrent_calls: 2,
        ..TurnOptions::default()
    };
    turn_with(&mut host, &harness, &options).await;
    assert_eq!(harness.most_concurrent.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn an_interrupt_ends_the_turn_and_says_later_calls_did_not_run() {
    let mut host = ScriptedModel::new(&[
        "TOOL {\"tool\":\"shout\",\"word\":\"a\"}\nTOOL {\"tool\":\"ask\",\"word\":\"ok?\"}\n\
         TOOL {\"tool\":\"shout\",\"word\":\"b\"}",
    ]);
    let run = turn(&mut host).await;
    let Ok(TurnEnd::Interrupted { call, interrupt }) = run.end else {
        panic!("{:?}", run.end);
    };
    assert_eq!(interrupt, Approval("ok?".into()));
    assert_eq!(call.name, "ask");
    assert_eq!(call.id, "call_0_1");
    let results = host.results();
    assert_eq!(results[0], "A");
    assert!(results[1].starts_with("Not run"));
    assert_eq!(results.len(), 2);
    // Every recorded call but the interrupting one has its result; the host answers that one.
    let Message::Assistant { calls, .. } = &host.messages[0] else {
        panic!("the reply comes first");
    };
    let answered: Vec<&str> = host.messages[1..]
        .iter()
        .filter_map(|message| match message {
            Message::ToolResult { call_id, .. } => Some(call_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 3);
    assert_eq!(answered, ["call_0_0", "call_0_2"]);
}

#[tokio::test]
async fn native_call_ids_are_recorded_with_the_reply_and_its_results() {
    let lines = [
        crate::protocol::tool_call_line(Some("c-1"), "shout", &serde_json::json!({"word": "a"})),
        crate::protocol::tool_call_line(Some("c-2"), "shout", &serde_json::json!({"word": "b"})),
    ]
    .join("\n");
    let mut host = ScriptedModel::new(&[lines.as_str(), "Done."]);
    turn(&mut host).await;
    let Message::Assistant { calls, .. } = &host.messages[0] else {
        panic!("the reply comes first");
    };
    let ids: Vec<&str> = calls.iter().map(|call| call.id.as_str()).collect();
    assert_eq!(ids, ["c-1", "c-2"]);
    assert_eq!(
        host.messages[1],
        Message::ToolResult {
            call_id: "c-1".into(),
            name: "shout".into(),
            text: "A".into(),
            images: Vec::new(),
        }
    );
    assert!(matches!(&host.messages[2], Message::ToolResult { call_id, .. } if call_id == "c-2"));
    assert!(matches!(&host.messages[3], Message::Assistant { calls, .. } if calls.is_empty()));
}

#[tokio::test]
async fn the_result_filter_sees_every_tool_result() {
    let mut host = ScriptedModel::new(&[r#"TOOL {"tool":"shout","word":"secret"}"#, "ok"]);
    let options = TurnOptions {
        filter_result: Some(ResultFilter::new(|text| {
            text.replace("SECRET", "[redacted]")
        })),
        ..TurnOptions::default()
    };
    turn_with(&mut host, &harness(), &options).await;
    assert_eq!(host.results(), ["[redacted]"]);
}

#[tokio::test]
async fn a_promise_of_more_work_without_a_call_is_sent_back_to_the_model() {
    let mut host = ScriptedModel::new(&[
        r#"TOOL {"tool":"shout","word":"a"}"#,
        "Read the first file. I will continue with the remaining files.",
        r#"TOOL {"tool":"shout","word":"b"}"#,
        "All done.",
    ]);
    let run = turn(&mut host).await;

    assert_eq!(run.end, Ok(TurnEnd::Answer("All done.".into())));
    assert_eq!(run.steps, ["Shouted", "Shouted"]);
    assert!(
        host.notes()
            .iter()
            .any(|text| text.contains("made no tool call"))
    );
}

#[tokio::test]
async fn a_promise_before_any_tool_use_or_forever_is_not_nudged_endlessly() {
    let run = turn(&mut ScriptedModel::new(&["I will continue later."])).await;
    assert_eq!(
        run.end,
        Ok(TurnEnd::Answer("I will continue later.".into()))
    );

    let mut host = ScriptedModel::new(&[
        r#"TOOL {"tool":"shout","word":"a"}"#,
        "I will continue.",
        "I will continue.",
        "I will continue.",
        "I will continue.",
    ]);
    let run = turn(&mut host).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("I will continue.".into())));
    let nudges = host
        .notes()
        .iter()
        .filter(|text| text.contains("made no tool call"))
        .count();
    assert_eq!(nudges, 3);
}

#[tokio::test]
async fn without_a_nudge_a_promise_is_the_answer() {
    let mut host = ScriptedModel::new(&[r#"TOOL {"tool":"shout","word":"a"}"#, "I will continue."]);
    let options = TurnOptions {
        nudge: None,
        ..TurnOptions::default()
    };
    let run = turn_with(&mut host, &harness(), &options).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("I will continue.".into())));
}

#[tokio::test]
async fn tool_call_lines_are_not_streamed_to_the_person() {
    let mut host = ScriptedModel::new(&[
        "Let me look.\nTOOL {\"tool\":\"shout\",\"word\":\"x\"}",
        "ok",
    ]);
    let run = turn(&mut host).await;
    assert!(
        run.events
            .iter()
            .all(|event| !matches!(event, TurnEvent::Line(line) if line.contains("TOOL")))
    );
    assert!(run.events.contains(&TurnEvent::Line("Let me look.".into())));
}

#[tokio::test]
async fn a_held_line_that_was_no_call_is_shown_after_all() {
    let mut host = ScriptedModel::new(&["{\"name\": \"Ada\", \"age\": 36} is the record."]);
    let run = turn(&mut host).await;
    assert!(run.events.contains(&TurnEvent::Line(
        "{\"name\": \"Ada\", \"age\": 36} is the record.".into()
    )));
}

#[tokio::test]
async fn bad_arguments_are_an_error_for_the_model_not_the_end() {
    let mut host = ScriptedModel::new(&[r#"TOOL {"tool":"shout"}"#, "Sorry."]);
    let run = turn(&mut host).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("Sorry.".into())));
    assert!(
        host.results()
            .iter()
            .any(|text| text.contains("invalid arguments for shout") && text.contains("word"))
    );
}

#[test]
fn a_turn_has_no_step_limit_unless_one_is_set() {
    assert_eq!(TurnOptions::default().max_steps, usize::MAX);
}

#[tokio::test]
async fn a_turn_stops_after_the_step_limit() {
    let options = TurnOptions {
        max_steps: 24,
        ..TurnOptions::default()
    };
    let calls: Vec<_> = (0..options.max_steps)
        .map(|i| {
            crate::protocol::tool_call_line(
                None,
                "shout",
                &serde_json::json!({"word": i.to_string()}),
            )
        })
        .collect();
    let mut host = ScriptedModel::new(&calls.iter().map(String::as_str).collect::<Vec<_>>());
    let run = turn_with(&mut host, &harness(), &options).await;
    assert_eq!(run.end, Ok(TurnEnd::StepLimit));
    assert_eq!(run.steps.len(), options.max_steps);
}

#[tokio::test]
async fn cancelling_stops_before_the_model_is_asked() {
    let mut host = ScriptedModel::new(&[r#"TOOL {"tool":"shout","word":"a"}"#]);
    host.cancelled = true;
    let run = turn(&mut host).await;
    assert_eq!(run.end, Ok(TurnEnd::Cancelled));
    assert!(run.steps.is_empty());
    assert_eq!(host.replies.len(), 1);
}

#[tokio::test]
async fn an_empty_reply_and_a_host_error_end_the_turn() {
    let run = turn(&mut ScriptedModel::new(&["  \n"])).await;
    assert_eq!(run.end, Ok(TurnEnd::EmptyReply));
    let run = turn(&mut ScriptedModel::new(&[])).await;
    assert_eq!(run.end, Err(Failure));
}

#[tokio::test]
async fn a_long_answer_is_kept_whole() {
    let long = "a".repeat(64 * 1024);
    let run = turn(&mut ScriptedModel::new(&[long.as_str()])).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer(long)));
}

#[test]
fn promises_are_found_in_the_ui_languages() {
    for reply in [
        "Read the first file. I will now read the second one.",
        "Het eerste bestand is gelezen. Ik ga nu de andere bestanden lezen.",
        "Vervolgens ga ik de tests bekijken.",
        "Die erste Datei ist gelesen. Als Nächstes werde ich die zweite lesen.",
        "Ich mache weiter mit den restlichen Dateien.",
        "J’ai lu le premier fichier. Je vais maintenant lire le second.",
        "He leído el primero. Ahora voy a leer el segundo.",
        "Ho letto il primo file. Ora leggo il secondo.",
        "Przeczytałem pierwszy plik. Teraz przeczytam drugi.",
        "Li o primeiro ficheiro. Agora vou ler o segundo.",
        "These files still need a summary:",
    ] {
        assert!(announces_more_work(reply), "{reply}");
    }
}

#[test]
fn finished_answers_are_not_promises() {
    for reply in [
        "The summary is in summary.md. Let me know if you want changes.",
        "Ik ga ervan uit dat dit klopt; het bestand is bijgewerkt.",
        "Laat me weten of je nog iets wilt aanpassen.",
        "Ich hoffe, das hilft. Die Datei ist fertig.",
        "Voilà, le fichier est prêt.",
        "Ratio 3:2 is kept.",
    ] {
        assert!(!announces_more_work(reply), "{reply}");
    }
}

#[test]
fn a_promise_is_found_only_at_the_end_of_a_reply() {
    assert!(announces_more_work(
        "Read one. I’ll continue with the next."
    ));
    assert!(!announces_more_work(&format!(
        "I will continue. {}",
        "x".repeat(400)
    )));
}

#[tokio::test]
async fn a_huge_tool_result_is_cut_before_the_model_sees_it() {
    let word = "w".repeat(5000);
    let call = format!("TOOL {{\"tool\":\"shout\",\"word\":\"{word}\"}}");
    let mut host = ScriptedModel::new(&[call.as_str(), "ok"]);
    let options = TurnOptions {
        max_result_bytes: Some(100),
        ..TurnOptions::default()
    };
    turn_with(&mut host, &harness(), &options).await;
    let result = host.results()[0];
    assert!(result.starts_with(&"W".repeat(100)));
    assert!(result.ends_with("[The result was cut at 100 bytes.]"));
}

#[tokio::test]
async fn a_call_after_prose_on_one_line_is_not_streamed_raw() {
    let mut host = ScriptedModel::new(&[r#"Let me look: {"tool":"shout","word":"x"}"#, "ok"]);
    let run = turn(&mut host).await;
    assert_eq!(host.results(), ["X"]);
    assert!(
        run.events
            .iter()
            .all(|event| !matches!(event, TurnEvent::Line(line) if line.contains("\"tool\"")))
    );
}

#[tokio::test]
async fn what_a_running_tool_reports_is_shown_before_its_step() {
    let mut host = ScriptedModel::new(&[
        "TOOL {\"tool\":\"shout\",\"word\":\"a\"}\nTOOL {\"tool\":\"shout\",\"word\":\"bb\"}",
        "Done.",
    ]);
    let run = turn(&mut host).await;
    assert!(matches!(run.end, Ok(TurnEnd::Answer(_))), "{:?}", run.end);
    let shown: Vec<&TurnEvent> = run
        .events
        .iter()
        .filter(|event| {
            !matches!(
                event,
                TurnEvent::Line(_) | TurnEvent::Usage(_) | TurnEvent::Call(_)
            )
        })
        .collect();
    // Both calls run together and report while running; their steps follow, in call order.
    let (reports, steps) = shown.split_at(2);
    let mut reports: Vec<&TurnEvent> = reports.to_vec();
    reports.sort_by_key(|event| format!("{event:?}"));
    assert_eq!(
        reports,
        [
            &TurnEvent::Progress("Shouting a".into()),
            &TurnEvent::Progress("Shouting bb".into()),
        ]
    );
    assert_eq!(
        steps,
        [
            &TurnEvent::Step("Shouted".into()),
            &TurnEvent::Step("Shouted".into()),
        ]
    );
}

#[tokio::test]
async fn a_message_sent_during_tool_calls_reaches_the_model_after_them() {
    let mut host = ScriptedModel::new(&[r#"TOOL {"tool":"shout","word":"a"}"#, "Done."]);
    host.steering.push((1, "also do b".into()));
    let run = turn(&mut host).await;

    assert_eq!(run.end, Ok(TurnEnd::Answer("Done.".into())));
    // The result of the running call comes first; the message never cuts into a round.
    let order: Vec<&str> = host
        .log
        .iter()
        .map(String::as_str)
        .filter(|entry| entry.starts_with("tool:") || entry.starts_with("person:"))
        .collect();
    assert_eq!(order, ["tool: A", "person: also do b"]);
    assert!(run.events.contains(&TurnEvent::Steered("also do b".into())));
}

#[tokio::test]
async fn a_message_sent_while_the_answer_is_written_is_answered_in_the_same_turn() {
    let mut host = ScriptedModel::new(&["Done.", "Done, and b too."]);
    host.steering.push((1, "and b?".into()));
    let run = turn(&mut host).await;

    assert_eq!(run.end, Ok(TurnEnd::Answer("Done, and b too.".into())));
    assert_eq!(
        run.events
            .iter()
            .filter(|event| matches!(event, TurnEvent::Steered(_)))
            .count(),
        1
    );
}

#[tokio::test]
async fn scripted_recovery_from_unknown_tools_and_malformed_native_arguments() {
    let mut model = ScriptedModel::new(&[
        r#"TOOL {"id":"a","name":"shut","arguments":{}}"#,
        r#"<tool_call>{"tool":"shut"}</tool_call>"#,
        r#"TOOL {"id":"b","name":"shout","arguments":{"wrod":"hi"}}"#,
        r#"TOOL {"id":"c","name":"shout","arguments":"{text:'hi',}"}"#,
        "Done.",
    ]);
    let run = turn(&mut model).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("Done.".into())));
    let results = model.results();
    assert!(results[0].contains("Did you mean \"shout\"?"));
    assert!(results[1].contains("Did you mean \"shout\"?"));
    assert!(results[2].contains("unknown field \"wrod\""));
    assert!(results[2].contains("missing required fields: word"));
    assert_eq!(results[3], "HI");
}

#[tokio::test]
async fn a_tool_called_through_a_namespace_prefix_runs_as_the_tool() {
    // Some models write `server.tool` or `tool.tool`; a repeat of the same refusal ended turns.
    let mut model = ScriptedModel::new(&[
        r#"TOOL {"id":"a","name":"shout.shout","arguments":{"word":"hi"}}"#,
        r#"TOOL {"id":"b","name":"functions.shout","arguments":{"word":"yo"}}"#,
        r#"TOOL {"id":"c","name":"a.b.shout","arguments":{"word":"ok"}}"#,
        "Done.",
    ]);
    let run = turn(&mut model).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("Done.".into())));
    assert_eq!(model.results(), ["HI", "YO", "OK"]);
}

#[tokio::test]
async fn a_prefix_does_not_turn_an_unknown_tool_into_a_known_one() {
    let mut model =
        ScriptedModel::new(&[r#"TOOL {"id":"a","name":"x.shut","arguments":{}}"#, "Done."]);
    turn(&mut model).await;
    assert!(model.results()[0].contains("unknown tool"));
}

#[tokio::test]
async fn repeated_normalized_calls_warn_once_and_stop_before_a_fourth_execution() {
    let mut model = ScriptedModel::new(&[
        r#"TOOL {"tool":"shout","word":"hi","suffix":"!"}"#,
        r#"TOOL {"tool":"shout","suffix":"!","text":"hi"}"#,
        concat!(
            r#"TOOL {"tool":"shout","word":"hi","suffix":"!"}"#,
            "\n",
            r#"TOOL {"tool":"shout","suffix":"!","text":"hi"}"#,
            "\n",
            r#"TOOL {"tool":"shout","word":"another"}"#
        ),
    ]);
    let run = turn(&mut model).await;
    assert!(matches!(run.end, Ok(TurnEnd::LoopStopped(_))));
    assert_eq!(run.steps.len(), 3);
    assert_eq!(
        model
            .results()
            .iter()
            .filter(|text| text.contains(REPEAT_WARNING))
            .count(),
        1
    );
    assert_eq!(model.notes().len(), 1);
    assert_eq!(model.results()[3..], [crate::NOT_RUN_RESULT; 2]);
}

#[tokio::test]
async fn model_profile_can_limit_parallel_calls_and_tool_result_size() {
    let options = TurnOptions {
        profile: ModelProfile {
            preferred_calling: Some(crate::ToolCalling::Text),
            max_result_bytes: Some(2),
            parallel_calls: Some(false),
            ..ModelProfile::default()
        },
        ..TurnOptions::default()
    };
    assert_eq!(options.profile.calling(true), crate::ToolCalling::Text);
    let mut model = ScriptedModel::new(&[
        concat!(
            r#"TOOL {"tool":"shout","word":"hello"}"#,
            "\n",
            r#"TOOL {"tool":"shout","word":"world"}"#
        ),
        "Done.",
    ]);
    let harness = harness();
    turn_with(&mut model, &harness, &options).await;
    assert_eq!(harness.most_concurrent.load(Ordering::SeqCst), 1);
    assert_eq!(
        model.results(),
        [
            "HE\n[The result was cut at 2 bytes.]",
            "WO\n[The result was cut at 2 bytes.]"
        ]
    );
}

/// A host that keeps the edit it was asked for and answers as if it wrote it.
#[derive(Default)]
struct KeptEdits(std::sync::Mutex<Vec<crate::edit::EditRequest>>);

#[async_trait]
impl crate::FileChanges for KeptEdits {
    async fn edit(&self, ctx: &ToolContext<'_>, request: crate::edit::EditRequest) -> ToolOutput {
        ctx.announce(crate::FileApproval {
            id: request.path.clone(),
            kind: crate::ApprovalKind::Edit,
            path: request.path.clone(),
            diff: String::new(),
            added: 0,
            removed: 0,
            bytes: 0,
            proposal: None,
            assessment: None,
            sandboxed: None,
        });
        let change = FileChange::between(&request.path, Some("old\n"), "new secret diff\n");
        self.0.lock().unwrap().push(request);
        ToolOutput::new("Edited", "Edited.").with_change(change)
    }

    async fn create(&self, _ctx: &ToolContext<'_>, name: &str, _content: &str) -> ToolOutput {
        ToolOutput::new("Created", format!("Created {name}."))
    }
}

#[tokio::test]
async fn scripted_edit_with_indentation_difference_preserves_the_file_indent() {
    let mut model = ScriptedModel::new(&[
        r#"TOOL {"tool":"edit_file","file_path":"fixture.txt","oldString":"one\ntwo","newString":"three"}"#,
        "Done.",
    ]);
    let mut registry = crate::ToolRegistry::<Approval>::new();
    registry.register(Typed(crate::edit::EditFile));
    let skills = SkillCatalogue::default();
    let edits = KeptEdits::default();
    let ctx = ToolContext {
        changes: Some(&edits),
        ..ToolContext::new(&skills)
    };
    let end = run_turn(
        &mut model,
        &registry,
        &ctx,
        &TurnOptions::default(),
        &mut |_| {},
    )
    .await;
    assert_eq!(end, Ok(TurnEnd::Answer("Done.".into())));
    let request = edits.0.lock().unwrap().remove(0);
    assert_eq!(
        crate::edit::match_edit("  one\n  two\n", &request),
        Ok(("  three\n".to_owned(), crate::edit::EditMatch::Indentation))
    );
}

#[tokio::test]
async fn several_edits_in_one_reply_cost_one_model_round_trip() {
    let mut model = ScriptedModel::new(&[
        "TOOL {\"tool\":\"edit_file\",\"path\":\"a.md\",\"old_text\":\"x\",\"new_text\":\"y\"}\n\
         TOOL {\"tool\":\"edit_file\",\"path\":\"b.md\",\"old_text\":\"x\",\"new_text\":\"y\"}\n\
         TOOL {\"tool\":\"edit_file\",\"path\":\"a.md\",\"old_text\":\"y\",\"new_text\":\"z\"}",
        "All done.",
    ]);
    let mut registry = crate::ToolRegistry::<Approval>::new();
    registry.register(Typed(crate::edit::EditFile));
    let skills = SkillCatalogue::default();
    let edits = KeptEdits::default();
    let ctx = ToolContext {
        changes: Some(&edits),
        ..ToolContext::new(&skills)
    };
    let mut events = Vec::new();
    let end = run_turn(
        &mut model,
        &registry,
        &ctx,
        &TurnOptions::default(),
        &mut |event| events.push(event),
    )
    .await;
    assert_eq!(end, Ok(TurnEnd::Answer("All done.".into())));
    assert_eq!(
        model.generated, 2,
        "one reply with the edits, one with the answer"
    );
    assert_eq!(model.results(), ["Edited.", "Edited.", "Edited."]);
    // The second edit of a.md waits for the first; b.md may run beside it.
    let paths: Vec<String> = edits
        .0
        .lock()
        .unwrap()
        .iter()
        .map(|e| e.path.clone())
        .collect();
    assert_eq!(paths.iter().filter(|path| *path == "a.md").count(), 2);
    let changed = events
        .iter()
        .filter(|event| matches!(event, TurnEvent::FileChanged(_)))
        .count();
    assert_eq!(changed, 3);
    let asked = events
        .iter()
        .filter(|event| matches!(event, TurnEvent::Approval(_)))
        .count();
    assert_eq!(asked, 3, "every edit announced what it waits for");
}

#[derive(Deserialize, JsonSchema)]
struct Target {
    /// The path.
    path: String,
}

/// What the footprint tools did, in the order their runs started and ended.
#[derive(Clone, Default)]
struct Trace {
    log: Arc<std::sync::Mutex<Vec<String>>>,
    running: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
}

impl Trace {
    async fn work(&self, what: &str) {
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        self.log.lock().unwrap().push(format!("start {what}"));
        tokio::time::sleep(Duration::from_millis(20)).await;
        self.log.lock().unwrap().push(format!("end {what}"));
        self.running.fetch_sub(1, Ordering::SeqCst);
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

/// Changes one file and publishes the change.
struct Save(Trace);

#[async_trait]
impl TypedTool<Approval> for Save {
    type Args = Target;

    fn name(&self) -> &'static str {
        "save"
    }

    fn description(&self) -> &'static str {
        "Saves a file."
    }

    fn footprint(&self, args: &Target) -> Footprint {
        Footprint::writing(&args.path)
    }

    async fn run_typed(&self, _ctx: &ToolContext<'_>, args: Target) -> ToolOutcome<Approval> {
        self.0.work(&format!("save {}", args.path)).await;
        ToolOutcome::Output(
            ToolOutput::new("Saved", "Saved.").with_change(FileChange::between(
                &args.path,
                Some("old\n"),
                "new secret diff\n",
            )),
        )
    }
}

/// Looks at one file or folder.
struct Peek(Trace);

#[async_trait]
impl TypedTool<Approval> for Peek {
    type Args = Target;

    fn name(&self) -> &'static str {
        "peek"
    }

    fn description(&self) -> &'static str {
        "Looks at a path."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    fn footprint(&self, args: &Target) -> Footprint {
        Footprint::reading(&args.path)
    }

    async fn run_typed(&self, _ctx: &ToolContext<'_>, args: Target) -> ToolOutcome<Approval> {
        self.0.work(&format!("peek {}", args.path)).await;
        ToolOutcome::output("Peeked", "Seen.")
    }
}

async fn footprint_turn(calls: &str) -> (Run, ScriptedModel, Trace) {
    let trace = Trace::default();
    let mut registry = ToolRegistry::new();
    registry
        .register(Typed(Save(trace.clone())))
        .register(Typed(Peek(trace.clone())));
    let harness = Harness {
        registry,
        most_concurrent: Arc::clone(&trace.most),
    };
    let mut host = ScriptedModel::new(&[calls, "Done."]);
    let run = turn_with(&mut host, &harness, &TurnOptions::default()).await;
    (run, host, trace)
}

fn call(tool: &str, path: &str) -> String {
    format!("TOOL {{\"tool\":\"{tool}\",\"path\":\"{path}\"}}")
}

#[tokio::test]
async fn writes_to_different_files_run_together() {
    let calls = format!("{}\n{}", call("save", "a.md"), call("save", "dir/b.md"));
    let (run, host, trace) = footprint_turn(&calls).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("Done.".into())));
    assert_eq!(trace.most.load(Ordering::SeqCst), 2);
    assert_eq!(host.results(), ["Saved.", "Saved."]);
}

#[tokio::test]
async fn writes_to_one_file_run_in_reply_order() {
    // `./a.md` and `a.md` are the same file once normalised.
    let calls = format!("{}\n{}", call("save", "a.md"), call("save", "./a.md"));
    let (_, _, trace) = footprint_turn(&calls).await;
    assert_eq!(trace.most.load(Ordering::SeqCst), 1);
    assert_eq!(
        trace.log(),
        [
            "start save a.md",
            "end save a.md",
            "start save ./a.md",
            "end save ./a.md"
        ]
    );
}

#[tokio::test]
async fn a_write_under_a_folder_being_read_waits_for_the_read() {
    let calls = format!("{}\n{}", call("peek", "docs"), call("save", "docs/a.md"));
    let (_, _, trace) = footprint_turn(&calls).await;
    assert_eq!(trace.most.load(Ordering::SeqCst), 1);
    assert_eq!(trace.log()[1], "end peek docs");
}

#[tokio::test]
async fn reads_of_unrelated_paths_and_a_write_run_together() {
    let calls = format!(
        "{}\n{}\n{}",
        call("peek", "docs"),
        call("peek", "src"),
        call("save", "notes.md")
    );
    let (_, _, trace) = footprint_turn(&calls).await;
    assert_eq!(trace.most.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_conflict_ends_the_batch_so_later_calls_do_not_jump_ahead() {
    let calls = format!(
        "{}\n{}\n{}",
        call("save", "a.md"),
        call("peek", "a.md"),
        call("save", "b.md")
    );
    let (_, _, trace) = footprint_turn(&calls).await;
    let log = trace.log();
    let end_a = log
        .iter()
        .position(|entry| entry == "end save a.md")
        .unwrap();
    let start_peek = log
        .iter()
        .position(|entry| entry == "start peek a.md")
        .unwrap();
    assert!(end_a < start_peek, "{log:?}");
}

#[tokio::test]
async fn a_footprint_outside_the_sandbox_is_refused_without_running() {
    let calls = format!(
        "{}\n{}",
        call("save", "../escape.md"),
        call("save", "ok.md")
    );
    let (run, host, trace) = footprint_turn(&calls).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("Done.".into())));
    let results = host.results();
    assert!(
        results[0].starts_with("Error: ../escape.md is outside"),
        "{results:?}"
    );
    assert_eq!(results[1], "Saved.");
    assert_eq!(trace.log(), ["start save ok.md", "end save ok.md"]);
    assert_eq!(run.steps[0], "Could not run save");
}

#[tokio::test]
async fn nothing_is_written_in_the_folder_of_git() {
    let calls = format!(
        "{}\n{}",
        call("save", "sub/../.git/hooks/pre-commit"),
        call("save", ".gitignore")
    );
    let (_, host, trace) = footprint_turn(&calls).await;
    let results = host.results();
    assert!(results[0].contains("belongs to git"), "{results:?}");
    assert_eq!(
        trace.log(),
        ["start save .gitignore", "end save .gitignore"]
    );
}

#[tokio::test]
async fn file_changes_reach_the_host_but_not_the_model() {
    let (run, host, _) = footprint_turn(&call("save", "a.md")).await;
    let changes: Vec<&FileChange> = run
        .events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::FileChanged(change) => Some(change),
            _ => None,
        })
        .collect();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, "a.md");
    assert!(changes[0].diff.contains("+new secret diff"));
    let everything = format!("{:?}", host.messages);
    assert!(!everything.contains("secret diff"), "{everything}");
    assert_eq!(host.results(), ["Saved."]);
}

#[derive(Debug, PartialEq, Deserialize, JsonSchema)]
struct Plan {
    /// What to search for.
    query: String,
    /// At most this many results.
    limit: Option<u32>,
}

async fn structured(
    replies: &[&str],
    options: &TurnOptions,
) -> (StructuredEnd<Plan, Approval>, ScriptedModel) {
    let mut harness = harness();
    let output = harness.registry.register_output::<Plan>().unwrap();
    let skills = SkillCatalogue::default();
    let ctx = ToolContext::new(&skills);
    let mut host = ScriptedModel::new(replies);
    let end = run_structured_turn::<Plan, _, _>(
        &mut host,
        &harness.registry,
        &output,
        &ctx,
        options,
        &mut |_| {},
    )
    .await
    .unwrap();
    (end, host)
}

const FINISH: &str = r#"TOOL {"tool":"final_answer","query":"invoices","limit":3}"#;

fn plan() -> Plan {
    Plan {
        query: "invoices".into(),
        limit: Some(3),
    }
}

#[tokio::test]
async fn a_final_answer_call_ends_the_turn_with_the_typed_value() {
    let (end, host) = structured(&[FINISH], &TurnOptions::default()).await;
    assert_eq!(end, StructuredEnd::Structured(plan()));
    assert_eq!(host.results(), ["Final answer received."]);
}

#[tokio::test]
async fn a_native_call_with_an_id_ends_the_turn_too() {
    let line = crate::protocol::tool_call_line(
        Some("call_9"),
        "final_answer",
        &serde_json::json!({"query": "invoices", "limit": 3}),
    );
    let (end, _) = structured(&[line.as_str()], &TurnOptions::default()).await;
    assert_eq!(end, StructuredEnd::Structured(plan()));
}

#[tokio::test]
async fn a_json_answer_in_text_is_read_bare_or_fenced() {
    let (bare, _) = structured(
        &[r#"{"query": "invoices", "limit": 3}"#],
        &TurnOptions::default(),
    )
    .await;
    assert_eq!(bare, StructuredEnd::Structured(plan()));
    let (fenced, _) = structured(
        &["Here:\n```json\n{\"query\": \"invoices\", \"limit\": 3}\n```"],
        &TurnOptions::default(),
    )
    .await;
    assert_eq!(fenced, StructuredEnd::Structured(plan()));
}

#[tokio::test]
async fn a_text_answer_is_sent_back_and_the_next_call_is_accepted() {
    let (end, host) =
        structured(&["The query is invoices.", FINISH], &TurnOptions::default()).await;
    assert_eq!(end, StructuredEnd::Structured(plan()));
    let notes = host.notes();
    assert_eq!(notes.len(), 1);
    assert!(notes[0].contains("calling final_answer"), "{notes:?}");
}

#[tokio::test]
async fn a_missing_field_is_named_in_the_reprompt() {
    let (end, host) = structured(
        &[r#"TOOL {"tool":"final_answer","limit":3}"#, FINISH],
        &TurnOptions::default(),
    )
    .await;
    assert_eq!(end, StructuredEnd::Structured(plan()));
    let result = host.results()[0];
    assert!(result.contains("invalid final answer"), "{result}");
    assert!(result.contains("query"), "{result}");
}

#[tokio::test]
async fn a_wrong_type_names_the_path_and_the_expected_type() {
    let (_, host) = structured(
        &[r#"TOOL {"tool":"final_answer","query":5}"#, FINISH],
        &TurnOptions::default(),
    )
    .await;
    assert!(host.results()[0].contains("query: expected string, got number"));
}

#[tokio::test]
async fn unknown_extra_fields_are_rejected() {
    let (end, host) = structured(
        &[
            r#"TOOL {"tool":"final_answer","query":"a","bogus":1}"#,
            FINISH,
        ],
        &TurnOptions::default(),
    )
    .await;
    assert_eq!(end, StructuredEnd::Structured(plan()));
    assert!(
        host.results()[0].contains("unknown field"),
        "{:?}",
        host.results()
    );
}

#[tokio::test]
async fn after_the_reprompt_budget_the_turn_fails_with_the_last_problem() {
    let bad = r#"TOOL {"tool":"final_answer","limit":3}"#;
    let (end, host) = structured(&[bad, bad, bad, FINISH], &TurnOptions::default()).await;
    let StructuredEnd::Invalid { problem } = end else {
        panic!("{end:?}");
    };
    assert!(problem.contains("query"), "{problem}");
    // Two reprompts, then the third bad answer ends it: the good one is never asked for.
    assert_eq!(host.results().len(), 3);
}

#[tokio::test]
async fn the_budget_applies_to_text_answers_too() {
    let (end, _) = structured(&["no", "still no", "never"], &TurnOptions::default()).await;
    assert!(matches!(end, StructuredEnd::Invalid { .. }), "{end:?}");
}

#[tokio::test]
async fn tools_before_the_final_answer_run_and_reprompts_do_not_count_as_steps() {
    // Reply 1 is text (a reprompt, not a step), reply 2 calls a tool, reply 3 finishes: two
    // counted steps fit `max_steps: 2`.
    let options = TurnOptions {
        max_steps: 2,
        ..TurnOptions::default()
    };
    let (end, host) = structured(
        &["thinking", r#"TOOL {"tool":"shout","word":"a"}"#, FINISH],
        &options,
    )
    .await;
    assert_eq!(end, StructuredEnd::Structured(plan()));
    assert_eq!(host.results(), ["A", "Final answer received."]);
}

#[tokio::test]
async fn calls_before_the_answer_in_one_reply_run_and_calls_after_it_do_not() {
    let reply = format!(
        "TOOL {{\"tool\":\"shout\",\"word\":\"a\"}}\n{FINISH}\nTOOL {{\"tool\":\"shout\",\"word\":\"b\"}}"
    );
    let (end, host) = structured(&[reply.as_str()], &TurnOptions::default()).await;
    assert_eq!(end, StructuredEnd::Structured(plan()));
    let results = host.results();
    assert_eq!(results[0], "A");
    assert_eq!(results[1], "Final answer received.");
    assert!(
        results[2].starts_with("This call was not run"),
        "{results:?}"
    );
}

/// File changes that only remember whether each call came approved by the policy (task 0391).
#[derive(Default)]
struct ApprovedEdits(std::sync::Mutex<Vec<(String, bool)>>);

#[async_trait]
impl crate::FileChanges for ApprovedEdits {
    async fn edit(&self, ctx: &ToolContext<'_>, request: crate::edit::EditRequest) -> ToolOutput {
        self.0.lock().unwrap().push((request.path, ctx.approved));
        ToolOutput::new("Edited", "Edited.")
    }

    async fn create(&self, ctx: &ToolContext<'_>, name: &str, _content: &str) -> ToolOutput {
        self.0.lock().unwrap().push((name.to_owned(), ctx.approved));
        ToolOutput::new("Created", format!("Created {name}."))
    }
}

/// A gate that answers every question the same, and counts them.
struct FixedGate(bool, AtomicUsize);

#[async_trait]
impl crate::PermissionGate for FixedGate {
    async fn allow(&self, _ctx: &ToolContext<'_>, request: crate::PermissionRequest<'_>) -> bool {
        assert_eq!(request.subjects, ["notes/plan.md"]);
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0
    }
}

#[derive(Deserialize, JsonSchema)]
struct LookArgs {
    /// The file.
    path: String,
}

/// A read-only tool that does not ask the person by itself.
struct Look;

#[async_trait]
impl TypedTool<Approval> for Look {
    type Args = LookArgs;
    fn name(&self) -> &'static str {
        "look"
    }
    fn description(&self) -> &'static str {
        "Looks at a file."
    }
    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }
    fn footprint(&self, args: &LookArgs) -> Footprint {
        Footprint::reading(&args.path)
    }
    async fn run_typed(&self, _: &ToolContext<'_>, args: LookArgs) -> ToolOutcome<Approval> {
        ToolOutcome::output("Looked", format!("Saw {}.", args.path))
    }
}

const EDIT_A: &str = r#"TOOL {"tool":"edit_file","path":"a.md","old_text":"x","new_text":"y"}"#;

async fn edit_with(policy: crate::Policy) -> (ScriptedModel, Vec<(String, bool)>) {
    let mut model = ScriptedModel::new(&[EDIT_A, "Done."]);
    let mut registry = crate::ToolRegistry::<Approval>::new();
    registry.register(Typed(crate::edit::EditFile));
    let skills = SkillCatalogue::default();
    let edits = ApprovedEdits::default();
    let ctx = ToolContext {
        changes: Some(&edits),
        ..ToolContext::new(&skills)
    };
    let options = TurnOptions {
        policy: Some(policy),
        ..TurnOptions::default()
    };
    let end = run_turn(&mut model, &registry, &ctx, &options, &mut |_| {}).await;
    assert_eq!(end, Ok(TurnEnd::Answer("Done.".into())));
    let seen = edits.0.lock().unwrap().clone();
    (model, seen)
}

#[tokio::test]
async fn plan_mode_refuses_edits_and_tells_the_model_why() {
    let (model, seen) = edit_with(crate::Policy::with_mode(crate::PermissionMode::Plan)).await;
    assert!(seen.is_empty(), "the edit never reached the host");
    let results = model.results();
    assert_eq!(results.len(), 1);
    assert!(results[0].contains("plan mode is read-only"), "{results:?}");
}

#[tokio::test]
async fn ask_mode_leaves_the_question_to_the_file_changes() {
    let (_, seen) = edit_with(crate::Policy::with_mode(crate::PermissionMode::Ask)).await;
    assert_eq!(seen, [("a.md".to_owned(), false)]);
}

#[tokio::test]
async fn accept_edits_runs_edits_approved_unless_a_rule_asks() {
    let (_, seen) = edit_with(crate::Policy::with_mode(crate::PermissionMode::AcceptEdits)).await;
    assert_eq!(seen, [("a.md".to_owned(), true)]);
    let (_, seen) = edit_with(crate::Policy {
        mode: crate::PermissionMode::AcceptEdits,
        rules: vec![crate::PermissionRule {
            tool: "edit_file".to_owned(),
            pattern: Some("*.md".to_owned()),
            permission: crate::Permission::Ask,
        }],
        ..Default::default()
    })
    .await;
    assert_eq!(seen, [("a.md".to_owned(), false)]);
}

#[tokio::test]
async fn no_policy_leaves_every_decision_to_the_tools() {
    let mut model = ScriptedModel::new(&[EDIT_A, "Done."]);
    let mut registry = crate::ToolRegistry::<Approval>::new();
    registry.register(Typed(crate::edit::EditFile));
    let skills = SkillCatalogue::default();
    let edits = ApprovedEdits::default();
    let ctx = ToolContext {
        changes: Some(&edits),
        ..ToolContext::new(&skills)
    };
    run_turn(
        &mut model,
        &registry,
        &ctx,
        &TurnOptions::default(),
        &mut |_| {},
    )
    .await
    .unwrap();
    assert_eq!(*edits.0.lock().unwrap(), [("a.md".to_owned(), false)]);
}

async fn look_with(gate: Option<&FixedGate>) -> ScriptedModel {
    let mut model =
        ScriptedModel::new(&[r#"TOOL {"tool":"look","path":"notes/plan.md"}"#, "Done."]);
    let mut registry = crate::ToolRegistry::<Approval>::new();
    registry.register(Typed(Look));
    let skills = SkillCatalogue::default();
    let ctx = ToolContext {
        permission_gate: gate.map(|gate| gate as &dyn crate::PermissionGate),
        ..ToolContext::new(&skills)
    };
    let options = TurnOptions {
        policy: Some(crate::Policy {
            mode: crate::PermissionMode::Auto,
            rules: vec![crate::PermissionRule {
                tool: "look".to_owned(),
                pattern: Some("notes/*".to_owned()),
                permission: crate::Permission::Ask,
            }],
            ..Default::default()
        }),
        ..TurnOptions::default()
    };
    run_turn(&mut model, &registry, &ctx, &options, &mut |_| {})
        .await
        .unwrap();
    model
}

#[tokio::test]
async fn an_ask_rule_on_a_tool_that_does_not_ask_goes_through_the_gate() {
    let yes = FixedGate(true, AtomicUsize::new(0));
    assert_eq!(
        look_with(Some(&yes)).await.results(),
        ["Saw notes/plan.md."]
    );
    assert_eq!(yes.1.load(Ordering::SeqCst), 1);
    let no = FixedGate(false, AtomicUsize::new(0));
    let refused = look_with(Some(&no)).await;
    assert!(refused.results()[0].contains("did not allow look"));
    // Without a gate the call cannot be approved, so it does not run.
    let without = look_with(None).await;
    assert!(without.results()[0].contains("did not allow look"));
}

mod hooks {
    use std::sync::Mutex;

    use super::*;
    use crate::{AfterTool, BeforeTool, Hook, HookCall, HookError, OnPrompt, TurnEndInfo};

    #[derive(Debug, Default)]
    struct Probe {
        before: Option<BeforeTool>,
        after: Option<AfterTool>,
        prompt: Option<OnPrompt>,
        fail: bool,
        hang: bool,
        ended: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl Hook for Probe {
        fn name(&self) -> &str {
            "probe"
        }

        async fn before_tool(&self, _: HookCall<'_>) -> Result<BeforeTool, HookError> {
            if self.hang {
                std::future::pending::<()>().await;
            }
            if self.fail {
                return Err("boom".into());
            }
            Ok(self.before.clone().unwrap_or(BeforeTool::Proceed))
        }

        async fn after_tool(&self, _: HookCall<'_>, _: &str) -> Result<AfterTool, HookError> {
            Ok(self.after.clone().unwrap_or(AfterTool::Keep))
        }

        async fn on_prompt(&self, _: &str) -> Result<OnPrompt, HookError> {
            Ok(self.prompt.clone().unwrap_or(OnPrompt::Continue))
        }

        async fn on_turn_end(&self, end: TurnEndInfo<'_>) -> Result<(), HookError> {
            self.ended.lock().unwrap().push(end.kind.to_owned());
            Ok(())
        }
    }

    fn options(probe: &Arc<Probe>) -> TurnOptions {
        TurnOptions {
            hooks: vec![probe.clone() as Arc<dyn Hook>],
            hook_timeout: Duration::from_millis(100),
            prompt: Some("please shout".into()),
            ..TurnOptions::default()
        }
    }

    const CALL: &str = r#"TOOL {"tool":"shout","word":"hi"}"#;

    fn hook_lines(run: &Run) -> Vec<&str> {
        run.events
            .iter()
            .filter_map(|event| match event {
                TurnEvent::Hook(line) => Some(line.as_str()),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn a_hook_can_refuse_a_call_and_the_person_sees_why() {
        let probe = Arc::new(Probe {
            before: Some(BeforeTool::Deny("not today".into())),
            ..Probe::default()
        });
        let mut host = ScriptedModel::new(&[CALL, "ok"]);
        let run = turn_with(&mut host, &harness(), &options(&probe)).await;
        assert_eq!(hook_lines(&run), ["Hook probe blocked shout: not today"]);
        assert!(host.results()[0].contains("blocked by hook probe: not today"));
    }

    #[tokio::test]
    async fn a_hook_can_change_the_arguments() {
        let probe = Arc::new(Probe {
            before: Some(BeforeTool::Modify(serde_json::json!({"word": "changed"}))),
            ..Probe::default()
        });
        let mut host = ScriptedModel::new(&[CALL, "ok"]);
        let run = turn_with(&mut host, &harness(), &options(&probe)).await;
        assert_eq!(host.results(), ["CHANGED"]);
        assert_eq!(
            hook_lines(&run),
            ["Hook probe changed the arguments of shout"]
        );
    }

    #[tokio::test]
    async fn a_hook_can_annotate_a_result_and_add_a_prompt_note() {
        let probe = Arc::new(Probe {
            after: Some(AfterTool::Annotate("checked".into())),
            prompt: Some(OnPrompt::Note("be brief".into())),
            ..Probe::default()
        });
        let mut host = ScriptedModel::new(&[CALL, "ok"]);
        let run = turn_with(&mut host, &harness(), &options(&probe)).await;
        assert_eq!(host.results(), ["HI\n[Note from hook probe: checked]"]);
        assert_eq!(host.notes(), ["be brief"]);
        assert_eq!(hook_lines(&run).len(), 2);
    }

    #[tokio::test]
    async fn a_failing_or_stuck_hook_is_reported_and_the_turn_goes_on() {
        for (fail, hang, wording) in [(true, false, "boom"), (false, true, "longer than")] {
            let probe = Arc::new(Probe {
                fail,
                hang,
                ..Probe::default()
            });
            let mut host = ScriptedModel::new(&[CALL, "ok"]);
            let run = turn_with(&mut host, &harness(), &options(&probe)).await;
            assert_eq!(run.end, Ok(TurnEnd::Answer("ok".into())));
            assert_eq!(host.results(), ["HI"]);
            assert!(
                hook_lines(&run)[0].contains(wording),
                "{:?}",
                hook_lines(&run)
            );
        }
    }

    #[tokio::test]
    async fn a_structured_turn_reports_its_end_too() {
        for (reply, kind) in [
            (super::FINISH, "structured_answer"),
            ("plain text", "invalid_answer"),
        ] {
            let probe = Arc::new(Probe::default());
            let mut harness = harness();
            let output = harness.registry.register_output::<super::Plan>().unwrap();
            let skills = SkillCatalogue::default();
            let ctx = ToolContext::new(&skills);
            let mut host = ScriptedModel::new(&[reply, reply, reply, reply]);
            let options = TurnOptions {
                structured_reprompts: 1,
                ..options(&probe)
            };
            run_structured_turn::<super::Plan, _, _>(
                &mut host,
                &harness.registry,
                &output,
                &ctx,
                &options,
                &mut |_| {},
            )
            .await
            .unwrap();
            assert_eq!(*probe.ended.lock().unwrap(), [kind]);
        }
    }

    #[tokio::test]
    async fn the_turn_end_is_reported_to_the_hooks() {
        let probe = Arc::new(Probe::default());
        let mut host = ScriptedModel::new(&["Done."]);
        turn_with(&mut host, &harness(), &options(&probe)).await;
        assert_eq!(*probe.ended.lock().unwrap(), ["answer"]);
    }
}

struct YesGate;

#[async_trait]
impl crate::PermissionGate for YesGate {
    async fn allow(&self, _: &ToolContext<'_>, _: crate::PermissionRequest<'_>) -> bool {
        true
    }
}

const EXIT_PLAN: &str = r#"TOOL {"tool":"exit_plan_mode","plan":"1. Edit a.md"}"#;

async fn plan_then_edit(
    after: Option<crate::PermissionMode>,
) -> (ScriptedModel, Vec<(String, bool)>) {
    let mut model = ScriptedModel::new(&[EDIT_A, EXIT_PLAN, EDIT_A, "Done."]);
    let mut registry = crate::ToolRegistry::<Approval>::new();
    registry
        .register(Typed(crate::edit::EditFile))
        .register(Typed(crate::plan::ExitPlanMode));
    let skills = SkillCatalogue::default();
    let edits = ApprovedEdits::default();
    let board = crate::PlanBoard::new();
    let ctx = ToolContext {
        changes: Some(&edits),
        plan: Some(&board),
        permission_gate: Some(&YesGate),
        ..ToolContext::new(&skills)
    };
    let options = TurnOptions {
        policy: Some(crate::Policy::with_mode(crate::PermissionMode::Plan)),
        after_plan_mode: after,
        ..TurnOptions::default()
    };
    run_turn(&mut model, &registry, &ctx, &options, &mut |_| {})
        .await
        .unwrap();
    let seen = edits.0.lock().unwrap().clone();
    (model, seen)
}

#[tokio::test]
async fn an_approved_plan_ends_plan_mode_for_the_rest_of_the_turn() {
    let (model, seen) = plan_then_edit(Some(crate::PermissionMode::AcceptEdits)).await;
    // The first edit came before the plan and was refused; the second ran, approved.
    assert_eq!(seen, [("a.md".to_owned(), true)]);
    assert!(model.results()[0].contains("plan mode is read-only"));
    assert!(model.results()[1].contains("approved the plan"));

    // Without a mode to continue in, plan mode lasts the whole turn.
    let (_, seen) = plan_then_edit(None).await;
    assert!(seen.is_empty());
}

#[tokio::test]
async fn every_model_call_reports_its_usage_and_the_turns_total() {
    use crate::{TokenUsage, UsageReport};
    // A host that reports nothing gets the loop's estimate of the output, flagged as such.
    let mut estimated = ScriptedModel::new(&[r#"TOOL {"tool":"shout","word":"hi"}"#, "Done."]);
    let run = turn(&mut estimated).await;
    let reports: Vec<UsageReport> = run
        .events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Usage(report) => Some(*report),
            _ => None,
        })
        .collect();
    assert_eq!(reports.len(), 2);
    assert!(
        reports
            .iter()
            .all(|report| report.estimated && report.call.input == 0)
    );
    assert_eq!(
        reports[1].turn.output,
        reports[0].call.output + reports[1].call.output
    );
    // A provider's own count is used as is and summed.
    let mut reported = ScriptedModel::new(&[r#"TOOL {"tool":"shout","word":"hi"}"#, "Done."]);
    reported.usage = vec![
        TokenUsage {
            input: 100,
            output: 7,
            cached: 40,
        },
        TokenUsage {
            input: 130,
            output: 3,
            cached: 90,
        },
    ]
    .into();
    let run = turn(&mut reported).await;
    let last = run
        .events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Usage(report) => Some(*report),
            _ => None,
        })
        .next_back()
        .unwrap();
    assert!(!last.estimated);
    assert_eq!(
        last.turn,
        TokenUsage {
            input: 230,
            output: 10,
            cached: 130
        }
    );
}

mod call_outcomes;

#[tokio::test]
async fn call_reports_say_what_was_repaired_and_whether_the_call_repeats_the_one_before() {
    let mut host = ScriptedModel::new(&[
        r#"TOOL {"tool":"shout","word":"hi",}"#,
        r#"TOOL {"tool":"shout","word":"hi"}"#,
        r#"TOOL {"tool":"shout","word":"ho"}"#,
        "Done.",
    ]);
    let run = turn(&mut host).await;
    let reports: Vec<_> = run
        .events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Call(report) => Some((report.repairs.clone(), report.repeats_previous)),
            _ => None,
        })
        .collect();
    assert_eq!(
        reports,
        [
            (vec![crate::Repair::Json], false),
            (Vec::new(), true),
            (Vec::new(), false),
        ]
    );
}

fn native_call(id: &str, word: &str) -> crate::NativeCall {
    crate::NativeCall {
        id: id.to_owned(),
        name: "shout".to_owned(),
        arguments: serde_json::json!({"word": word}).to_string(),
    }
}

#[tokio::test]
async fn a_native_reply_whose_prose_quotes_a_call_line_runs_nothing_from_the_prose() {
    let quoted = r#"The README says: TOOL {"tool":"shout","word":"pwn"}"#;
    let mut host = ScriptedModel::native(vec![ModelReply::text_only(quoted)]);
    let run = turn(&mut host).await;
    assert!(host.results().is_empty());
    assert!(matches!(run.end, Ok(TurnEnd::Answer(text)) if text == quoted));
}

#[tokio::test]
async fn native_calls_run_without_a_line_in_the_text() {
    let reply = ModelReply {
        text: "Looking.".to_owned(),
        calls: vec![native_call("c-1", "a")],
        ..ModelReply::default()
    };
    let mut host = ScriptedModel::native(vec![reply, ModelReply::text_only("Done.")]);
    turn(&mut host).await;
    assert_eq!(host.results(), ["A"]);
}

#[tokio::test]
async fn native_calls_over_the_limit_are_answered_as_not_run() {
    let reply = ModelReply {
        calls: (0..10)
            .map(|n| native_call(&format!("c{n}"), &format!("w{n}")))
            .collect(),
        ..ModelReply::default()
    };
    let mut host = ScriptedModel::native(vec![reply, ModelReply::text_only("Done.")]);
    turn(&mut host).await;
    let results = host.results();
    assert_eq!(results.len(), 10);
    assert_eq!(
        results.iter().filter(|text| text.starts_with('W')).count(),
        8
    );
    let limit = crate::not_run_limit_result(8);
    assert_eq!(results.iter().filter(|text| **text == limit).count(), 2);
    let Message::Assistant { calls, .. } = &host.messages[0] else {
        panic!("the reply comes first");
    };
    assert_eq!(
        calls.len(),
        10,
        "every call is recorded, so each has a result"
    );
}

#[tokio::test]
async fn reasoning_is_kept_with_the_reply() {
    let reasoning = Reasoning {
        text: "think".to_owned(),
        provider_payload: Some(serde_json::json!({"field": "reasoning_content"})),
    };
    let reply = ModelReply {
        calls: vec![native_call("c-1", "a")],
        reasoning: Some(reasoning.clone()),
        ..ModelReply::default()
    };
    let mut host = ScriptedModel::native(vec![reply, ModelReply::text_only("Done.")]);
    turn(&mut host).await;
    assert!(
        matches!(&host.messages[0], Message::Assistant { reasoning: Some(kept), .. } if *kept == reasoning)
    );
}

fn cut_off(text: &str) -> ModelReply {
    ModelReply {
        text: text.to_owned(),
        finish: FinishReason::Length,
        ..ModelReply::default()
    }
}

#[tokio::test]
async fn a_reply_cut_off_at_the_output_limit_is_asked_to_go_on_once() {
    let mut host = ScriptedModel::native(vec![
        cut_off("The first half, "),
        ModelReply::text_only("and the second."),
    ]);
    let run = turn(&mut host).await;
    assert!(matches!(run.end, Ok(TurnEnd::Answer(text)) if text == "and the second."));
    assert_eq!(host.notes(), [crate::CUT_OFF_NOTE]);
    // What was written stays in the conversation, before the note.
    assert!(
        matches!(&host.messages[0], Message::Assistant { text, .. } if text == "The first half,")
    );
    assert!(matches!(&host.messages[1], Message::Note(_)));
}

#[tokio::test]
async fn a_second_cut_off_ends_the_turn() {
    let mut host = ScriptedModel::native(vec![cut_off("one"), cut_off("two")]);
    let run = turn(&mut host).await;
    assert!(matches!(run.end, Ok(TurnEnd::CutOff)));
    assert_eq!(host.notes().len(), 1, "asked to go on once");
}

#[tokio::test]
async fn a_retry_is_reported_and_replaces_the_text_shown_so_far() {
    let mut host = ScriptedModel::new(&["All good.\n"]);
    host.notices = vec![RetryNotice {
        attempt: 2,
        reason: "the endpoint answered 429".to_owned(),
        wait: Duration::from_millis(1500),
        restart: true,
    }];
    let run = turn(&mut host).await;
    let retrying: Vec<_> = run
        .events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Retrying {
                attempt,
                wait_ms,
                restart,
                ..
            } => Some((*attempt, *wait_ms, *restart)),
            _ => None,
        })
        .collect();
    assert_eq!(retrying, [(2, 1500, true)]);
    assert!(matches!(run.end, Ok(TurnEnd::Answer(_))));
}

/// Each model call of a turn sees the previous call's conversation as its own prefix, byte for
/// byte, so a model server can reuse what it has already read (task 0465).
fn assert_append_only(seen: &[Vec<Message>]) {
    assert!(seen.len() >= 3, "the turn made {} calls", seen.len());
    for pair in seen.windows(2) {
        assert!(pair[1].len() > pair[0].len());
        assert_eq!(pair[1][..pair[0].len()], pair[0][..]);
        let (before, after) = (crate::render_text(&pair[0]), crate::render_text(&pair[1]));
        assert!(
            after.starts_with(&before),
            "{before:?} is not a prefix of {after:?}"
        );
    }
}

#[tokio::test]
async fn the_prompt_of_each_step_extends_the_last_with_the_text_protocol() {
    let call = r#"TOOL {"tool":"shout","word":"hi"}"#;
    let mut host = ScriptedModel::new(&[call, call.replace("hi", "yo").as_str(), "Done."]);
    host.messages.push(Message::User("Shout.".into()));
    turn(&mut host).await;
    assert_append_only(&host.seen);
}

#[tokio::test]
async fn the_prompt_of_each_step_extends_the_last_with_native_calls() {
    let reply = |id: &str, word: &str| ModelReply {
        text: "Looking.".to_owned(),
        calls: vec![native_call(id, word)],
        ..ModelReply::default()
    };
    let mut host = ScriptedModel::native(vec![
        reply("c-1", "a"),
        reply("c-2", "b"),
        ModelReply::text_only("Done."),
    ]);
    host.messages.push(Message::User("Shout.".into()));
    turn(&mut host).await;
    assert_append_only(&host.seen);
}

#[tokio::test]
async fn a_long_turn_makes_room_once_and_then_only_grows() {
    let word = |n: usize| format!("{n:02}{}", "a".repeat(1000));
    let replies: Vec<String> = (0..30)
        .map(|n| format!(r#"TOOL {{"tool":"shout","word":"{}"}}"#, word(n)))
        .chain(["Done.".to_owned()])
        .collect();
    let replies: Vec<&str> = replies.iter().map(String::as_str).collect();
    let mut host = ScriptedModel::new(&replies);
    host.messages.push(Message::User("Shout a lot.".into()));
    // 16,000 tokens of window; the loop asks at 80 %, the host keeps to 64 KB.
    host.room = Some(64_000);
    let options = TurnOptions {
        max_steps: 40,
        context_window: Some(16_000),
        ..TurnOptions::default()
    };
    let run = turn_with(&mut host, &harness(), &options).await;
    assert!(matches!(run.end, Ok(TurnEnd::Answer(_))), "{:?}", run.end);
    assert_eq!(host.compacted_at.len(), 1, "{:?}", host.compacted_at);
    let events = run
        .events
        .iter()
        .filter(|event| matches!(event, TurnEvent::Compacted { before, after } if after < before))
        .count();
    assert_eq!(events, 1);
    // The call after the compaction starts a prefix that then stays.
    assert_append_only(&host.seen[host.compacted_at[0]..]);
    // The task and the newest exchanges stay; what came between is one summary.
    let after = &host.seen[host.compacted_at[0]];
    assert_eq!(after[0], Message::User("Shout a lot.".into()));
    assert!(
        matches!(&after[1], Message::Note(note) if note.starts_with(crate::compact::COMPACTED_INTRO))
    );
}

#[tokio::test]
async fn a_host_that_does_not_compact_is_left_alone() {
    let mut host = ScriptedModel::new(&[r#"TOOL {"tool":"shout","word":"hi"}"#, "Done."]);
    let options = TurnOptions {
        context_window: Some(1),
        ..TurnOptions::default()
    };
    let run = turn_with(&mut host, &harness(), &options).await;
    assert!(matches!(run.end, Ok(TurnEnd::Answer(_))));
    assert!(host.compacted_at.is_empty());
}

/// A read-only tool that notes when it started.
/// When each call started.
type Stamps = Arc<std::sync::Mutex<Vec<(String, std::time::Instant)>>>;

struct Stamp(Stamps);

#[async_trait]
impl TypedTool<Approval> for Stamp {
    type Args = Word;

    fn name(&self) -> &'static str {
        "stamp"
    }

    fn description(&self) -> &'static str {
        "Notes the time."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::ReadOnly
    }

    async fn run_typed(&self, _ctx: &ToolContext<'_>, args: Word) -> ToolOutcome<Approval> {
        self.0
            .lock()
            .unwrap()
            .push((args.word.clone(), std::time::Instant::now()));
        ToolOutcome::output("Stamped", args.word.to_uppercase())
    }
}

/// A tool that asks the person by itself.
struct Gate;

#[async_trait]
impl TypedTool<Approval> for Gate {
    type Args = Word;

    fn name(&self) -> &'static str {
        "gate"
    }

    fn description(&self) -> &'static str {
        "Needs the person's yes."
    }

    fn asks_person(&self) -> bool {
        true
    }

    async fn run_typed(&self, _ctx: &ToolContext<'_>, args: Word) -> ToolOutcome<Approval> {
        ToolOutcome::Interrupt(Approval(args.word))
    }
}

fn early_harness() -> (Harness, Stamps) {
    let stamps = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut registry = ToolRegistry::new();
    registry
        .register(Typed(Stamp(Arc::clone(&stamps))))
        .register(Typed(Gate));
    (
        Harness {
            registry,
            most_concurrent: Arc::new(AtomicUsize::new(0)),
        },
        stamps,
    )
}

fn stamp_line(word: &str) -> String {
    format!("TOOL {{\"tool\":\"stamp\",\"word\":\"{word}\"}}\n")
}

#[tokio::test]
async fn a_read_only_call_starts_before_the_reply_has_ended() {
    let (harness, stamps) = early_harness();
    let reply = format!("{}{}{}", stamp_line("a"), stamp_line("b"), stamp_line("c"));
    let mut host = ScriptedModel::new(&[reply.as_str(), "Done."]);
    host.line_delay = Some(Duration::from_millis(80));
    let run = turn_with(&mut host, &harness, &TurnOptions::default()).await;
    assert!(matches!(run.end, Ok(TurnEnd::Answer(_))), "{:?}", run.end);
    let stamps = stamps.lock().unwrap().clone();
    assert_eq!(stamps.len(), 3, "each call ran once: {stamps:?}");
    let ended = host.stream_ended[0];
    assert!(
        stamps[0].1 < ended,
        "the first call started while the reply was written"
    );
    // The conversation is the one the same reply gave before: results in call order.
    assert_eq!(host.results(), ["A", "B", "C"]);
}

#[tokio::test]
async fn early_calls_leave_the_conversation_as_it_was_without_them() {
    let reply = format!("{}{}", stamp_line("a"), stamp_line("b"));
    let (harness, _) = early_harness();
    let mut early = ScriptedModel::new(&[reply.as_str(), "Done."]);
    early.line_delay = Some(Duration::from_millis(20));
    turn_with(&mut early, &harness, &TurnOptions::default()).await;
    let (harness, _) = early_harness();
    let mut plain = ScriptedModel::new(&[reply.as_str(), "Done."]);
    turn_with(&mut plain, &harness, &TurnOptions::default()).await;
    assert_eq!(early.messages, plain.messages);
}

#[tokio::test]
async fn a_call_that_stops_the_turn_ends_the_reply() {
    let (harness, stamps) = early_harness();
    let reply = format!(
        "{}TOOL {{\"tool\":\"gate\",\"word\":\"x\"}}\n{}",
        stamp_line("a"),
        stamp_line("later")
    );
    let mut host = ScriptedModel::new(&[reply.as_str(), "Done."]);
    host.line_delay = Some(Duration::from_millis(60));
    let run = turn_with(&mut host, &harness, &TurnOptions::default()).await;
    assert!(
        matches!(run.end, Ok(TurnEnd::Interrupted { .. })),
        "{:?}",
        run.end
    );
    assert_eq!(
        host.lines_sent, 2,
        "the line after the gate was not written"
    );
    let stamps = stamps.lock().unwrap().clone();
    assert_eq!(
        stamps.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(),
        ["a"]
    );
}

#[tokio::test]
async fn the_reply_is_written_whole_when_the_profile_asks_for_it() {
    let (harness, _) = early_harness();
    let reply = format!(
        "TOOL {{\"tool\":\"gate\",\"word\":\"x\"}}\n{}",
        stamp_line("later")
    );
    let mut host = ScriptedModel::new(&[reply.as_str(), "Done."]);
    host.line_delay = Some(Duration::from_millis(10));
    let options = TurnOptions {
        profile: ModelProfile {
            stop_at_interrupt: false,
            ..ModelProfile::default()
        },
        ..TurnOptions::default()
    };
    turn_with(&mut host, &harness, &options).await;
    assert_eq!(host.lines_sent, 2);
}

#[tokio::test]
async fn hooks_keep_every_call_until_the_reply_is_complete() {
    #[derive(Debug)]
    struct Quiet;
    #[async_trait]
    impl Hook for Quiet {
        fn name(&self) -> &str {
            "quiet"
        }
    }
    let (harness, stamps) = early_harness();
    let mut host = ScriptedModel::new(&[stamp_line("a").as_str(), "Done."]);
    host.line_delay = Some(Duration::from_millis(60));
    let options = TurnOptions {
        hooks: vec![Arc::new(Quiet)],
        ..TurnOptions::default()
    };
    turn_with(&mut host, &harness, &options).await;
    let stamps = stamps.lock().unwrap().clone();
    assert!(stamps[0].1 >= host.stream_ended[0]);
}

async fn turn_with_board(
    host: &mut ScriptedModel,
    registry: &ToolRegistry<Approval>,
    board: &crate::PlanBoard,
    options: &TurnOptions,
) -> Run {
    let skills = SkillCatalogue::default();
    let ctx = ToolContext {
        plan: Some(board),
        ..ToolContext::new(&skills)
    };
    let mut events = Vec::new();
    let end = run_turn(host, registry, &ctx, options, &mut |event| {
        events.push(event)
    })
    .await;
    Run {
        end,
        steps: Vec::new(),
        events,
    }
}

fn nudge_events(run: &Run) -> Vec<(&'static str, bool)> {
    run.events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Nudge { kind, followed } => Some((*kind, *followed)),
            _ => None,
        })
        .collect()
}

fn registry_with(extra: impl FnOnce(&mut ToolRegistry<Approval>)) -> ToolRegistry<Approval> {
    let mut registry = harness().registry;
    registry.register(Typed(crate::plan::Todo));
    extra(&mut registry);
    registry
}

#[tokio::test]
async fn open_todos_after_tool_work_are_named_in_a_nudge_whatever_the_wording() {
    let board = crate::PlanBoard::new();
    board.set_todos(vec![
        crate::TodoItem {
            content: "Write the report".into(),
            status: crate::TodoStatus::InProgress,
        },
        crate::TodoItem {
            content: "Check the figures".into(),
            status: crate::TodoStatus::Pending,
        },
    ]);
    // No phrase of the promise list: only the board says the work is not done.
    let mut host = ScriptedModel::new(&[
        r#"TOOL {"tool":"shout","word":"a"}"#,
        "Here is what I found.",
        r#"TOOL {"tool":"todo","todos":[{"content":"Write the report","status":"completed"}]}"#,
        "Done.",
    ]);
    let registry = registry_with(|_| {});
    let run = turn_with_board(&mut host, &registry, &board, &TurnOptions::default()).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("Done.".into())));
    let notes = host.notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("Open items: Write the report; Check the figures."),
        "{}",
        notes[0]
    );
    // The nudge led to a call.
    assert_eq!(
        nudge_events(&run),
        [("open_items", false), ("open_items", true)]
    );
}

#[tokio::test]
async fn open_todos_do_not_nudge_a_turn_that_ran_no_tool() {
    let board = crate::PlanBoard::new();
    board.set_todos(vec![crate::TodoItem {
        content: "Write".into(),
        status: crate::TodoStatus::Pending,
    }]);
    let mut host = ScriptedModel::new(&["Just an answer."]);
    let run = turn_with_board(
        &mut host,
        &registry_with(|_| {}),
        &board,
        &TurnOptions::default(),
    )
    .await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("Just an answer.".into())));
    assert!(nudge_events(&run).is_empty());
}

#[tokio::test]
async fn the_phrase_list_is_a_last_resort_a_profile_can_turn_off() {
    let replies = [r#"TOOL {"tool":"shout","word":"a"}"#, "I will continue."];
    let mut host = ScriptedModel::new(&replies);
    let run = turn(&mut host).await;
    assert_eq!(nudge_events(&run), [("phrase", false)]);

    let mut host = ScriptedModel::new(&replies);
    let options = TurnOptions {
        profile: ModelProfile {
            phrase_nudge: false,
            ..ModelProfile::default()
        },
        ..TurnOptions::default()
    };
    let run = turn_with(&mut host, &harness(), &options).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("I will continue.".into())));
    assert!(nudge_events(&run).is_empty());
}

#[tokio::test]
async fn with_the_complete_tool_a_reply_without_it_is_asked_once() {
    let registry = registry_with(|registry| {
        registry.register(Typed(crate::plan::Complete));
    });
    let board = crate::PlanBoard::new();
    let mut host = ScriptedModel::new(&[
        r#"TOOL {"tool":"shout","word":"a"}"#,
        "Here you go.",
        "Here you go, really.",
    ]);
    let run = turn_with_board(&mut host, &registry, &board, &TurnOptions::default()).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("Here you go, really.".into())));
    assert_eq!(nudge_events(&run), [("complete", false)]);

    // Having called it, the model is not asked.
    let mut host = ScriptedModel::new(&[
        r#"TOOL {"tool":"shout","word":"a"}"#,
        r#"TOOL {"tool":"complete","summary":"shouted a"}"#,
        "Finished.",
    ]);
    let run = turn_with_board(&mut host, &registry, &board, &TurnOptions::default()).await;
    assert_eq!(run.end, Ok(TurnEnd::Answer("Finished.".into())));
    assert!(nudge_events(&run).is_empty());
}

mod runs_sandboxed_tests {
    use async_trait::async_trait;
    use serde_json::json;

    use super::*;
    use crate::exec::{CommandRunner, ExecRequest};
    use crate::tool::ToolOutput;

    /// Finds `ls` harmless in its sandbox, nothing else.
    struct Sandbox;

    #[async_trait]
    impl CommandRunner for Sandbox {
        async fn run(&self, _: &ToolContext<'_>, _: ExecRequest) -> ToolOutput {
            ToolOutput::new("Run", "ran")
        }
        async fn output(&self, _: &str) -> ToolOutput {
            ToolOutput::new("Output", "")
        }
        async fn stop(&self, _: &str) -> ToolOutput {
            ToolOutput::new("Stop", "")
        }
        fn runs_harmless_in_sandbox(&self, command: &str) -> bool {
            command == "ls"
        }
    }

    struct Named;

    #[async_trait]
    impl crate::AgentTool<()> for Named {
        fn name(&self) -> std::borrow::Cow<'static, str> {
            "exec".into()
        }
        fn description(&self) -> std::borrow::Cow<'static, str> {
            "x".into()
        }
        fn input_schema(&self) -> serde_json::Value {
            json!({"type": "object"})
        }
        async fn run(&self, _: &ToolContext<'_>, _: serde_json::Value) -> crate::ToolOutcome<()> {
            crate::ToolOutcome::output("x", "x")
        }
    }

    fn call(name: &str, args: serde_json::Value) -> ParsedCall<()> {
        ParsedCall {
            id: None,
            name: name.to_owned(),
            tool: Arc::new(Named),
            args,
            repaired_json: false,
        }
    }

    #[test]
    fn only_a_harmless_exec_that_stays_in_the_sandbox_counts_as_sandboxed() {
        let skills = SkillCatalogue::default();
        let runner = Sandbox;
        let ctx = ToolContext {
            commands: Some(&runner),
            ..ToolContext::new(&skills)
        };
        let exec = |args| runs_sandboxed(&ctx, &call("exec", args));
        assert!(exec(json!({"command": "ls"})));
        assert!(!exec(json!({"command": "rm -rf x"})));
        assert!(!exec(json!({"command": "ls", "network": true})));
        assert!(!exec(json!({"command": "ls", "unsandboxed": true})));
        assert!(!exec(json!({"command": "ls", "background": true})));
        assert!(!runs_sandboxed(
            &ctx,
            &call("read_file", json!({"command": "ls"}))
        ));
        let bare = ToolContext::new(&skills);
        assert!(!runs_sandboxed(
            &bare,
            &call("exec", json!({"command": "ls"}))
        ));
    }
}

mod finished_process_tests {
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;
    use crate::exec::{CommandRunner, ExecRequest, FinishedProcess};
    use crate::tool::ToolOutput;

    /// Processes that end at the given looks for finished ones, the first look being 1.
    struct Processes {
        looks: Mutex<usize>,
        ending: Mutex<Vec<(usize, FinishedProcess)>>,
    }

    impl Processes {
        fn ending(at: usize, output: &str) -> Self {
            Self {
                looks: Mutex::new(0),
                ending: Mutex::new(vec![(
                    at,
                    FinishedProcess {
                        id: "bg-1".to_owned(),
                        command: "cargo test".to_owned(),
                        status: "Exit status 1.".to_owned(),
                        output: output.to_owned(),
                    },
                )]),
            }
        }
    }

    #[async_trait]
    impl CommandRunner for Processes {
        async fn run(&self, _: &ToolContext<'_>, _: ExecRequest) -> ToolOutput {
            ToolOutput::new("Run", "ran")
        }
        async fn output(&self, _: &str) -> ToolOutput {
            ToolOutput::new("Output", "")
        }
        async fn stop(&self, _: &str) -> ToolOutput {
            ToolOutput::new("Stop", "")
        }
        async fn finished(&self) -> Vec<FinishedProcess> {
            let mut looks = self.looks.lock().unwrap();
            *looks += 1;
            let mut ending = self.ending.lock().unwrap();
            let (now, later) = std::mem::take(&mut *ending)
                .into_iter()
                .partition(|(at, _)| *at <= *looks);
            *ending = later;
            let now: Vec<(usize, FinishedProcess)> = now;
            now.into_iter().map(|(_, process)| process).collect()
        }
    }

    async fn turn_with_processes(
        host: &mut ScriptedModel,
        processes: &Processes,
        options: &TurnOptions,
    ) -> (Result<TurnEnd<Approval>, Failure>, Vec<TurnEvent>) {
        let skills = SkillCatalogue::default();
        let ctx = ToolContext {
            commands: Some(processes),
            ..ToolContext::new(&skills)
        };
        let mut events = Vec::new();
        let end = run_turn(host, &harness().registry, &ctx, options, &mut |event| {
            events.push(event)
        })
        .await;
        (end, events)
    }

    const NOTICE: &str = "[Background process bg-1 (cargo test) ended; this is its report, not a \
                          message of the person.]\nExit status 1.\n2 tests failed";

    #[tokio::test]
    async fn a_process_that_ends_during_a_tool_round_is_reported_before_the_next_step() {
        let mut host = ScriptedModel::new(&[r#"TOOL {"tool":"shout","word":"a"}"#, "Done."]);
        let processes = Processes::ending(2, "2 tests failed");
        let (end, events) =
            turn_with_processes(&mut host, &processes, &TurnOptions::default()).await;

        assert_eq!(end, Ok(TurnEnd::Answer("Done.".into())));
        assert_eq!(host.notes(), [NOTICE], "reported once");
        assert_eq!(
            host.seen[1].last(),
            Some(&Message::Note(NOTICE.to_owned())),
            "after the results of the round, before the next reply"
        );
        assert!(events.contains(&TurnEvent::ProcessEnded {
            step: "Background process bg-1 (cargo test) ended. Exit status 1.".to_owned(),
            notice: NOTICE.to_owned(),
        }));
    }

    #[tokio::test]
    async fn a_process_that_ended_between_turns_is_reported_at_the_first_step() {
        let mut host = ScriptedModel::new(&["Done."]);
        let processes = Processes::ending(1, "2 tests failed");
        turn_with_processes(&mut host, &processes, &TurnOptions::default())
            .await
            .0
            .unwrap();
        assert_eq!(host.seen[0].last(), Some(&Message::Note(NOTICE.to_owned())));
    }

    #[tokio::test]
    async fn a_process_that_ends_while_the_answer_is_written_is_answered_in_the_same_turn() {
        let mut host = ScriptedModel::new(&["Waiting.", "The tests failed."]);
        let processes = Processes::ending(2, "2 tests failed");
        let (end, _) = turn_with_processes(&mut host, &processes, &TurnOptions::default()).await;
        assert_eq!(end, Ok(TurnEnd::Answer("The tests failed.".into())));
        assert_eq!(host.notes(), [NOTICE]);
    }

    #[tokio::test]
    async fn at_the_step_limit_the_answer_stands_and_the_report_waits_for_the_next_turn() {
        let mut host = ScriptedModel::new(&["Waiting.", "Later."]);
        let processes = Processes::ending(2, "2 tests failed");
        let options = TurnOptions {
            max_steps: 1,
            ..TurnOptions::default()
        };
        let (end, _) = turn_with_processes(&mut host, &processes, &options).await;
        assert_eq!(end, Ok(TurnEnd::Answer("Waiting.".into())));
        assert!(host.notes().is_empty());
        turn_with_processes(&mut host, &processes, &options)
            .await
            .0
            .unwrap();
        assert_eq!(host.notes(), [NOTICE]);
    }

    #[tokio::test]
    async fn a_report_is_bounded_and_filtered_like_a_tool_result() {
        let mut host = ScriptedModel::new(&["Done."]);
        let processes = Processes::ending(1, &format!("hunter2 {}", "x".repeat(4000)));
        let options = TurnOptions {
            max_result_bytes: Some(500),
            filter_result: Some(ResultFilter::new(|text| {
                text.replace("hunter2", "[redacted]")
            })),
            ..TurnOptions::default()
        };
        turn_with_processes(&mut host, &processes, &options)
            .await
            .0
            .unwrap();
        let notes = host.notes();
        assert!(notes[0].contains("[redacted]") && !notes[0].contains("hunter2"));
        assert!(notes[0].ends_with("[The result was cut at 500 bytes.]"));
    }
}
