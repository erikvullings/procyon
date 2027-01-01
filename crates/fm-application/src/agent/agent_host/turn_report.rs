//! The shell around a turn that every host needs (task 0405): the loop's events fanned out to the
//! host, the step lines kept with the reply, the usage line at the end, and the end of the turn
//! reduced to what a host decides on. A host supplies a [`TurnSink`] that draws events in its own
//! DTOs and matches [`TurnOutcome`]; it no longer matches [`TurnEvent`] or [`TurnEnd`] itself.

use sendril_agent::{FileApproval, FileChange, ToolCallRecord, TurnEnd, TurnEvent, TurnHost};

use super::{AgentSession, RunScope, STEP_LIMIT_ANSWER};
use crate::agent::chat_generator::ChatGenerator;

/// Where a host shows what a turn does, in its own event type.
pub(crate) trait TurnSink: Send {
    /// A line of the model's answer, as it arrives.
    fn line(&mut self, text: &str);
    /// A step the person sees and the reply keeps: a lookup, a note on a source, a hook, the
    /// usage line.
    fn step(&mut self, text: &str);
    /// What a long-running tool is doing now; not kept.
    fn progress(&mut self, text: &str);
    /// A message the person sent while the turn ran, which the model now sees.
    fn steered(&mut self, text: &str);
    /// A change or call the person must approve.
    fn approval(&mut self, approval: &FileApproval);
    /// A file the turn changed.
    fn file_changed(&mut self, change: &FileChange);
    /// Every event of the loop as it happens, before it is drawn by the methods above: typed call
    /// outcomes, per-call usage and the rest (tasks 0398, 0412). Hosts that only show step lines
    /// ignore it.
    fn event(&mut self, _event: &TurnEvent) {}
}

/// The step lines of a turn, kept with its reply.
pub(crate) struct StepLog {
    steps: Vec<String>,
    /// Longest line kept, in bytes; the person still sees the whole line.
    limit: Option<usize>,
}

impl StepLog {
    /// An empty log; `limit` shortens the lines it keeps.
    pub(crate) fn new(limit: Option<usize>) -> Self {
        Self {
            steps: Vec::new(),
            limit,
        }
    }

    fn keep(&mut self, text: &str) {
        let kept = self.limit.map_or(text, |limit| {
            sendril_agent::text::truncate_to_bytes(text, limit)
        });
        self.steps.push(kept.to_owned());
    }

    /// Shows `text` as a step and keeps it.
    pub(crate) fn record(&mut self, sink: &mut dyn TurnSink, text: &str) {
        self.keep(text);
        sink.step(text);
    }

    /// The lines kept so far.
    pub(crate) fn into_steps(self) -> Vec<String> {
        self.steps
    }
}

/// How a turn ended, without the loop's variants a host never tells apart.
pub(crate) enum TurnOutcome<I> {
    /// The model answered (or the repetition guard or the step limit ended the turn with text).
    Answered(String),
    /// The model replied with nothing.
    Empty,
    /// The model's reply was cut off at its output limit, again after it was asked to go on.
    CutOff,
    /// The person stopped the request.
    Cancelled,
    /// A tool stopped the turn for the person; the host records what happens as that call's result.
    Interrupted {
        /// The call that stopped the turn.
        call: ToolCallRecord,
        /// What the tool asks of the person.
        interrupt: I,
    },
}

/// What the person reads while a failed model call waits to be asked again.
fn retry_line(attempt: u32, reason: &str, wait_ms: u64) -> String {
    let seconds = wait_ms.div_ceil(1000);
    format!("Trying again in {seconds} s (attempt {attempt}): {reason}")
}

impl<I> From<TurnEnd<I>> for TurnOutcome<I> {
    fn from(end: TurnEnd<I>) -> Self {
        match end {
            TurnEnd::Answer(text) | TurnEnd::LoopStopped(text) => Self::Answered(text),
            TurnEnd::EmptyReply => Self::Empty,
            TurnEnd::CutOff => Self::CutOff,
            TurnEnd::Cancelled => Self::Cancelled,
            TurnEnd::StepLimit => Self::Answered(STEP_LIMIT_ANSWER.to_owned()),
            TurnEnd::Interrupted { call, interrupt } => Self::Interrupted { call, interrupt },
            // An end this host does not know is shown as an empty reply.
            _ => Self::Empty,
        }
    }
}

impl<'t, I: From<sendril_agent::NoteProposal> + Send + 'static> AgentSession<'t, I> {
    /// Shows the notes on the tool sources the session opened with, and keeps them.
    pub(crate) fn announce_source_notes(&mut self, log: &mut StepLog, sink: &mut dyn TurnSink) {
        for note in self.take_source_notes() {
            log.record(sink, &note);
        }
    }

    /// Like [`run`](Self::run), with every event drawn through `sink`, the step lines kept in
    /// `log`, the usage of the turn added as a last step, and the end reduced to a
    /// [`TurnOutcome`].
    pub(crate) async fn run_reporting<G, H>(
        &self,
        generator: &G,
        host: &mut H,
        scope: RunScope<'_>,
        log: &mut StepLog,
        sink: &mut dyn TurnSink,
    ) -> Result<TurnOutcome<I>, H::Error>
    where
        G: ChatGenerator,
        H: TurnHost,
    {
        let mut tally = sendril_agent::UsageTally::default();
        let mut calls = sendril_agent::CallTally::default();
        let end = self
            .run(generator, host, scope, &mut |event| {
                sink.event(&event);
                match event {
                    TurnEvent::Line(text) => sink.line(&text),
                    TurnEvent::Step(text)
                    | TurnEvent::LoopStopped(text)
                    | TurnEvent::SourceNote(text)
                    | TurnEvent::ProcessEnded { step: text, .. }
                    | TurnEvent::Hook(text) => log.record(sink, &text),
                    TurnEvent::Progress(text) => sink.progress(&text),
                    TurnEvent::Steered(text) => sink.steered(&text),
                    TurnEvent::Approval(approval) => sink.approval(&approval),
                    TurnEvent::FileChanged(change) => sink.file_changed(&change),
                    // Counted for the line kept with the reply (task 0398).
                    TurnEvent::Usage(report) => tally.add(&report),
                    // Counted for the tool line kept with the reply (task 0412).
                    TurnEvent::Call(report) => calls.add(&report),
                    TurnEvent::Nudge { .. } => {}
                    TurnEvent::Compacted { before, after } => log.record(
                        sink,
                        &format!("Made room: about {before} tokens became about {after}"),
                    ),
                    // Streamed text is provisional; the whole reply replaces it when it is done.
                    TurnEvent::Retrying {
                        attempt,
                        reason,
                        wait_ms,
                        ..
                    } => sink.progress(&retry_line(attempt, &reason, wait_ms)),
                    _ => {}
                }
            })
            .await?;
        for line in [calls.line(), tally.line()].into_iter().flatten() {
            log.record(sink, &line);
        }
        Ok(end.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recording(Vec<String>);

    impl TurnSink for Recording {
        fn line(&mut self, text: &str) {
            self.0.push(format!("line {text}"));
        }
        fn step(&mut self, text: &str) {
            self.0.push(format!("step {text}"));
        }
        fn progress(&mut self, text: &str) {
            self.0.push(format!("progress {text}"));
        }
        fn steered(&mut self, text: &str) {
            self.0.push(format!("steered {text}"));
        }
        fn approval(&mut self, _: &FileApproval) {
            self.0.push("approval".to_owned());
        }
        fn file_changed(&mut self, change: &FileChange) {
            self.0.push(format!("changed {}", change.path));
        }
    }

    #[test]
    fn a_step_is_shown_whole_and_kept_short() {
        let mut sink = Recording::default();
        let mut log = StepLog::new(Some(5));
        log.record(&mut sink, "a long lookup line");
        assert_eq!(sink.0, vec!["step a long lookup line".to_owned()]);
        assert_eq!(log.into_steps(), vec!["a lon".to_owned()]);
    }

    #[test]
    fn without_a_limit_a_step_is_kept_whole() {
        let mut sink = Recording::default();
        let mut log = StepLog::new(None);
        log.record(&mut sink, "a long lookup line");
        assert_eq!(log.into_steps(), vec!["a long lookup line".to_owned()]);
    }

    #[test]
    fn the_loops_ends_become_four_outcomes() {
        let outcome = |end: TurnEnd<()>| TurnOutcome::from(end);
        assert!(matches!(
            outcome(TurnEnd::Answer("a".into())),
            TurnOutcome::Answered(text) if text == "a"
        ));
        assert!(matches!(
            outcome(TurnEnd::LoopStopped("b".into())),
            TurnOutcome::Answered(text) if text == "b"
        ));
        assert!(matches!(
            outcome(TurnEnd::StepLimit),
            TurnOutcome::Answered(text) if text == STEP_LIMIT_ANSWER
        ));
        assert!(matches!(outcome(TurnEnd::EmptyReply), TurnOutcome::Empty));
        assert!(matches!(
            outcome(TurnEnd::Cancelled),
            TurnOutcome::Cancelled
        ));
    }
}
