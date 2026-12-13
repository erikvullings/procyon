//! Zero-shot tags and caption reuse from the photo embeddings (task 0433).
//!
//! Both stages work on the vectors the `image-embedding` stage already stored, so no photo is
//! read again and no model is called per photo:
//!
//! * [`TagStage`] compares the photo's vector with the label vocabulary
//!   ([`super::labels::LabelVocabulary`]) in the worker and stores the labels above their
//!   threshold as generated tags with method `zero-shot` and the score. XMP tags are never
//!   replaced and never duplicated.
//! * [`CaptionReuseStage`] lets a photo copy the description of a near-duplicate neighbour
//!   (same burst: similar and close in time), marked as reused with the source photo, so the
//!   caption model ([`super::caption`]) is not called for it. The pure rules are in
//!   [`super::reuse`].
//!
//! Both need an EmbeddingGemma 2 library: on an E5 library they report the existing
//! [`UnavailableReason::NeedsGemmaImageLibrary`].

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use fm_settings::{PhotoLabelSetting, PhotoTagSettings};

use super::labels::{LabelCalibration, LabelVocabulary};
use super::model::{PhotoRecord, TagScore};
use super::reuse::{Neighbour, ReuseRules, choose_source};
use super::stage::{AnnotationStage, StageContext, StageError, StageOutput, UnavailableReason};
use super::store::{PhotoAnnotationStore, vector_id};
use super::vectors::{PhotoVectorBackend, PhotoVectorError};

/// Id of the zero-shot tag stage.
pub const TAG_STAGE: &str = "zero-shot-tags";
/// Id of the caption reuse stage.
pub const CAPTION_REUSE_STAGE: &str = "caption-reuse";
/// Neighbours looked at per photo when searching a caption to reuse.
const NEIGHBOUR_CANDIDATES: u32 = 16;

/// The person's settings the two stages read at the time a job runs, so a change made in
/// Settings takes effect for the next job.
pub trait PhotoTagSettingsSource: Send + Sync {
    /// Labels the person added.
    fn custom_labels(&self) -> Vec<PhotoLabelSetting>;
    /// The time window of caption reuse; zero switches reuse off.
    fn reuse_window(&self) -> Duration;
}

/// Settings held in memory and replaceable: the default for hosts that do not read live
/// settings, and for tests.
#[derive(Debug, Default)]
pub struct FixedTagSettings(Mutex<PhotoTagSettings>);

impl FixedTagSettings {
    /// Settings with the given values.
    #[must_use]
    pub fn new(settings: PhotoTagSettings) -> Self {
        Self(Mutex::new(settings))
    }

    /// Replaces the values.
    pub fn set(&self, settings: PhotoTagSettings) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = settings;
    }
}

impl PhotoTagSettingsSource for FixedTagSettings {
    fn custom_labels(&self) -> Vec<PhotoLabelSetting> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .labels
            .clone()
    }

    fn reuse_window(&self) -> Duration {
        Duration::from_secs(
            u64::from(
                self.0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .caption_reuse_window_minutes,
            ) * 60,
        )
    }
}

/// Settings read live from the application's settings.
pub struct LiveTagSettings(pub Arc<Mutex<fm_settings::Settings>>);

impl PhotoTagSettingsSource for LiveTagSettings {
    fn custom_labels(&self) -> Vec<PhotoLabelSetting> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .photo_tags
            .labels
            .clone()
    }

    fn reuse_window(&self) -> Duration {
        Duration::from_secs(
            u64::from(
                self.0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .photo_tags
                    .caption_reuse_window_minutes,
            ) * 60,
        )
    }
}

/// The label vocabulary in force: the built-in one plus the person's labels.
#[must_use]
pub fn current_vocabulary(settings: &dyn PhotoTagSettingsSource) -> LabelVocabulary {
    LabelVocabulary::builtin().with_custom(&settings.custom_labels())
}

fn backend_error(error: PhotoVectorError) -> StageError {
    match error {
        PhotoVectorError::Unavailable => {
            StageError::Unavailable(UnavailableReason::NeedsGemmaImageLibrary)
        }
        PhotoVectorError::Cancelled => StageError::Cancelled,
        PhotoVectorError::Failed(message) => StageError::Failed(message),
    }
}

/// Below this many stored photo vectors the library is too small to average: tags use the raw
/// scores until there are enough.
const MIN_CALIBRATION_PHOTOS: usize = 50;
/// The library sample the averages come from; a stable sample of at most this many vectors.
const MAX_CALIBRATION_PHOTOS: usize = 5_000;
/// Vectors scored per worker call while averaging.
/// Photos per label-score request; the worker accepts at most 64 (`MAX_LABEL_SCORE_PHOTOS`).
const CALIBRATION_BATCH: usize = 64;

/// Tags a photo with the labels its embedding is close to, relative to how the whole library
/// scores each label. The library averages are computed once per job (see [`Self::prepare`]).
pub struct TagStage {
    store: Arc<PhotoAnnotationStore>,
    backend: Arc<dyn PhotoVectorBackend>,
    settings: Arc<dyn PhotoTagSettingsSource>,
    calibration: Mutex<Option<Arc<LabelCalibration>>>,
}

impl TagStage {
    /// A stage scoring through `backend` with the vocabulary the settings give.
    #[must_use]
    pub fn new(
        store: Arc<PhotoAnnotationStore>,
        backend: Arc<dyn PhotoVectorBackend>,
        settings: Arc<dyn PhotoTagSettingsSource>,
    ) -> Self {
        Self {
            store,
            backend,
            settings,
            calibration: Mutex::new(None),
        }
    }

    fn remembered(&self) -> Option<Arc<LabelCalibration>> {
        self.calibration
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The library averages for `vocabulary`, computed on first use within a job. `None` while
    /// the library is too small to average.
    async fn calibration(
        &self,
        context: &StageContext<'_>,
        vocabulary: &LabelVocabulary,
    ) -> Result<Option<Arc<LabelCalibration>>, StageError> {
        if let Some(known) = self.remembered() {
            return Ok(Some(known));
        }
        let ids = self
            .store
            .mapped_vector_ids(MAX_CALIBRATION_PHOTOS)
            .map_err(|error| StageError::Failed(error.to_string()))?;
        if ids.len() < MIN_CALIBRATION_PHOTOS {
            return Ok(None);
        }
        let prompts = vocabulary.prompts();
        let mut rows = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(CALIBRATION_BATCH) {
            let scored = tokio::select! {
                () = context.cancellation.cancelled() => return Err(StageError::Cancelled),
                rows = self.backend.label_scores(chunk, &prompts) => rows,
            }
            .map_err(backend_error)?;
            rows.extend(scored.into_iter().map(|(_, scores)| scores));
        }
        let Some(calibration) = LabelCalibration::from_scores(&rows, vocabulary.labels().len())
        else {
            return Ok(None);
        };
        let shared = Arc::new(calibration);
        *self
            .calibration
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&shared));
        Ok(Some(shared))
    }
}

#[async_trait]
impl AnnotationStage for TagStage {
    fn id(&self) -> &'static str {
        TAG_STAGE
    }

    fn is_needed(&self, _record: &PhotoRecord) -> bool {
        true
    }

    fn prepare(&self) {
        // The library changes between jobs: its averages are taken again.
        *self
            .calibration
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        // Tags made under another vocabulary are redone.
        let fingerprint = current_vocabulary(self.settings.as_ref()).fingerprint();
        if let Err(error) = self
            .store
            .reset_stage_on_new_fingerprint(TAG_STAGE, &fingerprint)
        {
            tracing::warn!(%error, "could not compare the photo label vocabulary");
        }
    }

    async fn run(&self, context: &StageContext<'_>) -> Result<StageOutput, StageError> {
        self.backend.available().await.map_err(backend_error)?;
        let vocabulary = current_vocabulary(self.settings.as_ref());
        let id = vector_id(&context.photo.location);
        let mapped = self
            .store
            .vector_is_mapped(&id)
            .map_err(|error| StageError::Failed(error.to_string()))?;
        if !mapped {
            return Err(StageError::Failed(
                "the photo has no image vector to tag".to_owned(),
            ));
        }
        let calibration = self.calibration(context, &vocabulary).await?;
        let prompts = vocabulary.prompts();
        let rows = tokio::select! {
            () = context.cancellation.cancelled() => return Err(StageError::Cancelled),
            rows = self.backend.label_scores(std::slice::from_ref(&id), &prompts) => rows,
        }
        .map_err(backend_error)?;
        let scores = rows
            .into_iter()
            .find(|(row_id, _)| *row_id == id)
            .map(|(_, scores)| scores)
            .ok_or_else(|| {
                StageError::Failed("the worker holds no vector for the photo".to_owned())
            })?;
        let selected = match calibration {
            Some(library) => vocabulary.select_tags_calibrated(&scores, &library),
            None => vocabulary.select_tags(&scores),
        };
        Ok(StageOutput::Tags(
            selected
                .into_iter()
                .map(|label| TagScore {
                    tag: label.text,
                    score: label.score,
                })
                .collect(),
        ))
    }
}

/// Gives a photo the description of a near-duplicate neighbour, so the caption model is spared.
pub struct CaptionReuseStage {
    store: Arc<PhotoAnnotationStore>,
    backend: Arc<dyn PhotoVectorBackend>,
    settings: Arc<dyn PhotoTagSettingsSource>,
}

impl CaptionReuseStage {
    /// A stage looking for neighbours through `backend`.
    #[must_use]
    pub fn new(
        store: Arc<PhotoAnnotationStore>,
        backend: Arc<dyn PhotoVectorBackend>,
        settings: Arc<dyn PhotoTagSettingsSource>,
    ) -> Self {
        Self {
            store,
            backend,
            settings,
        }
    }
}

#[async_trait]
impl AnnotationStage for CaptionReuseStage {
    fn id(&self) -> &'static str {
        CAPTION_REUSE_STAGE
    }

    fn is_needed(&self, record: &PhotoRecord) -> bool {
        record.description.is_none()
    }

    /// Runs in the deferred phase, before the caption stage and after every photo of the walk
    /// has had its XMP imported, so the descriptions it can copy are all there.
    fn deferred(&self) -> bool {
        true
    }

    async fn run(&self, context: &StageContext<'_>) -> Result<StageOutput, StageError> {
        let rules = ReuseRules::with_window(self.settings.reuse_window());
        if rules.is_off() {
            return Ok(StageOutput::Nothing);
        }
        self.backend.available().await.map_err(backend_error)?;
        let photo = &context.photo.location;
        let id = vector_id(photo);
        let internal = |error: super::store::PhotoStoreError| StageError::Failed(error.to_string());
        if !self.store.vector_is_mapped(&id).map_err(internal)? {
            return Ok(StageOutput::Nothing);
        }
        let own_at = match self.store.photo_time(photo).map_err(internal)? {
            Some(at) => Some(at),
            None => (context.photo.modified_at_ms > 0).then_some(context.photo.modified_at_ms),
        };
        let hits = tokio::select! {
            () = context.cancellation.cancelled() => return Err(StageError::Cancelled),
            hits = self.backend.neighbours(&id, NEIGHBOUR_CANDIDATES) => hits,
        }
        .map_err(backend_error)?;
        let close: Vec<(String, f64)> = hits
            .into_iter()
            .filter(|(_, similarity)| *similarity >= f64::from(rules.similarity))
            .collect();
        let ids: Vec<String> = close.iter().map(|(id, _)| id.clone()).collect();
        let locations = self.store.locations_for_vectors(&ids).map_err(internal)?;
        let mut neighbours = Vec::new();
        let mut descriptions = Vec::new();
        for (neighbour_id, similarity) in close {
            let Some((_, location)) = locations.iter().find(|(found, _)| *found == neighbour_id)
            else {
                continue;
            };
            let Some(record) = self.store.record(location).map_err(internal)? else {
                continue;
            };
            // A reused description is never a source: reuse does not chain.
            let original = record.description.as_ref().filter(|_| {
                record
                    .description_origin
                    .as_ref()
                    .is_none_or(|origin| origin.method != super::model::GenerationMethod::Reused)
            });
            neighbours.push(Neighbour {
                key: location.uri.clone(),
                similarity: similarity as f32,
                at_ms: self.store.photo_time(location).map_err(internal)?,
                has_original_description: original.is_some(),
            });
            descriptions.push((
                location.clone(),
                original.map(|description| description.value.clone()),
            ));
        }
        let Some(source) = choose_source(own_at, &neighbours, &rules) else {
            return Ok(StageOutput::Nothing);
        };
        let Some((from, Some(description))) = descriptions
            .into_iter()
            .find(|(location, _)| location.uri == source.key)
        else {
            return Ok(StageOutput::Nothing);
        };
        Ok(StageOutput::Reused { description, from })
    }
}
