//! Provider-neutral VFS traversal tests.

use super::engine_tests::*;

#[tokio::test]
async fn vfs_traversal_finds_files_via_list_and_content_scan() {
    let batches = test_vfs_search_with_content(
        "mock://test-root",
        "",
        Some(ContentQuery::new("needle", false, false, false).unwrap()),
        true,
    )
    .await;
    let total: usize = batches.iter().map(|(e, _, _)| e.len()).sum();
    assert_eq!(total, 1, "only b.txt contains 'needle'");
    let names: Vec<_> = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter())
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(names, ["b.txt"]);

    // Verify content matches.
    let b_matches = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter())
        .find(|e| e.name == "b.txt")
        .and_then(|e| e.content_matches.as_ref())
        .expect("b.txt must have content matches");
    assert_eq!(b_matches.len(), 2);
    assert_eq!(b_matches[0].line_number, 1);
    assert_eq!(b_matches[1].line_number, 2);
}

#[tokio::test]
async fn a_provider_with_a_flat_listing_is_searched_page_by_page_without_pruned_folders() {
    let root_uri = "mock://flat-root";
    let provider_id = fm_domain::ProviderId::new("mock");
    let mut provider = MockVfsProvider::with_root(root_uri);
    let file = |path: &str| {
        let name = path.rsplit('/').next().unwrap().to_owned();
        fm_domain::EntrySummary {
            id: fm_domain::EntryId::new(),
            location: fm_domain::Location::new(provider_id.clone(), format!("{root_uri}/{path}")),
            extension: Some("txt".to_owned()),
            kind: EntryKind::File,
            size: Some(1),
            hidden: name.starts_with('.'),
            name,
            modified_at: None,
            created_at: None,
            read_only: false,
            mime_type: None,
            icon_key: None,
            metadata_revision: 0,
            git_status: None,
            availability: None,
            cloud_provider: None,
        }
    };
    provider.flat_listing = Some(vec![
        file("one.txt"),
        file("deep/er/two.txt"),
        file("node_modules/pkg/skipped.txt"),
        file(".hidden/inside.txt"),
        file("three.txt"),
    ]);

    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(provider));
    let engine = SearchEngine::new(store.clone(), events.clone(), providers);
    let subscription = subscribe(&events);
    let mut options = base_options("");
    options.show_hidden = false;
    options.excluded_directory_names = ["node_modules".to_owned()].into();
    let _ = engine.start(
        Uuid::new_v4(),
        vec![fm_domain::Location::new(
            provider_id.clone(),
            root_uri.to_owned(),
        )],
        options,
        EventAudience::Global,
    );
    let batches = tokio::time::timeout(Duration::from_secs(5), collect_batches(subscription))
        .await
        .expect("flat search completes");
    let mut names: Vec<_> = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter())
        .map(|entry| entry.name.clone())
        .collect();
    names.sort();
    assert_eq!(names, ["one.txt", "three.txt", "two.txt"]);
}

#[tokio::test]
async fn a_provider_name_search_is_filtered_locally_and_never_walked() {
    let root_uri = "mock://searchable";
    let provider_id = fm_domain::ProviderId::new("mock");
    let mut provider = MockVfsProvider::with_root(root_uri);
    let item = |path: &str, kind: EntryKind| {
        let name = path.rsplit('/').next().unwrap().to_owned();
        fm_domain::EntrySummary {
            id: fm_domain::EntryId::new(),
            location: fm_domain::Location::new(provider_id.clone(), format!("{root_uri}/{path}")),
            kind,
            size: Some(1),
            hidden: false,
            name,
            extension: None,
            modified_at: None,
            created_at: None,
            read_only: false,
            mime_type: None,
            icon_key: None,
            metadata_revision: 0,
            git_status: None,
            availability: None,
            cloud_provider: None,
        }
    };
    provider.name_search = Some(vec![
        item("Q1 report.txt", EntryKind::File),
        item("Reports", EntryKind::Directory),
        // The service matched this on content, not on its name.
        item("budget.txt", EntryKind::File),
    ]);
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(provider));
    let engine = SearchEngine::new(store.clone(), events.clone(), providers);
    let subscription = subscribe(&events);
    let mut options = base_options("report");
    options.entry_kinds = Vec::new();
    let _ = engine.start(
        Uuid::new_v4(),
        vec![fm_domain::Location::new(
            provider_id.clone(),
            root_uri.to_owned(),
        )],
        options,
        EventAudience::Global,
    );
    let batches = tokio::time::timeout(Duration::from_secs(5), collect_batches(subscription))
        .await
        .expect("search completes");
    let mut names: Vec<_> = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter())
        .map(|entry| entry.name.clone())
        .collect();
    names.sort();
    assert_eq!(names, ["Q1 report.txt", "Reports"]);
}

#[tokio::test]
async fn a_provider_content_search_limits_which_files_are_read() {
    let root_uri = "mock://grepped";
    let provider_id = fm_domain::ProviderId::new("mock");
    let mut provider = MockVfsProvider::with_root(root_uri);
    // `a.txt` contains the needle too, but the provider's search does not name it: a walk
    // would find it, so finding only `b.txt` proves the walk did not happen.
    provider
        .uris_to_content
        .lock()
        .unwrap()
        .insert(format!("{root_uri}/a.txt"), b"a needle\n".to_vec());
    let b_entry = provider
        .uris_to_entries
        .lock()
        .unwrap()
        .0
        .values()
        .flatten()
        .find(|entry| entry.name == "b.txt")
        .cloned()
        .expect("b.txt entry");
    provider.content_search = Some(vec![b_entry]);
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(provider));
    let engine = SearchEngine::new(store.clone(), events.clone(), providers);
    let subscription = subscribe(&events);
    let mut options = base_options("");
    options.content_query = Some(ContentQuery::new("needle", false, false, false).unwrap());
    let _ = engine.start(
        Uuid::new_v4(),
        vec![fm_domain::Location::new(provider_id, root_uri.to_owned())],
        options,
        EventAudience::Global,
    );
    let batches = tokio::time::timeout(Duration::from_secs(5), collect_batches(subscription))
        .await
        .expect("search completes");
    let names: Vec<_> = batches
        .iter()
        .flat_map(|(entries, _, _)| entries.iter())
        .map(|entry| entry.name.clone())
        .collect();
    assert_eq!(names, ["b.txt"]);
}

#[tokio::test]
async fn vfs_traversal_respects_filename_filter() {
    let batches = test_vfs_search_with_content("mock://filter-root", "a.txt", None, true).await;
    let total: usize = batches.iter().map(|(e, _, _)| e.len()).sum();
    assert_eq!(total, 1, "only a.txt should match by filename");
    assert!(
        batches
            .iter()
            .flat_map(|(entries, _, _)| entries.iter())
            .any(|e| e.name == "a.txt")
    );
}

#[tokio::test]
async fn vfs_traversal_skips_hidden_entries_when_disabled() {
    let batches =
        test_vfs_search_with_content("mock://hidden-root", ".secret.txt", None, false).await;
    let total: usize = batches.iter().map(|(entries, _, _)| entries.len()).sum();
    assert_eq!(total, 0);
}

#[tokio::test]
async fn vfs_traversal_handles_unknown_providers_with_warning() {
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let engine = SearchEngine::new(store.clone(), events.clone(), ProviderRegistry::new());
    let subscription = subscribe(&events);

    let unknown_location =
        fm_domain::Location::new(fm_domain::ProviderId::new("unknown"), "unknown://somewhere");
    let search_id = Uuid::new_v4();
    let _ = engine
        .start(
            search_id,
            vec![unknown_location],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: String::new(),
                content_query: None,
                recurse: true,
                show_hidden: true,
                operation_id: None,
                ..base_options("")
            },
            EventAudience::Global,
        )
        .unwrap();

    let batches = tokio::time::timeout(Duration::from_secs(5), collect_batches(subscription))
        .await
        .expect("search must complete");
    let total: usize = batches.iter().map(|(e, _, _)| e.len()).sum();
    let warnings = batches.last().unwrap().2;
    assert_eq!(total, 0, "no matches for unknown provider");
    assert!(warnings >= 1, "unknown provider must produce a warning");
}
