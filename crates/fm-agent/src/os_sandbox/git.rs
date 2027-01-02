//! The files of a repository that make git run programs: its configuration and its hooks. A
//! command that changed them would have its program run outside the sandbox at the person's next
//! `git status`, so a sandboxed command can read but not change them. Committing, branching and
//! fetching need none of them.

use std::path::{Path, PathBuf};

/// Names in a git folder that decide which programs git runs.
const CONTROL: [&str; 3] = ["config", "config.worktree", "hooks"];
/// How deep submodules are looked for, and how many folders are looked into.
const MAX_DEPTH: usize = 6;
const MAX_FOLDERS: usize = 1_000;

/// What must stay as it is in the repository whose working folder is `folder`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct GitControl {
    /// `.git` itself, which may not be moved away or replaced.
    pub(super) entry: Option<PathBuf>,
    /// The files and folders in it that may not change; some may not exist.
    pub(super) fixed: Vec<PathBuf>,
}

impl GitControl {
    /// Of the repository at the top of `folder` as it is now, if there is one. A repository the
    /// command makes itself, or one deeper in the folder, is not covered.
    pub(super) fn of(folder: &Path) -> Self {
        let entry = folder.join(".git");
        let Ok(metadata) = std::fs::symlink_metadata(&entry) else {
            return Self::default();
        };
        if metadata.is_file() {
            // A worktree or submodule: the file says where the repository is.
            return Self {
                fixed: vec![entry.clone()],
                entry: Some(entry),
            };
        }
        let git = super::real(&entry);
        let mut fixed: Vec<PathBuf> = CONTROL.iter().map(|name| git.join(name)).collect();
        for submodule in repositories_under(&git.join("modules")) {
            fixed.extend(CONTROL.iter().map(|name| submodule.join(name)));
        }
        Self {
            entry: Some(entry),
            fixed,
        }
    }
}

/// The git folders of submodules, which may lie in each other.
fn repositories_under(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut waiting = vec![(folder.to_path_buf(), 0)];
    let mut seen = 0;
    while let Some((next, depth)) = waiting.pop() {
        seen += 1;
        if seen > MAX_FOLDERS {
            break;
        }
        // In a repository only its own `modules` can hold more of them.
        if next.join("HEAD").is_file() {
            waiting.push((next.join("modules"), depth + 1));
            found.push(next);
            continue;
        }
        if depth >= MAX_DEPTH {
            continue;
        }
        let entries = std::fs::read_dir(&next).into_iter().flatten().flatten();
        waiting.extend(
            entries
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .map(|entry| (entry.path(), depth + 1)),
        );
    }
    found
}
