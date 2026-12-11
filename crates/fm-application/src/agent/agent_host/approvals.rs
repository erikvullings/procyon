//! Approvals of file changes (task 0371): a tool that needs the person's yes waits here, and the
//! one call that carries their answer (`decide`) lets it go on. The chat and the terminal use the
//! same broker, so a change is approved the same way wherever the question was asked.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use fm_transport_dto::FileApprovalDecisionDto;
use tokio::sync::mpsc;
use uuid::Uuid;

/// Who asked for an approval: a chat reply (its request id) or a terminal session (its id). Only
/// the owner's answer counts, and stopping the owner declines what it waits for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ApprovalOwner(String);

impl ApprovalOwner {
    /// The owner named by the wire's `owner` field.
    pub(crate) fn new(owner: impl Into<String>) -> Self {
        Self(owner.into())
    }
}

/// The approvals waiting for an answer, each owned by the request that asked.
#[derive(Default)]
pub(crate) struct ApprovalBroker {
    waiting: Mutex<HashMap<String, Waiting>>,
    /// Owners whose request was stopped: what they ask for afterwards is declined at once, so a
    /// change queued behind the one that was waiting cannot wait forever.
    stopped: Mutex<HashSet<ApprovalOwner>>,
}

struct Waiting {
    owner: ApprovalOwner,
    answer: mpsc::UnboundedSender<FileApprovalDecisionDto>,
}

impl ApprovalBroker {
    /// Starts waiting for an answer for `owner` (a request or a session; see
    /// [`decline_owner`](Self::decline_owner)).
    pub(crate) fn expect(&self, owner: &ApprovalOwner) -> Waiter<'_> {
        let id = Uuid::new_v4().to_string();
        let (answer, receiver) = mpsc::unbounded_channel();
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
                    owner: owner.clone(),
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
    /// the answer does not come from the request that asked (`owner`). `DontSuggest` is an action,
    /// not an answer: it reaches the waiting call but leaves the question open (task 0409).
    pub(crate) fn decide(
        &self,
        id: &str,
        owner: &ApprovalOwner,
        decision: FileApprovalDecisionDto,
    ) -> bool {
        let mut waiting = self
            .waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(entry) = waiting.get(id).filter(|entry| entry.owner == *owner) else {
            return false;
        };
        if decision == FileApprovalDecisionDto::DontSuggest {
            return entry.answer.send(decision).is_ok();
        }
        waiting
            .remove(id)
            .is_some_and(|entry| entry.answer.send(decision).is_ok())
    }

    /// Whether `owner`'s request was stopped, so nothing it asks should reach the person.
    pub(crate) fn is_stopped(&self, owner: &ApprovalOwner) -> bool {
        self.stopped
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains(owner)
    }

    /// A new request of `owner` starts: it may ask again after an earlier stop.
    pub(crate) fn reopen_owner(&self, owner: &ApprovalOwner) {
        self.stopped
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(owner);
    }

    /// Declines everything `owner` waits for and anything it asks until it is reopened: its
    /// request was stopped.
    pub(crate) fn decline_owner(&self, owner: &ApprovalOwner) {
        self.stopped
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(owner.clone());
        let mut waiting = self
            .waiting
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let ids: Vec<String> = waiting
            .iter()
            .filter(|(_, entry)| entry.owner == *owner)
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
    receiver: mpsc::UnboundedReceiver<FileApprovalDecisionDto>,
}

impl Waiter<'_> {
    /// What the person is asked to answer.
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    /// The answer; a request that ended without one counts as declined. A `DontSuggest` on the way
    /// calls `on_dont_suggest` and keeps waiting: it does not decide the question.
    pub(crate) async fn answer(
        mut self,
        mut on_dont_suggest: impl FnMut(),
    ) -> FileApprovalDecisionDto {
        loop {
            match self.receiver.recv().await {
                Some(FileApprovalDecisionDto::DontSuggest) => on_dont_suggest(),
                Some(decision) => return decision,
                None => return FileApprovalDecisionDto::Decline,
            }
        }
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

    fn owner(name: &str) -> ApprovalOwner {
        ApprovalOwner::new(name)
    }

    #[tokio::test]
    async fn the_answer_reaches_the_waiting_call_once() {
        let broker = ApprovalBroker::default();
        let waiter = broker.expect(&owner("request-1"));
        let id = waiter.id().to_owned();
        assert!(broker.decide(
            &id,
            &owner("request-1"),
            FileApprovalDecisionDto::ThisSession
        ));
        assert_eq!(
            waiter.answer(|| {}).await,
            FileApprovalDecisionDto::ThisSession
        );
        assert!(!broker.decide(
            &id,
            &owner("request-1"),
            FileApprovalDecisionDto::ThisQuestion
        ));
    }

    #[tokio::test]
    async fn an_answer_from_another_request_is_ignored() {
        let broker = ApprovalBroker::default();
        let waiter = broker.expect(&owner("request-1"));
        let id = waiter.id().to_owned();
        assert!(!broker.decide(
            &id,
            &owner("request-2"),
            FileApprovalDecisionDto::ThisSession
        ));
        // Still waiting for the right one.
        assert!(broker.decide(
            &id,
            &owner("request-1"),
            FileApprovalDecisionDto::ThisQuestion
        ));
        assert_eq!(
            waiter.answer(|| {}).await,
            FileApprovalDecisionDto::ThisQuestion
        );
    }

    #[tokio::test]
    async fn stopping_a_request_declines_only_its_approvals() {
        let broker = ApprovalBroker::default();
        let mine = broker.expect(&owner("a"));
        let other = broker.expect(&owner("b"));
        broker.decline_owner(&owner("a"));
        assert_eq!(mine.answer(|| {}).await, FileApprovalDecisionDto::Decline);
        let id = other.id().to_owned();
        assert!(broker.decide(&id, &owner("b"), FileApprovalDecisionDto::ThisQuestion));
    }

    #[tokio::test]
    async fn what_is_asked_after_a_stop_is_declined_until_the_owner_starts_again() {
        let broker = ApprovalBroker::default();
        broker.decline_owner(&owner("a"));
        assert_eq!(
            broker.expect(&owner("a")).answer(|| {}).await,
            FileApprovalDecisionDto::Decline
        );
        broker.reopen_owner(&owner("a"));
        let waiter = broker.expect(&owner("a"));
        let id = waiter.id().to_owned();
        assert!(broker.decide(&id, &owner("a"), FileApprovalDecisionDto::ThisSession));
        assert_eq!(
            waiter.answer(|| {}).await,
            FileApprovalDecisionDto::ThisSession
        );
    }

    #[tokio::test]
    async fn dont_suggest_reaches_the_waiting_call_without_deciding_it() {
        let broker = ApprovalBroker::default();
        let waiter = broker.expect(&owner("a"));
        let id = waiter.id().to_owned();
        assert!(broker.decide(&id, &owner("a"), FileApprovalDecisionDto::DontSuggest));
        // The question is still open: it can be answered, and the action was reported.
        assert!(broker.decide(&id, &owner("a"), FileApprovalDecisionDto::DontSuggest));
        assert!(broker.decide(&id, &owner("a"), FileApprovalDecisionDto::ThisQuestion));
        let mut suggestions = 0;
        let decision = waiter.answer(|| suggestions += 1).await;
        assert_eq!(decision, FileApprovalDecisionDto::ThisQuestion);
        assert_eq!(suggestions, 2);
        assert!(!broker.decide(&id, &owner("a"), FileApprovalDecisionDto::DontSuggest));
    }

    #[tokio::test]
    async fn a_dropped_waiter_leaves_nothing_behind() {
        let broker = ApprovalBroker::default();
        let id = {
            let waiter = broker.expect(&owner("a"));
            waiter.id().to_owned()
        };
        assert!(!broker.decide(&id, &owner("a"), FileApprovalDecisionDto::ThisQuestion));
    }
}
