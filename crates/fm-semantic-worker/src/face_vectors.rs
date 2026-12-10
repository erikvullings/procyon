//! Face vectors in a dedicated collection (task 0427).
//!
//! The worker detects and embeds the faces of one reduced image and keeps the identity vectors in
//! its own catalogue and Zvec collection (`zvec-faces`), separate from the photo vectors: another
//! dimension, its own schema version, journal and rebuild (the same [`PhotoVectorStore`]
//! machinery over a second catalogue file). It sees opaque ids and bounded bytes only; face boxes
//! and vectors are derived data. Clustering is the host's job, on the neighbour queries here.

use std::path::Path;
use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::face_pipeline::{FaceBox, FaceEngine, FaceEngineError};
use crate::photo_vectors::{
    MAX_PHOTO_BYTES, MAX_PHOTO_DELETE_BATCH, MAX_PHOTO_SEARCH_RESULTS, PhotoHit, PhotoVectorError,
    PhotoVectorStore,
};
use crate::semantic_storage::{SemanticCatalog, validate_identifier};

/// Directory of the faces collection, beside the photo collection.
pub const FACE_COLLECTION_DIRECTORY: &str = "zvec-faces";
/// Catalogue file of the face vectors, beside the photo catalogue.
pub const FACE_CATALOG_FILE: &str = "faces.sqlite";
/// Media type recorded for face rows (a face is a derived crop, not a file).
const FACE_MEDIA_TYPE: &str = "application/x-face-vector";

/// The opaque id of face number `index` of a photo.
#[must_use]
pub fn face_id(photo_id: &str, index: usize) -> String {
    format!("{photo_id}-f{index}")
}

/// A face stored for a photo.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredFace {
    /// Opaque face id.
    pub face_id: String,
    /// The box, normalised to the image.
    pub bounds: FaceBox,
    /// Detector confidence.
    pub score: f32,
}

/// Detects, embeds and stores faces; answers neighbour queries.
pub struct FaceVectorService {
    store: PhotoVectorStore,
    engine: Arc<dyn FaceEngine>,
    model: String,
}

impl FaceVectorService {
    /// Opens the face catalogue and collection below `directory`.
    ///
    /// # Errors
    ///
    /// Catalogue or collection failures.
    pub fn open(
        directory: &Path,
        engine: Arc<dyn FaceEngine>,
        model: impl Into<String>,
    ) -> Result<Self, PhotoVectorError> {
        let catalog = SemanticCatalog::open(directory.join(FACE_CATALOG_FILE))?;
        let store = PhotoVectorStore::open(
            catalog,
            &directory.join(FACE_COLLECTION_DIRECTORY),
            engine.dimensions(),
        )?;
        Ok(Self {
            store,
            engine,
            model: model.into(),
        })
    }

    /// Identity of the face models (reported in the status; a change means re-detecting).
    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The face store.
    #[must_use]
    pub const fn store(&self) -> &PhotoVectorStore {
        &self.store
    }

    /// Detects the faces of `bytes`, stores their vectors under `<photo_id>-f<n>` and drops the
    /// faces `previous_faces` says an earlier run stored beyond the new count.
    ///
    /// # Errors
    ///
    /// Bounds, model, catalogue or collection failures; cancellation.
    pub fn detect(
        &self,
        tenant_id: &str,
        library_id: &str,
        photo_id: &str,
        bytes: &[u8],
        previous_faces: usize,
        cancellation: &CancellationToken,
    ) -> Result<Vec<StoredFace>, PhotoVectorError> {
        validate_identifier(photo_id, "photo_id")?;
        if bytes.is_empty() || bytes.len() > MAX_PHOTO_BYTES {
            return Err(PhotoVectorError::Invalid("image size out of range"));
        }
        let detected = self
            .engine
            .detect_and_embed(bytes, cancellation)
            .map_err(|error| match error {
                FaceEngineError::Cancelled => PhotoVectorError::Cancelled,
                other => PhotoVectorError::Invalid(face_error_reason(&other)),
            })?;
        let mut stored = Vec::with_capacity(detected.len());
        for (index, face) in detected.iter().enumerate() {
            if cancellation.is_cancelled() {
                return Err(PhotoVectorError::Cancelled);
            }
            let id = face_id(photo_id, index);
            self.store.put(
                tenant_id,
                library_id,
                &id,
                FACE_MEDIA_TYPE,
                0,
                face.embedding.clone(),
            )?;
            stored.push(StoredFace {
                face_id: id,
                bounds: face.bounds,
                score: face.score,
            });
        }
        if previous_faces > detected.len() {
            let stale: Vec<String> = (detected.len()..previous_faces.min(detected.len() + 256))
                .map(|index| face_id(photo_id, index))
                .collect();
            self.store.delete(tenant_id, library_id, &stale)?;
        }
        Ok(stored)
    }

    /// The faces nearest to a stored face, best first, without the face itself.
    ///
    /// # Errors
    ///
    /// Bound, catalogue or collection failures.
    pub fn neighbours(
        &self,
        tenant_id: &str,
        library_id: &str,
        face_id: &str,
        maximum: usize,
    ) -> Result<Vec<PhotoHit>, PhotoVectorError> {
        validate_identifier(face_id, "face_id")?;
        if maximum == 0 || maximum >= MAX_PHOTO_SEARCH_RESULTS {
            return Err(PhotoVectorError::Invalid("result count out of range"));
        }
        let Some(vector) = self.store.vector(tenant_id, library_id, face_id)? else {
            return Ok(Vec::new());
        };
        let mut hits = self
            .store
            .search(tenant_id, library_id, &vector, maximum + 1)?;
        hits.retain(|hit| hit.photo_id != face_id);
        hits.truncate(maximum);
        Ok(hits)
    }

    /// Deletes face vectors; unknown ids are ignored. Returns how many were stored.
    ///
    /// # Errors
    ///
    /// Bound, catalogue or collection failures.
    pub fn delete(
        &self,
        tenant_id: &str,
        library_id: &str,
        face_ids: &[String],
    ) -> Result<usize, PhotoVectorError> {
        if face_ids.len() > MAX_PHOTO_DELETE_BATCH {
            return Err(PhotoVectorError::Invalid("too many face ids"));
        }
        self.store.delete(tenant_id, library_id, face_ids)
    }
}

fn face_error_reason(error: &FaceEngineError) -> &'static str {
    match error {
        FaceEngineError::Decode(_) => "the image could not be decoded",
        FaceEngineError::Inference(_) => "a face model failed",
        FaceEngineError::Unavailable(_) => "the face models are not available",
        FaceEngineError::Cancelled => "cancelled",
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::face_pipeline::DetectedFace;

    const TENANT: &str = "device-local";
    const LIBRARY: &str = "library";

    /// Reads "faces" from the bytes: every byte is one face whose identity is a direction in 4
    /// dimensions (`byte % 4`), so equal bytes are the same person.
    pub(crate) struct ByteEngine;

    impl FaceEngine for ByteEngine {
        fn dimensions(&self) -> usize {
            4
        }

        fn detect_and_embed(
            &self,
            bytes: &[u8],
            _cancellation: &CancellationToken,
        ) -> Result<Vec<DetectedFace>, FaceEngineError> {
            if bytes == b"broken" {
                return Err(FaceEngineError::Decode("broken".to_owned()));
            }
            Ok(bytes
                .iter()
                .enumerate()
                .map(|(index, byte)| {
                    let mut embedding = vec![0.01_f32; 4];
                    embedding[usize::from(byte % 4)] = 1.0;
                    DetectedFace {
                        bounds: FaceBox {
                            x: index as f32 * 0.1,
                            y: 0.1,
                            width: 0.1,
                            height: 0.1,
                        },
                        score: 0.9,
                        embedding: crate::face_pipeline::normalise(embedding),
                    }
                })
                .collect())
        }
    }

    pub(crate) fn service(directory: &Path) -> FaceVectorService {
        FaceVectorService::open(directory, Arc::new(ByteEngine), "fake@1").expect("faces")
    }

    fn detect(
        service: &FaceVectorService,
        photo: &str,
        bytes: &[u8],
        previous: usize,
    ) -> Vec<StoredFace> {
        service
            .detect(
                TENANT,
                LIBRARY,
                photo,
                bytes,
                previous,
                &CancellationToken::new(),
            )
            .expect("detect")
    }

    #[test]
    fn faces_get_stable_opaque_ids_and_neighbours_are_the_same_identity_first() {
        let directory = tempfile::tempdir().expect("dir");
        let service = service(directory.path());
        let first = detect(&service, "photo-a", &[0, 1], 0);
        assert_eq!(
            first.iter().map(|f| f.face_id.as_str()).collect::<Vec<_>>(),
            ["photo-a-f0", "photo-a-f1"]
        );
        detect(&service, "photo-b", &[4, 2], 0); // 4 % 4 == 0: the same identity as photo-a-f0
        let neighbours = service
            .neighbours(TENANT, LIBRARY, "photo-a-f0", 3)
            .expect("neighbours");
        assert_eq!(neighbours[0].photo_id, "photo-b-f0");
        assert!(neighbours.iter().all(|hit| hit.photo_id != "photo-a-f0"));
        assert!(neighbours[0].score > neighbours[1].score);
    }

    #[test]
    fn detecting_again_replaces_faces_and_drops_the_ones_that_vanished() {
        let directory = tempfile::tempdir().expect("dir");
        let service = service(directory.path());
        detect(&service, "photo-a", &[0, 1, 2], 0);
        assert_eq!(
            service
                .store()
                .status(TENANT, LIBRARY)
                .expect("status")
                .stored,
            3
        );
        detect(&service, "photo-a", &[0], 3);
        assert_eq!(
            service
                .store()
                .status(TENANT, LIBRARY)
                .expect("status")
                .stored,
            1
        );
        assert!(
            !service
                .store()
                .contains(TENANT, LIBRARY, "photo-a-f2")
                .expect("contains")
        );
    }

    #[test]
    fn deleting_is_idempotent_and_the_collection_survives_reopening() {
        let directory = tempfile::tempdir().expect("dir");
        {
            let service = service(directory.path());
            detect(&service, "photo-a", &[0, 1], 0);
            let removed = service
                .delete(
                    TENANT,
                    LIBRARY,
                    &["photo-a-f0".to_owned(), "unknown".to_owned()],
                )
                .expect("delete");
            assert_eq!(removed, 1);
            assert_eq!(
                service
                    .delete(TENANT, LIBRARY, &["photo-a-f0".to_owned()])
                    .expect("again"),
                0
            );
        }
        let service = service(directory.path());
        assert!(
            service
                .store()
                .contains(TENANT, LIBRARY, "photo-a-f1")
                .expect("contains")
        );
        assert!(
            !service
                .store()
                .contains(TENANT, LIBRARY, "photo-a-f0")
                .expect("contains")
        );
    }

    #[test]
    fn a_lost_collection_is_rebuilt_from_the_catalogue() {
        let directory = tempfile::tempdir().expect("dir");
        {
            let service = service(directory.path());
            detect(&service, "photo-a", &[0, 1], 0);
        }
        std::fs::remove_dir_all(directory.path().join(FACE_COLLECTION_DIRECTORY)).expect("remove");
        let service = service(directory.path());
        let neighbours = service
            .neighbours(TENANT, LIBRARY, "photo-a-f0", 3)
            .expect("neighbours");
        assert_eq!(neighbours.len(), 1);
    }

    #[test]
    fn bad_input_is_refused_and_cancellation_stores_nothing() {
        let directory = tempfile::tempdir().expect("dir");
        let service = service(directory.path());
        let token = CancellationToken::new();
        assert!(
            service
                .detect(TENANT, LIBRARY, "photo-a", b"", 0, &token)
                .is_err()
        );
        assert!(
            service
                .detect(TENANT, LIBRARY, "photo-a", b"broken", 0, &token)
                .is_err()
        );
        token.cancel();
        assert!(matches!(
            service.detect(TENANT, LIBRARY, "photo-a", &[0], 0, &token),
            Err(PhotoVectorError::Cancelled)
        ));
        assert_eq!(
            service
                .store()
                .status(TENANT, LIBRARY)
                .expect("status")
                .stored,
            0
        );
    }
}
