//! Compaction (task 0353): when a conversation grows past most of its budget, the oldest
//! exchanges are summarised in a model call of their own ([`SideModel`]) and replaced by that
//! summary, instead of being dropped. Like Pi, it starts well before the window is full
//! ([`COMPACT_AT_PERCENT`]): near the end of a window, models get slow and lose track.
//!
//! A summary already at the start of the conversation is part of the oldest exchanges, so the
//! next compaction folds it into the new summary: summaries grow incrementally, they are never
//! rebuilt from the whole history.

use crate::message::{Message, render_text};
use crate::summarize::{SideModel, SideModelError, SummaryTask, summarize};
use crate::turn::{CompactReason, Compacted};

/// Share of the conversation budget, in percent, at which compaction starts.
pub const COMPACT_AT_PERCENT: usize = 80;
/// Share of the budget, in percent, the newest exchanges keep verbatim after compaction.
pub const KEEP_AFTER_COMPACTING_PERCENT: usize = 40;

/// How the summary is introduced to the model.
pub const COMPACTED_INTRO: &str = "Summary of the conversation so far:";

const COMPACT_SYSTEM: &str = "You summarise the earlier part of a conversation between a person \
     and an assistant that uses tools, so the assistant can continue without it. Keep what later \
     turns rely on: the person's goals, decisions and preferences; files, folders and commands \
     that were used and what came of them; findings and figures; open questions and unfinished \
     work. Drop greetings and repetition. Add nothing that is not in the text. Write plain text \
     or simple Markdown, at most 400 words, and answer with the summary only.";

/// The instructions for the summary of the exchanges inside one turn (task 0467): what an agent
/// needs to carry on, in the order it looks for it.
pub const TURN_COMPACT_SYSTEM: &str = "You summarise the earlier steps of a task an assistant is \
     working on with tools, so it can continue without them. Write these sections, in this order, \
     and leave a section out when it has nothing: \
     What the person added meanwhile (in their words); Commands run and their outcome; Files changed; Approaches that failed (dead ends not to \
     try again); Open todos (from the plan, if there is one); Facts still needed (names, paths, \
     figures, findings the next steps rely on). Add nothing that is not in the text. Plain text or \
     simple Markdown, at most 400 words, answer with the summary only.";

/// Results of calls older than this many replies may be cut down to a line (task 0467).
const KEEP_EXCHANGES: usize = 2;
/// A result smaller than this stays as it is: a line would save little.
const STUB_RESULTS_ABOVE: usize = 4 * 1024;

/// What a host tells the person while a compaction runs.
pub const COMPACTION_PROGRESS: &str = "Summarising the earlier conversation";

/// What a host tells the person when the summary could not be made.
pub const COMPACTION_FAILED: &str =
    "Could not summarise the earlier conversation; its oldest part is left out";

/// The step a host shows once a compaction is done: `messages` is how many messages the person
/// wrote or received that the summary now stands for (see [`visible_messages`]).
pub fn summarised_step(messages: usize) -> String {
    if messages == 1 {
        "Summarised 1 earlier message".to_owned()
    } else {
        format!("Summarised {messages} earlier messages")
    }
}

/// How many of `messages` the person would recognise as messages: their own and the assistant's
/// replies, not the calls and results between them or a summary note. The count behind
/// [`summarised_step`] in a host that keeps tool exchanges as messages.
pub fn visible_messages(messages: &[Message]) -> usize {
    messages
        .iter()
        .filter(|message| match message {
            Message::User(_) => true,
            Message::Assistant { calls, .. } => calls.is_empty(),
            _ => false,
        })
        .count()
}

/// A compaction: `summary` replaces the first `covered` messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compaction {
    /// The summary, without [`COMPACTED_INTRO`].
    pub summary: String,
    /// How many leading messages it replaces.
    pub covered: usize,
}

impl Compaction {
    /// The message that takes the place of the covered ones.
    pub fn message(&self) -> Message {
        Message::Note(format!("{COMPACTED_INTRO}\n{}", self.summary.trim()))
    }
}

/// When a conversation is summarised and how much of it is kept: what a host tunes for a model
/// with a small or a large window. The defaults are [`COMPACT_AT_PERCENT`] and
/// [`KEEP_AFTER_COMPACTING_PERCENT`]. Build one with [`CompactionOptions::new`] and the `with_`
/// methods; the struct may gain fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompactionOptions {
    /// Compact when the conversation takes more than this percent of the budget.
    pub compact_at_percent: usize,
    /// Keep about this percent of the budget verbatim when compacting.
    pub keep_percent: usize,
}

impl Default for CompactionOptions {
    fn default() -> Self {
        Self {
            compact_at_percent: COMPACT_AT_PERCENT,
            keep_percent: KEEP_AFTER_COMPACTING_PERCENT,
        }
    }
}

impl CompactionOptions {
    /// The defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Compacts at `percent` of the budget (clamped to 1..=100).
    pub fn with_compact_at_percent(mut self, percent: usize) -> Self {
        self.compact_at_percent = percent.clamp(1, 100);
        self
    }

    /// Keeps `percent` of the budget verbatim (clamped to 1..=99).
    pub fn with_keep_percent(mut self, percent: usize) -> Self {
        self.keep_percent = percent.clamp(1, 99);
        self
    }

    /// Whether `messages` take more than [`compact_at_percent`](Self::compact_at_percent) of
    /// `budget` bytes.
    pub fn needs_compaction(&self, messages: &[Message], budget: usize) -> bool {
        size(messages) > budget / 100 * self.compact_at_percent
    }

    /// Whether a compaction is due: see [`compaction_due`].
    pub fn compaction_due(&self, messages: &[Message], budget: usize, due: bool) -> bool {
        due || self.needs_compaction(messages, budget)
    }
}

/// Whether `messages` take more than [`COMPACT_AT_PERCENT`] of `budget` bytes.
pub fn needs_compaction(messages: &[Message], budget: usize) -> bool {
    CompactionOptions::default().needs_compaction(messages, budget)
}

/// Whether a compaction is due: `messages` take too much of `budget` bytes, or `due` says the
/// provider's own token count found the conversation too long (task 0398).
pub fn compaction_due(messages: &[Message], budget: usize, due: bool) -> bool {
    CompactionOptions::default().compaction_due(messages, budget, due)
}

fn size(messages: &[Message]) -> usize {
    render_text(messages).len()
}

/// Where the kept tail starts: the earliest person message after which the rest fits in `keep`
/// bytes, so a reply is never kept without the question it answers. Falls back to the last person
/// message; `0` when nothing before it can be summarised.
pub fn compaction_cut(messages: &[Message], keep: usize) -> usize {
    let starts: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| matches!(message, Message::User(_)))
        .map(|(index, _)| index)
        .collect();
    let Some(&last) = starts.last() else {
        return 0;
    };
    starts
        .iter()
        .copied()
        .find(|&start| start > 0 && size(&messages[start..]) <= keep)
        .unwrap_or(last)
}

/// Summarises the oldest messages when `messages` need it, keeping about
/// [`KEEP_AFTER_COMPACTING_PERCENT`] of `budget` verbatim. `None` when there is nothing to do.
/// `report` sees progress for a long history, which is summarised in parts.
pub async fn compact(
    messages: &[Message],
    budget: usize,
    model: &dyn SideModel,
    report: &(dyn Fn(String) + Sync),
) -> Result<Option<Compaction>, SideModelError> {
    compact_when(messages, budget, false, model, report).await
}

/// Like [`compact`], and also when `due` says the provider's own token count (see
/// [`needs_compaction_by_tokens`](crate::needs_compaction_by_tokens)) found the conversation
/// too long although its size in bytes looks fine (task 0398). The kept tail is then measured
/// against the conversation's size instead of `budget`, so something is always summarised.
pub async fn compact_when(
    messages: &[Message],
    budget: usize,
    due: bool,
    model: &dyn SideModel,
    report: &(dyn Fn(String) + Sync),
) -> Result<Option<Compaction>, SideModelError> {
    compact_with(
        &CompactionOptions::default(),
        messages,
        budget,
        due,
        model,
        report,
    )
    .await
}

/// Like [`compact_when`], with the thresholds in `options`.
pub async fn compact_with(
    options: &CompactionOptions,
    messages: &[Message],
    budget: usize,
    due: bool,
    model: &dyn SideModel,
    report: &(dyn Fn(String) + Sync),
) -> Result<Option<Compaction>, SideModelError> {
    if !options.compaction_due(messages, budget, due) {
        return Ok(None);
    }
    let budget = if due {
        budget.min(size(messages))
    } else {
        budget
    };
    let covered = compaction_cut(messages, budget / 100 * options.keep_percent);
    if covered == 0 {
        return Ok(None);
    }
    let text = render_text(&messages[..covered]);
    let task = SummaryTask {
        system: COMPACT_SYSTEM,
        name: "the earlier conversation",
        focus: "",
        report,
    };
    let (summary, _) = summarize(&task, model, &text, model.input_bytes().max(4096)).await?;
    let summary = summary.trim();
    if summary.is_empty() {
        return Err(SideModelError(
            "the model wrote an empty summary".to_owned(),
        ));
    }
    Ok(Some(Compaction {
        summary: summary.to_owned(),
        covered,
    }))
}

/// How [`compact_history`] ended.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompactionOutcome {
    /// The conversation is short enough, or nothing before the newest question can be summarised.
    NotNeeded,
    /// The oldest messages were summarised; the host stores the summary in its own way.
    Compacted(Compaction),
    /// The summary could not be made (the model failed or wrote nothing).
    Failed,
}

/// The whole decision for a host: is a compaction due, if so `on_start` runs (the host shows
/// [`COMPACTION_PROGRESS`]), then the oldest messages are summarised. Hosts map the outcome to
/// their own storage and events, and tell a cancelled request from a failure themselves.
pub async fn compact_history(
    messages: &[Message],
    budget: usize,
    due: bool,
    model: &dyn SideModel,
    on_start: &mut (dyn FnMut() + Send),
) -> CompactionOutcome {
    if !compaction_due(messages, budget, due) {
        return CompactionOutcome::NotNeeded;
    }
    on_start();
    match compact_when(messages, budget, due, model, &|_| {}).await {
        Ok(Some(compaction)) => CompactionOutcome::Compacted(compaction),
        Ok(None) => CompactionOutcome::NotNeeded,
        Err(_) => CompactionOutcome::Failed,
    }
}

/// A summary of a whole conversation, for a record of it (task 0358): the same instructions as a
/// compaction, so it keeps goals, decisions, files, commands and open questions; a long
/// conversation is summarised in parts and combined.
pub async fn summarize_conversation(
    messages: &[Message],
    model: &dyn SideModel,
    report: &(dyn Fn(String) + Sync),
) -> Result<String, SideModelError> {
    let text = render_text(messages);
    let task = SummaryTask {
        system: COMPACT_SYSTEM,
        name: "the conversation",
        focus: "",
        report,
    };
    let (summary, _) = summarize(&task, model, &text, model.input_bytes().max(4096)).await?;
    let summary = summary.trim();
    if summary.is_empty() {
        return Err(SideModelError(
            "the model wrote an empty summary".to_owned(),
        ));
    }
    Ok(summary.to_owned())
}

/// What [`shrink_turn`] made of the messages after the person's last message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnShrink {
    /// The messages that replace everything after the last user message.
    pub tail: Vec<Message>,
    /// Whether exchanges were summarised, not only large results cut down.
    pub summarised: bool,
}

/// Makes room inside a turn (task 0467). The person's last message and the newest
/// The newest replies (`KEEP_EXCHANGES`, two) with their results stay as they are. Of the older exchanges, large
/// results are first cut down to a line saying what was read; if that is not enough (`due` says
/// the provider's own count found the window crowded), the older exchanges become one summary
/// note. `None` when nothing could be saved.
///
/// # Errors
///
/// The side model failed or wrote nothing; the host then leaves the conversation as it is.
pub async fn shrink_turn(
    messages: &[Message],
    budget: usize,
    due: bool,
    model: &dyn SideModel,
) -> Result<Option<TurnShrink>, SideModelError> {
    let Some(pin) = messages
        .iter()
        .rposition(|message| matches!(message, Message::User(_)))
    else {
        return Ok(None);
    };
    let tail = &messages[pin + 1..];
    let starts: Vec<usize> = tail
        .iter()
        .enumerate()
        .filter(
            |(_, message)| matches!(message, Message::Assistant { calls, .. } if !calls.is_empty()),
        )
        .map(|(index, _)| index)
        .collect();
    if starts.len() <= KEEP_EXCHANGES {
        return Ok(None);
    }
    let keep_from = starts[starts.len() - KEEP_EXCHANGES];
    let (old, kept) = tail.split_at(keep_from);
    let (stubbed, cut) = stub_results(old);
    let with_stubs: Vec<Message> = messages[..=pin]
        .iter()
        .chain(&stubbed)
        .chain(kept)
        .cloned()
        .collect();
    if !needs_compaction(&with_stubs, budget) && (cut > 0 || !due) {
        return Ok((cut > 0).then(|| TurnShrink {
            tail: stubbed.into_iter().chain(kept.iter().cloned()).collect(),
            summarised: false,
        }));
    }
    let task = SummaryTask {
        system: TURN_COMPACT_SYSTEM,
        name: "the earlier steps",
        focus: "",
        report: &|_| {},
    };
    let (summary, _) = summarize(
        &task,
        model,
        &render_text(&stubbed),
        model.input_bytes().max(4096),
    )
    .await?;
    let summary = summary.trim();
    if summary.is_empty() {
        return Err(SideModelError(
            "the model wrote an empty summary".to_owned(),
        ));
    }
    let note = Message::Note(format!("{COMPACTED_INTRO}\n{summary}"));
    Ok(Some(TurnShrink {
        tail: std::iter::once(note).chain(kept.iter().cloned()).collect(),
        summarised: true,
    }))
}

/// A turn made smaller by [`compact_turn`]: the messages after `pin` (the person's last message)
/// are to be replaced by `tail`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnCompaction {
    /// Index of the person's last message, which stays where it is.
    pub pin: usize,
    /// What replaces every message after it.
    pub tail: Vec<Message>,
    /// Whether exchanges were summarised, not only large results cut down.
    pub summarised: bool,
    /// Estimated tokens before and after.
    pub compacted: Compacted,
}

impl TurnCompaction {
    /// Replaces the messages after the pin in `messages` (the ones [`compact_turn`] was given)
    /// by the new tail.
    pub fn apply(self, messages: &mut Vec<Message>) {
        messages.truncate(self.pin + 1);
        messages.extend(self.tail);
    }
}

/// What a host does when the loop asks it to make room (`TurnHost::compact`, task 0467): decides
/// from `reason` and the size of `messages` against `budget` bytes whether anything is to be done,
/// and runs [`shrink_turn`]. The person's last message and the newest exchanges stay as they are,
/// so the task and the results of the last step are never lost. The host stores the result
/// ([`TurnCompaction::apply`]) and reports [`TurnCompaction::compacted`]. `None` also when the
/// result would not be smaller.
///
/// # Errors
///
/// The side model failed or wrote nothing; the host leaves the conversation as it is.
pub async fn compact_turn(
    messages: &[Message],
    budget: usize,
    reason: CompactReason,
    model: &dyn SideModel,
) -> Result<Option<TurnCompaction>, SideModelError> {
    let due = matches!(reason, CompactReason::Window { .. });
    if !due && !needs_compaction(messages, budget) {
        return Ok(None);
    }
    let Some(shrink) = shrink_turn(messages, budget, due, model).await? else {
        return Ok(None);
    };
    let Some(pin) = messages
        .iter()
        .rposition(|message| matches!(message, Message::User(_)))
    else {
        return Ok(None);
    };
    let after: Vec<Message> = messages[..=pin]
        .iter()
        .chain(&shrink.tail)
        .cloned()
        .collect();
    let compacted = Compacted {
        before: crate::estimate_tokens(&render_text(messages)),
        after: crate::estimate_tokens(&render_text(&after)),
    };
    // A summary no shorter than what it replaces (a window crowded by the instructions, not by
    // the history) would only add a model call.
    if compacted.after >= compacted.before {
        return Ok(None);
    }
    Ok(Some(TurnCompaction {
        pin,
        tail: shrink.tail,
        summarised: shrink.summarised,
        compacted,
    }))
}

/// `old` with each large result cut down to a line, and how many were.
fn stub_results(old: &[Message]) -> (Vec<Message>, usize) {
    let mut cut = 0;
    let mut stubbed = Vec::with_capacity(old.len());
    for message in old {
        match message {
            Message::ToolResult {
                call_id,
                name,
                text,
                ..
            } if text.len() > STUB_RESULTS_ABOVE => {
                let arguments = old
                    .iter()
                    .find_map(|earlier| match earlier {
                        Message::Assistant { calls, .. } => {
                            calls.iter().find(|call| call.id == *call_id)
                        }
                        _ => None,
                    })
                    .map(|call| format!(" {}", call.arguments))
                    .unwrap_or_default();
                let first = text
                    .lines()
                    .find(|line| !line.trim().is_empty())
                    .unwrap_or("");
                let first: String = first.chars().take(120).collect();
                stubbed.push(Message::ToolResult {
                    call_id: call_id.clone(),
                    name: name.clone(),
                    text: format!(
                        "[Earlier result of {name}{arguments}: {first} ... {} bytes left out; \
                         call it again if you need it]",
                        text.len()
                    ),
                    images: Vec::new(),
                });
                cut += 1;
            }
            other => stubbed.push(other.clone()),
        }
    }
    (stubbed, cut)
}

#[cfg(test)]
mod tests;
