//! Changing files from a turn (task 0371): `edit_file` and `write_file` run in the loop and ask the
//! host's [`FileChanges`] to do the work. The host decides whether the person must approve and
//! waits for the answer, so several changes of one reply cost one model round trip, and what it
//! wrote comes back as a [`FileChange`](crate::FileChange) beside the short text for the model.

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::command_effects::CommandAssessment;
use crate::edit::{EditFile, EditRequest, MultiEdit};
use crate::footprint::Footprint;
use crate::paths::{git_internal_refusal, is_git_internal};
use crate::policy::PermissionRule;
use crate::registry::ToolRegistry;
use crate::tool::{ToolContext, ToolEffect, ToolOutcome, ToolOutput, Typed, TypedTool};

/// What a change asks the person to approve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalKind {
    /// A change to an existing file.
    Edit,
    /// A new file.
    Create,
    /// A file removed (`apply_patch`, `*** Delete File:`); the diff shows every line as removed.
    Delete,
    /// A call of a tool from outside the app (task 0370); the diff holds its arguments.
    ToolCall,
}

/// A change waiting for the person's answer. The host's [`FileChanges`] makes one, announces it with
/// [`ToolContext::announce`] and waits; the loop reports it as
/// [`TurnEvent::Approval`](crate::TurnEvent::Approval).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileApproval {
    /// Names the approval when the person answers.
    pub id: String,
    /// Whether it changes a file or creates one.
    pub kind: ApprovalKind,
    /// The file, relative to the working folder.
    pub path: String,
    /// The change as a unified diff.
    pub diff: String,
    /// Lines added.
    pub added: usize,
    /// Lines removed.
    pub removed: usize,
    /// Size of the new text, in bytes.
    pub bytes: usize,
    /// A rule the person could accept with this approval, once they approved the same kind of
    /// call often enough (task 0409). The host fills it in; tools leave it `None`.
    pub proposal: Option<RuleProposal>,
    /// What a command line does, when the approval is for one (`exec`, task 0429): worked out by
    /// the command classifier, never by the model. The host fills it in; tools leave it `None`.
    pub assessment: Option<Box<CommandAssessment>>,
    /// Whether the command of an `exec` approval runs in the operating-system sandbox (task 0476):
    /// `None` when this is no command. The tool's gate fills it in from the call's arguments.
    pub sandboxed: Option<bool>,
}

/// An `allow` rule offered next to an approval. For a command line it was only worked out after
/// the command classifier cleared the line (task 0429), so the front end offers it as it comes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleProposal {
    /// The rule that accepting adds.
    pub rule: PermissionRule,
}

/// What the host does when the model changes a file. Every answer is a step line and a text for the
/// model, with the written change attached when something was written; a refusal, a declined
/// approval and a failure are texts for the model like any other result.
#[async_trait]
pub trait FileChanges: Send + Sync {
    /// Works the edit out against the file, asks the person when needed, and writes it.
    async fn edit(&self, ctx: &ToolContext<'_>, request: EditRequest) -> ToolOutput;
    /// Creates a new text file at `path` (subfolders allowed, task 0393) with `content`, asking
    /// the person when needed.
    async fn create(&self, ctx: &ToolContext<'_>, path: &str, content: &str) -> ToolOutput;
    /// Applies `edits` to the file at `path` together or not at all (`multi_edit`, task 0393).
    /// Hosts that cannot keep the default refusal.
    async fn edit_many(
        &self,
        _ctx: &ToolContext<'_>,
        path: &str,
        _edits: Vec<EditRequest>,
    ) -> ToolOutput {
        ToolOutput::error(
            format!("Could not edit {path}"),
            "several edits at once are not available here; use edit_file.",
        )
    }
    /// Removes the text file at `path`, asking the person when needed (`apply_patch`, task 0472).
    /// The host keeps the file's text with the change so a rewind can put it back, and refuses
    /// what it cannot restore: a folder, a link, a binary or a very large file. Hosts that cannot
    /// keep the default refusal.
    async fn delete(&self, _ctx: &ToolContext<'_>, path: &str) -> ToolOutput {
        ToolOutput::error(
            format!("Could not delete {path}"),
            "deleting files is not available here.",
        )
    }
    /// Moves or renames the file or folder `from` to `to` (`move_file`), asking the person when
    /// needed. Nothing is ever overwritten. Hosts that cannot keep the default refusal.
    async fn move_path(&self, _ctx: &ToolContext<'_>, from: &str, _to: &str) -> ToolOutput {
        ToolOutput::error(
            format!("Could not move {from}"),
            "moving files is not available here.",
        )
    }
    /// Copies the file `from` to `to` (`copy_file`), asking the person when needed. Nothing is
    /// ever overwritten. Hosts that cannot keep the default refusal.
    async fn copy_file(&self, _ctx: &ToolContext<'_>, from: &str, _to: &str) -> ToolOutput {
        ToolOutput::error(
            format!("Could not copy {from}"),
            "copying files is not available here.",
        )
    }
    /// Replaces the whole text of the file at `path`, or creates it (`write_file` with
    /// `overwrite`, task 0393). Hosts that cannot keep the default refusal.
    async fn replace(&self, _ctx: &ToolContext<'_>, path: &str, _content: &str) -> ToolOutput {
        ToolOutput::error(
            format!("Could not write {path}"),
            "overwriting files is not available here; use edit_file.",
        )
    }
}

/// Adds `edit_file`, `multi_edit`, `apply_patch` and `write_file` to a registry. The model is told about them only when
/// `allowed` (the person allows file changes); otherwise they stay registered but hidden, so a call
/// to one is answered "changing files is turned off" instead of being reported as unknown.
pub fn register_file_changes<I: Send + 'static>(registry: &mut ToolRegistry<I>, allowed: bool) {
    registry
        .register(Typed(WriteFile))
        .register(Typed(EditFile))
        .register(Typed(MultiEdit))
        .register(Typed(crate::patch::ApplyPatch));
    for name in ["write_file", "edit_file", "multi_edit", "apply_patch"] {
        registry.set_hidden(name, !allowed);
    }
}

/// Adds `move_file`, `copy_file` and `delete_file`, for hosts whose [`FileChanges`] can do them.
/// Like [`register_file_changes`], they are hidden unless `allowed`.
pub fn register_file_ops<I: Send + 'static>(registry: &mut ToolRegistry<I>, allowed: bool) {
    registry
        .register(Typed(MoveFile))
        .register(Typed(CopyFile))
        .register(Typed(DeleteFile));
    for name in ["move_file", "copy_file", "delete_file"] {
        registry.set_hidden(name, !allowed);
    }
}

/// The arguments of `move_file` and `copy_file`.
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct TransferArgs {
    /// What to move or copy, relative to the working folder.
    from: String,
    /// Where it goes, including its name; missing folders are created. It must not exist.
    to: String,
}

/// The arguments of `delete_file`.
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct DeleteArgs {
    /// The file or empty folder, relative to the working folder.
    path: String,
}

const TRANSFER_ALIASES: &[(&str, &[&str])] = &[
    ("from", &["source", "src", "path"]),
    ("to", &["destination", "dest", "target"]),
];

/// The two names of a transfer, or what is wrong with them.
fn names_of(args: &TransferArgs) -> Result<(&str, &str), &'static str> {
    let (from, to) = (name_of(&args.from), name_of(&args.to));
    if from.is_empty() || to.is_empty() {
        Err("from and to must not be empty.")
    } else {
        Ok((from, to))
    }
}

/// Which of the two transfers a tool is.
#[derive(Clone, Copy)]
enum Transfer {
    Move,
    Copy,
}

impl Transfer {
    async fn run<I>(self, ctx: &ToolContext<'_>, args: &TransferArgs) -> ToolOutcome<I> {
        let step = match self {
            Self::Move => "Move file",
            Self::Copy => "Copy file",
        };
        let (from, to) = match names_of(args) {
            Ok(names) => names,
            Err(problem) => return ToolOutcome::error(step, problem),
        };
        if let Some(path) = [from, to].into_iter().find(|path| is_git_internal(path)) {
            return ToolOutcome::error(step, git_internal_refusal(path));
        }
        let Some(changes) = ctx.changes else {
            return ToolOutcome::error(step, "changing files is turned off.");
        };
        match self {
            Self::Move => changes.move_path(ctx, from, to).await.into(),
            Self::Copy => changes.copy_file(ctx, from, to).await.into(),
        }
    }
}

/// `move_file`.
pub(crate) struct MoveFile;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for MoveFile {
    type Args = TransferArgs;

    fn argument_aliases(&self) -> &'static [(&'static str, &'static [&'static str])] {
        TRANSFER_ALIASES
    }

    fn name(&self) -> &'static str {
        "move_file"
    }

    fn description(&self) -> &'static str {
        "Moves or renames a file or folder inside the working folder. It never overwrites: the \
         destination must not exist. The host may ask for approval."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::Exclusive
    }

    fn class(&self) -> crate::policy::ToolClass {
        crate::policy::ToolClass::Edit
    }

    fn asks_person(&self) -> bool {
        true
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: TransferArgs) -> ToolOutcome<I> {
        Transfer::Move.run(ctx, &args).await
    }
}

/// `copy_file`.
pub(crate) struct CopyFile;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for CopyFile {
    type Args = TransferArgs;

    fn argument_aliases(&self) -> &'static [(&'static str, &'static [&'static str])] {
        TRANSFER_ALIASES
    }

    fn name(&self) -> &'static str {
        "copy_file"
    }

    fn description(&self) -> &'static str {
        "Copies one file, text or binary, inside the working folder. It never overwrites: the \
         destination must not exist. The host may ask for approval."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::Exclusive
    }

    fn class(&self) -> crate::policy::ToolClass {
        crate::policy::ToolClass::Edit
    }

    fn asks_person(&self) -> bool {
        true
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: TransferArgs) -> ToolOutcome<I> {
        Transfer::Copy.run(ctx, &args).await
    }
}

/// `delete_file`.
pub(crate) struct DeleteFile;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for DeleteFile {
    type Args = DeleteArgs;

    fn argument_aliases(&self) -> &'static [(&'static str, &'static [&'static str])] {
        &[("path", &["file_path", "filename"])]
    }

    fn name(&self) -> &'static str {
        "delete_file"
    }

    fn description(&self) -> &'static str {
        "Deletes one file or one empty folder inside the working folder. Delete only what the \
         person's task asks for. The host may ask for approval."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::Exclusive
    }

    fn class(&self) -> crate::policy::ToolClass {
        crate::policy::ToolClass::Edit
    }

    fn asks_person(&self) -> bool {
        true
    }

    fn footprint(&self, args: &DeleteArgs) -> Footprint {
        Footprint::writing(name_of(&args.path))
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: DeleteArgs) -> ToolOutcome<I> {
        let name = name_of(&args.path);
        match ctx.changes {
            _ if name.is_empty() => ToolOutcome::error("Delete file", "path must not be empty."),
            Some(changes) => changes.delete(ctx, name).await.into(),
            None => ToolOutcome::error(
                format!("Could not delete {name}"),
                "changing files is turned off.",
            ),
        }
    }
}

/// The arguments of `write_file`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct WriteFileArgs {
    /// The file, relative to the working folder; missing folders are created.
    path: String,
    /// The file's text.
    content: String,
    /// Replace the file when it exists. Without it an existing file is never overwritten.
    overwrite: Option<bool>,
}

/// Creates a text file in the working folder, or replaces one with `overwrite`; the host checks
/// the path and the limits and asks the person.
pub struct WriteFile;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for WriteFile {
    type Args = WriteFileArgs;

    fn argument_aliases(&self) -> &'static [(&'static str, &'static [&'static str])] {
        &[("path", &["file_path", "filename"])]
    }

    fn name(&self) -> &'static str {
        "write_file"
    }

    fn description(&self) -> &'static str {
        "Creates a text file in the working folder, such as notes, code or configuration. The \
         path is relative to the working folder and may name subfolders, which are created. Use \
         the exact output filename the person requested. An existing file is replaced only with \
         overwrite: true; to change part of a file, use edit_file or multi_edit. The result gives \
         the path to pass to read_file or edit_file. The host may ask for approval. To summarise \
         documents, use summarize_file for each, then write the summaries. Use this tool only \
         when the task needs files."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::Exclusive
    }

    fn class(&self) -> crate::policy::ToolClass {
        crate::policy::ToolClass::Edit
    }

    fn asks_person(&self) -> bool {
        true
    }

    fn footprint(&self, args: &WriteFileArgs) -> Footprint {
        Footprint::writing(name_of(&args.path))
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: WriteFileArgs) -> ToolOutcome<I> {
        let name = name_of(&args.path);
        if name.is_empty() {
            return ToolOutcome::error("Create file", "path must not be empty.");
        }
        match ctx.changes {
            Some(changes) if args.overwrite.unwrap_or(false) => {
                changes.replace(ctx, name, &args.content).await.into()
            }
            Some(changes) => changes.create(ctx, name, &args.content).await.into(),
            None => ToolOutcome::error(
                format!("Could not create {name}"),
                "changing files is turned off.",
            ),
        }
    }
}

fn name_of(path: &str) -> &str {
    let path = path.trim();
    path.strip_prefix("./").unwrap_or(path)
}

#[cfg(test)]
mod tests;
