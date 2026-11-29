//! Approvals of file changes (task 0371): a tool that needs the person's yes waits here, and the
//! one call that carries their answer (`decide`) lets it go on. The chat and the terminal use the
//! same broker, so a change is approved the same way wherever the question was asked.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use fm_transport_dto::FileApprovalDecisionDto;
use tokio::sync::oneshot;
use uuid::Uuid;

/// The approvals waiting for an answer, each owned by the request that asked.
#[derive(Default)]
pub(crate) struct ApprovalBroker {
    waiting: Mutex<HashMap<String, Waiting>>,
    /// Owners whose request was stopped: what they ask for afterwards is declined at once, so a
    /// change queued behind the one that was waiting cannot wait forever.
    stopped: Mutex<HashSet<String>>,
}

struct Waiting {
    owner: String,
    answer: oneshot::Sender<FileApprovalDecisionDto>,
}

impl ApprovalBroker {
    /// Starts waiting for an answer for `owner` (a request or a session; see
    /// [`decline_owner`](Self::decline_owner)).
    pub(crate) fn expect(&self, owner: &str) -> Waiter<'_> {
        let id = Uuid::new_v4().to_string();
        let (answer, receiver) = oneshot::channel();
        if self
            .stopped
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(owner)
        {
            let _ = answer.send(FileApprovalDecisionDto::Decline);
            return Waiter {
                id,
                broker: self,
                receiver,
            };
        }
        self.waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(
                id.clone(),
                Waiting {
                    owner: owner.to_owned(),
                    answer,
                },
            );
        Waiter {
            id,
            broker: self,
            receiver,
        }
    }

    /// Gives the waiting call its answer; `false` when nothing waits under `id` any more, or when
    /// the answer does not come from the request that asked (`owner`).
    pub(crate) fn decide(&self, id: &str, owner: &str, decision: FileApprovalDecisionDto) -> bool {
        let mut waiting = self
            .waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if waiting.get(id).is_none_or(|entry| entry.owner != owner) {
            return false;
        }
        waiting
            .remove(id)
            .is_some_and(|entry| entry.answer.send(decision).is_ok())
    }

    /// Whether `owner`'s request was stopped, so nothing it asks should reach the person.
    pub(crate) fn is_stopped(&self, owner: &str) -> bool {
        self.stopped
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(owner)
    }

    /// A new request of `owner` starts: it may ask again after an earlier stop.
    pub(crate) fn reopen_owner(&self, owner: &str) {
        self.stopped
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(owner);
    }

    /// Declines everything `owner` waits for and anything it asks until it is reopened: its
    /// request was stopped.
    pub(crate) fn decline_owner(&self, owner: &str) {
        self.stopped
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(owner.to_owned());
        let mut waiting = self
            .waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let ids: Vec<String> = waiting
            .iter()
            .filter(|(_, entry)| entry.owner == owner)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            if let Some(entry) = waiting.remove(&id) {
                let _ = entry.answer.send(FileApprovalDecisionDto::Decline);
            }
        }
    }
}

/// One call waiting for the person. Dropping it forgets the approval.
pub(crate) struct Waiter<'a> {
    id: String,
    broker: &'a ApprovalBroker,
    receiver: oneshot::Receiver<FileApprovalDecisionDto>,
}

impl Waiter<'_> {
    /// What the person is asked to answer.
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    /// The answer; a request that ended without one counts as declined.
    pub(crate) async fn answer(mut self) -> FileApprovalDecisionDto {
        (&mut self.receiver)
            .await
            .unwrap_or(FileApprovalDecisionDto::Decline)
    }
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        self.broker
            .waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_answer_reaches_the_waiting_call_once() {
        let broker = ApprovalBroker::default();
        let waiter = broker.expect("request-1");
        let id = waiter.id().to_owned();
        assert!(broker.decide(&id, "request-1", FileApprovalDecisionDto::Session));
        assert_eq!(waiter.answer().await, FileApprovalDecisionDto::Session);
        assert!(!broker.decide(&id, "request-1", FileApprovalDecisionDto::Question));
    }

    #[tokio::test]
    async fn an_answer_from_another_request_is_ignored() {
        let broker = ApprovalBroker::default();
        let waiter = broker.expect("request-1");
        let id = waiter.id().to_owned();
        assert!(!broker.decide(&id, "request-2", FileApprovalDecisionDto::Session));
        // Still waiting for the right one.
        assert!(broker.decide(&id, "request-1", FileApprovalDecisionDto::Question));
        assert_eq!(waiter.answer().await, FileApprovalDecisionDto::Question);
    }

    #[tokio::test]
    async fn stopping_a_request_declines_only_its_approvals() {
        let broker = ApprovalBroker::default();
        let mine = broker.expect("a");
        let other = broker.expect("b");
        broker.decline_owner("a");
        assert_eq!(mine.answer().await, FileApprovalDecisionDto::Decline);
        let id = other.id().to_owned();
        assert!(broker.decide(&id, "b", FileApprovalDecisionDto::Question));
    }

    #[tokio::test]
    async fn what_is_asked_after_a_stop_is_declined_until_the_owner_starts_again() {
        let broker = ApprovalBroker::default();
        broker.decline_owner("a");
        assert_eq!(
            broker.expect("a").answer().await,
            FileApprovalDecisionDto::Decline
        );
        broker.reopen_owner("a");
        let waiter = broker.expect("a");
        let id = waiter.id().to_owned();
        assert!(broker.decide(&id, "a", FileApprovalDecisionDto::Session));
        assert_eq!(waiter.answer().await, FileApprovalDecisionDto::Session);
    }

    #[tokio::test]
    async fn a_dropped_waiter_leaves_nothing_behind() {
        let broker = ApprovalBroker::default();
        let id = {
            let waiter = broker.expect("a");
            waiter.id().to_owned()
        };
        assert!(!broker.decide(&id, "a", FileApprovalDecisionDto::Question));
    }
}
