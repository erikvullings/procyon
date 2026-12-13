//! Where a photo came from, in the annotation job (task 0431).
//!
//! [`SourceStage`] classifies a photo with the pure rule table of `fm-metadata` from what the
//! listing, a bounded header read and (only when still undecided) the provider's photo facet
//! give: no model and no download of the original. When the Gemma `photos` vectors exist, the
//! similarity of the photo with the messaging and screenshot labels is added as weak evidence
//! (0433's `label_scores`); it never overrides strong metadata evidence.
//!
//! The verdict is stored per photo with its evidence and the rule-table version
//! ([`SourceVerdict`]); a new version re-classifies every photo at the next job.

use std::sync::Arc;

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_metadata::{
    ContentSignals, Decision, Evidence, PhotoSource, RULE_TABLE_VERSION, SOURCE_HEADER_BYTES,
    SourceInputs, Strength, classify_source, read_source_signals,
};
use fm_settings::PhotoLabelGroup;
use fm_vfs::EntryRef;
use serde::{Deserialize, Serialize};

use super::model::{PhotoCapture, PhotoPlace, PhotoRecord};
use super::source_store::SOURCE_STAGE;
use super::stage::{AnnotationStage, StageContext, StageError, StageOutput, read_bounded};
use super::store::PhotoAnnotationStore;
use super::tags::{PhotoTagSettingsSource, current_vocabulary};
use super::vectors::PhotoVectorService;

/// One rule that fired, as stored and shown ("why is this a WhatsApp photo?").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceEvidence {
    /// The rule's name.
    pub rule: String,
    /// How much it proves.
    pub strong: bool,
}

impl From<&Evidence> for SourceEvidence {
    fn from(evidence: &Evidence) -> Self {
        Self {
            rule: evidence.rule.to_owned(),
            strong: evidence.strength == Strength::Strong,
        }
    }
}

/// What the stage stores for a photo.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceVerdict {
    /// The source.
    pub source: PhotoSource,
    /// The rules behind it.
    pub evidence: Vec<SourceEvidence>,
    /// The rule-table version that decided.
    pub rule_version: u32,
    /// The file size the listing showed, for totals.
    pub size_bytes: Option<u64>,
    /// When and where the photo says it was taken, read from the same header as the EXIF signals.
    pub capture: PhotoCapture,
}

/// The capture time and GPS position in a photo header (what [`SourceStage`] reads anyway).
/// Nothing is invented: a tag that is absent or incomplete gives `None`.
#[must_use]
pub(crate) fn read_capture(header: &[u8]) -> PhotoCapture {
    PhotoCapture {
        taken_at_ms: fm_metadata::read_photo_info(header)
            .date_taken
            .map(fm_metadata::CaptureTime::epoch_ms),
        place: fm_metadata::read_image_tags(header)
            .gps
            .map(|gps| PhotoPlace {
                latitude: gps.latitude,
                longitude: gps.longitude,
            }),
    }
}

/// The content scores of a photo, when the library can give them.
#[async_trait]
pub trait ContentSignalSource: Send + Sync {
    /// Best similarity with the messaging and the screenshot labels; `None` without vectors.
    async fn signals(&self, photo: &Location) -> Option<ContentSignals>;
}

/// Content scores from the photo vectors (`PhotoVectorService::label_scores`).
pub struct VectorContentSignals {
    vectors: Arc<PhotoVectorService>,
    settings: Arc<dyn PhotoTagSettingsSource>,
}

impl VectorContentSignals {
    /// Scores through `vectors` with the vocabulary the settings give.
    #[must_use]
    pub fn new(
        vectors: Arc<PhotoVectorService>,
        settings: Arc<dyn PhotoTagSettingsSource>,
    ) -> Self {
        Self { vectors, settings }
    }
}

#[async_trait]
impl ContentSignalSource for VectorContentSignals {
    async fn signals(&self, photo: &Location) -> Option<ContentSignals> {
        let vocabulary = current_vocabulary(self.settings.as_ref());
        let rows = self
            .vectors
            .label_scores(
                photo,
                &vocabulary,
                &[PhotoLabelGroup::Messaging, PhotoLabelGroup::Screenshot],
            )
            .await
            .ok()?;
        let best = |group: PhotoLabelGroup| {
            rows.iter()
                .filter(|row| row.group == group)
                .map(|row| row.score)
                .max_by(f32::total_cmp)
        };
        let signals = ContentSignals {
            messaging: best(PhotoLabelGroup::Messaging),
            screenshot: best(PhotoLabelGroup::Screenshot),
        };
        (signals.messaging.is_some() || signals.screenshot.is_some()).then_some(signals)
    }
}

/// Classifies photos by where they came from.
pub struct SourceStage {
    store: Arc<PhotoAnnotationStore>,
    content: Option<Arc<dyn ContentSignalSource>>,
}

impl SourceStage {
    /// A metadata-only stage.
    #[must_use]
    pub fn new(store: Arc<PhotoAnnotationStore>) -> Self {
        Self {
            store,
            content: None,
        }
    }

    /// Adds the optional content signal.
    #[must_use]
    pub fn with_content(mut self, content: Arc<dyn ContentSignalSource>) -> Self {
        self.content = Some(content);
        self
    }
}

#[async_trait]
impl AnnotationStage for SourceStage {
    fn id(&self) -> &'static str {
        SOURCE_STAGE
    }

    fn is_needed(&self, _record: &PhotoRecord) -> bool {
        true
    }

    fn prepare(&self) {
        // Photos classified under another rule table are classified again.
        // `-capture1`: the stage also stores the capture time and GPS, so older rows are read again.
        let fingerprint = format!("rules-v{RULE_TABLE_VERSION}-capture1");
        if let Err(error) = self
            .store
            .reset_stage_on_new_fingerprint(SOURCE_STAGE, &fingerprint)
        {
            tracing::warn!(%error, "could not compare the photo source rule table version");
        }
    }

    async fn run(&self, context: &StageContext<'_>) -> Result<StageOutput, StageError> {
        let location = &context.photo.location;
        let header = read_bounded(
            context.providers,
            location,
            SOURCE_HEADER_BYTES,
            context.cancellation,
        )
        .await?;
        let signals = read_source_signals(&header);
        let mut capture = read_capture(&header);
        let file_name = location
            .name()
            .map_err(|error| StageError::Failed(error.to_string()))?;
        let folder_name = location
            .parent()
            .ok()
            .flatten()
            .and_then(|folder| folder.name().ok());
        let mut exif = signals.exif.clone();
        let mut content = ContentSignals::default();
        let classify = |exif: &fm_metadata::ExifSignals, content: ContentSignals| {
            classify_source(&SourceInputs {
                file_name: &file_name,
                folder_name: folder_name.as_deref(),
                size_bytes: context.photo.size_bytes,
                dimensions: signals.dimensions,
                exif: Some(exif),
                content,
            })
        };
        let mut verdict = classify(&exif, content);
        if verdict.decision != Decision::StrongEvidence {
            // Still undecided: the provider's facet may know the camera (a HEIC whose EXIF the
            // header read cannot parse) and the content may corroborate.
            if !exif.camera
                && let Some(facet) = photo_facet(context).await
            {
                exif.camera |= facet.camera.is_some();
                exif.gps |= facet.latitude.is_some() && facet.longitude.is_some();
                if capture.place.is_none()
                    && let (Some(latitude), Some(longitude)) = (facet.latitude, facet.longitude)
                {
                    capture.place = Some(PhotoPlace {
                        latitude,
                        longitude,
                    });
                }
            }
            if let Some(source) = &self.content
                && let Some(found) = source.signals(location).await
            {
                content = found;
            }
            verdict = classify(&exif, content);
        }
        Ok(StageOutput::Source(SourceVerdict {
            source: verdict.source,
            evidence: verdict.evidence.iter().map(SourceEvidence::from).collect(),
            rule_version: RULE_TABLE_VERSION,
            size_bytes: context.photo.size_bytes,
            capture,
        }))
    }
}

async fn photo_facet(context: &StageContext<'_>) -> Option<fm_vfs::PhotoFacet> {
    let location = &context.photo.location;
    let provider = context.providers.resolve(location).ok()?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    provider
        .photo_facet(&entry, context.cancellation.clone())
        .await
        .ok()
        .flatten()
}
