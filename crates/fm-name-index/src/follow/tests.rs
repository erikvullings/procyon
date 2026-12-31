use std::fs;

use super::*;

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn found(indexes: &NameIndexes, under: &Path, name: &str) -> Option<Vec<PathBuf>> {
    let request = SearchAccelerationRequest {
        root: LocalPathReference::new(under).expect("absolute"),
        name: name.to_owned(),
        case_sensitive: false,
        scope: SearchAccelerationScope::RecursiveDirectory,
    };
    indexes
        .search(&request, &CancellationToken::new())
        .ok()
        .map(|results| {
            let mut paths: Vec<PathBuf> = results
                .iter()
                .map(|result| result.path.as_path().to_path_buf())
                .collect();
            paths.sort();
            paths
        })
}

fn chosen(folder: &Path) -> NameIndexSettings {
    NameIndexSettings {
        folders: vec![folder.to_path_buf()],
        excluded: Vec::new(),
    }
}

fn ready(indexes: &NameIndexes) {
    wait_for("ready", || {
        indexes
            .status()
            .iter()
            .all(|folder| folder.state == FolderState::Ready)
    });
}

#[test]
fn a_chosen_folder_is_searched_followed_and_forgotten() {
    let folder = tempfile::tempdir().expect("folder");
    let storage = tempfile::tempdir().expect("storage");
    let root = fs::canonicalize(folder.path()).expect("canonical");
    fs::write(root.join("report.txt"), b"x").expect("file");
    let indexes = NameIndexes::open(storage.path().to_path_buf());
    assert_eq!(found(&indexes, &root, "report"), None, "off");

    indexes.configure(chosen(&root)).expect("configure");
    ready(&indexes);
    assert_eq!(
        found(&indexes, &root, "report"),
        Some(vec![root.join("report.txt")])
    );

    fs::create_dir(root.join("new")).expect("folder");
    fs::write(root.join("new/report-2.txt"), b"x").expect("file");
    fs::remove_file(root.join("report.txt")).expect("remove");
    let expected = Some(vec![root.join("new/report-2.txt")]);
    wait_for("followed", || found(&indexes, &root, "report") == expected);
    let status = &indexes.status()[0];
    assert!(status.entries >= 2 && status.bytes > 0);

    indexes
        .configure(NameIndexSettings::default())
        .expect("off");
    assert_eq!(found(&indexes, &root, "report"), None);
    let left: Vec<_> = fs::read_dir(storage.path())
        .expect("storage")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(left, [SETTINGS_FILE]);
}

#[test]
fn a_restart_picks_up_what_changed_while_it_was_not_running() {
    let folder = tempfile::tempdir().expect("folder");
    let storage = tempfile::tempdir().expect("storage");
    let root = fs::canonicalize(folder.path()).expect("canonical");
    fs::create_dir(root.join("docs")).expect("folder");
    fs::write(root.join("docs/report-old.txt"), b"x").expect("file");
    {
        let indexes = NameIndexes::open(storage.path().to_path_buf());
        indexes.configure(chosen(&root)).expect("configure");
        ready(&indexes);
    }
    fs::rename(
        root.join("docs/report-old.txt"),
        root.join("docs/report-new.txt"),
    )
    .expect("rename");

    let indexes = NameIndexes::open(storage.path().to_path_buf());
    ready(&indexes);

    assert_eq!(
        found(&indexes, &root, "report"),
        Some(vec![root.join("docs/report-new.txt")])
    );
}

#[cfg(unix)]
#[test]
fn links_are_reported_as_links() {
    let folder = tempfile::tempdir().expect("folder");
    let storage = tempfile::tempdir().expect("storage");
    let root = fs::canonicalize(folder.path()).expect("canonical");
    fs::write(root.join("report.txt"), b"x").expect("file");
    std::os::unix::fs::symlink(root.join("report.txt"), root.join("report-link")).expect("link");
    let indexes = NameIndexes::open(storage.path().to_path_buf());
    indexes.configure(chosen(&root)).expect("configure");
    ready(&indexes);

    let request = SearchAccelerationRequest {
        root: LocalPathReference::new(&root).expect("absolute"),
        name: "report".to_owned(),
        case_sensitive: false,
        scope: SearchAccelerationScope::RecursiveDirectory,
    };
    let mut results = indexes
        .search(&request, &CancellationToken::new())
        .expect("search");
    results.sort_by(|left, right| left.path.as_path().cmp(right.path.as_path()));

    let links: Vec<bool> = results.iter().map(|result| result.is_listed_link).collect();
    assert_eq!(links, [true, false]);
}
