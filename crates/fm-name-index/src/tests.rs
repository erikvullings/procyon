use super::*;

fn tree() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("temp dir");
    for folder in ["docs/old", "node_modules/pkg", "src"] {
        fs::create_dir_all(root.path().join(folder)).expect("folder");
    }
    for file in [
        "docs/Report.txt",
        "docs/old/report-2019.txt",
        "node_modules/pkg/report.js",
        "src/main.rs",
    ] {
        fs::write(root.path().join(file), b"x").expect("file");
    }
    root
}

fn names(index: &NameIndex, under: &Path, needle: &str, case_sensitive: bool) -> Vec<String> {
    let mut found: Vec<String> = index
        .search(under, needle, case_sensitive, &CancellationToken::new())
        .expect("search")
        .expect("covered")
        .iter()
        .map(|path| {
            path.strip_prefix(index.root())
                .expect("below the root")
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    found.sort();
    found
}

#[test]
fn finds_names_below_a_folder_and_leaves_excluded_folders_out() {
    let root = tree();
    let index = NameIndex::build(root.path(), &CancellationToken::new()).expect("build");

    assert_eq!(
        names(&index, root.path(), "report", false),
        ["docs/Report.txt", "docs/old/report-2019.txt"]
    );
    assert_eq!(
        names(&index, root.path(), "Report", true),
        ["docs/Report.txt"]
    );
    assert_eq!(
        names(&index, &root.path().join("docs/old"), "report", false),
        ["docs/old/report-2019.txt"]
    );
}

#[test]
fn does_not_answer_for_a_folder_it_does_not_cover() {
    let root = tree();
    let index = NameIndex::build(root.path(), &CancellationToken::new()).expect("build");
    let answer = |under: &Path| {
        index
            .search(under, "report", false, &CancellationToken::new())
            .expect("search")
    };

    let elsewhere = tempfile::tempdir().expect("temp dir");
    assert_eq!(answer(elsewhere.path()), None);
    assert_eq!(answer(&root.path().join("node_modules")), None);
    assert_eq!(answer(&root.path().join("node_modules/pkg")), None);
}

#[test]
fn a_refreshed_folder_shows_what_it_holds_now() {
    let root = tree();
    let mut index = NameIndex::build(root.path(), &CancellationToken::new()).expect("build");
    let docs = root.path().join("docs");
    fs::remove_dir_all(docs.join("old")).expect("remove");
    fs::create_dir_all(docs.join("new/deeper")).expect("folder");
    fs::write(docs.join("new/deeper/report.md"), b"x").expect("file");

    index
        .refresh(&docs, &CancellationToken::new())
        .expect("refresh");

    assert_eq!(
        names(&index, root.path(), "report", false),
        ["docs/Report.txt", "docs/new/deeper/report.md"]
    );
}

#[test]
fn a_refresh_leaves_excluded_folders_out_too() {
    let root = tree();
    let mut index = NameIndex::build(root.path(), &CancellationToken::new()).expect("build");
    let before = index.len();
    fs::create_dir_all(root.path().join("src/.git")).expect("folder");
    fs::write(root.path().join("src/.git/report"), b"x").expect("file");

    for changed in ["src", "node_modules", "node_modules/pkg"] {
        index
            .refresh(&root.path().join(changed), &CancellationToken::new())
            .expect("refresh");
    }

    // Only the `.git` folder itself is new.
    assert_eq!(index.len(), before + 1);
}

/// `NAME_INDEX_ROOT=/some/tree cargo nextest run --release -p fm-name-index measure
/// --run-ignored only --no-capture`
#[test]
#[ignore = "a measurement, not a check"]
fn measure_a_large_tree() {
    let root = PathBuf::from(std::env::var_os("NAME_INDEX_ROOT").expect("NAME_INDEX_ROOT"));
    let store = tempfile::tempdir().expect("temp dir");
    let file = store.path().join("names.idx");
    let cancellation = CancellationToken::new();
    let started = std::time::Instant::now();
    let index = NameIndex::build(&root, &cancellation).expect("build");
    println!(
        "{} entries, {} unreadable folders, built in {:?}",
        index.len(),
        index.unreadable(),
        started.elapsed()
    );
    let started = std::time::Instant::now();
    index.save(&file).expect("save");
    println!(
        "saved {} bytes in {:?}",
        fs::metadata(&file).expect("saved").len(),
        started.elapsed()
    );
    let started = std::time::Instant::now();
    let loaded = NameIndex::load(&file).expect("load");
    println!("loaded in {:?}", started.elapsed());
    let started = std::time::Instant::now();
    let found = loaded
        .search(&root, "report", false, &cancellation)
        .expect("search")
        .expect("covered");
    println!("{} names matched in {:?}", found.len(), started.elapsed());
}

#[test]
fn a_saved_index_loads_as_it_was_without_the_removed_entries() {
    let root = tree();
    let store = tempfile::tempdir().expect("temp dir");
    let file = store.path().join("names.idx");
    let mut index = NameIndex::build(root.path(), &CancellationToken::new()).expect("build");
    fs::remove_dir_all(root.path().join("docs/old")).expect("remove");
    index
        .refresh(&root.path().join("docs"), &CancellationToken::new())
        .expect("refresh");

    index.save(&file).expect("save");
    let loaded = NameIndex::load(&file).expect("load");

    assert_eq!(loaded.len(), index.len());
    assert_eq!(
        names(&loaded, root.path(), "report", false),
        ["docs/Report.txt"]
    );
}

#[test]
fn a_damaged_file_is_refused() {
    let root = tree();
    let store = tempfile::tempdir().expect("temp dir");
    let file = store.path().join("names.idx");
    NameIndex::build(root.path(), &CancellationToken::new())
        .expect("build")
        .save(&file)
        .expect("save");
    let whole = fs::read(&file).expect("read");

    for damaged in [&whole[..whole.len() - 1], b"something else"] {
        fs::write(&file, damaged).expect("write");
        assert!(matches!(
            NameIndex::load(&file),
            Err(NameIndexError::Damaged(_))
        ));
    }
}

#[test]
fn building_can_be_cancelled() {
    let root = tree();
    let cancellation = CancellationToken::new();
    cancellation.cancel();

    assert!(matches!(
        NameIndex::build(root.path(), &cancellation),
        Err(NameIndexError::Cancelled)
    ));
}
