//! Actions on single files of a working tree (task 0526): what is staged, the committed version of
//! a file, and staging, unstaging, restoring and committing.
//!
//! Everything that only reads goes through libgit2, which never runs a program named by the
//! repository. Writing goes through the `git` executable, so filters such as Git LFS and, on
//! commit, hooks behave as they do in a terminal; see the `command` module for what is switched
//! off.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::command::{self, Repository};

/// Largest committed version that is read for a comparison.
const MAX_BLOB_BYTES: usize = 256 * 1024 * 1024;
/// Paths given to one `git` process, well within every platform's command line limit.
const PATHS_PER_COMMAND: usize = 100;

/// Why a git action on a file was not carried out.
#[derive(Debug, Error)]
pub enum GitFileError {
    /// There is no git working tree here.
    #[error("not inside a git working tree")]
    NotARepository,
    /// The path is not a file of the working tree, or belongs to git's own directory.
    #[error("not a file of the git working tree")]
    OutsideRepository,
    /// A folder or submodule where a single file is needed.
    #[error("not a file")]
    NotAFile,
    /// The file has no committed version.
    #[error("the file has no committed version")]
    NotInHead,
    /// The file is the same as its committed version.
    #[error("the file has no changes")]
    Unchanged,
    /// A commit needs a message.
    #[error("the commit message is empty")]
    EmptyMessage,
    /// The paths belong to more than one working tree.
    #[error("the files belong to different repositories")]
    MixedRepositories,
    /// The repository's own config names a program that the person's config does not.
    #[error("the repository's own settings can make git run a program ({0}); use a terminal")]
    UntrustedFilter(String),
    /// The committed version is too large to compare.
    #[error("the committed version is too large to compare")]
    TooLarge,
    /// Another git process holds the index; nothing was changed.
    #[error("git's index is locked ({0}); nothing was changed")]
    IndexLocked(String),
    /// The action was cancelled.
    #[error("cancelled")]
    Cancelled,
    /// `git` refused; its own words.
    #[error("git: {0}")]
    Failed(String),
    /// `git` or a file could not be used.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// libgit2 failed.
    #[error("git: {0}")]
    Git(#[from] git2::Error),
}

/// How a staged file differs from the last commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StagedKind {
    /// New in the index.
    Added,
    /// Changed.
    Modified,
    /// Removed.
    Deleted,
    /// Moved from another path.
    Renamed,
}

/// One file that the next commit would contain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedFile {
    /// Path relative to the repository root, with `/` separators.
    pub path: String,
    /// What happened to it.
    pub kind: StagedKind,
}

/// What the next commit of a working tree would contain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedChanges {
    /// The repository root.
    pub root: PathBuf,
    /// The checked-out branch; `None` on a detached head.
    pub branch: Option<String>,
    /// Staged files, sorted by path.
    pub files: Vec<StagedFile>,
    /// The last commit's message, to start an amend from; `None` before the first commit.
    pub head_message: Option<String>,
}

/// What restoring a file would lose, so that it can be backed up first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscardPlan {
    /// Whether there is something in the worktree (a file or a link).
    pub exists: bool,
    /// Content that is only in the index: neither the committed nor the current one.
    pub staged_version: Option<Vec<u8>>,
}

/// The two sides of a file in one commit; a side that does not have the file is `None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitContents {
    /// Content in the commit's first parent.
    pub before: Option<Vec<u8>>,
    /// Content in the commit.
    pub after: Option<Vec<u8>>,
}

struct Located {
    repo: git2::Repository,
    workdir: PathBuf,
    relative: PathBuf,
}

fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    dunce::canonicalize(path)
}

fn discover(directory: &Path) -> Result<(git2::Repository, PathBuf), GitFileError> {
    let repo = git2::Repository::discover(directory).map_err(|_| GitFileError::NotARepository)?;
    let workdir = canonical(repo.workdir().ok_or(GitFileError::NotARepository)?)?;
    Ok((repo, workdir))
}

/// `path` without a trailing separator, which would make a link stand for what it names.
fn plain(path: &Path) -> PathBuf {
    path.components().collect()
}

/// Whether the repository around `directory` records it as a submodule.
fn is_submodule(directory: &Path) -> bool {
    let Some(Ok((repo, workdir))) = directory.parent().map(discover) else {
        return false;
    };
    let Ok(relative) = directory.strip_prefix(&workdir) else {
        return false;
    };
    let indexed = repo
        .index()
        .ok()
        .and_then(|index| index.get_path(relative, 0))
        .is_some_and(|entry| entry.mode == command::GITLINK_MODE);
    indexed
        || head_commit(&repo)
            .and_then(|commit| commit.tree().ok())
            .and_then(|tree| tree.get_path(relative).ok())
            .is_some_and(|entry| entry.kind() == Some(git2::ObjectType::Commit))
}

/// What an action on one selected entry acts on.
enum Entry {
    /// A whole working tree: its root folder, unless it is a submodule of the one around it.
    Root(git2::Repository, PathBuf),
    /// One entry of a working tree. A link is such an entry, whatever it names.
    Inside(Located),
}

impl Entry {
    fn of(path: &Path) -> Result<Self, GitFileError> {
        let path = plain(path);
        if std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir()) {
            let directory = canonical(&path)?;
            let (repo, workdir) = discover(&directory)?;
            if workdir == directory && !is_submodule(&directory) {
                return Ok(Self::Root(repo, workdir));
            }
        }
        locate(&path).map(Self::Inside)
    }

    fn repo(&self) -> &git2::Repository {
        match self {
            Self::Root(repo, _) => repo,
            Self::Inside(located) => &located.repo,
        }
    }
}

/// The git directory of the repository an action on `path` acts in.
#[must_use]
pub fn git_dir(path: &Path) -> Option<PathBuf> {
    let entry = Entry::of(path).ok()?;
    canonical(entry.repo().path()).ok()
}

/// The closest folder above `path` that exists.
fn existing_ancestor(path: &Path) -> Option<&Path> {
    path.ancestors().skip(1).find(|ancestor| ancestor.is_dir())
}

/// The working tree that owns `path`. Folders on the way are resolved, the last component is not,
/// so a link is acted on itself and nothing outside the working tree is reached through one.
fn locate(path: &Path) -> Result<Located, GitFileError> {
    let path = &plain(path);
    let name = path.file_name().ok_or(GitFileError::OutsideRepository)?;
    let parent = existing_ancestor(path).ok_or(GitFileError::NotARepository)?;
    let missing = path
        .parent()
        .and_then(|full| full.strip_prefix(parent).ok())
        .ok_or(GitFileError::OutsideRepository)?;
    let parent = canonical(parent)?;
    let (repo, workdir) = discover(&parent)?;
    let relative = parent
        .strip_prefix(&workdir)
        .map_err(|_| GitFileError::OutsideRepository)?
        .join(missing)
        .join(name);
    if relative
        .components()
        .any(|part| part.as_os_str().eq_ignore_ascii_case(OsStr::new(".git")))
    {
        return Err(GitFileError::OutsideRepository);
    }
    Ok(Located {
        repo,
        workdir,
        relative,
    })
}

impl Located {
    fn repository(&self) -> Repository {
        Repository {
            workdir: self.workdir.clone(),
            git_dir: self.repo.path().to_path_buf(),
        }
    }
}

/// `path` with `/` separators, as git writes it.
pub(crate) fn git_path(path: &Path) -> String {
    path.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// The object stores that `objects` borrows from, directly or through another one. An entry git
/// would unquote is not read; the root of the disk stands for it, so a host that limits folders
/// refuses.
fn alternate_stores(objects: &Path) -> Vec<PathBuf> {
    let mut stores = vec![objects.to_path_buf()];
    let mut unread = None;
    let mut next = 0;
    while let Some(store) = stores.get(next).cloned() {
        next += 1;
        let Ok(list) = std::fs::read(store.join("info").join("alternates")) else {
            continue;
        };
        for line in String::from_utf8_lossy(&list).lines() {
            if line.starts_with('"') {
                unread = objects.ancestors().last().map(Path::to_path_buf);
            } else if !line.is_empty() && !line.starts_with('#') {
                let other = store.join(line);
                let other = canonical(&other).unwrap_or(other);
                if !stores.contains(&other) {
                    stores.push(other);
                }
            }
        }
    }
    stores.extend(unread);
    stores
}

/// Every directory that actions on `path` read from or write to: per repository the working
/// tree, its git directory (which a `.git` file can put elsewhere), the shared git directory, the
/// object store and its alternates. A host that limits folders must allow all of them.
///
/// Both the repository holding the entry itself and the one holding what a link or folder stands
/// for are reported, as actions on entries use the first and actions on folders the second.
#[must_use]
pub fn repository_dirs(path: &Path) -> Option<Vec<PathBuf>> {
    let mut repositories = Vec::new();
    if let Ok(entry) = Entry::of(path) {
        match entry {
            Entry::Root(repo, workdir) => repositories.push((repo, workdir)),
            Entry::Inside(located) => repositories.push((located.repo, located.workdir)),
        }
    }
    let resolved = canonical(path).unwrap_or_else(|_| path.to_path_buf());
    let folder = if resolved.is_dir() {
        Some(resolved.as_path())
    } else {
        existing_ancestor(&resolved)
    };
    repositories.extend(folder.and_then(|folder| discover(folder).ok()));
    let resolve = |dir: &Path| canonical(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut dirs: Vec<PathBuf> = Vec::new();
    for (repo, workdir) in repositories {
        let objects = resolve(&repo.commondir().join("objects"));
        let mut found = vec![workdir, resolve(repo.path()), resolve(repo.commondir())];
        found.extend(alternate_stores(&objects));
        for dir in found {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    (!dirs.is_empty()).then_some(dirs)
}

fn blob_of(
    repo: &git2::Repository,
    tree: &git2::Tree<'_>,
    path: &Path,
) -> Result<Option<Vec<u8>>, GitFileError> {
    let entry = match tree.get_path(path) {
        Ok(entry) => entry,
        Err(error) if error.code() == git2::ErrorCode::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if entry.kind() != Some(git2::ObjectType::Blob) {
        return Err(GitFileError::NotAFile);
    }
    let blob = repo.find_blob(entry.id())?;
    if blob.size() > MAX_BLOB_BYTES {
        return Err(GitFileError::TooLarge);
    }
    Ok(Some(blob.content().to_vec()))
}

fn head_commit(repo: &git2::Repository) -> Option<git2::Commit<'_>> {
    repo.head().ok()?.peel_to_commit().ok()
}

/// The content of `path` in the last commit, unfiltered.
///
/// # Errors
/// [`GitFileError::NotInHead`] when the file was never committed.
pub fn head_content(path: &Path) -> Result<Vec<u8>, GitFileError> {
    let located = locate(path)?;
    let tree = head_commit(&located.repo)
        .ok_or(GitFileError::NotInHead)?
        .tree()?;
    blob_of(&located.repo, &tree, &located.relative)?.ok_or(GitFileError::NotInHead)
}

/// A repository-relative path from a client: plain names only.
fn relative_path(text: &str) -> Result<&Path, GitFileError> {
    let path = Path::new(text);
    let plain = path
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)));
    if text.is_empty() || !plain {
        return Err(GitFileError::OutsideRepository);
    }
    Ok(path)
}

/// The content of a file before and after the commit `commit_id`, in the repository that owns
/// `path`. `file` is its repository-relative path in that commit and `previous` the one before,
/// when the commit renamed it.
///
/// # Errors
/// An unknown commit, or a path that is not a plain relative file path.
pub fn commit_contents(
    path: &Path,
    commit_id: &str,
    file: &str,
    previous: Option<&str>,
) -> Result<CommitContents, GitFileError> {
    let located = locate(path)?;
    let file = relative_path(file)?;
    let previous = previous.map(relative_path).transpose()?.unwrap_or(file);
    let repo = &located.repo;
    let commit = repo.find_commit(git2::Oid::from_str(commit_id)?)?;
    let after = blob_of(repo, &commit.tree()?, file)?;
    let before = match commit.parent(0) {
        Ok(parent) => blob_of(repo, &parent.tree()?, previous)?,
        Err(_) => None,
    };
    Ok(CommitContents { before, after })
}

/// What the next commit of the working tree that owns `directory` would contain.
///
/// # Errors
/// Outside a working tree, or an index libgit2 cannot read.
pub fn staged_changes(directory: &Path) -> Result<StagedChanges, GitFileError> {
    let (repo, root) = discover(directory)?;
    let head = head_commit(&repo);
    let tree = head.as_ref().map(git2::Commit::tree).transpose()?;
    let mut diff = repo.diff_tree_to_index(tree.as_ref(), None, None)?;
    diff.find_similar(Some(git2::DiffFindOptions::new().renames(true)))?;
    let mut files: Vec<StagedFile> = diff
        .deltas()
        .filter_map(|delta| {
            let kind = match delta.status() {
                git2::Delta::Added => StagedKind::Added,
                git2::Delta::Deleted => StagedKind::Deleted,
                git2::Delta::Renamed => StagedKind::Renamed,
                _ => StagedKind::Modified,
            };
            let file = delta
                .new_file()
                .path()
                .or_else(|| delta.old_file().path())?;
            Some(StagedFile {
                path: git_path(file),
                kind,
            })
        })
        .collect();
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let branch = repo
        .find_reference("HEAD")
        .ok()
        .and_then(|head| head.symbolic_target().ok().flatten().map(str::to_owned))
        .map(|name| name.trim_start_matches("refs/heads/").to_owned());
    let head_message =
        head.and_then(|commit| commit.message().ok().map(|text| text.trim_end().to_owned()));
    Ok(StagedChanges {
        root,
        branch,
        files,
        head_message,
    })
}

/// git would replace a linked folder on the way by a real one; refusing is clearer.
fn refuse_linked_folders(located: &Located) -> Result<(), GitFileError> {
    let mut folder = located.workdir.clone();
    for part in located
        .relative
        .parent()
        .into_iter()
        .flat_map(Path::components)
    {
        folder.push(part);
        if std::fs::symlink_metadata(&folder).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err(GitFileError::OutsideRepository);
        }
    }
    Ok(())
}

/// Checks that `path` can be restored and says what that would lose. Everything
/// [`restore_from_head`] refuses is refused here too, before the caller moves anything away.
///
/// # Errors
/// [`GitFileError::NotInHead`], [`GitFileError::Unchanged`], or a path that is not a file of a
/// working tree.
pub fn discard_plan(path: &Path) -> Result<DiscardPlan, GitFileError> {
    let located = locate(path)?;
    refuse_linked_folders(&located)?;
    command::refuse_untrusted_settings(&located.repository())?;
    let repo = &located.repo;
    // Checked here, before the caller moves anything away.
    let lock = repo.path().join("index.lock");
    if lock.exists() {
        return Err(GitFileError::IndexLocked(lock.display().to_string()));
    }
    let full = located.workdir.join(&located.relative);
    let metadata = std::fs::symlink_metadata(&full).ok();
    if metadata.as_ref().is_some_and(std::fs::Metadata::is_dir) {
        return Err(GitFileError::NotAFile);
    }
    let tree = head_commit(repo).ok_or(GitFileError::NotInHead)?.tree()?;
    let committed = tree
        .get_path(&located.relative)
        .map_err(|_| GitFileError::NotInHead)?;
    if committed.kind() != Some(git2::ObjectType::Blob) {
        return Err(GitFileError::NotAFile);
    }
    if metadata.is_some() && repo.status_file(&located.relative)?.is_empty() {
        return Err(GitFileError::Unchanged);
    }
    let current = metadata
        .as_ref()
        .filter(|metadata| metadata.is_file())
        .and_then(|_| git2::Oid::hash_file(git2::ObjectType::Blob, &full).ok());
    let staged_version = repo
        .index()?
        .get_path(&located.relative, 0)
        .map(|entry| entry.id)
        .filter(|id| *id != committed.id() && Some(*id) != current)
        .and_then(|id| repo.find_blob(id).ok())
        .map(|blob| blob.content().to_vec());
    Ok(DiscardPlan {
        exists: metadata.is_some(),
        staged_version,
    })
}

/// The repository that owns `path` and the path inside it; a repository root stands for all of it.
fn target(path: &Path) -> Result<(Repository, String, bool), GitFileError> {
    let entry = Entry::of(path)?;
    let unborn = head_commit(entry.repo()).is_none();
    Ok(match entry {
        Entry::Root(repo, workdir) => {
            let git_dir = repo.path().to_path_buf();
            (Repository { workdir, git_dir }, ".".to_owned(), unborn)
        }
        Entry::Inside(located) => (located.repository(), git_path(&located.relative), unborn),
    })
}

/// The old paths of the staged renames whose new path is one of `paths` or inside one.
fn rename_sources(repository: &Repository, paths: &[String]) -> Result<Vec<String>, GitFileError> {
    let repo = git2::Repository::open(&repository.git_dir)?;
    let Some(tree) = head_commit(&repo).map(|commit| commit.tree()).transpose()? else {
        return Ok(Vec::new());
    };
    let mut diff = repo.diff_tree_to_index(Some(&tree), None, None)?;
    diff.find_similar(Some(git2::DiffFindOptions::new().renames(true)))?;
    let selected = |file: &str| {
        paths.iter().any(|path| {
            path == "."
                || file
                    .strip_prefix(path.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    };
    Ok(diff
        .deltas()
        .filter(|delta| delta.status() == git2::Delta::Renamed)
        .filter_map(|delta| {
            let new = git_path(delta.new_file().path()?);
            let old = git_path(delta.old_file().path()?);
            (selected(&new) && !selected(&old)).then_some(old)
        })
        .collect())
}

/// Runs `git arguments -- paths` for the one repository that owns all of `paths`.
fn on_paths(
    paths: &[PathBuf],
    with_rename_sources: bool,
    arguments: impl Fn(bool) -> &'static [&'static str],
) -> Result<(), GitFileError> {
    let mut found: Option<(Repository, bool)> = None;
    let mut relative = Vec::with_capacity(paths.len());
    for path in paths {
        let (repository, file, unborn) = target(path)?;
        match &found {
            Some((first, _)) if *first != repository => {
                return Err(GitFileError::MixedRepositories);
            }
            Some(_) => {}
            None => found = Some((repository, unborn)),
        }
        relative.push(file);
    }
    let (repository, unborn) = found.ok_or(GitFileError::NotARepository)?;
    command::refuse_untrusted_settings(&repository)?;
    if with_rename_sources {
        let sources = rename_sources(&repository, &relative)?;
        relative.extend(sources);
    }
    for chunk in relative.chunks(PATHS_PER_COMMAND) {
        command::run_quiet(&repository, arguments(unborn), chunk)?;
    }
    Ok(())
}

/// Stages `paths`, removals included.
///
/// # Errors
/// A path outside a working tree, an untrusted setting, or `git` refusing.
pub fn stage(paths: &[PathBuf]) -> Result<(), GitFileError> {
    on_paths(paths, false, |_| &["add", "-A"])
}

/// Takes `paths` out of the index again; the worktree is not touched.
///
/// # Errors
/// As [`stage`].
pub fn unstage(paths: &[PathBuf]) -> Result<(), GitFileError> {
    on_paths(paths, true, |unborn| {
        if unborn {
            &["rm", "--cached", "-r", "-q", "--ignore-unmatch"]
        } else {
            &["reset", "-q", "HEAD"]
        }
    })
}

/// Puts the committed version of `path` back in the worktree and the index. The caller backs up
/// the current content first; see [`discard_plan`].
///
/// # Errors
/// As [`stage`], and `git` refusing.
pub fn restore_from_head(path: &Path) -> Result<(), GitFileError> {
    let located = locate(path)?;
    refuse_linked_folders(&located)?;
    on_paths(&[path.to_path_buf()], false, |_| {
        &["checkout", "-q", "HEAD"]
    })
}

/// Commits what is staged in the working tree that owns `directory`, running its hooks.
///
/// # Errors
/// An empty message, [`GitFileError::Cancelled`] once `is_cancelled` says so, or `git` or a hook
/// refusing.
pub fn commit(
    directory: &Path,
    message: &str,
    amend: bool,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<(), GitFileError> {
    if message.trim().is_empty() {
        return Err(GitFileError::EmptyMessage);
    }
    let (repo, workdir) = discover(directory)?;
    let repository = Repository {
        workdir,
        git_dir: repo.path().to_path_buf(),
    };
    command::commit(&repository, message, amend, is_cancelled)
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
