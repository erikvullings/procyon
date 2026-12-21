//! Asking the person about one request's changes and tool calls, one question at a time (tasks
//! 0371 and 0370). File changes and source tool calls share the lock, because the terminal shows a
//! single card and a second one would replace the first.

use fm_transport_dto::FileApprovalDecisionDto;
use sendril_agent::command_effects::{CommandSite, assess};
use sendril_agent::{FileApproval, ToolContext};

use super::approvals::{ApprovalBroker, ApprovalOwner};
use crate::agent::learned_rules::{Accept, Call, Learning};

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
    /// What the request learns from its approvals (task 0409); `None` when it learns nothing.
    learning: Option<Learning<'a>>,
    /// Where the request's commands run: what a command is judged against (task 0429).
    site: CommandSite,
}

impl<'a> Approver<'a> {
    /// The approver of a request that starts now: it may ask, even if the owner's last request
    /// was stopped.
    pub(crate) fn new(
        broker: &'a ApprovalBroker,
        owner: &'a ApprovalOwner,
        site: CommandSite,
    ) -> Self {
        broker.reopen_owner(owner);
        Self {
            broker,
            owner,
            one_at_a_time: tokio::sync::Mutex::new(()),
            learning: None,
            site,
        }
    }

    /// Offers rules from repeated approvals, and applies an accepted one from the next call on.
    pub(crate) fn learning(mut self, learning: Option<Learning<'a>>) -> Self {
        self.learning = learning;
        self
    }

    /// Asks about `approval` (its id is filled in here) unless `allowed` says yes once it is this
    /// question's turn: a grant given for the question before covers the ones waiting. A no stops
    /// the request's other questions too, since the model is told to stop. `call` names what is
    /// asked about, so repeated yeses can become a proposed rule and a rule accepted earlier in
    /// the request counts as allowed.
    pub(crate) async fn ask(
        &self,
        ctx: &ToolContext<'_>,
        mut approval: FileApproval,
        call: Call<'_>,
        allowed: &(dyn Fn() -> bool + Sync),
    ) -> Answer {
        let _turn = self.one_at_a_time.lock().await;
        if allowed()
            || self
                .learning
                .as_ref()
                .is_some_and(|learning| learning.accepted_covers(call))
        {
            return Answer::AlreadyAllowed;
        }
        if self.broker.is_stopped(self.owner) {
            return Answer::No;
        }
        let waiter = self.broker.expect(self.owner);
        waiter.id().clone_into(&mut approval.id);
        let offered = self
            .learning
            .as_ref()
            .and_then(|learning| learning.proposal(call));
        approval.proposal.clone_from(&offered);
        // What a command does is the classifier's reading, shown beside the model's own words.
        if call.tool == "exec"
            && let Some(command) = call.subjects.first()
        {
            let mut assessment = assess(command, &self.site, &[]);
            assessment.sandboxed = approval.sandboxed;
            approval.assessment = Some(Box::new(assessment));
        }
        ctx.announce(approval);
        // A request that ended while waiting (a closed tab, a dropped connection) never answers.
        // "Don't suggest again" is an action beside the answer: it stores the suppression and the
        // question stays open.
        let suppress = || {
            if let (Some(learning), Some(offered)) = (&self.learning, &offered) {
                learning.suppress(offered);
            }
        };
        let decision = tokio::time::timeout(APPROVAL_TIMEOUT, waiter.answer(suppress))
            .await
            .unwrap_or(FileApprovalDecisionDto::Decline);
        if decision == FileApprovalDecisionDto::Decline {
            self.broker.decline_owner(self.owner);
            if let Some(learning) = &self.learning {
                learning.declined(call);
            }
            return Answer::No;
        }
        if let Some(learning) = &self.learning {
            let accept = match decision {
                FileApprovalDecisionDto::AlwaysAllow => Accept::Always,
                _ => Accept::Once,
            };
            learning.approved(call, offered.as_ref(), accept);
        }
        Answer::Yes(decision)
    }
}
