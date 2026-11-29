//! A change to a file the assistant waits to make until the person approves it (task 0371). The
//! chat and the terminal share these types: the same card, the same answer.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Whether an approval changes a file or creates one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FileApprovalKindDto {
    /// A change to an existing file.
    Edit,
    /// A new file.
    Create,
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
}

/// What the person decided about a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FileApprovalDecisionDto {
    /// Write it, and the changes of the same kind for the rest of this question.
    ThisQuestion,
    /// Write it, and the changes of the same kind for the rest of this conversation or session.
    ThisSession,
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
