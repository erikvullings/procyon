//! Git actions on files (task 0526): the sides of a comparison, staging, discarding and the commit
//! operation. The git work is in `fm-vcs-status`; this module adds the trash, the throwaway copies
//! a comparison reads and the mapping to DTOs.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use fm_domain::Location;
use fm_operations::codes::failure;
use fm_operations::{
    CodedFailure, ConflictResolution, ExecutionError, ExecutionOutcome, Operation,
    OperationExecutor, OperationPlan, OperationProgressReporter, PauseToken, PlanItem,
};
use fm_platform::PlatformAdapter;
use fm_transport_dto::{
    GitCommitRefDto, GitDiffSideDto, GitFileDiffRequestDto, GitFileDiffResponseDto,
    GitStagedFileDto, GitStagedKindDto, GitStagedResponseDto, StartOperationRequestDto,
};
use fm_vcs_status::{GitFileError, StagedKind};
use fm_vfs::{ProviderRegistry, VfsError};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;
use crate::media::image_metadata_edit::entry_of;
use crate::rejection::{Rejection, reason};

/// Folder in the git directory that holds the committed versions being compared.
const COPIES_FOLDER: &str = "procyon-compare";
/// Copies older than this are removed when a new one is made.
const COPY_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

fn rejected(code: &str, error: &GitFileError) -> ApplicationError {
    Rejection::new(code, error.to_string()).into()
}

fn map_error(error: GitFileError) -> ApplicationError {
    let code = match &error {
        GitFileError::NotARepository => reason::NOT_A_GIT_REPOSITORY,
        GitFileError::OutsideRepository => reason::GIT_OUTSIDE_REPOSITORY,
        GitFileError::NotAFile => reason::GIT_NOT_A_FILE,
        GitFileError::NotInHead => reason::GIT_NOT_IN_HEAD,
        GitFileError::Unchanged => reason::GIT_UNCHANGED,
        GitFileError::EmptyMessage => reason::GIT_EMPTY_MESSAGE,
        GitFileError::MixedRepositories => reason::GIT_MIXED_REPOSITORIES,
        GitFileError::TooLarge => reason::GIT_VERSION_TOO_LARGE,
        GitFileError::UntrustedFilter(name) => {
            return Rejection::new(reason::GIT_UNTRUSTED_FILTER, error.to_string())
                .with("name", name)
                .into();
        }
        GitFileError::Cancelled
        | GitFileError::Failed(_)
        | GitFileError::IndexLocked(_)
        | GitFileError::Io(_)
        | GitFileError::Git(_) => {
            return Rejection::new(reason::GIT_FAILED, error.to_string())
                .with("detail", &error)
                .into();
        }
    };
    rejected(code, &error)
}

fn native_path(location: &Location) -> Result<PathBuf, ApplicationError> {
    (location.provider_id.as_str() == "local")
        .then(|| location.to_native_path().ok())
        .flatten()
        .ok_or_else(|| map_error(GitFileError::NotARepository))
}

fn location_of(path: &Path) -> Result<Location, ApplicationError> {
    Location::from_native_path(path)
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApplicationError> + Send + 'static,
) -> Result<T, ApplicationError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| map_error(GitFileError::Failed(error.to_string())))?
}

/// The directories the repository of a local location uses; `None` for anything else. A host that
/// limits folders checks all of them.
pub(crate) fn repository_dirs(location: &Location) -> Option<Vec<PathBuf>> {
    fm_vcs_status::repository_dirs(&native_path(location).ok()?)
}

fn prune(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|written| {
                SystemTime::now()
                    .duration_since(written)
                    .is_ok_and(|age| age > COPY_LIFETIME)
            });
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Writes `content` as a throwaway `name` below the git directory, which is inside whatever the
/// repository is inside, so a host that limits folders can read it.
fn write_copy(git_dir: &Path, name: &str, content: &[u8]) -> Result<PathBuf, ApplicationError> {
    let io = |error| map_error(GitFileError::Io(error));
    let folder = git_dir.join(COPIES_FOLDER);
    match std::fs::symlink_metadata(&folder) {
        Ok(metadata) if !metadata.is_dir() => {
            return Err(map_error(GitFileError::OutsideRepository));
        }
        Ok(_) => prune(&folder),
        Err(_) => std::fs::create_dir(&folder).map_err(io)?,
    }
    let folder = folder.join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&folder).map_err(io)?;
    let path = folder.join(name);
    std::fs::write(&path, content).map_err(io)?;
    // Saving into a committed version would save nowhere, so it is read-only.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).map_err(io)?;
    }
    Ok(path)
}

fn side(path: &Path, label: &str, name: &str) -> Result<GitDiffSideDto, ApplicationError> {
    Ok(GitDiffSideDto {
        location: location_of(path)?.into(),
        name: if label.is_empty() {
            name.to_owned()
        } else {
            format!("{label}: {name}")
        },
    })
}

fn file_name(path: &Path) -> Result<String, ApplicationError> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| map_error(GitFileError::OutsideRepository))
}

fn diff_sides(
    path: &Path,
    commit: Option<GitCommitRefDto>,
) -> Result<GitFileDiffResponseDto, ApplicationError> {
    let name = file_name(path)?;
    let git_dir =
        fm_vcs_status::git_dir(path).ok_or_else(|| map_error(GitFileError::NotARepository))?;
    let copy = |label: &str, content: &[u8]| {
        let written = write_copy(&git_dir, &name, content)?;
        side(&written, label, &name)
    };
    let Some(commit) = commit else {
        let committed = fm_vcs_status::head_content(path).map_err(map_error)?;
        if !path.is_file() {
            return Err(map_error(GitFileError::NotAFile));
        }
        return Ok(GitFileDiffResponseDto {
            left: copy("HEAD", &committed)?,
            right: side(path, "", &name)?,
        });
    };
    let contents = fm_vcs_status::commit_contents(
        path,
        &commit.commit_id,
        &commit.path,
        commit.previous_path.as_deref(),
    )
    .map_err(map_error)?;
    let short: String = commit.commit_id.chars().take(7).collect();
    Ok(GitFileDiffResponseDto {
        left: copy(&format!("{short}^"), &contents.before.unwrap_or_default())?,
        right: copy(&short, &contents.after.unwrap_or_default())?,
    })
}

/// The two sides of "compare with HEAD", or of one commit of the file's history.
pub(crate) async fn file_diff(
    request: GitFileDiffRequestDto,
) -> Result<GitFileDiffResponseDto, ApplicationError> {
    let path = native_path(&request.location.into())?;
    blocking(move || diff_sides(&path, request.commit)).await
}

/// Stages or unstages entries.
pub(crate) async fn set_staged(
    locations: Vec<Location>,
    staged: bool,
) -> Result<(), ApplicationError> {
    let paths = locations
        .iter()
        .map(native_path)
        .collect::<Result<Vec<_>, _>>()?;
    blocking(move || {
        if staged {
            fm_vcs_status::stage(&paths).map_err(map_error)
        } else {
            fm_vcs_status::unstage(&paths).map_err(map_error)
        }
    })
    .await
}

/// Writes the content that is only in the index beside the file and moves it to the trash, under a
/// name that says what it is.
fn trash_staged_version(
    platform: &dyn PlatformAdapter,
    path: &Path,
    content: &[u8],
) -> Result<(), ApplicationError> {
    use std::io::Write;
    let io = |error| map_error(GitFileError::Io(error));
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    let mut number = 1u32;
    let (copy, mut file) = loop {
        let suffix = if number == 1 {
            String::new()
        } else {
            format!(" {number}")
        };
        let copy = path.with_file_name(format!("{stem} (staged{suffix}){extension}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&copy)
        {
            Ok(file) => break (copy, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => number += 1,
            Err(error) => return Err(io(error)),
        }
    };
    file.write_all(content).map_err(io)?;
    drop(file);
    platform.trash(&copy).map_err(|error| {
        let _ = std::fs::remove_file(&copy);
        no_trash(&error)
    })
}

fn no_trash(error: &fm_platform::PlatformError) -> ApplicationError {
    Rejection::new(
        reason::GIT_NO_TRASH,
        format!("nothing was discarded: the trash could not be used ({error})"),
    )
    .with("detail", error)
    .into()
}

/// The discarder's own copy of what a file or link held, so that a restore that fails can be
/// undone even where the trash cannot say where it put it (Windows).
enum Backup {
    File(tempfile::TempPath),
    Link(PathBuf),
}

impl Backup {
    fn of(path: &Path) -> std::io::Result<Self> {
        if std::fs::symlink_metadata(path)?.is_symlink() {
            return std::fs::read_link(path).map(Self::Link);
        }
        let copy = tempfile::NamedTempFile::new()?.into_temp_path();
        std::fs::copy(path, &copy)?;
        Ok(Self::File(copy))
    }

    /// Puts the content back at `path`, which must be free.
    fn put_back(&self, path: &Path) -> std::io::Result<()> {
        match self {
            Self::File(copy) => std::fs::copy(copy, path).map(drop),
            #[cfg(unix)]
            Self::Link(target) => std::os::unix::fs::symlink(target, path),
            #[cfg(windows)]
            Self::Link(target) => std::os::windows::fs::symlink_file(target, path),
        }
    }
}

/// Restores a file from `HEAD`. What it held goes to the trash first, so it can be put back; when
/// that is not possible nothing is changed.
pub(crate) async fn discard(
    platform: Arc<dyn PlatformAdapter>,
    location: Location,
) -> Result<(), ApplicationError> {
    let path = native_path(&location)?;
    blocking(move || {
        let plan = fm_vcs_status::discard_plan(&path).map_err(map_error)?;
        if let Some(content) = &plan.staged_version {
            trash_staged_version(platform.as_ref(), &path, content)?;
        }
        let backup = plan
            .exists
            .then(|| Backup::of(&path))
            .transpose()
            .map_err(|error| map_error(GitFileError::Io(error)))?;
        let trashed = if plan.exists {
            platform
                .trash_with_restore_location(&path)
                .map_err(|error| no_trash(&error))?
        } else {
            None
        };
        fm_vcs_status::restore_from_head(&path).map_err(|error| {
            let Some(backup) = &backup else {
                return map_error(error);
            };
            let free = std::fs::symlink_metadata(&path).is_err();
            let put_back = free
                && (trashed
                    .as_ref()
                    .is_some_and(|trashed| platform.restore_from_trash(trashed, &path).is_ok())
                    || backup.put_back(&path).is_ok());
            let outcome = if put_back {
                "the file was put back as it was"
            } else {
                "what the file held is in the trash"
            };
            map_error(GitFileError::Failed(format!("{error}; {outcome}")))
        })
    })
    .await
}

/// What the next commit of the working tree would contain.
pub(crate) async fn staged(location: Location) -> Result<GitStagedResponseDto, ApplicationError> {
    let mut path = native_path(&location)?;
    blocking(move || {
        if !path.is_dir() {
            path.pop();
        }
        let changes = fm_vcs_status::staged_changes(&path).map_err(map_error)?;
        Ok(GitStagedResponseDto {
            root: location_of(&changes.root)?.into(),
            branch: changes.branch,
            files: changes
                .files
                .into_iter()
                .map(|file| GitStagedFileDto {
                    path: file.path,
                    kind: match file.kind {
                        StagedKind::Added => GitStagedKindDto::Added,
                        StagedKind::Modified => GitStagedKindDto::Modified,
                        StagedKind::Deleted => GitStagedKindDto::Deleted,
                        StagedKind::Renamed => GitStagedKindDto::Renamed,
                    },
                })
                .collect(),
            head_message: changes.head_message,
        })
    })
    .await
}

/// Plans a commit of what is staged in the working tree of the single source folder.
pub(crate) fn plan_git_commit(
    providers: &ProviderRegistry,
    request: &StartOperationRequestDto,
) -> Result<Arc<dyn OperationExecutor>, ApplicationError> {
    let ([source], Some(commit)) = (request.sources.as_slice(), &request.git_commit) else {
        return Err(ApplicationError::InvalidRequest(
            "a git commit needs exactly one folder and a message".into(),
        ));
    };
    let location: Location = source.clone().into();
    if location.provider_id.as_str() != "local" {
        return Err(VfsError::UnsupportedCapability {
            capability: fm_vfs::ProviderCapabilities::WRITE,
        }
        .into());
    }
    providers.resolve(&location)?;
    let path = native_path(&location)?;
    if fm_vcs_status::repository_dirs(&path).is_none() {
        return Err(map_error(GitFileError::NotARepository));
    }
    if commit.message.trim().is_empty() {
        return Err(map_error(GitFileError::EmptyMessage));
    }
    Ok(Arc::new(GitCommitExecutor {
        location,
        path,
        message: commit.message.clone(),
        amend: commit.amend,
    }))
}

struct GitCommitExecutor {
    location: Location,
    path: PathBuf,
    message: String,
    amend: bool,
}

#[async_trait]
impl OperationExecutor for GitCommitExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        Ok(OperationPlan::new(vec![PlanItem::new(
            entry_of(&self.location),
            0,
        )]))
    }

    async fn execute(
        &self,
        _operation: &Operation,
        _item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        _progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let (path, message, amend) = (self.path.clone(), self.message.clone(), self.amend);
        let token = cancellation.clone();
        let result = tokio::task::spawn_blocking(move || {
            fm_vcs_status::commit(&path, &message, amend, &|| token.is_cancelled())
        })
        .await
        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        match result {
            // The scheduler records the cancellation itself.
            Ok(()) | Err(GitFileError::Cancelled) => Ok(ExecutionOutcome::Completed),
            Err(error) => {
                let detail = error.to_string();
                Err(ExecutionError::from(
                    CodedFailure::new(failure::GIT_COMMIT_FAILED, detail.clone())
                        .with_param("detail", detail),
                ))
            }
        }
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "git_files_tests.rs"]
mod tests;
