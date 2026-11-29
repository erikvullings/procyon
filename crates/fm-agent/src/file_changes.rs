//! Changing files from a turn (task 0371): `edit_file` and `write_file` run in the loop and ask the
//! host's [`FileChanges`] to do the work. The host decides whether the person must approve and
//! waits for the answer, so several changes of one reply cost one model round trip, and what it
//! wrote comes back as a [`FileChange`](crate::FileChange) beside the short text for the model.

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::edit::{EditFile, EditRequest};
use crate::footprint::Footprint;
use crate::registry::ToolRegistry;
use crate::tool::{ToolContext, ToolEffect, ToolOutcome, ToolOutput, Typed, TypedTool};

/// What a change asks the person to approve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalKind {
    /// A change to an existing file.
    Edit,
    /// A new file.
    Create,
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
}

/// What the host does when the model changes a file. Every answer is a step line and a text for the
/// model, with the written change attached when something was written; a refusal, a declined
/// approval and a failure are texts for the model like any other result.
#[async_trait]
pub trait FileChanges: Send + Sync {
    /// Works the edit out against the file, asks the person when needed, and writes it.
    async fn edit(&self, ctx: &ToolContext<'_>, request: EditRequest) -> ToolOutput;
    /// Creates a new text file named `name` with `content`, asking the person when needed.
    async fn create(&self, ctx: &ToolContext<'_>, name: &str, content: &str) -> ToolOutput;
}

/// Adds `edit_file` and `write_file` to a registry. The model is told about them only when
/// `allowed` (the person allows file changes); otherwise they stay registered but hidden, so a call
/// to one is answered "changing files is turned off" instead of being reported as unknown.
pub fn register_file_changes<I: Send + 'static>(registry: &mut ToolRegistry<I>, allowed: bool) {
    registry
        .register(Typed(WriteFile))
        .register(Typed(EditFile));
    for name in ["write_file", "edit_file"] {
        registry.set_hidden(name, !allowed);
    }
}

/// The arguments of `write_file`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct WriteFileArgs {
    /// A short plain file name ending in .md or .txt, without folders.
    path: String,
    /// The file's text.
    content: String,
}

/// Creates a new `.md` or `.txt` file in the working folder; the host checks the name and the
/// limits and asks the person.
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
        "Creates a Markdown or text file in the working folder. Pass just the filename ending in \
         .md or .txt. Use the exact output filename the person requested. The result gives the \
         path to pass to read_file or edit_file. The host may ask for approval and never \
         overwrites existing files with this tool. To summarise documents, use summarize_file for \
         each, then write the summaries. Use this tool only when the person asks for files."
    }

    fn effect(&self) -> ToolEffect {
        ToolEffect::Exclusive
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
