//! A file's commit history, following renames as `git log --follow` does (tasks 0135, 0526).

use std::path::{Path, PathBuf};

use crate::files::git_path;

/// The commits that touched `path`, newest first: at most `result_limit` of them, looking at no
/// more than `scan_limit` commits from `HEAD`. Empty outside a working tree.
pub(crate) fn file_history(
    path: &Path,
    result_limit: usize,
    scan_limit: usize,
) -> Vec<fm_domain::GitLogEntry> {
    compute(path, result_limit, scan_limit).unwrap_or_default()
}

fn compute(
    path: &Path,
    result_limit: usize,
    scan_limit: usize,
) -> Option<Vec<fm_domain::GitLogEntry>> {
    let path = crate::canonical(path);
    let repo = git2::Repository::discover(path.parent()?).ok()?;
    let workdir = crate::canonical(repo.workdir()?);
    let mut tracked: PathBuf = path.strip_prefix(&workdir).ok()?.to_path_buf();

    let mut revwalk = repo.revwalk().ok()?;
    revwalk.push_head().ok()?;
    // TOPOLOGICAL keeps parents after children even when several commits share the same
    // second-resolution author time (common in fast test fixtures and squashed history).
    revwalk
        .set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::TIME)
        .ok()?;

    let mut entries = Vec::new();
    for oid in revwalk.take(scan_limit) {
        if entries.len() >= result_limit {
            break;
        }
        let oid = oid.ok()?;
        let commit = repo.find_commit(oid).ok()?;
        if !commit_touches_path(&commit, &tracked) {
            continue;
        }
        let author = commit.author();
        let Some(committed_at) = chrono::DateTime::from_timestamp(commit.time().seconds(), 0)
        else {
            continue;
        };
        let renamed_from = renamed_from(&repo, &commit, &tracked);
        entries.push(fm_domain::GitLogEntry {
            commit_id: oid.to_string(),
            short_id: commit
                .as_object()
                .short_id()
                .ok()
                .and_then(|buf| buf.as_str().ok().map(str::to_owned))
                .unwrap_or_else(|| oid.to_string()),
            author_name: author.name().unwrap_or("").to_owned(),
            author_email: author.email().unwrap_or("").to_owned(),
            committed_at,
            summary: commit.summary().ok().flatten().unwrap_or("").to_owned(),
            path: git_path(&tracked),
            previous_path: renamed_from.as_deref().map(git_path),
        });
        if let Some(previous) = renamed_from {
            tracked = previous;
        }
    }
    Some(entries)
}

/// The path `commit` renamed to `path`, when it did.
fn renamed_from(repo: &git2::Repository, commit: &git2::Commit, path: &Path) -> Option<PathBuf> {
    let tree = commit.tree().ok()?;
    tree.get_path(path).ok()?;
    let parent = commit.parent(0).ok()?.tree().ok()?;
    if parent.get_path(path).is_ok() {
        return None;
    }
    let mut diff = repo
        .diff_tree_to_tree(Some(&parent), Some(&tree), None)
        .ok()?;
    diff.find_similar(Some(git2::DiffFindOptions::new().renames(true)))
        .ok()?;
    diff.deltas()
        .find(|delta| {
            delta.status() == git2::Delta::Renamed && delta.new_file().path() == Some(path)
        })
        .and_then(|delta| delta.old_file().path().map(Path::to_path_buf))
}

/// Whether `commit` differs from any parent (or, for a root commit, from nothing) at `path`.
/// Compares the two tree entries only, not the whole trees.
fn commit_touches_path(commit: &git2::Commit, path: &Path) -> bool {
    let entry = |tree: &git2::Tree| tree.get_path(path).ok().map(|e| (e.id(), e.filemode()));
    let Ok(tree) = commit.tree() else {
        return false;
    };
    let ours = entry(&tree);
    if commit.parent_count() == 0 {
        return ours.is_some();
    }
    commit
        .parents()
        .any(|parent| parent.tree().is_ok_and(|tree| entry(&tree) != ours))
}
