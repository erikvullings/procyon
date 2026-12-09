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
use fm_vfs::{EntryRevision, ListOptions, ProviderCapabilities, ProviderRegistry};
use futures::StreamExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::error::ApplicationError;
use crate::files::job_registry::{Job, JobRegistry, JobState};

use super::model::PhotoRecord;
use super::reduced::clean_stale_temp_files;
use super::scan::{ListedPhoto, match_photos};
use super::stage::{
    AnnotationStage, ImportXmpStage, PhotoTarget, StageContext, StageError, StageOutput,
};
use super::store::{Observation, PhotoAnnotationStore};
use super::vectors::PhotoVectorService;

/// Most failures kept (and pageable) per job.
const MAX_RECORDED_FAILURES: usize = 1000;
const LIST_PAGE_SIZE: usize = 500;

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
    /// Directory for temporary files of streamed remote photos; cleaned when a job starts.
    pub temp_dir: PathBuf,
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
    pub reason: String,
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
        }
    }

    fn fail(&mut self, failure: PhotoFailure) {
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
        let (photos_per_hour, estimated_remaining) = estimate_throughput(
            self.processed,
            self.discovered.saturating_sub(done),
            self.started.elapsed(),
        );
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
        if !self.context.consent.allows(&root) {
            return Err(ApplicationError::PermissionDenied);
        }
        let context = Arc::clone(&self.context);
        Ok(self.registry.start(
            PhotoJobParams { root },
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
    ) -> Result<Vec<PhotoFailure>, ApplicationError> {
        self.registry
            .page(id, offset, limit, |_, _, window| window.items)
    }

    /// Asks a job to stop; finished work stays and a new job resumes.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::NotFound`] for an unknown or evicted job.
    pub fn cancel(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.registry.cancel(id)
    }

    /// What the index holds for a photo.
    ///
    /// # Errors
    ///
    /// [`ApplicationError::Internal`] when the index fails.
    pub fn record(&self, photo: &Location) -> Result<Option<PhotoRecord>, ApplicationError> {
        self.context.store.record(photo).map_err(internal)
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

async fn run_job(job: Arc<Job<PhotoJobParams, PhotoJobState>>, context: Arc<JobContext>) {
    if let Err(error) = clean_stale_temp_files(&context.config.temp_dir) {
        tracing::warn!(%error, "could not clean stale photo temp files");
    }
    if let Some(vectors) = &context.vectors
        && let Err(error) = vectors.reconcile_with_consent().await
    {
        tracing::warn!(%error, "photo vector reconciliation failed");
    }
    let cancellation = job.cancellation().clone();
    let mut pending = vec![job.params().root.clone()];
    let mut visited: HashSet<String> = HashSet::new();
    while let Some(folder) = pending.pop() {
        if cancellation.is_cancelled() {
            break;
        }
        if !visited.insert(folder.uri.clone()) {
            continue;
        }
        if !context.consent.allows(&folder) {
            job.update(|state| state.skipped_folders += 1);
            continue;
        }
        match process_folder(&job, &context, &folder, &cancellation).await {
            Ok(subfolders) => pending.extend(subfolders),
            Err(message) => job.update(|state| {
                state.fail(PhotoFailure {
                    location: folder.clone(),
                    stage: None,
                    message,
                });
            }),
        }
    }
    let cancelled = cancellation.is_cancelled();
    job.update(|state| {
        state.status = if cancelled {
            PhotoJobStatus::Cancelled
        } else {
            PhotoJobStatus::Completed
        };
    });
}

/// Lists one folder completely, then processes its photos; returns the subfolders to walk.
async fn process_folder(
    job: &Arc<Job<PhotoJobParams, PhotoJobState>>,
    context: &Arc<JobContext>,
    folder: &Location,
    cancellation: &CancellationToken,
) -> Result<Vec<Location>, String> {
    let provider = context
        .providers
        .resolve(folder)
        .map_err(|error| error.to_string())?;
    let capabilities = provider
        .capabilities_for(folder)
        .map_err(|error| error.to_string())?;
    if !capabilities.contains(ProviderCapabilities::LIST) {
        return Err("the location cannot be listed".to_owned());
    }
    let mut entries = Vec::new();
    let mut continuation_token = None;
    loop {
        if cancellation.is_cancelled() {
            return Ok(Vec::new());
        }
        let page = provider
            .list(
                folder,
                ListOptions {
                    page_size: LIST_PAGE_SIZE,
                    continuation_token: continuation_token.take(),
                },
                cancellation.clone(),
            )
            .await
            .map_err(|error| error.to_string())?;
        entries.extend(page.entries);
        continuation_token = page.continuation_token;
        if continuation_token.is_none() {
            break;
        }
    }
    let revisions: Vec<EntryRevision> = provider
        .list_revisions(folder, cancellation.clone())
        .await
        .map_err(|error| error.to_string())?
        .unwrap_or_default();

    let subfolders: Vec<Location> = entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::Directory)
        .map(|entry| entry.location.clone())
        .collect();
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
    Ok(subfolders)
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
    let fail = |stage: Option<&str>, message: String| {
        job.update(|state| {
            state.fail(PhotoFailure {
                location: photo.location.clone(),
                stage: stage.map(str::to_owned),
                message,
            });
        });
    };
    let observation =
        match context
            .store
            .observe(&photo.location, &folder, &photo.key, photo.sidecar.as_ref())
        {
            Ok(observation) => observation,
            Err(error) => {
                job.update(|state| state.failed += 1);
                fail(None, error.to_string());
                return;
            }
        };
    let target = PhotoTarget {
        location: photo.location.clone(),
        sidecar: photo.sidecar.clone(),
    };
    let mut ran_any = false;
    let mut failed = false;
    for stage in &context.stages {
        if cancellation.is_cancelled() {
            return;
        }
        let id = stage.id();
        let mut unavailable = false;
        job.update(|state| unavailable = state.unavailable.iter().any(|u| u.stage == id));
        if unavailable {
            continue;
        }
        match context.store.is_stage_done(&photo.location, id) {
            Ok(true) => continue,
            Ok(false) => {}
            Err(error) => {
                failed = true;
                fail(Some(id), error.to_string());
                continue;
            }
        }
        let record = match context.store.record(&photo.location) {
            Ok(Some(record)) => record,
            Ok(None) => return,
            Err(error) => {
                failed = true;
                fail(Some(id), error.to_string());
                continue;
            }
        };
        if !stage.is_needed(&record) {
            continue;
        }
        let stage_context = StageContext {
            providers: &context.providers,
            photo: &target,
            record: &record,
            temp_dir: &context.config.temp_dir,
            cancellation: &cancellation,
        };
        ran_any = true;
        let stage_started = Instant::now();
        match stage.run(&stage_context).await {
            Ok(output) => {
                let imported = matches!(&output, StageOutput::Xmp(a) if !a.is_empty());
                let stored = match output {
                    StageOutput::Nothing => Ok(()),
                    StageOutput::Xmp(annotations) => {
                        context.store.apply_xmp(&photo.location, &annotations)
                    }
                    StageOutput::Generated(fields) => {
                        context.store.apply_generated(&photo.location, &fields)
                    }
                };
                match stored.and_then(|()| context.store.mark_stage_done(&photo.location, id)) {
                    Ok(()) => job.update(|state| {
                        state.count_stage_run(id, stage_started.elapsed());
                        if imported {
                            state.xmp_imported += 1;
                        }
                    }),
                    Err(error) => {
                        failed = true;
                        fail(Some(id), error.to_string());
                    }
                }
            }
            Err(StageError::Cancelled) => return,
            Err(StageError::Unavailable(reason)) => job.update(|state| {
                if !state.unavailable.iter().any(|u| u.stage == id) {
                    state.unavailable.push(UnavailableStage {
                        stage: id.to_owned(),
                        reason,
                    });
                }
            }),
            Err(StageError::Failed(message)) => {
                failed = true;
                fail(Some(id), message);
            }
        }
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

        assert_eq!(second.skipped_unchanged, 2);
        assert_eq!(second.processed, 0);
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
            StageError::Unavailable("the library does not use EmbeddingGemma 2".to_owned())
        })));
        let service = h.service(registry(None), Arc::new(AllowAll), vec![stage], 1);

        let progress = run(&service, &local(dir.path())).await;

        assert_eq!(progress.failed, 0);
        assert_eq!(
            progress.unavailable_stages,
            [UnavailableStage {
                stage: "fixed".to_owned(),
                reason: "the library does not use EmbeddingGemma 2".to_owned()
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
        assert_eq!(failures.len(), 3);
        assert!(
            failures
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
        assert_eq!(failures[0].stage.as_deref(), Some(XMP_IMPORT_STAGE));
        assert!(failures[0].message.contains("XMP sidecar"));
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
