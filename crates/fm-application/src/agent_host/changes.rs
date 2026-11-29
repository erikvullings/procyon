//! Changing files from a turn (task 0371), the same for the chat and the terminal: `edit_file` and
//! `write_file` end up in [`FolderChanges`], which works the change out, asks the person unless a
//! grant, auto-approve or their own words already cover it, and writes it through the VFS
//! provider. Several changes of one reply are asked one at a time; the answer arrives through the
//! [`ApprovalBroker`].

use async_trait::async_trait;
use fm_agent::{
    ApprovalKind, EditRequest, FileApproval, FileChange, FileChanges, ToolContext, ToolOutput,
    redact_secrets,
};
use fm_transport_dto::{FileApprovalDecisionDto, FileApprovalDto, FileApprovalKindDto};
use fm_vfs::ProviderRegistry;

use super::approvals::{ApprovalBroker, ApprovalOwner};
use super::edit::{self, PendingEdit};
use super::sandbox::ToolHost;
use super::write::{
    FileWriter, MAX_BYTES_PER_QUESTION, MAX_FILES_PER_QUESTION, WriteError, check,
    explicit_destination,
};

/// How long a change waits for an answer before it counts as declined.
const APPROVAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15 * 60);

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

fn read<T>(grants: &dyn GrantAccess, read: impl Fn(&Grants) -> T) -> T {
    let mut value = None;
    grants.with(&mut |grants| value = Some(read(grants)));
    value.expect("the grants were read")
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
    auto_approve: bool,
    grants: &'a dyn GrantAccess,
    approvals: &'a ApprovalBroker,
    /// The request that asks; its approvals are declined when it stops.
    owner: &'a ApprovalOwner,
    /// Asks one person at a time even when edits of different files run together.
    asking: tokio::sync::Mutex<()>,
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
    pub(crate) auto_approve: bool,
    pub(crate) grants: &'a dyn GrantAccess,
    pub(crate) approvals: &'a ApprovalBroker,
    pub(crate) owner: &'a ApprovalOwner,
}

impl<'a> FolderChanges<'a> {
    pub(crate) fn new(scope: ChangeScope<'a>) -> Self {
        // A new request may ask, even if the owner's last one was stopped.
        scope.approvals.reopen_owner(scope.owner);
        let working_directory = scope.working_directory.unwrap_or(scope.tools_folder);
        Self {
            providers: scope.providers,
            host: scope.host,
            writer: FileWriter::open(scope.providers, working_directory, scope.tools_folder),
            folder_key: FolderKey::new(working_directory),
            question: scope.question,
            auto_approve: scope.auto_approve,
            grants: scope.grants,
            approvals: scope.approvals,
            owner: scope.owner,
            asking: tokio::sync::Mutex::new(()),
        }
    }

    /// Whether the change may be written: allowed already, or the person says yes now. A yes
    /// also grants the same kind of change for the question or the session.
    async fn approved(
        &self,
        ctx: &ToolContext<'_>,
        kind: ApprovalKind,
        change: &FileChange,
        bytes: usize,
        allowed: bool,
    ) -> bool {
        // One card at a time; a grant given for the one before covers the ones waiting.
        let _one_at_a_time = self.asking.lock().await;
        let granted = || match kind {
            ApprovalKind::Edit => read(self.grants, Grants::edits_granted),
            ApprovalKind::Create => read(self.grants, |grants| {
                grants.writes_granted(&self.folder_key)
            }),
        };
        if allowed || self.auto_approve || granted() {
            return true;
        }
        if self.approvals.is_stopped(self.owner) {
            return false;
        }
        let waiter = self.approvals.expect(self.owner);
        ctx.announce(FileApproval {
            id: waiter.id().to_owned(),
            kind,
            path: change.path.clone(),
            diff: change.diff.clone(),
            added: change.added,
            removed: change.removed,
            bytes,
        });
        // A request that ended while waiting (a closed tab, a dropped connection) never answers.
        let decision = tokio::time::timeout(APPROVAL_TIMEOUT, waiter.answer())
            .await
            .unwrap_or(FileApprovalDecisionDto::Decline);
        let scope = GrantScope::of(decision);
        if decision == FileApprovalDecisionDto::Decline {
            // The model is told to stop, so the changes queued behind this one are declined too
            // instead of asking again.
            self.approvals.decline_owner(self.owner);
            return false;
        }
        self.grants.with(&mut |grants| match kind {
            ApprovalKind::Edit => grants.grant_edits(scope),
            ApprovalKind::Create => grants.grant_writes(&self.folder_key, scope),
        });
        true
    }

    async fn write_edit(&self, ctx: &ToolContext<'_>, pending: &PendingEdit) -> ToolOutput {
        let bytes = pending.change.after_len;
        if !self
            .approved(ctx, ApprovalKind::Edit, &pending.change, bytes, false)
            .await
        {
            return ToolOutput::new(
                format!("Declined the edit to {}", pending.path),
                format!(
                    "The person declined the edit to {}. Do not try again. Stop and wait for \
                     their next message.",
                    pending.path
                ),
            );
        }
        match edit::apply(self.providers, pending).await {
            Ok(()) => ToolOutput::new(pending.step(), pending.result())
                .with_change(pending.change.clone()),
            Err(error) => ToolOutput::error(format!("Could not edit {}", pending.path), error),
        }
    }
}

#[async_trait]
impl FileChanges for FolderChanges<'_> {
    async fn edit(&self, ctx: &ToolContext<'_>, request: EditRequest) -> ToolOutput {
        match edit::prepare(self.host, self.providers, &request).await {
            Ok(pending) => self.write_edit(ctx, &pending).await,
            Err(error) => ToolOutput::error(format!("Could not edit {}", request.path), error),
        }
    }

    async fn create(&self, ctx: &ToolContext<'_>, name: &str, content: &str) -> ToolOutput {
        let step = format!("Could not create {name}");
        if let Err(error) = check(name, content) {
            return ToolOutput::error(step, error);
        }
        let shown = FileChange::between(name, None, &redact_secrets(content));
        // A file the person named in their own words is created without asking, under that name.
        let explicit = explicit_destination(self.question, name);
        if !self
            .approved(ctx, ApprovalKind::Create, &shown, content.len(), explicit)
            .await
        {
            return ToolOutput::new(
                format!("Declined creating {name}"),
                "The person declined to create files. Do not try again. Stop and wait for their \
                 next message.",
            );
        }
        let mut reserved = false;
        self.grants
            .with(&mut |grants| reserved = grants.reserve(content.len()));
        let created = if !reserved {
            Err(WriteError::QuestionLimit)
        } else {
            match &self.writer {
                Some(writer) => writer.create(name, content, !explicit).await,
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
        },
        path: approval.path.clone(),
        diff: approval.diff.clone(),
        added: u32::try_from(approval.added).unwrap_or(u32::MAX),
        removed: u32::try_from(approval.removed).unwrap_or(u32::MAX),
        bytes: u32::try_from(approval.bytes).unwrap_or(u32::MAX),
    }
}
