//! The git state of a folder and branch switching, for the status bar's branch control (task 0331).
//!
//! Local provider only. Pull and push are operations (see `git_sync`); this module only reads
//! the repository and switches branches, so it is quick and never touches the network.

use fm_domain::Location;
use fm_transport_dto::{GetGitRepositoryResponseDto, GitRepositoryDto, SwitchGitBranchResponseDto};
use fm_vcs_status::SwitchError;

use crate::error::ApplicationError;

fn native_path(location: &Location) -> Option<std::path::PathBuf> {
    if location.provider_id.as_str() != "local" {
        return None;
    }
    let path = location.to_native_path().ok()?;
    // A file location belongs to the working tree of its folder.
    Some(if path.is_dir() {
        path
    } else {
        path.parent().map(std::path::Path::to_path_buf)?
    })
}

fn saturating(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The working tree that owns `location`, if any. Never an error: outside a repository, on a
/// remote provider, or on a path git cannot read there is simply no git state to show.
pub(crate) async fn repository(location: Location) -> GetGitRepositoryResponseDto {
    let state =
        tokio::task::spawn_blocking(move || fm_vcs_status::list_branches(&native_path(&location)?))
            .await
            .ok()
            .flatten();
    GetGitRepositoryResponseDto {
        repository: state.map(|list| {
            let (ahead, behind) = list.ahead_behind.unwrap_or((0, 0));
            GitRepositoryDto {
                branch: list.current,
                branches: list.branches,
                ahead: saturating(ahead),
                behind: saturating(behind),
                has_upstream: list.ahead_behind.is_some(),
            }
        }),
    }
}

/// Checks out a local branch. Local changes that the switch would overwrite refuse it and are
/// listed in the response; other failures are errors.
pub(crate) async fn switch_branch(
    location: Location,
    branch: String,
) -> Result<SwitchGitBranchResponseDto, ApplicationError> {
    let result = tokio::task::spawn_blocking(move || {
        let path = native_path(&location).ok_or(SwitchError::NotARepository)?;
        fm_vcs_status::switch_branch(&path, &branch)
    })
    .await
    .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    match result {
        Ok(()) => Ok(SwitchGitBranchResponseDto {
            switched: true,
            conflicts: Vec::new(),
        }),
        Err(SwitchError::Conflicts(conflicts)) => Ok(SwitchGitBranchResponseDto {
            switched: false,
            conflicts,
        }),
        Err(error) => Err(ApplicationError::InvalidRequest(error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use fm_domain::ProviderId;

    use super::*;

    fn local(path: &std::path::Path) -> Location {
        Location::from_native_path(path).expect("location")
    }

    fn repo_on_main(root: &std::path::Path) {
        let repo = git2::Repository::init(root).expect("init");
        repo.set_head("refs/heads/main").expect("main");
        std::fs::write(root.join("a.txt"), "1").expect("write");
        let mut index = repo.index().expect("index");
        index
            .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
            .expect("add");
        index.write().expect("write index");
        let tree = repo
            .find_tree(index.write_tree().expect("tree"))
            .expect("find tree");
        let signature = git2::Signature::now("T", "t@example.com").expect("signature");
        repo.commit(Some("HEAD"), &signature, &signature, "one", &tree, &[])
            .expect("commit");
    }

    #[tokio::test]
    async fn reports_the_branch_for_a_folder_and_for_a_file_inside_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        repo_on_main(dir.path());
        for location in [local(dir.path()), local(&dir.path().join("a.txt"))] {
            let response = repository(location).await;
            let state = response.repository.expect("inside a repository");
            assert_eq!(state.branch.as_deref(), Some("main"));
            assert_eq!(state.branches, ["main"]);
            assert!(!state.has_upstream);
        }
    }

    #[tokio::test]
    async fn a_plain_folder_has_no_git_state() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(repository(local(dir.path())).await.repository, None);
    }

    #[tokio::test]
    async fn a_remote_provider_has_no_git_state() {
        let location = Location::new(ProviderId::new("sftp"), "sftp://host/project".to_owned());
        assert_eq!(repository(location).await.repository, None);
    }

    #[tokio::test]
    async fn switching_to_an_unknown_branch_is_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        repo_on_main(dir.path());
        let result = switch_branch(local(dir.path()), "nope".to_owned()).await;
        assert!(matches!(result, Err(ApplicationError::InvalidRequest(_))));
    }

    #[tokio::test]
    async fn switching_to_the_current_branch_succeeds() {
        let dir = tempfile::tempdir().expect("tempdir");
        repo_on_main(dir.path());
        let response = switch_branch(local(dir.path()), "main".to_owned())
            .await
            .expect("switch");
        assert!(response.switched);
        assert!(response.conflicts.is_empty());
    }
}
