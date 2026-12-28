//! Git actions on files (task 0526), against temporary repositories and a fake trash.

use std::sync::Mutex;

use fm_platform::{PlatformCapabilities, PlatformError};

use super::*;

/// Moves trashed entries into a folder of its own, or has no trash at all.
struct FakeTrash {
    bin: Option<tempfile::TempDir>,
    trashed: Mutex<Vec<(PathBuf, PathBuf)>>,
}

impl FakeTrash {
    fn new(available: bool) -> Arc<Self> {
        Arc::new(Self {
            bin: available.then(|| tempfile::tempdir().expect("tempdir")),
            trashed: Mutex::default(),
        })
    }

    /// Content of every trashed entry with its original file name.
    fn contents(&self) -> Vec<(String, String)> {
        let trashed = self.trashed.lock().expect("lock");
        trashed
            .iter()
            .map(|(original, kept)| {
                (
                    original
                        .file_name()
                        .expect("name")
                        .to_string_lossy()
                        .into_owned(),
                    std::fs::read_to_string(kept).expect("read"),
                )
            })
            .collect()
    }
}

impl PlatformAdapter for FakeTrash {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities::TRASH
    }

    fn trash_with_restore_location(&self, path: &Path) -> Result<Option<PathBuf>, PlatformError> {
        let Some(bin) = &self.bin else {
            return Err(PlatformError::Unsupported {
                capability: PlatformCapabilities::TRASH,
            });
        };
        let mut trashed = self.trashed.lock().expect("lock");
        let kept = bin.path().join(trashed.len().to_string());
        std::fs::copy(path, &kept).expect("copy");
        std::fs::remove_file(path).expect("remove");
        trashed.push((path.to_path_buf(), kept.clone()));
        Ok(Some(kept))
    }

    fn trash(&self, path: &Path) -> Result<(), PlatformError> {
        self.trash_with_restore_location(path).map(|_| ())
    }
}

/// A repository holding the committed `a.txt = "committed"`.
fn repository() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().to_path_buf();
    let repo = git2::Repository::init(&root).expect("init");
    let mut config = repo.config().expect("config");
    for (key, value) in [
        ("user.name", "T"),
        ("user.email", "t@example.com"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
    ] {
        config.set_str(key, value).expect("config");
    }
    let hooks = root.join(".git").join("hooks");
    config
        .set_str("core.hooksPath", hooks.to_str().expect("utf8"))
        .expect("hooks");
    std::fs::write(root.join("a.txt"), "committed").expect("write");
    fm_vcs_status::stage(&[root.join("a.txt")]).expect("stage");
    fm_vcs_status::commit(&root, "one", false, &|| false).expect("commit");
    (dir, root)
}

fn local(path: &Path) -> Location {
    Location::from_native_path(path).expect("location")
}

fn content_of(side: &GitDiffSideDto) -> String {
    let location: Location = side.location.clone().into();
    std::fs::read_to_string(location.to_native_path().expect("path")).expect("read")
}

fn reason_of(error: ApplicationError) -> String {
    match error {
        ApplicationError::Rejected(rejection) => rejection.reason,
        other => panic!("expected a rejection, got {other:?}"),
    }
}

#[tokio::test]
async fn compare_with_head_puts_the_committed_version_on_the_left() {
    let (_dir, root) = repository();
    std::fs::write(root.join("a.txt"), "edited").expect("write");
    let response = file_diff(GitFileDiffRequestDto {
        location: local(&root.join("a.txt")).into(),
        commit: None,
    })
    .await
    .expect("sides");
    assert_eq!(response.left.name, "HEAD: a.txt");
    assert_eq!(content_of(&response.left), "committed");
    assert_eq!(content_of(&response.right), "edited");
    assert_eq!(response.right.location, local(&root.join("a.txt")).into());
}

#[tokio::test]
async fn a_linked_copies_folder_is_refused() {
    #[cfg(unix)]
    {
        let (_dir, root) = repository();
        let elsewhere = tempfile::tempdir().expect("tempdir");
        std::os::unix::fs::symlink(elsewhere.path(), root.join(".git").join(COPIES_FOLDER))
            .expect("link");
        std::fs::write(root.join("a.txt"), "edited").expect("write");
        let result = file_diff(GitFileDiffRequestDto {
            location: local(&root.join("a.txt")).into(),
            commit: None,
        })
        .await;
        assert!(result.is_err());
        assert_eq!(
            std::fs::read_dir(elsewhere.path()).expect("read").count(),
            0
        );
    }
}

#[tokio::test]
async fn a_discarded_change_is_in_the_trash_and_can_be_put_back() {
    let (_dir, root) = repository();
    let path = root.join("a.txt");
    std::fs::write(&path, "my edit").expect("write");
    let platform = FakeTrash::new(true);
    discard(platform.clone(), local(&path))
        .await
        .expect("discard");
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "committed");
    assert_eq!(
        platform.contents(),
        [("a.txt".to_owned(), "my edit".to_owned())]
    );
}

#[tokio::test]
async fn a_staged_version_that_differs_is_kept_too() {
    let (_dir, root) = repository();
    let path = root.join("a.txt");
    std::fs::write(&path, "staged").expect("write");
    set_staged(vec![local(&path)], true).await.expect("stage");
    std::fs::write(&path, "edited").expect("write");
    let platform = FakeTrash::new(true);
    discard(platform.clone(), local(&path))
        .await
        .expect("discard");
    assert_eq!(
        platform.contents(),
        [
            ("a (staged).txt".to_owned(), "staged".to_owned()),
            ("a.txt".to_owned(), "edited".to_owned())
        ]
    );
    assert!(!root.join("a (staged).txt").exists());
}

#[tokio::test]
async fn without_a_trash_nothing_is_discarded() {
    let (_dir, root) = repository();
    let path = root.join("a.txt");
    std::fs::write(&path, "my edit").expect("write");
    let error = discard(FakeTrash::new(false), local(&path))
        .await
        .expect_err("refused");
    assert_eq!(reason_of(error), reason::GIT_NO_TRASH);
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "my edit");
}

#[tokio::test]
async fn staged_lists_what_the_next_commit_contains() {
    let (_dir, root) = repository();
    std::fs::write(root.join("b.txt"), "new").expect("write");
    set_staged(vec![local(&root.join("b.txt"))], true)
        .await
        .expect("stage");
    let response = staged(local(&root.join("b.txt"))).await.expect("staged");
    assert_eq!(
        response.files,
        [GitStagedFileDto {
            path: "b.txt".to_owned(),
            kind: GitStagedKindDto::Added
        }]
    );
    assert_eq!(response.head_message.as_deref(), Some("one"));
}

#[tokio::test]
async fn a_remote_location_has_no_git_actions() {
    let location = Location::new(
        fm_domain::ProviderId::new("sftp"),
        "sftp://host/repo/a.txt".to_owned(),
    );
    let error = set_staged(vec![location], true).await.expect_err("refused");
    assert_eq!(reason_of(error), reason::NOT_A_GIT_REPOSITORY);
}

/// A trash as on Windows (no restore location) while something else takes the index lock.
struct BlindTrash {
    lock: PathBuf,
}

impl PlatformAdapter for BlindTrash {
    fn capabilities(&self) -> PlatformCapabilities {
        PlatformCapabilities::TRASH
    }

    fn trash_with_restore_location(&self, path: &Path) -> Result<Option<PathBuf>, PlatformError> {
        std::fs::remove_file(path).expect("remove");
        std::fs::write(&self.lock, "").expect("lock");
        Ok(None)
    }

    fn trash(&self, path: &Path) -> Result<(), PlatformError> {
        self.trash_with_restore_location(path).map(|_| ())
    }
}

#[tokio::test]
async fn a_failed_restore_puts_the_file_back_without_the_trash() {
    let (_dir, root) = repository();
    let path = root.join("a.txt");
    std::fs::write(&path, "my edit").expect("write");
    let lock = root.join(".git").join("index.lock");
    let error = discard(Arc::new(BlindTrash { lock }), local(&path))
        .await
        .expect_err("the restore fails");
    assert_eq!(reason_of(error), reason::GIT_FAILED);
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "my edit");
}
