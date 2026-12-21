//! The one compaction entry point of the agents (tasks 0353, 0359, 0473): chat, terminal and
//! headless decide, summarise and report the same way; only where the summary is stored differs.

use async_trait::async_trait;
use sendril_agent::compact::{Compaction, CompactionOutcome};
use sendril_agent::{Message, SideModel};

/// A conversation that can be summarised and have the summary stored.
#[async_trait]
pub(crate) trait CompactableConversation: Send {
    /// The conversation as the model's history, oldest first.
    fn history(&self) -> Vec<Message>;
    /// Stores the summary of the oldest messages of [`history`](Self::history). Returns how many
    /// messages it replaced, or `None` when it could not be stored (the conversation changed).
    async fn store(&mut self, compaction: &Compaction) -> Option<usize>;
}

/// How a host shows what compaction does.
pub(crate) struct CompactionReport<'a> {
    /// A summary is being made.
    pub(crate) progress: &'a mut (dyn FnMut() + Send),
    /// A step line: the summary was made or failed.
    pub(crate) step: &'a mut (dyn FnMut(&str) + Send),
    /// Whether the person stopped the request, which keeps a failed summary silent.
    pub(crate) cancelled: &'a (dyn Fn() -> bool + Sync),
}

/// Summarises the oldest messages once the conversation passes most of `budget` bytes, or `due`
/// says the provider's own count found the window crowded (task 0398), before the model is asked.
/// A failed summary is reported as a step; the oldest messages then drop out of the prompt.
pub(crate) async fn compact_if_needed(
    conversation: &mut dyn CompactableConversation,
    (budget, due): (usize, bool),
    model: &dyn SideModel,
    report: CompactionReport<'_>,
) {
    let history = conversation.history();
    let step = match sendril_agent::compact::compact_history(
        &history,
        budget,
        due,
        model,
        report.progress,
    )
    .await
    {
        CompactionOutcome::Compacted(compaction) => {
            let Some(summarised) = conversation.store(&compaction).await else {
                return;
            };
            sendril_agent::compact::summarised_step(summarised)
        }
        CompactionOutcome::NotNeeded => return,
        CompactionOutcome::Failed if (report.cancelled)() => return,
        CompactionOutcome::Failed => sendril_agent::compact::COMPACTION_FAILED.to_owned(),
        // An outcome this host does not know: leave the history as it is.
        _ => return,
    };
    (report.step)(&step);
}

#[cfg(test)]
mod tests {
    use sendril_agent::SideModelError;

    use super::*;

    struct Model(Result<&'static str, ()>);

    #[async_trait]
    impl SideModel for Model {
        fn input_bytes(&self) -> usize {
            64 * 1024
        }
        async fn complete(&self, _: &str, _: &str) -> Result<String, SideModelError> {
            self.0
                .map(str::to_owned)
                .map_err(|()| SideModelError("down".to_owned()))
        }
    }

    struct Store {
        history: Vec<Message>,
        stored: Vec<String>,
    }

    #[async_trait]
    impl CompactableConversation for Store {
        fn history(&self) -> Vec<Message> {
            self.history.clone()
        }
        async fn store(&mut self, compaction: &Compaction) -> Option<usize> {
            self.stored.push(compaction.summary.clone());
            Some(2)
        }
    }

    fn long_history() -> Vec<Message> {
        (0..6)
            .flat_map(|n| {
                [
                    Message::User(format!("question {n} {}", "q".repeat(400))),
                    Message::Assistant {
                        text: format!("answer {n} {}", "a".repeat(400)),
                        calls: Vec::new(),
                        reasoning: None,
                    },
                ]
            })
            .collect()
    }

    /// Runs the entry point; returns (progress count, steps, stored summaries).
    async fn run(
        history: Vec<Message>,
        model: Model,
        cancelled: bool,
    ) -> (usize, Vec<String>, Vec<String>) {
        let mut store = Store {
            history,
            stored: Vec::new(),
        };
        let (mut progress, mut steps) = (0, Vec::new());
        compact_if_needed(
            &mut store,
            (1024, false),
            &model,
            CompactionReport {
                progress: &mut || progress += 1,
                step: &mut |text| steps.push(text.to_owned()),
                cancelled: &|| cancelled,
            },
        )
        .await;
        (progress, steps, store.stored)
    }

    #[tokio::test]
    async fn a_short_conversation_is_left_alone() {
        let history = vec![Message::User("hi".to_owned())];
        let (progress, steps, stored) = run(history, Model(Ok("s")), false).await;
        assert_eq!((progress, steps.len(), stored.len()), (0, 0, 0));
    }

    #[tokio::test]
    async fn a_long_conversation_is_summarised_stored_and_reported() {
        let (progress, steps, stored) = run(long_history(), Model(Ok("the gist")), false).await;
        assert_eq!(progress, 1);
        assert_eq!(stored, ["the gist"]);
        assert_eq!(steps, [sendril_agent::compact::summarised_step(2)]);
    }

    #[tokio::test]
    async fn a_failed_summary_is_a_step_unless_the_person_stopped() {
        let (_, steps, stored) = run(long_history(), Model(Err(())), false).await;
        assert_eq!(steps, [sendril_agent::compact::COMPACTION_FAILED]);
        assert!(stored.is_empty());
        let (_, steps, _) = run(long_history(), Model(Err(())), true).await;
        assert!(steps.is_empty());
    }
}
