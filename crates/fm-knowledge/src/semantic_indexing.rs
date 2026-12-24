//! One-shot host-side semantic indexing orchestration.
//!
//! This capability is deliberately invoked explicitly by a trusted host. It
//! enumerates only an already-enrolled root, retains provider locations in the
//! host catalog, and sends the isolated worker opaque scope metadata plus
//! bounded file bytes.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::SeekFrom;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use fm_domain::{
    EntryId, EntryKind, EntrySummary, GitFileStatus, Location, LocationError, WorkspaceId,
};
use fm_events::{BackendEventPayload, EventAudience, EventBus};
use fm_semantic_conversion::{
    DEFAULT_JSONL_WINDOW_BYTES, DEFAULT_JSONL_WINDOW_LINES, JsonlWindower,
};
use fm_semantic_library::{
    ContentFingerprint, EligibilityCandidate, EligibilityEntryKind, EligibilityReason,
    GemmaMediaSelection, OccurrenceId, OccurrenceScope, RootId,
};
use fm_semantic_worker::ingestion::JsonlWindowSet;
use fm_vcs_status::{GitIgnoreError, ignored_entries};
use fm_vfs::{
    DirectoryPage, EntryRef, FileSystemProvider, ListOptions, ProviderCapabilities,
    ProviderRegistry, VfsError,
};
use sha2::{Digest, Sha256};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::semantic::{
    DocumentId, DocumentIngestion, LibraryId, PdfStreamIngestion, SemanticError,
    SemanticIngestionState, SemanticOperationId, SemanticScope, SemanticService, TenantId,
};
use crate::semantic_library::{
    FeedDecisionScope, SemanticAccessContext, SemanticEligibilityReasonCount, SemanticFailedSource,
    SemanticFeedCandidate, SemanticIndexingObservation, SemanticLibraryError,
    SemanticLibraryService, SemanticLibraryStatus, SemanticRootAvailability,
};

const PAGE_SIZE: usize = 128;
const MAX_ENTRIES: u64 = 100_000;
const MAX_DIRECTORIES: u64 = 10_000;
const MAX_RECURSION_DEPTH: u16 = 64;
const MAX_FAILURE_DETAILS: usize = 16;
const MAX_INVALID_FACET_KEYS: usize = 64;
/// Bytes requested from the provider per read while windowing JSON Lines.
const JSONL_READ_CHUNK_BYTES: usize = 256 * 1024;
const MAX_FAILURE_DETAIL_CHARS: usize = 512;
pub(crate) const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
const INGESTION_POLL_INTERVAL: Duration = Duration::from_millis(25);
// Ingestion without PDF images has a total deadline. For consented PDF
// images this is an idle deadline, renewed only by durable worker progress.
const INGESTION_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Outcome of one complete root enumeration and worker feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticIndexingReport {
    /// Worker tenants populated by the reconciliation.
    ///
    /// Desktop search uses each attached workspace UUID as its tenant. A
    /// server library retains its authenticated tenant across workspaces.
    pub tenant_ids: Vec<String>,
    /// Active immutable semantic library identity.
    pub library_id: String,
    /// Reconciled enrolled root.
    pub root_id: RootId,
    /// Regular files admitted and recorded in the host catalog.
    pub observed_files: u64,
    /// Workspace-scoped worker occurrences successfully ingested.
    pub ingested_occurrences: u64,
    /// Workspace-scoped occurrences whose worker ingestion job failed.
    pub failed_occurrences: u64,
    /// Sanitized reasons for worker failures, including page-local PDF limits.
    pub failure_details: Vec<String>,
    /// Additional or overlong failure reasons were not retained in this report.
    pub failure_details_truncated: bool,
    /// Completed PDF jobs with non-fatal image/page evidence omissions.
    pub coverage_details: Vec<String>,
    /// Invalid JSON Lines facet values from the latest reconciliation, grouped by key.
    pub invalid_facet_counts: BTreeMap<String, u64>,
    /// Whether invalid facet keys were omitted because the diagnostic cap was reached.
    pub invalid_facet_counts_truncated: bool,
    /// Additional or overlong coverage reasons were not retained.
    pub coverage_details_truncated: bool,
    /// Workspace-scoped occurrences intentionally excluded during conversion.
    pub excluded_occurrences: u64,
    /// Actionable, sanitized reasons for conversion-time exclusions.
    pub exclusion_details: Vec<String>,
    /// Source files whose latest completed reconciliation requires OCR.
    pub ocr_required_files: Vec<Location>,
    /// Source files that failed to index, one entry per file however many workspaces it reached.
    pub failed_sources: Vec<SemanticFailedSource>,
    /// Entries rejected by the curated eligibility policy.
    pub skipped_reason_counts: Vec<SemanticEligibilityReasonCount>,
    /// Files that could not be read; their previous index is retained.
    pub unreadable_files: u64,
    /// Subdirectories that could not be listed; their previous index is
    /// retained.
    pub unreadable_directories: u64,
    /// Newly committed complete reconciliation generation.
    pub reconciliation_generation: u64,
}

/// Typed failures from explicit one-shot semantic indexing.
#[derive(Debug, Error)]
pub enum SemanticIndexingError {
    /// Durable consent/catalog state rejected the operation.
    #[error(transparent)]
    Library(#[from] SemanticLibraryError),
    /// A provider failed while listing or reading the enrolled root.
    #[error(transparent)]
    Provider(#[from] VfsError),
    /// Local path could not be translated for repository ignore evaluation.
    #[error(transparent)]
    Location(#[from] LocationError),
    /// Repository ignore rules could not be evaluated.
    #[error(transparent)]
    GitIgnore(#[from] GitIgnoreError),
    /// The semantic worker rejected ingestion or job polling.
    #[error(transparent)]
    Semantic(#[from] SemanticError),
    /// The requested root is not enrolled.
    #[error("semantic root is not enrolled")]
    RootNotFound,
    /// The root is enrolled but currently unavailable.
    #[error("semantic root is currently unavailable")]
    RootUnavailable,
    /// Ingestion is paused by the durable semantic-library state.
    #[error("semantic indexing is paused")]
    Paused,
    /// A traversal, read, or completion deadline exceeded its hard bound.
    #[error("semantic indexing limit exceeded: {0}")]
    LimitExceeded(&'static str),
    /// A provider returned an invalid paging response.
    #[error("semantic provider returned an invalid directory page")]
    InvalidProviderPage,
    /// The caller cancelled the reconciliation.
    #[error("semantic indexing was cancelled")]
    Cancelled,
}

/// Clears the JSON Lines feed progress when its file is done, however it ends.
struct FeedProgressGuard<'a>(&'a AtomicU64);

impl Drop for FeedProgressGuard<'_> {
    fn drop(&mut self) {
        self.0.store(0, Ordering::Relaxed);
    }
}

/// Bounded invalid-facet diagnostics retained for one root.
#[derive(Debug, Clone, Default)]
struct InvalidFacetDiagnostics {
    counts: BTreeMap<String, u64>,
    truncated: bool,
}

/// Deep application capability coordinating VFS, catalog, and worker state.
pub struct SemanticIndexingService {
    providers: ProviderRegistry,
    events: EventBus,
    reconciling: AtomicBool,
    scanned_entries: AtomicU64,
    /// Windows fed so far and in total for the JSON Lines file being indexed (0 when none), so
    /// progress can show how far a very large feed is instead of a count that never moves.
    feed_done: AtomicU64,
    feed_total: AtomicU64,
    /// Files of the running scan handled so far, and the root's file count at its previous scan.
    scan_files: AtomicU64,
    scan_expected: AtomicU64,
    semantic: std::sync::RwLock<SemanticService>,
    ocr_required_files: std::sync::RwLock<BTreeMap<RootId, Vec<Location>>>,
    failed_sources: std::sync::RwLock<BTreeMap<RootId, Vec<SemanticFailedSource>>>,
    invalid_facet_diagnostics: std::sync::RwLock<BTreeMap<RootId, InvalidFacetDiagnostics>>,
    skipped_files: std::sync::RwLock<BTreeMap<RootId, BTreeMap<EligibilityReason, Vec<Location>>>>,
    run_lock: tokio::sync::Mutex<()>,
    jsonl_windows: std::sync::RwLock<(usize, u32)>,
    /// Workspaces that receive roots enrolled for every workspace.
    all_workspaces: std::sync::RwLock<Vec<WorkspaceId>>,
    /// User limit on a source file's size in bytes; `0` means no limit.
    source_limit: AtomicU64,
}

struct ReconciliationGuard<'a>(&'a AtomicBool);

impl Drop for ReconciliationGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl SemanticIndexingService {
    /// Builds an indexing service over the provider registry and event bus.
    pub fn new(providers: ProviderRegistry, events: EventBus) -> Self {
        Self {
            providers,
            events,
            reconciling: AtomicBool::new(false),
            scanned_entries: AtomicU64::new(0),
            feed_done: AtomicU64::new(0),
            feed_total: AtomicU64::new(0),
            scan_files: AtomicU64::new(0),
            scan_expected: AtomicU64::new(0),
            semantic: std::sync::RwLock::new(SemanticService::unavailable()),
            ocr_required_files: std::sync::RwLock::new(BTreeMap::new()),
            failed_sources: std::sync::RwLock::new(BTreeMap::new()),
            invalid_facet_diagnostics: std::sync::RwLock::new(BTreeMap::new()),
            skipped_files: std::sync::RwLock::new(BTreeMap::new()),
            run_lock: tokio::sync::Mutex::new(()),
            jsonl_windows: std::sync::RwLock::new((
                DEFAULT_JSONL_WINDOW_BYTES,
                DEFAULT_JSONL_WINDOW_LINES,
            )),
            all_workspaces: std::sync::RwLock::new(Vec::new()),
            source_limit: AtomicU64::new(MAX_SOURCE_BYTES),
        }
    }

    /// Sets the user's source-size limit in MiB; `0` removes it.
    pub fn set_max_source_mib(&self, mib: u32) {
        self.source_limit
            .store(u64::from(mib) * 1024 * 1024, Ordering::Relaxed);
    }

    /// The user's source-size limit in bytes (`u64::MAX` when unlimited).
    fn user_source_limit(&self) -> u64 {
        match self.source_limit.load(Ordering::Relaxed) {
            0 => u64::MAX,
            limit => limit,
        }
    }

    /// Overrides the byte and line limits of one JSON Lines window.
    pub fn set_jsonl_windows(&self, bytes: usize, lines: u32) {
        *self
            .jsonl_windows
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = (bytes.max(1), lines.max(1));
    }

    fn jsonl_windower(&self) -> JsonlWindower {
        let (bytes, lines) = *self
            .jsonl_windows
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        JsonlWindower::new(bytes, lines)
    }

    /// The files of a root that need OCR before they can be indexed.
    pub fn ocr_required_files(&self, root_id: RootId) -> Vec<Location> {
        self.ocr_required_files
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&root_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Files the last reconciliation failed to index.
    pub fn failed_sources(&self, root_id: RootId) -> Vec<SemanticFailedSource> {
        self.failed_sources
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&root_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Invalid facet values recorded by the last reconciliation of one root.
    pub fn invalid_facet_counts(&self, root_id: RootId) -> BTreeMap<String, u64> {
        self.invalid_facet_diagnostics
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&root_id)
            .map(|diagnostics| diagnostics.counts.clone())
            .unwrap_or_default()
    }

    /// Whether invalid facet keys were omitted from the last root reconciliation.
    pub fn invalid_facet_counts_truncated(&self, root_id: RootId) -> bool {
        self.invalid_facet_diagnostics
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&root_id)
            .is_some_and(|diagnostics| diagnostics.truncated)
    }

    /// Forgets the recorded failures of a root so the user can accept them; the next
    /// reconciliation records any file that still fails.
    pub fn dismiss_failed_sources(&self, root_id: RootId) {
        self.failed_sources
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&root_id);
    }

    /// Files the last reconciliation skipped, per reason, capped per reason.
    pub fn skipped_files(&self, root_id: RootId) -> Vec<(EligibilityReason, Vec<Location>)> {
        self.skipped_files
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&root_id)
            .map(|reasons| {
                reasons
                    .iter()
                    .map(|(reason, files)| (*reason, files.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Changes Gemma's optional media consent without replacing its text index.
    ///
    /// A running worker has its media encoders fixed at launch. Retire it after
    /// the durable change so the next request launches with current consent, then
    /// index the media kinds the change newly permits.
    pub async fn apply_gemma_media_change(
        &self,
        library: Arc<SemanticLibraryService>,
        access: &SemanticAccessContext,
        media: fm_semantic_library::GemmaMediaSelection,
        expected_revision: u64,
        confirm_removal: bool,
    ) -> Result<SemanticLibraryStatus, SemanticLibraryError> {
        let previous = library
            .status(access)?
            .gemma_media
            .ok_or(SemanticLibraryError::InvalidRequest)?;
        let status =
            library.update_gemma_media(access, media, expected_revision, confirm_removal)?;
        if status.revision != expected_revision {
            self.semantic_service()
                .restart(Duration::from_secs(5))
                .await
                .map_err(|_| SemanticLibraryError::StateUnavailable)?;
            if previous.images && !media.images
                || previous.audio && !media.audio
                || previous.video && !media.video
            {
                // Health opens the replacement worker. Its startup transaction
                // removes revoked catalog records and drains the durable Zvec
                // deletion ledger before it accepts queries. A failure must
                // never return a success status while cleanup is still owed.
                self.semantic_service()
                    .health()
                    .await
                    .map_err(|_| SemanticLibraryError::Cleanup)?;
            }
        }
        let added = fm_semantic_library::GemmaMediaSelection {
            images: media.images && !previous.images,
            audio: media.audio && !previous.audio,
            video: media.video && !previous.video,
        };
        if added.images || added.audio || added.video {
            for root in &status.roots {
                if !matches!(
                    root.availability,
                    crate::semantic_library::SemanticRootAvailability::Available
                ) {
                    continue;
                }
                let root_id = root
                    .id
                    .parse()
                    .map_err(|_| SemanticLibraryError::InvalidRequest)?;
                let report = self
                    .index_added_media(
                        Arc::clone(&library),
                        access,
                        root_id,
                        added,
                        tokio_util::sync::CancellationToken::new(),
                    )
                    .await
                    .map_err(|error| {
                        tracing::warn!(%error, "newly permitted Gemma media indexing could not complete");
                        SemanticLibraryError::StateUnavailable
                    })?;
                if report.failed_occurrences != 0 || report.unreadable_files != 0 {
                    return Err(SemanticLibraryError::StateUnavailable);
                }
            }
        }
        Ok(status)
    }

    fn semantic_service(&self) -> SemanticService {
        self.semantic
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Points indexing at a replacement semantic service.
    pub fn set_semantic(&self, semantic: SemanticService) {
        *self
            .semantic
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = semantic;
    }

    /// Replaces the persistent workspaces that receive all-workspace roots.
    pub fn set_all_workspaces(&self, workspaces: Vec<WorkspaceId>) {
        *self
            .all_workspaces
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = workspaces;
    }

    /// Whether a reconciliation run is in progress.
    pub fn is_reconciling(&self) -> bool {
        self.reconciling.load(Ordering::SeqCst)
    }

    /// Enumerates, feeds, waits for, and commits one enrolled root.
    pub async fn reconcile(
        &self,
        library: Arc<SemanticLibraryService>,
        access: &SemanticAccessContext,
        root_id: RootId,
        cancellation: CancellationToken,
    ) -> Result<SemanticIndexingReport, SemanticIndexingError> {
        let _run = self.run_lock.lock().await;
        self.reconciling.store(true, Ordering::SeqCst);
        let _active = ReconciliationGuard(&self.reconciling);
        self.scanned_entries.store(0, Ordering::Relaxed);
        self.feed_done.store(0, Ordering::Relaxed);
        self.feed_total.store(0, Ordering::Relaxed);
        self.scan_files.store(0, Ordering::Relaxed);
        self.scan_expected.store(
            library.known_root_files(access, root_id).unwrap_or(0),
            Ordering::Relaxed,
        );
        let job_id = format!("root:{root_id}");
        self.publish_progress(&job_id, "reconciling", 0, 0);
        let work = self.reconcile_root(library, access, root_id, cancellation, None);
        tokio::pin!(work);
        let mut heartbeat = interval_at(
            Instant::now() + Duration::from_secs(1),
            Duration::from_secs(1),
        );
        heartbeat.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let result = loop {
            tokio::select! {
                result = &mut work => break result,
                _ = heartbeat.tick() => self.publish_progress(
                    &job_id,
                    "reconciling",
                    self.scanned_entries.load(Ordering::Relaxed),
                    0,
                ),
            }
        };
        self.publish_progress(
            &job_id,
            match &result {
                // Per-file failures are reported in the folder's details, not as a running
                // activity: the pass itself finished.
                Ok(_) => "complete",
                Err(SemanticIndexingError::Cancelled) => "cancelled",
                Err(_) => "failed",
            },
            self.scanned_entries.load(Ordering::Relaxed),
            match &result {
                // Counted in sources, the same unit the settings list shows.
                Ok(report) => report.failed_sources.len() as u64,
                Err(_) => 1,
            },
        );
        result
    }

    fn publish_progress(&self, job_id: &str, stage: &str, completed: u64, errors: u64) {
        // While a JSON Lines feed is being indexed, report its windows (done of total).
        let total = self.feed_total.load(Ordering::Relaxed);
        let files = self.scan_files.load(Ordering::Relaxed);
        let expected = self.scan_expected.load(Ordering::Relaxed);
        let (completed, total) = if total > 0 && stage == "reconciling" {
            (self.feed_done.load(Ordering::Relaxed), total)
        } else if stage == "reconciling" && files > 0 && files <= expected {
            // Measured against what the previous scan found; a folder that grew past that falls
            // back to the plain count of entries scanned.
            (files, expected)
        } else {
            (completed, 0)
        };
        self.events.publish(
            EventAudience::Global,
            BackendEventPayload::SemanticIngestionProgress {
                job_id: job_id.to_owned(),
                stage: stage.to_owned(),
                completed,
                total,
                errors,
            },
        );
    }

    /// Scans only newly permitted modalities; existing text and media files
    /// never need their vectors regenerated. PDF is revisited only for roots
    /// that separately opted in to page images.
    pub(crate) async fn index_added_media(
        &self,
        library: Arc<SemanticLibraryService>,
        access: &SemanticAccessContext,
        root_id: RootId,
        media: GemmaMediaSelection,
        cancellation: CancellationToken,
    ) -> Result<SemanticIndexingReport, SemanticIndexingError> {
        let _run = self.run_lock.lock().await;
        self.reconcile_root(library, access, root_id, cancellation, Some(media))
            .await
    }

    async fn reconcile_root(
        &self,
        library: Arc<SemanticLibraryService>,
        access: &SemanticAccessContext,
        root_id: RootId,
        cancellation: CancellationToken,
        added_media: Option<GemmaMediaSelection>,
    ) -> Result<SemanticIndexingReport, SemanticIndexingError> {
        check_cancelled(&cancellation)?;

        let (context, provider, semantic) =
            self.resolve_root_context(&library, access, root_id).await?;
        let library_id = context.library_id.clone();

        // A root can be one file (a JSON Lines feed enrolled from its context menu).
        let single_file = if context.recursive {
            None
        } else {
            root_file_entry(provider.as_ref(), &context.location, &cancellation).await
        };
        let mut pending = VecDeque::from([(context.location.clone(), 0_u16)]);
        let mut directory_count = 0_u64;
        let mut entry_count = 0_u64;
        let mut observed = BTreeSet::new();
        let mut observed_files = 0_u64;
        let mut ingested_occurrences = 0_u64;
        let mut failed_occurrences = 0_u64;
        let mut failure_details = BTreeSet::new();
        let mut failure_details_truncated = false;
        let mut coverage_details = BTreeSet::new();
        let mut coverage_details_truncated = false;
        let mut invalid_facet_counts = BTreeMap::new();
        let mut invalid_facet_counts_truncated = false;
        let mut excluded_occurrences = 0_u64;
        let mut exclusion_details = BTreeSet::new();
        let mut ocr_required_files = Vec::new();
        let mut failed_sources = Vec::new();
        let mut skipped = BTreeMap::<EligibilityReason, u64>::new();
        let mut skipped_files = BTreeMap::<EligibilityReason, Vec<Location>>::new();
        let mut preserved = Vec::new();
        let mut unreadable_files = 0_u64;
        let mut unreadable_directories = 0_u64;

        while let Some((directory, depth)) = pending.pop_front() {
            check_cancelled(&cancellation)?;
            directory_count = directory_count.saturating_add(1);
            if directory_count > MAX_DIRECTORIES {
                return Err(SemanticIndexingError::LimitExceeded("directory count"));
            }
            let mut continuation_token = None;
            let mut seen_tokens = BTreeSet::new();
            loop {
                let listed = match (&single_file, depth) {
                    (Some(entry), 0) => Ok(DirectoryPage {
                        entries: vec![entry.clone()],
                        total_known_entries: Some(1),
                        has_more: false,
                        continuation_token: None,
                    }),
                    _ => {
                        provider
                            .list(
                                &directory,
                                ListOptions {
                                    page_size: PAGE_SIZE,
                                    continuation_token: continuation_token.clone(),
                                },
                                cancellation.child_token(),
                            )
                            .await
                    }
                };
                let mut page = match listed {
                    Ok(page) => page,
                    Err(error) if depth > 0 && is_entry_local_failure(&error) => {
                        tracing::debug!(%error, "semantic reconciliation skipped an unreadable directory");
                        unreadable_directories = unreadable_directories.saturating_add(1);
                        preserved.push(directory.clone());
                        break;
                    }
                    Err(error) => return Err(error.into()),
                };
                if page.entries.len() > PAGE_SIZE {
                    return Err(SemanticIndexingError::InvalidProviderPage);
                }
                if single_file.is_none() {
                    annotate_git_ignored(&directory, &mut page.entries).await?;
                }
                for entry in page.entries {
                    check_cancelled(&cancellation)?;
                    entry_count = entry_count.saturating_add(1);
                    self.scanned_entries.store(entry_count, Ordering::Relaxed);
                    if entry_count > MAX_ENTRIES {
                        return Err(SemanticIndexingError::LimitExceeded("entry count"));
                    }
                    let candidate = eligibility_candidate(entry.clone());
                    let plan = library.worker_feed_plan_with_pdf_limit(
                        access,
                        &[SemanticFeedCandidate { root_id, candidate }],
                        context.max_pdf_source_bytes,
                        context.max_source_bytes,
                        FeedDecisionScope::None,
                    )?;
                    for count in plan.skipped_reason_counts {
                        *skipped.entry(count.reason).or_insert(0) += count.count;
                        if entry.kind == EntryKind::File {
                            record_skipped_file(&mut skipped_files, count.reason, &entry.location);
                        }
                    }
                    if plan.eligible_locations.first() != Some(&entry.location) {
                        continue;
                    }
                    match entry.kind {
                        EntryKind::Directory if context.recursive => {
                            let next_depth = depth.saturating_add(1);
                            if next_depth > MAX_RECURSION_DEPTH {
                                return Err(SemanticIndexingError::LimitExceeded(
                                    "recursion depth",
                                ));
                            }
                            pending.push_back((entry.location, next_depth));
                        }
                        EntryKind::Directory | EntryKind::Symlink => {}
                        EntryKind::File => {
                            if let Some(media) = added_media {
                                let mime = media_type(&entry);
                                let selected = (media.images
                                    && (mime.is_some_and(|mime| mime.starts_with("image/"))
                                        || (context.pdf_images_enabled
                                            && mime == Some("application/pdf"))))
                                    || (media.audio
                                        && mime.is_some_and(|mime| mime.starts_with("audio/")))
                                    || (media.video
                                        && mime.is_some_and(|mime| mime.starts_with("video/")));
                                if !selected {
                                    continue;
                                }
                            }
                            // Reading a cloud placeholder downloads it, which a background scan
                            // must not do. What was indexed from it before is kept.
                            if provider.is_online_only(&entry.location).await {
                                *skipped.entry(EligibilityReason::OnlineOnly).or_insert(0) += 1;
                                record_skipped_file(
                                    &mut skipped_files,
                                    EligibilityReason::OnlineOnly,
                                    &entry.location,
                                );
                                preserved.push(entry.location.clone());
                                continue;
                            }
                            match self
                                .ingest_entry(EntryIngestRequest {
                                    library: &library,
                                    access,
                                    context: &context,
                                    provider: provider.as_ref(),
                                    entry: &entry,
                                    semantic: &semantic,
                                    cancellation: &cancellation,
                                })
                                .await?
                            {
                                EntryIngestOutcome::Oversized => {
                                    *skipped.entry(EligibilityReason::Oversized).or_insert(0) += 1;
                                    record_skipped_file(
                                        &mut skipped_files,
                                        EligibilityReason::Oversized,
                                        &entry.location,
                                    );
                                }
                                EntryIngestOutcome::Ineligible => {}
                                EntryIngestOutcome::Unreadable(error) => {
                                    tracing::debug!(%error, "semantic reconciliation skipped an unreadable file");
                                    unreadable_files = unreadable_files.saturating_add(1);
                                    preserved.push(entry.location.clone());
                                }
                                EntryIngestOutcome::Ingested(report) => {
                                    observed.insert(report.occurrence_id);
                                    observed_files = observed_files.saturating_add(1);
                                    self.scan_files.store(observed_files, Ordering::Relaxed);
                                    ingested_occurrences =
                                        ingested_occurrences.saturating_add(report.ingested);
                                    failed_occurrences =
                                        failed_occurrences.saturating_add(report.failed);
                                    // One source per file, however many workspaces it reached.
                                    if report.failed > 0 {
                                        failed_sources.push(SemanticFailedSource {
                                            location: entry.location.clone(),
                                            reason: report
                                                .failure_details
                                                .first()
                                                .cloned()
                                                .unwrap_or_else(|| "indexing failed".to_owned()),
                                        });
                                    }
                                    // A JSON Lines file the worker declined to index is not a quiet
                                    // success: it would show "0 documents" with nothing to explain
                                    // it, so the worker's reason is listed as the failure.
                                    if report.failed == 0
                                        && report.ingested == 0
                                        && report.excluded > 0
                                        && media_type(&entry) == Some(NDJSON_MEDIA_TYPE)
                                    {
                                        failed_occurrences = failed_occurrences.saturating_add(1);
                                        failed_sources.push(SemanticFailedSource {
                                            location: entry.location.clone(),
                                            reason: report
                                                .exclusion_details
                                                .first()
                                                .cloned()
                                                .unwrap_or_else(|| "not indexed".to_owned()),
                                        });
                                    }
                                    invalid_facet_counts_truncated |=
                                        report.invalid_facet_counts_truncated;
                                    invalid_facet_counts_truncated |= merge_invalid_facet_counts(
                                        &mut invalid_facet_counts,
                                        report.invalid_facet_counts,
                                    );
                                    for detail in report.failure_details {
                                        retain_failure_detail(
                                            &mut failure_details,
                                            &mut failure_details_truncated,
                                            &detail,
                                        );
                                    }
                                    for detail in report.coverage_details {
                                        retain_failure_detail(
                                            &mut coverage_details,
                                            &mut coverage_details_truncated,
                                            &detail,
                                        );
                                    }
                                    excluded_occurrences =
                                        excluded_occurrences.saturating_add(report.excluded);
                                    for detail in report.exclusion_details {
                                        exclusion_details.insert(detail);
                                    }
                                    if report.requires_ocr {
                                        ocr_required_files.push(entry.location.clone());
                                    }
                                }
                            }
                        }
                    }
                }
                if !page.has_more {
                    break;
                }
                let next = page
                    .continuation_token
                    .ok_or(SemanticIndexingError::InvalidProviderPage)?;
                if !seen_tokens.insert(next.clone()) {
                    return Err(SemanticIndexingError::InvalidProviderPage);
                }
                continuation_token = Some(next);
            }
        }

        check_cancelled(&cancellation)?;
        let reconciliation_generation = if added_media.is_some() {
            library
                .status(access)?
                .roots
                .iter()
                .find(|root| root.id == root_id.to_string())
                .map_or(0, |root| root.reconciliation_generation)
        } else {
            let generation = library.complete_reconciliation_preserving(
                access, root_id, &observed, &preserved, &skipped,
            )?;
            self.ocr_required_files
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(root_id, ocr_required_files.clone());
            self.failed_sources
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(root_id, failed_sources.clone());
            self.skipped_files
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(root_id, skipped_files);
            generation
        };
        if added_media.is_none() {
            self.invalid_facet_diagnostics
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(
                    root_id,
                    InvalidFacetDiagnostics {
                        counts: invalid_facet_counts.clone(),
                        truncated: invalid_facet_counts_truncated,
                    },
                );
        }
        let tenant_ids = match access {
            SemanticAccessContext::Host => context
                .workspace_ids
                .iter()
                .map(ToString::to_string)
                .collect(),
            SemanticAccessContext::Server(_) => vec![access.tenant_id()?],
            SemanticAccessContext::Anonymous => {
                return Err(SemanticLibraryError::AccessDenied.into());
            }
        };
        Ok(SemanticIndexingReport {
            tenant_ids,
            library_id,
            root_id,
            observed_files,
            ingested_occurrences,
            failed_occurrences,
            failure_details: failure_details.into_iter().collect(),
            failure_details_truncated,
            coverage_details: coverage_details.into_iter().collect(),
            coverage_details_truncated,
            invalid_facet_counts,
            invalid_facet_counts_truncated,
            excluded_occurrences,
            exclusion_details: exclusion_details.into_iter().collect(),
            ocr_required_files,
            failed_sources,
            skipped_reason_counts: skipped
                .into_iter()
                .map(|(reason, count)| SemanticEligibilityReasonCount { reason, count })
                .collect(),
            unreadable_files,
            unreadable_directories,
            reconciliation_generation,
        })
    }

    /// Resolves the shared per-root ingestion context, provider, and semantic
    /// service, mirroring the checks the full reconciliation performs before
    /// enumeration. Both root reconciliation and single-file OCR remediation
    /// use it so they agree on eligibility scope, budgets, and authority.
    async fn resolve_root_context(
        &self,
        library: &SemanticLibraryService,
        access: &SemanticAccessContext,
        root_id: RootId,
    ) -> Result<
        (
            RootIngestContext,
            Arc<dyn FileSystemProvider>,
            SemanticService,
        ),
        SemanticIndexingError,
    > {
        let status = library.status(access)?;
        if status.paused {
            return Err(SemanticIndexingError::Paused);
        }
        let root = status
            .roots
            .into_iter()
            .find(|candidate| candidate.id == root_id.to_string())
            .ok_or(SemanticIndexingError::RootNotFound)?;
        if root.availability != SemanticRootAvailability::Available {
            return Err(SemanticIndexingError::RootUnavailable);
        }
        let library_id = status
            .library
            .ok_or(SemanticLibraryError::Unavailable)?
            .library_id;
        let profile_source_bytes = status
            .resource_profile
            .ok_or(SemanticLibraryError::Unavailable)?
            .budgets
            .max_source_bytes_per_document;
        let user_limit = self.user_source_limit();
        let max_source_bytes = profile_source_bytes.min(user_limit);
        let workspace_ids = if root.workspace_references.is_empty() {
            self.all_workspaces
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        } else {
            root.workspace_references
                .iter()
                .copied()
                .map(WorkspaceId::from)
                .collect::<Vec<_>>()
        };
        if workspace_ids.is_empty() {
            return Err(SemanticLibraryError::WorkspaceRequired.into());
        }
        let provider = self.providers.resolve(&root.location)?;
        let capabilities = provider.capabilities_for(&root.location)?;
        capabilities.require(ProviderCapabilities::LIST)?;
        capabilities.require(ProviderCapabilities::READ)?;
        let semantic = self
            .semantic
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        semantic.health().await?;
        let max_pdf_source_bytes = semantic.max_pdf_source_bytes().await?;
        if !(MAX_SOURCE_BYTES..=fm_semantic_protocol::MAX_PDF_INGESTION_BYTES)
            .contains(&max_pdf_source_bytes)
        {
            return Err(SemanticError::InvalidRequest(
                "semantic capability advertised an invalid PDF source limit".into(),
            )
            .into());
        }
        Ok((
            RootIngestContext {
                root_id,
                library_id,
                max_source_bytes,
                // PDFs are bounded by the resource profile and the worker's advertised cap,
                // not by the general file-size limit.
                max_pdf_source_bytes,
                profile_source_bytes,
                workspace_ids,
                location: root.location,
                recursive: root.recursive,
                pdf_images_enabled: root.pdf_images_enabled,
                pdf_image_page_budget: root.pdf_image_page_budget,
                jsonl_mapping: root.jsonl_mapping.as_ref().map(|mapping| {
                    serde_json::to_string(mapping)
                        .expect("a validated key mapping always serialises")
                }),
            },
            provider,
            semantic,
        ))
    }

    /// Records, feeds, and awaits ingestion of one already-eligible file.
    ///
    /// This is the bounded single-file ingestion unit shared by enrolled-root
    /// reconciliation and OCR remediation. It never commits a reconciliation
    /// generation, so remediating specific files cannot remove documents that
    /// were merely absent from a partial scope.
    async fn ingest_entry(
        &self,
        request: EntryIngestRequest<'_>,
    ) -> Result<EntryIngestOutcome, SemanticIndexingError> {
        let EntryIngestRequest {
            library,
            access,
            context,
            provider,
            entry,
            semantic,
            cancellation,
        } = request;
        let media_type = media_type(entry).ok_or(SemanticLibraryError::InvalidRequest)?;
        // A file whose size and modification time still match what the worker indexed is not
        // read at all.
        if media_type != NDJSON_MEDIA_TYPE
            && let Some(outcome) = self
                .unchanged_by_stamp(
                    library,
                    access,
                    context,
                    entry,
                    semantic,
                    media_type,
                    cancellation,
                )
                .await?
        {
            return Ok(outcome);
        }
        let source = if media_type == NDJSON_MEDIA_TYPE {
            self.snapshot_jsonl(provider, entry, cancellation)
                .await
                .map(|snapshot| Some(SourceBytes::Jsonl(snapshot)))
        } else if media_type == "application/pdf"
            && context.max_pdf_source_bytes > context.max_source_bytes
            && entry
                .size
                .is_none_or(|size| size > context.max_source_bytes)
        {
            read_pdf_snapshot(
                provider,
                entry,
                context
                    .profile_source_bytes
                    .min(context.max_pdf_source_bytes),
                cancellation,
            )
            .await
            .map(|source| source.map(SourceBytes::Pdf))
        } else {
            read_bounded(provider, entry, context.max_source_bytes, cancellation)
                .await
                .map(|source| source.map(SourceBytes::Buffered))
        };
        let mut source = match source {
            Ok(Some(source)) => source,
            Ok(None) => return Ok(EntryIngestOutcome::Oversized),
            Err(SemanticIndexingError::Provider(error)) if is_entry_local_failure(&error) => {
                return Ok(EntryIngestOutcome::Unreadable(error));
            }
            Err(error) => return Err(error),
        };
        let fingerprint =
            ContentFingerprint::new(source.fingerprint(context.jsonl_mapping.as_deref()))
                .map_err(|_| SemanticLibraryError::InvalidRequest)?;
        let occurrence_id = library.record_indexing_observation(
            access,
            SemanticIndexingObservation {
                entry_id: entry.id,
                location: entry.location.clone(),
                content_fingerprint: fingerprint.clone(),
                root_id: context.root_id,
                workspace_ids: context.workspace_ids.clone(),
                source_bytes: source.len(),
                streamed_source: matches!(source, SourceBytes::Jsonl(_)),
            },
        )?;

        let feed = library.worker_feed_plan_with_pdf_limit(
            access,
            &[SemanticFeedCandidate {
                root_id: context.root_id,
                candidate: eligibility_candidate(entry.clone()),
            }],
            context.max_pdf_source_bytes,
            context.max_source_bytes,
            FeedDecisionScope::Occurrence(occurrence_id),
        )?;
        if feed.eligible_locations.first() != Some(&entry.location) {
            return Ok(EntryIngestOutcome::Ineligible);
        }
        let pdf_images_consented = feed.pdf_images_consented
            && context.pdf_images_enabled
            && media_type == "application/pdf";
        let decision = feed
            .decisions
            .into_iter()
            .find(|decision| decision.occurrence_id() == occurrence_id)
            .ok_or(SemanticLibraryError::InvalidRequest)?;
        if decision.library_id().to_string() != context.library_id {
            return Err(SemanticLibraryError::IncompatibleLibraryIdentity.into());
        }
        let mut report = EntryIngestReport {
            occurrence_id,
            ingested: 0,
            failed: 0,
            failure_details: Vec::new(),
            coverage_details: Vec::new(),
            invalid_facet_counts: BTreeMap::new(),
            invalid_facet_counts_truncated: false,
            excluded: 0,
            exclusion_details: Vec::new(),
            requires_ocr: false,
        };
        if let SourceBytes::Jsonl(snapshot) = &source {
            return self
                .ingest_jsonl_windows(
                    JsonlIngest {
                        request: EntryIngestRequest {
                            library,
                            access,
                            context,
                            provider,
                            entry,
                            semantic,
                            cancellation,
                        },
                        decision: &decision,
                        fingerprint: &fingerprint,
                        snapshot,
                    },
                    report,
                )
                .await;
        }
        for workspace_id in &context.workspace_ids {
            check_cancelled(cancellation)?;
            let tenant_id = match access {
                SemanticAccessContext::Host => workspace_id.to_string(),
                SemanticAccessContext::Server(_) => access.tenant_id()?,
                SemanticAccessContext::Anonymous => {
                    return Err(SemanticLibraryError::AccessDenied.into());
                }
            };
            if matches!(access, SemanticAccessContext::Server(_))
                && decision.tenant_id().as_str() != tenant_id
            {
                return Err(SemanticLibraryError::AccessDenied.into());
            }
            let content = match &mut source {
                SourceBytes::Buffered(bytes) => FeedContent::Buffered(bytes.clone()),
                SourceBytes::Jsonl(_) => {
                    return Err(SemanticIndexingError::LimitExceeded("streamed source"));
                }
                SourceBytes::Pdf(snapshot) => {
                    snapshot
                        .file
                        .seek(SeekFrom::Start(0))
                        .await
                        .map_err(|error| {
                            SemanticIndexingError::Provider(VfsError::Io {
                                message: error.to_string(),
                            })
                        })?;
                    FeedContent::Pdf {
                        reader: &mut snapshot.file,
                        content_bytes: snapshot.len,
                        content_sha256: snapshot.digest,
                    }
                }
            };
            match ingest_and_wait(
                semantic,
                &decision,
                FeedDocument {
                    tenant_id,
                    title: entry.name.clone(),
                    root_id: context.root_id,
                    workspace_id: *workspace_id,
                    media_type,
                    pdf_images_consented,
                    pdf_image_page_budget: pdf_images_consented
                        .then_some(context.pdf_image_page_budget)
                        .flatten(),
                    modified_at_ms: entry
                        .modified_at
                        .map_or(0, |value| value.timestamp_millis()),
                    jsonl_window: None,
                    stat: entry_stamp(entry).map(|stamp| FeedStat {
                        stamp,
                        probe: false,
                    }),
                    content,
                },
                cancellation,
            )
            .await?
            {
                IngestionOutcome::Completed(completed) => {
                    if let Some(detail) = completed.detail {
                        report.coverage_details.push(detail);
                    }
                    report.invalid_facet_counts_truncated |= merge_invalid_facet_counts(
                        &mut report.invalid_facet_counts,
                        completed.invalid_facet_counts,
                    );
                    library.confirm_indexed_observation(
                        access,
                        occurrence_id,
                        &fingerprint,
                        OccurrenceScope::new(*workspace_id, context.root_id),
                    )?;
                    report.ingested = report.ingested.saturating_add(1);
                }
                IngestionOutcome::Failed(detail) => {
                    report.failed = report.failed.saturating_add(1);
                    report.failure_details.push(detail);
                }
                IngestionOutcome::Excluded(detail) => {
                    report.excluded = report.excluded.saturating_add(1);
                    report.requires_ocr |= detail.contains("OCRmyPDF");
                    report.exclusion_details.push(detail);
                }
            }
        }
        Ok(EntryIngestOutcome::Ingested(report))
    }

    /// Asks the worker, without reading the file, whether every workspace's copy of it was
    /// indexed from a file with this very size and modification time. `None` means ingest it.
    #[allow(clippy::too_many_arguments)]
    async fn unchanged_by_stamp(
        &self,
        library: &SemanticLibraryService,
        access: &SemanticAccessContext,
        context: &RootIngestContext,
        entry: &EntrySummary,
        semantic: &SemanticService,
        media_type: &'static str,
        cancellation: &CancellationToken,
    ) -> Result<Option<EntryIngestOutcome>, SemanticIndexingError> {
        let Some(stamp) = entry_stamp(entry) else {
            return Ok(None);
        };
        let scopes = context
            .workspace_ids
            .iter()
            .map(|workspace_id| OccurrenceScope::new(*workspace_id, context.root_id))
            .collect::<Vec<_>>();
        let Some(occurrence_id) =
            library.indexed_occurrence(access, entry.id, &entry.location, &scopes)?
        else {
            return Ok(None);
        };
        let feed = library.worker_feed_plan_with_pdf_limit(
            access,
            &[SemanticFeedCandidate {
                root_id: context.root_id,
                candidate: eligibility_candidate(entry.clone()),
            }],
            context.max_pdf_source_bytes,
            context.max_source_bytes,
            FeedDecisionScope::Occurrence(occurrence_id),
        )?;
        if feed.eligible_locations.first() != Some(&entry.location) {
            return Ok(None);
        }
        let pdf_images_consented = feed.pdf_images_consented
            && context.pdf_images_enabled
            && media_type == "application/pdf";
        let Some(decision) = feed
            .decisions
            .into_iter()
            .find(|decision| decision.occurrence_id() == occurrence_id)
        else {
            return Ok(None);
        };
        if decision.library_id().to_string() != context.library_id {
            return Ok(None);
        }
        for workspace_id in &context.workspace_ids {
            check_cancelled(cancellation)?;
            let tenant_id = match access {
                SemanticAccessContext::Host => workspace_id.to_string(),
                SemanticAccessContext::Server(_) => access.tenant_id()?,
                SemanticAccessContext::Anonymous => return Ok(None),
            };
            if matches!(access, SemanticAccessContext::Server(_))
                && decision.tenant_id().as_str() != tenant_id
            {
                return Ok(None);
            }
            let outcome = ingest_and_wait(
                semantic,
                &decision,
                FeedDocument {
                    tenant_id,
                    title: entry.name.clone(),
                    root_id: context.root_id,
                    workspace_id: *workspace_id,
                    media_type,
                    pdf_images_consented,
                    pdf_image_page_budget: pdf_images_consented
                        .then_some(context.pdf_image_page_budget)
                        .flatten(),
                    modified_at_ms: entry
                        .modified_at
                        .map_or(0, |value| value.timestamp_millis()),
                    jsonl_window: None,
                    stat: Some(FeedStat {
                        stamp: stamp.clone(),
                        probe: true,
                    }),
                    content: FeedContent::Buffered(Vec::new()),
                },
                cancellation,
            )
            .await;
            // Any answer but "unchanged" (including an old worker that cannot tell) means the
            // file is ingested for real.
            match outcome {
                Ok(IngestionOutcome::Completed(completed))
                    if completed.detail.as_deref()
                        == Some(fm_semantic_protocol::STAT_UNCHANGED_DETAIL) => {}
                Err(SemanticIndexingError::Cancelled) => {
                    return Err(SemanticIndexingError::Cancelled);
                }
                _ => return Ok(None),
            }
        }
        Ok(Some(EntryIngestOutcome::Ingested(EntryIngestReport {
            occurrence_id,
            ingested: context.workspace_ids.len() as u64,
            failed: 0,
            failure_details: Vec::new(),
            coverage_details: Vec::new(),
            invalid_facet_counts: BTreeMap::new(),
            invalid_facet_counts_truncated: false,
            excluded: 0,
            exclusion_details: Vec::new(),
            requires_ocr: false,
        })))
    }

    /// Streams a JSON Lines source once, computing its length, digest and
    /// window count without keeping any content.
    async fn snapshot_jsonl(
        &self,
        provider: &dyn FileSystemProvider,
        entry: &EntrySummary,
        cancellation: &CancellationToken,
    ) -> Result<JsonlSnapshot, SemanticIndexingError> {
        let mut reader = provider
            .open_read(
                &EntryRef {
                    id: entry.id,
                    location: entry.location.clone(),
                },
                cancellation.child_token(),
            )
            .await?;
        let mut windower = self.jsonl_windower();
        let mut hasher = Sha256::new();
        let mut len = 0_u64;
        let mut windows = 0_usize;
        let mut chunk = vec![0_u8; JSONL_READ_CHUNK_BYTES];
        loop {
            check_cancelled(cancellation)?;
            let read = reader
                .read(&mut chunk)
                .await
                .map_err(|error| VfsError::Io {
                    message: error.to_string(),
                })?;
            if read == 0 {
                break;
            }
            hasher.update(&chunk[..read]);
            len += read as u64;
            windows += windower.push(&chunk[..read]).len();
        }
        windows += windower.finish().len();
        Ok(JsonlSnapshot {
            len,
            digest: hasher.finalize().into(),
            // An empty file is still one (empty) window, so that it replaces
            // whatever an earlier version of the file left behind.
            windows: u32::try_from(windows.max(1))
                .map_err(|_| SemanticIndexingError::LimitExceeded("JSON Lines windows"))?,
        })
    }

    /// Feeds a JSON Lines file to the worker as consecutive windows of whole
    /// lines, each an ordinary bounded document, in a second streaming pass
    /// that verifies the source did not change since the first.
    async fn ingest_jsonl_windows(
        &self,
        ingest: JsonlIngest<'_>,
        mut report: EntryIngestReport,
    ) -> Result<EntryIngestOutcome, SemanticIndexingError> {
        let JsonlIngest {
            request:
                EntryIngestRequest {
                    library,
                    access,
                    context,
                    provider,
                    entry,
                    semantic,
                    cancellation,
                },
            decision,
            fingerprint,
            snapshot,
        } = ingest;
        let mut targets = Vec::new();
        for workspace_id in &context.workspace_ids {
            let tenant_id = match access {
                SemanticAccessContext::Host => workspace_id.to_string(),
                SemanticAccessContext::Server(_) => access.tenant_id()?,
                SemanticAccessContext::Anonymous => {
                    return Err(SemanticLibraryError::AccessDenied.into());
                }
            };
            if matches!(access, SemanticAccessContext::Server(_))
                && decision.tenant_id().as_str() != tenant_id
            {
                return Err(SemanticLibraryError::AccessDenied.into());
            }
            targets.push(JsonlTarget {
                workspace_id: *workspace_id,
                tenant_id,
                state: JsonlTargetState::Active,
            });
        }

        let mut reader = match provider
            .open_read(
                &EntryRef {
                    id: entry.id,
                    location: entry.location.clone(),
                },
                cancellation.child_token(),
            )
            .await
        {
            Ok(reader) => reader,
            Err(error) if is_entry_local_failure(&error) => {
                return Ok(EntryIngestOutcome::Unreadable(error));
            }
            Err(error) => return Err(error.into()),
        };
        self.feed_total
            .store(u64::from(snapshot.windows), Ordering::Relaxed);
        self.feed_done.store(0, Ordering::Relaxed);
        let _progress = FeedProgressGuard(&self.feed_total);
        let mut windower = self.jsonl_windower();
        let mut hasher = Sha256::new();
        let mut len = 0_u64;
        let mut fed = 0_u32;
        let mut chunk = vec![0_u8; JSONL_READ_CHUNK_BYTES];
        let changed = || {
            EntryIngestOutcome::Unreadable(VfsError::Io {
                message: "the JSON Lines source changed while it was being indexed".to_owned(),
            })
        };
        loop {
            check_cancelled(cancellation)?;
            let read = match reader.read(&mut chunk).await {
                Ok(read) => read,
                Err(error) => {
                    return Ok(EntryIngestOutcome::Unreadable(VfsError::Io {
                        message: error.to_string(),
                    }));
                }
            };
            let windows = if read == 0 {
                windower.finish()
            } else {
                hasher.update(&chunk[..read]);
                len += read as u64;
                windower.push(&chunk[..read])
            };
            for window in windows {
                if window.index >= snapshot.windows {
                    return Ok(changed());
                }
                fed += 1;
                self.feed_done.store(u64::from(fed), Ordering::Relaxed);
                self.feed_jsonl_window(
                    JsonlWindowFeed {
                        context,
                        entry,
                        semantic,
                        decision,
                        cancellation,
                        count: snapshot.windows,
                    },
                    &mut targets,
                    &mut report,
                    window,
                )
                .await?;
            }
            if read == 0 {
                break;
            }
        }
        if fed == 0 {
            fed = 1;
            self.feed_jsonl_window(
                JsonlWindowFeed {
                    context,
                    entry,
                    semantic,
                    decision,
                    cancellation,
                    count: snapshot.windows,
                },
                &mut targets,
                &mut report,
                fm_semantic_conversion::JsonlWindow {
                    index: 0,
                    line: 1,
                    byte_offset: 0,
                    bytes: Vec::new(),
                },
            )
            .await?;
        }
        let digest: [u8; 32] = hasher.finalize().into();
        if len != snapshot.len || fed != snapshot.windows || digest != snapshot.digest {
            return Ok(changed());
        }
        for target in targets {
            if matches!(target.state, JsonlTargetState::Active) {
                library.confirm_indexed_observation(
                    access,
                    report.occurrence_id,
                    fingerprint,
                    OccurrenceScope::new(target.workspace_id, context.root_id),
                )?;
                report.ingested = report.ingested.saturating_add(1);
            }
        }
        Ok(EntryIngestOutcome::Ingested(report))
    }

    /// Ingests one window for every workspace still being fed.
    async fn feed_jsonl_window(
        &self,
        feed: JsonlWindowFeed<'_>,
        targets: &mut [JsonlTarget],
        report: &mut EntryIngestReport,
        window: fm_semantic_conversion::JsonlWindow,
    ) -> Result<(), SemanticIndexingError> {
        for target in targets
            .iter_mut()
            .filter(|target| matches!(target.state, JsonlTargetState::Active))
        {
            check_cancelled(feed.cancellation)?;
            let outcome = ingest_and_wait(
                feed.semantic,
                feed.decision,
                FeedDocument {
                    tenant_id: target.tenant_id.clone(),
                    title: feed.entry.name.clone(),
                    root_id: feed.context.root_id,
                    workspace_id: target.workspace_id,
                    media_type: NDJSON_MEDIA_TYPE,
                    pdf_images_consented: false,
                    pdf_image_page_budget: None,
                    modified_at_ms: feed
                        .entry
                        .modified_at
                        .map_or(0, |value| value.timestamp_millis()),
                    jsonl_window: Some(JsonlFeedWindow {
                        index: window.index,
                        count: feed.count,
                        line: window.line,
                        byte_offset: window.byte_offset,
                        mapping: feed.context.jsonl_mapping.clone(),
                    }),
                    stat: None,
                    content: FeedContent::Buffered(window.bytes.clone()),
                },
                feed.cancellation,
            )
            .await?;
            match outcome {
                IngestionOutcome::Completed(completed) => {
                    if let Some(detail) = completed.detail {
                        tracing::info!(%detail, "semantic JSON Lines window indexed with coverage notes");
                        if report.coverage_details.len() < MAX_FAILURE_DETAILS
                            && !report.coverage_details.contains(&detail)
                        {
                            report.coverage_details.push(detail);
                        }
                    }
                    report.invalid_facet_counts_truncated |= merge_invalid_facet_counts(
                        &mut report.invalid_facet_counts,
                        completed.invalid_facet_counts,
                    );
                }
                IngestionOutcome::Failed(detail) => {
                    target.state = JsonlTargetState::Stopped;
                    report.failed = report.failed.saturating_add(1);
                    report.failure_details.push(detail);
                }
                IngestionOutcome::Excluded(detail) => {
                    target.state = JsonlTargetState::Stopped;
                    report.excluded = report.excluded.saturating_add(1);
                    report.exclusion_details.push(detail);
                }
            }
        }
        Ok(())
    }

    /// Returns every source file whose latest reconciliation reported it as
    /// requiring OCR, paired with its enrolled root.
    pub(crate) fn all_ocr_required_files(&self) -> Vec<(RootId, Location)> {
        self.ocr_required_files
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .flat_map(|(root_id, locations)| {
                locations
                    .iter()
                    .map(move |location| (*root_id, location.clone()))
            })
            .collect()
    }

    /// Removes one file from the backend-owned OCR-required report after the
    /// file was successfully re-ingested or ceased to be eligible.
    pub(crate) fn clear_ocr_required_file(&self, root_id: RootId, location: &Location) {
        let mut reported = self
            .ocr_required_files
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(locations) = reported.get_mut(&root_id) {
            locations.retain(|candidate| candidate != location);
            if locations.is_empty() {
                reported.remove(&root_id);
            }
        }
    }

    /// Re-ingests one previously text-less file through the OCR-aware worker.
    ///
    /// The file is re-inspected (so a changed file is remediated as it is now),
    /// re-checked against the curated eligibility policy (so unrelated or newly
    /// excluded files are never OCR'd), and fed to the worker. The worker
    /// performs the OCR, reconversion, and ingestion; this returns only the
    /// bounded ingestion outcome for the file.
    pub(crate) async fn remediate_file(
        &self,
        library: &SemanticLibraryService,
        access: &SemanticAccessContext,
        root_id: RootId,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<SingleFileIngestOutcome, SemanticIndexingError> {
        let _run = self.run_lock.lock().await;
        check_cancelled(cancellation)?;
        let (context, provider, semantic) =
            self.resolve_root_context(library, access, root_id).await?;
        // Re-inspect without following links so a changed or replaced file is
        // remediated exactly as it is now, and a directory or symlink target is
        // never opened as a document.
        let mut entry = provider
            .inspect(
                &EntryRef {
                    id: fm_domain::EntryId::new(),
                    location: location.clone(),
                },
                cancellation.child_token(),
            )
            .await?;
        if entry.kind != EntryKind::File {
            return Ok(SingleFileIngestOutcome::Ineligible);
        }
        let parent = entry
            .location
            .parent()?
            .ok_or(SemanticIndexingError::InvalidProviderPage)?;
        annotate_git_ignored(&parent, std::slice::from_mut(&mut entry)).await?;
        // Only remediate files the curated policy would still admit for this
        // root: an unrelated or newly excluded file must never be OCR'd.
        let plan = library.worker_feed_plan_with_pdf_limit(
            access,
            &[SemanticFeedCandidate {
                root_id,
                candidate: eligibility_candidate(entry.clone()),
            }],
            context.max_pdf_source_bytes,
            context.max_source_bytes,
            FeedDecisionScope::None,
        )?;
        if plan.eligible_locations.first() != Some(&entry.location) {
            return Ok(SingleFileIngestOutcome::Ineligible);
        }
        match self
            .ingest_entry(EntryIngestRequest {
                library,
                access,
                context: &context,
                provider: provider.as_ref(),
                entry: &entry,
                semantic: &semantic,
                cancellation,
            })
            .await?
        {
            EntryIngestOutcome::Oversized => Ok(SingleFileIngestOutcome::Oversized),
            EntryIngestOutcome::Ineligible => Ok(SingleFileIngestOutcome::Ineligible),
            EntryIngestOutcome::Unreadable(error) => Err(error.into()),
            EntryIngestOutcome::Ingested(report) => Ok(SingleFileIngestOutcome::Ingested(report)),
        }
    }
}

async fn annotate_git_ignored(
    directory: &Location,
    entries: &mut [EntrySummary],
) -> Result<(), SemanticIndexingError> {
    if directory.provider_id.as_str() == "local" {
        let ignored = ignored_entries(&directory.to_native_path()?, entries).await?;
        for (entry, ignored) in entries.iter_mut().zip(ignored) {
            if ignored {
                entry.git_status = Some(GitFileStatus::Ignored);
            }
        }
    }
    Ok(())
}

/// Most skipped files remembered per reason, so one huge folder cannot bloat status.
const MAX_SKIPPED_FILES_PER_REASON: usize = 200;

fn record_skipped_file(
    files: &mut BTreeMap<EligibilityReason, Vec<Location>>,
    reason: EligibilityReason,
    location: &Location,
) {
    let list = files.entry(reason).or_default();
    if list.len() < MAX_SKIPPED_FILES_PER_REASON && !list.contains(location) {
        list.push(location.clone());
    }
}

/// Shared per-root ingestion context resolved once for a reconciliation or a
/// remediation pass.
struct RootIngestContext {
    root_id: RootId,
    library_id: String,
    max_source_bytes: u64,
    max_pdf_source_bytes: u64,
    profile_source_bytes: u64,
    workspace_ids: Vec<WorkspaceId>,
    location: Location,
    recursive: bool,
    pdf_images_enabled: bool,
    pdf_image_page_budget: Option<u32>,
    /// The root's chosen JSON Lines keys, already serialised for the worker.
    jsonl_mapping: Option<String>,
}

struct EntryIngestRequest<'a> {
    library: &'a SemanticLibraryService,
    access: &'a SemanticAccessContext,
    context: &'a RootIngestContext,
    provider: &'a dyn FileSystemProvider,
    entry: &'a EntrySummary,
    semantic: &'a SemanticService,
    cancellation: &'a CancellationToken,
}

/// Aggregated bounded ingestion result for one observed file.
pub(crate) struct EntryIngestReport {
    pub(crate) occurrence_id: OccurrenceId,
    pub(crate) ingested: u64,
    pub(crate) failed: u64,
    pub(crate) failure_details: Vec<String>,
    pub(crate) coverage_details: Vec<String>,
    pub(crate) invalid_facet_counts: BTreeMap<String, u64>,
    pub(crate) invalid_facet_counts_truncated: bool,
    pub(crate) excluded: u64,
    pub(crate) exclusion_details: Vec<String>,
    pub(crate) requires_ocr: bool,
}

enum EntryIngestOutcome {
    Oversized,
    Ineligible,
    Unreadable(VfsError),
    Ingested(EntryIngestReport),
}

/// Outcome of remediating one specific file.
pub(crate) enum SingleFileIngestOutcome {
    /// The file was observed and fed to the worker.
    Ingested(EntryIngestReport),
    /// The file exceeded the per-document source budget.
    Oversized,
    /// The file is no longer a policy-eligible regular file for its root.
    Ineligible,
}

fn eligibility_candidate(entry: EntrySummary) -> EligibilityCandidate {
    let mime_type = media_type(&entry).map(str::to_owned);
    let application_or_package_bundle = entry.extension.as_deref().is_some_and(|extension| {
        matches!(extension.to_ascii_lowercase().as_str(), "app" | "bundle")
    });
    EligibilityCandidate {
        location: entry.location,
        kind: match entry.kind {
            EntryKind::File => EligibilityEntryKind::File,
            EntryKind::Directory => EligibilityEntryKind::Directory,
            EntryKind::Symlink => EligibilityEntryKind::Symlink,
        },
        hidden: entry.hidden,
        system: false,
        application_or_package_bundle,
        git_ignored: entry.git_status == Some(GitFileStatus::Ignored),
        mime_type,
        source_bytes: entry.size.unwrap_or(0),
        estimated_extracted_bytes: 0,
        estimated_vector_bytes: 0,
        // One-shot indexing never follows links, even when a provider could
        // resolve them. A missing target makes the curated policy reject it.
        symlink_target: None,
    }
}

/// Media type under which JSON Lines files are indexed.
/// The entry of a root that is a single file, or `None` for a folder (or an
/// unreadable location, which the directory listing then reports as before).
async fn root_file_entry(
    provider: &dyn FileSystemProvider,
    location: &Location,
    cancellation: &CancellationToken,
) -> Option<EntrySummary> {
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    provider
        .inspect(&entry, cancellation.child_token())
        .await
        .ok()
        .filter(|summary| summary.kind == EntryKind::File)
}

const NDJSON_MEDIA_TYPE: &str = "application/x-ndjson";

fn media_type(entry: &EntrySummary) -> Option<&'static str> {
    // File-type detection commonly labels `.jsonl` as generic text or JSON, so
    // the extension identifies JSON Lines before any declared type is read.
    if entry.extension.as_deref().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("jsonl") || extension.eq_ignore_ascii_case("ndjson")
    }) {
        return Some(NDJSON_MEDIA_TYPE);
    }
    if let Some(media_type) = entry.mime_type.as_deref() {
        return match media_type {
            "application/json" => Some("application/json"),
            "application/x-ndjson"
            | "application/ndjson"
            | "application/jsonl"
            | "application/x-jsonlines"
            | "application/jsonlines" => Some(NDJSON_MEDIA_TYPE),
            "application/pdf" => Some("application/pdf"),
            "application/vnd.openxmlformats-officedocument.presentationml.presentation" => {
                Some("application/vnd.openxmlformats-officedocument.presentationml.presentation")
            }
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => {
                Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")
            }
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => {
                Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document")
            }
            "application/xml" => Some("application/xml"),
            "image/jpeg" => Some("image/jpeg"),
            "image/png" => Some("image/png"),
            "image/webp" => Some("image/webp"),
            "audio/wav" | "audio/x-wav" => Some("audio/wav"),
            "audio/mpeg" => Some("audio/mpeg"),
            "audio/flac" => Some("audio/flac"),
            "audio/aac" => Some("audio/aac"),
            "audio/mp4" => Some("audio/mp4"),
            "video/mp4" => Some("video/mp4"),
            "video/quicktime" => Some("video/quicktime"),
            "text/css" => Some("text/css"),
            "text/csv" => Some("text/csv"),
            "text/html" => Some("text/html"),
            "text/javascript" => Some("text/javascript"),
            "text/markdown" => Some("text/markdown"),
            "text/plain" => Some("text/plain"),
            "text/xml" => Some("text/xml"),
            _ => None,
        };
    }
    match entry
        .extension
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("txt") => Some("text/plain"),
        Some("md" | "markdown") => Some("text/markdown"),
        Some("csv") => Some("text/csv"),
        Some("json") => Some("application/json"),
        Some("xml") => Some("application/xml"),
        Some("html" | "htm") => Some("text/html"),
        Some("css") => Some("text/css"),
        Some("js" | "mjs" | "cjs") => Some("text/javascript"),
        Some("pdf") => Some("application/pdf"),
        Some("jpg" | "jpeg") => Some("image/jpeg"),
        Some("png") => Some("image/png"),
        Some("webp") => Some("image/webp"),
        Some("wav") => Some("audio/wav"),
        Some("mp3") => Some("audio/mpeg"),
        Some("flac") => Some("audio/flac"),
        Some("aac") => Some("audio/aac"),
        Some("m4a") => Some("audio/mp4"),
        Some("mp4" | "m4v") => Some("video/mp4"),
        Some("mov") => Some("video/quicktime"),
        Some("docx") => {
            Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document")
        }
        Some("xlsx") => Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
        Some("pptx") => {
            Some("application/vnd.openxmlformats-officedocument.presentationml.presentation")
        }
        _ => None,
    }
}

/// Whether a provider failure concerns only the entry being read or listed.
///
/// Such failures (a cloud placeholder timing out, a locked or vanished file)
/// leave the entry's existing index untouched instead of aborting the whole
/// root. Cancellation and provider-wide failures still abort.
fn is_entry_local_failure(error: &VfsError) -> bool {
    matches!(
        error,
        VfsError::NotFound { .. }
            | VfsError::PermissionDenied { .. }
            | VfsError::Locked { .. }
            | VfsError::NotADirectory { .. }
            | VfsError::IsADirectory { .. }
            | VfsError::LinkCycle { .. }
            | VfsError::UnsafeArchiveEntry
            | VfsError::ArchiveResourceLimit { .. }
            | VfsError::Io { .. }
    )
}

async fn read_bounded(
    provider: &dyn fm_vfs::FileSystemProvider,
    entry: &EntrySummary,
    maximum_bytes: u64,
    cancellation: &CancellationToken,
) -> Result<Option<Vec<u8>>, SemanticIndexingError> {
    if entry.size.is_some_and(|size| size > maximum_bytes) {
        return Ok(None);
    }
    let reader = provider
        .open_read(
            &EntryRef {
                id: entry.id,
                location: entry.location.clone(),
            },
            cancellation.child_token(),
        )
        .await?;
    let mut bytes = Vec::new();
    reader
        .take(maximum_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > maximum_bytes {
        return Ok(None);
    }
    check_cancelled(cancellation)?;
    Ok(Some(bytes))
}

struct PdfSnapshot {
    file: tokio::fs::File,
    len: u64,
    digest: [u8; 32],
}

enum SourceBytes {
    Buffered(Vec<u8>),
    Pdf(PdfSnapshot),
    Jsonl(JsonlSnapshot),
}

/// Whole-file facts about a JSON Lines source, established by one streaming
/// pass without keeping any of its content.
struct JsonlSnapshot {
    len: u64,
    digest: [u8; 32],
    windows: u32,
}

impl SourceBytes {
    fn len(&self) -> u64 {
        match self {
            Self::Buffered(bytes) => bytes.len() as u64,
            Self::Pdf(snapshot) => snapshot.len,
            Self::Jsonl(snapshot) => snapshot.len,
        }
    }

    /// Identity of the indexable content. A JSON Lines file's identity also
    /// covers the key mapping, so choosing other keys re-indexes the file.
    fn fingerprint(&self, jsonl_mapping: Option<&str>) -> String {
        match self {
            Self::Buffered(bytes) => sha256_fingerprint(bytes),
            Self::Pdf(snapshot) => sha256_fingerprint_digest(&snapshot.digest),
            Self::Jsonl(snapshot) => match jsonl_mapping {
                None => sha256_fingerprint_digest(&snapshot.digest),
                Some(mapping) => {
                    let mut hasher = Sha256::new();
                    hasher.update(snapshot.digest);
                    hasher.update(b"\0jsonl-key-mapping\0");
                    hasher.update(mapping.as_bytes());
                    sha256_fingerprint_digest(&hasher.finalize().into())
                }
            },
        }
    }
}

async fn read_pdf_snapshot(
    provider: &dyn FileSystemProvider,
    entry: &EntrySummary,
    maximum_bytes: u64,
    cancellation: &CancellationToken,
) -> Result<Option<PdfSnapshot>, SemanticIndexingError> {
    if entry.size.is_some_and(|size| size > maximum_bytes) {
        return Ok(None);
    }
    let deadline = Instant::now() + fm_semantic_protocol::STREAM_DEADLINE;
    let source = EntryRef {
        id: entry.id,
        location: entry.location.clone(),
    };
    let mut reader = tokio::select! {
        () = cancellation.cancelled() => return Err(SemanticIndexingError::Cancelled),
        () = tokio::time::sleep_until(deadline) =>
            return Err(SemanticIndexingError::LimitExceeded("PDF source streaming deadline")),
        result = provider.open_read(&source, cancellation.child_token()) => result?,
    };
    let tempfile = tempfile::tempfile().map_err(|error| VfsError::Io {
        message: error.to_string(),
    })?;
    let mut file = tokio::fs::File::from_std(tempfile);
    let mut digest = Sha256::new();
    let mut len = 0_u64;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = tokio::select! {
            () = cancellation.cancelled() => return Err(SemanticIndexingError::Cancelled),
            () = tokio::time::sleep_until(deadline) =>
                return Err(SemanticIndexingError::LimitExceeded("PDF source streaming deadline")),
            result = reader.read(&mut buffer) => result,
        }
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?;
        if read == 0 {
            break;
        }
        len = len
            .checked_add(read as u64)
            .ok_or(SemanticIndexingError::LimitExceeded("PDF source bytes"))?;
        if len > maximum_bytes {
            return Ok(None);
        }
        tokio::select! {
            () = cancellation.cancelled() => return Err(SemanticIndexingError::Cancelled),
            () = tokio::time::sleep_until(deadline) =>
                return Err(SemanticIndexingError::LimitExceeded("PDF source streaming deadline")),
            result = file.write_all(&buffer[..read]) => result,
        }
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?;
        digest.update(&buffer[..read]);
    }
    check_cancelled(cancellation)?;
    tokio::time::timeout_at(deadline, file.flush())
        .await
        .map_err(|_| SemanticIndexingError::LimitExceeded("PDF source streaming deadline"))?
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?;
    let digest = digest.finalize().into();
    Ok(Some(PdfSnapshot { file, len, digest }))
}

enum FeedContent<'content> {
    Buffered(Vec<u8>),
    Pdf {
        reader: &'content mut tokio::fs::File,
        content_bytes: u64,
        content_sha256: [u8; 32],
    },
}

struct FeedDocument<'content> {
    tenant_id: String,
    title: String,
    root_id: RootId,
    workspace_id: WorkspaceId,
    media_type: &'content str,
    pdf_images_consented: bool,
    pdf_image_page_budget: Option<u32>,
    modified_at_ms: i64,
    /// Set when `content` is one window of a larger JSON Lines file.
    jsonl_window: Option<JsonlFeedWindow>,
    /// The file's size-and-time stamp, and whether this feed only asks if it is still current.
    stat: Option<FeedStat>,
    content: FeedContent<'content>,
}

/// A file's size-and-time stamp as sent to the worker (see `fm_semantic_protocol::STAT_*`).
struct FeedStat {
    stamp: String,
    probe: bool,
}

/// The stamp of a file's size and modification time, when the provider reports both.
fn entry_stamp(entry: &EntrySummary) -> Option<String> {
    Some(format!(
        "{}:{}",
        entry.size?,
        entry.modified_at?.timestamp_millis()
    ))
}

/// Inputs of the streamed JSON Lines ingestion of one file.
struct JsonlIngest<'a> {
    request: EntryIngestRequest<'a>,
    decision: &'a fm_semantic_library::WorkerFeedDecision,
    fingerprint: &'a ContentFingerprint,
    snapshot: &'a JsonlSnapshot,
}

/// What feeding one window needs besides the window itself.
struct JsonlWindowFeed<'a> {
    context: &'a RootIngestContext,
    entry: &'a EntrySummary,
    semantic: &'a SemanticService,
    decision: &'a fm_semantic_library::WorkerFeedDecision,
    cancellation: &'a CancellationToken,
    count: u32,
}

struct JsonlTarget {
    workspace_id: WorkspaceId,
    tenant_id: String,
    state: JsonlTargetState,
}

enum JsonlTargetState {
    /// Every window so far completed.
    Active,
    /// A window failed or was excluded; no further windows are fed.
    Stopped,
}

/// Position of one JSON Lines window within its file.
struct JsonlFeedWindow {
    index: u32,
    count: u32,
    line: u64,
    byte_offset: u64,
    mapping: Option<String>,
}

struct CompletedIngestion {
    detail: Option<String>,
    invalid_facet_counts: BTreeMap<String, u64>,
}

enum IngestionOutcome {
    Completed(CompletedIngestion),
    Failed(String),
    Excluded(String),
}

struct IngestionDeadline {
    deadline: Instant,
    observed_progress: u64,
}

impl IngestionDeadline {
    fn new(now: Instant) -> Self {
        Self {
            deadline: now + INGESTION_TIMEOUT,
            observed_progress: 0,
        }
    }

    fn expired(&mut self, now: Instant, completed_units: u64, pdf_images_consented: bool) -> bool {
        if pdf_images_consented && completed_units > self.observed_progress {
            self.observed_progress = completed_units;
            self.deadline = now + INGESTION_TIMEOUT;
        }
        now >= self.deadline
    }
}

fn merge_invalid_facet_counts(
    target: &mut BTreeMap<String, u64>,
    counts: BTreeMap<String, u64>,
) -> bool {
    let mut truncated = false;
    for (key, count) in counts {
        if let Some(current) = target.get_mut(&key) {
            *current = current.saturating_add(count);
        } else if target.len() < MAX_INVALID_FACET_KEYS {
            target.insert(key, count);
        } else {
            truncated = true;
        }
    }
    truncated
}

fn retain_failure_detail(details: &mut BTreeSet<String>, truncated: &mut bool, detail: &str) {
    let sanitized = fm_semantic_conversion::sanitize(detail, 0);
    let bounded = sanitized
        .text
        .chars()
        .take(MAX_FAILURE_DETAIL_CHARS)
        .collect::<String>();
    *truncated |= sanitized.removed > 0 || bounded.len() != sanitized.text.len();
    if details.contains(&bounded) {
        return;
    }
    if details.len() == MAX_FAILURE_DETAILS {
        *truncated = true;
        return;
    }
    details.insert(bounded);
}

async fn ingest_and_wait(
    semantic: &SemanticService,
    decision: &fm_semantic_library::WorkerFeedDecision,
    document: FeedDocument<'_>,
    cancellation: &CancellationToken,
) -> Result<IngestionOutcome, SemanticIndexingError> {
    if document.title.len() > 1024 {
        return Err(SemanticIndexingError::LimitExceeded("title bytes"));
    }
    let operation_id = SemanticOperationId::new(Uuid::new_v4().to_string());
    let occurrence_id = decision.occurrence_id().to_string();
    let workspace = document.workspace_id.to_string();
    let base_occurrence_id = format!("{occurrence_id}@{workspace}");
    let scoped_occurrence_id = document.jsonl_window.as_ref().map_or_else(
        || base_occurrence_id.clone(),
        |window| JsonlWindowSet::occurrence_id(&base_occurrence_id, window.index),
    );
    let scope = SemanticScope::new(
        TenantId::new(document.tenant_id),
        LibraryId::new(decision.library_id().to_string()),
    );
    let mut metadata = BTreeMap::from([
        ("occurrence_id".to_owned(), scoped_occurrence_id),
        ("source_id".to_owned(), occurrence_id),
        ("root_id".to_owned(), document.root_id.to_string()),
        ("workspace_id".to_owned(), workspace),
        (
            "modified_at_ms".to_owned(),
            document.modified_at_ms.to_string(),
        ),
    ]);
    metadata.insert("title".to_owned(), document.title);
    if let Some(stat) = &document.stat {
        metadata.insert(
            fm_semantic_protocol::STAT_STAMP_METADATA_KEY.to_owned(),
            stat.stamp.clone(),
        );
        if stat.probe {
            metadata.insert(
                fm_semantic_protocol::STAT_PROBE_METADATA_KEY.to_owned(),
                "1".to_owned(),
            );
        }
    }
    if let Some(window) = &document.jsonl_window {
        metadata.extend([
            ("jsonl_set".to_owned(), base_occurrence_id),
            ("jsonl_window".to_owned(), window.index.to_string()),
            ("jsonl_windows".to_owned(), window.count.to_string()),
            ("jsonl_line".to_owned(), window.line.to_string()),
            (
                "jsonl_byte_offset".to_owned(),
                window.byte_offset.to_string(),
            ),
        ]);
        if let Some(mapping) = &window.mapping {
            metadata.insert("jsonl_mapping".to_owned(), mapping.clone());
        }
    }
    if let Some(page_budget) = document.pdf_image_page_budget {
        metadata.insert("pdf_image_page_budget".to_owned(), page_budget.to_string());
    }
    let document_id = DocumentId::new(match &document.jsonl_window {
        Some(window) => format!("{}-w{}", decision.document_id(), window.index),
        None => decision.document_id().to_string(),
    });
    let pdf_images_consented =
        document.pdf_images_consented && document.media_type == "application/pdf";
    let job_id = match document.content {
        FeedContent::Buffered(content) => {
            semantic
                .ingest(DocumentIngestion {
                    scope: scope.clone(),
                    operation_id: operation_id.clone(),
                    document_id,
                    metadata,
                    media_type: document.media_type.to_owned(),
                    pdf_images_consented,
                    content,
                })
                .await?
        }
        FeedContent::Pdf {
            reader,
            content_bytes,
            content_sha256,
        } => {
            let ingestion = semantic.ingest_pdf_stream(PdfStreamIngestion {
                scope: scope.clone(),
                operation_id: operation_id.clone(),
                document_id,
                metadata,
                pdf_images_consented,
                content_bytes,
                content_sha256,
                reader,
            });
            tokio::select! {
                () = cancellation.cancelled() => return Err(SemanticIndexingError::Cancelled),
                result = ingestion => result?,
            }
        }
    };
    let mut deadline = IngestionDeadline::new(Instant::now());
    loop {
        let job = tokio::select! {
            () = cancellation.cancelled() => {
                semantic.cancel(operation_id).await?;
                return Err(SemanticIndexingError::Cancelled);
            }
            result = semantic.ingestion_job(scope.clone(), job_id.clone()) => result?,
        };
        match job.state {
            SemanticIngestionState::Completed => {
                return Ok(IngestionOutcome::Completed(CompletedIngestion {
                    detail: job.detail,
                    invalid_facet_counts: job.invalid_facet_counts,
                }));
            }
            SemanticIngestionState::Failed => {
                return Ok(IngestionOutcome::Failed(job.detail.unwrap_or_else(|| {
                    "semantic ingestion failed without a worker reason".to_owned()
                })));
            }
            SemanticIngestionState::Skipped => {
                return Ok(IngestionOutcome::Excluded(job.detail.unwrap_or_else(
                    || "The document was excluded from semantic indexing.".to_owned(),
                )));
            }
            SemanticIngestionState::Cancelled => {
                return Err(SemanticIndexingError::Cancelled);
            }
            SemanticIngestionState::Pending | SemanticIngestionState::Running => {
                if deadline.expired(Instant::now(), job.completed_units, pdf_images_consented) {
                    semantic.cancel(operation_id).await?;
                    return Ok(IngestionOutcome::Failed(
                        "semantic ingestion exceeded the worker deadline".to_owned(),
                    ));
                }
                tokio::select! {
                    () = cancellation.cancelled() => {
                        semantic.cancel(operation_id).await?;
                        return Err(SemanticIndexingError::Cancelled);
                    }
                    () = sleep(INGESTION_POLL_INTERVAL) => {}
                }
            }
        }
    }
}

fn sha256_fingerprint(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    sha256_fingerprint_digest(&digest.into())
}

fn sha256_fingerprint_digest(digest: &[u8; 32]) -> String {
    let mut value = String::with_capacity(7 + digest.len() * 2);
    value.push_str("sha256:");
    for byte in digest {
        use std::fmt::Write as _;
        write!(&mut value, "{byte:02x}").expect("writing to a string cannot fail");
    }
    value
}

fn check_cancelled(cancellation: &CancellationToken) -> Result<(), SemanticIndexingError> {
    if cancellation.is_cancelled() {
        Err(SemanticIndexingError::Cancelled)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod failure_detail_tests {
    use super::*;

    #[test]
    fn bounds_distinct_worker_diagnostics_and_preserves_utf8() {
        let mut details = BTreeSet::new();
        let mut truncated = false;
        for index in 0..=MAX_FAILURE_DETAILS {
            retain_failure_detail(
                &mut details,
                &mut truncated,
                &format!("page {index} failed"),
            );
        }
        assert_eq!(details.len(), MAX_FAILURE_DETAILS);
        assert!(truncated);
        let long = "€".repeat(MAX_FAILURE_DETAIL_CHARS + 1);
        let mut details = BTreeSet::new();
        let mut truncated = false;
        retain_failure_detail(&mut details, &mut truncated, &long);
        assert_eq!(
            details.iter().next().unwrap().chars().count(),
            MAX_FAILURE_DETAIL_CHARS
        );
        assert!(truncated);
        let mut details = BTreeSet::new();
        let mut truncated = false;
        retain_failure_detail(&mut details, &mut truncated, "page 33\u{202e} image 1");
        assert_eq!(details.iter().next().unwrap(), "page 33 image 1");
        assert!(truncated);
    }

    #[test]
    fn invalid_facet_key_cap_reports_truncation_only_for_new_keys() {
        let mut counts = BTreeMap::new();
        let over_cap = (0..=MAX_INVALID_FACET_KEYS)
            .map(|index| (format!("key-{index:02}"), 1))
            .collect();
        assert!(merge_invalid_facet_counts(&mut counts, over_cap));
        assert_eq!(counts.len(), MAX_INVALID_FACET_KEYS);
        assert!(!counts.contains_key("key-64"));

        assert!(!merge_invalid_facet_counts(
            &mut counts,
            BTreeMap::from([("key-00".to_owned(), 2)])
        ));
        assert_eq!(counts.get("key-00"), Some(&3));
    }

    #[test]
    fn pdf_image_heartbeat_renews_idle_deadline_without_renewing_stalled_work() {
        let start = Instant::now();
        let mut images = IngestionDeadline::new(start);
        let later = start + INGESTION_TIMEOUT - Duration::from_secs(1);
        assert!(!images.expired(later, 2, true));
        assert!(!images.expired(start + INGESTION_TIMEOUT, 2, true));
        assert!(images.expired(later + INGESTION_TIMEOUT, 2, true));

        let mut text = IngestionDeadline::new(start);
        assert!(!text.expired(later, 2, false));
        assert!(text.expired(start + INGESTION_TIMEOUT, 3, false));
    }

    #[test]
    fn three_hundred_fifty_four_page_image_job_outlives_five_minutes_but_stalls() {
        let start = Instant::now();
        let mut deadline = IngestionDeadline::new(start);
        for page in 1..=354 {
            assert!(!deadline.expired(start + Duration::from_secs(page * 28), page, true));
        }
        assert!(!deadline.expired(
            start + Duration::from_secs(354 * 28) + INGESTION_TIMEOUT - Duration::from_millis(1),
            354,
            true
        ));
        assert!(deadline.expired(
            start + Duration::from_secs(354 * 28) + INGESTION_TIMEOUT,
            354,
            true
        ));
    }
}

#[cfg(test)]
mod jsonl_mapping_tests {
    use super::*;

    #[test]
    fn choosing_other_keys_changes_the_identity_of_an_unchanged_file() {
        let source = SourceBytes::Jsonl(JsonlSnapshot {
            len: 10,
            digest: [7; 32],
            windows: 1,
        });
        let plain = source.fingerprint(None);
        let title = source.fingerprint(Some(r#"{"title":"a"}"#));
        let body = source.fingerprint(Some(r#"{"body":["a"]}"#));
        assert_ne!(plain, title);
        assert_ne!(title, body);
        assert_eq!(title, source.fingerprint(Some(r#"{"title":"a"}"#)));
        assert!(plain.starts_with("sha256:") && title.starts_with("sha256:"));
    }
}
