//! The photo annotation job (task 0425): an incremental, cancellable, resumable walk of a
//! consented folder on the [`JobRegistry`] that runs the stages of [`AnnotationStage`] per photo.
//!
//! * **Incremental.** A photo's change key (provider revision, else size and modification time,
//!   plus its sidecar's key) is compared with the index; a photo whose key is unchanged and whose
//!   stages are all done or not needed is skipped.
//! * **Resumable.** Finished stages are persisted per photo, so a restarted job skips them.
//! * **Gap filling.** A stage runs only while [`AnnotationStage::is_needed`] says its fields are
//!   still missing; the XMP import comes first, so a photo that arrives with a description never
//!   reaches a caption stage.
//! * **Bounded.** At most [`PhotoJobConfig::concurrency`] photos are in flight.
//! * **Consent.** Every folder is checked against a [`PhotoConsent`]; an excluded subtree is not
//!   entered.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fm_domain::{EntryKind, Location};
use fm_semantic_library::{ConsentState, SemanticLibraryPolicy};
use fm_vfs::{EntryRevision, ProviderRegistry};
use futures::StreamExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::ApplicationError;
use crate::files::job_registry::{Job, JobRegistry, JobState};
use crate::operations::companions::{list_entries, orphaned_in_folder};

use super::delta::{DeltaPlan, plan_changes};
use super::estimate::PhotoEstimate;
use super::model::PhotoRecord;
use super::reduced::clean_stale_temp_files;
use super::reuse::{CaptionPriority, DEFAULT_NEAR_DUPLICATE_SIMILARITY, caption_priority};
use super::scan::{ListedPhoto, match_photos};
use super::stage::{
    AnnotationStage, ImportXmpStage, PhotoTarget, StageContext, StageError, StageOutput,
    UnavailableReason,
};
use super::store::{DeltaFolder, DeltaState, Observation, PhotoAnnotationStore, StageHistory};
use super::vectors::PhotoVectorService;

/// Most failures kept (and pageable) per job.
const MAX_RECORDED_FAILURES: usize = 1000;

/// Whether the annotation job may process a folder.
pub trait PhotoConsent: Send + Sync {
    /// `true` when the semantic library consents to processing `folder`.
    fn allows(&self, folder: &Location) -> bool;
}

/// Consent from a semantic library policy snapshot: enrolled roots and their descendants, minus
/// explicit exclusions.
#[derive(Debug, Clone)]
pub struct PolicyConsent(pub SemanticLibraryPolicy);

impl PhotoConsent for PolicyConsent {
    fn allows(&self, folder: &Location) -> bool {
        matches!(
            self.0.consent_state(folder),
            Ok(ConsentState::IncludedHere { .. } | ConsentState::InheritedFromParent { .. })
        )
    }
}

/// Tunables of the job.
#[derive(Debug, Clone)]
pub struct PhotoJobConfig {
    /// Photos processed at the same time.
    pub concurrency: usize,
    /// Read the header of photos without sidecar for an embedded XMP packet.
    pub read_embedded_xmp: bool,
    /// Photos in flight in the deferred phase (slow stages such as captions run after the walk,
    /// most important photo first). One keeps the priority order exact.
    pub deferred_concurrency: usize,
    /// Directory for temporary files of streamed remote photos; cleaned when a job starts.
    pub temp_dir: PathBuf,
}

/// What one job is asked to do beyond the cheap stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PhotoJobOptions {
    /// Run the deferred stages (captions with the vision model). Off by default: a photo is only
    /// handed to a model when the person asked for it.
    pub captions: bool,
}

/// How a job ended, or that it has not yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoJobStatus {
    /// Still walking.
    Running,
    /// Every folder was walked.
    Completed,
    /// Stopped on request; a new job resumes.
    Cancelled,
}

/// A page of the failures of a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoFailuresPage {
    /// Requested offset.
    pub offset: u64,
    /// Page size after clamping.
    pub limit: u16,
    /// Failures recorded so far.
    pub total: u64,
    /// Whether more follow.
    pub has_more: bool,
    /// The failures of this page.
    pub items: Vec<PhotoFailure>,
}

/// A photo (or folder) that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoFailure {
    /// The photo or folder.
    pub location: Location,
    /// The stage, or `None` for a listing failure.
    pub stage: Option<String>,
    /// What went wrong.
    pub message: String,
}

/// A stage that could not run in this job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnavailableStage {
    /// The stage id.
    pub stage: String,
    /// Why it is unavailable.
    pub reason: UnavailableReason,
}

/// How long a stage took over its successful runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageTiming {
    /// The stage id.
    pub stage: String,
    /// Successful runs.
    pub runs: u64,
    /// Time of all runs added up (runs overlap when the job runs photos concurrently).
    pub total: Duration,
}

impl StageTiming {
    /// Mean time of one run.
    #[must_use]
    pub fn mean(&self) -> Option<Duration> {
        (self.runs > 0).then(|| self.total.div_f64(self.runs as f64))
    }

    /// Photos per hour this stage alone manages on one worker thread of work at a time.
    #[must_use]
    pub fn serial_photos_per_hour(&self) -> Option<f64> {
        let total = self.total.as_secs_f64();
        (self.runs > 0 && total > 0.0).then(|| self.runs as f64 / total * 3600.0)
    }
}

/// A snapshot of the job's progress.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoJobProgress {
    /// Running, completed or cancelled.
    pub status: PhotoJobStatus,
    /// Photos seen so far.
    pub discovered: u64,
    /// Photos with nothing left to do (unchanged and complete).
    pub skipped_unchanged: u64,
    /// Photos put through the pipeline, including those that failed.
    pub processed: u64,
    /// Photos for which some stage failed.
    pub failed: u64,
    /// Photos that arrived with XMP annotations.
    pub xmp_imported: u64,
    /// Photos removed from the index because they vanished from their folder.
    pub removed: u64,
    /// Folders not entered for lack of consent.
    pub skipped_folders: u64,
    /// Runs per stage id.
    pub stage_runs: Vec<(String, u64)>,
    /// Time spent per stage (successful runs), to report photos per hour per backend.
    pub stage_timings: Vec<StageTiming>,
    /// Stages that could not run, with the reason.
    pub unavailable_stages: Vec<UnavailableStage>,
    /// Processing speed, once there is something to measure.
    pub photos_per_hour: Option<f64>,
    /// Time left for the photos found so far; grows while the walk still discovers photos.
    pub estimated_remaining: Option<Duration>,
    /// Photos still waiting for a deferred stage (captions), most important first.
    pub deferred_pending: u64,
    /// Photos the deferred phase set out to process in this run.
    pub deferred_total: u64,
}

/// Speed and time left from counts: `processed` photos took `elapsed`, `pending` remain.
#[must_use]
pub fn estimate_throughput(
    processed: u64,
    pending: u64,
    elapsed: Duration,
) -> (Option<f64>, Option<Duration>) {
    if processed == 0 || elapsed.is_zero() {
        return (None, None);
    }
    let per_second = processed as f64 / elapsed.as_secs_f64();
    let remaining = Duration::from_secs_f64(pending as f64 / per_second);
    (Some(per_second * 3600.0), Some(remaining))
}

#[derive(Debug)]
pub(crate) struct PhotoJobParams {
    pub(crate) root: Location,
    pub(crate) options: PhotoJobOptions,
}

/// A photo waiting for the deferred phase.
#[derive(Debug, Clone)]
pub(crate) struct DeferredPhoto {
    target: PhotoTarget,
    favourite: bool,
}

pub(crate) struct PhotoJobState {
    status: PhotoJobStatus,
    started: Instant,
    discovered: u64,
    skipped_unchanged: u64,
    processed: u64,
    failed: u64,
    xmp_imported: u64,
    removed: u64,
    skipped_folders: u64,
    stage_timings: Vec<StageTiming>,
    unavailable: Vec<UnavailableStage>,
    failures: Vec<PhotoFailure>,
    /// Every location that failed in this run, kept beyond the recorded failures' cap.
    failed_locations: HashSet<String>,
    /// Photos the walk found with a deferred stage still to run.
    deferred: Vec<DeferredPhoto>,
    /// Photos the deferred phase has not finished (0 outside the phase).
    deferred_remaining: u64,
    /// Photos the deferred phase set out to process in this run.
    deferred_total: u64,
    /// Ids of the deferred stages, for the speed and time left of the phase.
    deferred_stages: Vec<String>,
    /// Mean time of a deferred stage from earlier jobs, used until this job has its own.
    deferred_mean_hint: Option<Duration>,
}

impl PhotoJobState {
    fn new() -> Self {
        Self {
            status: PhotoJobStatus::Running,
            started: Instant::now(),
            discovered: 0,
            skipped_unchanged: 0,
            processed: 0,
            failed: 0,
            xmp_imported: 0,
            removed: 0,
            skipped_folders: 0,
            stage_timings: Vec::new(),
            unavailable: Vec::new(),
            failures: Vec::new(),
            failed_locations: HashSet::new(),
            deferred: Vec::new(),
            deferred_remaining: 0,
            deferred_total: 0,
            deferred_stages: Vec::new(),
            deferred_mean_hint: None,
        }
    }

    /// Mean seconds of one photo through the deferred stages: this job's measurements, else the
    /// hint from earlier jobs.
    fn deferred_seconds_per_photo(&self) -> Option<f64> {
        let measured: Vec<Duration> = self
            .stage_timings
            .iter()
            .filter(|timing| self.deferred_stages.contains(&timing.stage))
            .filter_map(StageTiming::mean)
            .collect();
        if !measured.is_empty() && measured.len() == self.deferred_stages.len() {
            return Some(measured.iter().map(Duration::as_secs_f64).sum());
        }
        self.deferred_mean_hint.map(|mean| mean.as_secs_f64())
    }

    fn fail(&mut self, failure: PhotoFailure) {
        self.failed_locations.insert(failure.location.uri.clone());
        if self.failures.len() < MAX_RECORDED_FAILURES {
            self.failures.push(failure);
        }
    }

    fn count_stage_run(&mut self, stage: &str, elapsed: Duration) {
        match self.stage_timings.iter_mut().find(|t| t.stage == stage) {
            Some(timing) => {
                timing.runs += 1;
                timing.total += elapsed;
            }
            None => self.stage_timings.push(StageTiming {
                stage: stage.to_owned(),
                runs: 1,
                total: elapsed,
            }),
        }
    }

    pub(crate) fn progress(&self) -> PhotoJobProgress {
        let done = self.skipped_unchanged + self.processed;
        let (mut photos_per_hour, mut estimated_remaining) = estimate_throughput(
            self.processed,
            self.discovered.saturating_sub(done),
            self.started.elapsed(),
        );
        if self.deferred_remaining > 0 {
            // The slow phase sets the pace now: one photo at a time through the model.
            let per_photo = self.deferred_seconds_per_photo().filter(|s| *s > 0.0);
            photos_per_hour = per_photo.map(|seconds| 3600.0 / seconds);
            estimated_remaining = per_photo
                .map(|seconds| Duration::from_secs_f64(seconds * self.deferred_remaining as f64));
        }
        PhotoJobProgress {
            status: self.status,
            discovered: self.discovered,
            skipped_unchanged: self.skipped_unchanged,
            processed: self.processed,
            failed: self.failed,
            xmp_imported: self.xmp_imported,
            removed: self.removed,
            skipped_folders: self.skipped_folders,
            stage_runs: self
                .stage_timings
                .iter()
                .map(|timing| (timing.stage.clone(), timing.runs))
                .collect(),
            stage_timings: self.stage_timings.clone(),
            unavailable_stages: self.unavailable.clone(),
            photos_per_hour,
            estimated_remaining: if self.status == PhotoJobStatus::Running {
                estimated_remaining
            } else {
                Some(Duration::ZERO)
            },
            deferred_pending: self.deferred_remaining,
            deferred_total: self.deferred_total,
        }
    }
}

impl JobState for PhotoJobState {
    type Item = PhotoFailure;

    fn items(&self) -> &[PhotoFailure] {
        &self.failures
    }

    fn is_finished(&self) -> bool {
        self.status != PhotoJobStatus::Running
    }
}

/// Everything a running job needs, shared by all jobs of a service.
pub(crate) struct JobContext {
    pub(crate) providers: Arc<ProviderRegistry>,
    pub(crate) store: Arc<PhotoAnnotationStore>,
    pub(crate) consent: Arc<dyn PhotoConsent>,
    pub(crate) stages: Vec<Arc<dyn AnnotationStage>>,
    pub(crate) config: PhotoJobConfig,
    /// Cleans vectors after exclusions and vanished photos (task 0425 piece 2).
    pub(crate) vectors: Option<Arc<PhotoVectorService>>,
}

/// The annotation job capability: start, watch, cancel; read results; clean up after exclusions.
pub struct PhotoAnnotationService {
    registry: JobRegistry<PhotoJobParams, PhotoJobState>,
    context: Arc<JobContext>,
}

impl PhotoAnnotationService {
    /// Creates the service. `stages` run after the built-in XMP import, in the order given.
    #[must_use]
    pub fn new(
        providers: Arc<ProviderRegistry>,
        store: Arc<PhotoAnnotationStore>,
        consent: Arc<dyn PhotoConsent>,
        stages: Vec<Arc<dyn AnnotationStage>>,
        config: PhotoJobConfig,
    ) -> Self {
        let mut all: Vec<Arc<dyn AnnotationStage>> = vec![Arc::new(ImportXmpStage {
            read_embedded: config.read_embedded_xmp,
        })];
        all.extend(stages);
        Self {
            registry: JobRegistry::default(),
            context: Arc::new(JobContext {
                providers,
                store,
                consent,
                stages: all,
                config,
                vectors: None,
            }),
        }
    }

    /// Lets the job keep the worker's photo vectors in step with the index: queued deletions
    /// (excluded folders, vanished photos) are sent at the start and after each folder, and
    /// folders the consent policy no longer allows are reconciled when a job starts.
    #[must_use]
    pub fn with_vectors(mut self, vectors: Arc<PhotoVectorService>) -> Self {
        if let Some(context) = Arc::get_mut(&mut self.context) {
            context.vectors = Some(vectors);
        }
        self
    }

    /// Starts a job over `root` and everything below it.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::PermissionDenied`] when `root` is not consented.
    pub fn start(&self, root: Location) -> Result<Uuid, ApplicationError> {
        self.start_with(root, PhotoJobOptions::default())
    }

    /// Like [`Self::start`], with options (for example captions).
    ///
    /// # Errors
    ///
    /// [`ApplicationError::PermissionDenied`] when `root` is not consented.
    pub fn start_with(
        &self,
        root: Location,
        options: PhotoJobOptions,
    ) -> Result<Uuid, ApplicationError> {
        if !self.context.consent.allows(&root) {
            return Err(ApplicationError::PermissionDenied);
        }
        let context = Arc::clone(&self.context);
        Ok(self.registry.start(
            PhotoJobParams { root, options },
            PhotoJobState::new(),
            move |job| async move { run_job(job, context).await },
        ))
    }

    /// The progress of a job.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::NotFound`] for an unknown or evicted job.
    pub fn progress(&self, id: Uuid) -> Result<PhotoJobProgress, ApplicationError> {
        self.registry.page(id, 0, 1, |_, state, _| state.progress())
    }

    /// A page of the failures of a job.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::NotFound`] for an unknown or evicted job.
    pub fn failures(
        &self,
        id: Uuid,
        offset: u64,
        limit: u16,
    ) -> Result<PhotoFailuresPage, ApplicationError> {
        self.registry
            .page(id, offset, limit, |_, _, window| PhotoFailuresPage {
                offset: window.offset,
                limit: window.limit,
                total: window.total,
                has_more: window.has_more,
                items: window.items,
            })
    }

    /// Asks a job to stop; finished work stays and a new job resumes.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::NotFound`] for an unknown or evicted job.
    pub fn cancel(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.registry.cancel(id)
    }

    /// What a run over `root` would take, before the person confirms it: a dry listing counts the
    /// photos and those already done; the time per photo comes from earlier jobs, else from
    /// timing `sample` pending photos now (their outputs are discarded). Writes nothing.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::PermissionDenied`] when `root` is not consented;
    /// [`ApplicationError::Internal`] when listing or the index fails.
    pub async fn estimate(
        &self,
        root: &Location,
        sample: usize,
    ) -> Result<PhotoEstimate, ApplicationError> {
        self.estimate_with(root, sample, PhotoJobOptions::default())
            .await
    }

    /// Like [`Self::estimate`], for a job started with `options`.
    ///
    /// # Errors
    ///
    /// As [`Self::estimate`].
    pub async fn estimate_with(
        &self,
        root: &Location,
        sample: usize,
        options: PhotoJobOptions,
    ) -> Result<PhotoEstimate, ApplicationError> {
        if !self.context.consent.allows(root) {
            return Err(ApplicationError::PermissionDenied);
        }
        super::estimate::estimate(
            &self.context,
            root,
            sample,
            options,
            &CancellationToken::new(),
        )
        .await
        .map_err(|message| {
            tracing::warn!(%message, "photo estimate failed");
            ApplicationError::Internal
        })
    }

    /// What the index holds for a photo.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::Internal`] when the index fails.
    pub fn record(&self, photo: &Location) -> Result<Option<PhotoRecord>, ApplicationError> {
        self.context.store.record(photo).map_err(internal)
    }

    /// The capture time the index holds for a photo, in epoch milliseconds.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::Internal`] when the index fails.
    pub fn photo_time(&self, photo: &Location) -> Result<Option<i64>, ApplicationError> {
        self.context.store.photo_time(photo).map_err(internal)
    }

    /// The GPS position the index holds for a photo, when its EXIF had one.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::Internal`] when the index fails.
    pub fn photo_place(
        &self,
        photo: &Location,
    ) -> Result<Option<super::model::PhotoPlace>, ApplicationError> {
        self.context.store.photo_place(photo).map_err(internal)
    }

    /// Deletes the derived data of an excluded folder; returns the photos removed so derived
    /// stores keyed by photo can follow.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::Internal`] when the index fails.
    pub fn exclude_folder(&self, folder: &Location) -> Result<Vec<Location>, ApplicationError> {
        self.context.store.remove_under(folder).map_err(internal)
    }

    /// Sends queued vector deletions (see [`Self::exclude_folder`]) to the semantic worker.
    /// Resumable and idempotent; returns how many ids were deleted. Without a vector service
    /// there is nothing to send.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::Internal`] when the index or the worker fails; the queue keeps what
    /// was not confirmed.
    pub async fn drain_vector_deletes(&self) -> Result<usize, ApplicationError> {
        match &self.context.vectors {
            Some(vectors) => vectors.drain_vector_deletes().await.map_err(|error| {
                tracing::warn!(%error, "photo vector cleanup failed");
                ApplicationError::Internal
            }),
            None => Ok(0),
        }
    }
}

fn internal(error: super::store::PhotoStoreError) -> ApplicationError {
    tracing::warn!(%error, "photo annotation index failed");
    ApplicationError::Internal
}

/// What one folder listing found beyond its photos.
struct FolderListing {
    /// Subfolders to walk, with their provider item id when the listing carries it.
    subfolders: Vec<(Location, Option<String>)>,
    /// The subfolders as change-feed folders (their id, this folder's id and their name).
    nodes: Vec<DeltaFolder>,
}

/// How the job finds its work: the change feed of a provider that has one, else the listing.
enum Feed {
    /// No change feed (or it failed): walk everything, remember nothing.
    Listing,
    /// Walk everything, then remember `token` and the folders found.
    Baseline { token: String, root_id: String },
    /// Only what the batch of changes says; remember the next token.
    Incremental {
        token: String,
        root_id: String,
        plan: DeltaPlan,
    },
}

async fn open_feed(
    context: &JobContext,
    root: &Location,
    cancellation: &CancellationToken,
) -> Feed {
    let Ok(provider) = context.providers.resolve(root) else {
        return Feed::Listing;
    };
    let saved = match context.store.delta_state(root) {
        Ok(saved) => saved,
        Err(error) => {
            tracing::warn!(%error, "could not read the photo change feed state");
            None
        }
    };
    let token = saved.as_ref().map(|state| state.token.as_str());
    let batch = match provider
        .changes_since(root, token, cancellation.clone())
        .await
    {
        Ok(Some(batch)) => batch,
        Ok(None) => return Feed::Listing,
        Err(error) => {
            tracing::warn!(%error, "the provider change feed failed; walking the folder instead");
            return Feed::Listing;
        }
    };
    let baseline = |batch: fm_vfs::ChangeBatch| Feed::Baseline {
        token: batch.token,
        root_id: batch.root_id,
    };
    let Some(saved) = saved else {
        return baseline(batch);
    };
    if batch.reset || batch.root_id != saved.root_id {
        return baseline(batch);
    }
    let store = Arc::clone(&context.store);
    let plan = plan_changes(
        root,
        &saved.root_id,
        &saved.folders,
        &batch.items,
        &move |id| store.locations_for_item(id).unwrap_or_default(),
    );
    if plan.incomplete {
        return baseline(batch);
    }
    Feed::Incremental {
        token: batch.token,
        root_id: batch.root_id,
        plan,
    }
}

async fn run_job(job: Arc<Job<PhotoJobParams, PhotoJobState>>, context: Arc<JobContext>) {
    if let Err(error) = clean_stale_temp_files(&context.config.temp_dir) {
        tracing::warn!(%error, "could not clean stale photo temp files");
    }
    if let Some(vectors) = &context.vectors
        && let Err(error) = vectors.reconcile_with_consent().await
    {
        tracing::warn!(%error, "photo vector reconciliation failed");
    }
    for stage in &context.stages {
        stage.prepare();
    }
    let cancellation = job.cancellation().clone();
    let root = job.params().root.clone();
    let feed = open_feed(&context, &root, &cancellation).await;
    let mut walker = Walker {
        job: &job,
        context: &context,
        cancellation: &cancellation,
        visited: HashSet::new(),
        nodes: Vec::new(),
        failed: false,
    };
    match &feed {
        Feed::Listing => walker.walk(root.clone(), None).await,
        Feed::Baseline { root_id, .. } => walker.walk(root.clone(), Some(root_id.clone())).await,
        Feed::Incremental { plan, .. } => {
            for folder in &plan.remove {
                match context.store.remove_under(folder) {
                    Ok(removed) => job.update(|state| state.removed += removed.len() as u64),
                    Err(error) => {
                        walker.failed = true;
                        job.update(|state| {
                            state.fail(PhotoFailure {
                                location: folder.clone(),
                                stage: None,
                                message: format!("index cleanup failed: {error}"),
                            });
                        });
                    }
                }
            }
            if !plan.remove.is_empty()
                && let Some(vectors) = &context.vectors
                && let Err(error) = vectors.drain_vector_deletes().await
            {
                tracing::warn!(%error, "photo vector cleanup failed");
            }
            for (folder, id) in &plan.walk {
                walker.walk(folder.clone(), Some(id.clone())).await;
            }
            for (folder, id) in &plan.relist {
                walker.list_only(folder.clone(), Some(id.clone())).await;
            }
        }
    }
    let walk_cancelled = cancellation.is_cancelled();
    let failed = walker.failed;
    let nodes = std::mem::take(&mut walker.nodes);
    drop(walker);
    if !walk_cancelled && !failed {
        save_feed(&context, &root, feed, nodes);
    }
    if !walk_cancelled {
        run_deferred(&job, &context, &root, &cancellation).await;
    }
    let cancelled = cancellation.is_cancelled();
    let history: Vec<StageHistory> = {
        let mut timings = Vec::new();
        job.update(|state| {
            timings = state
                .stage_timings
                .iter()
                .map(|timing| StageHistory {
                    stage: timing.stage.clone(),
                    runs: timing.runs,
                    total: timing.total,
                })
                .collect();
        });
        timings
    };
    if let Err(error) = context.store.add_stage_history(&history) {
        tracing::warn!(%error, "could not record photo stage timings");
    }
    job.update(|state| {
        state.status = if cancelled {
            PhotoJobStatus::Cancelled
        } else {
            PhotoJobStatus::Completed
        };
    });
}

/// Remembers the change feed token and the folder map after a job that saw every folder.
fn save_feed(context: &JobContext, root: &Location, feed: Feed, nodes: Vec<DeltaFolder>) {
    let (token, root_id, mut folders) = match feed {
        Feed::Listing => return,
        Feed::Baseline { token, root_id } => (token, root_id, Vec::new()),
        Feed::Incremental {
            token,
            root_id,
            plan,
        } => (token, root_id, plan.folders),
    };
    for node in nodes {
        match folders.iter_mut().find(|folder| folder.id == node.id) {
            Some(existing) => *existing = node,
            None => folders.push(node),
        }
    }
    folders.sort_by(|a, b| a.id.cmp(&b.id));
    let state = DeltaState {
        token,
        root_id,
        folders,
    };
    if let Err(error) = context.store.save_delta_state(root, &state) {
        tracing::warn!(%error, "could not save the photo change feed state");
    }
}

/// Walks folders for one job, collecting the change-feed folders it sees.
struct Walker<'a> {
    job: &'a Arc<Job<PhotoJobParams, PhotoJobState>>,
    context: &'a Arc<JobContext>,
    cancellation: &'a CancellationToken,
    visited: HashSet<String>,
    nodes: Vec<DeltaFolder>,
    /// Some folder could not be listed or cleaned: the feed state is then not saved.
    failed: bool,
}

impl Walker<'_> {
    /// Lists `start` and everything below it.
    async fn walk(&mut self, start: Location, id: Option<String>) {
        let mut pending = vec![(start, id)];
        while let Some((folder, id)) = pending.pop() {
            if self.cancellation.is_cancelled() {
                break;
            }
            pending.extend(self.visit(folder, id).await);
        }
    }

    /// Lists one folder without descending.
    async fn list_only(&mut self, folder: Location, id: Option<String>) {
        if !self.cancellation.is_cancelled() {
            self.visit(folder, id).await;
        }
    }

    async fn visit(
        &mut self,
        folder: Location,
        id: Option<String>,
    ) -> Vec<(Location, Option<String>)> {
        if !self.visited.insert(folder.uri.clone()) {
            return Vec::new();
        }
        if !self.context.consent.allows(&folder) {
            self.job.update(|state| state.skipped_folders += 1);
            return Vec::new();
        }
        match process_folder(self.job, self.context, &folder, id, self.cancellation).await {
            Ok(listing) => {
                self.nodes.extend(listing.nodes);
                listing.subfolders
            }
            Err(message) => {
                self.failed = true;
                self.job.update(|state| {
                    state.fail(PhotoFailure {
                        location: folder.clone(),
                        stage: None,
                        message,
                    });
                });
                Vec::new()
            }
        }
    }
}

/// The complete listing of one folder.
pub(crate) struct FolderEntries {
    pub(crate) entries: Vec<fm_domain::EntrySummary>,
    pub(crate) revisions: Vec<EntryRevision>,
}

/// Lists one folder completely (all pages) with its provider revisions; `None` when cancelled.
pub(crate) async fn list_folder(
    providers: &ProviderRegistry,
    folder: &Location,
    cancellation: &CancellationToken,
) -> Result<Option<FolderEntries>, String> {
    let provider = providers
        .resolve(folder)
        .map_err(|error| error.to_string())?;
    let Some(entries) = list_entries(providers, folder, cancellation).await? else {
        return Ok(None);
    };
    let revisions = provider
        .list_revisions(folder, cancellation.clone())
        .await
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    Ok(Some(FolderEntries { entries, revisions }))
}

/// Lists one folder completely, then processes its photos.
async fn process_folder(
    job: &Arc<Job<PhotoJobParams, PhotoJobState>>,
    context: &Arc<JobContext>,
    folder: &Location,
    folder_id: Option<String>,
    cancellation: &CancellationToken,
) -> Result<FolderListing, String> {
    let Some(FolderEntries { entries, revisions }) =
        list_folder(&context.providers, folder, cancellation).await?
    else {
        return Ok(FolderListing {
            subfolders: Vec::new(),
            nodes: Vec::new(),
        });
    };
    let mut listing = FolderListing {
        subfolders: Vec::new(),
        nodes: Vec::new(),
    };
    for entry in entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::Directory)
    {
        // `list_revisions` keys entries by name with `<item id>:<tag>`: the id of a subfolder.
        let item_id = revisions
            .iter()
            .find(|revision| revision.name == entry.name)
            .and_then(|revision| revision.revision.split(':').next())
            .map(str::to_owned);
        if let (Some(parent_id), Some(item_id)) = (&folder_id, &item_id) {
            listing.nodes.push(DeltaFolder {
                id: item_id.clone(),
                parent_id: Some(parent_id.clone()),
                name: entry.name.clone(),
            });
        }
        listing.subfolders.push((entry.location.clone(), item_id));
    }
    let photos = match_photos(&entries, &revisions);
    job.update(|state| state.discovered += photos.len() as u64);

    let concurrency = context.config.concurrency.max(1);
    futures::stream::iter(photos.iter().cloned().map(|photo| {
        process_photo(
            Arc::clone(job),
            Arc::clone(context),
            folder.clone(),
            photo,
            cancellation.clone(),
        )
    }))
    .buffer_unordered(concurrency)
    .for_each(|()| async {})
    .await;

    if !cancellation.is_cancelled() {
        let keep: HashSet<String> = photos
            .iter()
            .map(|photo| photo.location.uri.clone())
            .collect();
        // Sidecars whose photo is gone (task 0432), found in the same listing: a sidecar of a
        // photo the index saw a moment ago is remembered, so a stem-named one is recognised.
        let store_error =
            |error: super::store::PhotoStoreError| format!("index cleanup failed: {error}");
        let mut remembered = context
            .store
            .sidecars_of_missing_photos(folder, &keep)
            .map_err(store_error)?;
        remembered.extend(
            context
                .store
                .orphans_in_folder(folder)
                .map_err(store_error)?,
        );
        context
            .store
            .replace_orphans(folder, &orphaned_in_folder(&entries, &remembered))
            .map_err(store_error)?;
        match context.store.prune_folder(folder, &keep) {
            Ok(removed) => {
                job.update(|state| state.removed += removed.len() as u64);
                if !removed.is_empty()
                    && let Some(vectors) = &context.vectors
                    && let Err(error) = vectors.drain_vector_deletes().await
                {
                    tracing::warn!(%error, "photo vector cleanup failed");
                }
            }
            Err(error) => return Err(format!("index cleanup failed: {error}")),
        }
    }
    Ok(listing)
}

async fn process_photo(
    job: Arc<Job<PhotoJobParams, PhotoJobState>>,
    context: Arc<JobContext>,
    folder: Location,
    photo: ListedPhoto,
    cancellation: CancellationToken,
) {
    if cancellation.is_cancelled() {
        return;
    }
    let observation =
        match context
            .store
            .observe(&photo.location, &folder, &photo.key, photo.sidecar.as_ref())
        {
            Ok(observation) => observation,
            Err(error) => {
                job.update(|state| state.failed += 1);
                record_failure(&job, &photo.location, None, error.to_string());
                return;
            }
        };
    if let Err(error) = context
        .store
        .set_photo_time(&photo.location, photo.modified_at_ms)
    {
        tracing::warn!(%error, "could not record the time of a photo");
    }
    let target = PhotoTarget {
        location: photo.location.clone(),
        sidecar: photo.sidecar.clone(),
        modified_at_ms: photo.modified_at_ms,
        size_bytes: photo.size_bytes,
    };
    let mut ran_any = false;
    let mut failed = false;
    for stage in context.stages.iter().filter(|stage| !stage.deferred()) {
        let outcome = run_stage(&job, &context, stage, &target, &cancellation).await;
        ran_any |= outcome.ran;
        failed |= outcome.failed;
        if outcome.stop {
            return;
        }
    }
    sync_caption_text(&context, &photo.location).await;
    if job.params().options.captions {
        queue_deferred(&job, &context, &target, &cancellation);
    }
    job.update(|state| {
        if failed {
            state.failed += 1;
        }
        if ran_any || observation != Observation::Unchanged {
            state.processed += 1;
        } else {
            state.skipped_unchanged += 1;
        }
    });
}

/// Embeds the photo's caption text when it changed (task 0426). A failure (a stopped worker) is
/// logged only: the hash stays unrecorded, so the next job tries again.
async fn sync_caption_text(context: &JobContext, photo: &Location) {
    if let Some(vectors) = &context.vectors
        && let Err(error) = vectors.sync_caption_text(photo).await
    {
        tracing::warn!(%error, "could not embed the caption text of a photo");
    }
}

/// What running one stage on one photo came to.
#[derive(Debug, Default, Clone, Copy)]
struct StageOutcome {
    /// The stage was started.
    ran: bool,
    /// The stage or the index failed for this photo.
    failed: bool,
    /// Stop with this photo: cancelled, or the photo left the index.
    stop: bool,
}

fn record_failure(
    job: &Arc<Job<PhotoJobParams, PhotoJobState>>,
    photo: &Location,
    stage: Option<&str>,
    message: String,
) {
    job.update(|state| {
        state.fail(PhotoFailure {
            location: photo.clone(),
            stage: stage.map(str::to_owned),
            message,
        });
    });
}

/// Runs one stage on one photo when it is still needed, and stores what it produced.
async fn run_stage(
    job: &Arc<Job<PhotoJobParams, PhotoJobState>>,
    context: &Arc<JobContext>,
    stage: &Arc<dyn AnnotationStage>,
    target: &PhotoTarget,
    cancellation: &CancellationToken,
) -> StageOutcome {
    let photo = &target.location;
    let mut outcome = StageOutcome::default();
    if cancellation.is_cancelled() {
        outcome.stop = true;
        return outcome;
    }
    let id = stage.id();
    let mut unavailable = false;
    job.update(|state| unavailable = state.unavailable.iter().any(|u| u.stage == id));
    if unavailable {
        return outcome;
    }
    match context.store.is_stage_done(photo, id) {
        Ok(true) => return outcome,
        Ok(false) => {}
        Err(error) => {
            outcome.failed = true;
            record_failure(job, photo, Some(id), error.to_string());
            return outcome;
        }
    }
    let record = match context.store.record(photo) {
        Ok(Some(record)) => record,
        Ok(None) => {
            outcome.stop = true;
            return outcome;
        }
        Err(error) => {
            outcome.failed = true;
            record_failure(job, photo, Some(id), error.to_string());
            return outcome;
        }
    };
    if !stage.is_needed(&record) {
        return outcome;
    }
    let stage_context = StageContext {
        providers: &context.providers,
        photo: target,
        record: &record,
        temp_dir: &context.config.temp_dir,
        cancellation,
    };
    outcome.ran = true;
    let stage_started = Instant::now();
    match stage.run(&stage_context).await {
        Ok(output) => {
            let imported = matches!(&output, StageOutput::Xmp(a) if !a.is_empty());
            let stored = match output {
                StageOutput::Nothing => Ok(()),
                StageOutput::Xmp(annotations) => context.store.apply_xmp(photo, &annotations),
                StageOutput::Generated(fields) => context.store.apply_generated(photo, &fields),
                StageOutput::Tags(tags) => context.store.set_zero_shot_tags(photo, &tags),
                StageOutput::Source(verdict) => {
                    context.store.set_source(photo, &verdict).and_then(|()| {
                        context
                            .store
                            .set_capture(photo, &verdict.capture, target.modified_at_ms)
                    })
                }
                StageOutput::Reused { description, from } => context
                    .store
                    .apply_reused_description(photo, &description, &from)
                    .map(|_| ()),
            };
            match stored.and_then(|()| context.store.mark_stage_done(photo, id)) {
                Ok(()) => job.update(|state| {
                    state.count_stage_run(id, stage_started.elapsed());
                    if imported {
                        state.xmp_imported += 1;
                    }
                }),
                Err(error) => {
                    outcome.failed = true;
                    record_failure(job, photo, Some(id), error.to_string());
                }
            }
        }
        Err(StageError::Cancelled) => outcome.stop = true,
        Err(StageError::Unavailable(reason)) => job.update(|state| {
            if !state.unavailable.iter().any(|u| u.stage == id) {
                state.unavailable.push(UnavailableStage {
                    stage: id.to_owned(),
                    reason,
                });
            }
        }),
        Err(StageError::Failed(message)) => {
            outcome.failed = true;
            record_failure(job, photo, Some(id), message);
        }
    }
    outcome
}

/// Puts a photo on the deferred queue when a deferred stage still has something to fill.
fn queue_deferred(
    job: &Arc<Job<PhotoJobParams, PhotoJobState>>,
    context: &Arc<JobContext>,
    target: &PhotoTarget,
    cancellation: &CancellationToken,
) {
    if cancellation.is_cancelled() {
        return;
    }
    let Ok(Some(record)) = context.store.record(&target.location) else {
        return;
    };
    let pending = context
        .stages
        .iter()
        .filter(|stage| stage.deferred())
        .any(|stage| {
            !context
                .store
                .is_stage_done(&target.location, stage.id())
                .unwrap_or(true)
                && stage.is_needed(&record)
        });
    if pending {
        let favourite = record.is_favourite();
        job.update(|state| {
            state.deferred.push(DeferredPhoto {
                target: target.clone(),
                favourite,
            });
        });
    }
}

/// How early a photo is captioned (task 0433): favourites and photos the person opened or searched
/// for first, then photos that are not near-duplicates (they need their own caption), then
/// near-duplicates (a neighbour's caption is likely to serve them). A probe that fails counts
/// as "not a near-duplicate".
async fn priority_of(context: &JobContext, photo: &DeferredPhoto) -> CaptionPriority {
    let location = &photo.target.location;
    let of_interest = context.store.has_interest(location).unwrap_or(false);
    if photo.favourite || of_interest {
        return caption_priority(photo.favourite, of_interest, false);
    }
    let near_duplicate = match &context.vectors {
        Some(vectors) => vectors
            .is_near_duplicate(location, DEFAULT_NEAR_DUPLICATE_SIMILARITY)
            .await
            .unwrap_or(false),
        None => false,
    };
    caption_priority(false, false, near_duplicate)
}

/// Runs the deferred stages, most important photo first (see [`priority_of`]), then the newest.
///
/// The queue is what the walk found plus photos of earlier runs the walk did not reach (a change
/// feed lists only changed folders), so a stopped run resumes where it left off.
async fn run_deferred(
    job: &Arc<Job<PhotoJobParams, PhotoJobState>>,
    context: &Arc<JobContext>,
    root: &Location,
    cancellation: &CancellationToken,
) {
    // Every stage left unfinished is picked up, including photos in folders the change feed
    // did not walk (a new vocabulary, a stage that failed earlier). Deferred stages (captions)
    // run only when the person asked for them.
    let captions = job.params().options.captions;
    let stages: Vec<Arc<dyn AnnotationStage>> = context
        .stages
        .iter()
        .filter(|stage| captions || !stage.deferred())
        .cloned()
        .collect();
    if stages.is_empty() {
        return;
    }
    let mut queue: Vec<DeferredPhoto> = Vec::new();
    let mut failed: HashSet<String> = HashSet::new();
    job.update(|state| {
        queue = std::mem::take(&mut state.deferred);
        failed = state.failed_locations.clone();
    });
    // A photo that failed during the walk is not retried in the same run.
    let mut queued: HashSet<String> = queue
        .iter()
        .map(|photo| photo.target.location.uri.clone())
        .chain(failed)
        .collect();
    for stage in &stages {
        match context.store.unfinished_photos(root, stage.id()) {
            Ok(unfinished) => {
                for (location, sidecar) in unfinished {
                    if !queued.insert(location.uri.clone()) {
                        continue;
                    }
                    let Ok(Some(record)) = context.store.record(&location) else {
                        continue;
                    };
                    if !stage.is_needed(&record) {
                        continue;
                    }
                    let modified_at_ms = context
                        .store
                        .photo_time(&location)
                        .ok()
                        .flatten()
                        .unwrap_or(0);
                    queue.push(DeferredPhoto {
                        favourite: record.is_favourite(),
                        target: PhotoTarget {
                            location,
                            sidecar,
                            modified_at_ms,
                            size_bytes: None,
                        },
                    });
                }
            }
            Err(error) => tracing::warn!(%error, "could not list photos waiting for a stage"),
        }
    }
    let mut ranked: Vec<(CaptionPriority, DeferredPhoto)> = Vec::with_capacity(queue.len());
    for photo in queue {
        let priority = priority_of(context, &photo).await;
        ranked.push((priority, photo));
    }
    ranked.sort_by(|(priority_a, a), (priority_b, b)| {
        priority_a
            .cmp(priority_b)
            .then(b.target.modified_at_ms.cmp(&a.target.modified_at_ms))
            .then_with(|| a.target.location.uri.cmp(&b.target.location.uri))
    });
    let queue: Vec<DeferredPhoto> = ranked.into_iter().map(|(_, photo)| photo).collect();
    let hint = context.store.stage_history().ok().and_then(|history| {
        let means: Vec<Duration> = stages
            .iter()
            .filter_map(|stage| {
                history
                    .iter()
                    .find(|entry| entry.stage == stage.id() && entry.runs > 0)
                    .map(|entry| entry.total.div_f64(entry.runs as f64))
            })
            .collect();
        (means.len() == stages.len()).then(|| means.iter().sum::<Duration>())
    });
    let total = queue.len() as u64;
    job.update(|state| {
        state.deferred_remaining = total;
        state.deferred_total = total;
        state.deferred_stages = stages.iter().map(|stage| stage.id().to_owned()).collect();
        state.deferred_mean_hint = hint;
    });
    let concurrency = context.config.deferred_concurrency.max(1);
    futures::stream::iter(queue.into_iter().map(|photo| {
        let stages = stages.clone();
        async move {
            let mut failed = false;
            for stage in &stages {
                let outcome = run_stage(job, context, stage, &photo.target, cancellation).await;
                failed |= outcome.failed;
                if outcome.stop {
                    return;
                }
            }
            sync_caption_text(context, &photo.target.location).await;
            job.update(|state| {
                state.deferred_remaining = state.deferred_remaining.saturating_sub(1);
                if failed {
                    state.failed += 1;
                }
            });
        }
    }))
    .buffer_unordered(concurrency)
    .for_each(|()| async {})
    .await;
    if !cancellation.is_cancelled() {
        // What stays (an unavailable stage, failures) is not pending work of this run.
        job.update(|state| state.deferred_remaining = 0);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;
    use fm_semantic_library::{
        DeviceLibraryIdentity, EnrolledRoot, ExclusionId, LibraryId, ModelIdentity,
        ResourceBudgets, ResourceProfile, ResourceProfileKind, RootId,
    };
    use fm_vfs_onedrive::fixture::GraphFixture;

    use super::*;
    use crate::photos::model::{FieldSource, GeneratedFields};
    use crate::photos::store::XMP_IMPORT_STAGE;
    use crate::photos::test_support::{
        SIDECAR_TAGS_ONLY, SIDECAR_WITH_DESCRIPTION, jpeg_bytes, local, onedrive, registry,
    };

    struct AllowAll;

    impl PhotoConsent for AllowAll {
        fn allows(&self, _folder: &Location) -> bool {
            true
        }
    }

    /// A stage that fills a description where there is none and counts how often it ran.
    #[derive(Default)]
    struct CaptionStage {
        calls: AtomicUsize,
        photos: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl AnnotationStage for CaptionStage {
        fn id(&self) -> &'static str {
            "caption"
        }

        fn is_needed(&self, record: &PhotoRecord) -> bool {
            record.description.is_none()
        }

        async fn run(&self, context: &StageContext<'_>) -> Result<StageOutput, StageError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.photos
                .lock()
                .expect("lock")
                .push(context.photo.location.uri.clone());
            Ok(StageOutput::Generated(GeneratedFields {
                description: Some("generated caption".to_owned()),
                ..GeneratedFields::default()
            }))
        }
    }

    impl CaptionStage {
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = self
                .photos
                .lock()
                .expect("lock")
                .iter()
                .map(|uri| uri.rsplit('/').next().unwrap_or_default().to_owned())
                .collect();
            names.sort();
            names
        }
    }

    struct Harness {
        _dir: tempfile::TempDir,
        temp_dir: PathBuf,
        store: Arc<PhotoAnnotationStore>,
    }

    fn harness() -> Harness {
        let dir = tempfile::tempdir().expect("temp dir");
        let store =
            Arc::new(PhotoAnnotationStore::open(&dir.path().join("semantic")).expect("store"));
        Harness {
            temp_dir: dir.path().join("tmp"),
            _dir: dir,
            store,
        }
    }

    impl Harness {
        fn service(
            &self,
            providers: ProviderRegistry,
            consent: Arc<dyn PhotoConsent>,
            stages: Vec<Arc<dyn AnnotationStage>>,
            concurrency: usize,
        ) -> PhotoAnnotationService {
            PhotoAnnotationService::new(
                Arc::new(providers),
                Arc::clone(&self.store),
                consent,
                stages,
                PhotoJobConfig {
                    concurrency,
                    read_embedded_xmp: true,
                    deferred_concurrency: 1,
                    temp_dir: self.temp_dir.clone(),
                },
            )
        }
    }

    async fn finish(service: &PhotoAnnotationService, id: Uuid) -> PhotoJobProgress {
        for _ in 0..400 {
            let progress = service.progress(id).expect("progress");
            if progress.status != PhotoJobStatus::Running {
                return progress;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the job did not finish");
    }

    async fn run(service: &PhotoAnnotationService, root: &Location) -> PhotoJobProgress {
        let id = service.start(root.clone()).expect("start");
        finish(service, id).await
    }

    fn stage_runs(progress: &PhotoJobProgress, stage: &str) -> u64 {
        progress
            .stage_runs
            .iter()
            .find(|(id, _)| id == stage)
            .map_or(0, |(_, runs)| *runs)
    }

    fn root_of(fixture: &GraphFixture) -> Location {
        let _ = fixture;
        Location::parse(&format!(
            "onedrive://{}/",
            crate::photos::test_support::CONNECTION
        ))
        .expect("root")
    }

    #[tokio::test]
    async fn a_photo_with_a_described_sidecar_never_reaches_the_caption_stage_but_a_plain_photo_does()
     {
        let fixture = GraphFixture::start().await;
        fixture
            .create_file("", "beach.jpg", &jpeg_bytes(64, 48))
            .await;
        fixture
            .create_file("", "beach.jpg.xmp", SIDECAR_WITH_DESCRIPTION.as_bytes())
            .await;
        fixture
            .create_file("", "plain.jpg", &jpeg_bytes(64, 48))
            .await;
        // The sidecar is listed before its photo.
        fixture
            .set_children_order("", vec!["beach.jpg.xmp", "plain.jpg", "beach.jpg"])
            .await;
        let h = harness();
        let caption = Arc::new(CaptionStage::default());
        let service = h.service(
            registry(Some(&fixture)),
            Arc::new(AllowAll),
            vec![caption.clone()],
            2,
        );

        let progress = run(&service, &root_of(&fixture)).await;

        assert_eq!(progress.status, PhotoJobStatus::Completed);
        assert_eq!(progress.discovered, 2);
        assert_eq!(
            progress.failed,
            0,
            "{:?}",
            service.failures(Uuid::nil(), 0, 10)
        );
        assert_eq!(
            caption.names(),
            ["plain.jpg"],
            "zero caption calls for the described photo"
        );
        let beach = service
            .record(&onedrive("beach.jpg"))
            .expect("record")
            .expect("indexed");
        let description = beach.description.expect("description");
        assert_eq!(description.value, "Dunes at dusk");
        assert_eq!(description.source, FieldSource::Xmp);
        let tags: Vec<&str> = beach.tags.iter().map(|tag| tag.value.as_str()).collect();
        assert_eq!(tags, ["beach", "dusk"]);
        let plain = service
            .record(&onedrive("plain.jpg"))
            .expect("record")
            .expect("indexed");
        let description = plain.description.expect("description");
        assert_eq!(description.value, "generated caption");
        assert_eq!(description.source, FieldSource::Generated);
        assert_eq!(progress.xmp_imported, 1);
    }

    #[tokio::test]
    async fn an_unchanged_library_is_skipped_and_a_changed_sidecar_is_imported_again() {
        let fixture = GraphFixture::start().await;
        fixture
            .create_file("", "beach.jpg", &jpeg_bytes(64, 48))
            .await;
        fixture
            .create_file("", "beach.jpg.xmp", SIDECAR_WITH_DESCRIPTION.as_bytes())
            .await;
        fixture
            .create_file("", "plain.jpg", &jpeg_bytes(64, 48))
            .await;
        let h = harness();
        let caption = Arc::new(CaptionStage::default());
        let service = h.service(
            registry(Some(&fixture)),
            Arc::new(AllowAll),
            vec![caption.clone()],
            2,
        );
        let root = root_of(&fixture);
        run(&service, &root).await;

        let second = run(&service, &root).await;

        // OneDrive has a change feed: with nothing changed the folder is not even listed.
        assert_eq!((second.discovered, second.processed), (0, 0));
        assert_eq!(caption.calls.load(Ordering::SeqCst), 1);

        // The sidecar is replaced by one without a description: the change key includes the
        // sidecar's, so the photo is imported again and now needs a caption.
        assert!(
            fixture
                .update_file("beach.jpg.xmp", SIDECAR_TAGS_ONLY.as_bytes())
                .await
        );
        let third = run(&service, &root).await;

        assert_eq!(third.processed, 1);
        assert_eq!(third.skipped_unchanged, 1);
        assert_eq!(caption.names(), ["beach.jpg", "plain.jpg"]);
        let beach = service.record(&onedrive("beach.jpg")).unwrap().unwrap();
        let tags: Vec<&str> = beach.tags.iter().map(|tag| tag.value.as_str()).collect();
        assert_eq!(tags, ["only-tag"]);
        assert_eq!(beach.description.unwrap().source, FieldSource::Generated);
    }

    /// A drive with `a.jpg` at the top and photos in `Album` and `Other`.
    async fn seeded_drive() -> GraphFixture {
        let fixture = GraphFixture::start().await;
        fixture.create_file("", "a.jpg", &jpeg_bytes(64, 48)).await;
        fixture.create_folder("", "Album").await;
        fixture
            .create_file("Album", "b.jpg", &jpeg_bytes(64, 48))
            .await;
        fixture.create_folder("", "Other").await;
        fixture
            .create_file("Other", "c.jpg", &jpeg_bytes(64, 48))
            .await;
        fixture
    }

    #[tokio::test]
    async fn after_a_first_walk_only_the_folders_the_change_feed_names_are_listed() {
        let fixture = seeded_drive().await;
        let h = harness();
        let caption = Arc::new(CaptionStage::default());
        let service = h.service(
            registry(Some(&fixture)),
            Arc::new(AllowAll),
            vec![caption.clone()],
            2,
        );
        let root = root_of(&fixture);
        let first = run(&service, &root).await;
        assert_eq!(first.discovered, 3);

        fixture
            .create_file("Album", "new.jpg", &jpeg_bytes(64, 48))
            .await;
        let second = run(&service, &root).await;

        // Album was listed again (b.jpg unchanged, new.jpg new); Other and the top folder were not.
        assert_eq!(second.discovered, 2);
        assert_eq!((second.processed, second.skipped_unchanged), (1, 1));
        assert_eq!(caption.names(), ["a.jpg", "b.jpg", "c.jpg", "new.jpg"]);
        assert!(
            service
                .record(&onedrive("Album/new.jpg"))
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn feed_pages_arriving_out_of_order_with_deletions_still_give_the_right_index() {
        let fixture = seeded_drive().await;
        let h = harness();
        let service = h.service(registry(Some(&fixture)), Arc::new(AllowAll), vec![], 2);
        let root = root_of(&fixture);
        run(&service, &root).await;
        assert_eq!(h.store.photo_count().unwrap(), 3);

        // Newest change first: the photos of the new folders arrive before their folders, and the
        // deletions before the additions.
        fixture.reverse_delta_feed(true).await;
        fixture.create_folder("", "Trip").await;
        fixture.create_folder("Trip", "Day1").await;
        fixture
            .create_file("Trip/Day1", "d.jpg", &jpeg_bytes(64, 48))
            .await;
        fixture
            .create_file("Trip", "e.jpg", &jpeg_bytes(64, 48))
            .await;
        assert!(fixture.delete_item("a.jpg").await);
        assert!(fixture.delete_item("Other").await);

        let progress = run(&service, &root).await;

        assert_eq!(progress.status, PhotoJobStatus::Completed);
        assert_eq!(progress.failed, 0);
        assert!(
            service
                .record(&onedrive("Trip/Day1/d.jpg"))
                .unwrap()
                .is_some()
        );
        assert!(service.record(&onedrive("Trip/e.jpg")).unwrap().is_some());
        assert!(
            service.record(&onedrive("a.jpg")).unwrap().is_none(),
            "deleted photo"
        );
        assert!(
            service.record(&onedrive("Other/c.jpg")).unwrap().is_none(),
            "photo of a deleted folder"
        );
        assert!(service.record(&onedrive("Album/b.jpg")).unwrap().is_some());
        assert_eq!(h.store.photo_count().unwrap(), 3);
        assert_eq!(progress.removed, 2);

        // The saved folder map now knows the new folders: a later change inside one is listed
        // without a full walk.
        fixture
            .create_file("Trip/Day1", "f.jpg", &jpeg_bytes(64, 48))
            .await;
        let next = run(&service, &root).await;
        assert_eq!(next.discovered, 2);
        assert!(
            service
                .record(&onedrive("Trip/Day1/f.jpg"))
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn an_expired_feed_token_falls_back_to_a_full_walk() {
        let fixture = seeded_drive().await;
        let h = harness();
        let service = h.service(registry(Some(&fixture)), Arc::new(AllowAll), vec![], 2);
        let root = root_of(&fixture);
        run(&service, &root).await;
        fixture
            .create_file("Other", "late.jpg", &jpeg_bytes(64, 48))
            .await;
        fixture.expire_next_delta_poll().await;

        let progress = run(&service, &root).await;

        assert_eq!(progress.discovered, 4, "everything is listed again");
        assert!(
            service
                .record(&onedrive("Other/late.jpg"))
                .unwrap()
                .is_some()
        );
        // And the fresh baseline works for the run after that.
        let quiet = run(&service, &root).await;
        assert_eq!(quiet.discovered, 0);
    }

    #[tokio::test]
    async fn a_change_in_a_folder_the_map_does_not_know_falls_back_to_a_full_walk() {
        let fixture = seeded_drive().await;
        let h = harness();
        let service = h.service(registry(Some(&fixture)), Arc::new(AllowAll), vec![], 2);
        let root = root_of(&fixture);
        run(&service, &root).await;
        // Forget the folder map but keep the token, as a damaged state would.
        let mut state = h.store.delta_state(&root).unwrap().expect("state");
        state.folders.clear();
        h.store.save_delta_state(&root, &state).unwrap();
        fixture
            .create_file("Album", "x.jpg", &jpeg_bytes(64, 48))
            .await;

        let progress = run(&service, &root).await;

        assert_eq!(progress.discovered, 4);
        assert!(service.record(&onedrive("Album/x.jpg")).unwrap().is_some());
    }

    #[tokio::test]
    async fn a_provider_without_a_change_feed_never_saves_feed_state() {
        let h = harness();
        let service = h.service(registry(None), Arc::new(AllowAll), vec![], 1);
        let dir = tempfile::tempdir().unwrap();
        // A provider without a feed never saves one.
        run(&service, &local(dir.path())).await;
        assert!(h.store.delta_state(&local(dir.path())).unwrap().is_none());
    }

    #[tokio::test]
    async fn stage_timings_are_kept_for_the_next_estimate() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        let h = harness();
        let caption = Arc::new(CaptionStage::default());
        let service = h.service(registry(None), Arc::new(AllowAll), vec![caption], 1);

        run(&service, &local(dir.path())).await;

        let history = h.store.stage_history().unwrap();
        assert!(
            history
                .iter()
                .any(|entry| entry.stage == "caption" && entry.runs > 0)
        );
    }

    #[tokio::test]
    async fn an_estimate_counts_photos_and_those_already_done_without_writing_anything() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        let h = harness();
        let caption = Arc::new(CaptionStage::default());
        let service = h.service(registry(None), Arc::new(AllowAll), vec![caption.clone()], 1);
        let root = local(dir.path());

        let before = service.estimate(&root, 0).await.expect("estimate");
        let photos_before = h.store.photo_count().unwrap();
        run(&service, &root).await;
        let after = service.estimate(&root, 0).await.expect("estimate");

        assert_eq!(before.already_done, 0);
        assert_eq!(before.pending, before.photos);
        assert!(before.photos > 0 && !before.truncated);
        assert_eq!(photos_before, 0, "the estimate wrote nothing");
        assert_eq!((after.already_done, after.pending), (after.photos, 0));
        assert_eq!(after.estimated, None);
    }

    /// A stage that takes a fixed time per photo and counts how often it ran.
    struct SlowStage {
        calls: AtomicUsize,
    }

    #[async_trait]
    impl AnnotationStage for SlowStage {
        fn id(&self) -> &'static str {
            "slow"
        }

        fn is_needed(&self, _record: &PhotoRecord) -> bool {
            true
        }

        async fn run(&self, _context: &StageContext<'_>) -> Result<StageOutput, StageError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(40)).await;
            Ok(StageOutput::Nothing)
        }
    }

    #[tokio::test]
    async fn an_estimate_without_history_times_a_short_sample_and_discards_the_outputs() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        let h = harness();
        let slow = Arc::new(SlowStage {
            calls: AtomicUsize::new(0),
        });
        let service = h.service(registry(None), Arc::new(AllowAll), vec![slow.clone()], 1);

        let estimate = service
            .estimate(&local(dir.path()), 2)
            .await
            .expect("estimate");

        assert_eq!(
            estimate.basis,
            crate::photos::estimate::EstimateBasis::Sample
        );
        assert_eq!(slow.calls.load(Ordering::SeqCst), 2, "only the sample ran");
        let per_hour = estimate.photos_per_hour.expect("speed");
        assert!(
            per_hour > 0.0 && per_hour < 3600.0 / 0.04 + 1.0,
            "{per_hour}"
        );
        assert!(estimate.estimated.expect("time") >= Duration::from_millis(40));
        assert_eq!(h.store.photo_count().unwrap(), 0, "nothing was stored");
    }

    #[tokio::test]
    async fn an_estimate_prefers_the_timings_of_earlier_jobs_to_sampling() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        let h = harness();
        let history = |stage: &str, total_secs| StageHistory {
            stage: stage.to_owned(),
            runs: 10,
            total: Duration::from_secs(total_secs),
        };
        h.store
            .add_stage_history(&[history("slow", 20), history(XMP_IMPORT_STAGE, 0)])
            .unwrap();
        let slow = Arc::new(SlowStage {
            calls: AtomicUsize::new(0),
        });
        let service = h.service(registry(None), Arc::new(AllowAll), vec![slow.clone()], 2);

        let estimate = service
            .estimate(&local(dir.path()), 3)
            .await
            .expect("estimate");

        assert_eq!(
            estimate.basis,
            crate::photos::estimate::EstimateBasis::PreviousRuns
        );
        assert_eq!(slow.calls.load(Ordering::SeqCst), 0, "no sample was needed");
        // 2 s for the slow stage + ~0 for the import, over 2 concurrent photos: ~1 s per photo.
        let per_hour = estimate.photos_per_hour.expect("speed");
        assert!((per_hour - 3600.0).abs() < 1.0, "{per_hour}");
        assert_eq!(
            estimate.estimated,
            Some(Duration::from_secs(estimate.pending))
        );
    }

    #[tokio::test]
    async fn an_estimate_reports_stages_found_unavailable_and_refuses_unconsented_roots() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        let h = harness();
        let stage = Arc::new(FixedOutcome(Err(|| {
            StageError::Unavailable(UnavailableReason::NeedsGemmaImageLibrary)
        })));
        let service = h.service(registry(None), Arc::new(AllowAll), vec![stage], 1);

        let estimate = service
            .estimate(&local(dir.path()), 1)
            .await
            .expect("estimate");

        assert_eq!(
            estimate.unavailable_stages,
            [UnavailableStage {
                stage: "fixed".to_owned(),
                reason: UnavailableReason::NeedsGemmaImageLibrary
            }]
        );
        struct DenyAll;
        impl PhotoConsent for DenyAll {
            fn allows(&self, _folder: &Location) -> bool {
                false
            }
        }
        let denied = h.service(registry(None), Arc::new(DenyAll), vec![], 1);
        assert!(matches!(
            denied.estimate(&local(dir.path()), 0).await,
            Err(ApplicationError::PermissionDenied)
        ));
    }

    fn write_local_album(root: &Path) {
        std::fs::create_dir_all(root.join("secret")).unwrap();
        std::fs::create_dir_all(root.join("trip")).unwrap();
        for relative in [
            root.join("a.jpg"),
            root.join("trip").join("b.jpg"),
            root.join("secret").join("c.jpg"),
        ] {
            std::fs::write(relative, jpeg_bytes(32, 32)).unwrap();
        }
    }

    #[tokio::test]
    async fn photo_jpg_xmp_beats_photo_xmp_on_disk_and_either_is_imported() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        std::fs::write(dir.path().join("a.xmp"), SIDECAR_TAGS_ONLY).unwrap();
        std::fs::write(dir.path().join("a.jpg.xmp"), SIDECAR_WITH_DESCRIPTION).unwrap();
        std::fs::write(dir.path().join("trip").join("b.xmp"), SIDECAR_TAGS_ONLY).unwrap();
        let h = harness();
        let service = h.service(registry(None), Arc::new(AllowAll), Vec::new(), 4);

        let progress = run(&service, &local(dir.path())).await;

        assert_eq!(progress.discovered, 3);
        let a = service
            .record(&local(&dir.path().join("a.jpg")))
            .unwrap()
            .unwrap();
        assert_eq!(a.description.unwrap().value, "Dunes at dusk");
        let b = service
            .record(&local(&dir.path().join("trip").join("b.jpg")))
            .unwrap()
            .unwrap();
        assert_eq!(b.tags[0].value, "only-tag");
    }

    fn policy_consent(root: &Path, excluded: Option<&Path>) -> Arc<PolicyConsent> {
        let mut policy = fm_semantic_library::SemanticLibraryPolicy::new(
            DeviceLibraryIdentity::new(
                LibraryId::from_uuid(Uuid::from_u128(1)),
                ModelIdentity::new("model", "revision", 384, "space").unwrap(),
            ),
            ResourceProfile {
                kind: ResourceProfileKind::Balanced,
                budgets: ResourceBudgets::default(),
            },
        )
        .unwrap();
        let root_id = RootId::from_uuid(Uuid::from_u128(10));
        policy
            .enrol_root(EnrolledRoot::new(root_id, local(root), None, true))
            .unwrap();
        if let Some(excluded) = excluded {
            policy
                .exclude_descendant(
                    root_id,
                    ExclusionId::from_uuid(Uuid::from_u128(11)),
                    local(excluded),
                )
                .unwrap();
        }
        Arc::new(PolicyConsent(policy))
    }

    #[tokio::test]
    async fn an_excluded_folder_is_not_entered_and_excluding_later_deletes_its_rows() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        let h = harness();
        let everything = h.service(
            registry(None),
            policy_consent(dir.path(), None),
            Vec::new(),
            2,
        );
        run(&everything, &local(dir.path())).await;
        let secret_photo = local(&dir.path().join("secret").join("c.jpg"));
        assert!(everything.record(&secret_photo).unwrap().is_some());

        // The user excludes `secret`: its derived data goes, and a new job does not enter it.
        let removed = everything
            .exclude_folder(&local(&dir.path().join("secret")))
            .unwrap();
        assert_eq!(removed, std::slice::from_ref(&secret_photo));
        let after = h.service(
            registry(None),
            policy_consent(dir.path(), Some(&dir.path().join("secret"))),
            Vec::new(),
            2,
        );
        let progress = run(&after, &local(dir.path())).await;

        assert_eq!(progress.skipped_folders, 1);
        assert_eq!(progress.discovered, 2);
        assert!(after.record(&secret_photo).unwrap().is_none());
        assert!(
            after
                .record(&local(&dir.path().join("a.jpg")))
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn a_job_cannot_start_on_a_folder_without_consent() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let h = harness();
        let service = h.service(
            registry(None),
            policy_consent(dir.path(), None),
            Vec::new(),
            1,
        );

        assert_eq!(
            service.start(local(other.path())),
            Err(ApplicationError::PermissionDenied)
        );
    }

    /// Cancels the job the first time it is asked to run.
    struct CancelOnFirstRun {
        fired: AtomicUsize,
    }

    #[async_trait]
    impl AnnotationStage for CancelOnFirstRun {
        fn id(&self) -> &'static str {
            "gate"
        }

        fn is_needed(&self, _record: &PhotoRecord) -> bool {
            true
        }

        async fn run(&self, context: &StageContext<'_>) -> Result<StageOutput, StageError> {
            if self.fired.fetch_add(1, Ordering::SeqCst) == 0 {
                context.cancellation.cancel();
                return Err(StageError::Cancelled);
            }
            Ok(StageOutput::Nothing)
        }
    }

    #[tokio::test]
    async fn a_cancelled_job_keeps_finished_work_and_the_next_job_resumes() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.jpg", "b.jpg", "c.jpg"] {
            std::fs::write(dir.path().join(name), jpeg_bytes(32, 32)).unwrap();
        }
        let h = harness();
        let gate = Arc::new(CancelOnFirstRun {
            fired: AtomicUsize::new(0),
        });
        let first = h.service(registry(None), Arc::new(AllowAll), vec![gate.clone()], 1);

        let cancelled = run(&first, &local(dir.path())).await;

        assert_eq!(cancelled.status, PhotoJobStatus::Cancelled);
        assert_eq!(
            stage_runs(&cancelled, XMP_IMPORT_STAGE),
            1,
            "only the first photo got through"
        );
        assert_eq!(stage_runs(&cancelled, "gate"), 0);

        let resumed_service = h.service(registry(None), Arc::new(AllowAll), vec![gate], 1);
        let resumed = run(&resumed_service, &local(dir.path())).await;

        assert_eq!(resumed.status, PhotoJobStatus::Completed);
        assert_eq!(
            stage_runs(&resumed, XMP_IMPORT_STAGE),
            2,
            "the photo imported before the stop is not imported again"
        );
        assert_eq!(stage_runs(&resumed, "gate"), 3);
    }

    struct FixedOutcome(Result<StageOutput, fn() -> StageError>);

    #[async_trait]
    impl AnnotationStage for FixedOutcome {
        fn id(&self) -> &'static str {
            "fixed"
        }

        fn is_needed(&self, _record: &PhotoRecord) -> bool {
            true
        }

        async fn run(&self, _context: &StageContext<'_>) -> Result<StageOutput, StageError> {
            match &self.0 {
                Ok(output) => Ok(output.clone()),
                Err(make) => Err(make()),
            }
        }
    }

    #[tokio::test]
    async fn an_unavailable_stage_is_reported_once_without_failing_photos_and_xmp_still_imports() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        std::fs::write(dir.path().join("a.jpg.xmp"), SIDECAR_WITH_DESCRIPTION).unwrap();
        let h = harness();
        let stage = Arc::new(FixedOutcome(Err(|| {
            StageError::Unavailable(UnavailableReason::Other(
                "the library does not use EmbeddingGemma 2".to_owned(),
            ))
        })));
        let service = h.service(registry(None), Arc::new(AllowAll), vec![stage], 1);

        let progress = run(&service, &local(dir.path())).await;

        assert_eq!(progress.failed, 0);
        assert_eq!(
            progress.unavailable_stages,
            [UnavailableStage {
                stage: "fixed".to_owned(),
                reason: UnavailableReason::Other(
                    "the library does not use EmbeddingGemma 2".to_owned()
                )
            }]
        );
        assert_eq!(progress.xmp_imported, 1);
        assert_eq!(stage_runs(&progress, "fixed"), 0);
    }

    #[tokio::test]
    async fn a_failing_stage_is_recorded_per_photo_retried_next_run_and_does_not_stop_others() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        let h = harness();
        let stage = Arc::new(FixedOutcome(Err(|| {
            StageError::Failed("model crashed".to_owned())
        })));
        let service = h.service(registry(None), Arc::new(AllowAll), vec![stage], 2);

        let first = run(&service, &local(dir.path())).await;
        let id = service.start(local(dir.path())).unwrap();
        let second = finish(&service, id).await;

        assert_eq!(first.failed, 3);
        assert_eq!(first.xmp_imported, 0);
        assert_eq!(
            second.failed, 3,
            "failed stages are not marked done, so they run again"
        );
        assert_eq!(second.skipped_unchanged, 0);
        let failures = service.failures(id, 0, 10).unwrap();
        assert_eq!(failures.items.len(), 3);
        assert!(
            failures
                .items
                .iter()
                .all(|failure| failure.stage.as_deref() == Some("fixed")
                    && failure.message == "model crashed")
        );
    }

    #[tokio::test]
    async fn a_malformed_sidecar_is_a_reported_failure_not_a_panic_and_other_photos_go_on() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        std::fs::write(dir.path().join("a.jpg.xmp"), "<x:xmpmeta><rdf:RDF>").unwrap();
        let h = harness();
        let service = h.service(registry(None), Arc::new(AllowAll), Vec::new(), 2);

        let id = service.start(local(dir.path())).unwrap();
        let progress = finish(&service, id).await;

        assert_eq!(progress.status, PhotoJobStatus::Completed);
        assert_eq!(progress.failed, 1);
        let failures = service.failures(id, 0, 10).unwrap();
        assert_eq!(failures.items[0].stage.as_deref(), Some(XMP_IMPORT_STAGE));
        assert!(failures.items[0].message.contains("XMP sidecar"));
        assert!(
            service
                .record(&local(&dir.path().join("trip").join("b.jpg")))
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn a_photo_that_vanished_is_removed_from_the_index() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        let h = harness();
        let service = h.service(registry(None), Arc::new(AllowAll), Vec::new(), 2);
        run(&service, &local(dir.path())).await;
        std::fs::remove_file(dir.path().join("a.jpg")).unwrap();

        let progress = run(&service, &local(dir.path())).await;

        assert_eq!(progress.removed, 1);
        assert!(
            service
                .record(&local(&dir.path().join("a.jpg")))
                .unwrap()
                .is_none()
        );
    }

    fn orphan_names(h: &Harness, root: &Location) -> Vec<String> {
        h.store
            .orphans_under(root, 0, 100)
            .unwrap()
            .1
            .iter()
            .map(|location| location.name().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn sidecars_whose_photo_vanished_outside_procyon_are_listed_but_never_deleted() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        std::fs::write(dir.path().join("a.jpg.xmp"), SIDECAR_TAGS_ONLY).unwrap();
        std::fs::write(dir.path().join("trip").join("b.xmp"), SIDECAR_TAGS_ONLY).unwrap();
        std::fs::write(dir.path().join("preset.xmp"), SIDECAR_TAGS_ONLY).unwrap();
        std::fs::write(dir.path().join("lonely.jpg.xmp"), SIDECAR_TAGS_ONLY).unwrap();
        let root = local(dir.path());
        let h = harness();
        let service = h.service(registry(None), Arc::new(AllowAll), Vec::new(), 2);
        run(&service, &root).await;
        assert_eq!(
            orphan_names(&h, &root),
            ["lonely.jpg.xmp"],
            "only what is certain"
        );

        std::fs::remove_file(dir.path().join("a.jpg")).unwrap();
        std::fs::remove_file(dir.path().join("trip").join("b.jpg")).unwrap();
        run(&service, &root).await;

        assert_eq!(
            orphan_names(&h, &root),
            ["a.jpg.xmp", "lonely.jpg.xmp", "b.xmp"],
            "a stem sidecar is an orphan because the index saw it with its photo"
        );
        assert!(
            dir.path().join("a.jpg.xmp").exists(),
            "never deleted automatically"
        );
        assert!(dir.path().join("preset.xmp").exists());
    }

    #[tokio::test]
    async fn a_photo_that_reappears_is_not_an_orphan_and_its_sidecar_is_cleared_from_the_list() {
        let dir = tempfile::tempdir().unwrap();
        write_local_album(dir.path());
        std::fs::write(dir.path().join("a.jpg.xmp"), SIDECAR_TAGS_ONLY).unwrap();
        std::fs::write(dir.path().join("trip").join("b.xmp"), SIDECAR_TAGS_ONLY).unwrap();
        let root = local(dir.path());
        let h = harness();
        let service = h.service(registry(None), Arc::new(AllowAll), Vec::new(), 2);
        run(&service, &root).await;
        let a = std::fs::read(dir.path().join("a.jpg")).unwrap();
        let b = std::fs::read(dir.path().join("trip").join("b.jpg")).unwrap();
        std::fs::remove_file(dir.path().join("a.jpg")).unwrap();
        std::fs::remove_file(dir.path().join("trip").join("b.jpg")).unwrap();
        run(&service, &root).await;
        assert_eq!(orphan_names(&h, &root).len(), 2);

        std::fs::write(dir.path().join("a.jpg"), a).unwrap();
        std::fs::write(dir.path().join("trip").join("b.jpg"), b).unwrap();
        run(&service, &root).await;

        assert!(orphan_names(&h, &root).is_empty());
    }

    #[tokio::test]
    async fn on_the_fake_graph_a_photo_deleted_online_is_pruned_and_its_sidecar_becomes_an_orphan()
    {
        let fixture = GraphFixture::start().await;
        fixture
            .create_file("", "beach.jpg", &jpeg_bytes(64, 48))
            .await;
        fixture
            .create_file("", "beach.jpg.xmp", SIDECAR_TAGS_ONLY.as_bytes())
            .await;
        let h = harness();
        let service = h.service(registry(Some(&fixture)), Arc::new(AllowAll), Vec::new(), 2);
        let root = root_of(&fixture);
        run(&service, &root).await;
        assert!(orphan_names(&h, &root).is_empty());

        assert!(fixture.delete_item("beach.jpg").await);
        let progress = run(&service, &root).await;

        assert_eq!(progress.removed, 1);
        assert_eq!(orphan_names(&h, &root), ["beach.jpg.xmp"]);
        assert!(fixture.exists("beach.jpg.xmp").await);
    }

    #[tokio::test]
    async fn stale_temp_files_are_cleaned_when_a_job_starts() {
        let dir = tempfile::tempdir().unwrap();
        let h = harness();
        std::fs::create_dir_all(&h.temp_dir).unwrap();
        let stale = h.temp_dir.join("photo-crashed.part");
        std::fs::write(&stale, b"leftover").unwrap();
        let service = h.service(registry(None), Arc::new(AllowAll), Vec::new(), 1);

        run(&service, &local(dir.path())).await;

        assert!(!stale.exists());
    }

    /// Records the highest number of photos in this stage at once.
    #[derive(Default)]
    struct ConcurrencyProbe {
        now: AtomicUsize,
        peak: AtomicUsize,
    }

    #[async_trait]
    impl AnnotationStage for ConcurrencyProbe {
        fn id(&self) -> &'static str {
            "probe"
        }

        fn is_needed(&self, _record: &PhotoRecord) -> bool {
            true
        }

        async fn run(&self, _context: &StageContext<'_>) -> Result<StageOutput, StageError> {
            let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(30)).await;
            self.now.fetch_sub(1, Ordering::SeqCst);
            Ok(StageOutput::Nothing)
        }
    }

    #[tokio::test]
    async fn concurrency_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        for index in 0..8 {
            std::fs::write(dir.path().join(format!("p{index}.jpg")), jpeg_bytes(16, 16)).unwrap();
        }
        let h = harness();
        let probe = Arc::new(ConcurrencyProbe::default());
        let service = h.service(registry(None), Arc::new(AllowAll), vec![probe.clone()], 2);

        run(&service, &local(dir.path())).await;

        assert_eq!(probe.peak.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn in_the_deferred_phase_speed_and_time_left_follow_the_slow_stage() {
        let mut state = PhotoJobState::new();
        state.processed = 100;
        state.discovered = 100;
        state.deferred_remaining = 3;
        state.deferred_stages = vec!["caption".to_owned()];
        state.stage_timings = vec![StageTiming {
            stage: "caption".to_owned(),
            runs: 2,
            total: Duration::from_secs(8),
        }];

        let progress = state.progress();

        assert_eq!(progress.deferred_pending, 3);
        assert_eq!(progress.photos_per_hour, Some(900.0));
        assert_eq!(progress.estimated_remaining, Some(Duration::from_secs(12)));

        // Before this job has measured anything, earlier jobs' mean is the hint.
        state.stage_timings.clear();
        state.deferred_mean_hint = Some(Duration::from_secs(10));
        assert_eq!(
            state.progress().estimated_remaining,
            Some(Duration::from_secs(30))
        );
        // No measurement at all: no promise.
        state.deferred_mean_hint = None;
        assert_eq!(state.progress().estimated_remaining, None);
    }

    #[test]
    fn throughput_and_remaining_time_follow_from_the_counts() {
        assert_eq!(
            estimate_throughput(0, 100, Duration::from_secs(5)),
            (None, None)
        );
        assert_eq!(estimate_throughput(10, 100, Duration::ZERO), (None, None));

        let (rate, remaining) = estimate_throughput(3600, 1800, Duration::from_secs(3600));

        assert_eq!(rate, Some(3600.0));
        assert_eq!(remaining, Some(Duration::from_secs(1800)));
    }

    #[test]
    fn policy_consent_follows_roots_and_exclusions() {
        let dir = tempfile::tempdir().unwrap();
        let secret = dir.path().join("secret");
        let consent = policy_consent(dir.path(), Some(&secret));

        assert!(consent.allows(&local(dir.path())));
        assert!(consent.allows(&local(&dir.path().join("trip"))));
        assert!(!consent.allows(&local(&secret)));
        assert!(!consent.allows(&local(&secret.join("deeper"))));
        let sibling = dir.path().with_file_name("a-sibling-folder");
        assert!(!consent.allows(&local(&sibling)));
    }
}
