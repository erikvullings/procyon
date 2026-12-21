//! Changing files from a turn (task 0371), the same for the chat and the terminal: `edit_file` and
//! `write_file` end up in [`FolderChanges`], which works the change out, asks the person unless a
//! grant, auto-approve or their own words already cover it, and writes it through the VFS
//! provider. Several changes of one reply are asked one at a time; the answer arrives through the
//! [`ApprovalBroker`].

use async_trait::async_trait;
use fm_transport_dto::{FileApprovalDecisionDto, FileApprovalDto, FileApprovalKindDto};
use fm_vfs::ProviderRegistry;
use sendril_agent::edit::EditRequest;
use sendril_agent::{
    ApprovalKind, CallOutcome, FileApproval, FileChange, FileChanges, ToolContext, ToolOutput,
    redact_secrets,
};

use super::approver::{Answer, Approver};
use super::command_assessment::assessment_dto;
use super::edit::{self, NewText, PendingEdit};
use super::sandbox::ToolHost;
use super::write::{
    FileWriter, MAX_BYTES_PER_QUESTION, MAX_FILES_PER_QUESTION, WriteError, check,
    explicit_destination,
};
use crate::agent::learned_rules::Call;

/// How long what the person allowed lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GrantScope {
    /// Until the next question.
    Question,
    /// For the whole session or conversation.
    Session,
}

impl GrantScope {
    fn of(decision: FileApprovalDecisionDto) -> Self {
        // Accepting a rule is a yes for this question, like a plain one.
        if decision == FileApprovalDecisionDto::ThisSession {
            Self::Session
        } else {
            Self::Question
        }
    }
}

/// Names the folder new files are created in, which is what a grant for new files covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderKey(String);

impl FolderKey {
    pub(crate) fn new(folder: impl Into<String>) -> Self {
        Self(folder.into())
    }
}

/// What the person allowed without being asked again, and what this question already wrote.
#[derive(Debug, Default)]
pub(crate) struct Grants {
    /// Edits are allowed, for this question or the whole session.
    edit: Option<GrantScope>,
    /// New files are allowed in this folder, with the same scope.
    write: Option<(FolderKey, GrantScope)>,
    written_files: usize,
    written_bytes: usize,
    /// Source tools (`<source>.<tool>`) the person allowed for the rest of the session.
    tools: std::collections::BTreeSet<String>,
}

impl Grants {
    /// A new question starts with fresh limits, and only a session-wide grant survives.
    pub(crate) fn new_question(&mut self) {
        if self.edit == Some(GrantScope::Question) {
            self.edit = None;
        }
        if self
            .write
            .as_ref()
            .is_some_and(|(_, scope)| *scope == GrantScope::Question)
        {
            self.write = None;
        }
        self.written_files = 0;
        self.written_bytes = 0;
    }

    /// Whether the person allowed this source tool for the session (task 0370).
    pub(super) fn tool_granted(&self, tool: &str) -> bool {
        self.tools.contains(tool)
    }

    /// Allows a source tool for the rest of the session. "This question" is not a standing choice
    /// for code from outside the app.
    pub(super) fn grant_tool(&mut self, tool: &str) {
        self.tools.insert(tool.to_owned());
    }

    fn edits_granted(&self) -> bool {
        self.edit.is_some()
    }

    fn grant_edits(&mut self, scope: GrantScope) {
        self.edit = Some(scope);
    }

    fn writes_granted(&self, folder: &FolderKey) -> bool {
        self.write.as_ref().is_some_and(|(held, _)| held == folder)
    }

    fn grant_writes(&mut self, folder: &FolderKey, scope: GrantScope) {
        self.write = Some((folder.clone(), scope));
    }

    /// Counts a file of `bytes` against this question's limits; `false` when it would exceed them.
    fn reserve(&mut self, bytes: usize) -> bool {
        if self.written_files < MAX_FILES_PER_QUESTION
            && self.written_bytes + bytes <= MAX_BYTES_PER_QUESTION
        {
            self.written_files += 1;
            self.written_bytes += bytes;
            true
        } else {
            false
        }
    }
}

/// Where a host keeps [`Grants`]: in its terminal session or its chat conversation.
pub(crate) trait GrantAccess: Send + Sync {
    /// Runs `access` on the grants.
    fn with(&self, access: &mut dyn FnMut(&mut Grants));
}

pub(super) fn read<T>(grants: &dyn GrantAccess, read: impl Fn(&Grants) -> T) -> T {
    let mut value = None;
    grants.with(&mut |grants| value = Some(read(grants)));
    value.expect("the grants were read")
}

/// What kind of change is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChangeKind {
    Edit,
    Create,
    /// Never granted for a question or a session: a deletion is asked every time.
    Delete,
}

impl ChangeKind {
    fn approval_kind(self) -> ApprovalKind {
        match self {
            Self::Edit => ApprovalKind::Edit,
            Self::Create => ApprovalKind::Create,
            Self::Delete => ApprovalKind::Delete,
        }
    }
}

/// The grants of every chat conversation (the terminal keeps its own in the session).
#[derive(Default)]
pub(crate) struct ConversationGrants(
    std::sync::Mutex<std::collections::HashMap<uuid::Uuid, Grants>>,
);

impl ConversationGrants {
    /// Forgets what the person allowed in a conversation that no longer exists.
    pub(crate) fn forget(&self, conversation: uuid::Uuid) {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&conversation);
    }

    /// The grants of one conversation, for the file changes of a request.
    pub(crate) fn of(&self, conversation: uuid::Uuid) -> ConversationGrantAccess<'_> {
        ConversationGrantAccess {
            store: self,
            conversation,
        }
    }
}

/// One conversation's [`Grants`] inside a [`ConversationGrants`].
pub(crate) struct ConversationGrantAccess<'a> {
    store: &'a ConversationGrants,
    conversation: uuid::Uuid,
}

impl GrantAccess for ConversationGrantAccess<'_> {
    fn with(&self, access: &mut dyn FnMut(&mut Grants)) {
        let mut all = self
            .store
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        access(all.entry(self.conversation).or_default());
    }
}

/// The file changes of one request over one working folder.
pub(crate) struct FolderChanges<'a> {
    providers: &'a ProviderRegistry,
    host: Option<&'a ToolHost>,
    writer: Option<FileWriter>,
    /// Names the folder in a grant.
    folder_key: FolderKey,
    /// What the person wrote in this question, for a file they named themselves.
    question: &'a str,
    grants: &'a dyn GrantAccess,
    /// Asks the person; shared with the request's other questions.
    approver: &'a Approver<'a>,
}

/// What a change needs besides its own text.
pub(crate) struct ChangeScope<'a> {
    pub(crate) providers: &'a ProviderRegistry,
    pub(crate) host: Option<&'a ToolHost>,
    /// The folder the tools read from, as a location URL.
    pub(crate) tools_folder: &'a str,
    /// The folder new files go in when it is not the tools folder (a terminal inside its root).
    pub(crate) working_directory: Option<&'a str>,
    pub(crate) question: &'a str,
    pub(crate) grants: &'a dyn GrantAccess,
    pub(crate) approver: &'a Approver<'a>,
}

impl<'a> FolderChanges<'a> {
    pub(crate) fn new(scope: ChangeScope<'a>) -> Self {
        let working_directory = scope.working_directory.unwrap_or(scope.tools_folder);
        Self {
            providers: scope.providers,
            host: scope.host,
            writer: FileWriter::open(scope.providers, working_directory, scope.tools_folder),
            folder_key: FolderKey::new(working_directory),
            question: scope.question,
            grants: scope.grants,
            approver: scope.approver,
        }
    }

    /// Whether the change may be written: allowed already, or the person says yes now. A yes
    /// also grants the same kind of change for the question or the session.
    async fn approved(
        &self,
        ctx: &ToolContext<'_>,
        kind: ChangeKind,
        change: &FileChange,
        bytes: usize,
        allowed: bool,
    ) -> bool {
        let granted = || match kind {
            ChangeKind::Edit => read(self.grants, Grants::edits_granted),
            ChangeKind::Create => read(self.grants, |grants| {
                grants.writes_granted(&self.folder_key)
            }),
            ChangeKind::Delete => false,
        };
        // The permission policy (task 0391) may already have approved the call.
        if allowed || ctx.approved {
            return true;
        }
        let approval = FileApproval {
            id: String::new(),
            kind: kind.approval_kind(),
            path: change.path.clone(),
            diff: change.diff.clone(),
            added: change.added,
            removed: change.removed,
            bytes,
            proposal: None,
            assessment: None,
            sandboxed: None,
        };
        // The rules name the tool the model called; `multi_edit` asks as an edit.
        let tool = match kind {
            ChangeKind::Edit => "edit_file",
            ChangeKind::Create => "write_file",
            // Not a real tool: no rule is learned from a deletion (`generalize_call`).
            ChangeKind::Delete => "delete_file",
        };
        let subjects = [change.path.clone()];
        let call = Call {
            tool,
            subjects: &subjects,
        };
        match self.approver.ask(ctx, approval, call, &granted).await {
            Answer::AlreadyAllowed => true,
            Answer::No => false,
            Answer::Yes(decision) => {
                let scope = GrantScope::of(decision);
                self.grants.with(&mut |grants| match kind {
                    ChangeKind::Edit => grants.grant_edits(scope),
                    ChangeKind::Create => grants.grant_writes(&self.folder_key, scope),
                    ChangeKind::Delete => {}
                });
                true
            }
        }
    }

    async fn write_edit(&self, ctx: &ToolContext<'_>, pending: &PendingEdit) -> ToolOutput {
        let bytes = pending.change.after_len;
        if !self
            .approved(ctx, ChangeKind::Edit, &pending.change, bytes, false)
            .await
        {
            return ToolOutput::new(
                format!("Declined the edit to {}", pending.path),
                format!(
                    "The person declined the edit to {}. Do not try again. Stop and wait for \
                     their next message.",
                    pending.path
                ),
            )
            .with_kind(CallOutcome::Declined);
        }
        match edit::apply(self.providers, pending).await {
            Ok(()) => {
                let output = ToolOutput::new(pending.step(), pending.result())
                    .with_change(pending.change.clone());
                match pending.tier() {
                    Some(tier) => output.with_edit_tier(tier),
                    None => output,
                }
            }
            Err(error) => ToolOutput::error(format!("Could not edit {}", pending.path), error),
        }
    }
}

#[async_trait]
impl FileChanges for FolderChanges<'_> {
    async fn edit(&self, ctx: &ToolContext<'_>, request: EditRequest) -> ToolOutput {
        let new = NewText::Edits(std::slice::from_ref(&request));
        match edit::prepare(self.host, self.providers, &request.path, new).await {
            Ok(pending) => self.write_edit(ctx, &pending).await,
            Err(error) => ToolOutput::error_of(
                error.outcome,
                format!("Could not edit {}", request.path),
                error.message,
            ),
        }
    }

    async fn edit_many(
        &self,
        ctx: &ToolContext<'_>,
        path: &str,
        edits: Vec<EditRequest>,
    ) -> ToolOutput {
        match edit::prepare(self.host, self.providers, path, NewText::Edits(&edits)).await {
            Ok(pending) => self.write_edit(ctx, &pending).await,
            Err(error) => ToolOutput::error_of(
                error.outcome,
                format!("Could not edit {path}"),
                error.message,
            ),
        }
    }

    async fn replace(&self, ctx: &ToolContext<'_>, path: &str, content: &str) -> ToolOutput {
        let step = format!("Could not write {path}");
        if let Err(error) = check(path, content) {
            return ToolOutput::error(step, error);
        }
        let exists = match self.host {
            Some(host) => host.document_location(self.providers, path).await.is_ok(),
            None => false,
        };
        if !exists {
            return self.create_at(ctx, path, content, true).await;
        }
        let text = redact_secrets(content);
        match edit::prepare(self.host, self.providers, path, NewText::Whole(&text)).await {
            Ok(pending) => self.write_edit(ctx, &pending).await,
            Err(error) => ToolOutput::error_of(error.outcome, step, error.message),
        }
    }

    async fn create(&self, ctx: &ToolContext<'_>, path: &str, content: &str) -> ToolOutput {
        self.create_at(ctx, path, content, false).await
    }

    async fn delete(&self, ctx: &ToolContext<'_>, path: &str) -> ToolOutput {
        let step = format!("Could not delete {path}");
        if let Err(error) = check(path, "") {
            return ToolOutput::error(step, error);
        }
        let Some(host) = self.host else {
            return ToolOutput::error(step, "the working folder cannot be reached.");
        };
        let location = match host.delete_location(self.providers, path).await {
            Ok(location) => location,
            Err(error) => return ToolOutput::error(step, error),
        };
        // Only a file the checkpoint can keep, so that a rewind brings it back.
        let before = match edit::read_text(self.providers, &location, path).await {
            Ok(text) => text,
            Err(error) => {
                return ToolOutput::error(
                    step,
                    format!(
                        "{error} Only small text files are deleted here, so that the deletion \
                         can be undone; use the file operations for others."
                    ),
                );
            }
        };
        let change = FileChange::deletion(path, &before);
        if !self
            .approved(ctx, ChangeKind::Delete, &change, 0, false)
            .await
        {
            return ToolOutput::new(
                format!("Declined deleting {path}"),
                format!(
                    "The person declined to delete {path}. Do not try again. Stop and wait for \
                     their next message."
                ),
            )
            .with_kind(CallOutcome::Declined);
        }
        match edit::remove(self.providers, &location, path, &change).await {
            Ok(()) => ToolOutput::new(
                format!("Deleted {path} (−{})", change.removed),
                format!("Deleted {path}: {} line(s) removed.", change.removed),
            )
            .with_change(change),
            Err(error) => ToolOutput::error(step, error),
        }
    }
}

impl FolderChanges<'_> {
    /// Creates `path` (relative to the working folder). `exact` keeps the name even when the
    /// model did not take it from the person's words: an existing file is then an error, never a
    /// numbered sibling.
    async fn create_at(
        &self,
        ctx: &ToolContext<'_>,
        name: &str,
        content: &str,
        exact: bool,
    ) -> ToolOutput {
        let step = format!("Could not create {name}");
        if let Err(error) = check(name, content) {
            return ToolOutput::error(step, error);
        }
        // Resolved through links: a folder that is a link out of the working folder is refused.
        if let (Some(host), Some(writer)) = (self.host, &self.writer)
            && let Err(error) = host.footprint_path(&writer.tool_path(name))
        {
            return ToolOutput::error(step, error);
        }
        let shown = FileChange::between(name, None, &redact_secrets(content));
        // A file the person named in their own words is created without asking, under that name.
        let explicit = explicit_destination(self.question, name);
        if !self
            .approved(ctx, ChangeKind::Create, &shown, content.len(), explicit)
            .await
        {
            return ToolOutput::new(
                format!("Declined creating {name}"),
                "The person declined to create files. Do not try again. Stop and wait for their \
                 next message.",
            )
            .with_kind(CallOutcome::Declined);
        }
        let mut reserved = false;
        self.grants
            .with(&mut |grants| reserved = grants.reserve(content.len()));
        let created = if !reserved {
            Err(WriteError::QuestionLimit)
        } else {
            match &self.writer {
                Some(writer) => writer.create(name, content, !explicit && !exact).await,
                None => Err(WriteError::Folder),
            }
        };
        match created {
            Ok(created) => {
                // The file holds the redacted text, so the diff shown holds it too.
                let change =
                    FileChange::between(&created.tool_path, None, &redact_secrets(content));
                ToolOutput::new(created.step(), created.result()).with_change(change)
            }
            Err(error) => ToolOutput::error(step, error),
        }
    }
}

/// The lines a change added and removed, for a wire DTO.
pub(crate) fn line_counts(change: &FileChange) -> (u32, u32) {
    (
        u32::try_from(change.added).unwrap_or(u32::MAX),
        u32::try_from(change.removed).unwrap_or(u32::MAX),
    )
}

/// An approval as the wire shows it.
pub(crate) fn approval_dto(approval: &FileApproval) -> FileApprovalDto {
    FileApprovalDto {
        id: approval.id.clone(),
        kind: match approval.kind {
            ApprovalKind::Edit => FileApprovalKindDto::Edit,
            ApprovalKind::Create => FileApprovalKindDto::Create,
            ApprovalKind::Delete => FileApprovalKindDto::Delete,
            ApprovalKind::ToolCall => FileApprovalKindDto::ToolCall,
        },
        path: approval.path.clone(),
        diff: approval.diff.clone(),
        added: u32::try_from(approval.added).unwrap_or(u32::MAX),
        removed: u32::try_from(approval.removed).unwrap_or(u32::MAX),
        bytes: u32::try_from(approval.bytes).unwrap_or(u32::MAX),
        proposal: approval
            .proposal
            .as_ref()
            .map(|proposal| fm_transport_dto::RuleProposalDto {
                tool: proposal.rule.tool.clone(),
                pattern: proposal.rule.pattern.clone(),
            }),
        command: approval.assessment.as_deref().map(assessment_dto),
    }
}
