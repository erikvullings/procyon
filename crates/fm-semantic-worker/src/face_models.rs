//! The installed face models, verified and loaded lazily (task 0427).
//!
//! The trusted host names the installed pack's files and their pinned SHA-256 (the launch
//! arguments of the managed worker). The worker re-hashes each file before ONNX Runtime sees it,
//! builds the detector and recogniser on the first face request, and answers a typed
//! [`FaceEngineError::Unavailable`] when a file is missing or altered. A worker without faces
//! launch arguments never touches ONNX Runtime.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[cfg(feature = "faces-onnx")]
pub use engine::{LazyFaceEngine, load_face_engine};

/// Which detector architecture the installed pack has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FaceDetectorKind {
    /// OpenCV zoo YuNet.
    YuNet,
    /// InsightFace SCRFD.
    Scrfd,
}

/// One model file the host installed and pinned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedModelFile {
    /// Absolute path inside the installed pack directory.
    pub path: PathBuf,
    /// Lowercase hex SHA-256 the file must have.
    pub sha256: String,
}

/// The installed pack as the host describes it to the worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledFaceModelSpec {
    /// Detector architecture.
    pub detector_kind: FaceDetectorKind,
    /// The detector file.
    pub detector: PinnedModelFile,
    /// The recogniser file.
    pub recogniser: PinnedModelFile,
    /// Dimensions of the identity vectors.
    pub dimensions: usize,
}

#[cfg(feature = "faces-onnx")]
mod engine {
    use std::io::Read;
    use std::sync::{Arc, Mutex};

    use sha2::{Digest, Sha256};
    use tokio_util::sync::CancellationToken;

    use super::{FaceDetectorKind, InstalledFaceModelSpec, PinnedModelFile};
    use crate::face_onnx::{ArcFaceRecogniser, ScrfdDetector, YuNetDetector};
    use crate::face_pipeline::{DetectedFace, FaceEngine, FaceEngineError, FacePipeline};

    fn verify(file: &PinnedModelFile) -> Result<(), FaceEngineError> {
        let name = file
            .path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let mut reader = std::fs::File::open(&file.path).map_err(|error| {
            FaceEngineError::Unavailable(format!("{name} cannot be opened: {error}"))
        })?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; 1024 * 1024];
        loop {
            let read = reader.read(&mut buffer).map_err(|error| {
                FaceEngineError::Unavailable(format!("{name} cannot be read: {error}"))
            })?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        let digest: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if digest == file.sha256 {
            Ok(())
        } else {
            Err(FaceEngineError::Unavailable(format!(
                "{name} does not match its pinned checksum"
            )))
        }
    }

    /// Verifies both files, then loads the detector and recogniser.
    ///
    /// # Errors
    ///
    /// [`FaceEngineError::Unavailable`] for a missing or altered file, [`FaceEngineError::Inference`]
    /// for a graph ONNX Runtime refuses.
    pub fn load_face_engine(
        spec: &InstalledFaceModelSpec,
    ) -> Result<Arc<dyn FaceEngine>, FaceEngineError> {
        verify(&spec.detector)?;
        verify(&spec.recogniser)?;
        let recogniser = ArcFaceRecogniser::open(&spec.recogniser.path, spec.dimensions)?;
        Ok(match spec.detector_kind {
            FaceDetectorKind::YuNet => Arc::new(FacePipeline::new(
                YuNetDetector::open(&spec.detector.path)?,
                recogniser,
            )),
            FaceDetectorKind::Scrfd => Arc::new(FacePipeline::new(
                ScrfdDetector::open(&spec.detector.path)?,
                recogniser,
            )),
        })
    }

    /// A [`FaceEngine`] that verifies and loads the installed models on first use. A failed load is
    /// retried on the next request (the person may repair the install), not cached.
    pub struct LazyFaceEngine {
        spec: InstalledFaceModelSpec,
        loaded: Mutex<Option<Arc<dyn FaceEngine>>>,
    }

    impl LazyFaceEngine {
        /// Defers loading `spec` to the first request.
        #[must_use]
        pub fn new(spec: InstalledFaceModelSpec) -> Self {
            Self {
                spec,
                loaded: Mutex::new(None),
            }
        }

        fn engine(&self) -> Result<Arc<dyn FaceEngine>, FaceEngineError> {
            let mut loaded = self
                .loaded
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(engine) = loaded.as_ref() {
                return Ok(Arc::clone(engine));
            }
            let engine = load_face_engine(&self.spec)?;
            *loaded = Some(Arc::clone(&engine));
            Ok(engine)
        }
    }

    impl FaceEngine for LazyFaceEngine {
        fn dimensions(&self) -> usize {
            self.spec.dimensions
        }

        fn detect_and_embed(
            &self,
            bytes: &[u8],
            cancellation: &CancellationToken,
        ) -> Result<Vec<DetectedFace>, FaceEngineError> {
            self.engine()?.detect_and_embed(bytes, cancellation)
        }
    }
}

#[cfg(all(test, feature = "faces-onnx"))]
mod tests {
    use super::*;
    use crate::face_pipeline::{FaceEngine, FaceEngineError};
    use tokio_util::sync::CancellationToken;

    fn spec(directory: &std::path::Path, sha: &str) -> InstalledFaceModelSpec {
        let file = |name: &str| PinnedModelFile {
            path: directory.join(name),
            sha256: sha.to_owned(),
        };
        InstalledFaceModelSpec {
            detector_kind: FaceDetectorKind::YuNet,
            detector: file("detector.onnx"),
            recogniser: file("recogniser.onnx"),
            dimensions: 512,
        }
    }

    #[test]
    fn a_missing_file_is_a_typed_unavailable_error_and_nothing_is_cached() {
        let directory = tempfile::tempdir().expect("dir");
        let engine = LazyFaceEngine::new(spec(directory.path(), &"0".repeat(64)));
        assert_eq!(engine.dimensions(), 512);
        let token = CancellationToken::new();
        for _ in 0..2 {
            assert!(matches!(
                engine.detect_and_embed(b"x", &token),
                Err(FaceEngineError::Unavailable(_))
            ));
        }
    }

    #[test]
    fn an_altered_file_is_refused_before_it_is_loaded() {
        let directory = tempfile::tempdir().expect("dir");
        std::fs::write(directory.path().join("detector.onnx"), b"not a model").expect("write");
        std::fs::write(directory.path().join("recogniser.onnx"), b"not a model").expect("write");
        let error = load_face_engine(&spec(directory.path(), &"0".repeat(64)))
            .err()
            .expect("refused");
        assert!(
            matches!(&error, FaceEngineError::Unavailable(reason) if reason.contains("checksum")),
            "{error}"
        );
    }

    #[test]
    fn the_spec_round_trips_through_the_launch_argument() {
        let directory = tempfile::tempdir().expect("dir");
        let original = spec(directory.path(), &"a".repeat(64));
        let json = serde_json::to_string(&original).expect("json");
        assert!(json.contains("\"yu-net\""));
        assert_eq!(
            serde_json::from_str::<InstalledFaceModelSpec>(&json).expect("parse"),
            original
        );
    }
}
