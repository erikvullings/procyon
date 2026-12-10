//! Faces, clusters and people (task 0427).
//!
//! An optional stage of the photo job detects and embeds the faces of each reduced image in the
//! semantic worker (the models run there, like image embeddings: the worker boundary carries
//! opaque ids and bounded bytes only). The application stores face boxes and cluster membership,
//! clusters faces incrementally on the worker's neighbour queries, and lets the person name,
//! merge, split and reject clusters. Names are suggestions until the person confirms them:
//! nothing is named automatically, and XMP names are never overwritten.

pub(crate) mod cluster;
pub(crate) mod component;
pub(crate) mod host;
pub(crate) mod service;
pub(crate) mod store;

use std::sync::Arc;

use async_trait::async_trait;
use fm_domain::Location;
use fm_knowledge::semantic::{
    PhotoVectorOperation, PhotoVectorOutcome, SemanticScope, SemanticService,
};

use super::model::PhotoRecord;
use super::reduced::{ReducedImageError, ReducedImageLimits, read_reduced_image_bounded};
use super::stage::{AnnotationStage, StageContext, StageError, StageOutput, UnavailableReason};
use super::store::PhotoAnnotationStore;
use super::vectors::PhotoVectorError;

pub use service::PhotoFaceService;

/// Stage id of face detection; recorded per photo when the faces were stored.
pub const FACE_STAGE: &str = "faces";
/// Longest edge of the image faces are detected in.
pub const FACE_EDGE: u32 = 1024;

/// A face box normalised to the (upright) image: top-left corner, width and height, 0..=1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceBounds {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl FaceBounds {
    /// Intersection over union with `other`.
    #[must_use]
    pub fn iou(&self, other: &Self) -> f32 {
        let width =
            ((self.x + self.width).min(other.x + other.width) - self.x.max(other.x)).max(0.0);
        let height =
            ((self.y + self.height).min(other.y + other.height) - self.y.max(other.y)).max(0.0);
        let intersection = width * height;
        let union = self.width * self.height + other.width * other.height - intersection;
        if union <= 0.0 {
            0.0
        } else {
            intersection / union
        }
    }
}

/// A cluster of faces believed to be one person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClusterId(pub i64);

/// A face to store for a photo.
#[derive(Debug, Clone, PartialEq)]
pub struct NewFace {
    /// Opaque face id (the worker's).
    pub face_id: String,
    /// Where the face is.
    pub bounds: FaceBounds,
    /// Detector confidence.
    pub score: f32,
}

/// A stored face.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceRecord {
    /// Opaque face id.
    pub face_id: String,
    /// The photo.
    pub location: Location,
    /// Position among the photo's faces.
    pub index: usize,
    /// Where the face is.
    pub bounds: FaceBounds,
    /// Detector confidence.
    pub score: f32,
    /// The name of the XMP region this face overlaps (a seed, never overwritten).
    pub xmp_name: Option<String>,
    /// The cluster the face is in.
    pub cluster: Option<ClusterId>,
    /// The person said this is not a (wanted) face.
    pub rejected: bool,
}

/// One cluster for the people list.
#[derive(Debug, Clone, PartialEq)]
pub struct ClusterSummary {
    /// The cluster.
    pub id: ClusterId,
    /// The name the person gave it.
    pub name: Option<String>,
    /// The most common XMP name among its faces: a suggestion, applied only when confirmed.
    pub suggested_name: Option<String>,
    /// Faces in the cluster.
    pub face_count: usize,
    /// Photos the faces are in.
    pub photo_count: usize,
    /// A few faces to show, best detections first.
    pub sample_face_ids: Vec<String>,
}

/// A face the worker found.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedFace {
    /// Opaque face id.
    pub face_id: String,
    /// Where the face is.
    pub bounds: FaceBounds,
    /// Detector confidence.
    pub score: f32,
}

/// The face side of the semantic worker, as the photo pipeline needs it.
#[async_trait]
pub trait PhotoFaceBackend: Send + Sync {
    /// Whether the worker has the faces component loaded.
    async fn available(&self) -> Result<(), PhotoVectorError>;

    /// Detects and embeds the faces of one reduced image. The worker stores the vectors under
    /// ids derived from `photo_vector_id` and drops faces beyond the new count.
    async fn detect(
        &self,
        photo_vector_id: &str,
        content: Vec<u8>,
        previous_faces: usize,
    ) -> Result<Vec<DetectedFace>, PhotoVectorError>;

    /// The faces nearest to a stored face as `(face id, similarity)`, best first, without it.
    async fn neighbours(
        &self,
        face_id: &str,
        maximum: u32,
    ) -> Result<Vec<(String, f64)>, PhotoVectorError>;

    /// Deletes face vectors; unknown ids are ignored.
    async fn delete(&self, face_ids: Vec<String>) -> Result<(), PhotoVectorError>;
}

/// [`PhotoFaceBackend`] over the semantic capability.
#[derive(Clone)]
pub struct SemanticFaceBackend {
    semantic: SemanticService,
    scope: SemanticScope,
}

impl SemanticFaceBackend {
    /// Face vectors of the library behind `semantic`.
    #[must_use]
    pub const fn new(semantic: SemanticService, scope: SemanticScope) -> Self {
        Self { semantic, scope }
    }
}

fn unexpected(what: &str) -> PhotoVectorError {
    PhotoVectorError::Failed(format!("unexpected answer to a {what} request"))
}

#[async_trait]
impl PhotoFaceBackend for SemanticFaceBackend {
    async fn available(&self) -> Result<(), PhotoVectorError> {
        match self
            .semantic
            .photo_vectors(&self.scope, PhotoVectorOperation::Status)
            .await?
        {
            PhotoVectorOutcome::Status(status) if status.faces => Ok(()),
            PhotoVectorOutcome::Status(_) => Err(PhotoVectorError::Unavailable),
            _ => Err(unexpected("status")),
        }
    }

    async fn detect(
        &self,
        photo_vector_id: &str,
        content: Vec<u8>,
        previous_faces: usize,
    ) -> Result<Vec<DetectedFace>, PhotoVectorError> {
        match self
            .semantic
            .photo_vectors(
                &self.scope,
                PhotoVectorOperation::FaceDetect {
                    photo_id: photo_vector_id.to_owned(),
                    content,
                    previous_faces: u32::try_from(previous_faces).unwrap_or(u32::MAX),
                },
            )
            .await?
        {
            PhotoVectorOutcome::Faces(faces) => Ok(faces
                .into_iter()
                .map(|face| DetectedFace {
                    face_id: face.face_id,
                    bounds: FaceBounds {
                        x: face.x,
                        y: face.y,
                        width: face.width,
                        height: face.height,
                    },
                    score: face.score,
                })
                .collect()),
            _ => Err(unexpected("face")),
        }
    }

    async fn neighbours(
        &self,
        face_id: &str,
        maximum: u32,
    ) -> Result<Vec<(String, f64)>, PhotoVectorError> {
        match self
            .semantic
            .photo_vectors(
                &self.scope,
                PhotoVectorOperation::FaceNeighbours {
                    face_id: face_id.to_owned(),
                    maximum_results: maximum,
                },
            )
            .await?
        {
            PhotoVectorOutcome::Hits(hits) => Ok(hits
                .into_iter()
                .map(|hit| (hit.photo_id, hit.score))
                .collect()),
            _ => Err(unexpected("neighbour")),
        }
    }

    async fn delete(&self, face_ids: Vec<String>) -> Result<(), PhotoVectorError> {
        match self
            .semantic
            .photo_vectors(&self.scope, PhotoVectorOperation::FaceDelete { face_ids })
            .await?
        {
            PhotoVectorOutcome::Deleted { .. } => Ok(()),
            _ => Err(unexpected("delete")),
        }
    }
}

/// Whether the person turned face recognition on and the models are installed.
pub trait FacesGate: Send + Sync {
    /// `true` when faces should be detected.
    fn enabled(&self) -> bool;
}

/// Stage 2 of the annotation job: detect, embed and cluster the faces of a photo.
///
/// Optional: with the component off, the stage is not needed and nothing is read. It runs after
/// the image-embedding stage, is recorded per photo when done (so a stopped job resumes) and
/// reports itself unavailable once per job when the worker does not have the models loaded.
pub struct FaceStage {
    store: Arc<PhotoAnnotationStore>,
    backend: Arc<dyn PhotoFaceBackend>,
    gate: Arc<dyn FacesGate>,
    service: Arc<PhotoFaceService>,
    limits: ReducedImageLimits,
}

impl FaceStage {
    /// A stage writing through `backend`; `service` clusters what it stores.
    #[must_use]
    pub fn new(
        store: Arc<PhotoAnnotationStore>,
        backend: Arc<dyn PhotoFaceBackend>,
        gate: Arc<dyn FacesGate>,
        service: Arc<PhotoFaceService>,
    ) -> Self {
        Self {
            store,
            backend,
            gate,
            service,
            limits: ReducedImageLimits::default(),
        }
    }
}

fn map_backend(error: PhotoVectorError) -> StageError {
    match error {
        PhotoVectorError::Unavailable => {
            StageError::Unavailable(UnavailableReason::FacesUnavailable)
        }
        PhotoVectorError::Cancelled => StageError::Cancelled,
        PhotoVectorError::Failed(message) => StageError::Failed(message),
    }
}

#[async_trait]
impl AnnotationStage for FaceStage {
    fn id(&self) -> &'static str {
        FACE_STAGE
    }

    fn is_needed(&self, _record: &PhotoRecord) -> bool {
        self.gate.enabled()
    }

    async fn run(&self, context: &StageContext<'_>) -> Result<StageOutput, StageError> {
        self.backend.available().await.map_err(map_backend)?;
        let photo = &context.photo.location;
        let image = read_reduced_image_bounded(
            context.providers,
            photo,
            FACE_EDGE,
            self.limits,
            context.temp_dir,
            context.cancellation,
        )
        .await
        .map_err(|error| match error {
            ReducedImageError::Cancelled => StageError::Cancelled,
            other => StageError::Failed(other.to_string()),
        })?;
        // The mapping is written before the vectors exist, so an exclusion that arrives while the
        // detection is in flight still finds the photo and queues the deletion.
        let vector_id = self
            .store
            .begin_vector(photo)
            .map_err(|error| StageError::Failed(error.to_string()))?;
        let previous = self
            .store
            .face_count(photo)
            .map_err(|error| StageError::Failed(error.to_string()))?;
        let detected = tokio::select! {
            () = context.cancellation.cancelled() => return Err(StageError::Cancelled),
            result = self.backend.detect(&vector_id, image.bytes, previous) => result,
        }
        .map_err(map_backend)?;
        let still_mapped = self
            .store
            .vector_is_mapped(&vector_id)
            .map_err(|error| StageError::Failed(error.to_string()))?;
        if !still_mapped {
            // Excluded or vanished while in flight: no face outlives its consent.
            self.backend
                .delete(detected.iter().map(|face| face.face_id.clone()).collect())
                .await
                .map_err(map_backend)?;
            return Err(StageError::Cancelled);
        }
        let faces: Vec<NewFace> = detected
            .into_iter()
            .map(|face| NewFace {
                face_id: face.face_id,
                bounds: face.bounds,
                score: face.score,
            })
            .collect();
        self.store
            .replace_faces(photo, &faces)
            .map_err(|error| StageError::Failed(error.to_string()))?;
        self.service.cluster_pending().await.map_err(map_backend)?;
        Ok(StageOutput::Nothing)
    }
}

#[cfg(test)]
mod tests;
