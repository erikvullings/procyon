//! Asking the person about one request's changes and tool calls, one question at a time (tasks
//! 0371 and 0370). File changes and source tool calls share the lock, because the terminal shows a
//! single card and a second one would replace the first.

use fm_agent::{FileApproval, ToolContext};
use fm_transport_dto::FileApprovalDecisionDto;

use super::approvals::{ApprovalBroker, ApprovalOwner};

/// How long a question waits for an answer before it counts as declined.
const APPROVAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// What came of asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Something already allowed it, so nobody was asked.
    AlreadyAllowed,
    /// The person said yes, for this question or for the session.
    Yes(FileApprovalDecisionDto),
    /// The person said no, the request was stopped, or nobody answered.
    No,
}

/// Asks on behalf of one request.
pub(crate) struct Approver<'a> {
    broker: &'a ApprovalBroker,
    owner: &'a ApprovalOwner,
    /// Asks one person at a time even when calls run together.
    one_at_a_time: tokio::sync::Mutex<()>,
}

impl<'a> Approver<'a> {
    /// The approver of a request that starts now: it may ask, even if the owner's last request
    /// was stopped.
    pub(crate) fn new(broker: &'a ApprovalBroker, owner: &'a ApprovalOwner) -> Self {
        broker.reopen_owner(owner);
        Self {
            broker,
            owner,
            one_at_a_time: tokio::sync::Mutex::new(()),
        }
    }

    /// Asks about `approval` (its id is filled in here) unless `allowed` says yes once it is this
    /// question's turn: a grant given for the question before covers the ones waiting. A no stops
    /// the request's other questions too, since the model is told to stop.
    pub(crate) async fn ask(
        &self,
        ctx: &ToolContext<'_>,
        mut approval: FileApproval,
        allowed: &(dyn Fn() -> bool + Sync),
    ) -> Answer {
        let _turn = self.one_at_a_time.lock().await;
        if allowed() {
            return Answer::AlreadyAllowed;
        }
        if self.broker.is_stopped(self.owner) {
            return Answer::No;
        }
        let waiter = self.broker.expect(self.owner);
        waiter.id().clone_into(&mut approval.id);
        ctx.announce(approval);
        // A request that ended while waiting (a closed tab, a dropped connection) never answers.
        let decision = tokio::time::timeout(APPROVAL_TIMEOUT, waiter.answer())
            .await
            .unwrap_or(FileApprovalDecisionDto::Decline);
        if decision == FileApprovalDecisionDto::Decline {
            self.broker.decline_owner(self.owner);
            return Answer::No;
        }
        Answer::Yes(decision)
    }
}
