//! Cancellable recursive filesystem traversal with optional content search
//! (spec §24, task 0089).
//!
//! [`SearchEngine::start`] resolves every root eagerly (so a bad root is
//! rejected synchronously) then hands traversal to either:
//! - A blocking task using `ignore::WalkBuilder` for `file://` roots (optimal
//!   local-filesystem path with `.gitignore` awareness), or
//! - An async task using provider-neutral VFS calls (`list`/`open_read`) for
//!   non-local roots (spec §6, task 0125).
//!
//! Entries are matched and streamed in batches rather than collected into
//! memory, so a 100k-file tree cannot flood the frontend or blow up backend
//! memory.

mod context;
mod flat;
mod indexed;
mod native;
mod summary;
mod vfs;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use fm_domain::{EntryKind, EntrySummary, GitFileStatus, Location, OperationId, ProviderId};
use fm_events::{BackendEventPayload, EventAudience, EventBus, SearchExecutionModePayload};
use fm_search_acceleration::{SearchAcceleration, UnsupportedSearchAccelerator};
use fm_vfs::{ContentQuery, ProviderCapabilities, ProviderRegistry};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::matcher::detect_match_mode;
use crate::store::SearchResultsStore;

use context::{CompletionCoordinator, SearchExecutionTracker, can_accelerate, execution_mode};
use indexed::run_search_indexed;
use native::run_search_native;
use vfs::run_search_vfs;

/// Maximum number of matches buffered before a batch is flushed.
pub(crate) const BATCH_SIZE: usize = 500;
/// Maximum time a partial batch is held before being flushed anyway, so a
/// slow-to-fill search still streams results promptly.
pub(crate) const BATCH_INTERVAL: Duration = Duration::from_millis(100);

/// Errors starting or controlling a search.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    /// No root locations were provided.
    #[error("a search requires at least one root location")]
    NoRoots,
    /// A root location cannot be resolved to a native filesystem path.
    #[error("root location is not addressable on the local filesystem: {0}")]
    InvalidRoot(String),
    /// No search is tracked under this id.
    #[error("no search is tracked with id {0}")]
    NotFound(Uuid),
    /// Content query is invalid (empty or bad regex).
    #[error("invalid content query: {0}")]
    InvalidContentQuery(String),
}

/// Structured predicates that could not be evaluated for a provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnevaluatedPredicate {
    /// File content cannot be read.
    Content,
    /// Git status enrichment is unavailable.
    GitStatus,
    /// Platform tags are unavailable.
    Tags,
    /// Arbitrary metadata lookup is unavailable.
    Metadata,
}

/// Explicit limitations for one provider in a search plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderSearchLimitation {
    /// Provider whose traversal is limited.
    pub provider_id: ProviderId,
    /// Predicates ignored for this provider.
    pub predicates: Vec<UnevaluatedPredicate>,
}

/// Starts and cancels recursive searches (filename and/or content), streaming
/// matches over the event bus as they are found.
#[derive(Clone)]
pub struct SearchEngine {
    store: Arc<SearchResultsStore>,
    events: EventBus,
    providers: ProviderRegistry,
    accelerator: Arc<dyn SearchAcceleration>,
}

/// Location and planned execution mode of a started search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchStart {
    /// Virtual location exposing paged search results.
    pub location: Location,
    /// Planned execution path; final batches reflect an index fallback.
    pub execution_mode: SearchExecutionModePayload,
}

/// Parameters for a search request.
#[derive(Debug, Clone)]
pub struct SearchOptions {
    /// Lowercase filenames or glob patterns excluded from results.
    pub excluded_file_names: HashSet<String>,
    /// Lowercase directory names or glob patterns pruned during traversal.
    pub excluded_directory_names: HashSet<String>,
    /// Filename query. Empty string means "match all filenames".
    pub filename_query: String,
    /// Explicit filename mode; legacy callers use automatic detection.
    pub filename_mode: Option<crate::matcher::MatchMode>,
    /// Whether filename matching preserves case.
    pub filename_case_sensitive: bool,
    /// Optional content query. When present, matching files are scanned for
    /// the content pattern.
    pub content_query: Option<ContentQuery>,
    /// When false, only search the root directories themselves without
    /// descending into subdirectories.
    pub recurse: bool,
    /// When false, hidden files/directories (dotfiles, and anything ignored
    /// by `.gitignore`/`.ignore`) are never descended into or matched,
    /// mirroring the pane's "show hidden files" setting. Defaults to `true`
    /// (search everything) for back-compat with callers that don't set it.
    pub show_hidden: bool,
    /// When present, the engine emits `operation.*` events for progress
    /// tracking in the operation centre.
    pub operation_id: Option<OperationId>,
    /// Accepted entry kinds; empty accepts all.
    pub entry_kinds: Vec<EntryKind>,
    /// Accepted MIME types, supporting a trailing `/*` wildcard.
    pub mime_types: Vec<String>,
    /// Inclusive minimum file size.
    pub min_size_bytes: Option<u64>,
    /// Inclusive maximum file size.
    pub max_size_bytes: Option<u64>,
    /// Inclusive lower modification-time bound.
    pub modified_after: Option<DateTime<Utc>>,
    /// Inclusive upper modification-time bound.
    pub modified_before: Option<DateTime<Utc>>,
    /// Accepted git statuses; empty accepts all known statuses.
    pub git_statuses: Vec<GitFileStatus>,
    /// Skip what `.gitignore`, `.ignore`, `.git/info/exclude` and the global git ignore list
    /// (task 0523). Off by default: a file manager search should find `node_modules`, build output
    /// and `.env` files, not hide them without a word.
    pub respect_ignore_files: bool,
}

impl SearchEngine {
    /// Creates an engine that stores results in `store` and streams batches
    /// over `events`.
    #[must_use]
    pub fn new(
        store: Arc<SearchResultsStore>,
        events: EventBus,
        providers: ProviderRegistry,
    ) -> Self {
        Self::with_accelerator(
            store,
            events,
            providers,
            Arc::new(UnsupportedSearchAccelerator),
        )
    }

    /// Creates an engine with an independently injected optional native index.
    #[must_use]
    pub fn with_accelerator(
        store: Arc<SearchResultsStore>,
        events: EventBus,
        providers: ProviderRegistry,
        accelerator: Arc<dyn SearchAcceleration>,
    ) -> Self {
        Self {
            store,
            events,
            providers,
            accelerator,
        }
    }

    /// Registers an already ranked result page in the ordinary `search://`
    /// store. Semantic retrieval uses this seam so panes, paging, cancellation,
    /// and stable entry navigation do not need a second result system.
    #[must_use]
    pub fn start_materialized(
        &self,
        search_id: Uuid,
        entries: Vec<EntrySummary>,
        audience: EventAudience,
    ) -> SearchStart {
        let payload_entries = entries.iter().cloned().map(Into::into).collect();
        self.store.register(search_id, CancellationToken::new());
        self.store.append(search_id, entries, 0);
        self.events.publish(
            audience,
            BackendEventPayload::SearchResultsBatch {
                search_id,
                entries: payload_entries,
                is_complete: true,
                is_cancelled: false,
                warnings_count: 0,
                skipped_by_ignore_rules: 0,
                execution_mode: SearchExecutionModePayload::Semantic,
            },
        );
        SearchStart {
            location: Location::new(
                ProviderId::new("search"),
                format!("search://local/{search_id}"),
            ),
            execution_mode: SearchExecutionModePayload::Semantic,
        }
    }

    /// Appends ranked entries produced by an external search capability.
    pub fn append_materialized(&self, search_id: Uuid, entries: Vec<EntrySummary>) {
        self.store.append(search_id, entries, 0);
    }

    /// Starts a new cancellable search over `roots` with `options`, publishing
    /// matches to `audience` as they are found.
    ///
    /// `search_id` doubles as the search's `operation_id` (see
    /// [`SearchOptions::operation_id`]) so the generic `/operations/{id}/cancel`
    /// route and the operation centre can address a running search without a
    /// separate id space.
    ///
    /// Returns the virtual `search://local/{searchId}` location and planned
    /// execution mode (spec §24).
    ///
    /// # Errors
    ///
    /// Returns [`SearchError::NoRoots`] if `roots` is empty,
    /// [`SearchError::InvalidRoot`] if a root cannot be resolved, or
    /// [`SearchError::InvalidContentQuery`] if the content query is malformed.
    pub fn start(
        &self,
        search_id: Uuid,
        roots: Vec<Location>,
        options: SearchOptions,
        audience: EventAudience,
    ) -> Result<SearchStart, SearchError> {
        if roots.is_empty() {
            return Err(SearchError::NoRoots);
        }

        // Partition roots into indexed local, recursively searched local, and
        // provider-neutral roots. Native indexes are used only for the narrow
        // literal-name recursive scope their capabilities explicitly advertise.
        let mut root_paths = Vec::new();
        let mut vfs_roots = Vec::new();
        for root in &roots {
            match root.to_native_path() {
                Ok(path) => root_paths.push(path),
                Err(_) => vfs_roots.push(root.clone()),
            }
        }

        let filename_mode = options
            .filename_mode
            .unwrap_or_else(|| detect_match_mode(&options.filename_query));
        let mut indexed_roots = Vec::new();
        let mut recursive_roots = Vec::new();
        for root in root_paths {
            if can_accelerate(&options, filename_mode, &*self.accelerator) {
                indexed_roots.push(root);
            } else {
                recursive_roots.push(root);
            }
        }

        let planned_mode = execution_mode(
            !indexed_roots.is_empty(),
            !recursive_roots.is_empty() || !vfs_roots.is_empty(),
        );
        let execution = Arc::new(SearchExecutionTracker::default());
        let cancellation = CancellationToken::new();
        self.store.register(search_id, cancellation.clone());

        // Count how many traversal paths are active for completion coordination.
        let active_paths = usize::from(!indexed_roots.is_empty())
            + usize::from(!recursive_roots.is_empty())
            + usize::from(!vfs_roots.is_empty());
        let coord = CompletionCoordinator {
            total_paths: active_paths,
            finished_paths: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        };

        // Spawn blocking task for native (file://) roots using WalkBuilder.
        if !recursive_roots.is_empty() {
            let store = Arc::clone(&self.store);
            let events = self.events.clone();
            let options = options.clone();
            let cancellation = cancellation.clone();
            let audience = audience.clone();
            let coord = coord.clone();
            let execution = Arc::clone(&execution);
            let providers = self.providers.clone();
            tokio::task::spawn_blocking(move || {
                run_search_native(
                    search_id,
                    recursive_roots,
                    &options,
                    &cancellation,
                    &store,
                    &events,
                    &audience,
                    coord,
                    execution,
                    planned_mode,
                    true,
                    &providers,
                );
            });
        }

        if !indexed_roots.is_empty() {
            let store = Arc::clone(&self.store);
            let events = self.events.clone();
            let options = options.clone();
            let cancellation = cancellation.clone();
            let audience = audience.clone();
            let coord = coord.clone();
            let execution = Arc::clone(&execution);
            let accelerator = Arc::clone(&self.accelerator);
            let providers = self.providers.clone();
            tokio::task::spawn_blocking(move || {
                run_search_indexed(
                    search_id,
                    indexed_roots,
                    &options,
                    &cancellation,
                    &store,
                    &events,
                    &audience,
                    coord,
                    execution,
                    planned_mode,
                    accelerator,
                    &providers,
                );
            });
        }

        // Spawn async task for VFS (non-local) roots.
        if !vfs_roots.is_empty() {
            let store = Arc::clone(&self.store);
            let events = self.events.clone();
            let providers = self.providers.clone();
            let options = options.clone();
            let cancellation = cancellation.clone();
            let audience = audience.clone();
            let coord = coord.clone();
            let execution = Arc::clone(&execution);
            tokio::spawn(async move {
                run_search_vfs(
                    search_id,
                    vfs_roots,
                    &options,
                    &cancellation,
                    &store,
                    &events,
                    &audience,
                    providers,
                    coord,
                    execution,
                    planned_mode,
                )
                .await;
            });
        }

        let location = Location::new(
            ProviderId::new("search"),
            format!("search://local/{search_id}"),
        );
        Ok(SearchStart {
            location,
            execution_mode: planned_mode,
        })
    }

    /// Requests prompt cancellation of a running search.
    ///
    /// # Errors
    ///
    /// Returns [`SearchError::NotFound`] if no search is tracked with this
    /// id.
    pub fn cancel(&self, search_id: Uuid) -> Result<(), SearchError> {
        self.store
            .cancel(search_id)
            .ok_or(SearchError::NotFound(search_id))
    }

    /// Reports predicates that will be deliberately ignored for each scope
    /// provider, before traversal starts.
    #[must_use]
    pub fn limitations(
        &self,
        roots: &[Location],
        requests_content: bool,
        requests_git_status: bool,
        requests_tags: bool,
        requests_metadata: bool,
    ) -> Vec<ProviderSearchLimitation> {
        let mut by_provider = std::collections::BTreeMap::<String, (ProviderId, Vec<_>)>::new();
        for root in roots {
            let predicates = &mut by_provider
                .entry(root.provider_id.as_str().to_owned())
                .or_insert_with(|| (root.provider_id.clone(), Vec::new()))
                .1;
            if requests_content
                && root.to_native_path().is_err()
                && self
                    .providers
                    .resolve(root)
                    .ok()
                    .and_then(|provider| provider.capabilities_for(root).ok())
                    .is_none_or(|capabilities| !capabilities.contains(ProviderCapabilities::READ))
            {
                predicates.push(UnevaluatedPredicate::Content);
            }
            if requests_git_status {
                predicates.push(UnevaluatedPredicate::GitStatus);
            }
            if requests_tags {
                predicates.push(UnevaluatedPredicate::Tags);
            }
            if requests_metadata {
                predicates.push(UnevaluatedPredicate::Metadata);
            }
        }
        by_provider
            .into_values()
            .filter_map(|(provider_id, mut predicates)| {
                predicates.sort_by_key(|predicate| *predicate as u8);
                predicates.dedup();
                (!predicates.is_empty()).then_some(ProviderSearchLimitation {
                    provider_id,
                    predicates,
                })
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod engine_tests;
#[cfg(test)]
mod engine_tests_1;
#[cfg(test)]
mod engine_tests_2;
#[cfg(test)]
mod engine_tests_3;
