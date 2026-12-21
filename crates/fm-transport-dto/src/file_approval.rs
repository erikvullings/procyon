//! A change to a file the assistant waits to make until the person approves it (task 0371). The
//! chat and the terminal share these types: the same card, the same answer.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Whether an approval changes a file, creates one or removes one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FileApprovalKindDto {
    /// A change to an existing file.
    Edit,
    /// A new file.
    Create,
    /// A file the assistant removes (`apply_patch`); `diff` shows every line as removed.
    Delete,
    /// A call of a tool from a program outside the app (an MCP server); `diff` holds its arguments.
    ToolCall,
}

/// A change waiting for the person's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileApprovalDto {
    /// Names the approval when the person answers.
    pub id: String,
    /// Whether it changes a file or creates one.
    pub kind: FileApprovalKindDto,
    /// The file, relative to the working folder.
    pub path: String,
    /// The change as a unified diff.
    pub diff: String,
    /// Lines added.
    pub added: u32,
    /// Lines removed.
    pub removed: u32,
    /// Size of the new text, in bytes.
    pub bytes: u32,
    /// A rule the person may accept with this approval, offered once they approved the same kind
    /// of call several times (task 0409).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal: Option<RuleProposalDto>,
    /// What the command does, when the approval is for a command line (`exec`, task 0429): the
    /// backend's own reading of it, never the model's explanation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<crate::CommandAssessmentDto>,
}

/// An `allow` rule offered next to an approval (task 0409).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuleProposalDto {
    /// The tool names the rule covers.
    pub tool: String,
    /// The subjects it covers (`git status*`, `src/features/*`); none covers every call of the
    /// tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
}

/// What the person decided about a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FileApprovalDecisionDto {
    /// Write it, and the changes of the same kind for the rest of this question.
    ThisQuestion,
    /// Write it, and the changes of the same kind for the rest of this conversation or session.
    ThisSession,
    /// Write it like [`ThisQuestion`](Self::ThisQuestion), and add the offered rule to the
    /// permission settings as an `allow` rule (task 0409).
    AlwaysAllow,
    /// Never offer the proposed rule again (task 0409). An action beside the answer, not an
    /// answer: the question stays open until the person approves or declines.
    DontSuggest,
    /// Write nothing; the assistant stops.
    Decline,
}

/// The person's answer to one approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileApprovalAnswerDto {
    /// The approval being answered.
    pub id: String,
    /// The request that asked: the chat's request id or the terminal's session id. An answer from
    /// anyone else is ignored.
    pub owner: String,
    /// What the person decided.
    pub decision: FileApprovalDecisionDto,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The HTTP adapter and the Tauri channel both carry this serde form, so it is the contract.
    #[test]
    fn a_proposal_and_the_rule_decisions_have_the_wire_form_both_adapters_read() {
        let approval = FileApprovalDto {
            id: "a".into(),
            kind: FileApprovalKindDto::ToolCall,
            path: "exec".into(),
            diff: "{}".into(),
            added: 0,
            removed: 0,
            bytes: 2,
            proposal: Some(RuleProposalDto {
                tool: "exec".into(),
                pattern: Some("git status*".into()),
            }),
            command: None,
        };
        let json = serde_json::to_value(&approval).unwrap();
        assert_eq!(
            json["proposal"],
            serde_json::json!({"tool": "exec", "pattern": "git status*"})
        );
        let without = FileApprovalDto {
            proposal: None,
            ..approval
        };
        assert!(
            serde_json::to_value(&without)
                .unwrap()
                .get("proposal")
                .is_none()
        );
        for (decision, wire) in [
            (FileApprovalDecisionDto::AlwaysAllow, "alwaysAllow"),
            (FileApprovalDecisionDto::DontSuggest, "dontSuggest"),
        ] {
            assert_eq!(serde_json::to_value(decision).unwrap(), wire);
            let answer: FileApprovalAnswerDto = serde_json::from_value(
                serde_json::json!({"id": "a", "owner": "o", "decision": wire}),
            )
            .unwrap();
            assert_eq!(answer.decision, decision);
        }
    }
}
