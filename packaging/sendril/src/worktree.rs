//! A folder of its own for a sub-agent that changes things: a `git worktree` of the workspace's
//! repository holding the files as they are now, uncommitted changes included. What it changed
//! is merged back file by file, and what overlaps with other changes is reported, not written.
//!
//! The repository is not trusted to run anything here: hooks and the file-system monitor are off,
//! and nothing is checked out or compared by git, so no filter of its config runs. Files are
//! copied and compared by this program.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sendril_agent::paths::{is_credential_folder, is_secret_name};
use thiserror::Error;

use crate::workspace::Workspace;

/// Why a folder of its own cannot be made or read.
#[derive(Debug, Error)]
pub enum WorktreeError {
    /// git refused.
    #[error("git {command}: {message}")]
    Git {
        /// The git command.
        command: String,
        /// What it said.
        message: String,
    },
    /// A file cannot be copied or read.
    #[error("{0}")]
    Io(#[from] io::Error),
}

/// One file a sub-agent changed, by its path in the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    /// Relative to the workspace, `/`-separated.
    pub path: String,
    /// The file when the sub-agent started; `None` when there was none.
    pub before: Option<Vec<u8>>,
    /// The file it left; `None` when it removed it.
    pub after: Option<Vec<u8>>,
    /// It is a program (the executable bit).
    pub executable: bool,
}

/// What merging brought into the workspace.
#[derive(Debug, Default)]
pub struct Merge {
    /// The files written or removed, with their text before and after.
    pub applied: Vec<Changed>,
    /// The files left alone, with why, and what the sub-agent had there.
    pub overlaps: Vec<(Changed, String)>,
}

/// A sub-agent's folder; removed when dropped, unless kept.
#[derive(Debug)]
pub struct Worktree {
    repository: PathBuf,
    folder: PathBuf,
    /// The workspace's place in the repository, `/`-ended or empty.
    prefix: String,
    /// The files copied, relative to the repository.
    copied: BTreeSet<String>,
    kept: bool,
}

/// git in `folder`, running nothing the repository configures.
fn git(folder: &Path, arguments: &[&str]) -> Result<Vec<u8>, WorktreeError> {
    let no_hooks = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", &format!("core.hooksPath={no_hooks}")])
        .args(["-c", "core.fsmonitor=false"])
        .args(arguments)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(WorktreeError::Git {
            command: arguments.first().copied().unwrap_or_default().to_owned(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
    }
}

/// The one line git prints.
fn line(folder: &Path, arguments: &[&str]) -> Result<String, WorktreeError> {
    Ok(String::from_utf8_lossy(&git(folder, arguments)?)
        .trim_end_matches(['\n', '\r'])
        .to_owned())
}

/// The tracked and the new, not ignored, files under `folder`.
fn listed(folder: &Path) -> Result<Vec<String>, WorktreeError> {
    let out = git(
        folder,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )?;
    Ok(out
        .split(|byte| *byte == 0)
        .filter_map(|name| std::str::from_utf8(name).ok())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Whether the file of this relative path may hold secrets.
fn secret(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    parts.last().is_some_and(|name| is_secret_name(name))
        || parts.iter().any(|part| is_credential_folder(part))
}

/// The bytes of the regular file at `path`; `None` when there is none (a link is none).
fn regular(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match std::fs::symlink_metadata(path) {
        Ok(found) if found.is_file() => std::fs::read(path).map(Some),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|found| found.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_: &Path) -> bool {
    false
}

/// A new folder under the temp folder that only the person can read.
fn scratch() -> io::Result<PathBuf> {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let folder = std::env::temp_dir().join(format!(
        "sendril-worktree-{}-{}-{nanos}",
        std::process::id(),
        MADE.fetch_add(1, Ordering::SeqCst)
    ));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        std::fs::DirBuilder::new().mode(0o700).create(&folder)?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir(&folder)?;
    folder.canonicalize()
}

impl Worktree {
    /// A folder of its own for `workspace`; `None` when the workspace is in no git repository
    /// with a commit, or git is not installed. Secret files are left out unless `secrets`.
    pub fn create(workspace: &Path, secrets: bool) -> Result<Option<Self>, WorktreeError> {
        let Ok(repository) = line(workspace, &["rev-parse", "--show-toplevel"]) else {
            return Ok(None);
        };
        if line(workspace, &["rev-parse", "--verify", "-q", "HEAD"]).is_err() {
            return Ok(None);
        }
        let prefix = line(workspace, &["rev-parse", "--show-prefix"])?;
        let repository = PathBuf::from(repository);
        let folder = scratch()?;
        let mut worktree = Self {
            repository,
            folder,
            prefix,
            copied: BTreeSet::new(),
            kept: false,
        };
        let tree = worktree.tree();
        let tree_text = tree.to_string_lossy().into_owned();
        git(
            &worktree.repository,
            &[
                "worktree",
                "add",
                "--no-checkout",
                "--detach",
                &tree_text,
                "HEAD",
            ],
        )?;
        // The index of HEAD, so that the sub-agent's own `git status` and `git diff` make sense.
        git(&tree, &["read-tree", "HEAD"])?;
        let base = worktree.folder.join("base");
        for name in listed(&worktree.repository)? {
            let source = worktree.repository.join(&name);
            let is_file = std::fs::symlink_metadata(&source).is_ok_and(|found| found.is_file());
            if !is_file || (!secrets && secret(&name)) {
                continue;
            }
            for root in [&tree, &base] {
                let target = root.join(&name);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::copy(&source, target)?;
            }
            worktree.copied.insert(name);
        }
        std::fs::create_dir_all(worktree.workspace())?;
        Ok(Some(worktree))
    }

    fn tree(&self) -> PathBuf {
        self.folder.join("tree")
    }

    /// The sub-agent's workspace: the same place in its worktree.
    pub fn workspace(&self) -> PathBuf {
        self.tree().join(&self.prefix)
    }

    /// The files of the workspace the sub-agent changed, in order of their paths.
    pub fn changes(&self) -> Result<Vec<Changed>, WorktreeError> {
        let mut names = self.copied.clone();
        names.extend(listed(&self.tree())?);
        let base = self.folder.join("base");
        let mut changes = Vec::new();
        for name in names {
            let Some(path) = name.strip_prefix(&self.prefix) else {
                continue;
            };
            let now = self.tree().join(&name);
            let before = regular(&base.join(&name))?;
            let after = regular(&now)?;
            if before != after {
                changes.push(Changed {
                    path: path.to_owned(),
                    executable: is_executable(&now),
                    before,
                    after,
                });
            }
        }
        Ok(changes)
    }

    /// Leaves the folder on disk and says where the sub-agent's workspace is.
    pub fn keep(mut self) -> PathBuf {
        self.kept = true;
        self.workspace()
    }
}

impl Drop for Worktree {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        let tree = self.tree().to_string_lossy().into_owned();
        // What git cannot remove, the folder's removal does; a leftover entry is pruned by git.
        let _ = git(&self.repository, &["worktree", "remove", "--force", &tree]);
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// The three-way merge of texts; `None` when they overlap or are not text.
fn three_way(current: &[u8], before: &[u8], after: &[u8]) -> io::Result<Option<Vec<u8>>> {
    if [current, before, after]
        .iter()
        .any(|text| text.contains(&0))
    {
        return Ok(None);
    }
    let folder = scratch()?;
    let merged = (|| {
        for (name, text) in [("current", current), ("before", before), ("after", after)] {
            std::fs::write(folder.join(name), text)?;
        }
        let output = Command::new("git")
            .current_dir(&folder)
            .args(["merge-file", "-p", "current", "before", "after"])
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()?;
        Ok(output.status.success().then_some(output.stdout))
    })();
    let _ = std::fs::remove_dir_all(&folder);
    merged
}

/// Writes one change into `workspace`, or says why not.
fn apply(workspace: &Workspace, change: &Changed) -> Result<Option<Changed>, String> {
    let target = workspace
        .for_writing(&change.path)
        .map_err(|error| error.to_string())?;
    let io = |error: io::Error| error.to_string();
    let on_disk = std::fs::symlink_metadata(target.absolute());
    if on_disk.is_ok_and(|found| !found.is_file()) {
        return Err("it is not a regular file now".to_owned());
    }
    let current = regular(target.absolute()).map_err(io)?;
    if current == change.after {
        return Ok(None);
    }
    let written = if current == change.before {
        change.after.clone()
    } else {
        let merged = match (&current, &change.before, &change.after) {
            (Some(current), Some(before), Some(after)) => {
                three_way(current, before, after).map_err(io)?
            }
            _ => None,
        };
        Some(merged.ok_or("it was also changed by someone else, in the same place")?)
    };
    match &written {
        Some(bytes) => {
            Workspace::create_parents(&target).map_err(io)?;
            std::fs::write(target.absolute(), bytes).map_err(io)?;
            #[cfg(unix)]
            if change.executable && change.before.is_none() {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(target.absolute(), std::fs::Permissions::from_mode(0o755))
                    .map_err(io)?;
            }
        }
        None => std::fs::remove_file(target.absolute()).map_err(io)?,
    }
    Ok(Some(Changed {
        before: current,
        after: written,
        ..change.clone()
    }))
}

/// Brings `changes` into `workspace`, leaving alone what overlaps.
pub fn merge(workspace: &Workspace, changes: Vec<Changed>) -> Merge {
    let mut merge = Merge::default();
    for change in changes {
        match apply(workspace, &change) {
            Ok(Some(applied)) => merge.applied.push(applied),
            Ok(None) => {}
            Err(reason) => merge.overlaps.push((change, reason)),
        }
    }
    merge
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A repository with a commit of `files`.
    fn repository(files: &[(&str, &str)]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().expect("tempdir");
        let run = |arguments: &[&str]| {
            git(folder.path(), arguments).expect("git");
        };
        run(&["init", "-q"]);
        for (name, text) in files {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().expect("parent")).expect("folders");
            fs::write(path, text).expect("write");
        }
        run(&["add", "-A"]);
        run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "commit",
            "-qm",
            "start",
        ]);
        folder
    }

    fn read(folder: &Path, name: &str) -> String {
        fs::read_to_string(folder.join(name)).expect(name)
    }

    #[test]
    fn a_worktree_has_the_uncommitted_changes_and_its_own_go_back() {
        let repo = repository(&[("a.txt", "one\n"), ("gone.txt", "x\n")]);
        fs::write(repo.path().join("a.txt"), "uncommitted\n").expect("write");
        fs::write(repo.path().join("new.txt"), "untracked\n").expect("write");
        fs::write(repo.path().join(".env"), "KEY=1\n").expect("write");
        let worktree = Worktree::create(repo.path(), false)
            .expect("made")
            .expect("in git");
        let own = worktree.workspace();
        assert_eq!(read(&own, "a.txt"), "uncommitted\n");
        assert_eq!(read(&own, "new.txt"), "untracked\n");
        assert!(!own.join(".env").exists(), "secrets stay behind");
        assert!(worktree.changes().expect("changes").is_empty());

        fs::write(own.join("a.txt"), "changed\n").expect("write");
        fs::write(own.join("made.txt"), "made\n").expect("write");
        fs::remove_file(own.join("gone.txt")).expect("remove");
        assert_eq!(read(repo.path(), "a.txt"), "uncommitted\n", "untouched");

        let workspace = Workspace::open(repo.path()).expect("workspace");
        let merged = merge(&workspace, worktree.changes().expect("changes"));
        assert!(merged.overlaps.is_empty(), "{:?}", merged.overlaps);
        assert_eq!(merged.applied.len(), 3);
        assert_eq!(read(repo.path(), "a.txt"), "changed\n");
        assert_eq!(read(repo.path(), "made.txt"), "made\n");
        assert!(!repo.path().join("gone.txt").exists());

        let folder = worktree.folder.clone();
        drop(worktree);
        assert!(!folder.exists());
    }

    #[test]
    fn changes_to_other_lines_merge_and_changes_to_the_same_line_are_reported() {
        let text = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
        let repo = repository(&[("sub/f.txt", text), ("sub/g.txt", "g\n")]);
        let workspace = repo.path().join("sub");
        let one = Worktree::create(&workspace, false)
            .expect("made")
            .expect("in git");
        let two = Worktree::create(&workspace, false)
            .expect("made")
            .expect("in git");
        fs::write(one.workspace().join("f.txt"), text.replace("1\n", "one\n")).expect("write");
        fs::write(one.workspace().join("g.txt"), "from one\n").expect("write");
        fs::write(two.workspace().join("f.txt"), text.replace("9\n", "nine\n")).expect("write");
        fs::write(two.workspace().join("g.txt"), "from two\n").expect("write");
        let workspace = Workspace::open(&workspace).expect("workspace");
        assert!(
            merge(&workspace, one.changes().expect("one"))
                .overlaps
                .is_empty()
        );
        let second = merge(&workspace, two.changes().expect("two"));
        assert_eq!(second.applied.len(), 1);
        assert_eq!(
            read(workspace.root(), "f.txt"),
            text.replace("1\n", "one\n").replace("9\n", "nine\n")
        );
        assert_eq!(second.overlaps.len(), 1);
        assert_eq!(second.overlaps[0].0.path, "g.txt");
        assert_eq!(read(workspace.root(), "g.txt"), "from one\n");
    }

    #[test]
    fn outside_git_there_is_no_worktree() {
        let folder = tempfile::tempdir().expect("tempdir");
        assert!(
            Worktree::create(folder.path(), false)
                .expect("asked")
                .is_none()
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_hook_of_the_repository_does_not_run() {
        use std::os::unix::fs::PermissionsExt as _;
        let repo = repository(&[("a.txt", "a\n")]);
        let hook = repo.path().join(".git/hooks/post-checkout");
        let ran = repo.path().join("ran");
        fs::write(&hook, format!("#!/bin/sh\ntouch {}\n", ran.display())).expect("hook");
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).expect("mode");
        drop(Worktree::create(repo.path(), false).expect("made"));
        assert!(!ran.exists());
    }
}
