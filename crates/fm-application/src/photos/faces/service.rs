//! The service behind the people list: clustering, cluster edits, crops and person search
//! (task 0427).

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use fm_domain::Location;
use fm_vfs::ProviderRegistry;
use image::imageops::FilterType;
use thiserror::Error;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::cluster::{FaceState, MIN_SIMILARITY, NEIGHBOURS_PER_FACE, plan_clusters};
use super::{ClusterId, ClusterSummary, FACE_EDGE, PhotoFaceBackend};
use crate::photos::job::PhotoConsent;
use crate::photos::reduced::{ReducedImageError, ReducedImageLimits, read_reduced_image_bounded};
use crate::photos::store::{PhotoAnnotationStore, PhotoStoreError};
use crate::photos::vectors::{PhotoSearchHit, PhotoVectorError};

const CLUSTER_BATCH: usize = 64;
const MAX_ROUNDS: usize = 64;
const DELETE_BATCH: usize = 256;
/// Largest edge of a face crop a client can ask for.
pub const MAX_CROP_EDGE: u32 = 512;
/// The crop edge when the client does not say.
pub const DEFAULT_CROP_EDGE: u32 = 128;
/// Share of the face box added on every side of a crop.
const CROP_MARGIN: f32 = 0.25;
const JPEG_QUALITY: u8 = 85;

/// Why a people operation failed.
#[derive(Debug, Error)]
pub enum FaceServiceError {
    /// The index failed.
    #[error(transparent)]
    Store(#[from] PhotoStoreError),
    /// The worker failed.
    #[error(transparent)]
    Backend(#[from] PhotoVectorError),
    /// The face, cluster or photo is not in the index.
    #[error("not found")]
    NotFound,
    /// The photo's folder is no longer consented to.
    #[error("the folder is not consented to")]
    NoConsent,
    /// The operation makes no sense (for example splitting off every face).
    #[error("{0}")]
    Invalid(&'static str),
    /// The crop could not be cut.
    #[error("crop failed: {0}")]
    Image(String),
    /// Cancelled.
    #[error("cancelled")]
    Cancelled,
}

/// What a people-list page holds.
#[derive(Debug, Clone, PartialEq)]
pub struct ClusterPage {
    /// The clusters, largest first.
    pub clusters: Vec<ClusterSummary>,
    /// Clusters in total.
    pub total: usize,
}

/// Clusters faces and answers people questions.
pub struct PhotoFaceService {
    store: Arc<PhotoAnnotationStore>,
    backend: Arc<dyn PhotoFaceBackend>,
    consent: Arc<dyn PhotoConsent>,
    providers: Arc<ProviderRegistry>,
    temp_dir: PathBuf,
    cluster_lock: Mutex<()>,
    min_similarity: f64,
}

impl PhotoFaceService {
    /// A service over the index, the worker's face side and the consent policy.
    #[must_use]
    pub fn new(
        store: Arc<PhotoAnnotationStore>,
        backend: Arc<dyn PhotoFaceBackend>,
        consent: Arc<dyn PhotoConsent>,
        providers: Arc<ProviderRegistry>,
        temp_dir: PathBuf,
    ) -> Self {
        Self {
            store,
            backend,
            consent,
            providers,
            temp_dir,
            cluster_lock: Mutex::new(()),
            min_similarity: MIN_SIMILARITY,
        }
    }

    /// Uses another similarity threshold (tests, and settings later).
    #[must_use]
    pub const fn with_min_similarity(mut self, min_similarity: f64) -> Self {
        self.min_similarity = min_similarity;
        self
    }

    /// Whether the worker has the face models loaded.
    pub async fn ready(&self) -> bool {
        self.backend.available().await.is_ok()
    }

    /// Assigns every unassigned face to a cluster: new, or an existing cluster of its mutual
    /// neighbours. Serialised, so photos processed concurrently cluster one after another.
    ///
    /// # Errors
    ///
    /// Worker or index failures; what was assigned stays assigned.
    pub async fn cluster_pending(&self) -> Result<(), PhotoVectorError> {
        let _guard = self.cluster_lock.lock().await;
        for _ in 0..MAX_ROUNDS {
            let batch: Vec<String> = self
                .store
                .unassigned_faces(CLUSTER_BATCH)?
                .into_iter()
                .map(|face| face.face_id)
                .collect();
            if batch.is_empty() {
                return Ok(());
            }
            let mut neighbours: HashMap<String, Vec<(String, f64)>> = HashMap::new();
            for id in &batch {
                let list = self
                    .backend
                    .neighbours(id, NEIGHBOURS_PER_FACE as u32)
                    .await?;
                neighbours.insert(id.clone(), list);
            }
            // The mutual check needs the lists of the candidates too.
            let candidates: BTreeSet<String> = neighbours
                .values()
                .flatten()
                .filter(|(_, similarity)| *similarity >= self.min_similarity)
                .map(|(id, _)| id.clone())
                .filter(|id| !neighbours.contains_key(id))
                .collect();
            for id in candidates {
                let list = self
                    .backend
                    .neighbours(&id, NEIGHBOURS_PER_FACE as u32)
                    .await?;
                neighbours.insert(id, list);
            }
            let mut involved: BTreeSet<String> = batch.iter().cloned().collect();
            for (id, list) in &neighbours {
                involved.insert(id.clone());
                involved.extend(list.iter().map(|(other, _)| other.clone()));
            }
            let involved: Vec<String> = involved.into_iter().collect();
            let states: HashMap<String, FaceState> = self
                .store
                .faces_by_id(&involved)?
                .into_iter()
                .filter(|face| !face.rejected)
                .map(|face| {
                    (
                        face.face_id,
                        FaceState {
                            cluster: face.cluster,
                        },
                    )
                })
                .collect();
            let named = self.store.named_clusters()?;
            let plan = plan_clusters(&batch, &neighbours, &states, &named, self.min_similarity);
            self.store
                .assign_clusters(&plan.new_clusters, &plan.joins)?;
        }
        Ok(())
    }

    /// Sends every queued face-vector deletion to the worker. Resumable and idempotent. A worker
    /// without the faces component leaves the queue untouched (returns what was deleted so far).
    ///
    /// # Errors
    ///
    /// Worker failures other than "unavailable"; what was confirmed stays confirmed.
    pub async fn drain_face_deletes(&self) -> Result<usize, PhotoVectorError> {
        let mut deleted = 0;
        loop {
            let batch = self.store.pending_face_deletes(DELETE_BATCH)?;
            if batch.is_empty() {
                return Ok(deleted);
            }
            match self.backend.delete(batch.clone()).await {
                Ok(()) => {}
                Err(PhotoVectorError::Unavailable) => return Ok(deleted),
                Err(error) => return Err(error),
            }
            self.store.clear_pending_face_deletes(&batch)?;
            deleted += batch.len();
        }
    }

    /// Whether face-vector deletions are still queued (the worker could not be reached).
    ///
    /// # Errors
    ///
    /// Index failures.
    pub fn deletes_pending(&self) -> Result<bool, PhotoStoreError> {
        Ok(!self.store.pending_face_deletes(1)?.is_empty())
    }

    /// Removes every face row, cluster and name and deletes the vectors in the worker (removing
    /// the faces component). Returns whether the worker confirmed the deletion; when it could not
    /// be reached the deletions stay queued and are retried at the next job start.
    ///
    /// # Errors
    ///
    /// Index failures or a worker failure other than "unavailable".
    pub async fn erase_all(&self) -> Result<bool, PhotoVectorError> {
        let _guard = self.cluster_lock.lock().await;
        self.store.erase_all_faces()?;
        self.drain_face_deletes().await?;
        Ok(!self.deletes_pending()?)
    }

    /// A page of clusters, largest first.
    ///
    /// # Errors
    ///
    /// Index failures.
    pub fn list_clusters(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<ClusterPage, FaceServiceError> {
        Ok(ClusterPage {
            clusters: self.store.clusters(offset, limit.clamp(1, 200))?,
            total: self.store.cluster_count()?,
        })
    }

    /// Names a cluster (an empty name clears it). Names apply to all members.
    ///
    /// # Errors
    ///
    /// [`FaceServiceError::NotFound`] for an unknown cluster.
    pub fn name_cluster(
        &self,
        cluster: ClusterId,
        name: Option<&str>,
    ) -> Result<(), FaceServiceError> {
        if self.store.name_cluster(cluster, name)? {
            Ok(())
        } else {
            Err(FaceServiceError::NotFound)
        }
    }

    /// Merges clusters into `target`.
    ///
    /// # Errors
    ///
    /// [`FaceServiceError::NotFound`] for an unknown target.
    pub fn merge_clusters(
        &self,
        target: ClusterId,
        sources: &[ClusterId],
    ) -> Result<(), FaceServiceError> {
        if self.store.merge_clusters(target, sources)? {
            Ok(())
        } else {
            Err(FaceServiceError::NotFound)
        }
    }

    /// Moves faces of `cluster` into a new cluster and returns it.
    ///
    /// # Errors
    ///
    /// [`FaceServiceError::Invalid`] when no listed face is in the cluster or all of them would
    /// move.
    pub fn split_cluster(
        &self,
        cluster: ClusterId,
        face_ids: &[String],
    ) -> Result<ClusterId, FaceServiceError> {
        self.store
            .split_cluster(cluster, face_ids)?
            .ok_or(FaceServiceError::Invalid(
                "nothing to split: no listed face is in the cluster, or all of them are",
            ))
    }

    /// Marks faces as "not a face".
    ///
    /// # Errors
    ///
    /// Index failures.
    pub fn reject_faces(&self, face_ids: &[String]) -> Result<usize, FaceServiceError> {
        Ok(self.store.reject_faces(face_ids)?)
    }

    /// Rejects a whole cluster.
    ///
    /// # Errors
    ///
    /// Index failures.
    pub fn reject_cluster(&self, cluster: ClusterId) -> Result<usize, FaceServiceError> {
        Ok(self.store.reject_cluster(cluster)?)
    }

    /// Photos that show the person `query` names (cluster label or XMP name), most faces first.
    /// Only photos of folders the policy consents to *now* return.
    ///
    /// # Errors
    ///
    /// Index failures.
    pub fn search_people(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<PhotoSearchHit>, PhotoStoreError> {
        let mut hits = Vec::new();
        for (rank, location) in self
            .store
            .photos_of_people_in(query)?
            .into_iter()
            .enumerate()
        {
            if hits.len() >= limit {
                break;
            }
            let allowed = match location.parent() {
                Ok(Some(folder)) => self.consent.allows(&folder),
                _ => false,
            };
            if allowed {
                hits.push(PhotoSearchHit {
                    location,
                    score: 1.0 / (rank as f64 + 1.0),
                });
            }
        }
        Ok(hits)
    }

    /// A JPEG of one face cut from the reduced image of its photo (in memory; the original is
    /// never fetched). The crop has a margin around the box and at most `edge` pixels on its
    /// longest side.
    ///
    /// # Errors
    ///
    /// Unknown face, a folder without consent, or an image that cannot be read or cut.
    pub async fn face_crop(
        &self,
        face_id: &str,
        edge: Option<u32>,
        cancellation: &CancellationToken,
    ) -> Result<Vec<u8>, FaceServiceError> {
        let face = self
            .store
            .face(face_id)?
            .ok_or(FaceServiceError::NotFound)?;
        if face.rejected {
            return Err(FaceServiceError::NotFound);
        }
        let folder = face
            .location
            .parent()
            .ok()
            .flatten()
            .ok_or(FaceServiceError::NotFound)?;
        if !self.consent.allows(&folder) {
            return Err(FaceServiceError::NoConsent);
        }
        let image = read_reduced_image_bounded(
            &self.providers,
            &face.location,
            FACE_EDGE,
            ReducedImageLimits::default(),
            &self.temp_dir,
            cancellation,
        )
        .await
        .map_err(|error| match error {
            ReducedImageError::Cancelled => FaceServiceError::Cancelled,
            other => FaceServiceError::Image(other.to_string()),
        })?;
        let edge = edge.unwrap_or(DEFAULT_CROP_EDGE).clamp(16, MAX_CROP_EDGE);
        let bounds = face.bounds;
        tokio::task::spawn_blocking(move || cut_crop(&image.bytes, bounds, edge))
            .await
            .map_err(|error| FaceServiceError::Image(error.to_string()))?
    }

    /// The photo a face is in (for opening it from the people list).
    ///
    /// # Errors
    ///
    /// Index failures.
    pub fn photo_of(&self, face_id: &str) -> Result<Option<Location>, PhotoStoreError> {
        Ok(self.store.face(face_id)?.map(|face| face.location))
    }
}

/// Cuts the face with a margin out of encoded image bytes and re-encodes it as JPEG.
fn cut_crop(
    bytes: &[u8],
    bounds: super::FaceBounds,
    edge: u32,
) -> Result<Vec<u8>, FaceServiceError> {
    let decoded = image::load_from_memory(bytes)
        .map_err(|error| FaceServiceError::Image(error.to_string()))?
        .to_rgb8();
    let (width, height) = (decoded.width() as f32, decoded.height() as f32);
    let left = ((bounds.x - bounds.width * CROP_MARGIN) * width).max(0.0);
    let top = ((bounds.y - bounds.height * CROP_MARGIN) * height).max(0.0);
    let right = ((bounds.x + bounds.width * (1.0 + CROP_MARGIN)) * width).min(width);
    let bottom = ((bounds.y + bounds.height * (1.0 + CROP_MARGIN)) * height).min(height);
    let crop_width = (right - left).floor() as u32;
    let crop_height = (bottom - top).floor() as u32;
    if crop_width == 0 || crop_height == 0 {
        return Err(FaceServiceError::Image("the face box is empty".to_owned()));
    }
    let cropped =
        image::imageops::crop_imm(&decoded, left as u32, top as u32, crop_width, crop_height)
            .to_image();
    let scale = (edge as f32 / crop_width.max(crop_height) as f32).min(1.0);
    let target_width = ((crop_width as f32 * scale).round() as u32).max(1);
    let target_height = ((crop_height as f32 * scale).round() as u32).max(1);
    let resized = if scale < 1.0 {
        image::imageops::resize(&cropped, target_width, target_height, FilterType::Triangle)
    } else {
        cropped
    };
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .encode_image(&resized)
        .map_err(|error| FaceServiceError::Image(error.to_string()))?;
    Ok(out)
}
