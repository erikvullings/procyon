//! A conversation sent to the model so that each call's prompt starts with the last call's
//! (task 0465).
//!
//! Local servers and hosted APIs reuse what they have read of a prompt only while its beginning
//! does not change. Bounding the conversation afresh before every call drops the oldest results
//! each time it is over the bound, which changes an early message every step. Here the bound is
//! applied once, and the result kept: later calls send it with what came after, unchanged. Only
//! when the conversation has outgrown the bound does the prefix change, once, to a shorter one
//! that then stays stable for a good while.

use std::sync::Mutex;

use sendril_agent::{Message, fit_messages};

/// How much of the bound a new prefix leaves free, so the next change comes many steps later.
const REFIT_TO_PERCENT: usize = 50;

#[derive(Debug, Default)]
pub(crate) struct StablePrefix {
    state: Mutex<Option<Frozen>>,
}

#[derive(Debug)]
struct Frozen {
    /// How many of the conversation's messages the prefix stands for.
    covered: usize,
    prefix: Vec<Message>,
}

impl StablePrefix {
    /// Forgets what was sent: the conversation was rewritten, so the next call starts a prefix.
    pub(crate) fn reset(&self) {
        if let Ok(mut state) = self.state.lock() {
            *state = None;
        }
    }

    /// `all` as it is sent now, within about `limit` bytes.
    pub(crate) fn view(&self, all: &[Message], limit: usize) -> Vec<Message> {
        let Ok(mut state) = self.state.lock() else {
            return fit_messages(all, limit);
        };
        if let Some(frozen) = state.as_ref()
            && frozen.covered <= all.len()
        {
            let size: usize = frozen.prefix.iter().map(Message::size).sum::<usize>()
                + all[frozen.covered..]
                    .iter()
                    .map(Message::size)
                    .sum::<usize>();
            if size <= limit {
                let mut sent = frozen.prefix.clone();
                sent.extend_from_slice(&all[frozen.covered..]);
                return sent;
            }
        }
        // The first call, or the conversation outgrew the bound: one new prefix.
        let target = if state.is_some() {
            limit / 100 * REFIT_TO_PERCENT
        } else {
            limit
        };
        let prefix = fit_messages(all, target);
        *state = Some(Frozen {
            covered: all.len(),
            prefix: prefix.clone(),
        });
        prefix
    }
}

#[cfg(test)]
mod tests {
    use sendril_agent::ToolCallRecord;
    use serde_json::json;

    use super::*;

    fn exchange(n: usize, size: usize) -> [Message; 2] {
        let call = ToolCallRecord {
            id: format!("c{n}"),
            name: "read_file".into(),
            arguments: json!({"path": n.to_string()}),
        };
        [
            Message::Assistant {
                text: format!("reading {n}"),
                calls: vec![call.clone()],
                reasoning: None,
            },
            Message::result(&call, format!("{n}{}", "x".repeat(size))),
        ]
    }

    #[test]
    fn a_conversation_within_the_bound_is_sent_whole_and_only_grows() {
        let prefix = StablePrefix::default();
        let mut all = vec![Message::User("question".into())];
        let mut sent = Vec::new();
        for n in 0..5 {
            sent.push(prefix.view(&all, 100_000));
            all.extend(exchange(n, 1000));
        }
        for pair in sent.windows(2) {
            assert_eq!(pair[1][..pair[0].len()], pair[0][..]);
        }
        assert_eq!(sent[4].len(), 9);
    }

    #[test]
    fn past_the_bound_the_prefix_changes_once_and_then_stays() {
        let prefix = StablePrefix::default();
        let limit = 20_000;
        let mut all = vec![Message::User("question".into())];
        let mut changes = 0;
        let mut last: Vec<Message> = Vec::new();
        for n in 0..40 {
            let sent = prefix.view(&all, limit);
            assert!(sent.iter().map(Message::size).sum::<usize>() <= limit + 2_000);
            assert_eq!(sent[0], Message::User("question".into()), "the task stays");
            if !last.is_empty()
                && sent[..last.len().min(sent.len())] != last[..last.len().min(sent.len())]
                || sent.len() < last.len()
            {
                changes += 1;
            }
            last = sent;
            all.extend(exchange(n, 1000));
        }
        // 40 steps of 1 KB past a 20 KB bound change the prefix a few times, not at every step.
        assert!((1..=4).contains(&changes), "{changes} changes");
    }
}
