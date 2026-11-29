//! The person's yes before a tool from outside the app runs (task 0370), through the same
//! approval card as file changes. A yes for "this session" is remembered for that tool; a plain
//! yes covers this one call. Auto-approve does not cover these tools: they are code the person
//! did not write.

use async_trait::async_trait;
use fm_agent::{
    ApprovalKind, FileApproval, SourceCall, SourceGate, ToolContext, redact_secrets,
    truncate_to_bytes,
};
use fm_transport_dto::FileApprovalDecisionDto;

use super::approver::{Answer, Approver};
use super::changes::{GrantAccess, read};

/// Most bytes of the arguments shown on the card.
const MAX_SHOWN_ARGUMENT_BYTES: usize = 4 * 1024;

/// Asks before each source tool call that is not already allowed.
pub(crate) struct SourceApprovals<'a> {
    pub(crate) approver: &'a Approver<'a>,
    pub(crate) grants: &'a dyn GrantAccess,
}

#[async_trait]
impl SourceGate for SourceApprovals<'_> {
    async fn allow(&self, ctx: &ToolContext<'_>, call: SourceCall<'_>) -> bool {
        // The name the model knows, so the card and the grant say what the model called.
        let tool = call.name.to_owned();
        let shown = serde_json::to_string_pretty(call.arguments).unwrap_or_default();
        let shown = redact_secrets(truncate_to_bytes(&shown, MAX_SHOWN_ARGUMENT_BYTES));
        let approval = FileApproval {
            id: String::new(),
            kind: ApprovalKind::ToolCall,
            path: tool.clone(),
            bytes: shown.len(),
            diff: shown,
            added: 0,
            removed: 0,
        };
        let granted = || read(self.grants, |grants| grants.tool_granted(&tool));
        match self.approver.ask(ctx, approval, &granted).await {
            Answer::AlreadyAllowed => true,
            Answer::No => false,
            Answer::Yes(decision) => {
                if decision == FileApprovalDecisionDto::ThisSession {
                    self.grants.with(&mut |grants| grants.grant_tool(&tool));
                }
                true
            }
        }
    }
}
