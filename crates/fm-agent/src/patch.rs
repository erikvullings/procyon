//! `apply_patch` (task 0472): changes several files from one patch in the `*** Begin Patch` format
//! or as a unified diff, the forms models trained on coding harnesses write. The patch is only
//! parsed here. Each file goes to the host's [`FileChanges`](crate::FileChanges) like a
//! `multi_edit` (an update, its hunks applied together or not at all), a `write_file` (a new
//! file) or a removal (`delete`), so the person approves, and the checkpoint and footprint paths
//! see it, exactly as for those tools. Line numbers in hunk headers are ignored: models get them wrong, and a hunk is
//! found by its text.

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Deserialize;
use thiserror::Error;

use crate::CallOutcome;
use crate::edit::{EditRequest, MAX_EDIT_TEXT_BYTES, MAX_EDITS_PER_CALL};
use crate::footprint::{Footprint, Scope, normalize_footprint_path};
use crate::tool::{ToolContext, ToolEffect, ToolOutcome, ToolOutput, TypedTool};

/// Longest patch, in bytes.
pub const MAX_PATCH_BYTES: usize = 256 * 1024;
/// Most files one patch changes.
pub const MAX_PATCH_FILES: usize = 20;

const NO_MOVES: &str = "moving a file is not supported; use the file operations";

/// Why a patch could not be read. Shown to the model, which may send a corrected patch.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum PatchError {
    /// The patch holds no file.
    #[error(
        "the patch changes no file. Use '*** Begin Patch' with '*** Update File: path', or a unified diff with '--- a/path' and '+++ b/path'."
    )]
    Empty,
    /// A line the format does not allow.
    #[error("line {line}: {reason}")]
    Syntax {
        /// 1-based line of the patch.
        line: usize,
        /// What is wrong.
        reason: String,
    },
    /// A hunk that cannot be located in the file, as it carries nothing to look for.
    #[error(
        "{path}: hunk {hunk} has no context and no removed line, so it cannot be placed. Include the unchanged lines around the added ones."
    )]
    NoAnchor {
        /// The file.
        path: String,
        /// 1-based hunk.
        hunk: usize,
    },
    /// One path is deleted and also changed or created by the same patch.
    #[error(
        "{path} is deleted and also changed by this patch; send one section per file, or two separate patches."
    )]
    Conflict {
        /// The path, as normalised.
        path: String,
    },
    /// The patch is larger than allowed.
    #[error("the patch is larger than {} KiB or changes more than {MAX_PATCH_FILES} files; split it.", MAX_PATCH_BYTES / 1024)]
    TooLarge,
}

/// One hunk: the lines to find and what replaces them, each line ending in a newline.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Hunk {
    /// Context and removed lines.
    pub old: String,
    /// Context and added lines.
    pub new: String,
}

/// What a patch does to one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilePatch {
    /// Changes an existing file.
    Update {
        /// Path relative to the working folder.
        path: String,
        /// The hunks, in file order.
        hunks: Vec<Hunk>,
    },
    /// Creates a file.
    Add {
        /// Path relative to the working folder.
        path: String,
        /// Its text.
        content: String,
    },
    /// Removes a file.
    Delete {
        /// Path relative to the working folder.
        path: String,
    },
}

impl FilePatch {
    /// The file this part changes.
    pub fn path(&self) -> &str {
        match self {
            Self::Update { path, .. } | Self::Add { path, .. } | Self::Delete { path } => path,
        }
    }
}

/// Reads a patch in either format.
pub fn parse_patch(text: &str) -> Result<Vec<FilePatch>, PatchError> {
    if text.len() > MAX_PATCH_BYTES {
        return Err(PatchError::TooLarge);
    }
    let lines: Vec<&str> = text.lines().collect();
    let first = lines.iter().position(|line| !line.trim().is_empty());
    let patches = match first {
        None => return Err(PatchError::Empty),
        Some(first) if lines[first].trim().starts_with("*** Begin Patch") => {
            parse_envelope(&lines, first + 1)?
        }
        Some(first) => parse_unified(&lines, first)?,
    };
    if patches.is_empty() {
        return Err(PatchError::Empty);
    }
    if patches.len() > MAX_PATCH_FILES {
        return Err(PatchError::TooLarge);
    }
    refuse_deleted_and_changed(&patches)?;
    Ok(patches)
}

/// A path that one section deletes and another changes has no order the person could review.
fn refuse_deleted_and_changed(patches: &[FilePatch]) -> Result<(), PatchError> {
    let key = |path: &str| normalize_footprint_path(path).unwrap_or_else(|_| path.to_owned());
    for (index, patch) in patches.iter().enumerate() {
        let path = key(patch.path());
        let clash = patches.iter().enumerate().any(|(other, patch2)| {
            other != index
                && key(patch2.path()) == path
                && (matches!(patch, FilePatch::Delete { .. })
                    || matches!(patch2, FilePatch::Delete { .. }))
        });
        if clash {
            return Err(PatchError::Conflict { path });
        }
    }
    Ok(())
}

fn syntax(index: usize, reason: impl Into<String>) -> PatchError {
    PatchError::Syntax {
        line: index + 1,
        reason: reason.into(),
    }
}

/// Builds hunks from lines marked ` `, `-` and `+`.
#[derive(Default)]
struct Hunks {
    done: Vec<Hunk>,
    open: Option<Hunk>,
    /// The mark of the last line taken.
    mark: char,
}

impl Hunks {
    fn start(&mut self) {
        self.finish();
        self.open = Some(Hunk::default());
    }

    fn finish(&mut self) {
        if let Some(hunk) = self.open.take()
            && (!hunk.old.is_empty() || !hunk.new.is_empty())
        {
            self.done.push(hunk);
        }
    }

    /// Takes one body line; `false` when it is no hunk line.
    fn line(&mut self, line: &str) -> bool {
        let hunk = self.open.get_or_insert_with(Hunk::default);
        let (mark, rest) = match line.chars().next() {
            None => (' ', ""),
            Some(mark @ (' ' | '-' | '+')) => (mark, &line[1..]),
            Some(_) => return false,
        };
        self.mark = mark;
        if mark != '+' {
            hunk.old.push_str(rest);
            hunk.old.push('\n');
        }
        if mark != '-' {
            hunk.new.push_str(rest);
            hunk.new.push('\n');
        }
        true
    }

    /// The line taken last ends the file without a line break.
    fn ends_bare(&mut self) {
        let Some(hunk) = &mut self.open else {
            return;
        };
        if self.mark != '+' && hunk.old.ends_with('\n') {
            hunk.old.pop();
        }
        if self.mark != '-' && hunk.new.ends_with('\n') {
            hunk.new.pop();
        }
    }

    fn into_hunks(mut self) -> Vec<Hunk> {
        self.finish();
        self.done
    }
}

fn parse_envelope(lines: &[&str], start: usize) -> Result<Vec<FilePatch>, PatchError> {
    let mut patches = Vec::new();
    let mut index = start;
    while index < lines.len() {
        let line = lines[index].trim_end();
        if line.starts_with("*** End Patch") {
            break;
        }
        if line.trim().is_empty() {
            index += 1;
            continue;
        }
        if let Some(path) = line.strip_prefix("*** Add File:") {
            let path = path.trim().to_owned();
            let mut content = String::new();
            index += 1;
            while index < lines.len() && !lines[index].starts_with("*** ") {
                let Some(rest) = lines[index].strip_prefix('+') else {
                    return Err(syntax(index, "a line of a new file must start with '+'"));
                };
                content.push_str(rest);
                content.push('\n');
                index += 1;
            }
            patches.push(FilePatch::Add { path, content });
        } else if let Some(path) = line.strip_prefix("*** Delete File:") {
            patches.push(FilePatch::Delete {
                path: path.trim().to_owned(),
            });
            index += 1;
        } else if let Some(path) = line.strip_prefix("*** Update File:") {
            let path = path.trim().to_owned();
            let mut hunks = Hunks::default();
            index += 1;
            while index < lines.len() {
                let body = lines[index];
                if body.starts_with("*** Move to:") {
                    return Err(syntax(index, NO_MOVES));
                }
                if body.starts_with("*** End of File") {
                    index += 1;
                } else if body.starts_with("*** ") {
                    break;
                } else if body.starts_with("@@") {
                    hunks.start();
                    index += 1;
                } else if hunks.line(body) {
                    index += 1;
                } else {
                    return Err(syntax(index, "a hunk line must start with ' ', '-' or '+'"));
                }
            }
            patches.push(FilePatch::Update {
                path,
                hunks: hunks.into_hunks(),
            });
        } else {
            return Err(syntax(
                index,
                "expected '*** Update File:', '*** Add File:', '*** Delete File:' or '*** End Patch'",
            ));
        }
    }
    Ok(patches)
}

/// The path of a `---`/`+++` header: without a timestamp after a tab and without the `a/` or `b/`
/// prefix of git. `None` for `/dev/null`.
fn header_path(header: &str) -> Option<String> {
    let path = header.split('\t').next().unwrap_or(header).trim();
    if path == "/dev/null" {
        return None;
    }
    let path = path
        .strip_prefix("a/")
        .or_else(|| path.strip_prefix("b/"))
        .unwrap_or(path);
    Some(path.to_owned())
}

fn parse_unified(lines: &[&str], start: usize) -> Result<Vec<FilePatch>, PatchError> {
    let mut patches = Vec::new();
    let mut index = start;
    while index < lines.len() {
        let is_header = lines[index].starts_with("--- ")
            && lines
                .get(index + 1)
                .is_some_and(|next| next.starts_with("+++ "));
        if lines[index].starts_with("rename from ") || lines[index].starts_with("copy from ") {
            return Err(syntax(index, NO_MOVES));
        }
        if !is_header {
            // `diff --git`, `index`, mode lines, blanks between files.
            index += 1;
            continue;
        }
        let old_path = header_path(&lines[index][4..]);
        let new_path = header_path(&lines[index + 1][4..]);
        let header = index;
        index += 2;
        let mut hunks = Hunks::default();
        while index < lines.len() {
            let body = lines[index];
            let next_file = body.starts_with("--- ")
                && lines
                    .get(index + 1)
                    .is_some_and(|next| next.starts_with("+++ "));
            if next_file || body.starts_with("diff --git ") {
                break;
            }
            if body.starts_with("@@") {
                hunks.start();
            } else if body.starts_with('\\') {
                // "\ No newline at end of file"
                hunks.ends_bare();
            } else if !hunks.line(body) {
                return Err(syntax(index, "a hunk line must start with ' ', '-' or '+'"));
            }
            index += 1;
        }
        let hunks = hunks.into_hunks();
        patches.push(match (old_path, new_path) {
            (None, Some(path)) => FilePatch::Add {
                content: hunks.iter().map(|hunk| hunk.new.as_str()).collect(),
                path,
            },
            (Some(path), None) => FilePatch::Delete { path },
            (Some(path), Some(new)) if path != new => {
                return Err(syntax(header, format!("{path} becomes {new}: {NO_MOVES}")));
            }
            (Some(path), Some(_)) => FilePatch::Update { path, hunks },
            (None, None) => return Err(syntax(index, "both sides of the diff are /dev/null")),
        });
    }
    Ok(patches)
}

/// The edits of an update, in order. A hunk that only adds lines has nothing to look for.
fn edits_of(path: &str, hunks: &[Hunk]) -> Result<Vec<EditRequest>, PatchError> {
    hunks
        .iter()
        .enumerate()
        .map(|(index, hunk)| {
            if hunk.old.is_empty() {
                return Err(PatchError::NoAnchor {
                    path: path.to_owned(),
                    hunk: index + 1,
                });
            }
            Ok(EditRequest {
                path: path.to_owned(),
                old_text: hunk.old.clone(),
                new_text: hunk.new.clone(),
                replace_all: false,
            })
        })
        .collect()
}

/// The arguments of `apply_patch`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ApplyPatchArgs {
    /// The patch: `*** Begin Patch` … `*** End Patch` with `*** Update File: path`,
    /// `*** Add File: path` and `*** Delete File: path` sections, or a unified diff
    /// (`--- a/path`, `+++ b/path`, `@@`; `+++ /dev/null` deletes).
    patch: String,
}

/// Changes several files from one patch; the host shows each file's diff and asks the person.
pub struct ApplyPatch;

#[async_trait]
impl<I: Send + 'static> TypedTool<I> for ApplyPatch {
    type Args = ApplyPatchArgs;

    fn argument_aliases(&self) -> &'static [(&'static str, &'static [&'static str])] {
        &[("patch", &["diff", "input"])]
    }

    fn name(&self) -> &'static str {
        "apply_patch"
    }

    fn description(&self) -> &'static str {
        "Changes several files from one patch. Send patch in the '*** Begin Patch' format \
         ('*** Update File: path' with @@ hunks of ' ' context, '-' removed and '+' added lines; \
         '*** Add File: path' with '+' lines; '*** Delete File: path' removes a text file; \
         '*** End Patch') or as a unified diff. A hunk is found by its text, not its line \
         numbers, so keep 2-3 unchanged lines around each change and make them unique in the \
         file. The hunks of one file apply together or not at all; the result tells per file what \
         happened ('edit N of M' names the Nth hunk). A path is either deleted or changed in one \
         patch, never both. Moving files is not supported (use the file operations). The host \
         asks the person to approve each change, deletions included, and a deleted file can be \
         brought back with a rewind."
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

    fn footprint(&self, args: &ApplyPatchArgs) -> Footprint {
        let Ok(patches) = parse_patch(&args.patch) else {
            return Footprint::anything();
        };
        let mut paths = Vec::new();
        for patch in &patches {
            match normalize_footprint_path(patch.path()) {
                Ok(path) => paths.push(path),
                Err(_) => return Footprint::anything(),
            }
        }
        Footprint {
            reads: Scope::Paths(paths.clone()),
            writes: Scope::Paths(paths),
        }
    }

    async fn run_typed(&self, ctx: &ToolContext<'_>, args: ApplyPatchArgs) -> ToolOutcome<I> {
        let step = "Could not apply the patch";
        let patches = match parse_patch(&args.patch) {
            Ok(patches) => patches,
            Err(error) => return ToolOutcome::error(step, error),
        };
        let Some(changes) = ctx.changes else {
            return ToolOutcome::error(step, "changing files is turned off.");
        };
        let mut report = Vec::new();
        let mut merged = ToolOutput::new("", "");
        let mut applied = 0;
        for patch in &patches {
            let path = patch.path();
            let refused = crate::edit::check_edited_path(path).err();
            let output = match patch {
                _ if refused.is_some() => ToolOutput::error(
                    format!("Could not change {path}"),
                    refused.unwrap_or_default(),
                ),
                FilePatch::Delete { .. } => changes.delete(ctx, path).await,
                FilePatch::Add { content, .. } => {
                    if content.len() > MAX_PATCH_BYTES {
                        ToolOutput::error(
                            format!("Could not create {path}"),
                            "the new file is too large.",
                        )
                    } else {
                        changes.create(ctx, path, content).await
                    }
                }
                FilePatch::Update { hunks, .. } => match edits_of(path, hunks) {
                    Err(error) => ToolOutput::error(format!("Could not edit {path}"), error),
                    Ok(edits) if edits.is_empty() => ToolOutput::error(
                        format!("Could not edit {path}"),
                        "the patch has no hunk for it.",
                    ),
                    Ok(edits) if edits.len() > MAX_EDITS_PER_CALL => ToolOutput::error(
                        format!("Could not edit {path}"),
                        format!("more than {MAX_EDITS_PER_CALL} hunks; split the patch."),
                    ),
                    Ok(edits)
                        if edits.iter().any(|edit| {
                            edit.old_text.len() > MAX_EDIT_TEXT_BYTES
                                || edit.new_text.len() > MAX_EDIT_TEXT_BYTES
                        }) =>
                    {
                        ToolOutput::error(
                            format!("Could not edit {path}"),
                            "a hunk is too large; split it.",
                        )
                    }
                    Ok(edits) => changes.edit_many(ctx, path, edits).await,
                },
            };
            let failed = output.kind != CallOutcome::Ok || output.text.starts_with("Error:");
            if !failed {
                applied += 1;
            }
            let text = output.text.trim_start_matches("Error: ");
            report.push(format!(
                "{path}: {}{text}",
                if failed { "NOT applied. " } else { "" }
            ));
            merged.changes.extend(output.changes);
            merged.edit_tier = merged.edit_tier.max(output.edit_tier);
        }
        let total = patches.len();
        merged.step = format!("Applied the patch to {applied} of {total} file(s)");
        merged.text = format!("{}\n{}", merged.step, report.join("\n"));
        if applied == 0 {
            merged.kind = CallOutcome::Failed;
            merged.text = format!("Error: {}", merged.text);
        }
        ToolOutcome::Output(merged)
    }
}

#[cfg(test)]
mod tests;
