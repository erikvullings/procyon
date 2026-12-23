//! Read-only calls that start while the reply is still being written (task 0468).
//!
//! In the text protocol a call is a whole `TOOL {...}` line. As soon as the model has written
//! one, a call that only looks things up and that the policy allows without asking starts, while
//! the model goes on writing: on a local model the reply takes seconds, and the lookups are done
//! by the time it ends. Nothing else changes: when the reply is complete it is parsed as always,
//! the calls run through the same path in the same order, and a call that already ran takes its
//! result from here instead of running again. A call that would stop the turn for the person
//! stops the reply too ([`Early::interrupts`]), since what the model writes after it is thrown
//! away anyway.

use std::future::pending;
use std::pin::Pin;
use std::time::Duration;

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use serde_json::Value;

use super::{TurnOptions, checked_footprint, run_permitted, verdict_of};
use crate::footprint::Footprint;
use crate::policy::Verdict;
use crate::registry::{ParsedCall, ToolRegistry};
use crate::tool::{ToolContext, ToolEffect, ToolOutcome};

/// What the sink of a reply tells the loop while the model writes.
pub(super) enum EarlyMessage {
    /// A `TOOL` line is complete; `end` is where it ends in the text written so far.
    Line { text: String, end: usize },
    /// The reply starts over (a failed call is asked again).
    Restart,
}

type Running<'a, I> = Pin<Box<dyn Future<Output = (usize, ToolOutcome<I>, Duration)> + Send + 'a>>;

/// What the loop does after a line.
pub(super) enum Seen {
    /// Go on.
    Go,
    /// The line is a call that stops the turn; the reply ends at byte `end`.
    Stop { end: usize },
}

struct Entry<I> {
    name: String,
    args: Value,
    done: Option<(ToolOutcome<I>, Duration)>,
}

/// The calls of one reply that started early.
pub(super) struct Early<'a, I> {
    ctx: &'a ToolContext<'a>,
    options: &'a TurnOptions,
    registry: &'a ToolRegistry<I>,
    entries: Vec<Entry<I>>,
    running: FuturesUnordered<Running<'a, I>>,
    footprints: Vec<Footprint>,
}

impl<'a, I: Send + 'static> Early<'a, I> {
    /// Whether early calls are possible at all: hooks may change or refuse a call before it
    /// runs, so with hooks every call waits for the whole reply.
    pub(super) fn possible(options: &TurnOptions) -> bool {
        options.hooks.is_empty()
    }

    pub(super) fn new(
        registry: &'a ToolRegistry<I>,
        ctx: &'a ToolContext<'a>,
        options: &'a TurnOptions,
    ) -> Self {
        Self {
            ctx,
            options,
            registry,
            entries: Vec::new(),
            running: FuturesUnordered::new(),
            footprints: Vec::new(),
        }
    }

    /// Takes in a message from the reply's sink.
    pub(super) async fn take(&mut self, message: EarlyMessage) -> Seen {
        match message {
            EarlyMessage::Restart => {
                self.entries.clear();
                self.running = FuturesUnordered::new();
                self.footprints.clear();
                Seen::Go
            }
            EarlyMessage::Line { text, end } => self.line(&text, end).await,
        }
    }

    async fn line(&mut self, text: &str, end: usize) -> Seen {
        let index = self.entries.len();
        let Some(call) = self
            .registry
            .parse_turn(text, 1)
            .into_iter()
            .next()
            .filter(|call| call.name != "unknown")
        else {
            // Not a call the final parse will read the same way: nothing here, and the ordinal
            // still counts so later calls line up.
            self.entries.push(Entry {
                name: String::new(),
                args: Value::Null,
                done: None,
            });
            return Seen::Go;
        };
        self.entries.push(Entry {
            name: call.name.clone(),
            args: call.args.clone(),
            done: None,
        });
        if self.interrupts(&call) {
            return if self.options.profile.stop_at_interrupt {
                Seen::Stop { end }
            } else {
                Seen::Go
            };
        }
        if self.startable(&call) && self.running.len() < self.options.max_concurrent_calls.max(1) {
            let Ok(footprint) = checked_footprint(self.ctx, &call).await else {
                return Seen::Go;
            };
            if self
                .footprints
                .iter()
                .any(|taken| taken.conflicts_with(&footprint))
            {
                return Seen::Go;
            }
            self.footprints.push(footprint);
            let (ctx, options) = (self.ctx, self.options);
            self.running.push(Box::pin(async move {
                let started = std::time::Instant::now();
                // Progress lines and approvals go through the loop's own channel, which is not
                // listening yet: an early call is one that needs neither.
                let quiet = ToolContext {
                    progress: None,
                    approvals: None,
                    ..*ctx
                };
                let outcome = run_permitted(&quiet, options, call).await;
                (index, outcome, started.elapsed())
            }));
        }
        Seen::Go
    }

    /// Whether `call` only looks things up and may run without asking.
    fn startable(&self, call: &ParsedCall<I>) -> bool {
        call.tool.effect() == ToolEffect::ReadOnly
            && call.tool.starts_early()
            && !call.tool.asks_person()
            && matches!(
                verdict_of(self.options, self.ctx, call),
                None | Some(Verdict::Allow)
            )
    }

    /// Whether `call` would stop the turn for the person.
    fn interrupts(&self, call: &ParsedCall<I>) -> bool {
        call.tool.asks_person()
            && !matches!(
                verdict_of(self.options, self.ctx, call),
                Some(Verdict::Allow)
            )
    }

    /// The next early call that finished, waiting for one; waits for ever when none runs.
    pub(super) async fn next_done(&mut self) {
        let finished = if self.running.is_empty() {
            pending().await
        } else {
            self.running.next().await
        };
        if let Some((index, outcome, duration)) = finished
            && let Some(entry) = self.entries.get_mut(index)
        {
            entry.done = Some((outcome, duration));
        }
    }

    /// Waits for the early calls still running (the reply is complete) and hands back what ran,
    /// keyed by the id the final parse gave each call. A call whose line does not match the
    /// final parse is left out: it runs again, as if there had been no early start.
    pub(super) async fn finish(
        mut self,
        records: &[crate::message::ToolCallRecord],
        calls: &[ParsedCall<I>],
    ) -> std::collections::HashMap<String, (ToolOutcome<I>, Duration)> {
        while !self.running.is_empty() {
            self.next_done().await;
        }
        let mut ready = std::collections::HashMap::new();
        for (index, (call, record)) in calls.iter().zip(records).enumerate() {
            let Some(entry) = self.entries.get_mut(index) else {
                break;
            };
            if entry.name == call.name
                && entry.args == call.args
                && let Some(done) = entry.done.take()
            {
                ready.insert(record.id.clone(), done);
            }
        }
        ready
    }
}
