//! The optional faces component (task 0427): two model packs for face detection and recognition,
//! their licences, and the opt-in / install / remove lifecycle.
//!
//! Face recognition is off by default. Nothing is bundled: the person turns it on, the models are
//! downloaded afterwards, each file verified against a pinned SHA-256, and removing the component
//! deletes the models and (through [`FaceDataEraser`]) every face row and vector. The
//! higher-accuracy pack (InsightFace buffalo_l) is licensed for non-commercial research only, so
//! it cannot be enabled without an acceptance recorded per user and licence revision.
//!
//! Every file is pinned to an upstream revision, an exact size and a SHA-256 recorded from a
//! reviewed download (2026-12-10); the licences were read from the primary files at those
//! revisions (`verified: true`). A file without a pin is still refused at install time
//! ([`FacesComponentError::NotPinned`]), so a catalogue entry cannot ship half-pinned.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::{DataCategory, SemanticDataRoot};

const STATE_FILE: &str = "faces-component.json";
const MODEL_DIRECTORY: &str = "faces";
const STATE_SCHEMA_VERSION: u32 = 1;
/// A model file larger than this is refused whatever the catalogue says.
pub const MAX_FACE_MODEL_BYTES: u64 = 512 * 1024 * 1024;

/// A face model pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FacePackId {
    /// YuNet detector + AuraFace v1 recogniser: permissive licences, small, fast on CPU.
    Default,
    /// InsightFace buffalo_l (SCRFD + ArcFace): more accurate, non-commercial research licence.
    HigherAccuracy,
}

impl FacePackId {
    /// Every pack, default first.
    pub const ALL: [Self; 2] = [Self::Default, Self::HigherAccuracy];

    /// The stable directory and wire name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::HigherAccuracy => "higher-accuracy",
        }
    }
}

/// What a model file does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FaceModelRole {
    /// Finds face boxes and landmarks.
    Detector,
    /// Turns an aligned face into an identity vector.
    Recogniser,
}

/// The detector architecture, which decides how its outputs are decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DetectorKind {
    /// OpenCV zoo YuNet.
    YuNet,
    /// InsightFace SCRFD.
    Scrfd,
}

/// The licence of one model file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelLicence {
    /// SPDX identifier, or a short description when there is none.
    pub identifier: &'static str,
    /// Where the licence text is.
    pub url: &'static str,
    /// The upstream revision the licence was read at.
    pub revision: &'static str,
    /// Restricted to non-commercial research use.
    pub non_commercial: bool,
    /// Whether the entry was checked against the primary licence text at `revision`.
    pub verified: bool,
}

/// One downloadable model file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FaceModelFile {
    /// Detector or recogniser.
    pub role: FaceModelRole,
    /// Display name.
    pub name: &'static str,
    /// File name inside the pack directory.
    pub file_name: &'static str,
    /// HTTPS location.
    pub source_url: &'static str,
    /// Lowercase SHA-256 of the file; `None` is refused at install (a synthetic or half-pinned entry).
    pub sha256: Option<&'static str>,
    /// Exact size in bytes, shown in the confirmation and checked on install.
    pub size_bytes: u64,
    /// The file's licence.
    pub licence: ModelLicence,
}

/// A detector plus a recogniser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FacePack {
    /// Identity.
    pub id: FacePackId,
    /// Display name.
    pub label: &'static str,
    /// The detector architecture.
    pub detector_kind: DetectorKind,
    /// The detector file.
    pub detector: FaceModelFile,
    /// The recogniser file.
    pub recogniser: FaceModelFile,
    /// Dimensions of the identity vectors.
    pub dimensions: usize,
    /// Whether enabling needs an explicit licence acceptance.
    pub requires_licence_acceptance: bool,
}

const YUNET_LICENCE: ModelLicence = ModelLicence {
    identifier: "MIT",
    url: "https://github.com/opencv/opencv_zoo/blob/f12e12798e8314f7c074a6656816c048dcc95b7a/models/face_detection_yunet/LICENSE",
    revision: "opencv/opencv_zoo f12e12798e8314f7c074a6656816c048dcc95b7a",
    non_commercial: false,
    verified: true,
};

const AURAFACE_LICENCE: ModelLicence = ModelLicence {
    identifier: "Apache-2.0",
    url: "https://huggingface.co/fal/AuraFace-v1/blob/af6d057c9b0ec4071d4c49c80e3539258798b609/README.md",
    revision: "fal/AuraFace-v1 af6d057c9b0ec4071d4c49c80e3539258798b609",
    non_commercial: false,
    verified: true,
};

const BUFFALO_LICENCE: ModelLicence = ModelLicence {
    identifier: "InsightFace models: non-commercial research only",
    url: "https://huggingface.co/public-data/insightface/blob/33c1063c49c785b7652d3fd529f86fa4f149392b/README.md",
    revision: "public-data/insightface 33c1063c49c785b7652d3fd529f86fa4f149392b (insightface model zoo, buffalo_l)",
    non_commercial: true,
    verified: true,
};

const DEFAULT_PACK: FacePack = FacePack {
    id: FacePackId::Default,
    label: "YuNet + AuraFace",
    detector_kind: DetectorKind::YuNet,
    detector: FaceModelFile {
        role: FaceModelRole::Detector,
        name: "YuNet 2023mar",
        file_name: "face_detection_yunet_2023mar.onnx",
        source_url: "https://github.com/opencv/opencv_zoo/raw/f12e12798e8314f7c074a6656816c048dcc95b7a/models/face_detection_yunet/face_detection_yunet_2023mar.onnx",
        sha256: Some("8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4"),
        size_bytes: 232589,
        licence: YUNET_LICENCE,
    },
    recogniser: FaceModelFile {
        role: FaceModelRole::Recogniser,
        name: "AuraFace v1",
        file_name: "glintr100.onnx",
        source_url: "https://huggingface.co/fal/AuraFace-v1/resolve/af6d057c9b0ec4071d4c49c80e3539258798b609/glintr100.onnx",
        sha256: Some("a7933ea5330113b01c9b60351d8f4c33003f145d8470ac5f0e52ee2effe25c60"),
        size_bytes: 260694151,
        licence: AURAFACE_LICENCE,
    },
    dimensions: 512,
    requires_licence_acceptance: false,
};

const HIGHER_ACCURACY_PACK: FacePack = FacePack {
    id: FacePackId::HigherAccuracy,
    label: "InsightFace buffalo_l (SCRFD + ArcFace)",
    detector_kind: DetectorKind::Scrfd,
    detector: FaceModelFile {
        role: FaceModelRole::Detector,
        name: "SCRFD 10G",
        file_name: "det_10g.onnx",
        source_url: "https://huggingface.co/public-data/insightface/resolve/33c1063c49c785b7652d3fd529f86fa4f149392b/models/buffalo_l/det_10g.onnx",
        sha256: Some("5838f7fe053675b1c7a08b633df49e7af5495cee0493c7dcf6697200b85b5b91"),
        size_bytes: 16923827,
        licence: BUFFALO_LICENCE,
    },
    recogniser: FaceModelFile {
        role: FaceModelRole::Recogniser,
        name: "ArcFace w600k_r50",
        file_name: "w600k_r50.onnx",
        source_url: "https://huggingface.co/public-data/insightface/resolve/33c1063c49c785b7652d3fd529f86fa4f149392b/models/buffalo_l/w600k_r50.onnx",
        sha256: Some("4c06341c33c2ca1f86781dab0e829f88ad5b64be9fba56e56bc9ebdefc619e43"),
        size_bytes: 174383860,
        licence: BUFFALO_LICENCE,
    },
    dimensions: 512,
    requires_licence_acceptance: true,
};

impl FacePack {
    /// The pack with the given id.
    #[must_use]
    pub const fn get(id: FacePackId) -> &'static Self {
        match id {
            FacePackId::Default => &DEFAULT_PACK,
            FacePackId::HigherAccuracy => &HIGHER_ACCURACY_PACK,
        }
    }

    /// The pack's two files.
    #[must_use]
    pub const fn files(&self) -> [&FaceModelFile; 2] {
        [&self.detector, &self.recogniser]
    }

    /// The revision a licence acceptance must name: the licences of both files.
    #[must_use]
    pub fn licence_revision(&self) -> String {
        format!(
            "{} | {}",
            self.detector.licence.revision, self.recogniser.licence.revision
        )
    }
}

/// A person's acceptance of a pack's licence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LicenceAcceptance {
    /// The pack.
    pub pack: FacePackId,
    /// Who accepted: the application user, as the host names it.
    pub user: String,
    /// The licence revision accepted ([`FacePack::licence_revision`]).
    pub licence_revision: String,
    /// When, in milliseconds since the epoch.
    pub accepted_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StoredState {
    schema_version: u32,
    /// The pack the person turned on.
    enabled: Option<FacePackId>,
    /// The pack whose files are installed.
    installed: Option<FacePackId>,
    /// A removal that started and must finish (data erased, files deleted).
    removal_pending: bool,
    licence_acceptances: Vec<LicenceAcceptance>,
}

impl Default for StoredState {
    fn default() -> Self {
        Self {
            schema_version: STATE_SCHEMA_VERSION,
            enabled: None,
            installed: None,
            removal_pending: false,
            licence_acceptances: Vec::new(),
        }
    }
}

/// What the person and the UI see of the component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacesComponentStatus {
    /// The pack turned on, if any.
    pub enabled: Option<FacePackId>,
    /// The pack whose files are installed and verified, if any.
    pub installed: Option<FacePackId>,
    /// A removal is unfinished.
    pub removal_pending: bool,
    /// Acceptances on record.
    pub licence_acceptances: Vec<LicenceAcceptance>,
}

/// Where the installed models are, for the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledFaceModels {
    /// The pack.
    pub pack: FacePackId,
    /// The detector architecture.
    pub detector_kind: DetectorKind,
    /// The detector file.
    pub detector: PathBuf,
    /// The recogniser file.
    pub recogniser: PathBuf,
    /// Dimensions of the identity vectors.
    pub dimensions: usize,
}

/// Deletes every face row and face vector (the application's data, which this crate does not
/// know). Called when the component is removed; must be idempotent.
pub trait FaceDataEraser: Send + Sync {
    /// Erases all face data.
    ///
    /// # Errors
    ///
    /// A description of what could not be erased; the removal then stays pending.
    fn erase_all_face_data(&self) -> Result<(), String>;
}

/// The component lifecycle failed.
#[derive(Debug, Error)]
pub enum FacesComponentError {
    /// The pack needs an accepted licence that is not on record.
    #[error("the licence of the {0:?} pack has not been accepted")]
    LicenceNotAccepted(FacePackId),
    /// Install was called before the component was turned on.
    #[error("face recognition is not turned on")]
    NotEnabled,
    /// A file has no pinned SHA-256, so it cannot be verified.
    #[error("model {0} has no pinned checksum and cannot be installed")]
    NotPinned(&'static str),
    /// A downloaded file does not match its pinned checksum.
    #[error("model {0} does not match its pinned checksum")]
    ChecksumMismatch(&'static str),
    /// The face data could not be erased.
    #[error("face data could not be erased: {0}")]
    Erase(String),
    /// A removal is unfinished; finish it before turning the component on again.
    #[error("a removal is pending")]
    RemovalPending,
    /// The state file is unreadable.
    #[error("component state is corrupt: {0}")]
    Corrupt(String),
    /// A filesystem failure.
    #[error("filesystem error: {0}")]
    Io(#[from] std::io::Error),
}

/// The faces component of one semantic-data root.
#[derive(Debug, Clone)]
pub struct FacesComponent {
    state_path: PathBuf,
    models_root: PathBuf,
    packs: Vec<FacePack>,
}

impl FacesComponent {
    /// The component below `root`.
    #[must_use]
    pub fn new(root: &SemanticDataRoot) -> Self {
        Self {
            state_path: root.category_path(DataCategory::Catalog).join(STATE_FILE),
            models_root: root
                .category_path(DataCategory::Models)
                .join(MODEL_DIRECTORY),
            packs: FacePackId::ALL
                .iter()
                .map(|id| *FacePack::get(*id))
                .collect(),
        }
    }

    /// Replaces the catalogue (release tooling that pinned checksums, and tests).
    #[must_use]
    pub fn with_catalog(mut self, packs: Vec<FacePack>) -> Self {
        self.packs = packs;
        self
    }

    /// The catalogue this component installs from.
    #[must_use]
    pub fn packs(&self) -> &[FacePack] {
        &self.packs
    }

    fn pack(&self, id: FacePackId) -> FacePack {
        self.packs
            .iter()
            .find(|pack| pack.id == id)
            .copied()
            .unwrap_or(*FacePack::get(id))
    }

    fn load(&self) -> Result<StoredState, FacesComponentError> {
        match fs::read(&self.state_path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| FacesComponentError::Corrupt(error.to_string())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(StoredState::default())
            }
            Err(error) => Err(error.into()),
        }
    }

    fn save(&self, state: &StoredState) -> Result<(), FacesComponentError> {
        if let Some(parent) = self.state_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = self.state_path.with_extension("json.part");
        let bytes = serde_json::to_vec_pretty(state)
            .map_err(|error| FacesComponentError::Corrupt(error.to_string()))?;
        fs::write(&temporary, bytes)?;
        fs::rename(&temporary, &self.state_path)?;
        Ok(())
    }

    /// The component's state.
    ///
    /// # Errors
    ///
    /// An unreadable state file.
    pub fn status(&self) -> Result<FacesComponentStatus, FacesComponentError> {
        let state = self.load()?;
        Ok(FacesComponentStatus {
            enabled: state.enabled,
            installed: state.installed,
            removal_pending: state.removal_pending,
            licence_acceptances: state.licence_acceptances,
        })
    }

    /// Turns a pack on. A pack that requires a licence needs `acceptance` (or an earlier
    /// acceptance of the same licence revision by the same user on record); the acceptance is
    /// recorded per user.
    ///
    /// # Errors
    ///
    /// A missing acceptance, a pending removal or a failed write.
    pub fn enable(
        &self,
        pack: FacePackId,
        acceptance: Option<LicenceAcceptanceInput<'_>>,
    ) -> Result<(), FacesComponentError> {
        let mut state = self.load()?;
        if state.removal_pending {
            return Err(FacesComponentError::RemovalPending);
        }
        let spec = self.pack(pack);
        if spec.requires_licence_acceptance {
            let revision = spec.licence_revision();
            match acceptance {
                Some(input) => {
                    let already = state.licence_acceptances.iter().any(|existing| {
                        existing.pack == pack
                            && existing.user == input.user
                            && existing.licence_revision == revision
                    });
                    if !already {
                        state.licence_acceptances.push(LicenceAcceptance {
                            pack,
                            user: input.user.to_owned(),
                            licence_revision: revision,
                            accepted_at_ms: input.at_ms,
                        });
                    }
                }
                None => return Err(FacesComponentError::LicenceNotAccepted(pack)),
            }
        }
        if state.installed.is_some_and(|installed| installed != pack) {
            // Switching packs: the old files go, the vectors of the old recogniser are
            // incompatible with the new one and the caller re-detects.
            state.installed = None;
        }
        state.enabled = Some(pack);
        self.save(&state)
    }

    /// The files of the enabled pack that still have to be downloaded: absent, or present with
    /// another checksum. Refuses a pack with an unpinned file before anything is downloaded.
    ///
    /// # Errors
    ///
    /// Not enabled, a pending removal, an unpinned file or an unreadable state.
    pub fn pending_files(&self) -> Result<Vec<FaceModelFile>, FacesComponentError> {
        let state = self.load()?;
        if state.removal_pending {
            return Err(FacesComponentError::RemovalPending);
        }
        let pack = state.enabled.ok_or(FacesComponentError::NotEnabled)?;
        let spec = self.pack(pack);
        let directory = self.models_root.join(pack.as_str());
        let mut pending = Vec::new();
        for file in spec.files() {
            let expected = file
                .sha256
                .ok_or(FacesComponentError::NotPinned(file.file_name))?;
            let present = fs::read(directory.join(file.file_name))
                .is_ok_and(|existing| sha256_hex(&existing) == expected);
            if !present {
                pending.push(*file);
            }
        }
        Ok(pending)
    }

    /// Verifies one downloaded file against its pinned checksum and writes it atomically into the
    /// enabled pack's directory.
    ///
    /// # Errors
    ///
    /// Not enabled, an unpinned file, a size over the limit, a checksum mismatch or a failed write.
    pub fn store_file(
        &self,
        file: &FaceModelFile,
        bytes: &[u8],
    ) -> Result<(), FacesComponentError> {
        let state = self.load()?;
        let pack = state.enabled.ok_or(FacesComponentError::NotEnabled)?;
        let expected = file
            .sha256
            .ok_or(FacesComponentError::NotPinned(file.file_name))?;
        if bytes.len() as u64 > MAX_FACE_MODEL_BYTES
            || bytes.len() as u64 != file.size_bytes
            || sha256_hex(bytes) != expected
        {
            return Err(FacesComponentError::ChecksumMismatch(file.file_name));
        }
        let directory = self.models_root.join(pack.as_str());
        fs::create_dir_all(&directory)?;
        let temporary = directory.join(format!("{}.part", file.file_name));
        fs::write(&temporary, bytes)?;
        fs::rename(&temporary, directory.join(file.file_name))?;
        Ok(())
    }

    /// Marks the enabled pack installed once every file is present and verified.
    ///
    /// # Errors
    ///
    /// Not enabled, a file missing (`ChecksumMismatch`) or a failed write.
    pub fn finish_install(&self) -> Result<InstalledFaceModels, FacesComponentError> {
        let missing = self.pending_files()?;
        if let Some(file) = missing.first() {
            return Err(FacesComponentError::ChecksumMismatch(file.file_name));
        }
        let mut state = self.load()?;
        let pack = state.enabled.ok_or(FacesComponentError::NotEnabled)?;
        state.installed = Some(pack);
        self.save(&state)?;
        Ok(self.paths(pack))
    }

    fn paths(&self, pack: FacePackId) -> InstalledFaceModels {
        let spec = self.pack(pack);
        let directory = self.models_root.join(pack.as_str());
        InstalledFaceModels {
            pack,
            detector_kind: spec.detector_kind,
            detector: directory.join(spec.detector.file_name),
            recogniser: directory.join(spec.recogniser.file_name),
            dimensions: spec.dimensions,
        }
    }

    /// The installed models, when the component is enabled and installed (what the worker loads).
    ///
    /// # Errors
    ///
    /// An unreadable state file.
    pub fn installed_models(&self) -> Result<Option<InstalledFaceModels>, FacesComponentError> {
        let state = self.load()?;
        if state.removal_pending {
            return Ok(None);
        }
        Ok(match (state.enabled, state.installed) {
            (Some(enabled), Some(installed)) if enabled == installed => Some(self.paths(enabled)),
            _ => None,
        })
    }

    /// Removes the component: marks the removal pending (so a crash resumes it), erases all face
    /// data, deletes the model files and clears the state. Licence acceptances stay on record.
    /// Calling it again after a failure finishes the job.
    ///
    /// # Errors
    ///
    /// The erase step failed (the removal stays pending) or a file could not be deleted.
    pub fn remove(&self, eraser: &dyn FaceDataEraser) -> Result<(), FacesComponentError> {
        let mut state = self.load()?;
        state.removal_pending = true;
        state.enabled = None;
        self.save(&state)?;
        eraser
            .erase_all_face_data()
            .map_err(FacesComponentError::Erase)?;
        match fs::remove_dir_all(&self.models_root) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        state.installed = None;
        state.removal_pending = false;
        self.save(&state)
    }
}

/// A licence acceptance the host collected.
#[derive(Debug, Clone, Copy)]
pub struct LicenceAcceptanceInput<'a> {
    /// The user, as the host names it.
    pub user: &'a str,
    /// When, in milliseconds since the epoch.
    pub at_ms: i64,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Erase(std::sync::Mutex<u32>, bool);

    impl FaceDataEraser for Erase {
        fn erase_all_face_data(&self) -> Result<(), String> {
            *self.0.lock().expect("lock") += 1;
            if self.1 {
                Err("busy".to_owned())
            } else {
                Ok(())
            }
        }
    }

    fn component() -> (tempfile::TempDir, FacesComponent) {
        let directory = tempfile::tempdir().expect("dir");
        let root = SemanticDataRoot::new(directory.path().canonicalize().expect("canonical"));
        root.initialize().expect("initialise");
        (directory, FacesComponent::new(&root))
    }

    #[test]
    fn the_component_is_off_by_default_and_nothing_is_installed() {
        let (_directory, component) = component();
        let status = component.status().expect("status");
        assert_eq!(status.enabled, None);
        assert_eq!(status.installed, None);
        assert!(component.installed_models().expect("models").is_none());
    }

    #[test]
    fn the_default_pack_is_permissive_and_the_higher_accuracy_pack_needs_a_licence() {
        let default = FacePack::get(FacePackId::Default);
        assert!(!default.requires_licence_acceptance);
        assert!(
            !default.detector.licence.non_commercial && !default.recogniser.licence.non_commercial
        );
        let higher = FacePack::get(FacePackId::HigherAccuracy);
        assert!(higher.requires_licence_acceptance);
        assert!(higher.recogniser.licence.non_commercial);
        // Every entry records URL, revision, pin and size, and is verified.
        for id in FacePackId::ALL {
            for file in FacePack::get(id).files() {
                assert!(file.licence.url.starts_with("https://"));
                assert!(!file.licence.revision.is_empty());
                assert!(file.licence.verified);
                assert!(file.size_bytes > 0 && file.size_bytes <= MAX_FACE_MODEL_BYTES);
                let sha = file.sha256.expect("pinned");
                assert!(sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()));
                // Pinned to a resolved revision, never a moving branch.
                assert!(!file.source_url.contains("/main/"));
                assert!(!file.licence.url.contains("/main/"));
                assert!(file.source_url.starts_with("https://"));
            }
        }
    }

    #[test]
    fn the_non_commercial_pack_cannot_be_enabled_without_an_acceptance_which_is_recorded_per_user()
    {
        let (_directory, component) = component();
        assert!(matches!(
            component.enable(FacePackId::HigherAccuracy, None),
            Err(FacesComponentError::LicenceNotAccepted(
                FacePackId::HigherAccuracy
            ))
        ));
        assert_eq!(component.status().expect("status").enabled, None);
        component
            .enable(
                FacePackId::HigherAccuracy,
                Some(LicenceAcceptanceInput {
                    user: "anna",
                    at_ms: 5,
                }),
            )
            .expect("accepted");
        component
            .enable(
                FacePackId::HigherAccuracy,
                Some(LicenceAcceptanceInput {
                    user: "anna",
                    at_ms: 9,
                }),
            )
            .expect("again");
        let status = component.status().expect("status");
        assert_eq!(status.enabled, Some(FacePackId::HigherAccuracy));
        assert_eq!(status.licence_acceptances.len(), 1);
        assert_eq!(status.licence_acceptances[0].user, "anna");
        assert_eq!(
            status.licence_acceptances[0].licence_revision,
            FacePack::get(FacePackId::HigherAccuracy).licence_revision()
        );
    }

    fn pinned_catalog(detector: &[u8], recogniser: &[u8]) -> Vec<FacePack> {
        let mut pack = *FacePack::get(FacePackId::Default);
        pack.detector.sha256 = Some(Box::leak(sha256_hex(detector).into_boxed_str()));
        pack.detector.size_bytes = detector.len() as u64;
        pack.recogniser.sha256 = Some(Box::leak(sha256_hex(recogniser).into_boxed_str()));
        pack.recogniser.size_bytes = recogniser.len() as u64;
        vec![pack]
    }

    fn install_all(component: &FacesComponent) -> Result<InstalledFaceModels, FacesComponentError> {
        for file in component.pending_files()? {
            let bytes: &[u8] = match file.role {
                FaceModelRole::Detector => b"detector-bytes",
                FaceModelRole::Recogniser => b"recogniser-bytes",
            };
            component.store_file(&file, bytes)?;
        }
        component.finish_install()
    }

    #[test]
    fn a_verified_download_installs_and_a_wrong_checksum_installs_nothing() {
        let (_directory, component) = component();
        let component =
            component.with_catalog(pinned_catalog(b"detector-bytes", b"recogniser-bytes"));
        component.enable(FacePackId::Default, None).expect("enable");
        assert_eq!(component.pending_files().expect("pending").len(), 2);
        let models = install_all(&component).expect("installed");
        assert_eq!(fs::read(&models.detector).expect("read"), b"detector-bytes");
        assert_eq!(models.dimensions, 512);
        assert_eq!(component.installed_models().expect("models"), Some(models));
        assert!(component.pending_files().expect("pending").is_empty());

        let (_other, tampered) = self::component();
        let tampered = tampered.with_catalog(pinned_catalog(b"detector-bytes", b"something else"));
        tampered.enable(FacePackId::Default, None).expect("enable");
        assert!(matches!(
            install_all(&tampered),
            Err(FacesComponentError::ChecksumMismatch(_))
        ));
        assert!(tampered.installed_models().expect("models").is_none());
        assert!(matches!(
            tampered.finish_install(),
            Err(FacesComponentError::ChecksumMismatch(_))
        ));
    }

    #[test]
    fn an_unpinned_file_is_refused_and_a_wrong_size_is_not_stored() {
        let (_directory, component) = component();
        let mut catalog = pinned_catalog(b"detector-bytes", b"recogniser-bytes");
        catalog[0].recogniser.sha256 = None;
        let component = component.with_catalog(catalog);
        component.enable(FacePackId::Default, None).expect("enable");
        assert!(matches!(
            component.pending_files(),
            Err(FacesComponentError::NotPinned("glintr100.onnx"))
        ));

        let (_other, sized) = self::component();
        let mut catalog = pinned_catalog(b"detector-bytes", b"recogniser-bytes");
        catalog[0].detector.size_bytes += 1;
        let detector = catalog[0].detector;
        let sized = sized.with_catalog(catalog);
        sized.enable(FacePackId::Default, None).expect("enable");
        assert!(matches!(
            sized.store_file(&detector, b"detector-bytes"),
            Err(FacesComponentError::ChecksumMismatch(_))
        ));
    }

    #[test]
    fn install_before_enabling_is_refused() {
        let (_directory, component) = component();
        assert!(matches!(
            component.pending_files(),
            Err(FacesComponentError::NotEnabled)
        ));
    }

    #[test]
    fn removal_erases_face_data_deletes_models_and_resumes_after_a_failure() {
        let (directory, component) = component();
        component.enable(FacePackId::Default, None).expect("enable");
        // Pretend the files are installed.
        let models = component.paths(FacePackId::Default);
        fs::create_dir_all(models.detector.parent().expect("parent")).expect("dirs");
        fs::write(&models.detector, b"d").expect("write");
        fs::write(&models.recogniser, b"r").expect("write");
        let mut state = component.load().expect("load");
        state.installed = Some(FacePackId::Default);
        component.save(&state).expect("save");
        assert!(component.installed_models().expect("models").is_some());

        let failing = Erase(std::sync::Mutex::new(0), true);
        assert!(matches!(
            component.remove(&failing),
            Err(FacesComponentError::Erase(_))
        ));
        let status = component.status().expect("status");
        assert!(status.removal_pending);
        assert!(component.installed_models().expect("models").is_none());
        assert!(
            models.detector.exists(),
            "files stay until the data is erased"
        );
        assert!(matches!(
            component.enable(FacePackId::Default, None),
            Err(FacesComponentError::RemovalPending)
        ));

        let working = Erase(std::sync::Mutex::new(0), false);
        component.remove(&working).expect("finished");
        assert_eq!(*working.0.lock().expect("lock"), 1);
        let status = component.status().expect("status");
        assert!(!status.removal_pending && status.enabled.is_none() && status.installed.is_none());
        assert!(!models.detector.exists());
        drop(directory);
    }

    #[test]
    fn removal_keeps_licence_acceptances_on_record() {
        let (_directory, component) = component();
        component
            .enable(
                FacePackId::HigherAccuracy,
                Some(LicenceAcceptanceInput {
                    user: "anna",
                    at_ms: 1,
                }),
            )
            .expect("enable");
        component
            .remove(&Erase(std::sync::Mutex::new(0), false))
            .expect("remove");
        assert_eq!(
            component
                .status()
                .expect("status")
                .licence_acceptances
                .len(),
            1
        );
    }
}
