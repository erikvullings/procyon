//! Changing files: `edit_file`, `multi_edit`, `write_file` and `apply_patch` land here. A change is
//! worked out in memory against the file as it is, shown as a unified diff, and written only after
//! the policy or the person allowed it and only when the file is still what the diff was made from.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use sendril_agent::edit::{EditMatch, EditRequest, MAX_EDITED_FILE_BYTES, try_edits};
use sendril_agent::{
    ApprovalKind, CallOutcome, FileApproval, FileChange, FileChanges, ToolContext, ToolOutput,
    fingerprint,
};

use crate::approval::{Approver, Question, QuestionKind};
use crate::workspace::{Workspace, WorkspacePath};

/// The file changes of one run over one [`Workspace`].
pub struct LocalChanges {
    workspace: Workspace,
    approver: Arc<dyn Approver>,
    approvals: AtomicUsize,
}

/// What a change does to the file.
enum Change {
    /// New text for a file that exists or is created.
    Write {
        before: Option<String>,
        after: String,
    },
    /// The file goes away.
    Delete { before: String },
}

impl LocalChanges {
    /// Changes over `workspace`, asking `approver` when the policy has not allowed them.
    pub fn new(workspace: Workspace, approver: Arc<dyn Approver>) -> Self {
        Self {
            workspace,
            approver,
            approvals: AtomicUsize::new(0),
        }
    }

    /// The text of the file at `target`, when it is a text file small enough to change.
    async fn text_of(target: &WorkspacePath) -> Result<String, String> {
        let name = target.display();
        let metadata = tokio::fs::metadata(target.absolute())
            .await
            .map_err(|error| format!("{name} cannot be read: {error}"))?;
        if !metadata.is_file() {
            return Err(format!("{name} is not a file."));
        }
        if metadata.len() > MAX_EDITED_FILE_BYTES as u64 {
            return Err(format!(
                "{name} is larger than {} KiB and is not changed this way.",
                MAX_EDITED_FILE_BYTES / 1024
            ));
        }
        let bytes = tokio::fs::read(target.absolute())
            .await
            .map_err(|error| format!("{name} cannot be read: {error}"))?;
        String::from_utf8(bytes).map_err(|_| format!("{name} is not a UTF-8 text file."))
    }

    /// Shows, asks, checks that the file is unchanged, and writes. `tier` is how an edit matched.
    async fn commit(
        &self,
        ctx: &ToolContext<'_>,
        target: &WorkspacePath,
        change: Change,
        tier: Option<EditMatch>,
    ) -> ToolOutput {
        let name = target.display().to_owned();
        let (file_change, kind, question_kind) = match &change {
            Change::Write {
                before: Some(before),
                after,
            } => (
                FileChange::between(&name, Some(before), after),
                ApprovalKind::Edit,
                QuestionKind::Edit,
            ),
            Change::Write {
                before: None,
                after,
            } => (
                FileChange::between(&name, None, after),
                ApprovalKind::Create,
                QuestionKind::Create,
            ),
            Change::Delete { before } => (
                FileChange::deletion(&name, before),
                ApprovalKind::Delete,
                QuestionKind::Delete,
            ),
        };
        let verb = match question_kind {
            QuestionKind::Create => "Create",
            QuestionKind::Delete => "Delete",
            _ => "Edit",
        };
        let counts = format!("+{} -{}", file_change.added, file_change.removed);
        if !ctx.approved {
            let id = format!(
                "change-{}",
                self.approvals.fetch_add(1, Ordering::SeqCst) + 1
            );
            ctx.announce(FileApproval {
                id,
                kind,
                path: name.clone(),
                diff: file_change.diff.clone(),
                added: file_change.added,
                removed: file_change.removed,
                bytes: file_change.after_len,
                proposal: None,
                assessment: None,
                sandboxed: None,
            });
            let question = Question {
                kind: question_kind,
                title: format!("{verb} {name} ({counts})"),
                body: file_change.diff.clone(),
                danger: None,
            };
            if !self.approver.ask(&question).await {
                return ToolOutput::error_of(
                    CallOutcome::Declined,
                    format!("Declined: {verb} {name}"),
                    format!(
                        "the person declined the change to {name}. Do not try again. Stop and \
                         say that the change was declined."
                    ),
                );
            }
        }
        // The file may have changed while the person decided.
        let now = match &change {
            Change::Write { before: None, .. } => None,
            _ => Self::text_of(target).await.ok(),
        };
        let expected = match &change {
            Change::Write { before, .. } => before.as_deref(),
            Change::Delete { before } => Some(before.as_str()),
        };
        if now.as_deref().map(fingerprint) != expected.map(fingerprint) {
            return ToolOutput::error(
                format!("Could not change {name}"),
                format!("{name} changed since it was read. Read it again and redo the change."),
            );
        }
        if let Err(error) = self.workspace.unmoved(target) {
            return ToolOutput::error(format!("Could not change {name}"), error.to_string());
        }
        let written = match &change {
            Change::Write { before, after } => {
                if before.is_none()
                    && let Err(error) = self.workspace.create_parents(target)
                {
                    return ToolOutput::error(
                        format!("Could not create {name}"),
                        format!("the folders for {name} cannot be created: {error}"),
                    );
                }
                write_text(target, after, before.is_none()).await
            }
            Change::Delete { .. } => tokio::fs::remove_file(target.absolute()).await,
        };
        if let Err(error) = written {
            return ToolOutput::error(
                format!("Could not change {name}"),
                format!("{name} could not be written: {error}"),
            );
        }
        let (step, text) = match &change {
            Change::Write {
                before: None,
                after,
            } => (
                format!("Created {name} ({} lines)", after.lines().count()),
                format!("Created {name}: {} line(s).", after.lines().count()),
            ),
            Change::Write { .. } => (
                format!("Edited {name} ({counts})"),
                match tier {
                    Some(tier) => format!(
                        "Edited {name}: {} line(s) added, {} removed (matched {tier}).",
                        file_change.added, file_change.removed
                    ),
                    None => format!(
                        "Replaced the text of {name}: {} line(s) added, {} removed.",
                        file_change.added, file_change.removed
                    ),
                },
            ),
            Change::Delete { .. } => (format!("Deleted {name}"), format!("Deleted {name}.")),
        };
        let mut output = ToolOutput::new(step, text).with_change(file_change);
        if let Some(tier) = tier {
            output = output.with_edit_tier(tier);
        }
        output
    }

    /// Applies `edits` to the existing file `path`, together or not at all.
    async fn edit_file(
        &self,
        ctx: &ToolContext<'_>,
        path: &str,
        edits: &[EditRequest],
    ) -> ToolOutput {
        let step = format!("Could not edit {path}");
        let target = match self.workspace.existing(path) {
            Ok(target) => target,
            Err(error) => return ToolOutput::error(step, error),
        };
        let before = match Self::text_of(&target).await {
            Ok(text) => text,
            Err(error) => return ToolOutput::error(step, error),
        };
        match try_edits(&before, edits) {
            Ok((after, tier)) => {
                let change = Change::Write {
                    before: Some(before),
                    after,
                };
                self.commit(ctx, &target, change, Some(tier)).await
            }
            Err(error) => ToolOutput::error_of(error.outcome(), step, error),
        }
    }
}

impl LocalChanges {
    /// Asks, unless the policy already allowed it; `None` means go on.
    async fn declined(
        &self,
        ctx: &ToolContext<'_>,
        kind: QuestionKind,
        title: String,
        body: String,
    ) -> Option<ToolOutput> {
        let question = Question {
            kind,
            title: title.clone(),
            body,
            danger: None,
        };
        (!ctx.approved && !self.approver.ask(&question).await).then(|| {
            ToolOutput::error_of(
                CallOutcome::Declined,
                format!("Declined: {title}"),
                "the person declined this. Do not try again. Stop and say that it was declined.",
            )
        })
    }

    /// The source and the free destination of a move or a copy.
    async fn transfer(
        &self,
        from: &str,
        to: &str,
    ) -> Result<(WorkspacePath, WorkspacePath), String> {
        let source = self
            .workspace
            .entry(from)
            .map_err(|error| error.to_string())?;
        let target = self
            .workspace
            .for_writing(to)
            .map_err(|error| error.to_string())?;
        if tokio::fs::symlink_metadata(target.absolute()).await.is_ok() {
            return Err(format!(
                "{} already exists and nothing is overwritten. Give a name that is free, \
                 including the file name.",
                target.display()
            ));
        }
        if target.absolute().starts_with(source.absolute()) {
            return Err("a folder cannot go into itself.".to_owned());
        }
        Ok((source, target))
    }

    /// Checks that both ends of a move or copy are where they were, and makes the folders above
    /// the destination.
    fn ready(&self, source: &WorkspacePath, target: &WorkspacePath) -> std::io::Result<()> {
        self.workspace.unmoved(source)?;
        self.workspace.create_parents(target)
    }

    /// Removes a binary file or an empty folder, which have no text to show.
    async fn remove_without_text(
        &self,
        ctx: &ToolContext<'_>,
        target: &WorkspacePath,
    ) -> ToolOutput {
        let name = target.display().to_owned();
        let step = format!("Could not delete {name}");
        let metadata = match tokio::fs::metadata(target.absolute()).await {
            Ok(metadata) => metadata,
            Err(error) => return ToolOutput::error(step, error.to_string()),
        };
        let folder = metadata.is_dir();
        if folder
            && std::fs::read_dir(target.absolute())
                .map_or(true, |mut entries| entries.next().is_some())
        {
            return ToolOutput::error(
                step,
                format!("{name} is not an empty folder; delete what is in it first."),
            );
        }
        let body = if folder {
            "An empty folder.".to_owned()
        } else {
            format!(
                "Not shown: {} bytes that are not a small text file.",
                metadata.len()
            )
        };
        if let Some(declined) = self
            .declined(ctx, QuestionKind::Delete, format!("Delete {name}"), body)
            .await
        {
            return declined;
        }
        if let Err(error) = self.workspace.unmoved(target) {
            return ToolOutput::error(step, error.to_string());
        }
        let removed = if folder {
            tokio::fs::remove_dir(target.absolute()).await
        } else {
            tokio::fs::remove_file(target.absolute()).await
        };
        match removed {
            Ok(()) => ToolOutput::new(format!("Deleted {name}"), format!("Deleted {name}."))
                .with_change(FileChange::deletion(&name, "")),
            Err(error) => ToolOutput::error(step, error.to_string()),
        }
    }
}

/// Copies `from` to `to`, which must not exist.
async fn copy_new(from: &WorkspacePath, to: &WorkspacePath) -> std::io::Result<u64> {
    let mut source = tokio::fs::File::open(from.absolute()).await?;
    let permissions = source.metadata().await?.permissions();
    let mut target = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to.absolute())
        .await?;
    let bytes = tokio::io::copy(&mut source, &mut target).await?;
    target.set_permissions(permissions).await?;
    Ok(bytes)
}

/// Writes `text` to the file; a new file never replaces one that appeared meanwhile.
async fn write_text(target: &WorkspacePath, text: &str, create_new: bool) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt as _;
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true);
    if create_new {
        options.create_new(true);
    } else {
        options.truncate(true).create(true);
        // Not through a link put there since the check.
        #[cfg(unix)]
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits().cast_signed());
    }
    let mut file = options.open(target.absolute()).await?;
    file.write_all(text.as_bytes()).await?;
    file.flush().await
}

/// Whether a text the model wants written exceeds the size limit.
fn too_large(text: &str) -> bool {
    text.len() > MAX_EDITED_FILE_BYTES
}

#[async_trait]
impl FileChanges for LocalChanges {
    async fn edit(&self, ctx: &ToolContext<'_>, request: EditRequest) -> ToolOutput {
        let path = request.path.clone();
        self.edit_file(ctx, &path, &[request]).await
    }

    async fn create(&self, ctx: &ToolContext<'_>, path: &str, content: &str) -> ToolOutput {
        let step = format!("Could not create {path}");
        if too_large(content) {
            return ToolOutput::error(step, "the text is too large.");
        }
        let target = match self.workspace.for_writing(path) {
            Ok(target) => target,
            Err(error) => return ToolOutput::error(step, error),
        };
        if tokio::fs::symlink_metadata(target.absolute()).await.is_ok() {
            return ToolOutput::error(
                step,
                format!(
                    "{} already exists. Use edit_file to change it, or write_file with \
                     overwrite: true to replace it.",
                    target.display()
                ),
            );
        }
        let change = Change::Write {
            before: None,
            after: content.to_owned(),
        };
        self.commit(ctx, &target, change, None).await
    }

    async fn edit_many(
        &self,
        ctx: &ToolContext<'_>,
        path: &str,
        edits: Vec<EditRequest>,
    ) -> ToolOutput {
        self.edit_file(ctx, path, &edits).await
    }

    async fn move_path(&self, ctx: &ToolContext<'_>, from: &str, to: &str) -> ToolOutput {
        let step = format!("Could not move {from}");
        let (source, target) = match self.transfer(from, to).await {
            Ok(paths) => paths,
            Err(error) => return ToolOutput::error(step, error),
        };
        let (from, to) = (source.display().to_owned(), target.display().to_owned());
        let title = format!("Move {from} to {to}");
        if let Some(declined) = self
            .declined(ctx, QuestionKind::Edit, title, String::new())
            .await
        {
            return declined;
        }
        // Checked again: the person may have taken a while.
        if tokio::fs::symlink_metadata(target.absolute()).await.is_ok() {
            return ToolOutput::error(step, format!("{to} appeared meanwhile."));
        }
        let moved = match self.ready(&source, &target) {
            Ok(()) => tokio::fs::rename(source.absolute(), target.absolute()).await,
            Err(error) => Err(error),
        };
        match moved {
            Ok(()) => ToolOutput::new(
                format!("Moved {from} to {to}"),
                format!("Moved {from} to {to}."),
            )
            .with_change(FileChange::deletion(&from, ""))
            .with_change(FileChange::between(&to, None, "")),
            Err(error) => ToolOutput::error(step, error.to_string()),
        }
    }

    async fn copy_file(&self, ctx: &ToolContext<'_>, from: &str, to: &str) -> ToolOutput {
        let step = format!("Could not copy {from}");
        let (source, target) = match self.transfer(from, to).await {
            Ok(paths) => paths,
            Err(error) => return ToolOutput::error(step, error),
        };
        if !source.absolute().is_file() {
            return ToolOutput::error(step, "only single files are copied.");
        }
        let (from, to) = (source.display().to_owned(), target.display().to_owned());
        let title = format!("Copy {from} to {to}");
        if let Some(declined) = self
            .declined(ctx, QuestionKind::Create, title, String::new())
            .await
        {
            return declined;
        }
        let copied = match self.ready(&source, &target) {
            Ok(()) => copy_new(&source, &target).await,
            Err(error) => Err(error),
        };
        match copied {
            Ok(bytes) => ToolOutput::new(
                format!("Copied {from} to {to}"),
                format!("Copied {from} to {to}: {bytes} bytes."),
            )
            .with_change(FileChange::between(&to, None, "")),
            Err(error) => ToolOutput::error(step, error.to_string()),
        }
    }

    async fn delete(&self, ctx: &ToolContext<'_>, path: &str) -> ToolOutput {
        let step = format!("Could not delete {path}");
        let target = match self.workspace.entry(path) {
            Ok(target) => target,
            Err(error) => return ToolOutput::error(step, error),
        };
        match Self::text_of(&target).await {
            Ok(before) => {
                self.commit(ctx, &target, Change::Delete { before }, None)
                    .await
            }
            Err(_) => self.remove_without_text(ctx, &target).await,
        }
    }

    async fn replace(&self, ctx: &ToolContext<'_>, path: &str, content: &str) -> ToolOutput {
        let step = format!("Could not write {path}");
        if too_large(content) {
            return ToolOutput::error(step, "the text is too large.");
        }
        let target = match self.workspace.for_writing(path) {
            Ok(target) => target,
            Err(error) => return ToolOutput::error(step, error),
        };
        let before = if target.absolute().exists() {
            match Self::text_of(&target).await {
                Ok(text) => Some(text),
                Err(error) => return ToolOutput::error(step, error),
            }
        } else {
            None
        };
        if before.as_deref() == Some(content) {
            return ToolOutput::error(step, "the file already holds exactly this text.");
        }
        let change = Change::Write {
            before,
            after: content.to_owned(),
        };
        self.commit(ctx, &target, change, None).await
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Mutex;

    use sendril_agent::SkillCatalogue;

    use super::*;
    use crate::approval::{AutoApprove, Decline};

    /// Answers every question yes or no, and keeps what it was asked.
    struct Scripted {
        yes: bool,
        asked: Mutex<Vec<Question>>,
    }

    impl Scripted {
        fn new(yes: bool) -> Arc<Self> {
            Arc::new(Self {
                yes,
                asked: Mutex::new(Vec::new()),
            })
        }

        fn asked(&self) -> Vec<Question> {
            self.asked.lock().expect("asked").clone()
        }
    }

    #[async_trait]
    impl Approver for Scripted {
        async fn ask(&self, question: &Question) -> bool {
            self.asked.lock().expect("asked").push(question.clone());
            self.yes
        }
    }

    fn setup(approver: Arc<dyn Approver>) -> (tempfile::TempDir, LocalChanges) {
        let folder = tempfile::tempdir().expect("tempdir");
        fs::write(folder.path().join("a.txt"), "one\ntwo\nthree\n").expect("file");
        let workspace = Workspace::open(folder.path()).expect("workspace");
        (folder, LocalChanges::new(workspace, approver))
    }

    fn edit_of(old: &str, new: &str) -> EditRequest {
        EditRequest {
            path: "a.txt".into(),
            old_text: old.into(),
            new_text: new.into(),
            replace_all: false,
        }
    }

    fn read(folder: &tempfile::TempDir, name: &str) -> String {
        fs::read_to_string(folder.path().join(name)).expect("file")
    }

    #[tokio::test]
    async fn an_approved_edit_is_asked_with_its_diff_and_written() {
        let approver = Scripted::new(true);
        let (folder, changes) = setup(approver.clone());
        let skills = SkillCatalogue::default();
        let output = changes
            .edit(&ToolContext::new(&skills), edit_of("two", "TWO"))
            .await;
        assert_eq!(read(&folder, "a.txt"), "one\nTWO\nthree\n");
        assert!(output.text.starts_with("Edited a.txt"), "{}", output.text);
        assert_eq!(output.changes.len(), 1);
        let asked = approver.asked();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].body.contains("-two\n+TWO"), "{}", asked[0].body);
        assert_eq!(asked[0].title, "Edit a.txt (+1 -1)");
    }

    #[tokio::test]
    async fn a_declined_edit_leaves_the_file_and_tells_the_model_to_stop() {
        let (folder, changes) = setup(Scripted::new(false));
        let skills = SkillCatalogue::default();
        let output = changes
            .edit(&ToolContext::new(&skills), edit_of("two", "TWO"))
            .await;
        assert_eq!(read(&folder, "a.txt"), "one\ntwo\nthree\n");
        assert_eq!(output.kind, CallOutcome::Declined);
        assert!(output.text.contains("declined"), "{}", output.text);
        let (folder, changes) = setup(Arc::new(Decline));
        changes
            .edit(&ToolContext::new(&skills), edit_of("one", "1"))
            .await;
        assert_eq!(read(&folder, "a.txt"), "one\ntwo\nthree\n");
    }

    #[tokio::test]
    async fn a_policy_approved_call_asks_nobody() {
        let approver = Scripted::new(false);
        let (folder, changes) = setup(approver.clone());
        let skills = SkillCatalogue::default();
        let ctx = ToolContext {
            approved: true,
            ..ToolContext::new(&skills)
        };
        changes.edit(&ctx, edit_of("two", "TWO")).await;
        assert_eq!(read(&folder, "a.txt"), "one\nTWO\nthree\n");
        assert!(approver.asked().is_empty());
    }

    #[tokio::test]
    async fn an_edit_that_does_not_match_changes_nothing_and_says_why() {
        let (folder, changes) = setup(Arc::new(AutoApprove));
        let skills = SkillCatalogue::default();
        let output = changes
            .edit(&ToolContext::new(&skills), edit_of("missing", "x"))
            .await;
        assert_eq!(output.kind, CallOutcome::EditNoMatch);
        assert_eq!(read(&folder, "a.txt"), "one\ntwo\nthree\n");
    }

    #[tokio::test]
    async fn several_edits_apply_together_or_not_at_all() {
        let (folder, changes) = setup(Arc::new(AutoApprove));
        let skills = SkillCatalogue::default();
        let ctx = ToolContext::new(&skills);
        let bad = changes
            .edit_many(
                &ctx,
                "a.txt",
                vec![edit_of("one", "1"), edit_of("nope", "x")],
            )
            .await;
        assert!(bad.text.contains("edit 2 of 2"), "{}", bad.text);
        assert_eq!(read(&folder, "a.txt"), "one\ntwo\nthree\n");
        changes
            .edit_many(
                &ctx,
                "a.txt",
                vec![edit_of("one", "1"), edit_of("three", "3")],
            )
            .await;
        assert_eq!(read(&folder, "a.txt"), "1\ntwo\n3\n");
    }

    #[tokio::test]
    async fn create_makes_folders_and_never_overwrites() {
        let (folder, changes) = setup(Arc::new(AutoApprove));
        let skills = SkillCatalogue::default();
        let ctx = ToolContext::new(&skills);
        let created = changes.create(&ctx, "new/dir/b.txt", "hi\n").await;
        assert!(created.text.starts_with("Created"), "{}", created.text);
        assert_eq!(read(&folder, "new/dir/b.txt"), "hi\n");
        let again = changes.create(&ctx, "a.txt", "x").await;
        assert!(again.text.contains("already exists"), "{}", again.text);
        assert_eq!(read(&folder, "a.txt"), "one\ntwo\nthree\n");
    }

    #[tokio::test]
    async fn replace_overwrites_and_creates() {
        let (folder, changes) = setup(Arc::new(AutoApprove));
        let skills = SkillCatalogue::default();
        let ctx = ToolContext::new(&skills);
        changes.replace(&ctx, "a.txt", "new\n").await;
        assert_eq!(read(&folder, "a.txt"), "new\n");
        changes.replace(&ctx, "c.txt", "made\n").await;
        assert_eq!(read(&folder, "c.txt"), "made\n");
    }

    #[tokio::test]
    async fn delete_removes_a_text_file_after_asking() {
        let approver = Scripted::new(true);
        let (folder, changes) = setup(approver.clone());
        let skills = SkillCatalogue::default();
        let output = changes.delete(&ToolContext::new(&skills), "a.txt").await;
        assert!(!folder.path().join("a.txt").exists(), "{}", output.text);
        assert_eq!(approver.asked()[0].kind, QuestionKind::Delete);
        assert!(output.changes[0].deleted);
    }

    #[tokio::test]
    async fn paths_outside_secret_or_binary_are_refused_without_asking() {
        let approver = Scripted::new(true);
        let (folder, changes) = setup(approver.clone());
        fs::write(folder.path().join("bin.dat"), [0xff, 0xfe, 0x00]).expect("file");
        fs::write(folder.path().join(".env"), "A=1").expect("file");
        let skills = SkillCatalogue::default();
        let ctx = ToolContext::new(&skills);
        for path in ["../x.txt", "/tmp/x.txt", ".env", "bin.dat"] {
            let edit = changes
                .edit(
                    &ctx,
                    EditRequest {
                        path: path.into(),
                        ..edit_of("a", "b")
                    },
                )
                .await;
            assert!(edit.text.starts_with("Error: "), "{path}: {}", edit.text);
            assert!(
                changes
                    .create(&ctx, path, "x")
                    .await
                    .text
                    .starts_with("Error: ")
            );
        }
        assert!(approver.asked().is_empty());
        assert_eq!(read(&folder, ".env"), "A=1");
    }

    #[tokio::test]
    async fn a_file_that_changed_while_the_person_decided_is_not_overwritten() {
        struct Meddler(std::path::PathBuf);

        #[async_trait]
        impl Approver for Meddler {
            async fn ask(&self, _: &Question) -> bool {
                fs::write(&self.0, "someone else wrote this\n").expect("write");
                true
            }
        }

        let folder = tempfile::tempdir().expect("tempdir");
        let file = folder.path().join("a.txt");
        fs::write(&file, "one\ntwo\n").expect("file");
        let workspace = Workspace::open(folder.path()).expect("workspace");
        let changes = LocalChanges::new(workspace, Arc::new(Meddler(file.clone())));
        let skills = SkillCatalogue::default();
        let output = changes
            .edit(&ToolContext::new(&skills), edit_of("two", "2"))
            .await;
        assert!(output.text.contains("changed since"), "{}", output.text);
        assert_eq!(
            fs::read_to_string(&file).expect("file"),
            "someone else wrote this\n"
        );
    }

    #[tokio::test]
    async fn files_are_moved_and_copied_without_overwriting_and_deleted_when_allowed() {
        let (folder, changes) = setup(Arc::new(AutoApprove));
        fs::write(folder.path().join("data.bin"), [0_u8, 159, 1]).expect("file");
        let skills = SkillCatalogue::default();
        let ctx = ToolContext::new(&skills);
        let root = folder.path();

        changes.copy_file(&ctx, "data.bin", "sub/copy.bin").await;
        assert_eq!(
            fs::read(root.join("sub/copy.bin")).expect("copy"),
            [0, 159, 1]
        );
        let refused = changes.copy_file(&ctx, "a.txt", "sub/copy.bin").await;
        assert!(refused.text.contains("already exists"), "{}", refused.text);

        changes.move_path(&ctx, "sub", "moved").await;
        assert!(root.join("moved/copy.bin").is_file() && !root.join("sub").exists());
        let into_itself = changes.move_path(&ctx, "moved", "moved/again").await;
        assert!(into_itself.text.contains("itself"), "{}", into_itself.text);
        let outside = changes.move_path(&ctx, "a.txt", "../a.txt").await;
        assert!(root.join("a.txt").exists(), "{}", outside.text);

        let full = changes.delete(&ctx, "moved").await;
        assert!(full.text.contains("not an empty folder"), "{}", full.text);
        changes.delete(&ctx, "moved/copy.bin").await;
        changes.delete(&ctx, "moved").await;
        assert!(!root.join("moved").exists());
    }

    #[tokio::test]
    async fn a_declined_move_copy_or_delete_changes_nothing() {
        let (folder, changes) = setup(Arc::new(Decline));
        let skills = SkillCatalogue::default();
        let ctx = ToolContext::new(&skills);
        changes.move_path(&ctx, "a.txt", "b.txt").await;
        changes.copy_file(&ctx, "a.txt", "c.txt").await;
        changes.delete(&ctx, "a.txt").await;
        let names: Vec<_> = fs::read_dir(folder.path())
            .expect("folder")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        assert_eq!(names, ["a.txt"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_is_not_moved_or_deleted() {
        let (folder, changes) = setup(Arc::new(AutoApprove));
        std::os::unix::fs::symlink(folder.path().join("a.txt"), folder.path().join("link"))
            .expect("link");
        let skills = SkillCatalogue::default();
        let ctx = ToolContext::new(&skills);
        for output in [
            changes.move_path(&ctx, "link", "other").await,
            changes.delete(&ctx, "link").await,
        ] {
            assert!(output.text.contains("symbolic link"), "{}", output.text);
        }
        assert!(folder.path().join("a.txt").exists());
    }
}
