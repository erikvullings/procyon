//! Local branches of the working tree that owns a folder, and switching between them (task 0331).
//!
//! Switching uses a safe checkout: it never overwrites or discards local changes. When a change
//! would be lost the switch is refused and the conflicting paths are returned.

use std::path::Path;

use thiserror::Error;

/// How many conflicting paths a refused switch reports.
const MAX_CONFLICT_PATHS: usize = 20;

/// The local branches of a working tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchList {
    /// The checked-out branch; `None` on a detached head or before the first commit.
    pub current: Option<String>,
    /// Local branch names, sorted.
    pub branches: Vec<String>,
    /// Commits the current branch is ahead of and behind its upstream, as of the last fetch;
    /// `None` without an upstream.
    pub ahead_behind: Option<(usize, usize)>,
}

/// Why a branch could not be switched to.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SwitchError {
    /// The folder is not inside a git working tree.
    #[error("not inside a git working tree")]
    NotARepository,
    /// No local branch has this name.
    #[error("no local branch named {0}")]
    UnknownBranch(String),
    /// Local changes would be overwritten by the switch.
    #[error("local changes would be overwritten: {}", .0.join(", "))]
    Conflicts(Vec<String>),
    /// libgit2 failed for another reason.
    #[error("git: {0}")]
    Git(String),
}

/// The local branches of the working tree that owns `dir`; `None` outside a working tree.
#[must_use]
pub fn list_branches(dir: &Path) -> Option<BranchList> {
    let repo = git2::Repository::discover(dir).ok()?;
    repo.workdir()?;
    let current = repo
        .head()
        .ok()
        .filter(git2::Reference::is_branch)
        .and_then(|head| head.shorthand().ok().map(str::to_owned));
    let mut branches: Vec<String> = repo
        .branches(Some(git2::BranchType::Local))
        .ok()?
        .filter_map(|entry| {
            let (branch, _) = entry.ok()?;
            branch.name().ok().flatten().map(str::to_owned)
        })
        .collect();
    branches.sort();
    let ahead_behind = current.as_deref().and_then(|name| {
        let local = repo.find_branch(name, git2::BranchType::Local).ok()?;
        let upstream = local.upstream().ok()?;
        repo.graph_ahead_behind(local.get().target()?, upstream.get().target()?)
            .ok()
    });
    Some(BranchList {
        current,
        branches,
        ahead_behind,
    })
}

/// Checks out the local branch `name` in the working tree that owns `dir`.
///
/// # Errors
/// [`SwitchError::Conflicts`] when a local change would be overwritten; nothing is changed then.
pub fn switch_branch(dir: &Path, name: &str) -> Result<(), SwitchError> {
    let repo = git2::Repository::discover(dir).map_err(|_| SwitchError::NotARepository)?;
    if repo.workdir().is_none() {
        return Err(SwitchError::NotARepository);
    }
    let reference = repo
        .find_branch(name, git2::BranchType::Local)
        .map_err(|_| SwitchError::UnknownBranch(name.to_owned()))?
        .into_reference();
    let full_name = reference
        .name()
        .map_err(|error| SwitchError::Git(error.message().to_owned()))?;
    let target = reference
        .peel(git2::ObjectType::Commit)
        .map_err(|error| SwitchError::Git(error.message().to_owned()))?;
    let mut conflicts: Vec<String> = Vec::new();
    let result = {
        let mut options = git2::build::CheckoutBuilder::new();
        options
            .safe()
            .notify_on(git2::CheckoutNotificationType::CONFLICT);
        options.notify(|_, path, _, _, _| {
            if conflicts.len() < MAX_CONFLICT_PATHS {
                conflicts.push(
                    path.map(|path| path.display().to_string())
                        .unwrap_or_default(),
                );
            }
            true
        });
        repo.checkout_tree(&target, Some(&mut options))
    };
    if let Err(error) = result {
        return Err(
            if error.code() == git2::ErrorCode::Conflict || !conflicts.is_empty() {
                SwitchError::Conflicts(conflicts)
            } else {
                SwitchError::Git(error.message().to_owned())
            },
        );
    }
    repo.set_head(full_name)
        .map_err(|error| SwitchError::Git(error.message().to_owned()))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn commit_all(repo: &git2::Repository, message: &str) {
        let mut index = repo.index().expect("index");
        index
            .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
            .expect("add");
        index.write().expect("write index");
        let tree = repo
            .find_tree(index.write_tree().expect("tree"))
            .expect("find tree");
        let signature = git2::Signature::now("Test", "test@example.com").expect("signature");
        let parent = repo.head().ok().and_then(|head| head.peel_to_commit().ok());
        let parents: Vec<&git2::Commit<'_>> = parent.iter().collect();
        repo.commit(
            Some("HEAD"),
            &signature,
            &signature,
            message,
            &tree,
            &parents,
        )
        .expect("commit");
    }

    /// A repository on `main` holding `a.txt = "main"`, with a branch `other` holding `"other"`.
    fn two_branch_repo(root: &Path) -> git2::Repository {
        let repo = git2::Repository::init(root).expect("init");
        repo.set_head("refs/heads/main").expect("main");
        fs::write(root.join("a.txt"), "main").expect("write");
        commit_all(&repo, "main");
        {
            let commit = repo.head().expect("head").peel_to_commit().expect("commit");
            repo.branch("other", &commit, false).expect("branch");
        }
        repo.set_head("refs/heads/other").expect("other");
        fs::write(root.join("a.txt"), "other").expect("write");
        commit_all(&repo, "other");
        repo.set_head("refs/heads/main").expect("back");
        repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
            .expect("checkout");
        repo
    }

    #[test]
    fn lists_local_branches_and_the_current_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _repo = two_branch_repo(dir.path());
        let list = list_branches(dir.path()).expect("a repository");
        assert_eq!(list.current.as_deref(), Some("main"));
        assert_eq!(list.branches, ["main", "other"]);
    }

    #[test]
    fn counts_commits_ahead_of_and_behind_the_upstream() {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = two_branch_repo(dir.path());
        assert_eq!(list_branches(dir.path()).expect("repo").ahead_behind, None);
        let main_commit = repo.head().expect("head").target().expect("target");
        repo.reference("refs/remotes/origin/main", main_commit, true, "remote")
            .expect("remote ref");
        repo.remote("origin", "file:///nowhere").expect("remote");
        let mut config = repo.config().expect("config");
        config
            .set_str("branch.main.remote", "origin")
            .expect("remote");
        config
            .set_str("branch.main.merge", "refs/heads/main")
            .expect("merge");
        fs::write(dir.path().join("b.txt"), "b").expect("write");
        commit_all(&repo, "ahead");
        assert_eq!(
            list_branches(dir.path()).expect("repo").ahead_behind,
            Some((1, 0))
        );
    }

    #[test]
    fn a_folder_outside_a_repository_has_no_branches() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(list_branches(dir.path()), None);
        assert_eq!(
            switch_branch(dir.path(), "main"),
            Err(SwitchError::NotARepository)
        );
    }

    #[test]
    fn switching_checks_out_the_other_branch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _repo = two_branch_repo(dir.path());
        switch_branch(dir.path(), "other").expect("switch");
        assert_eq!(
            fs::read_to_string(dir.path().join("a.txt")).expect("read"),
            "other"
        );
        assert_eq!(
            list_branches(dir.path()).expect("repo").current.as_deref(),
            Some("other")
        );
    }

    #[test]
    fn switching_refuses_when_a_local_change_would_be_lost() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _repo = two_branch_repo(dir.path());
        fs::write(dir.path().join("a.txt"), "my edit").expect("edit");
        let error = switch_branch(dir.path(), "other").expect_err("refused");
        assert_eq!(error, SwitchError::Conflicts(vec!["a.txt".to_owned()]));
        assert_eq!(
            fs::read_to_string(dir.path().join("a.txt")).expect("read"),
            "my edit"
        );
        assert_eq!(
            list_branches(dir.path()).expect("repo").current.as_deref(),
            Some("main")
        );
    }

    #[test]
    fn an_unrelated_local_change_travels_with_the_switch() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _repo = two_branch_repo(dir.path());
        fs::write(dir.path().join("new.txt"), "untracked").expect("write");
        switch_branch(dir.path(), "other").expect("switch");
        assert!(dir.path().join("new.txt").exists());
    }

    #[test]
    fn an_unknown_branch_is_reported() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _repo = two_branch_repo(dir.path());
        assert_eq!(
            switch_branch(dir.path(), "nope"),
            Err(SwitchError::UnknownBranch("nope".into()))
        );
    }
}
