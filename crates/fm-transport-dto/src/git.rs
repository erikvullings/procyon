//! Git actions on files (task 0526).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::LocationDto;

/// Which commit of a file's history a comparison shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitRefDto {
    /// The commit's full id.
    pub commit_id: String,
    /// The file's path in that commit, relative to the repository root.
    pub path: String,
    /// The path before the commit, when it renamed the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_path: Option<String>,
}

/// Asks for the two sides of a git comparison of one file
/// (`POST /api/v1/git/file-diff`): the committed version against the current one, or, with
/// `commit`, a commit against its parent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitFileDiffRequestDto {
    /// The file.
    pub location: LocationDto,
    /// A commit of its history; absent compares `HEAD` with the worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<GitCommitRefDto>,
}

/// One side to compare.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitDiffSideDto {
    /// Where its content can be read; a committed version is a throwaway copy.
    pub location: LocationDto,
    /// What to call it, such as `HEAD: main.rs`.
    pub name: String,
}

/// The two sides of a git comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitFileDiffResponseDto {
    /// The older version.
    pub left: GitDiffSideDto,
    /// The newer one.
    pub right: GitDiffSideDto,
}

/// Stages or unstages entries (`POST /api/v1/git/stage`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitStageRequestDto {
    /// Files or folders of one working tree.
    pub locations: Vec<LocationDto>,
    /// `true` stages them, `false` takes them out of the index.
    pub staged: bool,
}

/// Restores a file to its committed version (`POST /api/v1/git/discard`). The current content is
/// moved to the trash first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitDiscardRequestDto {
    /// The changed file.
    pub location: LocationDto,
}

/// Asks what the next commit would contain (`POST /api/v1/git/staged`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitStagedRequestDto {
    /// A folder or file of the working tree.
    pub location: LocationDto,
}

/// How a staged file differs from the last commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum GitStagedKindDto {
    /// New.
    Added,
    /// Changed.
    Modified,
    /// Removed.
    Deleted,
    /// Moved from another path.
    Renamed,
}

/// One staged file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitStagedFileDto {
    /// Path relative to the repository root.
    pub path: String,
    /// What happened to it.
    pub kind: GitStagedKindDto,
}

/// What the next commit would contain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitStagedResponseDto {
    /// The repository root.
    pub root: LocationDto,
    /// The checked-out branch; absent on a detached head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Staged files, sorted by path.
    pub files: Vec<GitStagedFileDto>,
    /// The last commit's message, to amend; absent before the first commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_message: Option<String>,
}

/// The options of a `gitCommit` operation, whose single source is a folder of the working tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitDto {
    /// The commit message.
    pub message: String,
    /// Replaces the last commit instead of adding one.
    #[serde(default)]
    pub amend: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_use_camel_case_and_default_the_optional_parts() {
        let location = serde_json::json!({"providerId": "local", "uri": "file:///repo/a.txt"});
        let request: GitFileDiffRequestDto =
            serde_json::from_value(serde_json::json!({ "location": location })).expect("parse");
        assert_eq!(request.commit, None);
        let commit: GitCommitDto =
            serde_json::from_value(serde_json::json!({"message": "fix"})).expect("parse");
        assert!(!commit.amend);
        let text = serde_json::to_string(&GitCommitRefDto {
            commit_id: "abc".into(),
            path: "b".into(),
            previous_path: Some("a".into()),
        })
        .expect("serialise");
        assert_eq!(text, r#"{"commitId":"abc","path":"b","previousPath":"a"}"#);
    }
}
