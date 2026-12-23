//! Ignore-rule, cancellation, and content-search tests.

use super::engine_tests::*;
use super::native::{native_walk, parallel_walk};

/// How many `report*` matches a search finds in a git repository whose `.gitignore` lists
/// `ignored-dir/` (task 0523).
async fn reports_found_in_a_repository(respect_ignore_files: bool) -> usize {
    let root = tempdir().unwrap();
    fs::create_dir_all(root.path().join(".git")).unwrap();
    fs::write(root.path().join(".gitignore"), b"ignored-dir/\n").unwrap();
    fs::create_dir_all(root.path().join("ignored-dir")).unwrap();
    fs::write(root.path().join("ignored-dir/report.txt"), b"a").unwrap();
    fs::write(root.path().join("report.txt"), b"b").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);
    let mut options = base_options("report");
    options.respect_ignore_files = respect_ignore_files;
    engine
        .start(
            Uuid::new_v4(),
            vec![Location::from_native_path(root.path()).unwrap()],
            options,
            EventAudience::Global,
        )
        .unwrap();
    let batches = collect_batches(subscription).await;
    batches.iter().map(|(entries, _, _)| entries.len()).sum()
}

#[tokio::test]
async fn gitignored_paths_are_skipped_only_when_ignore_files_are_respected() {
    assert_eq!(
        reports_found_in_a_repository(true).await,
        1,
        "paths matched by .gitignore must not be descended into"
    );
    assert_eq!(
        reports_found_in_a_repository(false).await,
        2,
        "by default an ignored folder is searched like any other"
    );
}

/// Name search over a large tree, sequential walk against the parallel one (task 0523).
/// `BENCH_FILES` sets the size (default 100 000); run with `-- --ignored --nocapture`.
#[test]
#[ignore = "benchmark"]
fn walk_speed_sequential_against_parallel() {
    let files: usize = std::env::var("BENCH_FILES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(100_000);
    let root = tempdir().unwrap();
    for index in 0..files {
        let folder = root
            .path()
            .join(format!("d{}/e{}", index % 100, (index / 100) % 100));
        if index % 100 == 0 {
            fs::create_dir_all(&folder).unwrap();
        }
        fs::create_dir_all(&folder).ok();
        fs::write(folder.join(format!("file-{index}.txt")), b"x").unwrap();
    }
    let options = base_options("file");
    let token = CancellationToken::new();

    let started = Instant::now();
    let sequential = native_walk(root.path(), &options, None, false)
        .filter(Result::is_ok)
        .count();
    let sequential_time = started.elapsed();
    let started = Instant::now();
    let parallel = parallel_walk(root.path(), &options, None, &token)
        .into_iter()
        .filter(Result::is_ok)
        .count();
    let parallel_time = started.elapsed();
    assert_eq!(sequential, parallel);
    println!("{sequential} entries: sequential {sequential_time:?}, parallel {parallel_time:?}");
}

#[tokio::test]
async fn the_final_batch_counts_what_the_ignore_rules_kept_out() {
    async fn skipped(respect_ignore_files: bool) -> u64 {
        let root = tempdir().unwrap();
        fs::create_dir_all(root.path().join(".git")).unwrap();
        fs::write(root.path().join(".gitignore"), b"ignored-dir/\n").unwrap();
        fs::create_dir_all(root.path().join("ignored-dir")).unwrap();
        fs::write(root.path().join("ignored-dir/one.txt"), b"a").unwrap();
        fs::write(root.path().join("ignored-dir/two.txt"), b"a").unwrap();
        fs::write(root.path().join("report.txt"), b"b").unwrap();

        let events = EventBus::new(16);
        let engine = SearchEngine::new(
            Arc::new(SearchResultsStore::new()),
            events.clone(),
            ProviderRegistry::new(),
        );
        let mut subscription = subscribe(&events);
        let mut options = base_options("report");
        options.respect_ignore_files = respect_ignore_files;
        engine
            .start(
                Uuid::new_v4(),
                vec![Location::from_native_path(root.path()).unwrap()],
                options,
                EventAudience::Global,
            )
            .unwrap();
        loop {
            let SubscriptionEvent::Event(envelope) =
                subscription.recv().await.expect("event bus must not close")
            else {
                continue;
            };
            if let BackendEventPayload::SearchResultsBatch {
                is_complete: true,
                skipped_by_ignore_rules,
                ..
            } = envelope.payload
            {
                return skipped_by_ignore_rules;
            }
        }
    }

    // The ignored folder and the two files in it.
    assert_eq!(skipped(true).await, 3);
    assert_eq!(skipped(false).await, 0);
}

#[tokio::test]
async fn cancellation_stops_traversal_promptly() {
    let root = tempdir().unwrap();
    for index in 0..2000 {
        fs::write(root.path().join(format!("match-{index}.txt")), b"x").unwrap();
    }

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(64);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let search_id = Uuid::new_v4();
    let _location = engine
        .start(
            search_id,
            vec![root_location],
            base_options("match"),
            EventAudience::Global,
        )
        .unwrap();

    engine.cancel(search_id).unwrap();
    let batches = collect_batches(subscription).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert!(
        total < 2000,
        "cancellation must stop traversal before it finds every match"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn unreadable_directories_are_skipped_with_a_warning_not_an_abort() {
    let root = tempdir().unwrap();
    let locked = root.path().join("locked");
    fs::create_dir(&locked).unwrap();
    fs::write(locked.join("secret-report.txt"), b"x").unwrap();
    fs::write(root.path().join("report.txt"), b"x").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let _search_id = Uuid::new_v4();
    let _location = engine
        .start(
            _search_id,
            vec![root_location],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    let warnings = batches.last().unwrap().2;

    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(total, 1, "only the readable report.txt should be found");
    assert!(warnings >= 1, "the unreadable directory must be counted");
}

#[cfg(unix)]
#[tokio::test]
async fn symlink_cycles_do_not_cause_infinite_traversal() {
    let root = tempdir().unwrap();
    let sub = root.path().join("sub");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("report.txt"), b"x").unwrap();
    symlink(root.path(), sub.join("cycle")).unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let _search_id = Uuid::new_v4();
    let _location = engine
        .start(
            _search_id,
            vec![root_location],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();

    let batches = tokio::time::timeout(Duration::from_secs(10), collect_batches(subscription))
        .await
        .expect("search must terminate instead of looping the symlink cycle forever");
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(total, 1);
}

#[tokio::test]
async fn unicode_queries_match_unicode_filenames() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("日本語ファイル.txt"), b"x").unwrap();
    fs::write(root.path().join("other.txt"), b"y").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let _search_id = Uuid::new_v4();
    let _location = engine
        .start(
            _search_id,
            vec![root_location],
            base_options("日本語"),
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(total, 1);
}

#[tokio::test]
async fn empty_roots_are_rejected_synchronously() {
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(4);
    let engine = SearchEngine::new(store, events, ProviderRegistry::new());

    let error = engine
        .start(
            Uuid::new_v4(),
            vec![],
            base_options("x"),
            EventAudience::Global,
        )
        .unwrap_err();
    assert!(matches!(error, SearchError::NoRoots));
}

#[tokio::test]
async fn cancelling_an_unknown_search_reports_not_found() {
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(4);
    let engine = SearchEngine::new(store, events, ProviderRegistry::new());

    let unknown = Uuid::new_v4();
    let error = engine.cancel(unknown).unwrap_err();
    assert!(matches!(error, SearchError::NotFound(id) if id == unknown));
}

#[test]
fn reports_provider_capability_gaps_before_search_execution() {
    let engine = SearchEngine::new(
        Arc::new(SearchResultsStore::new()),
        EventBus::new(4),
        ProviderRegistry::new(),
    );
    let limitations = engine.limitations(
        &[Location::new(
            ProviderId::new("offline"),
            "offline://example/root",
        )],
        true,
        true,
        true,
        true,
    );

    assert_eq!(limitations.len(), 1);
    assert_eq!(
        limitations[0].predicates,
        [
            UnevaluatedPredicate::Content,
            UnevaluatedPredicate::GitStatus,
            UnevaluatedPredicate::Tags,
            UnevaluatedPredicate::Metadata,
        ]
    );
}

// --- Content search tests ---

#[tokio::test]
async fn content_search_finds_text_in_files() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("a.txt"), b"alpha\nneedle here\nbeta\n").unwrap();
    fs::write(root.path().join("b.txt"), b"no match here\n").unwrap();
    fs::write(root.path().join("c.txt"), b"another needle\n").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let _search_id = Uuid::new_v4();
    let _location = engine
        .start(
            _search_id,
            vec![root_location],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: String::new(),
                content_query: Some(ContentQuery::new("needle", false, false, false).unwrap()),
                recurse: true,
                show_hidden: true,
                operation_id: None,
                ..base_options("")
            },
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(total, 2, "only a.txt and c.txt should match");

    // Verify content_matches are present with correct line numbers.
    let entries_by_name: std::collections::HashMap<_, _> = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter())
        .map(|e| (e.name.clone(), e))
        .collect();
    assert_eq!(entries_by_name.len(), 2, "two entries with match info");
    let a_matches = entries_by_name
        .get("a.txt")
        .and_then(|e| e.content_matches.as_ref())
        .expect("a.txt must have content matches");
    let c_matches = entries_by_name
        .get("c.txt")
        .and_then(|e| e.content_matches.as_ref())
        .expect("c.txt must have content matches");
    assert_eq!(a_matches[0].line_number, 2);
    assert_eq!(c_matches[0].line_number, 1);
}

#[tokio::test]
async fn content_search_finds_text_inside_pdfs() {
    let root = tempdir().unwrap();
    crate::scanner::write_text_pdf(&root.path().join("letter.pdf"), "Staal in the letter");
    crate::scanner::write_text_pdf(&root.path().join("other.pdf"), "nothing relevant");

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);
    let _ = engine
        .start(
            Uuid::new_v4(),
            vec![Location::from_native_path(root.path()).unwrap()],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: String::new(),
                content_query: Some(ContentQuery::new("staal", false, false, false).unwrap()),
                recurse: true,
                show_hidden: true,
                operation_id: None,
                ..base_options("")
            },
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let names: Vec<_> = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter().map(|entry| entry.name.clone()))
        .collect();
    assert_eq!(names, vec!["letter.pdf".to_owned()]);
}

#[tokio::test]
async fn content_search_reads_documents_and_looks_inside_zips_last() {
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    let root = tempdir().unwrap();
    // The name sorts before the plain files so a naive walk would reach it first.
    let mut bundle = ZipWriter::new(fs::File::create(root.path().join("a-bundle.zip")).unwrap());
    bundle
        .start_file("inside/notes.txt", SimpleFileOptions::default())
        .unwrap();
    bundle.write_all(b"Staal in a zip\n").unwrap();
    bundle.finish().unwrap();
    let mut docx = ZipWriter::new(fs::File::create(root.path().join("report.docx")).unwrap());
    docx.start_file("word/document.xml", SimpleFileOptions::default())
        .unwrap();
    docx.write_all(b"<w:document><w:p><w:t>Staal in a docx</w:t></w:p></w:document>")
        .unwrap();
    docx.finish().unwrap();
    fs::write(root.path().join("z-plain.txt"), b"Staal in text\n").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);
    let _ = engine
        .start(
            Uuid::new_v4(),
            vec![Location::from_native_path(root.path()).unwrap()],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: String::new(),
                content_query: Some(ContentQuery::new("staal", false, false, false).unwrap()),
                recurse: true,
                show_hidden: true,
                operation_id: None,
                ..base_options("")
            },
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let entries: Vec<_> = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter())
        .collect();
    let names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(names.contains(&"report.docx") && names.contains(&"z-plain.txt"));
    let last = entries.last().unwrap();
    assert_eq!(last.name, "notes.txt", "zip members come last: {names:?}");
    assert!(last.location.uri.starts_with("archive://"));
    assert!(
        last.location
            .uri
            .ends_with("a-bundle.zip!/inside/notes.txt")
    );
}

#[tokio::test]
async fn content_search_with_filename_filter_only_scans_matching_files() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("report.txt"), b"needle").unwrap();
    fs::write(root.path().join("data.csv"), b"needle").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let _search_id = Uuid::new_v4();
    let _location = engine
        .start(
            _search_id,
            vec![root_location],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: "report".to_owned(),
                content_query: Some(ContentQuery::new("needle", false, false, false).unwrap()),
                recurse: true,
                show_hidden: true,
                operation_id: None,
                ..base_options("")
            },
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(
        total, 1,
        "only report.txt matches filename filter, data.csv is skipped"
    );
}

#[tokio::test]
async fn content_search_skips_binary_files() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("data.bin"), [0x00, 0x01, b'n', b'e', 0x02]).unwrap();
    fs::write(root.path().join("text.txt"), b"needle").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let _search_id = Uuid::new_v4();
    let _location = engine
        .start(
            _search_id,
            vec![root_location],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: String::new(),
                content_query: Some(ContentQuery::new("needle", false, false, false).unwrap()),
                recurse: true,
                show_hidden: true,
                operation_id: None,
                ..base_options("")
            },
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(total, 1, "binary file skipped, only text.txt matches");
    let names: Vec<_> = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter())
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(names, ["text.txt"]);
}

#[tokio::test]
async fn non_recursive_search_only_scans_root_directories() {
    let root = tempdir().unwrap();
    fs::create_dir_all(root.path().join("sub")).unwrap();
    fs::write(root.path().join("top.txt"), b"match").unwrap();
    fs::write(root.path().join("sub/deep.txt"), b"match").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let _search_id = Uuid::new_v4();
    let _location = engine
        .start(
            _search_id,
            vec![root_location],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: String::new(),
                content_query: Some(ContentQuery::new("match", false, false, false).unwrap()),
                recurse: false,
                show_hidden: true,
                operation_id: None,
                ..base_options("")
            },
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(
        total, 1,
        "non-recursive: only top.txt found, sub/deep.txt skipped"
    );
}

#[tokio::test]
async fn content_search_regex_matches() {
    let root = tempdir().unwrap();
    fs::write(
        root.path().join("log.txt"),
        b"ERROR: something failed\nINFO: ok\nERROR: another fail\n",
    )
    .unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let _search_id = Uuid::new_v4();
    let _location = engine
        .start(
            _search_id,
            vec![root_location],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: String::new(),
                content_query: Some(ContentQuery::new("ERROR.*", true, false, false).unwrap()),
                recurse: true,
                show_hidden: true,
                operation_id: None,
                ..base_options("")
            },
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let all_matches: Vec<_> = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter())
        .filter_map(|e| e.content_matches.clone())
        .collect();
    assert_eq!(all_matches.len(), 1, "one file with matches");
    assert_eq!(all_matches[0].len(), 2, "two ERROR lines matched");
    assert_eq!(all_matches[0][0].line_number, 1);
    assert_eq!(all_matches[0][1].line_number, 3);
}

#[tokio::test]
async fn content_search_large_file_is_bounded() {
    let root = tempdir().unwrap();
    // Write a file just under the scan limit with no matches.
    let content = "x".repeat(9 * 1024 * 1024);
    fs::write(root.path().join("large.txt"), content.into_bytes()).unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let _search_id = Uuid::new_v4();
    let _location = engine
        .start(
            _search_id,
            vec![root_location],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: String::new(),
                content_query: Some(
                    ContentQuery::new("nonexistent_needle", false, false, false).unwrap(),
                ),
                recurse: true,
                show_hidden: true,
                operation_id: None,
                ..base_options("")
            },
            EventAudience::Global,
        )
        .unwrap();

    // Should complete promptly (bounded scan) rather than hang.
    let batches = tokio::time::timeout(Duration::from_secs(10), collect_batches(subscription))
        .await
        .expect("large file scan must be bounded");
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(total, 0, "no matches in large file without the needle");
}

#[tokio::test]
async fn content_search_does_not_break_when_file_removed_mid_search() {
    let root = tempdir().unwrap();
    let path = root.path().join("fleeting.txt");
    fs::write(&path, b"needle").unwrap();
    // Remove before scan starts (race condition handled gracefully).
    fs::remove_file(&path).unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let _search_id = Uuid::new_v4();
    let _location = engine
        .start(
            _search_id,
            vec![root_location],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: String::new(),
                content_query: Some(ContentQuery::new("needle", false, false, false).unwrap()),
                recurse: true,
                show_hidden: true,
                operation_id: None,
                ..base_options("")
            },
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(total, 0, "deleted file should not crash the search");
}
