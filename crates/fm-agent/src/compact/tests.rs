use std::sync::Mutex;

use async_trait::async_trait;

use super::*;
use crate::message::ToolCallRecord;

/// A model that answers with a numbered summary and remembers the prompts.
struct Recorder {
    prompts: Mutex<Vec<String>>,
    fail: bool,
}

impl Recorder {
    fn new() -> Self {
        Self {
            prompts: Mutex::new(Vec::new()),
            fail: false,
        }
    }
}

#[async_trait]
impl SideModel for Recorder {
    fn input_bytes(&self) -> usize {
        64 * 1024
    }

    async fn complete(&self, system: &str, prompt: &str) -> Result<String, SideModelError> {
        assert!(
            system.contains("earlier part of a conversation") || system.contains("earlier steps")
        );
        if self.fail {
            return Err(SideModelError("offline".into()));
        }
        let mut prompts = self.prompts.lock().unwrap();
        prompts.push(prompt.to_owned());
        Ok(format!("summary {}", prompts.len()))
    }
}

/// `count` exchanges: a question, a reply with a call, its result, and an answer.
fn exchanges(count: usize) -> Vec<Message> {
    let mut messages = Vec::new();
    for index in 0..count {
        let call = ToolCallRecord {
            id: format!("c{index}"),
            name: "read_file".into(),
            arguments: serde_json::json!({ "path": format!("f{index}.md") }),
        };
        messages.push(Message::User(format!(
            "question {index} {}",
            "q".repeat(200)
        )));
        messages.push(Message::Assistant {
            text: String::new(),
            calls: vec![call.clone()],
            reasoning: None,
        });
        messages.push(Message::result(&call, "r".repeat(400)));
        messages.push(Message::Assistant {
            text: format!("answer {index}"),
            calls: Vec::new(),
            reasoning: None,
        });
    }
    messages
}

async fn run(messages: &[Message], budget: usize, model: &Recorder) -> Option<Compaction> {
    compact(messages, budget, model, &|_| {}).await.unwrap()
}

#[tokio::test]
async fn a_conversation_within_the_threshold_is_left_alone() {
    let messages = exchanges(2);
    let model = Recorder::new();
    let budget = size(&messages) * 100 / COMPACT_AT_PERCENT + 100;
    assert_eq!(run(&messages, budget, &model).await, None);
    assert!(model.prompts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_oldest_exchanges_are_summarised_and_the_newest_kept_whole() {
    let messages = exchanges(10);
    let model = Recorder::new();
    let budget = size(&messages);
    let compaction = run(&messages, budget, &model).await.unwrap();

    // The cut is at a question, so no call is kept without its reply or result.
    assert!(matches!(messages[compaction.covered], Message::User(_)));
    let kept = &messages[compaction.covered..];
    assert!(size(kept) <= budget / 100 * KEEP_AFTER_COMPACTING_PERCENT);
    assert!(compaction.covered >= 4);
    let prompt = &model.prompts.lock().unwrap()[0];
    assert!(prompt.contains("question 0"));
    assert!(!prompt.contains(&format!("question {}", 9)));
    assert_eq!(
        compaction.message(),
        Message::Note(format!("{COMPACTED_INTRO}\nsummary 1"))
    );
}

#[tokio::test]
async fn an_earlier_summary_is_folded_into_the_next() {
    let first = Compaction {
        summary: "the person wants decoy lessons".into(),
        covered: 0,
    };
    let mut messages = vec![first.message()];
    messages.extend(exchanges(10));
    let model = Recorder::new();
    let compaction = run(&messages, size(&messages), &model).await.unwrap();
    let prompt = &model.prompts.lock().unwrap()[0];
    assert!(
        prompt.contains("the person wants decoy lessons"),
        "{prompt}"
    );
    assert!(compaction.covered > 1);
}

#[tokio::test]
async fn a_failed_summary_is_an_error_for_the_host_to_fall_back_from() {
    let messages = exchanges(10);
    let mut model = Recorder::new();
    model.fail = true;
    let result = compact(&messages, size(&messages), &model, &|_| {}).await;
    assert_eq!(result, Err(SideModelError("offline".into())));
}

#[test]
fn only_one_long_question_leaves_nothing_to_summarise() {
    let messages = vec![Message::User("x".repeat(10_000))];
    assert_eq!(compaction_cut(&messages, 100), 0);
}

#[tokio::test]
async fn a_whole_conversation_is_summarised_for_a_record() {
    let model = Recorder::new();
    let messages = vec![
        Message::User("Person: where are the decoys?".into()),
        Message::Assistant {
            text: "In ./decoys.".into(),
            calls: Vec::new(),
            reasoning: None,
        },
    ];
    let summary = summarize_conversation(&messages, &model, &|_| {})
        .await
        .unwrap();
    assert_eq!(summary, "summary 1");
    assert!(model.prompts.lock().unwrap()[0].contains("where are the decoys?"));

    let failing = Recorder {
        fail: true,
        ..Recorder::new()
    };
    assert!(
        summarize_conversation(&messages, &failing, &|_| {})
            .await
            .is_err()
    );
}

#[tokio::test]
async fn the_providers_count_can_make_a_conversation_due_that_looks_small() {
    let messages = exchanges(10);
    let model = Recorder::new();
    let roomy = size(&messages) * 10;
    assert_eq!(run(&messages, roomy, &model).await, None);
    let compaction = compact_when(&messages, roomy, true, &model, &|_| {})
        .await
        .unwrap()
        .expect("due by the provider's count");
    assert!(compaction.covered > 0);
    assert!(matches!(messages[compaction.covered], Message::User(_)));
}

#[tokio::test]
async fn the_history_helper_announces_a_compaction_only_when_one_is_due() {
    let started = std::sync::atomic::AtomicUsize::new(0);
    let mut on_start = || {
        started.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    };
    let short = exchanges(2);
    let model = Recorder::new();
    let roomy = size(&short) * 100 / COMPACT_AT_PERCENT + 100;
    let outcome = compact_history(&short, roomy, false, &model, &mut on_start).await;
    assert_eq!(outcome, CompactionOutcome::NotNeeded);
    assert_eq!(started.load(std::sync::atomic::Ordering::Relaxed), 0);

    let long = exchanges(10);
    let outcome = compact_history(&long, size(&long), false, &model, &mut on_start).await;
    assert!(matches!(outcome, CompactionOutcome::Compacted(_)));
    assert_eq!(started.load(std::sync::atomic::Ordering::Relaxed), 1);
}

#[tokio::test]
async fn the_providers_token_count_makes_a_short_looking_history_due() {
    let messages = exchanges(10);
    let model = Recorder::new();
    let roomy = size(&messages) * 10;
    assert!(!compaction_due(&messages, roomy, false));
    assert!(compaction_due(&messages, roomy, true));
    let outcome = compact_history(&messages, roomy, true, &model, &mut || {}).await;
    assert!(matches!(outcome, CompactionOutcome::Compacted(_)));
}

#[tokio::test]
async fn a_failed_summary_is_an_outcome_not_an_error_for_hosts() {
    let messages = exchanges(10);
    let mut model = Recorder::new();
    model.fail = true;
    let outcome = compact_history(&messages, size(&messages), false, &model, &mut || {}).await;
    assert_eq!(outcome, CompactionOutcome::Failed);
}

#[test]
fn a_summarised_step_counts_what_the_person_would_recognise() {
    // Each exchange is a question, a call, its result and an answer: two visible messages.
    let messages = exchanges(3);
    assert_eq!(visible_messages(&messages), 6);
    assert_eq!(visible_messages(&messages[..4]), 2);
    // A summary note is not a message the person wrote or received.
    let mut with_summary = vec![
        Compaction {
            summary: "earlier".into(),
            covered: 0,
        }
        .message(),
    ];
    with_summary.extend(exchanges(1));
    assert_eq!(visible_messages(&with_summary), 2);
}

#[test]
fn the_summarised_step_is_worded_the_same_for_every_host() {
    assert_eq!(summarised_step(1), "Summarised 1 earlier message");
    assert_eq!(summarised_step(6), "Summarised 6 earlier messages");
}

fn call(n: usize) -> ToolCallRecord {
    ToolCallRecord {
        id: format!("c{n}"),
        name: "read_file".into(),
        arguments: serde_json::json!({"path": format!("f{n}.txt")}),
    }
}

/// A question, then `count` replies with one call and one result of `size` bytes each.
fn working(count: usize, size: usize) -> Vec<Message> {
    let mut messages = vec![Message::User("Read everything.".into())];
    for n in 0..count {
        messages.push(Message::Assistant {
            text: format!("reading {n}"),
            calls: vec![call(n)],
            reasoning: None,
        });
        messages.push(Message::result(
            &call(n),
            format!("{n} {}", "x".repeat(size)),
        ));
    }
    messages
}

/// A model that must not be asked.
struct Unused;

#[async_trait]
impl SideModel for Unused {
    fn input_bytes(&self) -> usize {
        64 * 1024
    }
    async fn complete(&self, _: &str, _: &str) -> Result<String, SideModelError> {
        panic!("a large result is cut down without a model call");
    }
}

#[tokio::test]
async fn large_old_results_are_cut_to_a_line_before_anything_is_summarised() {
    let messages = working(6, 10_000);
    let shrink = shrink_turn(&messages, 80_000, false, &Unused)
        .await
        .unwrap()
        .unwrap();
    assert!(!shrink.summarised);
    // Four old results are lines, the two newest stay whole; replies and calls are as they were.
    assert_eq!(shrink.tail.len(), 12);
    let sizes: Vec<usize> = shrink
        .tail
        .iter()
        .filter_map(|message| match message {
            Message::ToolResult { text, .. } => Some(text.len()),
            _ => None,
        })
        .collect();
    assert!(sizes[..4].iter().all(|size| *size < 400), "{sizes:?}");
    assert!(sizes[4..].iter().all(|size| *size > 10_000));
    let Message::ToolResult { text, .. } = &shrink.tail[1] else {
        panic!("a result follows its reply");
    };
    assert!(
        text.contains("read_file") && text.contains("f0.txt"),
        "{text}"
    );
}

#[tokio::test]
async fn what_is_still_too_large_is_summarised_but_the_newest_exchanges_stay() {
    let messages = working(8, 3_000);
    let model = Recorder::new();
    let shrink = shrink_turn(&messages, 20_000, false, &model)
        .await
        .unwrap()
        .unwrap();
    assert!(shrink.summarised);
    assert_eq!(shrink.tail.len(), 1 + 4);
    assert!(matches!(&shrink.tail[0], Message::Note(note) if note.starts_with(COMPACTED_INTRO)));
    assert_eq!(shrink.tail[1..], messages[messages.len() - 4..]);
}

#[tokio::test]
async fn a_turn_that_fits_or_has_few_exchanges_is_left_alone() {
    let model = Recorder::new();
    assert_eq!(
        shrink_turn(&working(8, 100), 1_000_000, false, &model)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        shrink_turn(&working(2, 50_000), 1_000, true, &model)
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn a_failing_summary_is_an_error_for_the_host_to_handle() {
    let model = Recorder {
        prompts: Mutex::new(Vec::new()),
        fail: true,
    };
    assert!(
        shrink_turn(&working(8, 3_000), 20_000, false, &model)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn compact_turn_keeps_the_task_and_the_newest_exchanges_and_reports_the_saving() {
    let mut messages = working(8, 3_000);
    let original = messages.clone();
    let model = Recorder::new();
    let done = compact_turn(&messages, 20_000, CompactReason::Size, &model)
        .await
        .unwrap()
        .unwrap();
    assert!(done.summarised);
    assert_eq!(done.pin, 0);
    assert!(done.compacted.after < done.compacted.before);
    done.apply(&mut messages);
    assert_eq!(messages[0], original[0], "the task stays");
    assert!(matches!(&messages[1], Message::Note(note) if note.starts_with(COMPACTED_INTRO)));
    assert_eq!(
        messages[2..],
        original[original.len() - 4..],
        "the last step stays"
    );
}

#[tokio::test]
async fn compact_turn_by_size_waits_for_the_budget_and_by_window_does_not() {
    let messages = working(8, 3_000);
    // Size: under the budget, nothing happens; the model is not asked.
    assert_eq!(
        compact_turn(&messages, 1_000_000, CompactReason::Size, &Unused)
            .await
            .unwrap(),
        None
    );
    // Window: the provider's count says it is full, although the bytes look fine.
    let model = Recorder::new();
    let done = compact_turn(
        &messages,
        1_000_000,
        CompactReason::Window { input: 9_000 },
        &model,
    )
    .await
    .unwrap();
    assert!(done.is_some_and(|done| done.summarised));
}

/// A model whose summary is longer than anything it is given.
struct Wordy;

#[async_trait]
impl SideModel for Wordy {
    fn input_bytes(&self) -> usize {
        64 * 1024
    }
    async fn complete(&self, _: &str, _: &str) -> Result<String, SideModelError> {
        Ok("w".repeat(50_000))
    }
}

#[tokio::test]
async fn compact_turn_does_not_replace_history_with_a_longer_summary() {
    let messages = working(8, 3_000);
    assert_eq!(
        compact_turn(&messages, 20_000, CompactReason::Size, &Wordy)
            .await
            .unwrap(),
        None
    );
}

#[test]
fn options_move_the_thresholds_and_default_to_the_constants() {
    let defaults = CompactionOptions::default();
    assert_eq!(defaults.compact_at_percent, COMPACT_AT_PERCENT);
    assert_eq!(defaults.keep_percent, KEEP_AFTER_COMPACTING_PERCENT);

    let messages = vec![Message::User("x".repeat(500))];
    let budget = 1000;
    // 500 of 1000 bytes: over 40 percent, under the default 80.
    assert!(!needs_compaction(&messages, budget));
    assert!(
        CompactionOptions::new()
            .with_compact_at_percent(40)
            .needs_compaction(&messages, budget)
    );
    assert_eq!(
        CompactionOptions::new()
            .with_compact_at_percent(500)
            .compact_at_percent,
        100
    );
    assert!(CompactionOptions::new().compaction_due(&messages, budget, true));
}
