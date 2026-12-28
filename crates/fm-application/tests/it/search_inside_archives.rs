//! Content search reaches into every archive format the archive provider reads (task 0523).

use std::collections::HashSet;
use std::fs;
use std::sync::Arc;

use fm_archive::{ArchiveFileSystemProvider, NoProgress, create_7z_archive};
use fm_domain::{EntryKind, Location};
use fm_events::{BackendEventPayload, EventAudience, EventBus, SubscriptionEvent};
use fm_search::{SearchEngine, SearchOptions, SearchResultsStore};
use fm_vfs::{ContentQuery, ProviderRegistry};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[tokio::test]
async fn a_match_inside_a_7z_archive_is_found_with_its_archive_location() {
    let root = tempfile::tempdir().expect("temporary directory");
    let source = root.path().join("notes");
    fs::create_dir_all(source.join("nested")).expect("source folders");
    fs::write(
        source.join("nested/plan.txt"),
        "first line\nthe Staal order\n",
    )
    .expect("member");
    fs::write(source.join("other.txt"), "nothing to see").expect("member");
    let search_root = root.path().join("search");
    fs::create_dir_all(&search_root).expect("search folder");
    create_7z_archive(
        &search_root.join("bundle.7z"),
        &[source],
        &NoProgress,
        &CancellationToken::new(),
    )
    .expect("7z archive");

    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(ArchiveFileSystemProvider::new()));
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(64);
    let engine = SearchEngine::new(Arc::clone(&store), events.clone(), providers);
    let mut subscription = events.subscribe_all_workspaces(fm_events::SessionId::new("test"), None);
    let search_id = Uuid::new_v4();
    engine
        .start(
            search_id,
            vec![Location::from_native_path(&search_root).expect("absolute path")],
            SearchOptions {
                excluded_file_names: HashSet::new(),
                excluded_directory_names: HashSet::new(),
                filename_query: String::new(),
                filename_mode: None,
                filename_case_sensitive: false,
                content_query: Some(
                    ContentQuery::new("staal", false, false, false).expect("query"),
                ),
                recurse: true,
                show_hidden: true,
                operation_id: None,
                entry_kinds: vec![EntryKind::File],
                mime_types: Vec::new(),
                min_size_bytes: None,
                max_size_bytes: None,
                modified_after: None,
                modified_before: None,
                git_statuses: Vec::new(),
                respect_ignore_files: false,
            },
            EventAudience::Global,
        )
        .expect("search starts");
    loop {
        let SubscriptionEvent::Event(envelope) = subscription.recv().await.expect("event") else {
            continue;
        };
        if matches!(
            envelope.payload,
            BackendEventPayload::SearchResultsBatch {
                is_complete: true,
                ..
            }
        ) {
            break;
        }
    }

    let (entries, _) = store.page(search_id, 0, 50).expect("results");
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].name, "plan.txt");
    assert!(
        entries[0].location.uri.starts_with("archive://")
            && entries[0].location.uri.contains("bundle.7z!"),
        "{}",
        entries[0].location.uri
    );
}
