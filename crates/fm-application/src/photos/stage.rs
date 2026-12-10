//! The stage seam of the photo annotation job (task 0425).
//!
//! A stage fills fields of a photo's record: [`ImportXmpStage`] now, image embeddings (0425
//! piece 2), captions (0426) and faces (0427) later. Stages are optional, each is recorded as done
//! per photo separately (so a stopped job resumes where it was), and each runs only while the
//! fields it fills are still missing ("gap filling").

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_metadata::{MAX_XMP_BYTES, PhotoAnnotations, parse_embedded_xmp, parse_xmp};
use fm_vfs::{EntryRef, ProviderCapabilities, ProviderRegistry};
use thiserror::Error;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use super::model::{GeneratedFields, PhotoRecord, TagScore};
use super::store::XMP_IMPORT_STAGE;

/// Leading bytes of an image read when looking for an embedded XMP packet.
pub const EMBEDDED_XMP_HEADER_BYTES: usize = 256 * 1024;

/// Why a stage did not produce its output.
#[derive(Debug, Error)]
pub enum StageError {
    /// The job was cancelled; the photo is retried by the next run.
    #[error("cancelled")]
    Cancelled,
    /// This photo failed (reported, retried by the next run, other photos go on).
    #[error("{0}")]
    Failed(String),
    /// The stage cannot run at all (for example no Gemma library): the job reports the reason and
    /// skips the stage for the rest of the run, without failing photos.
    #[error("{0}")]
    Unavailable(UnavailableReason),
}

/// Why a stage cannot run in a job; clients localise it by [`Self::code`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UnavailableReason {
    /// Visual search needs an EmbeddingGemma 2 library with image embeddings; an E5 library
    /// still gets XMP import and captions as text.
    #[error("needs an EmbeddingGemma 2 library with image embeddings")]
    NeedsGemmaImageLibrary,
    /// Captions need a chat model that reads images: none is assigned to the chat role, or the
    /// assigned one has no vision.
    #[error("captions need a vision-capable model in the chat role")]
    NeedsVisionModel,
    /// The model is on a remote endpoint the person has not allowed yet, so no photo is sent.
    #[error("the remote model endpoint has no consent for sending photos")]
    RemoteModelNeedsConsent,
    /// Face recognition is turned on, but the semantic worker has no face models loaded (the
    /// component is not installed yet, or the worker was not restarted since).
    #[error("the semantic worker has no face models loaded")]
    FacesUnavailable,
    /// Any other reason, as English text.
    #[error("{0}")]
    Other(String),
}

impl UnavailableReason {
    /// The stable machine-readable code (`other` for free text).
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NeedsGemmaImageLibrary => "needs_gemma_image_library",
            Self::NeedsVisionModel => "needs_vision_model",
            Self::RemoteModelNeedsConsent => "remote_model_needs_consent",
            Self::FacesUnavailable => "faces_unavailable",
            Self::Other(_) => "other",
        }
    }
}

/// The photo a stage works on.
#[derive(Debug, Clone)]
pub struct PhotoTarget {
    /// The photo.
    pub location: Location,
    /// Its sidecar, when the folder listing showed one.
    pub sidecar: Option<Location>,
    /// The photo's modification time in milliseconds since the epoch; 0 when unknown.
    pub modified_at_ms: i64,
    /// The file size the listing showed, when it had one.
    pub size_bytes: Option<u64>,
}

/// What a stage may use.
pub struct StageContext<'a> {
    /// Providers, for reading bytes.
    pub providers: &'a ProviderRegistry,
    /// The photo.
    pub photo: &'a PhotoTarget,
    /// What the index holds for it right now.
    pub record: &'a PhotoRecord,
    /// The job's temporary directory (see [`super::reduced::read_reduced_image_bounded`]).
    pub temp_dir: &'a std::path::Path,
    /// Cancellation of the job.
    pub cancellation: &'a CancellationToken,
}

/// What a stage produced.
#[derive(Debug, Clone, PartialEq)]
pub enum StageOutput {
    /// Nothing to store (for example vectors a stage keeps in its own store).
    Nothing,
    /// Imported XMP: replaces earlier `xmp` values (an empty value clears them).
    Xmp(PhotoAnnotations),
    /// Generated values: never written over `xmp` ones.
    Generated(GeneratedFields),
    /// Zero-shot tags with their scores (task 0433); replaces the photo's earlier ones and is
    /// stored beside, never over, XMP tags.
    Tags(Vec<TagScore>),
    /// Where the photo came from (task 0431).
    Source(super::source::SourceVerdict),
    /// A description copied from the near-duplicate photo `from` (task 0433).
    Reused {
        /// The copied description.
        description: String,
        /// The photo it came from.
        from: Location,
    },
}

/// One step of the annotation pipeline.
#[async_trait]
pub trait AnnotationStage: Send + Sync {
    /// A stable id; recorded per photo when the stage finished.
    fn id(&self) -> &'static str;

    /// Whether the stage still has something to fill for this record (gap filling).
    fn is_needed(&self, record: &PhotoRecord) -> bool;

    /// Whether the stage is slow enough to run after the whole walk, most important photo first
    /// (captions), instead of inline per photo. Deferred stages run only when the job asks.
    fn deferred(&self) -> bool {
        false
    }

    /// Called once when a job starts, before any photo: a stage whose output depends on settings
    /// (the label vocabulary) invalidates what it did under other settings here.
    fn prepare(&self) {}

    /// Runs the stage.
    async fn run(&self, context: &StageContext<'_>) -> Result<StageOutput, StageError>;
}

/// Imports the XMP sidecar next to a photo, or the packet embedded in it (task 0273's reader).
#[derive(Debug, Clone, Copy)]
pub struct ImportXmpStage {
    /// Read the leading bytes of a photo without sidecar for an embedded packet.
    pub read_embedded: bool,
}

#[async_trait]
impl AnnotationStage for ImportXmpStage {
    fn id(&self) -> &'static str {
        XMP_IMPORT_STAGE
    }

    fn is_needed(&self, _record: &PhotoRecord) -> bool {
        true
    }

    async fn run(&self, context: &StageContext<'_>) -> Result<StageOutput, StageError> {
        let mut sidecar_error = None;
        if let Some(sidecar) = &context.photo.sidecar {
            let bytes = read_bounded(
                context.providers,
                sidecar,
                MAX_XMP_BYTES + 1,
                context.cancellation,
            )
            .await?;
            match parse_xmp(&bytes) {
                Ok(annotations) => return Ok(StageOutput::Xmp(annotations)),
                Err(error) => sidecar_error = Some(error),
            }
        }
        if self.read_embedded || sidecar_error.is_some() {
            let header = read_bounded(
                context.providers,
                &context.photo.location,
                EMBEDDED_XMP_HEADER_BYTES,
                context.cancellation,
            )
            .await?;
            match parse_embedded_xmp(&header) {
                Ok(Some(annotations)) => return Ok(StageOutput::Xmp(annotations)),
                Ok(None) => {}
                Err(error) if sidecar_error.is_none() => {
                    return Err(StageError::Failed(format!("embedded XMP: {error}")));
                }
                Err(_) => {}
            }
        }
        match sidecar_error {
            Some(error) => Err(StageError::Failed(format!("XMP sidecar: {error}"))),
            None => Ok(StageOutput::Xmp(PhotoAnnotations::default())),
        }
    }
}

/// Reads at most `limit` leading bytes of a file; a range read when the provider has one.
pub(crate) async fn read_bounded(
    providers: &ProviderRegistry,
    location: &Location,
    limit: usize,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, StageError> {
    let failed =
        |error: &dyn std::fmt::Display| StageError::Failed(format!("read failed: {error}"));
    let provider = providers.resolve(location).map_err(|e| failed(&e))?;
    let capabilities = provider
        .capabilities_for(location)
        .map_err(|e| failed(&e))?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    let mut reader = if capabilities.contains(ProviderCapabilities::RANDOM_ACCESS) {
        provider
            .read_range(&entry, 0, Some(limit as u64), cancellation.clone())
            .await
    } else {
        provider.open_read(&entry, cancellation.clone()).await
    }
    .map_err(|e| failed(&e))?;
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 64 * 1024];
    while bytes.len() < limit {
        let read = tokio::select! {
            () = cancellation.cancelled() => return Err(StageError::Cancelled),
            read = reader.read(&mut chunk) => read.map_err(|e| failed(&e))?,
        };
        if read == 0 {
            break;
        }
        let take = read.min(limit - bytes.len());
        bytes.extend_from_slice(&chunk[..take]);
    }
    Ok(bytes)
}
