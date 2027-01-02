//! What a run did: shown to the person as it happens, and kept for the report and the trajectory.

use super::*;

/// The record of a run.
pub(super) struct Log {
    console: Arc<dyn Console>,
    pub(super) recorder: TrajectoryRecorder,
    started: Instant,
    steps: Vec<String>,
    changed: Vec<String>,
    tally: UsageTally,
    compactions: usize,
    /// What the recorder takes when the turn ends: the person's message goes before it.
    events: Vec<TurnEvent>,
}

impl Log {
    /// An empty record of a run that asks `model_name`.
    pub(super) fn new(console: Arc<dyn Console>, model_name: &str) -> Self {
        let agent = AgentInfo {
            name: "sendril".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            model_name: Some(model_name.to_owned()),
        };
        Self {
            console,
            recorder: TrajectoryRecorder::new(session_id(), agent),
            started: Instant::now(),
            steps: Vec::new(),
            changed: Vec::new(),
            tally: UsageTally::default(),
            compactions: 0,
            events: Vec::new(),
        }
    }

    /// Takes in one event of a turn.
    pub(super) fn event(&mut self, event: TurnEvent) {
        self.events.push(event.clone());
        match event {
            TurnEvent::Line(line) => self.console.answer(&line),
            // A member's steps, as they happen.
            TurnEvent::Progress(text) => self.console.info(&format!("  ↳ {text}")),
            TurnEvent::Step(text)
            | TurnEvent::LoopStopped(text)
            | TurnEvent::SourceNote(text)
            | TurnEvent::ProcessEnded { step: text, .. }
            | TurnEvent::Hook(text) => {
                // A member's report lists its steps, which were shown as they happened.
                self.console
                    .info(text.split("\n  ↳ ").next().unwrap_or_default());
                self.steps.push(text);
            }
            TurnEvent::FileChanged(change) => self.changed.push(change.path),
            TurnEvent::Compacted { before, after } => {
                self.compactions += 1;
                self.steps.push(format!(
                    "Compacted the history: about {before} tokens became about {after}"
                ));
            }
            TurnEvent::Usage(report) => self.tally.add(&report),
            _ => {}
        }
    }

    /// The files that changed.
    pub(super) fn changes(&mut self, changes: impl Iterator<Item = FileChange>) {
        for change in changes {
            self.event(TurnEvent::FileChanged(change));
        }
    }

    /// The turn is over: its events follow the message that began it.
    pub(super) fn end_turn(&mut self) {
        for event in std::mem::take(&mut self.events) {
            self.recorder.observe(&event);
        }
    }

    fn total(&mut self, line: String) {
        self.console.info(&line);
        self.steps.push(line);
    }

    /// The outcome of a run that ended as `ended`, with what its sub-agents `used`; the lead of a
    /// team tells of each.
    pub(super) fn finish(mut self, ended: Ended, used: Vec<MemberUse>, leads: bool) -> RunOutcome {
        if let Some(line) = self.tally.line() {
            self.total(line);
        }
        let mut all = Usage::default();
        for member in &used {
            self.recorder.observe(&TurnEvent::Step(member.to_string()));
            all.add_usage(member.usage);
        }
        if !used.is_empty() {
            let calls: u64 = used.iter().map(|member| member.calls).sum();
            self.total(format!(
                "Sub-agents: {calls} model calls, {} tokens in, {} out",
                all.input, all.output
            ));
            for member in used.iter().filter(|_| leads) {
                self.total(member.to_string());
            }
        }
        let trajectory = self.recorder.finish(ended.end);
        let mut usage = Usage::from(trajectory.totals().usage);
        usage.add_usage(all);
        RunOutcome {
            report: RunReport {
                ok: ended.exit == Exit::Answered,
                answer: ended.answer,
                steps: self.steps,
                changes: self.changed,
                compactions: self.compactions,
                usage: Some(usage),
                members: used,
                wall_ms: RunReport::wall(self.started.elapsed()),
                error: ended.problem,
            },
            exit: ended.exit,
            trajectory,
        }
    }
}
