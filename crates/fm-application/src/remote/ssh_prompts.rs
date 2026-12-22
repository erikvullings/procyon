//! Questions an SSH server asks while logging in (keyboard-interactive, task 0505).
//!
//! The login runs inside `fm-ssh`; when the server asks, the [`SshPromptBroker`] publishes the
//! questions as an event, waits for the person's answers (or a cancel) from
//! [`SshPromptBroker::answer`], and hands them back. Answers live only in this call; nothing is
//! stored. Owns one lock around the table of rounds that are waiting.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use fm_events::{BackendEventPayload, EventAudience, EventBus, SshAuthPromptItem};
use fm_ssh::{KeyboardInteractiveChallenge, KeyboardInteractiveResponder};
use tokio::sync::oneshot;
use uuid::Uuid;

/// How long a round may wait for the person before the login fails.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5 * 60);

type Answers = Option<Vec<String>>;

/// Publishes SSH login questions and collects the answers.
pub(crate) struct SshPromptBroker {
    events: EventBus,
    waiting: Mutex<HashMap<Uuid, (usize, oneshot::Sender<Answers>)>>,
}

impl SshPromptBroker {
    pub(crate) fn new(events: EventBus) -> Self {
        Self {
            events,
            waiting: Mutex::new(HashMap::new()),
        }
    }

    /// A responder that asks about `connection_id`.
    pub(crate) fn responder(
        self: &Arc<Self>,
        connection_id: Uuid,
    ) -> Arc<dyn KeyboardInteractiveResponder> {
        Arc::new(PromptResponder {
            broker: Arc::clone(self),
            connection_id,
        })
    }

    /// Delivers the person's answers (`None` cancels). `false` when no such round is waiting or
    /// the number of answers does not match the number of questions.
    pub(crate) fn answer(&self, prompt_id: Uuid, answers: Answers) -> bool {
        let mut waiting = self.waiting.lock().expect("prompt table lock poisoned");
        let Some((expected, _)) = waiting.get(&prompt_id) else {
            return false;
        };
        if answers
            .as_ref()
            .is_some_and(|answers| answers.len() != *expected)
        {
            return false;
        }
        let (_, sender) = waiting
            .remove(&prompt_id)
            .expect("the round was just found");
        sender.send(answers).is_ok()
    }

    async fn ask(&self, connection_id: Uuid, challenge: &KeyboardInteractiveChallenge) -> Answers {
        // A round with no questions only wants an acknowledgement.
        if challenge.prompts.is_empty() {
            return Some(Vec::new());
        }
        let prompt_id = Uuid::new_v4();
        let (sender, receiver) = oneshot::channel();
        self.waiting
            .lock()
            .expect("prompt table lock poisoned")
            .insert(prompt_id, (challenge.prompts.len(), sender));
        self.events.publish(
            EventAudience::Global,
            BackendEventPayload::SshAuthPrompt {
                connection_id,
                prompt_id,
                name: challenge.name.clone(),
                instructions: challenge.instructions.clone(),
                prompts: challenge
                    .prompts
                    .iter()
                    .map(|prompt| SshAuthPromptItem {
                        text: prompt.text.clone(),
                        echo: prompt.echo,
                    })
                    .collect(),
            },
        );
        let answers = match tokio::time::timeout(ANSWER_TIMEOUT, receiver).await {
            Ok(Ok(answers)) => answers,
            _ => None,
        };
        self.waiting
            .lock()
            .expect("prompt table lock poisoned")
            .remove(&prompt_id);
        self.events.publish(
            EventAudience::Global,
            BackendEventPayload::SshAuthPromptClosed { prompt_id },
        );
        answers
    }
}

struct PromptResponder {
    broker: Arc<SshPromptBroker>,
    connection_id: Uuid,
}

#[async_trait]
impl KeyboardInteractiveResponder for PromptResponder {
    async fn respond(&self, challenge: &KeyboardInteractiveChallenge) -> Answers {
        self.broker.ask(self.connection_id, challenge).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_ssh::KeyboardInteractivePrompt;

    fn challenge(prompts: &[(&str, bool)]) -> KeyboardInteractiveChallenge {
        KeyboardInteractiveChallenge {
            name: String::new(),
            instructions: String::new(),
            prompts: prompts
                .iter()
                .map(|(text, echo)| KeyboardInteractivePrompt {
                    text: (*text).to_owned(),
                    echo: *echo,
                })
                .collect(),
        }
    }

    async fn next_prompt(
        subscription: &mut fm_events::EventSubscription,
    ) -> (Uuid, Vec<SshAuthPromptItem>) {
        loop {
            let event = subscription.recv().await.expect("event");
            if let fm_events::SubscriptionEvent::Event(envelope) = event
                && let BackendEventPayload::SshAuthPrompt {
                    prompt_id, prompts, ..
                } = envelope.payload
            {
                return (prompt_id, prompts);
            }
        }
    }

    #[tokio::test]
    async fn answers_reach_the_login_and_the_round_closes() {
        let events = EventBus::new(64);
        let mut subscription =
            events.subscribe_all_workspaces(fm_events::SessionId::new("test"), None);
        let broker = Arc::new(SshPromptBroker::new(events));
        let connection = Uuid::new_v4();
        let responder = broker.responder(connection);
        let asking = tokio::spawn(async move {
            responder
                .respond(&challenge(&[("Password: ", false), ("Code: ", true)]))
                .await
        });
        let (prompt_id, prompts) = next_prompt(&mut subscription).await;
        assert_eq!(prompts.len(), 2);
        assert!(!prompts[0].echo && prompts[1].echo);
        assert!(
            !broker.answer(prompt_id, Some(vec!["only one".to_owned()])),
            "a wrong number of answers is refused and the round keeps waiting"
        );
        assert!(broker.answer(prompt_id, Some(vec!["pw".to_owned(), "123456".to_owned()])));
        assert_eq!(
            asking.await.expect("task"),
            Some(vec!["pw".to_owned(), "123456".to_owned()])
        );
        assert!(!broker.answer(prompt_id, None), "a round answers once");
    }

    #[tokio::test]
    async fn cancelling_fails_the_login_and_an_empty_round_needs_no_dialog() {
        let events = EventBus::new(64);
        let mut subscription =
            events.subscribe_all_workspaces(fm_events::SessionId::new("test"), None);
        let broker = Arc::new(SshPromptBroker::new(events));
        let responder = broker.responder(Uuid::new_v4());
        assert_eq!(responder.respond(&challenge(&[])).await, Some(Vec::new()));
        let asking =
            tokio::spawn(async move { responder.respond(&challenge(&[("x", true)])).await });
        let (prompt_id, _) = next_prompt(&mut subscription).await;
        assert!(broker.answer(prompt_id, None));
        assert_eq!(asking.await.expect("task"), None);
    }
}
