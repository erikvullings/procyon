//! Materialized, indexed, and native traversal tests.

use super::engine_tests::*;

#[tokio::test]
async fn materialized_search_delivers_result_and_empty_completion_events() {
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let entry = EntrySummary {
        id: EntryId::new(),
        location: Location::new(ProviderId::new("local"), "file:///synthetic.txt"),
        name: "synthetic.txt".to_owned(),
        kind: EntryKind::File,
        size: None,
        modified_at: None,
        created_at: None,
        hidden: false,
        read_only: false,
        extension: Some("txt".to_owned()),
        mime_type: None,
        icon_key: None,
        metadata_revision: 0,
        git_status: None,
        availability: None,
        cloud_provider: None,
    };
    for entries in [vec![entry], Vec::new()] {
        let subscription = subscribe(&events);
        let mode_subscription = subscribe(&events);
        let search_id = Uuid::new_v4();
        let started = engine.start_materialized(search_id, entries.clone(), EventAudience::Global);
        assert_eq!(started.execution_mode, SearchExecutionModePayload::Semantic);
        let batches =
            tokio::time::timeout(Duration::from_millis(100), collect_batches(subscription))
                .await
                .expect("materialized search must emit completion");
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].0.len(), entries.len());
        assert!(batches[0].1);
        assert_eq!(
            collect_final_execution_mode(mode_subscription).await,
            SearchExecutionModePayload::Semantic
        );
    }
}

#[tokio::test]
async fn indexed_search_filters_stale_outside_and_alias_results_and_orders_paths() {
    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    let alpha = root.path().join("alpha-report.txt");
    let zeta = root.path().join("zeta-report.txt");
    fs::write(&alpha, b"a").unwrap();
    fs::write(&zeta, b"z").unwrap();
    let stale = root.path().join("stale-report.txt");
    let outside_match = outside.path().join("outside-report.txt");
    fs::write(&outside_match, b"outside").unwrap();
    let accelerator = Arc::new(FixtureAccelerator {
        results: vec![
            indexed_result(&zeta, false),
            indexed_result(&stale, false),
            indexed_result(&outside_match, false),
            indexed_result(&alpha, true),
            indexed_result(&alpha, false),
        ],
    });
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::with_accelerator(
        Arc::clone(&store),
        events.clone(),
        ProviderRegistry::new(),
        accelerator,
    );
    let subscription = subscribe(&events);
    let search_id = Uuid::new_v4();

    let started = engine
        .start(
            search_id,
            vec![Location::from_native_path(root.path()).unwrap()],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();

    assert_eq!(started.execution_mode, SearchExecutionModePayload::Indexed);
    let batches = collect_batches(subscription).await;
    assert_eq!(batches.last().unwrap().2, 3);
    let (first_page, has_more) = store.page(search_id, 0, 1).unwrap();
    assert!(has_more);
    let (second_page, has_more) = store.page(search_id, 1, 1).unwrap();
    assert!(!has_more);
    assert_eq!(
        first_page
            .iter()
            .chain(second_page.iter())
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        ["alpha-report.txt", "zeta-report.txt"]
    );
}

#[cfg(unix)]
#[tokio::test]
async fn indexed_search_drops_inaccessible_and_symlink_candidates() {
    let root = tempdir().unwrap();
    let inaccessible = root.path().join("inaccessible-report.txt");
    let target = root.path().join("target-report.txt");
    let symlink_path = root.path().join("symlink-report.txt");
    fs::write(&inaccessible, b"inaccessible").unwrap();
    fs::write(&target, b"target").unwrap();
    symlink(&target, &symlink_path).unwrap();
    fs::set_permissions(&inaccessible, fs::Permissions::from_mode(0o000)).unwrap();
    let accelerator = Arc::new(FixtureAccelerator {
        results: vec![
            indexed_result(&inaccessible, false),
            indexed_result(&symlink_path, false),
        ],
    });
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::with_accelerator(
        Arc::clone(&store),
        events.clone(),
        ProviderRegistry::new(),
        accelerator,
    );
    let subscription = subscribe(&events);
    let search_id = Uuid::new_v4();

    engine
        .start(
            search_id,
            vec![Location::from_native_path(root.path()).unwrap()],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    fs::set_permissions(&inaccessible, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(batches.last().unwrap().2, 2);
    assert!(store.page(search_id, 0, 10).unwrap().0.is_empty());
}

#[tokio::test]
async fn a_folder_the_index_knows_nothing_about_is_walked_instead() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("report.txt"), b"report").unwrap();
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::with_accelerator(
        Arc::clone(&store),
        events.clone(),
        ProviderRegistry::new(),
        Arc::new(FixtureAccelerator {
            results: Vec::new(),
        }),
    );
    let subscription = subscribe(&events);
    let search_id = Uuid::new_v4();

    engine
        .start(
            search_id,
            vec![Location::from_native_path(root.path()).unwrap()],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();

    collect_batches(subscription).await;
    assert_eq!(store.page(search_id, 0, 10).unwrap().0.len(), 1);
}

#[tokio::test]
async fn unsupported_native_predicates_fall_back_to_live_recursive_search() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("report.txt"), b"report").unwrap();
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);
    let search_id = Uuid::new_v4();

    let started = engine
        .start(
            search_id,
            vec![Location::from_native_path(root.path()).unwrap()],
            SearchOptions {
                content_query: Some(ContentQuery::new("report", false, false, false).unwrap()),
                ..base_options("report")
            },
            EventAudience::Global,
        )
        .unwrap();

    assert_eq!(
        started.execution_mode,
        SearchExecutionModePayload::LiveRecursive
    );
    collect_batches(subscription).await;
    assert_eq!(store.page(search_id, 0, 10).unwrap().0.len(), 1);
}

#[tokio::test]
async fn non_recursive_scope_uses_live_traversal_even_when_an_index_is_available() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("report.txt"), b"report").unwrap();
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::with_accelerator(
        Arc::clone(&store),
        events.clone(),
        ProviderRegistry::new(),
        Arc::new(FixtureAccelerator {
            results: Vec::new(),
        }),
    );
    let subscription = subscribe(&events);
    let search_id = Uuid::new_v4();

    let started = engine
        .start(
            search_id,
            vec![Location::from_native_path(root.path()).unwrap()],
            SearchOptions {
                recurse: false,
                ..base_options("report")
            },
            EventAudience::Global,
        )
        .unwrap();

    assert_eq!(
        started.execution_mode,
        SearchExecutionModePayload::LiveRecursive
    );
    collect_batches(subscription).await;
    assert_eq!(store.page(search_id, 0, 10).unwrap().0.len(), 1);
}

#[tokio::test]
async fn glob_name_predicates_fall_back_when_the_index_only_supports_literals() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("report.txt"), b"report").unwrap();
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::with_accelerator(
        Arc::clone(&store),
        events.clone(),
        ProviderRegistry::new(),
        Arc::new(FixtureAccelerator {
            results: Vec::new(),
        }),
    );
    let subscription = subscribe(&events);
    let search_id = Uuid::new_v4();

    let started = engine
        .start(
            search_id,
            vec![Location::from_native_path(root.path()).unwrap()],
            base_options("report.*"),
            EventAudience::Global,
        )
        .unwrap();

    assert_eq!(
        started.execution_mode,
        SearchExecutionModePayload::LiveRecursive
    );
    collect_batches(subscription).await;
    assert_eq!(store.page(search_id, 0, 10).unwrap().0.len(), 1);
}

#[tokio::test]
async fn unavailable_index_falls_back_and_final_batch_reports_live_recursive_mode() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("report.txt"), b"report").unwrap();
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::with_accelerator(
        Arc::clone(&store),
        events.clone(),
        ProviderRegistry::new(),
        Arc::new(UnavailableAccelerator),
    );
    let subscription = subscribe(&events);
    let mode_subscription = subscribe(&events);
    let search_id = Uuid::new_v4();
    let operation_id = OperationId::new();
    let mut options = base_options("report");
    options.operation_id = Some(operation_id);

    let started = engine
        .start(
            search_id,
            vec![Location::from_native_path(root.path()).unwrap()],
            options,
            EventAudience::Global,
        )
        .unwrap();

    assert_eq!(started.execution_mode, SearchExecutionModePayload::Indexed);
    assert_eq!(collect_completed_items(subscription, operation_id).await, 1);
    assert_eq!(
        collect_final_execution_mode(mode_subscription).await,
        SearchExecutionModePayload::LiveRecursive
    );
    assert_eq!(store.page(search_id, 0, 10).unwrap().0.len(), 1);
}

#[tokio::test]
async fn local_index_and_nonlocal_root_report_mixed_execution_mode() {
    let root = tempdir().unwrap();
    let indexed = root.path().join("report.txt");
    fs::write(&indexed, b"report").unwrap();
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::with_accelerator(
        store,
        events.clone(),
        ProviderRegistry::new(),
        Arc::new(FixtureAccelerator {
            results: vec![indexed_result(&indexed, false)],
        }),
    );
    let subscription = subscribe(&events);

    let started = engine
        .start(
            Uuid::new_v4(),
            vec![
                Location::from_native_path(root.path()).unwrap(),
                Location::new(ProviderId::new("offline"), "offline://example/root"),
            ],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();

    assert_eq!(started.execution_mode, SearchExecutionModePayload::Mixed);
    assert_eq!(
        collect_final_execution_mode(subscription).await,
        SearchExecutionModePayload::Mixed
    );
}

#[tokio::test]
async fn native_index_cancellation_stops_the_query_promptly() {
    let root = tempdir().unwrap();
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::with_accelerator(
        store,
        events.clone(),
        ProviderRegistry::new(),
        Arc::new(WaitingAccelerator),
    );
    let subscription = subscribe(&events);
    let search_id = Uuid::new_v4();
    engine
        .start(
            search_id,
            vec![Location::from_native_path(root.path()).unwrap()],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();

    engine.cancel(search_id).unwrap();
    tokio::time::timeout(Duration::from_secs(1), collect_batches(subscription))
        .await
        .expect("indexed cancellation must finish promptly");
}

#[tokio::test]
async fn streams_matches_across_nested_directories() {
    let root = tempdir().unwrap();
    fs::create_dir_all(root.path().join("sub")).unwrap();
    fs::write(root.path().join("report.txt"), b"a").unwrap();
    fs::write(root.path().join("sub/report-final.txt"), b"b").unwrap();
    fs::write(root.path().join("sub/invoice.txt"), b"c").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let search_id = Uuid::new_v4();
    let _location = engine
        .start(
            search_id,
            vec![root_location],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(total, 2);
    assert!(
        batches.last().unwrap().1,
        "final batch must be marked complete"
    );

    let (page, has_more) = store.page(search_id, 0, 10).unwrap();
    assert_eq!(page.len(), 2);
    assert!(!has_more);
}

#[tokio::test]
async fn document_hub_search_deduplicates_overlapping_native_roots() {
    let temp = tempdir().unwrap();
    let nested = temp.path().join("nested");
    let separate = tempdir().unwrap();
    fs::create_dir(&nested).unwrap();
    fs::write(nested.join("plan.pdf"), b"").unwrap();
    fs::write(separate.path().join("slides.pdf"), b"").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);
    let id = Uuid::new_v4();
    let roots = [temp.path(), &nested, separate.path()]
        .map(|path| Location::from_native_path(path).unwrap());
    engine
        .start(
            id,
            roots.to_vec(),
            base_options("*.pdf"),
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    assert_eq!(
        batches
            .iter()
            .map(|(entries, _, _)| entries.len())
            .sum::<usize>(),
        2
    );
    let (entries, has_more) = store.page(id, 0, 10).unwrap();
    assert!(!has_more);
    let mut names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["plan.pdf", "slides.pdf"]);
}

#[tokio::test]
async fn combines_kind_name_mime_and_size_predicates_across_interleaved_results() {
    let root = tempdir().unwrap();
    fs::create_dir_all(root.path().join("clip-small.mp4")).unwrap();
    fs::create_dir_all(root.path().join("nested")).unwrap();
    fs::write(root.path().join("clip-large.mp4"), vec![0; 20]).unwrap();
    fs::write(root.path().join("clip-small.mov"), vec![0; 3]).unwrap();
    fs::write(root.path().join("nested/clip-medium.mov"), vec![0; 12]).unwrap();
    fs::write(root.path().join("nested/notes.txt"), vec![0; 40]).unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);
    let mut options = base_options("clip-*");
    options.entry_kinds = vec![EntryKind::File];
    options.mime_types = vec!["video/*".to_owned()];
    options.min_size_bytes = Some(10);
    engine
        .start(
            Uuid::new_v4(),
            vec![Location::from_native_path(root.path()).unwrap()],
            options,
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let mut names: Vec<_> = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter())
        .map(|entry| entry.name.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["clip-large.mp4", "clip-medium.mov"]);
}

#[tokio::test]
async fn entry_references_are_stable_when_a_saved_query_is_run_again() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("report.txt"), b"content").unwrap();
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());

    let first_id = Uuid::new_v4();
    let first_events = subscribe(&events);
    engine
        .start(
            first_id,
            vec![Location::from_native_path(root.path()).unwrap()],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();
    collect_batches(first_events).await;

    let second_id = Uuid::new_v4();
    let second_events = subscribe(&events);
    engine
        .start(
            second_id,
            vec![Location::from_native_path(root.path()).unwrap()],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();
    collect_batches(second_events).await;

    let first = store.page(first_id, 0, 10).unwrap().0;
    let second = store.page(second_id, 0, 10).unwrap().0;
    assert_eq!(first[0].id, second[0].id);
    assert_eq!(first[0].location, second[0].location);
}

#[tokio::test]
async fn skips_git_directories() {
    let root = tempdir().unwrap();
    fs::create_dir_all(root.path().join(".git/objects")).unwrap();
    fs::write(root.path().join(".git/objects/report.txt"), b"a").unwrap();
    fs::write(root.path().join("report.txt"), b"b").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let search_id = Uuid::new_v4();
    let _location = engine
        .start(
            search_id,
            vec![root_location],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(total, 1, "the .git directory must not be descended into");
}

#[tokio::test]
async fn hidden_files_are_skipped_when_show_hidden_is_false() {
    let root = tempdir().unwrap();
    fs::create_dir_all(root.path().join(".hidden-dir")).unwrap();
    fs::write(root.path().join(".hidden-dir/report.txt"), b"a").unwrap();
    fs::write(root.path().join(".report.txt"), b"b").unwrap();
    fs::write(root.path().join("report.txt"), b"c").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let search_id = Uuid::new_v4();
    let _location = engine
        .start(
            search_id,
            vec![root_location],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: "report".to_owned(),
                content_query: None,
                recurse: true,
                show_hidden: false,
                operation_id: None,
                ..base_options("")
            },
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let names: Vec<_> = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter())
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(
        names,
        vec!["report.txt".to_string()],
        "dotfiles and dot-directories must be skipped when show_hidden is false"
    );
}

#[tokio::test]
async fn hidden_files_are_included_when_show_hidden_is_true() {
    let root = tempdir().unwrap();
    fs::write(root.path().join(".report.txt"), b"a").unwrap();
    fs::write(root.path().join("report.txt"), b"b").unwrap();

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let root_location = Location::from_native_path(root.path()).unwrap();
    let search_id = Uuid::new_v4();
    let _location = engine
        .start(
            search_id,
            vec![root_location],
            base_options("report"),
            EventAudience::Global,
        )
        .unwrap();

    let batches = collect_batches(subscription).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(
        total, 2,
        "both the dotfile and the regular file match when show_hidden is true"
    );
}

#[tokio::test]
async fn document_search_prunes_excluded_names_and_keeps_matching_documents() {
    let root = tempdir().unwrap();
    for directory in [
        "work",
        "Node_Modules",
        ".venv",
        "Copilot-Worktrees",
        "build-2",
    ] {
        let folder = root.path().join(directory);
        fs::create_dir(&folder).unwrap();
        for file in [
            "README.MD",
            "LICENSE.TXT",
            "draft, archived.PDF",
            "report.PDF",
            "slides.pptx",
            "book.epub",
        ] {
            fs::write(folder.join(file), "").unwrap();
        }
    }
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);
    let search_id = Uuid::new_v4();
    let mut options = base_options("*.pdf,*.pptx,*.epub,*.md,*.txt");
    options.excluded_file_names = [
        "readme.md".into(),
        "license.txt".into(),
        "draft, *.pdf".into(),
    ]
    .into();
    options.excluded_directory_names = [
        "node_modules".into(),
        ".venv".into(),
        "copilot-worktrees".into(),
        "build-?".into(),
    ]
    .into();
    engine
        .start(
            search_id,
            vec![Location::from_native_path(root.path()).unwrap()],
            options,
            EventAudience::Global,
        )
        .unwrap();

    collect_batches(subscription).await;
    let (entries, has_more) = store.page(search_id, 0, 32).unwrap();
    assert!(!has_more);
    let mut names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["book.epub", "report.PDF", "slides.pptx"]);
    assert!(
        entries
            .iter()
            .all(|entry| entry.location.uri.contains("/work/"))
    );
}
