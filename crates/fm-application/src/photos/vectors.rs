//! Photo image embeddings (task 0425, piece 2): the `image-embedding` stage, the backend that
//! reaches the semantic worker, cleanup of vectors after exclusions, and text-to-image search.
//!
//! The worker only ever receives an opaque id ([`super::store::vector_id`]) and bounded image
//! bytes. The app-side index maps ids back to locations, because locations are paths and names
//! that must never cross the worker boundary. Vectors themselves live in the dedicated `photos`
//! collection of the worker's semantic storage, which rebuilds it from its own catalogue.

use std::sync::Arc;

use async_trait::async_trait;
use fm_domain::Location;
use fm_knowledge::semantic::{
    PhotoVectorOperation, PhotoVectorOutcome, SemanticError, SemanticScope, SemanticService,
};
use thiserror::Error;

use super::job::PhotoConsent;
use super::model::PhotoRecord;
use super::reduced::{ReducedImageError, ReducedImageLimits, read_reduced_image_bounded};
use super::stage::{AnnotationStage, StageContext, StageError, StageOutput, UnavailableReason};
use super::store::{PhotoAnnotationStore, PhotoStoreError};

/// Id of the image embedding stage.
pub const IMAGE_EMBEDDING_STAGE: &str = "image-embedding";

/// Longest edge of the reduced image that is embedded.
pub const EMBEDDING_EDGE: u32 = 768;

/// Vector deletions sent to the worker per request.
const DELETE_BATCH: usize = 256;

/// Candidates fetched per wanted hit, because consent and mapping filtering drop some.
const SEARCH_OVERFETCH: u32 = 3;
/// Most hits one search returns.
pub const MAX_SEARCH_RESULTS: u32 = 200;
/// Most candidates the worker returns for one query.
const WORKER_MAX_RESULTS: u32 = 500;

/// Why a vector operation failed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PhotoVectorError {
    /// The library cannot embed images.
    #[error("the semantic library cannot embed images")]
    Unavailable,
    /// The operation was cancelled.
    #[error("cancelled")]
    Cancelled,
    /// The worker or the index failed.
    #[error("{0}")]
    Failed(String),
}

impl From<SemanticError> for PhotoVectorError {
    fn from(error: SemanticError) -> Self {
        match error {
            SemanticError::Unavailable => Self::Unavailable,
            SemanticError::Cancelled => Self::Cancelled,
            other => Self::Failed(other.to_string()),
        }
    }
}

impl From<PhotoStoreError> for PhotoVectorError {
    fn from(error: PhotoStoreError) -> Self {
        Self::Failed(error.to_string())
    }
}

/// One photo found by a text query.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoSearchHit {
    /// The photo.
    pub location: Location,
    /// Cosine similarity of the query and the photo.
    pub score: f64,
}

/// The vector side of the semantic worker, as the photo pipeline needs it.
#[async_trait]
pub trait PhotoVectorBackend: Send + Sync {
    /// Embeds one reduced image and stores the vector under `vector_id`.
    async fn embed(
        &self,
        vector_id: &str,
        media_type: &str,
        content: Vec<u8>,
        modified_at_ms: i64,
    ) -> Result<(), PhotoVectorError>;

    /// Deletes vectors; unknown ids are ignored.
    async fn delete(&self, vector_ids: Vec<String>) -> Result<(), PhotoVectorError>;

    /// The nearest photos to a text query as `(vector id, score)`, best first.
    async fn search(
        &self,
        query: &str,
        maximum: u32,
    ) -> Result<Vec<(String, f64)>, PhotoVectorError>;

    /// Whether the library can embed images at all.
    async fn available(&self) -> Result<(), PhotoVectorError>;
}

/// [`PhotoVectorBackend`] over the semantic capability (a real worker or the fake).
#[derive(Clone)]
pub struct SemanticPhotoVectors {
    semantic: SemanticService,
    scope: SemanticScope,
}

impl SemanticPhotoVectors {
    /// Photo vectors in `scope` of the semantic library behind `semantic`.
    #[must_use]
    pub const fn new(semantic: SemanticService, scope: SemanticScope) -> Self {
        Self { semantic, scope }
    }
}

#[async_trait]
impl PhotoVectorBackend for SemanticPhotoVectors {
    async fn embed(
        &self,
        vector_id: &str,
        media_type: &str,
        content: Vec<u8>,
        modified_at_ms: i64,
    ) -> Result<(), PhotoVectorError> {
        match self
            .semantic
            .photo_vectors(
                &self.scope,
                PhotoVectorOperation::Embed {
                    photo_id: vector_id.to_owned(),
                    media_type: media_type.to_owned(),
                    content,
                    modified_at_ms,
                },
            )
            .await?
        {
            PhotoVectorOutcome::Embedded => Ok(()),
            _ => Err(PhotoVectorError::Failed(
                "unexpected answer to an embed request".to_owned(),
            )),
        }
    }

    async fn delete(&self, vector_ids: Vec<String>) -> Result<(), PhotoVectorError> {
        match self
            .semantic
            .photo_vectors(
                &self.scope,
                PhotoVectorOperation::Delete {
                    photo_ids: vector_ids,
                },
            )
            .await?
        {
            PhotoVectorOutcome::Deleted { .. } => Ok(()),
            _ => Err(PhotoVectorError::Failed(
                "unexpected answer to a delete request".to_owned(),
            )),
        }
    }

    async fn search(
        &self,
        query: &str,
        maximum: u32,
    ) -> Result<Vec<(String, f64)>, PhotoVectorError> {
        match self
            .semantic
            .photo_vectors(
                &self.scope,
                PhotoVectorOperation::Search {
                    query: query.to_owned(),
                    maximum_results: maximum,
                },
            )
            .await?
        {
            PhotoVectorOutcome::Hits(hits) => Ok(hits
                .into_iter()
                .map(|hit| (hit.photo_id, hit.score))
                .collect()),
            _ => Err(PhotoVectorError::Failed(
                "unexpected answer to a search request".to_owned(),
            )),
        }
    }

    async fn available(&self) -> Result<(), PhotoVectorError> {
        self.semantic
            .photo_vectors(&self.scope, PhotoVectorOperation::Status)
            .await
            .map(|_| ())
            .map_err(PhotoVectorError::from)
    }
}

/// Stage 1 of the annotation job: embeds every photo's reduced image with EmbeddingGemma 2.
///
/// It runs for every photo (XMP carries no vectors), is recorded as done per photo like any
/// stage, and reports itself unavailable, once per job, on a library that cannot embed images.
pub struct ImageEmbeddingStage {
    store: Arc<PhotoAnnotationStore>,
    backend: Arc<dyn PhotoVectorBackend>,
    limits: ReducedImageLimits,
}

impl ImageEmbeddingStage {
    /// A stage writing through `backend` and recording ids in `store`.
    #[must_use]
    pub fn new(store: Arc<PhotoAnnotationStore>, backend: Arc<dyn PhotoVectorBackend>) -> Self {
        Self {
            store,
            backend,
            limits: ReducedImageLimits::default(),
        }
    }
}

fn unavailable() -> StageError {
    StageError::Unavailable(UnavailableReason::NeedsGemmaImageLibrary)
}

#[async_trait]
impl AnnotationStage for ImageEmbeddingStage {
    fn id(&self) -> &'static str {
        IMAGE_EMBEDDING_STAGE
    }

    fn is_needed(&self, _record: &PhotoRecord) -> bool {
        true
    }

    async fn run(&self, context: &StageContext<'_>) -> Result<StageOutput, StageError> {
        // Ask first: on an E5 library no photo is read, decoded or downloaded for nothing.
        match self.backend.available().await {
            Ok(()) => {}
            Err(PhotoVectorError::Unavailable) => return Err(unavailable()),
            Err(PhotoVectorError::Cancelled) => return Err(StageError::Cancelled),
            Err(PhotoVectorError::Failed(message)) => return Err(StageError::Failed(message)),
        }
        let photo = &context.photo.location;
        let image = read_reduced_image_bounded(
            context.providers,
            photo,
            EMBEDDING_EDGE,
            self.limits,
            context.temp_dir,
            context.cancellation,
        )
        .await
        .map_err(|error| match error {
            ReducedImageError::Cancelled => StageError::Cancelled,
            other => StageError::Failed(other.to_string()),
        })?;
        let vector_id = self
            .store
            .begin_vector(photo)
            .map_err(|error| StageError::Failed(error.to_string()))?;
        let embedded = tokio::select! {
            () = context.cancellation.cancelled() => return Err(StageError::Cancelled),
            result = self.backend.embed(&vector_id, &image.content_type, image.bytes, context.photo.modified_at_ms) => result,
        };
        match embedded {
            Ok(()) => {}
            Err(PhotoVectorError::Unavailable) => return Err(unavailable()),
            Err(PhotoVectorError::Cancelled) => return Err(StageError::Cancelled),
            Err(PhotoVectorError::Failed(message)) => return Err(StageError::Failed(message)),
        }
        // An exclusion (or the photo vanishing) that arrived while the embedding was in flight
        // removed the mapping and queued the deletion, which may have been sent before this
        // vector landed. Delete it again now, so no vector outlives its consent.
        let still_mapped = self
            .store
            .vector_is_mapped(&vector_id)
            .map_err(|error| StageError::Failed(error.to_string()))?;
        if !still_mapped {
            self.backend
                .delete(vec![vector_id])
                .await
                .map_err(|error| StageError::Failed(error.to_string()))?;
            return Err(StageError::Cancelled);
        }
        Ok(StageOutput::Nothing)
    }
}

/// Keeps vectors and the annotation index consistent and answers text-to-image queries.
pub struct PhotoVectorService {
    store: Arc<PhotoAnnotationStore>,
    backend: Arc<dyn PhotoVectorBackend>,
    consent: Arc<dyn PhotoConsent>,
}

impl PhotoVectorService {
    /// A service over the index, the worker backend and the consent policy.
    #[must_use]
    pub fn new(
        store: Arc<PhotoAnnotationStore>,
        backend: Arc<dyn PhotoVectorBackend>,
        consent: Arc<dyn PhotoConsent>,
    ) -> Self {
        Self {
            store,
            backend,
            consent,
        }
    }

    /// Sends every queued vector deletion (from exclusions and vanished photos) to the worker.
    /// Resumable and idempotent: ids leave the queue only after the worker confirmed, and
    /// deleting an id twice is harmless. Returns how many ids were deleted.
    ///
    /// # Errors
    ///
    /// The first failing batch; what was confirmed stays confirmed.
    pub async fn drain_vector_deletes(&self) -> Result<usize, PhotoVectorError> {
        let mut deleted = 0;
        loop {
            let batch = self.store.pending_vector_deletes(DELETE_BATCH)?;
            if batch.is_empty() {
                return Ok(deleted);
            }
            self.backend.delete(batch.clone()).await?;
            self.store.clear_pending_vector_deletes(&batch)?;
            deleted += batch.len();
        }
    }

    /// Removes the derived data (annotations and vectors) of every indexed folder the policy no
    /// longer consents to. Covers a crash between an exclusion becoming durable and its cleanup.
    /// Returns the number of photos removed.
    ///
    /// # Errors
    ///
    /// Index or worker failures.
    pub async fn reconcile_with_consent(&self) -> Result<usize, PhotoVectorError> {
        let mut removed = 0;
        for folder in self.store.photo_folders()? {
            if !self.consent.allows(&folder) {
                removed += self.store.remove_under(&folder)?.len();
            }
        }
        self.drain_vector_deletes().await?;
        Ok(removed)
    }

    /// Photos matching a text query, best first. Only photos of folders the policy consents to
    /// *now* are returned, whatever the worker still holds.
    ///
    /// # Errors
    ///
    /// [`PhotoVectorError::Unavailable`] when the library cannot embed images.
    pub async fn search_text(
        &self,
        query: &str,
        limit: u32,
    ) -> Result<Vec<PhotoSearchHit>, PhotoVectorError> {
        let limit = limit.clamp(1, MAX_SEARCH_RESULTS);
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let wanted = limit
            .saturating_mul(SEARCH_OVERFETCH)
            .min(WORKER_MAX_RESULTS);
        let candidates = self.backend.search(query, wanted).await?;
        let ids: Vec<String> = candidates.iter().map(|(id, _)| id.clone()).collect();
        let locations = self.store.locations_for_vectors(&ids)?;
        let mut hits = Vec::new();
        for (id, score) in candidates {
            let Some((_, location)) = locations.iter().find(|(found, _)| *found == id) else {
                continue;
            };
            let allowed = match location.parent() {
                Ok(Some(folder)) => self.consent.allows(&folder),
                _ => false,
            };
            if allowed {
                hits.push(PhotoSearchHit {
                    location: location.clone(),
                    score,
                });
            }
            if hits.len() >= limit as usize {
                break;
            }
        }
        Ok(hits)
    }
}

impl PhotoVectorService {
    /// Photos whose caption, keywords or names contain every word of `query` (task 0426), best
    /// match first. Works on any library, E5 included: it reads the annotation index, not the
    /// worker. Only photos of folders the policy consents to *now* are returned.
    ///
    /// # Errors
    ///
    /// [`PhotoVectorError::Failed`] when the index fails.
    pub fn search_annotations(
        &self,
        query: &str,
        limit: u32,
    ) -> Result<Vec<PhotoSearchHit>, PhotoVectorError> {
        let limit = limit.clamp(1, MAX_SEARCH_RESULTS) as usize;
        let candidates = self
            .store
            .search_annotations(query, limit.saturating_mul(SEARCH_OVERFETCH as usize))?;
        Ok(candidates
            .into_iter()
            .filter(|(location, _)| match location.parent() {
                Ok(Some(folder)) => self.consent.allows(&folder),
                _ => false,
            })
            .take(limit)
            .map(|(location, matches)| PhotoSearchHit {
                location,
                score: f64::from(matches),
            })
            .collect())
    }
}

/// Merges the photos found by what they show with those found by their caption and keywords
/// (reciprocal rank fusion: the two scores are not comparable), best first.
#[must_use]
pub fn fuse_photo_hits(
    visual: Vec<PhotoSearchHit>,
    text: Vec<PhotoSearchHit>,
    limit: usize,
) -> Vec<PhotoSearchHit> {
    const RANK_OFFSET: f64 = 60.0;
    let mut fused: Vec<PhotoSearchHit> = Vec::new();
    for list in [visual, text] {
        for (rank, hit) in list.into_iter().enumerate() {
            let share = 1.0 / (RANK_OFFSET + rank as f64 + 1.0);
            match fused
                .iter_mut()
                .find(|known| known.location == hit.location)
            {
                Some(known) => known.score += share,
                None => fused.push(PhotoSearchHit {
                    location: hit.location,
                    score: share,
                }),
            }
        }
    }
    fused.sort_by(|a, b| b.score.total_cmp(&a.score));
    fused.truncate(limit);
    fused
}

/// Cleans the photo index and its vectors when the semantic library confirms an exclusion.
///
/// The index part is synchronous and durable (the folder's photos are removed and their vector
/// ids queued in one transaction); sending the deletions to the worker is spawned on the
/// running runtime and retried by the next job start, by
/// [`PhotoVectorService::reconcile_with_consent`] and by an explicit drain, so a stopped worker
/// or a crash loses nothing.
pub struct PhotoExclusionCleanup {
    store: Arc<PhotoAnnotationStore>,
    vectors: Arc<PhotoVectorService>,
}

impl PhotoExclusionCleanup {
    /// An observer for [`fm_knowledge::semantic_library::SemanticLibraryService::with_exclusion_observer`].
    #[must_use]
    pub fn new(store: Arc<PhotoAnnotationStore>, vectors: Arc<PhotoVectorService>) -> Self {
        Self { store, vectors }
    }
}

impl fm_knowledge::semantic_library::SemanticExclusionObserver for PhotoExclusionCleanup {
    fn excluded(&self, location: &Location) {
        if let Err(error) = self.store.remove_under(location) {
            tracing::warn!(%error, "photo index cleanup after an exclusion failed");
            return;
        }
        let vectors = Arc::clone(&self.vectors);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if let Err(error) = vectors.drain_vector_deletes().await {
                    tracing::warn!(%error, "photo vector cleanup after an exclusion failed");
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use fm_domain::WorkspaceId;
    use fm_knowledge::semantic::{
        FakePhotoLabeler, FakeSemanticCapability, LibraryId, SemanticCapability, TenantId,
    };
    use fm_knowledge::semantic_library::{
        SemanticAccessContext, SemanticFolderConsent, SemanticFolderContext, SemanticLibraryService,
    };
    use tokio::sync::Notify;
    use tokio_util::sync::CancellationToken;
    use uuid::Uuid;

    use super::*;
    use crate::photos::job::{PhotoAnnotationService, PhotoJobConfig, PhotoJobStatus};
    use crate::photos::stage::PhotoTarget;
    use crate::photos::store::vector_id;
    use crate::photos::test_support::{local, registry};

    const HOST: SemanticAccessContext = SemanticAccessContext::Host;

    /// A solid-colour JPEG: red, green or blue.
    fn solid_jpeg(colour: &str) -> Vec<u8> {
        let pixel = match colour {
            "red" => image::Rgb([230, 10, 10]),
            "green" => image::Rgb([10, 230, 10]),
            _ => image::Rgb([10, 10, 230]),
        };
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(64, 64, pixel))
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
            .expect("encode");
        bytes
    }

    /// Describes a JPEG by its dominant channel, so the fake embeds it like the word.
    fn colour_labeler() -> FakePhotoLabeler {
        Arc::new(|bytes: &[u8]| {
            let pixel = image::load_from_memory(bytes)
                .map(|decoded| *decoded.to_rgb8().get_pixel(32.min(decoded.width() - 1), 0))
                .unwrap_or(image::Rgb([0, 0, 0]));
            let [r, g, b] = pixel.0;
            if r > g && r > b {
                "red"
            } else if g > r && g > b {
                "green"
            } else {
                "blue"
            }
            .to_owned()
        })
    }

    fn scope() -> SemanticScope {
        SemanticScope::new(TenantId::new("device-local"), LibraryId::new("library"))
    }

    struct AllowAll;

    impl PhotoConsent for AllowAll {
        fn allows(&self, _folder: &Location) -> bool {
            true
        }
    }

    /// Consent that can be withdrawn for folders at or below a path, without any cleanup.
    #[derive(Default)]
    struct Withdrawable(std::sync::Mutex<Vec<Location>>);

    impl Withdrawable {
        fn withdraw(&self, folder: Location) {
            self.0.lock().unwrap().push(folder);
        }
    }

    impl PhotoConsent for Withdrawable {
        fn allows(&self, folder: &Location) -> bool {
            !self.0.lock().unwrap().iter().any(|gone| {
                folder.uri == gone.uri
                    || folder
                        .uri
                        .strip_prefix(&gone.uri)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
        }
    }

    /// The real semantic library service as the consent source (set once the service exists,
    /// because the service itself holds the observer that needs this consent).
    struct ServiceConsent {
        service: std::sync::OnceLock<Arc<SemanticLibraryService>>,
        workspace: WorkspaceId,
    }

    impl PhotoConsent for ServiceConsent {
        fn allows(&self, folder: &Location) -> bool {
            let Some(service) = self.service.get() else {
                return false;
            };
            matches!(
                service
                    .folder_status(
                        &HOST,
                        &SemanticFolderContext::new(self.workspace, folder.clone())
                    )
                    .map(|status| status.consent),
                Ok(SemanticFolderConsent::IncludedHere
                    | SemanticFolderConsent::InheritedFromParent)
            )
        }
    }

    /// A backend that can hold an embedding in flight, delay one photo, and fail deletions.
    struct Controlled {
        inner: SemanticPhotoVectors,
        hold_embeds: std::sync::atomic::AtomicBool,
        embed_started: Notify,
        release: Notify,
        slow_ids: std::sync::Mutex<HashSet<String>>,
        fail_deletes: AtomicUsize,
        delete_calls: AtomicUsize,
    }

    impl Controlled {
        fn new(inner: SemanticPhotoVectors) -> Self {
            Self {
                inner,
                hold_embeds: false.into(),
                embed_started: Notify::new(),
                release: Notify::new(),
                slow_ids: std::sync::Mutex::default(),
                fail_deletes: AtomicUsize::new(0),
                delete_calls: AtomicUsize::new(0),
            }
        }
    }

    #[async_trait]
    impl PhotoVectorBackend for Controlled {
        async fn embed(
            &self,
            vector_id: &str,
            media_type: &str,
            content: Vec<u8>,
            modified_at_ms: i64,
        ) -> Result<(), PhotoVectorError> {
            if self.hold_embeds.load(Ordering::SeqCst) {
                self.embed_started.notify_one();
                self.release.notified().await;
            }
            if self.slow_ids.lock().unwrap().contains(vector_id) {
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
            self.inner
                .embed(vector_id, media_type, content, modified_at_ms)
                .await
        }

        async fn delete(&self, vector_ids: Vec<String>) -> Result<(), PhotoVectorError> {
            self.delete_calls.fetch_add(1, Ordering::SeqCst);
            if self
                .fail_deletes
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok()
            {
                return Err(PhotoVectorError::Failed("worker stopped".to_owned()));
            }
            self.inner.delete(vector_ids).await
        }

        async fn search(
            &self,
            query: &str,
            maximum: u32,
        ) -> Result<Vec<(String, f64)>, PhotoVectorError> {
            self.inner.search(query, maximum).await
        }

        async fn available(&self) -> Result<(), PhotoVectorError> {
            self.inner.available().await
        }
    }

    struct Harness {
        data: tempfile::TempDir,
        album: tempfile::TempDir,
        store: Arc<PhotoAnnotationStore>,
        fake: Arc<FakeSemanticCapability>,
        backend: Arc<Controlled>,
    }

    impl Harness {
        fn new(gemma: bool) -> Self {
            let data = tempfile::tempdir().unwrap();
            let album = tempfile::tempdir().unwrap();
            let mut fake = FakeSemanticCapability::new();
            if gemma {
                fake = fake.with_photo_vectors(colour_labeler());
            }
            let fake = Arc::new(fake);
            let service = SemanticService::new(Arc::clone(&fake) as Arc<dyn SemanticCapability>);
            let backend = Arc::new(Controlled::new(SemanticPhotoVectors::new(service, scope())));
            Self {
                store: Arc::new(PhotoAnnotationStore::open(data.path()).unwrap()),
                data,
                album,
                fake,
                backend,
            }
        }

        fn photo(&self, relative: &str, colour: &str) -> Location {
            let path = self.album.path().join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, solid_jpeg(colour)).unwrap();
            local(&path)
        }

        fn vectors(&self, consent: Arc<dyn PhotoConsent>) -> Arc<PhotoVectorService> {
            Arc::new(PhotoVectorService::new(
                Arc::clone(&self.store),
                Arc::clone(&self.backend) as Arc<dyn PhotoVectorBackend>,
                consent,
            ))
        }

        fn service(&self, consent: Arc<dyn PhotoConsent>) -> PhotoAnnotationService {
            let vectors = self.vectors(Arc::clone(&consent));
            let stage = ImageEmbeddingStage::new(
                Arc::clone(&self.store),
                Arc::clone(&self.backend) as Arc<dyn PhotoVectorBackend>,
            );
            PhotoAnnotationService::new(
                Arc::new(registry(None)),
                Arc::clone(&self.store),
                consent,
                vec![Arc::new(stage)],
                PhotoJobConfig {
                    concurrency: 4,
                    read_embedded_xmp: false,
                    deferred_concurrency: 1,
                    temp_dir: self.data.path().join("tmp"),
                },
            )
            .with_vectors(vectors)
        }

        async fn run(
            &self,
            service: &PhotoAnnotationService,
        ) -> crate::photos::job::PhotoJobProgress {
            let id = service.start(local(self.album.path())).unwrap();
            loop {
                let progress = service.progress(id).unwrap();
                if progress.status != PhotoJobStatus::Running {
                    return progress;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }

        fn stored_ids(&self) -> Vec<String> {
            self.fake.stored_photo_ids(&scope())
        }
    }

    fn sorted(mut ids: Vec<String>) -> Vec<String> {
        ids.sort();
        ids
    }

    #[tokio::test]
    async fn the_job_embeds_each_photo_once_under_an_opaque_id_and_times_the_stage() {
        let h = Harness::new(true);
        let red = h.photo("a/red.jpg", "red");
        let blue = h.photo("b/blue.jpg", "blue");
        let service = h.service(Arc::new(AllowAll));

        let progress = h.run(&service).await;

        assert_eq!(progress.failed, 0);
        assert_eq!(
            sorted(h.stored_ids()),
            sorted(vec![vector_id(&red), vector_id(&blue)])
        );
        assert!(
            h.stored_ids()
                .iter()
                .all(|id| !id.contains("red") && !id.contains("blue")),
            "the worker sees ids, never names"
        );
        let timing = progress
            .stage_timings
            .iter()
            .find(|t| t.stage == IMAGE_EMBEDDING_STAGE)
            .expect("timing");
        assert_eq!(timing.runs, 2);
        assert!(timing.mean().is_some());
        assert_eq!(h.store.vector_count().unwrap(), 2);

        // Unchanged photos are not embedded again.
        let again = h.run(&service).await;
        assert_eq!(h.fake.photo_embed_calls(), 2);
        assert_eq!(again.skipped_unchanged, 2);
    }

    #[tokio::test]
    async fn an_e5_library_reports_the_stage_unavailable_reads_no_image_and_xmp_still_imports() {
        let h = Harness::new(false);
        let photo = h.photo("a.jpg", "red");
        std::fs::write(
            h.album.path().join("a.jpg.xmp"),
            crate::photos::test_support::SIDECAR_WITH_DESCRIPTION,
        )
        .unwrap();
        let service = h.service(Arc::new(AllowAll));

        let progress = h.run(&service).await;

        assert_eq!(progress.failed, 0);
        assert_eq!(progress.unavailable_stages.len(), 1);
        assert_eq!(progress.unavailable_stages[0].stage, IMAGE_EMBEDDING_STAGE);
        assert_eq!(
            progress.unavailable_stages[0].reason,
            UnavailableReason::NeedsGemmaImageLibrary
        );
        assert_eq!(h.fake.photo_embed_calls(), 0);
        assert!(h.stored_ids().is_empty());
        let record = service.record(&photo).unwrap().unwrap();
        assert!(record.description.is_some(), "XMP import is independent");
        assert!(
            !h.store
                .is_stage_done(&photo, IMAGE_EMBEDDING_STAGE)
                .unwrap()
        );
    }

    #[tokio::test]
    async fn text_queries_find_photos_best_first_with_their_locations() {
        let h = Harness::new(true);
        let red = h.photo("a/red.jpg", "red");
        let blue = h.photo("a/blue.jpg", "blue");
        let green = h.photo("b/green.jpg", "green");
        let consent: Arc<dyn PhotoConsent> = Arc::new(AllowAll);
        let service = h.service(Arc::clone(&consent));
        h.run(&service).await;
        let vectors = h.vectors(consent);

        let hits = vectors.search_text("a red car", 10).await.unwrap();

        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].location, red);
        assert!(hits[0].score > hits[1].score);
        assert!(hits.iter().any(|hit| hit.location == blue));
        assert!(hits.iter().any(|hit| hit.location == green));
        assert_eq!(
            vectors.search_text("green", 1).await.unwrap()[0].location,
            green
        );
        assert!(vectors.search_text("  ", 5).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn search_on_an_e5_library_is_unavailable() {
        let h = Harness::new(false);
        let vectors = h.vectors(Arc::new(AllowAll));
        assert_eq!(
            vectors.search_text("red", 5).await.unwrap_err(),
            PhotoVectorError::Unavailable
        );
    }

    #[tokio::test]
    async fn search_respects_consent_at_query_time_even_before_cleanup_ran() {
        let h = Harness::new(true);
        let kept = h.photo("kept/red.jpg", "red");
        let withdrawn = h.photo("private/red.jpg", "red");
        let consent = Arc::new(Withdrawable::default());
        let service = h.service(Arc::clone(&consent) as Arc<dyn PhotoConsent>);
        h.run(&service).await;
        consent.withdraw(local(&h.album.path().join("private")));
        let vectors = h.vectors(consent);

        let hits = vectors.search_text("red", 10).await.unwrap();

        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].location, kept);
        assert_ne!(hits[0].location, withdrawn);
        // The worker still holds both: only the query-time filter hid the withdrawn one.
        assert_eq!(h.stored_ids().len(), 2);
    }

    #[tokio::test]
    async fn excluding_a_folder_removes_its_annotations_and_vectors_and_is_idempotent() {
        let h = Harness::new(true);
        let kept = h.photo("kept/a.jpg", "red");
        let gone = h.photo("private/b.jpg", "blue");
        let vectors = h.vectors(Arc::new(AllowAll));
        let service = h.service(Arc::new(AllowAll));
        h.run(&service).await;
        assert_eq!(h.stored_ids().len(), 2);

        let removed = service
            .exclude_folder(&local(&h.album.path().join("private")))
            .unwrap();
        assert_eq!(removed, std::slice::from_ref(&gone));
        assert_eq!(vectors.drain_vector_deletes().await.unwrap(), 1);

        assert_eq!(h.stored_ids(), [vector_id(&kept)]);
        assert!(service.record(&gone).unwrap().is_none());
        assert_eq!(vectors.drain_vector_deletes().await.unwrap(), 0);
        assert!(h.store.pending_vector_deletes(10).unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_failed_cleanup_is_resumed_without_repeating_confirmed_work() {
        let h = Harness::new(true);
        h.photo("private/b.jpg", "blue");
        h.photo("private/c.jpg", "red");
        let vectors = h.vectors(Arc::new(AllowAll));
        let service = h.service(Arc::new(AllowAll));
        h.run(&service).await;
        service
            .exclude_folder(&local(&h.album.path().join("private")))
            .unwrap();
        h.backend.fail_deletes.store(1, Ordering::SeqCst);

        assert!(vectors.drain_vector_deletes().await.is_err());
        assert_eq!(h.store.pending_vector_deletes(10).unwrap().len(), 2);
        assert_eq!(
            h.stored_ids().len(),
            2,
            "nothing deleted yet, nothing forgotten"
        );

        assert_eq!(vectors.drain_vector_deletes().await.unwrap(), 2);
        assert!(h.stored_ids().is_empty());
    }

    #[tokio::test]
    async fn a_vanished_photo_loses_its_vector_when_the_job_prunes_it() {
        let h = Harness::new(true);
        let stays = h.photo("stays.jpg", "red");
        let vanishes = h.photo("vanishes.jpg", "blue");
        let service = h.service(Arc::new(AllowAll));
        h.run(&service).await;
        assert_eq!(h.stored_ids().len(), 2);
        std::fs::remove_file(vanishes.to_native_path().unwrap()).unwrap();

        let progress = h.run(&service).await;

        assert_eq!(progress.removed, 1);
        assert_eq!(h.stored_ids(), [vector_id(&stays)]);
    }

    #[tokio::test]
    async fn a_job_start_reconciles_folders_that_lost_consent_while_cleanup_never_ran() {
        let h = Harness::new(true);
        let kept = h.photo("kept/a.jpg", "red");
        h.photo("private/b.jpg", "blue");
        let consent = Arc::new(Withdrawable::default());
        let service = h.service(Arc::clone(&consent) as Arc<dyn PhotoConsent>);
        h.run(&service).await;
        // The exclusion became durable but the process died before the observer ran.
        consent.withdraw(local(&h.album.path().join("private")));

        let id = service.start(local(&h.album.path().join("kept"))).unwrap();
        while service.progress(id).unwrap().status == PhotoJobStatus::Running {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        assert_eq!(h.stored_ids(), [vector_id(&kept)]);
        assert_eq!(h.store.photo_count().unwrap(), 1);
    }

    fn target(location: &Location) -> PhotoTarget {
        PhotoTarget {
            location: location.clone(),
            sidecar: None,
            modified_at_ms: 0,
        }
    }

    #[tokio::test]
    async fn an_exclusion_during_an_in_flight_embedding_leaves_no_vector_behind() {
        let h = Harness::new(true);
        let photo = h.photo("private/b.jpg", "blue");
        let folder = local(&h.album.path().join("private"));
        h.store
            .observe(
                &photo,
                &folder,
                &crate::photos::model::PhotoChangeKey {
                    photo: "k".to_owned(),
                    sidecar: None,
                },
                None,
            )
            .unwrap();
        let vectors = h.vectors(Arc::new(AllowAll));
        let stage = Arc::new(ImageEmbeddingStage::new(
            Arc::clone(&h.store),
            Arc::clone(&h.backend) as Arc<dyn PhotoVectorBackend>,
        ));
        h.backend.hold_embeds.store(true, Ordering::SeqCst);
        let running = {
            let (stage, store, providers, photo_target, temp) = (
                Arc::clone(&stage),
                Arc::clone(&h.store),
                Arc::new(registry(None)),
                target(&photo),
                h.data.path().join("tmp"),
            );
            tokio::spawn(async move {
                let record = store.record(&photo_target.location).unwrap().unwrap();
                let cancellation = CancellationToken::new();
                stage
                    .run(&StageContext {
                        providers: &providers,
                        photo: &photo_target,
                        record: &record,
                        temp_dir: &temp,
                        cancellation: &cancellation,
                    })
                    .await
            })
        };
        h.backend.embed_started.notified().await;

        // The exclusion arrives, and its cleanup finishes, while the embedding is in flight.
        h.store.remove_under(&folder).unwrap();
        vectors.drain_vector_deletes().await.unwrap();
        assert!(h.stored_ids().is_empty());
        h.backend.release.notify_one();
        let outcome = running.await.unwrap();

        assert!(matches!(outcome, Err(StageError::Cancelled)));
        assert!(
            h.stored_ids().is_empty(),
            "the vector that landed after the cleanup was deleted again"
        );
        assert!(h.store.pending_vector_deletes(10).unwrap().len() <= 1);
    }

    #[tokio::test]
    async fn embeddings_finishing_out_of_order_each_land_under_their_own_photo() {
        let h = Harness::new(true);
        let first = h.photo("a.jpg", "red");
        let second = h.photo("b.jpg", "blue");
        let third = h.photo("c.jpg", "green");
        // Whichever photo is slow, the others finish first.
        h.backend.slow_ids.lock().unwrap().insert(vector_id(&first));
        h.backend
            .slow_ids
            .lock()
            .unwrap()
            .insert(vector_id(&second));
        let consent: Arc<dyn PhotoConsent> = Arc::new(AllowAll);
        let service = h.service(Arc::clone(&consent));

        let progress = h.run(&service).await;

        assert_eq!(progress.failed, 0);
        let vectors = h.vectors(consent);
        for (query, expected) in [("red", &first), ("blue", &second), ("green", &third)] {
            assert_eq!(
                &vectors.search_text(query, 1).await.unwrap()[0].location,
                expected
            );
        }
    }

    #[tokio::test]
    async fn the_real_library_service_exclusion_cleans_annotations_and_vectors() {
        let h = Harness::new(true);
        let kept = h.photo("kept/a.jpg", "red");
        let gone = h.photo("private/b.jpg", "blue");
        let workspace = WorkspaceId::from(Uuid::from_u128(10));
        let consent = Arc::new(ServiceConsent {
            service: std::sync::OnceLock::new(),
            workspace,
        });
        let vectors = h.vectors(Arc::clone(&consent) as Arc<dyn PhotoConsent>);
        let observer = Arc::new(PhotoExclusionCleanup::new(
            Arc::clone(&h.store),
            Arc::clone(&vectors),
        ));
        let library = Arc::new(
            SemanticLibraryService::deterministic_mock().with_exclusion_observer(observer),
        );
        assert!(consent.service.set(Arc::clone(&library)).is_ok());
        let root = SemanticFolderContext::new(workspace, local(h.album.path()));
        let preview = library
            .preview_enrolment(&HOST, root.clone(), true)
            .unwrap();
        let revision = library
            .confirm_enrolment(
                &HOST,
                &preview.confirmation_id,
                preview.policy_revision,
                &root,
            )
            .unwrap()
            .revision;
        let service = h.service(Arc::clone(&consent) as Arc<dyn PhotoConsent>);
        h.run(&service).await;
        assert_eq!(h.stored_ids().len(), 2);

        let private = SemanticFolderContext::new(workspace, local(&h.album.path().join("private")));
        let plan = library
            .plan_exclusion(&HOST, private.clone(), revision)
            .unwrap();
        library
            .confirm_exclusion(&HOST, &plan.confirmation_id, plan.policy_revision, &private)
            .unwrap();

        // The index part is synchronous; the worker deletion follows on the runtime.
        assert!(service.record(&gone).unwrap().is_none());
        assert!(service.record(&kept).unwrap().is_some());
        for _ in 0..200 {
            if h.stored_ids().len() == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(h.stored_ids(), [vector_id(&kept)]);
        // The excluded folder is also invisible to search through the real consent.
        let hits = vectors.search_text("blue", 10).await.unwrap();
        assert!(hits.iter().all(|hit| hit.location != gone));
        assert_eq!(hits.len(), 1);
    }
}
