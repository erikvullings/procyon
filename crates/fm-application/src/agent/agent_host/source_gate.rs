//! The person's yes before a tool from outside the app runs (task 0370), or before any other call
//! the permission policy wants approved (task 0391), through the same approval card as file
//! changes. A yes for "this session" is remembered for that tool; a plain yes covers this one
//! call. Accepting edits does not cover tools from outside the app: they are code the person did
//! not write.

use async_trait::async_trait;
use fm_transport_dto::FileApprovalDecisionDto;
use sendril_agent::text::truncate_to_bytes;
use sendril_agent::{
    ApprovalKind, FileApproval, PermissionGate, PermissionRequest, SourceCall, SourceGate,
    ToolContext, redact_secrets,
};
use serde_json::Value;

use super::approver::{Answer, Approver};
use super::changes::{GrantAccess, read};
use crate::agent::learned_rules::Call;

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
        ask_for_call(
            self.approver,
            self.grants,
            ctx,
            Call {
                tool: call.name,
                subjects: &[],
            },
            call.arguments,
        )
        .await
    }
}

/// Asks before a call the permission policy wants approved, for tools that do not ask by
/// themselves (task 0391).
pub(crate) struct PermissionApprovals<'a> {
    pub(crate) approver: &'a Approver<'a>,
    pub(crate) grants: &'a dyn GrantAccess,
}

#[async_trait]
impl PermissionGate for PermissionApprovals<'_> {
    async fn allow(&self, ctx: &ToolContext<'_>, request: PermissionRequest<'_>) -> bool {
        ask_for_call(
            self.approver,
            self.grants,
            ctx,
            Call {
                tool: request.tool,
                subjects: request.subjects,
            },
            request.arguments,
        )
        .await
    }
}

/// Shows the call of `tool` with its `arguments` on the approval card, unless the person already
/// allowed the tool for the session, and remembers a yes for the session.
async fn ask_for_call(
    approver: &Approver<'_>,
    grants: &dyn GrantAccess,
    ctx: &ToolContext<'_>,
    call: Call<'_>,
    arguments: &Value,
) -> bool {
    let tool = call.tool.to_owned();
    // A plain text argument (a plan) is shown as written, not as an escaped JSON string.
    let shown = match arguments {
        Value::String(text) => text.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    let shown = redact_secrets(truncate_to_bytes(&shown, MAX_SHOWN_ARGUMENT_BYTES));
    let approval = FileApproval {
        id: String::new(),
        kind: ApprovalKind::ToolCall,
        path: tool.clone(),
        bytes: shown.len(),
        diff: shown,
        added: 0,
        removed: 0,
        proposal: None,
        assessment: None,
        // `exec` runs in the OS sandbox unless the call leaves it; every other tool is no command.
        sandboxed: (tool == "exec").then(|| {
            !arguments
                .get("unsandboxed")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                && ctx.commands.is_some_and(|runner| runner.runs_in_sandbox())
        }),
    };
    let granted = || read(grants, |grants| grants.tool_granted(&tool));
    match approver.ask(ctx, approval, call, &granted).await {
        Answer::AlreadyAllowed => true,
        Answer::No => false,
        Answer::Yes(decision) => {
            if decision == FileApprovalDecisionDto::ThisSession {
                grants.with(&mut |grants| grants.grant_tool(&tool));
            }
            true
        }
    }
}
