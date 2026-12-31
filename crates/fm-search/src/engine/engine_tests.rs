//! Shared fixtures for the search engine tests (task 0487).

pub(crate) use std::collections::HashSet;
pub(crate) use std::fs;
#[cfg(unix)]
pub(crate) use std::os::unix::fs::{PermissionsExt, symlink};
pub(crate) use std::path::Path;
pub(crate) use std::sync::Arc;
pub(crate) use std::time::{Duration, Instant};

pub(crate) use fm_domain::{EntryId, EntryKind, EntrySummary, Location, OperationId, ProviderId};
pub(crate) use fm_events::{
    BackendEventPayload, EntrySummaryPayload, EventAudience, EventBus, EventSubscription,
    OperationStatePayload, SearchExecutionModePayload, SessionId, SubscriptionEvent,
};
pub(crate) use fm_search_acceleration::{
    LocalPathReference, SearchAcceleration, SearchAccelerationCapabilities,
    SearchAccelerationError, SearchAccelerationPredicate, SearchAccelerationRequest,
    SearchAccelerationResult, SearchAccelerationScope,
};
pub(crate) use fm_vfs::{
    ContentQuery, EntryRef, FileSystemProvider, ListOptions, ProviderCapabilities, ProviderRegistry,
};
pub(crate) use tokio_util::sync::CancellationToken;
pub(crate) use uuid::Uuid;

pub(crate) use crate::store::SearchResultsStore;
pub(crate) use tempfile::tempdir;

pub(crate) use super::{SearchEngine, SearchError, SearchOptions, UnevaluatedPredicate};

pub(crate) fn subscribe(events: &EventBus) -> EventSubscription {
    events.subscribe_all_workspaces(SessionId::new("test"), None)
}

pub(crate) async fn collect_batches(
    mut subscription: EventSubscription,
) -> Vec<(Vec<EntrySummaryPayload>, bool, u32)> {
    let mut batches = Vec::new();
    loop {
        let event = subscription.recv().await.expect("event bus must not close");
        let SubscriptionEvent::Event(envelope) = event else {
            continue;
        };
        let BackendEventPayload::SearchResultsBatch {
            search_id: _,
            entries,
            is_complete,
            warnings_count,
            ..
        } = envelope.payload
        else {
            continue;
        };
        batches.push((entries, is_complete, warnings_count));
        if is_complete {
            return batches;
        }
    }
}

pub(crate) async fn collect_final_execution_mode(
    mut subscription: EventSubscription,
) -> SearchExecutionModePayload {
    loop {
        let event = subscription.recv().await.expect("event bus must not close");
        let SubscriptionEvent::Event(envelope) = event else {
            continue;
        };
        let BackendEventPayload::SearchResultsBatch {
            is_complete,
            execution_mode,
            ..
        } = envelope.payload
        else {
            continue;
        };
        if is_complete {
            return execution_mode;
        }
    }
}

pub(crate) async fn collect_completed_items(
    mut subscription: EventSubscription,
    operation_id: OperationId,
) -> u64 {
    let mut completed_items = 0;
    loop {
        let event = subscription.recv().await.expect("event bus must not close");
        let SubscriptionEvent::Event(envelope) = event else {
            continue;
        };
        match envelope.payload {
            BackendEventPayload::OperationProgress { progress }
                if progress.operation_id == operation_id =>
            {
                completed_items = progress.progress.completed_items;
            }
            BackendEventPayload::OperationStateChanged {
                operation_id: completed_id,
                state: OperationStatePayload::Completed,
            } if completed_id == operation_id => return completed_items,
            _ => {}
        }
    }
}

pub(crate) fn base_options(filename: &str) -> SearchOptions {
    SearchOptions {
        excluded_file_names: HashSet::new(),
        excluded_directory_names: HashSet::new(),
        filename_query: filename.to_owned(),
        filename_mode: None,
        filename_case_sensitive: false,
        content_query: None,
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
    }
}

#[derive(Debug)]
pub(crate) struct FixtureAccelerator {
    pub(crate) results: Vec<SearchAccelerationResult>,
}

impl SearchAcceleration for FixtureAccelerator {
    fn capabilities(&self) -> SearchAccelerationCapabilities {
        SearchAccelerationCapabilities {
            supported_predicates: vec![SearchAccelerationPredicate::NameSubstring],
            supported_scopes: vec![SearchAccelerationScope::RecursiveDirectory],
        }
    }

    fn search(
        &self,
        _request: &SearchAccelerationRequest,
        _cancellation: &CancellationToken,
    ) -> Result<Vec<SearchAccelerationResult>, SearchAccelerationError> {
        Ok(self.results.clone())
    }
}

#[derive(Debug)]
pub(crate) struct WaitingAccelerator;

impl SearchAcceleration for WaitingAccelerator {
    fn capabilities(&self) -> SearchAccelerationCapabilities {
        SearchAccelerationCapabilities {
            supported_predicates: vec![SearchAccelerationPredicate::NameSubstring],
            supported_scopes: vec![SearchAccelerationScope::RecursiveDirectory],
        }
    }

    fn search(
        &self,
        _request: &SearchAccelerationRequest,
        cancellation: &CancellationToken,
    ) -> Result<Vec<SearchAccelerationResult>, SearchAccelerationError> {
        while !cancellation.is_cancelled() {
            std::thread::sleep(Duration::from_millis(1));
        }
        Err(SearchAccelerationError::Cancelled)
    }
}

#[derive(Debug)]
pub(crate) struct UnavailableAccelerator;

impl SearchAcceleration for UnavailableAccelerator {
    fn capabilities(&self) -> SearchAccelerationCapabilities {
        SearchAccelerationCapabilities {
            supported_predicates: vec![SearchAccelerationPredicate::NameSubstring],
            supported_scopes: vec![SearchAccelerationScope::RecursiveDirectory],
        }
    }

    fn search(
        &self,
        _request: &SearchAccelerationRequest,
        _cancellation: &CancellationToken,
    ) -> Result<Vec<SearchAccelerationResult>, SearchAccelerationError> {
        Err(SearchAccelerationError::Unavailable(
            "fixture index is offline".to_owned(),
        ))
    }
}

pub(crate) fn indexed_result(path: &Path, is_alias: bool) -> SearchAccelerationResult {
    SearchAccelerationResult {
        path: LocalPathReference::new(path).expect("fixture path must be absolute"),
        is_alias,
        is_listed_link: false,
    }
}

/// Minimal mock provider for testing VFS traversal.
pub(crate) struct MockVfsProvider {
    pub(crate) uris_to_entries: std::sync::Mutex<(
        std::collections::HashMap<String, Vec<fm_domain::EntrySummary>>,
        fm_domain::ProviderId,
    )>,
    pub(crate) uris_to_content: std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
    /// When set, the provider lists these files flat, two to a page.
    pub(crate) flat_listing: Option<Vec<fm_domain::EntrySummary>>,
    /// When set, the provider answers a name search with these candidates, fuzzily.
    pub(crate) name_search: Option<Vec<fm_domain::EntrySummary>>,
    /// When set, the provider answers a content search with these candidate files.
    pub(crate) content_search: Option<Vec<fm_domain::EntrySummary>>,
}

impl MockVfsProvider {
    pub(crate) fn with_root(root_uri: &str) -> Self {
        let root_id = fm_domain::ProviderId::new("mock");
        let mut files = std::collections::HashMap::new();
        files.insert(
            root_uri.to_string(),
            vec![
                fm_domain::EntrySummary {
                    id: fm_domain::EntryId::new(),
                    location: fm_domain::Location::new(
                        root_id.clone(),
                        format!("{root_uri}/a.txt"),
                    ),
                    name: "a.txt".to_string(),
                    kind: EntryKind::File,
                    size: Some(4),
                    modified_at: None,
                    created_at: None,
                    hidden: false,
                    read_only: false,
                    extension: Some("txt".to_string()),
                    mime_type: None,
                    icon_key: None,
                    metadata_revision: 0,
                    git_status: None,
                    availability: None,
                    cloud_provider: None,
                },
                fm_domain::EntrySummary {
                    id: fm_domain::EntryId::new(),
                    location: fm_domain::Location::new(root_id.clone(), format!("{root_uri}/sub")),
                    name: "sub".to_string(),
                    kind: EntryKind::Directory,
                    size: None,
                    modified_at: None,
                    created_at: None,
                    hidden: false,
                    read_only: false,
                    extension: None,
                    mime_type: None,
                    icon_key: None,
                    metadata_revision: 0,
                    git_status: None,
                    availability: None,
                    cloud_provider: None,
                },
                fm_domain::EntrySummary {
                    id: fm_domain::EntryId::new(),
                    location: fm_domain::Location::new(
                        root_id.clone(),
                        format!("{root_uri}/.secret.txt"),
                    ),
                    name: ".secret.txt".to_string(),
                    kind: EntryKind::File,
                    size: Some(6),
                    modified_at: None,
                    created_at: None,
                    hidden: true,
                    read_only: false,
                    extension: Some("txt".to_string()),
                    mime_type: None,
                    icon_key: None,
                    metadata_revision: 0,
                    git_status: None,
                    availability: None,
                    cloud_provider: None,
                },
            ],
        );
        files.insert(
            format!("{root_uri}/sub"),
            vec![fm_domain::EntrySummary {
                id: fm_domain::EntryId::new(),
                location: fm_domain::Location::new(
                    root_id.clone(),
                    format!("{root_uri}/sub/b.txt"),
                ),
                name: "b.txt".to_string(),
                kind: EntryKind::File,
                size: Some(6),
                modified_at: None,
                created_at: None,
                hidden: false,
                read_only: false,
                extension: Some("txt".to_string()),
                mime_type: None,
                icon_key: None,
                metadata_revision: 0,
                git_status: None,
                availability: None,
                cloud_provider: None,
            }],
        );

        let mut content = std::collections::HashMap::new();
        content.insert(format!("{root_uri}/a.txt"), b"alpha\n".to_vec());
        content.insert(
            format!("{root_uri}/sub/b.txt"),
            b"needle here\nanother needle\n".to_vec(),
        );

        Self {
            uris_to_entries: std::sync::Mutex::new((files, root_id.clone())),
            uris_to_content: std::sync::Mutex::new(content),
            flat_listing: None,
            name_search: None,
            content_search: None,
        }
    }
}

#[async_trait::async_trait]
impl FileSystemProvider for MockVfsProvider {
    fn id(&self) -> fm_domain::ProviderId {
        self.uris_to_entries.lock().unwrap().1.clone()
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::LIST | ProviderCapabilities::READ
    }

    async fn list(
        &self,
        location: &Location,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::DirectoryPage, fm_vfs::VfsError> {
        let entries = self
            .uris_to_entries
            .lock()
            .unwrap()
            .0
            .get(&location.uri)
            .cloned()
            .unwrap_or_default();
        Ok(fm_vfs::DirectoryPage {
            entries,
            total_known_entries: None,
            has_more: false,
            continuation_token: None,
        })
    }

    async fn search_names(
        &self,
        _location: &Location,
        _query: &str,
        _options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<Option<fm_vfs::DirectoryPage>, fm_vfs::VfsError> {
        Ok(self
            .name_search
            .clone()
            .map(|entries| fm_vfs::DirectoryPage {
                entries,
                total_known_entries: None,
                has_more: false,
                continuation_token: None,
            }))
    }

    async fn search_contents(
        &self,
        _location: &Location,
        _needle: &str,
        _case_sensitive: bool,
        _cancellation: CancellationToken,
    ) -> Result<Option<fm_vfs::DirectoryPage>, fm_vfs::VfsError> {
        Ok(self
            .content_search
            .clone()
            .map(|entries| fm_vfs::DirectoryPage {
                entries,
                total_known_entries: None,
                has_more: false,
                continuation_token: None,
            }))
    }

    async fn list_flat(
        &self,
        _location: &Location,
        options: ListOptions,
        _cancellation: CancellationToken,
    ) -> Result<Option<fm_vfs::DirectoryPage>, fm_vfs::VfsError> {
        let Some(all) = &self.flat_listing else {
            return Ok(None);
        };
        let start: usize = options
            .continuation_token
            .as_deref()
            .and_then(|token| token.parse().ok())
            .unwrap_or(0);
        let end = (start + 2).min(all.len());
        Ok(Some(fm_vfs::DirectoryPage {
            entries: all[start..end].to_vec(),
            total_known_entries: None,
            has_more: end < all.len(),
            continuation_token: (end < all.len()).then(|| end.to_string()),
        }))
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderReadStream, fm_vfs::VfsError> {
        let content = self
            .uris_to_content
            .lock()
            .unwrap()
            .get(&entry.location.uri)
            .cloned()
            .unwrap_or_default();
        let reader = std::io::Cursor::new(content);
        Ok(Box::pin(reader))
    }

    async fn metadata(
        &self,
        _entry: &EntryRef,
        _cancellation: CancellationToken,
    ) -> Result<fm_domain::EntryMetadata, fm_vfs::VfsError> {
        unimplemented!("mock provider does not support metadata")
    }

    async fn create_directory(
        &self,
        _location: &Location,
        _name: &str,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::EntryRef, fm_vfs::VfsError> {
        unimplemented!("mock provider does not support create_directory")
    }

    async fn rename(
        &self,
        _source: &EntryRef,
        _destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::EntryRef, fm_vfs::VfsError> {
        unimplemented!("mock provider does not support rename")
    }

    async fn remove(
        &self,
        _entry: &EntryRef,
        _options: fm_vfs::RemoveOptions,
        _cancellation: CancellationToken,
    ) -> Result<(), fm_vfs::VfsError> {
        unimplemented!("mock provider does not support remove")
    }

    async fn open_write(
        &self,
        _destination: &Location,
        _options: fm_vfs::WriteOptions,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderWriteStream, fm_vfs::VfsError> {
        unimplemented!("mock provider does not support open_write")
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, fm_vfs::VfsError> {
        unimplemented!("mock provider does not support watch")
    }
}

/// Helper to test VFS search with a mock provider registered.
pub(crate) async fn test_vfs_search_with_content(
    root_uri: &str,
    filename_query: &str,
    content_query: Option<ContentQuery>,
    show_hidden: bool,
) -> Vec<(Vec<EntrySummaryPayload>, bool, u32)> {
    let store = Arc::new(SearchResultsStore::new());
    let events = EventBus::new(16);
    let mut providers = ProviderRegistry::new();
    providers.register(Arc::new(MockVfsProvider::with_root(root_uri)));
    let engine = SearchEngine::new(store.clone(), events.clone(), providers);
    let subscription = subscribe(&events);

    let root_location =
        fm_domain::Location::new(fm_domain::ProviderId::new("mock"), root_uri.to_string());
    let search_id = Uuid::new_v4();
    let _ = engine.start(
        search_id,
        vec![root_location],
        SearchOptions {
            excluded_file_names: HashSet::new(),
            excluded_directory_names: HashSet::new(),
            filename_query: filename_query.to_string(),
            content_query,
            recurse: true,
            show_hidden,
            operation_id: None,
            ..base_options("")
        },
        EventAudience::Global,
    );

    // Give it time to complete.
    tokio::time::timeout(Duration::from_secs(5), collect_batches(subscription))
        .await
        .expect("VFS search must complete promptly")
}
