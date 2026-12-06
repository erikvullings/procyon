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

/// Whether `messages` take more than [`COMPACT_AT_PERCENT`] of `budget` bytes.
pub fn needs_compaction(messages: &[Message], budget: usize) -> bool {
    size(messages) > budget / 100 * COMPACT_AT_PERCENT
}

/// Whether a compaction is due: `messages` take too much of `budget` bytes, or `due` says the
/// provider's own token count found the conversation too long (task 0398).
pub fn compaction_due(messages: &[Message], budget: usize, due: bool) -> bool {
    due || needs_compaction(messages, budget)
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
    if !compaction_due(messages, budget, due) {
        return Ok(None);
    }
    let budget = if due {
        budget.min(size(messages))
    } else {
        budget
    };
    let covered = compaction_cut(messages, budget / 100 * KEEP_AFTER_COMPACTING_PERCENT);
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

#[cfg(test)]
mod tests;
