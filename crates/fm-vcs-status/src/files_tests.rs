//! Tests of the per-file git actions (task 0526), in temporary repositories only.

use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::history::file_history;

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    repo: git2::Repository,
}

impl Fixture {
    /// A repository on `main` that ignores whatever the machine's own git config says about
    /// identity, signing, hooks and line endings.
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dunce::canonicalize(dir.path()).expect("canonical");
        let repo = git2::Repository::init(&root).expect("init");
        repo.set_head("refs/heads/main").expect("main");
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
            .expect("hooks path");
        Self {
            _dir: dir,
            root,
            repo,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn write(&self, name: &str, content: &str) {
        fs::write(self.path(name), content).expect("write");
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).expect("read")
    }

    fn commit(&self, message: &str) {
        stage(std::slice::from_ref(&self.root)).expect("stage all");
        commit(&self.root, message, false, &|| false).expect("commit");
    }

    fn head_message(&self) -> String {
        let head = self.repo.head().expect("head").peel_to_commit().expect("c");
        head.message().expect("message").trim_end().to_owned()
    }

    fn status(&self, name: &str) -> git2::Status {
        let mut index = self.repo.index().expect("index");
        index.read(true).expect("reload");
        self.repo.status_file(Path::new(name)).expect("status")
    }

    fn set_config(&self, key: &str, value: &str) {
        self.repo
            .config()
            .expect("config")
            .set_str(key, value)
            .expect("set");
    }

    #[cfg(unix)]
    fn hook(&self, name: &str, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let path = self.root.join(".git").join("hooks").join(name);
        fs::create_dir_all(path.parent().expect("parent")).expect("hooks dir");
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect("hook");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
    }
}

fn staged_paths(dir: &Path) -> Vec<(String, StagedKind)> {
    staged_changes(dir)
        .expect("staged")
        .files
        .into_iter()
        .map(|file| (file.path, file.kind))
        .collect()
}

#[test]
fn stages_and_unstages_a_change_and_a_deletion() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.write("b.txt", "1");
    fixture.commit("one");
    fixture.write("a.txt", "2");
    fs::remove_file(fixture.path("b.txt")).expect("remove");

    stage(&[fixture.path("a.txt"), fixture.path("b.txt")]).expect("stage");
    assert_eq!(
        staged_paths(&fixture.root),
        [
            ("a.txt".to_owned(), StagedKind::Modified),
            ("b.txt".to_owned(), StagedKind::Deleted)
        ]
    );

    unstage(&[fixture.path("a.txt")]).expect("unstage");
    assert_eq!(
        staged_paths(&fixture.root),
        [("b.txt".to_owned(), StagedKind::Deleted)]
    );
    assert_eq!(fixture.read("a.txt"), "2");
}

#[test]
fn unstages_before_the_first_commit() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    stage(&[fixture.path("a.txt")]).expect("stage");
    assert_eq!(
        staged_paths(&fixture.root),
        [("a.txt".to_owned(), StagedKind::Added)]
    );
    unstage(&[fixture.path("a.txt")]).expect("unstage");
    assert!(staged_paths(&fixture.root).is_empty());
    assert_eq!(fixture.read("a.txt"), "1");
}

#[test]
fn a_name_is_never_read_as_a_pattern_or_an_option() {
    let fixture = Fixture::new();
    for name in ["-n.txt", "[a].txt", "a.txt"] {
        fixture.write(name, "1");
    }
    stage(&[fixture.path("-n.txt"), fixture.path("[a].txt")]).expect("stage");
    let names: Vec<String> = staged_paths(&fixture.root)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["-n.txt", "[a].txt"]);
}

#[test]
fn commits_what_is_staged_and_amends_it() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.commit("one");
    fixture.write("a.txt", "2");
    fixture.write("new.txt", "new");
    stage(&[fixture.path("a.txt")]).expect("stage");

    commit(&fixture.root, "two\n\n# kept", false, &|| false).expect("commit");
    assert_eq!(fixture.head_message(), "two\n\n# kept");
    assert_eq!(fixture.status("new.txt"), git2::Status::WT_NEW);
    assert_eq!(
        staged_changes(&fixture.root).expect("staged").head_message,
        Some("two\n\n# kept".to_owned())
    );

    commit(&fixture.root, "two, amended", true, &|| false).expect("amend");
    assert_eq!(fixture.head_message(), "two, amended");
    let head = fixture.repo.head().expect("head").peel_to_commit();
    assert_eq!(head.expect("commit").parent_count(), 1);
}

#[test]
fn an_empty_message_or_nothing_staged_does_not_commit() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.commit("one");
    assert!(matches!(
        commit(&fixture.root, "  \n", false, &|| false),
        Err(GitFileError::EmptyMessage)
    ));
    assert!(matches!(
        commit(&fixture.root, "nothing", false, &|| false),
        Err(GitFileError::Failed(_))
    ));
    assert_eq!(fixture.head_message(), "one");
}

#[cfg(unix)]
#[test]
fn hooks_run_on_commit_and_on_nothing_else() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.commit("one");
    for name in ["post-index-change", "post-checkout"] {
        fixture.hook(name, &format!("touch ran-{name}"));
    }
    fixture.write("a.txt", "2");
    stage(&[fixture.path("a.txt")]).expect("stage");
    unstage(&[fixture.path("a.txt")]).expect("unstage");
    restore_from_head(&fixture.path("a.txt")).expect("restore");
    assert!(!fixture.path("ran-post-index-change").exists());
    assert!(!fixture.path("ran-post-checkout").exists());

    fixture.write("a.txt", "3");
    stage(&[fixture.path("a.txt")]).expect("stage");
    fixture.hook("pre-commit", "echo refused by hook >&2; exit 1");
    let error = commit(&fixture.root, "two", false, &|| false).expect_err("hook");
    assert!(matches!(&error, GitFileError::Failed(text) if text.contains("refused by hook")));
    assert_eq!(fixture.head_message(), "one");
}

#[cfg(unix)]
#[test]
fn cancelling_a_commit_stops_its_hook() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    stage(&[fixture.path("a.txt")]).expect("stage");
    fixture.hook("pre-commit", "touch started; sleep 30; touch finished");
    let started = std::time::Instant::now();
    let marker = fixture.path("started");
    let error = commit(&fixture.root, "one", false, &|| marker.exists()).expect_err("cancel");
    assert!(matches!(error, GitFileError::Cancelled));
    assert!(started.elapsed() < std::time::Duration::from_secs(15));
    assert!(!fixture.path("finished").exists());
    assert!(!fixture.path(".git/index.lock").exists());
    assert!(fixture.repo.head().is_err(), "nothing was committed");
}

#[cfg(unix)]
#[test]
fn reading_and_staging_never_run_programs_named_by_the_repository() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1\n");
    fixture.write(".gitattributes", "*.txt diff=evil\n");
    fixture.commit("one");
    let marker = fixture.path("ran");
    let script = format!("touch '{}'; false", marker.display());
    for key in ["core.fsmonitor", "diff.external", "diff.evil.textconv"] {
        fixture.set_config(key, &script);
    }
    fixture.write("a.txt", "2\n");

    assert_eq!(head_content(&fixture.path("a.txt")).expect("head"), b"1\n");
    assert_eq!(staged_paths(&fixture.root).len(), 0);
    stage(&[fixture.path("a.txt")]).expect("stage");
    unstage(&[fixture.path("a.txt")]).expect("unstage");
    restore_from_head(&fixture.path("a.txt")).expect("restore");
    assert!(!marker.exists());
}

#[test]
fn a_filter_defined_by_the_repository_is_refused() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.commit("one");
    fixture.write(".gitattributes", "*.txt filter=evil\n");
    fixture.set_config("filter.evil.clean", "definitely-not-run");
    fixture.write("a.txt", "2");
    let path = fixture.path("a.txt");
    for result in [
        stage(std::slice::from_ref(&path)),
        unstage(std::slice::from_ref(&path)),
        restore_from_head(&path),
        discard_plan(&path).map(drop),
    ] {
        assert!(matches!(result, Err(GitFileError::UntrustedFilter(name))
            if name == "filter.evil.clean"));
    }
    assert_eq!(fixture.read("a.txt"), "2");
}

#[test]
fn restores_the_committed_version_in_the_worktree_and_the_index() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "committed");
    fixture.commit("one");
    fixture.write("a.txt", "staged");
    stage(&[fixture.path("a.txt")]).expect("stage");
    fixture.write("a.txt", "edited");

    let plan = discard_plan(&fixture.path("a.txt")).expect("plan");
    assert!(plan.exists);
    assert_eq!(plan.staged_version.as_deref(), Some(b"staged".as_slice()));

    restore_from_head(&fixture.path("a.txt")).expect("restore");
    assert_eq!(fixture.read("a.txt"), "committed");
    assert_eq!(fixture.status("a.txt"), git2::Status::CURRENT);
}

#[test]
fn restores_a_deleted_file_and_refuses_what_has_nothing_to_discard() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.commit("one");
    let path = fixture.path("a.txt");
    assert!(matches!(discard_plan(&path), Err(GitFileError::Unchanged)));
    fixture.write("new.txt", "new");
    assert!(matches!(
        discard_plan(&fixture.path("new.txt")),
        Err(GitFileError::NotInHead)
    ));
    assert!(matches!(
        discard_plan(&fixture.root.join(".git").join("config")),
        Err(GitFileError::OutsideRepository)
    ));
    fs::remove_file(&path).expect("remove");
    let plan = discard_plan(&path).expect("plan");
    assert!(!plan.exists);
    assert_eq!(plan.staged_version, None);
    restore_from_head(&path).expect("restore");
    assert_eq!(fixture.read("a.txt"), "1");
}

#[cfg(unix)]
#[test]
fn symlinks_are_never_followed_out_of_the_repository() {
    let fixture = Fixture::new();
    let outside = tempfile::tempdir().expect("tempdir");
    fs::write(outside.path().join("a.txt"), "outside").expect("write");
    fixture.write("a.txt", "1");
    fs::create_dir(fixture.path("sub")).expect("dir");
    fixture.write("sub/a.txt", "1");
    fixture.commit("one");

    fs::remove_file(fixture.path("a.txt")).expect("remove");
    std::os::unix::fs::symlink(outside.path().join("a.txt"), fixture.path("a.txt")).expect("link");
    restore_from_head(&fixture.path("a.txt")).expect("restore");
    assert_eq!(fixture.read("a.txt"), "1");

    fs::remove_dir_all(fixture.path("sub")).expect("remove");
    std::os::unix::fs::symlink(outside.path(), fixture.path("sub")).expect("link");
    assert!(matches!(
        discard_plan(&fixture.path("sub/a.txt")),
        Err(GitFileError::OutsideRepository | GitFileError::NotARepository)
    ));
    assert!(restore_from_head(&fixture.path("sub/a.txt")).is_err());
    assert!(stage(&[fixture.path("sub/a.txt")]).is_err());
    assert_eq!(
        fs::read_to_string(outside.path().join("a.txt")).expect("read"),
        "outside"
    );
}

#[test]
fn history_follows_a_rename_and_reads_each_side_of_a_commit() {
    let fixture = Fixture::new();
    let text = "one\ntwo\nthree\nfour\nfive\n";
    fixture.write("old.txt", text);
    fixture.commit("add");
    fs::rename(fixture.path("old.txt"), fixture.path("new.txt")).expect("rename");
    fixture.commit("rename");
    fixture.write("new.txt", &format!("{text}six\n"));
    fixture.commit("edit");

    let history = file_history(&fixture.path("new.txt"), 10, 100);
    let summaries: Vec<(&str, &str, Option<&str>)> = history
        .iter()
        .map(|entry| {
            (
                entry.summary.as_str(),
                entry.path.as_str(),
                entry.previous_path.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        summaries,
        [
            ("edit", "new.txt", None),
            ("rename", "new.txt", Some("old.txt")),
            ("add", "old.txt", None)
        ]
    );

    let renamed = &history[1];
    let sides = commit_contents(
        &fixture.path("new.txt"),
        &renamed.commit_id,
        &renamed.path,
        renamed.previous_path.as_deref(),
    )
    .expect("contents");
    assert_eq!(sides.before.as_deref(), Some(text.as_bytes()));
    assert_eq!(sides.after.as_deref(), Some(text.as_bytes()));
    let first = &history[2];
    let sides = commit_contents(
        &fixture.path("new.txt"),
        &first.commit_id,
        &first.path,
        None,
    )
    .expect("contents");
    assert_eq!(sides.before, None);
}

#[test]
fn every_directory_a_repository_reads_from_is_reported() {
    let fixture = Fixture::new();
    let other = tempfile::tempdir().expect("tempdir");
    let other_root = dunce::canonicalize(other.path()).expect("canonical");
    let worktree = other_root.join("linked");
    fixture.write("a.txt", "1");
    fixture.commit("one");
    fixture
        .repo
        .worktree("linked", &worktree, None)
        .expect("worktree");

    let dirs = repository_dirs(&worktree.join("a.txt")).expect("dirs");
    assert!(dirs.contains(&worktree));
    assert!(dirs.iter().any(|dir| dir == &fixture.root.join(".git")));
    assert_eq!(repository_dirs(other.path()), None);
}

/// A checked-out repository at `name`, recorded in `parent` as a gitlink and committed.
fn submodule(parent: &Fixture, name: &str) -> git2::Repository {
    let root = parent.path(name);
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
    fs::write(root.join("inner.txt"), "1").expect("write");
    stage(&[root.join("inner.txt")]).expect("stage inner");
    commit(&root, "inner", false, &|| false).expect("commit inner");
    record(parent, name);
    commit(&parent.root, "with submodule", false, &|| false).expect("commit");
    repo
}

/// Adds the gitlink, as `git submodule add` would leave it.
fn record(parent: &Fixture, name: &str) {
    let status = std::process::Command::new("git")
        .current_dir(&parent.root)
        .args(["add", "--", name])
        .status()
        .expect("git");
    assert!(status.success());
}

fn set(repo: &git2::Repository, key: &str, value: &str) {
    repo.config()
        .expect("config")
        .set_str(key, value)
        .expect("set");
}

fn assert_refused(result: Result<(), GitFileError>, key: &str) {
    assert!(
        matches!(&result, Err(GitFileError::UntrustedFilter(name)) if name == key),
        "{key}: {result:?}"
    );
}

#[test]
fn a_filter_of_a_submodule_at_any_depth_is_refused() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.commit("one");
    let outer = submodule(&fixture, "sm");
    let inner = Fixture {
        _dir: tempfile::tempdir().expect("tempdir"),
        root: fixture.path("sm"),
        repo: outer,
    };
    let deepest = submodule(&inner, "deeper");
    record(&fixture, "sm");
    let marker = fixture.path("ran");
    set(
        &deepest,
        "filter.evil.clean",
        &format!("touch '{}'; cat", marker.display()),
    );
    fs::write(
        deepest.path().join("info").join("attributes"),
        "* filter=evil\n",
    )
    .expect("attributes");
    fs::write(fixture.path("sm/deeper/inner.txt"), "2").expect("write");
    fixture.write("a.txt", "2");

    for path in [
        fixture.root.clone(),
        fixture.path("sm"),
        fixture.path("a.txt"),
    ] {
        assert_refused(stage(std::slice::from_ref(&path)), "filter.evil.clean");
        assert_refused(unstage(std::slice::from_ref(&path)), "filter.evil.clean");
    }
    assert!(!marker.exists());
}

#[test]
fn repository_settings_that_name_programs_are_refused() {
    for key in [
        "lfs.extension.x.clean",
        "lfs.extension.x.smudge",
        "lfs.customtransfer.x.path",
        "lfs.standalonetransferagent",
        "lfs.https://example.com/.standalonetransferagent",
        "lfs.storage",
        "core.sshcommand",
        "core.askpass",
        "credential.helper",
    ] {
        let fixture = Fixture::new();
        fixture.write("a.txt", "1");
        fixture.set_config(key, "definitely-not-run");
        assert_refused(stage(&[fixture.path("a.txt")]), key);
    }
}

#[test]
fn harmless_lfs_settings_are_accepted() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.set_config("lfs.repositoryformatversion", "0");
    fixture.set_config("lfs.https://example.com/info/lfs.access", "basic");
    fixture.write(".lfsconfig", "[lfs]\n\turl = https://example.com/lfs\n");
    stage(&[fixture.path("a.txt")]).expect("stage");
}

#[test]
fn an_lfsconfig_naming_programs_is_refused_wherever_git_lfs_reads_it() {
    let hostile = "[lfs \"extension.x\"]\n\tclean = definitely-not-run\n";
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.write(".lfsconfig", hostile);
    assert_refused(stage(&[fixture.path("a.txt")]), "lfs.extension.x.clean");

    // Committed, then removed from the worktree and the index: git-lfs still reads it.
    fs::remove_file(fixture.path(".lfsconfig")).expect("remove");
    let blob = fixture.repo.blob(hostile.as_bytes()).expect("blob");
    let mut builder = fixture.repo.treebuilder(None).expect("builder");
    builder
        .insert(".lfsconfig", blob, 0o100_644)
        .expect("insert");
    let tree = fixture
        .repo
        .find_tree(builder.write().expect("tree"))
        .expect("tree");
    let signature = git2::Signature::now("T", "t@example.com").expect("signature");
    fixture
        .repo
        .commit(Some("HEAD"), &signature, &signature, "c", &tree, &[])
        .expect("commit");
    assert_refused(stage(&[fixture.path("a.txt")]), "lfs.extension.x.clean");
}

#[test]
fn a_submodule_folder_is_staged_in_the_parent() {
    let fixture = Fixture::new();
    let inner = submodule(&fixture, "sm");
    fs::write(fixture.path("sm/inner.txt"), "2").expect("write");
    stage(&[fixture.path("sm/inner.txt")]).expect("stage inside");
    commit(&fixture.path("sm"), "moved", false, &|| false).expect("commit inside");
    fs::write(fixture.path("sm/new.txt"), "new").expect("write");

    stage(&[fixture.path("sm")]).expect("stage the submodule");
    assert_eq!(
        staged_paths(&fixture.root),
        [("sm".to_owned(), StagedKind::Modified)]
    );
    assert_eq!(
        inner.status_file(Path::new("new.txt")).expect("status"),
        git2::Status::WT_NEW
    );
    unstage(&[fixture.path("sm")]).expect("unstage");
    assert!(staged_paths(&fixture.root).is_empty());
}

#[cfg(unix)]
#[test]
fn a_link_to_a_folder_is_one_entry() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.commit("one");
    let other = Fixture::new();
    other.write("theirs.txt", "1");
    fixture.write("a.txt", "2");
    for (name, target) in [("other", other.root.clone()), ("all", fixture.root.clone())] {
        std::os::unix::fs::symlink(target, fixture.path(name)).expect("link");
    }

    stage(&[fixture.path("other"), fixture.path("all")]).expect("stage");
    assert_eq!(
        staged_paths(&fixture.root),
        [
            ("all".to_owned(), StagedKind::Added),
            ("other".to_owned(), StagedKind::Added)
        ]
    );
    assert!(staged_paths(&other.root).is_empty());
}

#[cfg(unix)]
#[test]
fn the_directories_of_a_link_are_those_of_both_what_holds_it_and_what_it_names() {
    let outer = Fixture::new();
    fs::create_dir(outer.path("allowed")).expect("dir");
    let nested = outer.path("allowed/nested");
    git2::Repository::init(&nested).expect("init");
    fs::write(nested.join("a.txt"), "1").expect("write");
    for (name, target) in [("link", nested.clone()), ("file", nested.join("a.txt"))] {
        let link = outer.path("allowed").join(name);
        std::os::unix::fs::symlink(target, &link).expect("link");
        let dirs = repository_dirs(&link).expect("dirs");
        assert!(dirs.contains(&outer.root), "{name}: the link's repository");
        assert!(dirs.contains(&nested), "{name}: the target's repository");
    }
    assert!(
        !repository_dirs(&nested)
            .expect("dirs")
            .contains(&outer.root)
    );
}

#[test]
fn unstaging_a_renamed_file_leaves_nothing_of_the_rename_staged() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.path("dir")).expect("dir");
    fixture.write("old.txt", "one\ntwo\nthree\n");
    fixture.commit("one");
    fs::rename(fixture.path("old.txt"), fixture.path("dir/new.txt")).expect("rename");
    for selected in ["dir/new.txt", "dir"] {
        stage(std::slice::from_ref(&fixture.root)).expect("stage");
        assert_eq!(
            staged_paths(&fixture.root),
            [("dir/new.txt".to_owned(), StagedKind::Renamed)]
        );
        unstage(&[fixture.path(selected)]).expect("unstage");
        assert!(staged_paths(&fixture.root).is_empty(), "{selected}");
    }
}

#[test]
fn an_index_lock_refuses_a_discard_before_anything_is_moved() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.commit("one");
    fixture.write("a.txt", "2");
    fixture.write(".git/index.lock", "");
    assert!(matches!(
        discard_plan(&fixture.path("a.txt")),
        Err(GitFileError::IndexLocked(_))
    ));
}

/// Git 2.54 runs hooks named in the config, whatever `core.hooksPath` says. Older git ignores the
/// keys; they are refused there too, so this needs no version check.
#[test]
fn hooks_named_by_the_repository_config_are_refused() {
    for event in [
        "post-index-change",
        "post-checkout",
        "reference-transaction",
    ] {
        let fixture = Fixture::new();
        fixture.write("a.txt", "1");
        fixture.commit("one");
        fixture.write("a.txt", "2");
        let marker = fixture.path("ran");
        let script = format!("touch '{}'", git_path_text(&marker));
        fixture.set_config("hook.evil.command", &script);
        fixture.set_config("hook.evil.event", event);
        let path = fixture.path("a.txt");
        for result in [
            stage(std::slice::from_ref(&path)),
            unstage(std::slice::from_ref(&path)),
            discard_plan(&path).map(drop),
            restore_from_head(&path),
        ] {
            assert_refused(result, "hook.evil.command");
        }
        assert!(!marker.exists(), "{event}");
        assert_eq!(fixture.read("a.txt"), "2");
    }
}

#[test]
fn any_hook_setting_of_the_repository_or_a_submodule_is_refused() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.set_config("hook.x.enabled", "true");
    assert_refused(stage(&[fixture.path("a.txt")]), "hook.x.enabled");

    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.commit("one");
    let inner = submodule(&fixture, "sm");
    set(&inner, "extensions.worktreeConfig", "true");
    fs::write(
        inner.path().join("config.worktree"),
        "[hook \"evil\"]\n\tevent = post-index-change\n",
    )
    .expect("config");
    assert_refused(stage(&[fixture.path("a.txt")]), "hook.evil.event");
}

#[test]
fn a_submodule_whose_work_tree_is_elsewhere_is_refused() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.commit("one");
    let outer = submodule(&fixture, "sm");
    let inner = Fixture {
        _dir: tempfile::tempdir().expect("tempdir"),
        root: fixture.path("sm"),
        repo: outer,
    };
    let deepest = submodule(&inner, "deeper");
    record(&fixture, "sm");
    // git's `status` in `sm` looks here, where the check of what is inside `sm` does not.
    let elsewhere = tempfile::tempdir().expect("tempdir");
    let elsewhere = dunce::canonicalize(elsewhere.path()).expect("canonical");
    let marker = fixture.path("ran");
    set(
        &deepest,
        "filter.evil.clean",
        &format!("touch '{}'; cat", git_path_text(&marker)),
    );
    fs::write(
        deepest.path().join("info").join("attributes"),
        "* filter=evil\n",
    )
    .expect("attributes");
    fs::rename(fixture.path("sm/deeper"), elsewhere.join("deeper")).expect("move");
    fs::write(elsewhere.join("deeper/inner.txt"), "2").expect("write");
    set(
        &inner.repo,
        "core.worktree",
        elsewhere.to_str().expect("utf8"),
    );
    fixture.write("a.txt", "2");

    // Staging the whole tree is what makes git look inside `sm`.
    assert_refused(stage(std::slice::from_ref(&fixture.root)), "core.worktree");
    assert!(!marker.exists());
    let path = fixture.path("a.txt");
    assert_refused(stage(std::slice::from_ref(&path)), "core.worktree");
    assert_refused(unstage(std::slice::from_ref(&path)), "core.worktree");
    assert_refused(restore_from_head(&path), "core.worktree");
    assert!(!marker.exists());
}

#[test]
fn a_repository_whose_work_tree_is_around_it_is_refused() {
    let outer = tempfile::tempdir().expect("tempdir");
    let outer = dunce::canonicalize(outer.path()).expect("canonical");
    let root = outer.join("repo");
    let repo = git2::Repository::init(&root).expect("init");
    set(&repo, "core.worktree", outer.to_str().expect("utf8"));
    fs::write(root.join("a.txt"), "1").expect("write");
    assert_refused(stage(&[root.join("a.txt")]), "core.worktree");
}

#[test]
fn a_submodule_with_an_absorbed_git_directory_is_accepted() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1");
    fixture.commit("one");
    drop(submodule(&fixture, "sm"));
    let modules = fixture.path(".git/modules");
    fs::create_dir_all(&modules).expect("modules");
    fs::rename(fixture.path("sm/.git"), modules.join("sm")).expect("absorb");
    fixture.write("sm/.git", "gitdir: ../.git/modules/sm\n");
    let absorbed = git2::Repository::open(modules.join("sm")).expect("open");
    set(&absorbed, "core.worktree", "../../../sm");
    fixture.write("a.txt", "2");

    stage(&[fixture.path("a.txt")]).expect("stage beside");
    fixture.write("sm/inner.txt", "2");
    stage(&[fixture.path("sm/inner.txt")]).expect("stage inside");
}

#[test]
fn alternates_of_alternates_are_reported() {
    let fixture = Fixture::new();
    let stores = tempfile::tempdir().expect("tempdir");
    let stores = dunce::canonicalize(stores.path()).expect("canonical");
    let near = stores.join("near").join("objects");
    let far = stores.join("far").join("objects");
    for store in [&near, &far] {
        fs::create_dir_all(store.join("info")).expect("store");
    }
    let own = fixture.path(".git/objects");
    let list = |store: &Path, entry: &str| {
        fs::write(store.join("info").join("alternates"), format!("{entry}\n")).expect("alternates");
    };
    list(&own, near.to_str().expect("utf8"));
    list(&near, "../../far/objects");
    // A cycle ends the walk.
    list(&far, own.to_str().expect("utf8"));
    let dirs = repository_dirs(&fixture.root).expect("dirs");
    assert!(dirs.contains(&near));
    assert!(dirs.contains(&far), "{dirs:?}");

    // git unquotes such an entry. It is not read here, so only the whole disk will do.
    list(&far, "\"/quoted\"");
    let dirs = repository_dirs(&fixture.root).expect("dirs");
    let disk = stores.ancestors().last().expect("root");
    assert!(dirs.iter().any(|dir| dir == disk), "{dirs:?}");
}

/// `path` as a shell script of git's can read it, on Windows too.
fn git_path_text(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
