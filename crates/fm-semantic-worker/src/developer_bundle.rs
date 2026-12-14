//! Explicitly opt-in, non-production semantic worker assembly for local development.
//!
//! The assembly loads whichever model the host installed and activated through
//! the signed developer catalog. Two shapes are supported: a deterministic
//! hashed bag of words that exercises the pipeline without any learned
//! parameters, and a real transformer graph evaluated offline with ONNX
//! Runtime. Neither path performs network access, and the bundle as a whole
//! remains a development-only artifact rather than a supported component pack.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use fm_semantic_components::{ModelPack, ModelPackKind, ProductionPipelineIdentity};
use fm_semantic_conversion::{ConversionBudgets, STRUCTURAL_CHUNKER_VERSION};
use fm_semantic_docling::{
    DEFAULT_CONVERTER_PIPELINE_VERSION, OcrMyPdfConfiguration, converter_with_optional_ocr,
};
#[cfg(feature = "experimental-large-pdf")]
use fm_semantic_protocol::{MAX_PDF_INGESTION_BYTES, ProtocolLimits};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::developer_onnx::OnnxEmbeddingBackend;

/// How a managed Gemma worker selects its compute backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GemmaBackendSelection {
    /// Use Metal when compiled in and available, otherwise native CPU.
    #[default]
    Automatic,
    /// Development-only CPU baseline used to compare against Metal.
    DevelopmentCpuBaseline,
    /// Operator-requested CPU-only inference (`PROCYON_GEMMA_FORCE_CPU`).
    ForcedCpu,
}

/// Status suffix written to `gemma-backend` when CPU was forced by the operator.
pub const GEMMA_FORCED_CPU_STATUS: &str = "[CPU forced by PROCYON_GEMMA_FORCE_CPU]";
use crate::embedding::{
    CpuEmbeddingBackend, CpuEmbeddingLoader, CuratedModelPackage, EMBEDDING_PREPROCESSING_VERSION,
    EmbeddingError, EmbeddingModelIdentity, EmbeddingResourceProfile, LocalEmbeddingRuntime,
    VectorNormalization, case_fold_embedding_input,
};
#[cfg(feature = "gemma-native")]
use crate::gemma_embedding::{GEMMA_PREPROCESSING_VERSION, GemmaTextEmbeddingProvider};
#[cfg(feature = "gemma-native")]
use crate::gemma_native::{GemmaMedia, GemmaNativeEncoder, GemmaNativeFiles};
#[cfg(feature = "gemma-native")]
use crate::gemma_probe::GemmaTextTask;
use crate::ingestion::{
    DerivedIndex, EmbeddingProvider, IngestionCoordinator, IngestionEventSink, IngestionProgress,
    InteractivePriority, PipelineIngestionBackend, ResourceProbe, ResourceState,
};
use crate::semantic_search::{
    DenseWorkerQueryBackend, SemanticCandidateIndex, SemanticSearchService,
};
use crate::semantic_storage::{
    DistanceMetric, LibraryIndexManifest, SemanticCatalog, VectorIndexKind,
};
use crate::zvec_storage::{ZVEC_SCHEMA_VERSION, ZvecRecord, ZvecStorage, ZvecStorageError};
use crate::{
    ManagedModel, ServerError, WorkerConfig, WorkerIngestionBackend, WorkerQueryBackend,
    WorkerServer, run_desktop_worker_with_factory,
};

const INDEX_REBUILD_BATCH_SIZE: usize = 256;

#[cfg(feature = "gemma-native")]
fn legacy_gemma_embedding_space(dimensions: usize, media: GemmaMedia) -> String {
    format!(
        "embeddinggemma-2/{dimensions}/images-{}/audio-{}/video-{}/v1",
        u8::from(media.images),
        u8::from(media.audio),
        u8::from(media.video)
    )
}

#[cfg(feature = "gemma-native")]
fn gemma_embedding_space(dimensions: usize) -> String {
    format!("embeddinggemma-2/{dimensions}/v1")
}

#[cfg(feature = "gemma-native")]
fn prepare_gemma_index_marker(
    model_directory: &Path,
    dimensions: usize,
    media: GemmaMedia,
) -> Result<(), DeveloperBundleError> {
    let marker = model_directory.join("embedding-space");
    let space = gemma_embedding_space(dimensions);
    if marker.exists() {
        let existing = std::fs::read_to_string(&marker)?;
        if existing != space && existing != legacy_gemma_embedding_space(dimensions, media) {
            return Err(DeveloperBundleError::GemmaIndexIdentityMismatch);
        }
        if existing != space {
            std::fs::write(&marker, &space)?;
        }
    } else {
        if model_directory.join("catalog.sqlite").exists() || model_directory.join("zvec").exists()
        {
            return Err(DeveloperBundleError::GemmaIndexIdentityMismatch);
        }
        std::fs::write(marker, space)?;
    }
    Ok(())
}

/// Fixed vector width for the non-production developer embedder.
pub const DEVELOPMENT_EMBEDDING_DIMENSIONS: usize = 384;
/// Fixed maximum number of Unicode word tokens accepted per input.
pub const DEVELOPMENT_MAX_INPUT_TOKENS: usize = 8_192;
/// Fixed maximum UTF-8 byte length accepted per input.
pub const DEVELOPMENT_MAX_INPUT_BYTES: usize = 256 * 1024;

const DEVELOPMENT_MODEL_ID: &str = crate::corpus_themes::TOKEN_HASHING_MODEL_ID;
const DEVELOPMENT_MODEL_REVISION: &str = "sha256-token-hashing-v1";
const DEVELOPMENT_TOKENIZER: &str = "unicode-words-v1";
const MAX_TOKEN_BYTES: usize = 64;

/// Returns the exact production pipeline identity compiled into this worker.
#[must_use]
pub fn production_pipeline_identity() -> ProductionPipelineIdentity {
    let identity = fm_semantic_components::production_pipeline_identity();
    debug_assert_eq!(identity.index_schema_version(), ZVEC_SCHEMA_VERSION);
    debug_assert_eq!(identity.converter(), DEFAULT_CONVERTER_PIPELINE_VERSION);
    debug_assert_eq!(identity.chunker(), STRUCTURAL_CHUNKER_VERSION.to_string());
    identity
}
const PROJECTIONS_PER_TOKEN: usize = 8;

/// Returns the immutable identity of the non-production developer embedder.
#[must_use]
pub fn development_embedding_identity() -> EmbeddingModelIdentity {
    EmbeddingModelIdentity {
        model_id: DEVELOPMENT_MODEL_ID.into(),
        model_revision: DEVELOPMENT_MODEL_REVISION.into(),
        tokenizer: DEVELOPMENT_TOKENIZER.into(),
        dimensions: DEVELOPMENT_EMBEDDING_DIMENSIONS,
        max_input_tokens: DEVELOPMENT_MAX_INPUT_TOKENS,
    }
}

struct DevelopmentEmbeddingLoader;

impl CpuEmbeddingLoader for DevelopmentEmbeddingLoader {
    fn load(
        &self,
        package: &CuratedModelPackage,
    ) -> Result<Box<dyn CpuEmbeddingBackend>, EmbeddingError> {
        if package.identity != development_embedding_identity() {
            return Err(EmbeddingError::ModelIdentityMismatch);
        }
        Ok(Box::new(DevelopmentEmbeddingBackend {
            identity: development_embedding_identity(),
        }))
    }
}

struct DevelopmentEmbeddingBackend {
    identity: EmbeddingModelIdentity,
}

impl CpuEmbeddingBackend for DevelopmentEmbeddingBackend {
    fn identity(&self) -> &EmbeddingModelIdentity {
        &self.identity
    }

    fn token_count(&self, input: &str) -> Result<usize, EmbeddingError> {
        validate_input_size(input)?;
        Ok(unicode_tokens(input, None)?.0)
    }

    fn embed_batch(
        &self,
        inputs: &[&str],
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        let mut vectors = Vec::with_capacity(inputs.len());
        for input in inputs {
            if cancellation.is_cancelled() {
                return Err(EmbeddingError::Cancelled);
            }
            validate_input_size(input)?;
            let (token_count, terms) = unicode_tokens(input, Some(cancellation))?;
            if token_count > DEVELOPMENT_MAX_INPUT_TOKENS {
                return Err(EmbeddingError::Backend(format!(
                    "non-production developer input exceeds {DEVELOPMENT_MAX_INPUT_TOKENS} tokens"
                )));
            }
            vectors.push(project_terms(&terms, cancellation)?);
        }
        Ok(vectors)
    }
}

fn validate_input_size(input: &str) -> Result<(), EmbeddingError> {
    if input.len() > DEVELOPMENT_MAX_INPUT_BYTES {
        return Err(EmbeddingError::Backend(format!(
            "non-production developer input exceeds {DEVELOPMENT_MAX_INPUT_BYTES} bytes"
        )));
    }
    Ok(())
}

fn unicode_tokens(
    input: &str,
    cancellation: Option<&CancellationToken>,
) -> Result<(usize, BTreeMap<Vec<u8>, u32>), EmbeddingError> {
    let mut terms = BTreeMap::<Vec<u8>, u32>::new();
    let mut token = Vec::with_capacity(MAX_TOKEN_BYTES);
    let mut count = 0_usize;
    let finish_token =
        |token: &mut Vec<u8>, terms: &mut BTreeMap<Vec<u8>, u32>, count: &mut usize| {
            if !token.is_empty() {
                *count += 1;
                *terms.entry(std::mem::take(token)).or_default() += 1;
            }
        };

    for (index, character) in input.chars().enumerate() {
        if index % 256 == 0 && cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(EmbeddingError::Cancelled);
        }
        if character.is_alphanumeric() {
            for lowercase in character.to_lowercase() {
                let mut encoded = [0_u8; 4];
                let bytes = lowercase.encode_utf8(&mut encoded).as_bytes();
                if token.len() + bytes.len() <= MAX_TOKEN_BYTES {
                    token.extend_from_slice(bytes);
                }
            }
        } else {
            finish_token(&mut token, &mut terms, &mut count);
        }
    }
    finish_token(&mut token, &mut terms, &mut count);
    if terms.is_empty() {
        terms.insert(b"<no-unicode-words>".to_vec(), 1);
    }
    Ok((count, terms))
}

fn project_terms(
    terms: &BTreeMap<Vec<u8>, u32>,
    cancellation: &CancellationToken,
) -> Result<Vec<f32>, EmbeddingError> {
    let mut vector = vec![0.0_f32; DEVELOPMENT_EMBEDDING_DIMENSIONS];
    for (term, count) in terms {
        if cancellation.is_cancelled() {
            return Err(EmbeddingError::Cancelled);
        }
        let mut hasher = Sha256::new();
        hasher.update(b"procyon-non-production-developer-embedding-v1\0");
        hasher.update(term);
        let digest = hasher.finalize();
        let weight = 1.0 + (*count as f32).ln();
        for projection in 0..PROJECTIONS_PER_TOKEN {
            let offset = projection * 4;
            let index = usize::from(u16::from_le_bytes([digest[offset], digest[offset + 1]]))
                % DEVELOPMENT_EMBEDDING_DIMENSIONS;
            let sign = if digest[offset + 2] & 1 == 0 {
                1.0
            } else {
                -1.0
            };
            vector[index] += sign * weight;
        }
    }
    if vector.iter().all(|value| *value == 0.0) {
        vector[0] = 1.0;
    }
    Ok(vector)
}

fn developer_manifest(identity: &EmbeddingModelIdentity) -> LibraryIndexManifest {
    LibraryIndexManifest {
        zvec_schema_version: ZVEC_SCHEMA_VERSION,
        dimensions: identity.dimensions,
        distance_metric: DistanceMetric::Cosine,
        model_revision: identity.model_revision.clone(),
        tokenizer: identity.tokenizer.clone(),
        embedding_preprocessing: EMBEDDING_PREPROCESSING_VERSION.into(),
        converter_version: DEFAULT_CONVERTER_PIPELINE_VERSION.into(),
        chunker_version: STRUCTURAL_CHUNKER_VERSION.to_string(),
        normalization: VectorNormalization::L2,
    }
}

/// The model the host installed, activated, and handed to this worker.
struct DeveloperModel {
    identity: EmbeddingModelIdentity,
    query_prefix: String,
    passage_prefix: String,
    loader: Box<dyn CpuEmbeddingLoader>,
    package_directory: PathBuf,
    description: String,
    #[cfg(feature = "gemma-native")]
    gemma: Option<(Arc<GemmaNativeEncoder>, GemmaMedia)>,
}

impl DeveloperModel {
    /// Resolves the deterministic fixture, or the installed pack the host
    /// selected. The pack path is always host-owned and never client supplied.
    fn resolve(
        model_pack: Option<&Path>,
        fixture_directory: &Path,
    ) -> Result<Self, DeveloperBundleError> {
        let Some(model_pack) = model_pack else {
            std::fs::create_dir_all(fixture_directory)?;
            return Ok(Self {
                identity: development_embedding_identity(),
                query_prefix: String::new(),
                passage_prefix: String::new(),
                loader: Box::new(DevelopmentEmbeddingLoader),
                package_directory: fixture_directory.to_owned(),
                description: "deterministic token-hashing fixture".to_owned(),
                #[cfg(feature = "gemma-native")]
                gemma: None,
            });
        };
        if !model_pack.is_absolute() {
            return Err(DeveloperBundleError::RelativeModelPack);
        }
        Self::resolve_pack(model_pack, false)
    }

    fn resolve_managed(model_pack: &Path) -> Result<Self, DeveloperBundleError> {
        Self::resolve_pack(model_pack, true)
    }

    fn resolve_pack(
        model_pack: &Path,
        expected_production: bool,
    ) -> Result<Self, DeveloperBundleError> {
        if !model_pack.is_absolute() {
            return Err(DeveloperBundleError::RelativeModelPack);
        }
        let pack = ModelPack::open(model_pack)?;
        if pack.index().production != expected_production {
            return Err(if expected_production {
                DeveloperBundleError::DevelopmentModelPack
            } else {
                DeveloperBundleError::ProductionModelPack
            });
        }
        let identity = EmbeddingModelIdentity {
            model_id: pack.index().model_id.clone(),
            model_revision: pack.index().model_revision.clone(),
            tokenizer: pack.index().tokenizer.clone(),
            dimensions: usize::try_from(pack.index().dimensions)
                .map_err(|_| DeveloperBundleError::UnusableModelPack)?,
            max_input_tokens: usize::try_from(pack.index().max_input_tokens)
                .map_err(|_| DeveloperBundleError::UnusableModelPack)?,
        };
        let package_directory = model_pack
            .parent()
            .ok_or(DeveloperBundleError::UnusableModelPack)?
            .to_owned();
        let query_prefix = pack.index().query_prefix.clone();
        let passage_prefix = pack.index().passage_prefix.clone();
        let description = format!(
            "{} ({})",
            pack.index().source,
            match pack.index().kind {
                ModelPackKind::DeterministicTokenHashing => "deterministic token hashing",
                ModelPackKind::OnnxTransformerMeanPool => "ONNX transformer, mean pooled",
            }
        );
        let loader: Box<dyn CpuEmbeddingLoader> = match pack.index().kind {
            ModelPackKind::DeterministicTokenHashing => {
                if identity != development_embedding_identity() {
                    return Err(DeveloperBundleError::Embedding(
                        EmbeddingError::ModelIdentityMismatch,
                    ));
                }
                Box::new(DevelopmentEmbeddingLoader)
            }
            ModelPackKind::OnnxTransformerMeanPool => Box::new(OnnxPackLoader { pack }),
        };
        Ok(Self {
            identity,
            query_prefix,
            passage_prefix,
            loader,
            package_directory,
            description,
            #[cfg(feature = "gemma-native")]
            gemma: None,
        })
    }

    #[cfg(feature = "gemma-native")]
    fn resolve_gemma(
        files: &GemmaNativeFiles,
        dimensions: usize,
        media: GemmaMedia,
        selection: GemmaBackendSelection,
    ) -> Result<Self, DeveloperBundleError> {
        #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
        let metal_available = selection == GemmaBackendSelection::Automatic
            && lattice_inference::forward::metal_gemm::is_available();
        #[cfg(not(all(target_os = "macos", feature = "gemma-metal")))]
        let metal_available = false;
        Self::resolve_gemma_with_device(files, dimensions, media, selection, metal_available)
    }

    #[cfg(feature = "gemma-native")]
    fn resolve_gemma_with_device(
        files: &GemmaNativeFiles,
        dimensions: usize,
        media: GemmaMedia,
        selection: GemmaBackendSelection,
        metal_available: bool,
    ) -> Result<Self, DeveloperBundleError> {
        for path in [
            &files.weights,
            &files.tokenizer,
            &files.config,
            &files.visual_processor,
            &files.audio_processor,
        ] {
            if !path.is_absolute()
                || !std::fs::symlink_metadata(path)
                    .is_ok_and(|metadata| metadata.file_type().is_file())
            {
                return Err(DeveloperBundleError::InvalidGemmaFile(path.clone()));
            }
        }
        let mut description = "google/embeddinggemma-2 (native CPU)".to_owned();
        #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
        let encoder = if selection == GemmaBackendSelection::ForcedCpu {
            description.push(' ');
            description.push_str(GEMMA_FORCED_CPU_STATUS);
            GemmaNativeEncoder::open_files(files, dimensions, media)
        } else if selection == GemmaBackendSelection::DevelopmentCpuBaseline {
            description.push_str(" [development CPU baseline]");
            GemmaNativeEncoder::open_files(files, dimensions, media)
        } else if !metal_available {
            description.push_str(" [Metal unavailable; CPU fallback]");
            GemmaNativeEncoder::open_files(files, dimensions, media)
        } else {
            match GemmaNativeEncoder::open_metal_files(files, dimensions, media) {
                Ok(encoder) => {
                    description = "google/embeddinggemma-2 (FP32 Metal)".to_owned();
                    Ok(encoder)
                }
                Err(crate::gemma_native::GemmaNativeError::MetalUnavailable) => {
                    description.push_str(" [Metal unavailable; CPU fallback]");
                    GemmaNativeEncoder::open_files(files, dimensions, media)
                }
                Err(error) => Err(error),
            }
        };
        #[cfg(not(all(target_os = "macos", feature = "gemma-metal")))]
        let encoder = {
            if selection == GemmaBackendSelection::ForcedCpu {
                description.push(' ');
                description.push_str(GEMMA_FORCED_CPU_STATUS);
            }
            eprintln!(
                "Procyon Gemma backend: Metal is not compiled for this worker/target; using CPU"
            );
            let _ = metal_available;
            GemmaNativeEncoder::open_files(files, dimensions, media)
        };
        let encoder =
            Arc::new(encoder.map_err(|error| DeveloperBundleError::Gemma(error.to_string()))?);
        let identity =
            GemmaTextEmbeddingProvider::new(Arc::clone(&encoder), GemmaTextTask::Document)
                .identity()
                .clone();
        Ok(Self {
            identity,
            query_prefix: String::new(),
            passage_prefix: String::new(),
            loader: Box::new(DevelopmentEmbeddingLoader),
            package_directory: files
                .weights
                .parent()
                .ok_or_else(|| DeveloperBundleError::InvalidGemmaFile(files.weights.clone()))?
                .to_owned(),
            description,
            gemma: Some((encoder, media)),
        })
    }

    /// Returns the per-model index directory beneath the host data root.
    fn index_directory(&self, data_directory: &Path) -> PathBuf {
        let mut hasher = Sha256::new();
        hasher.update(self.identity.model_id.as_bytes());
        hasher.update(b"\0");
        hasher.update(self.identity.model_revision.as_bytes());
        #[cfg(feature = "gemma-native")]
        if self.gemma.is_some() {
            hasher.update(b"\0");
            hasher.update(gemma_embedding_space(self.identity.dimensions).as_bytes());
        }
        let digest = hasher.finalize();
        let slug = self
            .identity
            .model_id
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || character == '.' || character == '-' {
                    character.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .take(48)
            .collect::<String>();
        #[cfg(feature = "gemma-native")]
        let slug = if self.gemma.is_some() {
            format!("{slug}-d{}", self.identity.dimensions)
        } else {
            slug
        };
        data_directory.join("indexes").join(format!(
            "{slug}-{:016x}",
            u64::from_be_bytes(digest[..8].try_into().unwrap_or([0; 8]))
        ))
    }

    #[cfg(feature = "gemma-native")]
    fn migrate_gemma_index(
        data_directory: &Path,
        model: &DeveloperModel,
        destination: &Path,
    ) -> Result<(), DeveloperBundleError> {
        if destination.exists() {
            return Ok(());
        }
        if model.gemma.is_none() {
            return Ok(());
        }
        // Only a directory carrying its own exact legacy marker is eligible.
        // Never silently select one among several previously initialized indexes.
        let mut source = None;
        for flags in 0..8 {
            let media = GemmaMedia {
                images: flags & 1 != 0,
                audio: flags & 2 != 0,
                video: flags & 4 != 0,
            };
            let space = legacy_gemma_embedding_space(model.identity.dimensions, media);
            let mut hasher = Sha256::new();
            hasher.update(model.identity.model_id.as_bytes());
            hasher.update(b"\0");
            hasher.update(model.identity.model_revision.as_bytes());
            hasher.update(b"\0");
            hasher.update(space.as_bytes());
            let digest = hasher.finalize();
            let slug = model
                .identity
                .model_id
                .chars()
                .map(|character| {
                    if character.is_ascii_alphanumeric() || character == '.' || character == '-' {
                        character.to_ascii_lowercase()
                    } else {
                        '-'
                    }
                })
                .take(48)
                .collect::<String>();
            let legacy = data_directory.join("indexes").join(format!(
                "{slug}-d{}-i{}-a{}-v{}-{:016x}",
                model.identity.dimensions,
                u8::from(media.images),
                u8::from(media.audio),
                u8::from(media.video),
                u64::from_be_bytes(digest[..8].try_into().unwrap_or([0; 8])),
            ));
            if !legacy.exists() {
                continue;
            }
            if std::fs::read_to_string(legacy.join("embedding-space"))
                .ok()
                .as_deref()
                != Some(space.as_str())
            {
                return Err(DeveloperBundleError::GemmaIndexIdentityMismatch);
            }
            if source.replace((legacy, media)).is_some() {
                return Err(DeveloperBundleError::GemmaIndexIdentityMismatch);
            }
        }
        if let Some((legacy, _)) = source {
            std::fs::rename(legacy, destination)?;
            // The vector space is independent of current permissions; a removed
            // permission must not force an index reset.
            std::fs::write(
                destination.join("embedding-space"),
                gemma_embedding_space(model.identity.dimensions),
            )?;
        }
        Ok(())
    }
}

/// Name of the durable record of why an index was discarded or rebuilt.
const INDEX_RESET_LOG_NAME: &str = "index-reset.log";

/// Records why this worker is discarding or rebuilding an index, on stderr and durably in
/// `index-reset.log` beside the model indexes, so a re-index can be explained afterwards.
fn record_index_reset(data_directory: &Path, reason: &str) {
    eprintln!("Procyon semantic worker: {reason}");
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let line = format!("{seconds} {reason}\n");
    let appended = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(data_directory.join(INDEX_RESET_LOG_NAME))
        .and_then(|mut file| io::Write::write_all(&mut file, line.as_bytes()));
    if let Err(error) = appended {
        eprintln!("Procyon semantic worker: could not write {INDEX_RESET_LOG_NAME}: {error}");
    }
}

/// Moves a pre-model-scoped developer index out of the way exactly once.
///
/// Task 0190 kept one `catalog.sqlite`/`zvec` pair directly beneath the data
/// root, implicitly owned by the only model that existed then. Those contents
/// belong to a different embedding space than any model selected now, so they
/// are retired to a clearly named sibling rather than silently reused or
/// deleted: a developer can inspect or remove them, and no query answers from
/// them by accident.
fn retire_superseded_flat_layout(data_directory: &Path) -> Result<(), DeveloperBundleError> {
    let catalog = data_directory.join("catalog.sqlite");
    let index = data_directory.join("zvec");
    if !catalog.exists() && !index.exists() {
        return Ok(());
    }
    let retired = data_directory.join("superseded-flat-index");
    std::fs::create_dir_all(&retired)?;
    for entry in std::fs::read_dir(data_directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == "zvec" || name.starts_with("catalog.sqlite") {
            std::fs::rename(entry.path(), retired.join(entry.file_name()))?;
        }
    }
    eprintln!(
        "Procyon semantic developer bundle: retired the pre-model-scoped index to {}; \
it belongs to a superseded embedding space and is no longer queried",
        retired.display()
    );
    Ok(())
}

/// Selects the active model's index and clears stale incompatible contents.
///
/// The durable marker lives beside all model-scoped indexes. A normal worker
/// restart for the same model and converter pipeline preserves its index,
/// while switching either identity removes that target model's previous index
/// before it can answer queries. If the host exits after activation but before
/// launching a worker, the old marker remains and the next launch still
/// performs the reset.
fn prepare_active_model_index(
    data_directory: &Path,
    model: &DeveloperModel,
) -> Result<PathBuf, DeveloperBundleError> {
    const MARKER_NAME: &str = "active-model-index";
    const PENDING_MARKER_NAME: &str = "active-model-index.pending";
    const REINDEX_PENDING_NAME: &str = "model-reindex-pending";
    const REINDEX_RESET_NAME: &str = "model-reindex-reset";
    const REINDEX_RESET_PENDING_NAME: &str = "model-reindex-reset.pending";

    let model_directory = model.index_directory(data_directory);
    #[cfg(feature = "gemma-native")]
    if model.gemma.is_some() {
        // Gemma has a separate dimension-specific space. Do not touch
        // E5's activation marker or clear E5's existing index on a switch.
        let existed = model_directory.exists();
        DeveloperModel::migrate_gemma_index(data_directory, model, &model_directory)?;
        if !existed {
            record_index_reset(
                data_directory,
                &format!(
                    "no index exists for model {} revision {} ({} dimensions) at {}; starting \
empty, or adopting a legacy index when one matched",
                    model.identity.model_id,
                    model.identity.model_revision,
                    model.identity.dimensions,
                    model_directory.display()
                ),
            );
        }
        return Ok(model_directory);
    }
    let identity = format!(
        "{}\n{}\n{}\n{}\n",
        model.identity.model_id,
        model.identity.model_revision,
        DEFAULT_CONVERTER_PIPELINE_VERSION,
        EMBEDDING_PREPROCESSING_VERSION,
    );
    let marker = data_directory.join(MARKER_NAME);
    let reindex_pending = std::fs::read(data_directory.join(REINDEX_PENDING_NAME)).ok();
    let reindex_reset = data_directory.join(REINDEX_RESET_NAME);
    let reset_required = reindex_pending.as_ref().is_some_and(|pending| {
        std::fs::read(&reindex_reset)
            .map(|reset| reset != *pending)
            .unwrap_or(true)
    });
    let changed = reset_required
        || std::fs::read(&marker)
            .map(|current| current != identity.as_bytes())
            .unwrap_or(true);
    if !changed {
        return Ok(model_directory);
    }

    let previous = std::fs::read_to_string(&marker).ok();
    let why = if reset_required {
        "a model change asked for a clean reindex".to_owned()
    } else {
        match &previous {
            None => "no active-model marker (first run of this model index)".to_owned(),
            Some(previous) => format!(
                "model/pipeline identity changed from {:?} to {:?}",
                previous.replace('\n', " | "),
                identity.replace('\n', " | ")
            ),
        }
    };
    record_index_reset(
        data_directory,
        &format!("clearing index {} because {why}", model_directory.display()),
    );
    if model_directory.exists() {
        std::fs::remove_dir_all(&model_directory)?;
    }
    let pending = data_directory.join(PENDING_MARKER_NAME);
    std::fs::write(&pending, identity)?;
    if marker.exists() {
        std::fs::remove_file(&marker)?;
    }
    std::fs::rename(pending, marker)?;
    if let Some(reindex_generation) = reindex_pending {
        let reset_pending = data_directory.join(REINDEX_RESET_PENDING_NAME);
        std::fs::write(&reset_pending, reindex_generation)?;
        std::fs::rename(reset_pending, reindex_reset)?;
    }
    eprintln!("Procyon semantic developer bundle: prepared a clean index for the activated model");
    Ok(model_directory)
}

/// Manifest fields describing how source bytes become embedded records.
///
/// They change with the shipped worker, not with the user's model choice. A
/// mismatch on these alone means the active model's derived records are stale
/// but its embedding space is unchanged, so they can be rebuilt from sources.
const REBUILDABLE_PIPELINE_FIELDS: [&str; 3] = [
    "embedding_preprocessing",
    "converter_version",
    "chunker_version",
];

/// Discards the active model's index when only its source pipeline is stale.
///
/// A worker upgrade that changes conversion, chunking, or embedding
/// preprocessing leaves records that no longer match what this worker would
/// produce for the same bytes. Those records are derived from host-owned
/// sources and must not be mixed with fresh ones, so the whole model-scoped
/// directory is retired before anything opens it; the host's normal enrolled
/// root reconciliation then repopulates it. Consent and enrolment state live
/// in the host and are untouched.
///
/// Only this model's directory is considered, and a difference in any
/// embedding-space field (model revision, tokenizer, dimensions, distance, or
/// normalization) is never treated as rebuildable: that still fails closed
/// later with a migration requirement. The retirement is a single rename
/// followed by removal of the renamed directory, so an interruption at any
/// point leaves either the untouched index or a leftover that the next launch
/// finishes removing.
fn discard_superseded_pipeline_index(
    data_directory: &Path,
    model_directory: &Path,
    expected: &LibraryIndexManifest,
) -> Result<bool, DeveloperBundleError> {
    let mut retired_name = model_directory
        .file_name()
        .ok_or_else(|| DeveloperBundleError::InvalidDataDirectory(model_directory.to_owned()))?
        .to_owned();
    retired_name.push(".superseded-pipeline");
    let retired = model_directory.with_file_name(retired_name);
    if retired.exists() {
        std::fs::remove_dir_all(&retired)?;
    }
    let catalog_path = model_directory.join("catalog.sqlite");
    if !catalog_path.is_file() {
        return Ok(false);
    }
    let catalog = SemanticCatalog::open(&catalog_path)?;
    let differing = catalog
        .registered_manifest_incompatibilities(expected)?
        .into_iter()
        .filter(|field| *field != "zvec_schema_version")
        .collect::<Vec<_>>();
    if differing.is_empty()
        || differing
            .iter()
            .any(|field| !REBUILDABLE_PIPELINE_FIELDS.contains(field))
    {
        return Ok(false);
    }
    let stored = catalog
        .registered_manifests()?
        .into_iter()
        .map(|manifest| {
            format!(
                "stored converter={} chunker={} preprocessing={}",
                manifest.converter_version,
                manifest.chunker_version,
                manifest.embedding_preprocessing
            )
        })
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join("; ");
    drop(catalog);
    std::fs::rename(model_directory, &retired)?;
    std::fs::remove_dir_all(&retired)?;
    record_index_reset(
        data_directory,
        &format!(
            "discarded the index built by a superseded pipeline (differs in: {}); {stored}; \
this worker expects converter={} chunker={} preprocessing={}; enrolled folders will be reindexed",
            differing.join(", "),
            expected.converter_version,
            expected.chunker_version,
            expected.embedding_preprocessing
        ),
    );
    Ok(true)
}

struct OnnxPackLoader {
    pack: ModelPack,
}

impl CpuEmbeddingLoader for OnnxPackLoader {
    fn load(
        &self,
        package: &CuratedModelPackage,
    ) -> Result<Box<dyn CpuEmbeddingBackend>, EmbeddingError> {
        Ok(Box::new(OnnxEmbeddingBackend::load(
            &self.pack,
            package.identity.clone(),
        )?))
    }
}

/// Case-folds input and applies the model's asymmetric role prefix before embedding.
///
/// Instruction-tuned retrieval models such as E5 expect queries and indexed
/// passages to be marked differently. The prefix is data owned by the installed
/// model pack. Original source text remains unchanged in the semantic catalog.
struct RolePrefixedEmbedder {
    inner: Arc<LocalEmbeddingRuntime>,
    prefix: String,
}

impl RolePrefixedEmbedder {
    fn wrap(inner: &Arc<LocalEmbeddingRuntime>, prefix: &str) -> Arc<dyn EmbeddingProvider> {
        Arc::new(Self {
            inner: Arc::clone(inner),
            prefix: prefix.to_owned(),
        })
    }
}

impl EmbeddingProvider for RolePrefixedEmbedder {
    fn identity(&self) -> &EmbeddingModelIdentity {
        self.inner.identity()
    }

    fn embed(
        &self,
        inputs: &[String],
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        let prefixed = inputs
            .iter()
            .map(|input| prepared_embedding_input(&self.prefix, input))
            .collect::<Vec<_>>();
        self.inner.embed(&prefixed, cancellation)
    }
}

fn prepared_embedding_input(prefix: &str, input: &str) -> String {
    format!("{prefix}{}", case_fold_embedding_input(input))
}

struct DeveloperResources {
    data_directory: PathBuf,
}

impl ResourceProbe for DeveloperResources {
    fn state(&self) -> ResourceState {
        ResourceState {
            available_disk_bytes: fs2::available_space(&self.data_directory).unwrap_or(0),
            on_battery: false,
            battery_percent: None,
            thermal_pressure: false,
        }
    }
}

struct DiscardDeveloperEvents;

impl IngestionEventSink for DiscardDeveloperEvents {
    fn publish(&self, _event: IngestionProgress) {}
}

struct DeveloperWorker {
    catalog: SemanticCatalog,
    passages: Arc<dyn EmbeddingProvider>,
    queries: Arc<dyn EmbeddingProvider>,
    #[cfg(feature = "gemma-native")]
    gemma_question: Option<Arc<dyn EmbeddingProvider>>,
    #[cfg(feature = "gemma-native")]
    gemma_code: Option<Arc<dyn EmbeddingProvider>>,
    index: Arc<ZvecStorage>,
    /// Photo vectors (task 0425) and caption text vectors (task 0426); image embedding needs a
    /// Gemma library with images enabled.
    photos: Option<Arc<crate::photo_vectors::PhotoVectorService>>,
    manifest: LibraryIndexManifest,
    identity: EmbeddingModelIdentity,
    data_directory: PathBuf,
    /// The active model's index directory (catalogue, Zvec collections, faces).
    model_directory: PathBuf,
    description: String,
    ocr: OcrConfigSource,
}

/// How this worker resolves optional OCRmyPDF configuration.
///
/// The two shapes are deliberately isolated so a production managed worker
/// can never fall back to an environment override: it uses only the canonical
/// executable path the trusted host discovered and passed as a fixed CLI
/// argument. The developer bundle keeps its explicit environment opt-in.
enum OcrConfigSource {
    /// Development-only environment opt-in (`PROCYON_SEMANTIC_OCRMYPDF`).
    DeveloperEnvironment,
    /// Managed production: the host-discovered executable, or none.
    ManagedExecutable(Option<PathBuf>),
}

impl OcrConfigSource {
    fn configuration(&self) -> Option<OcrMyPdfConfiguration> {
        match self {
            // Developer bundles are rejected by release builds, so reading the
            // environment here never affects a production worker.
            Self::DeveloperEnvironment => {
                OcrMyPdfConfiguration::from_environment().map(retention_from_host_environment)
            }
            // Defense in depth: the host already validated the path, but the
            // worker still accepts only an absolute regular file and never
            // consults the environment in this managed mode.
            Self::ManagedExecutable(executable) => executable
                .as_deref()
                .filter(|path| path.is_absolute() && path.is_file())
                .map(OcrMyPdfConfiguration::new)
                .map(retention_from_host_environment),
        }
    }
}

/// The trusted host launches the worker with the retention directory only
/// while the user has opted in to replacing originals; the worker merely
/// writes OCR output there and never touches the user's files.
fn retention_from_host_environment(configuration: OcrMyPdfConfiguration) -> OcrMyPdfConfiguration {
    configuration.with_retention_from_environment()
}

impl DeveloperWorker {
    fn open(
        data_directory: &Path,
        model_pack: Option<&Path>,
    ) -> Result<Self, DeveloperBundleError> {
        Self::open_with_ocr(data_directory, model_pack, None)
    }

    fn open_with_ocr(
        data_directory: &Path,
        model_pack: Option<&Path>,
        ocrmypdf_executable: Option<&Path>,
    ) -> Result<Self, DeveloperBundleError> {
        if !data_directory.is_absolute() {
            return Err(DeveloperBundleError::RelativeDataDirectory);
        }
        std::fs::create_dir_all(data_directory)?;
        if !data_directory.is_dir() {
            return Err(DeveloperBundleError::InvalidDataDirectory(
                data_directory.to_owned(),
            ));
        }

        let model =
            DeveloperModel::resolve(model_pack, &data_directory.join("development-embedder"))?;
        let ocr = ocrmypdf_executable.map_or(OcrConfigSource::DeveloperEnvironment, |path| {
            OcrConfigSource::ManagedExecutable(Some(path.to_owned()))
        });
        Self::open_with_model(data_directory, model, ocr)
    }

    fn open_with_model(
        data_directory: &Path,
        model: DeveloperModel,
        ocr: OcrConfigSource,
    ) -> Result<Self, DeveloperBundleError> {
        #[cfg(feature = "gemma-native")]
        let gemma = model.gemma.as_ref();
        let (passages, queries): (Arc<dyn EmbeddingProvider>, Arc<dyn EmbeddingProvider>) = {
            #[cfg(feature = "gemma-native")]
            if let Some((encoder, _)) = gemma {
                (
                    Arc::new(GemmaTextEmbeddingProvider::new(
                        Arc::clone(encoder),
                        GemmaTextTask::Document,
                    )),
                    Arc::new(GemmaTextEmbeddingProvider::new(
                        Arc::clone(encoder),
                        GemmaTextTask::Search,
                    )),
                )
            } else {
                let package = CuratedModelPackage {
                    identity: model.identity.clone(),
                    directory: model.package_directory.clone(),
                };
                let embedder = Arc::new(LocalEmbeddingRuntime::load(
                    &package,
                    model.loader.as_ref(),
                    EmbeddingResourceProfile::Fast,
                    VectorNormalization::L2,
                )?);
                (
                    RolePrefixedEmbedder::wrap(&embedder, &model.passage_prefix),
                    RolePrefixedEmbedder::wrap(&embedder, &model.query_prefix),
                )
            }
            #[cfg(not(feature = "gemma-native"))]
            {
                let package = CuratedModelPackage {
                    identity: model.identity.clone(),
                    directory: model.package_directory.clone(),
                };
                let embedder = Arc::new(LocalEmbeddingRuntime::load(
                    &package,
                    model.loader.as_ref(),
                    EmbeddingResourceProfile::Fast,
                    VectorNormalization::L2,
                )?);
                (
                    RolePrefixedEmbedder::wrap(&embedder, &model.passage_prefix),
                    RolePrefixedEmbedder::wrap(&embedder, &model.query_prefix),
                )
            }
        };

        #[cfg(feature = "gemma-native")]
        let gemma_question = gemma.map(|(encoder, _)| {
            Arc::new(GemmaTextEmbeddingProvider::new(
                Arc::clone(encoder),
                GemmaTextTask::Question,
            )) as Arc<dyn EmbeddingProvider>
        });
        #[cfg(feature = "gemma-native")]
        let gemma_code = gemma.map(|(encoder, _)| {
            Arc::new(GemmaTextEmbeddingProvider::new(
                Arc::clone(encoder),
                GemmaTextTask::Code,
            )) as Arc<dyn EmbeddingProvider>
        });
        retire_superseded_flat_layout(data_directory)?;
        // Each model owns its own catalog and vector index: an index built for
        // one embedding space is meaningless in another, so switching profiles
        // must start a new index rather than corrupt or reject the old one.
        let model_directory = prepare_active_model_index(data_directory, &model)?;
        let manifest = developer_manifest(&model.identity);
        #[cfg(feature = "gemma-native")]
        let manifest = if gemma.is_some() {
            LibraryIndexManifest {
                embedding_preprocessing: GEMMA_PREPROCESSING_VERSION.into(),
                ..manifest
            }
        } else {
            manifest
        };
        discard_superseded_pipeline_index(data_directory, &model_directory, &manifest)?;
        std::fs::create_dir_all(&model_directory)?;
        #[cfg(feature = "gemma-native")]
        if let Some((_, media)) = gemma {
            prepare_gemma_index_marker(&model_directory, model.identity.dimensions, *media)?;
        }
        let catalog = SemanticCatalog::open(model_directory.join("catalog.sqlite"))?;
        let index_directory = model_directory.join("zvec");
        let index = if ZvecStorage::migration_pending(&index_directory) {
            record_index_reset(
                data_directory,
                "rebuilding the vector index from the catalog (schema migration pending); no \
documents are re-embedded",
            );
            rebuild_derived_index(&catalog, &index_directory, model.identity.dimensions)?;
            catalog.complete_zvec_schema_migration(&manifest)?;
            ZvecStorage::open(&index_directory, model.identity.dimensions, false)?
        } else if index_directory.exists() {
            match ZvecStorage::open(&index_directory, model.identity.dimensions, false) {
                Ok(index) => {
                    catalog.complete_zvec_schema_migration(&manifest)?;
                    index
                }
                Err(ZvecStorageError::SchemaMismatch) => {
                    record_index_reset(
                        data_directory,
                        "rebuilding the vector index from the catalog (schema mismatch); no \
documents are re-embedded",
                    );
                    rebuild_derived_index(&catalog, &index_directory, model.identity.dimensions)?;
                    catalog.complete_zvec_schema_migration(&manifest)?;
                    ZvecStorage::open(&index_directory, model.identity.dimensions, false)?
                }
                Err(error) => return Err(error.into()),
            }
        } else {
            rebuild_derived_index(&catalog, &index_directory, model.identity.dimensions)?;
            catalog.complete_zvec_schema_migration(&manifest)?;
            ZvecStorage::open(&index_directory, model.identity.dimensions, false)?
        };
        catalog.validate_registered_library_manifests(&manifest)?;
        #[cfg(feature = "gemma-native")]
        if let Some((_, media)) = gemma {
            let pending = catalog.revoke_gemma_media(media.images, media.audio, media.video)?;
            if !pending.is_empty() {
                index.delete(&pending.iter().map(String::as_str).collect::<Vec<_>>())?;
                catalog.finish_gemma_media_cleanup(&pending)?;
            }
        }
        #[cfg(feature = "gemma-native")]
        let images_enabled = matches!(gemma, Some((_, media)) if media.images);
        #[cfg(not(feature = "gemma-native"))]
        let images_enabled = false;
        // Caption text vectors work on every library; image vectors need Gemma with images.
        let photos = Some(Arc::new(crate::photo_vectors::PhotoVectorService::new(
            Arc::new(crate::photo_vectors::PhotoVectorStore::open(
                catalog.clone(),
                &crate::photo_vectors::photo_collection_directory(&model_directory),
                model.identity.dimensions,
            )?),
            Arc::clone(&passages),
            Arc::clone(&queries),
            images_enabled,
        )));
        Ok(Self {
            catalog,
            passages,
            queries,
            photos,
            #[cfg(feature = "gemma-native")]
            gemma_question,
            #[cfg(feature = "gemma-native")]
            gemma_code,
            index: Arc::new(index),
            manifest,
            identity: model.identity,
            data_directory: data_directory.to_owned(),
            model_directory,
            description: model.description,
            ocr,
        })
    }

    fn open_managed(
        data_directory: &Path,
        model: &ManagedModel,
        ocrmypdf_executable: Option<&Path>,
        selection: GemmaBackendSelection,
    ) -> Result<Self, DeveloperBundleError> {
        if !data_directory.is_absolute() {
            return Err(DeveloperBundleError::RelativeDataDirectory);
        }
        std::fs::create_dir_all(data_directory)?;
        if !data_directory.is_dir() {
            return Err(DeveloperBundleError::InvalidDataDirectory(
                data_directory.to_owned(),
            ));
        }
        let model = match model {
            ManagedModel::Pack(path) => {
                if selection != GemmaBackendSelection::Automatic {
                    return Err(DeveloperBundleError::CpuSelection(
                        "CPU image override requires a Gemma model".to_owned(),
                    ));
                }
                DeveloperModel::resolve_managed(path)?
            }
            #[cfg(feature = "gemma-native")]
            ManagedModel::Gemma {
                files,
                dimensions,
                media,
            } => DeveloperModel::resolve_gemma(files, *dimensions, *media, selection)?,
            #[cfg(all(feature = "gemma-launch", not(feature = "gemma-native")))]
            ManagedModel::Gemma { .. } => {
                return Err(DeveloperBundleError::Gemma(
                    "this worker was built without native Gemma support".to_owned(),
                ));
            }
        };
        Self::open_with_model(
            data_directory,
            model,
            OcrConfigSource::ManagedExecutable(ocrmypdf_executable.map(Path::to_path_buf)),
        )
    }

    /// Composes knowledge retrieval over the same catalog and native Zvec index.
    fn knowledge_backend(&self) -> Arc<dyn crate::WorkerKnowledgeBackend> {
        let vector_index: Arc<dyn SemanticCandidateIndex> = self.index.clone();
        let full_text_index: Arc<dyn crate::knowledge_retrieval::FullTextCandidateIndex> =
            self.index.clone();
        let service = crate::knowledge_retrieval::KnowledgeRetrievalService::new(
            self.catalog.clone(),
            Some(Arc::clone(&self.queries)),
            Some(vector_index),
            Some(full_text_index),
        );
        #[cfg(feature = "gemma-native")]
        let service = match (&self.gemma_question, &self.gemma_code) {
            (Some(question), Some(code)) => {
                service.with_intent_embedders(Arc::clone(question), Arc::clone(code))
            }
            _ => service,
        };
        Arc::new(service)
    }

    fn backends(&self) -> (Arc<dyn WorkerIngestionBackend>, Arc<dyn WorkerQueryBackend>) {
        let passages = Arc::clone(&self.passages);
        let queries = Arc::clone(&self.queries);
        let derived_index: Arc<dyn DerivedIndex> = self.index.clone();
        let candidate_index: Arc<dyn SemanticCandidateIndex> = self.index.clone();
        let ocr_configuration = self.ocr.configuration();
        let ocr_enabled = ocr_configuration.is_some();
        let mut coordinator = IngestionCoordinator::with_converter(
            self.catalog.clone(),
            converter_with_optional_ocr(ocr_configuration),
            passages,
            derived_index,
            Arc::new(DeveloperResources {
                data_directory: self.data_directory.clone(),
            }),
            Arc::new(DiscardDeveloperEvents),
            InteractivePriority::default(),
        );
        if ocr_enabled {
            coordinator = coordinator.with_conversion_budgets(ConversionBudgets {
                timeout: Duration::from_secs(4 * 60),
                ..ConversionBudgets::default()
            });
        }
        let coordinator = Arc::new(coordinator);
        let ingestion: Arc<dyn WorkerIngestionBackend> = Arc::new(
            PipelineIngestionBackend::with_library_manifest(coordinator, self.manifest.clone()),
        );
        let query_backend = DenseWorkerQueryBackend::new(SemanticSearchService::new(
            self.catalog.clone(),
            queries,
            candidate_index,
        ));
        #[cfg(feature = "gemma-native")]
        let query_backend = match (&self.gemma_question, &self.gemma_code) {
            (Some(question), Some(code)) => {
                query_backend.with_intent_embedders(Arc::clone(question), Arc::clone(code))
            }
            _ => query_backend,
        };
        let query: Arc<dyn WorkerQueryBackend> = Arc::new(query_backend);
        (ingestion, query)
    }

    /// Serves faces from the installed pack. The ONNX models are verified and loaded on the first
    /// face request, so a worker with a damaged pack still starts and answers a typed error.
    fn with_face_models(
        self,
        models: Option<&crate::face_models::InstalledFaceModelSpec>,
    ) -> Result<Self, DeveloperBundleError> {
        let Some(models) = models else {
            return Ok(self);
        };
        #[cfg(feature = "faces-onnx")]
        {
            let name = |path: &Path| {
                path.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            };
            let faces = Arc::new(crate::face_vectors::FaceVectorService::open(
                &self.model_directory,
                Arc::new(crate::face_models::LazyFaceEngine::new(models.clone())),
                format!(
                    "{}+{}",
                    name(&models.detector.path),
                    name(&models.recogniser.path)
                ),
            )?);
            let photos = self
                .photos
                .map(|photos| {
                    Arc::try_unwrap(photos)
                        .map(|service| Arc::new(service.with_faces(faces)))
                        .map_err(|_| {
                            crate::photo_vectors::PhotoVectorError::Invalid(
                                "the photo service is already shared",
                            )
                        })
                })
                .transpose()?;
            Ok(Self { photos, ..self })
        }
        #[cfg(not(feature = "faces-onnx"))]
        {
            // The host cannot know how this worker was built: start without faces; the faces
            // requests then answer the typed "faces component is not installed" error.
            let _ = (models, &self.model_directory);
            eprintln!("procyon faces: this worker was built without face recognition");
            Ok(self)
        }
    }

    fn into_server(self, config: WorkerConfig) -> WorkerServer {
        let knowledge = self.knowledge_backend();
        let themes: Arc<dyn crate::corpus_theme_ipc::WorkerCorpusThemeBackend> =
            Arc::new(crate::corpus_themes::CorpusThemeService::new(
                self.catalog.clone(),
                self.identity.clone(),
            ));
        let (ingestion, query) = self.backends();
        let server =
            WorkerServer::with_all_backends_and_themes(config, ingestion, query, knowledge, themes)
                .with_text_embeddings(
                    &self.manifest.embedding_preprocessing,
                    self.queries,
                    self.passages,
                );
        match self.photos {
            Some(photos) => server.with_photo_vectors(photos),
            None => server,
        }
    }
}

fn rebuild_derived_index(
    catalog: &SemanticCatalog,
    index_directory: &Path,
    dimensions: usize,
) -> Result<(), DeveloperBundleError> {
    ZvecStorage::migrate_vector_only_with::<DeveloperBundleError, _>(
        index_directory,
        dimensions,
        VectorIndexKind::Flat,
        |staging| {
            let mut after_record_id = None;
            let mut written = 0_u64;
            loop {
                let batch = catalog.derived_index_record_batch(
                    after_record_id.as_deref(),
                    INDEX_REBUILD_BATCH_SIZE,
                )?;
                if batch.is_empty() {
                    break;
                }
                after_record_id = batch.last().map(|record| record.record_id.clone());
                let records = batch.into_iter().map(ZvecRecord::from).collect::<Vec<_>>();
                staging.upsert(&records)?;
                written = written
                    .checked_add(
                        u64::try_from(records.len())
                            .map_err(|_| ZvecStorageError::MigrationVerification)?,
                    )
                    .ok_or(ZvecStorageError::MigrationVerification)?;
            }
            Ok(written)
        },
    )?;
    Ok(())
}

/// Runs the normal authenticated local worker with durable development
/// ingestion and retrieval rooted under `data_directory`.
///
/// This path performs no network access and exists only when the crate was
/// built with `--features developer-bundle`.
///
/// # Errors
///
/// Returns setup, persistence, Zvec, embedding, lock, or IPC failures.
pub async fn run_developer_worker(
    runtime_directory: &Path,
    data_directory: &Path,
    model_pack: Option<&Path>,
    ocrmypdf_executable: Option<&Path>,
    idle_timeout: Duration,
) -> Result<(), ServerError> {
    eprintln!(
        "Procyon semantic developer bundle: development-only retrieval; data={}",
        data_directory.display()
    );
    run_desktop_worker_with_factory(runtime_directory, idle_timeout, |config| {
        #[cfg(feature = "experimental-large-pdf")]
        let config = config.with_limits(
            ProtocolLimits::default()
                .with_pdf_ingestion_bytes(MAX_PDF_INGESTION_BYTES)
                .expect("fixed PDF ceiling is valid"),
        );
        let worker = match ocrmypdf_executable {
            Some(executable) => {
                DeveloperWorker::open_with_ocr(data_directory, model_pack, Some(executable))
            }
            None => DeveloperWorker::open(data_directory, model_pack),
        };
        worker
            .inspect(|worker| {
                eprintln!(
                    "Procyon semantic developer bundle: active model {}",
                    worker.description
                );
            })
            .map(|worker| worker.into_server(config))
            .map_err(|error| ServerError::Io(io::Error::other(error)))
    })
    .await
}

/// Runs the authenticated, network-free managed worker from verified paths.
///
/// `ocrmypdf_executable` is the trusted, host-discovered canonical OCRmyPDF
/// executable. It is the only way this managed worker enables OCR remediation:
/// the environment is never consulted in production, and a `None` (or later
/// stale) path simply runs the worker without OCR.
///
/// # Errors
///
/// Returns setup, persistence, Zvec, embedding, lock, or IPC failures. The
/// E5 model packs must be marked for production by the signed release builder.
pub async fn run_managed_worker(
    runtime_directory: &Path,
    data_directory: &Path,
    model: &ManagedModel,
    ocrmypdf_executable: Option<&Path>,
    idle_timeout: Duration,
    gemma_backend: GemmaBackendSelection,
    face_models: Option<&crate::face_models::InstalledFaceModelSpec>,
) -> Result<(), ServerError> {
    run_desktop_worker_with_factory(runtime_directory, idle_timeout, |config| {
        #[cfg(feature = "experimental-large-pdf")]
        let config = config.with_limits(
            ProtocolLimits::default()
                .with_pdf_ingestion_bytes(MAX_PDF_INGESTION_BYTES)
                .expect("fixed PDF ceiling is valid"),
        );
        #[cfg(feature = "gemma-native")]
        if let ManagedModel::Gemma { files, .. } = model {
            for (label, path) in [
                ("weights", &files.weights),
                ("tokenizer", &files.tokenizer),
                ("config", &files.config),
                ("visual-processor", &files.visual_processor),
                ("audio-processor", &files.audio_processor),
            ] {
                eprintln!(
                    "procyon gemma diagnostics: {label}={} exists={}",
                    path.display(),
                    path.exists()
                );
            }
            eprintln!(
                "procyon gemma diagnostics: runtime={} exists={} data={} exists={}",
                runtime_directory.display(),
                runtime_directory.exists(),
                data_directory.display(),
                data_directory.exists()
            );
        }
        #[cfg(feature = "gemma-native")]
        let status = runtime_directory.join("gemma-backend");
        #[cfg(feature = "gemma-native")]
        match std::fs::remove_file(&status) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                eprintln!("procyon gemma diagnostics: remove status failed: {error:?}");
                return Err(ServerError::Io(error));
            }
        }
        eprintln!("procyon gemma diagnostics: opening managed worker");
        let worker = DeveloperWorker::open_managed(
            data_directory,
            model,
            ocrmypdf_executable,
            gemma_backend,
        )
        .map_err(|error| {
            eprintln!("procyon gemma diagnostics: open_managed failed: {error:?}");
            ServerError::Io(io::Error::other(error))
        })?;
        eprintln!("procyon gemma diagnostics: managed worker opened");
        #[cfg(feature = "gemma-native")]
        if matches!(model, ManagedModel::Gemma { .. }) {
            let temporary = runtime_directory.join(format!(
                "gemma-backend.{}-{}",
                std::process::id(),
                rand::random::<u64>()
            ));
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary)?;
            use std::io::Write;
            writeln!(file, "{}", worker.description)?;
            file.sync_all()?;
            std::fs::rename(temporary, status)?;
            eprintln!("Procyon semantic managed worker: {}", worker.description);
        }
        let worker = worker.with_face_models(face_models).map_err(|error| {
            eprintln!("procyon faces: the faces component could not be opened: {error:?}");
            ServerError::Io(io::Error::other(error))
        })?;
        Ok(worker.into_server(config))
    })
    .await
}

/// Failure to assemble the explicitly non-production developer worker.
#[derive(Debug, thiserror::Error)]
enum DeveloperBundleError {
    #[error("invalid development CPU selection: {0}")]
    CpuSelection(String),
    #[error("developer data directory must be an absolute host-provided path")]
    RelativeDataDirectory,
    #[error("developer model pack must be an absolute host-resolved path")]
    RelativeModelPack,
    #[error("developer bundles must not load a model pack marked as production")]
    ProductionModelPack,
    #[error("managed workers must not load a development model pack")]
    DevelopmentModelPack,
    #[error("developer model pack declares unusable limits or location")]
    UnusableModelPack,
    #[cfg(feature = "gemma-native")]
    #[error("Gemma original file must be an absolute regular file: {0}")]
    InvalidGemmaFile(PathBuf),
    #[cfg(feature = "gemma-launch")]
    #[error("native Gemma checkpoint failed: {0}")]
    Gemma(String),
    #[cfg(feature = "gemma-native")]
    #[error("Gemma index belongs to a different dimension or media embedding space")]
    GemmaIndexIdentityMismatch,
    #[error("developer model pack failed: {0}")]
    ModelPack(#[from] fm_semantic_components::ModelPackError),
    #[error("developer data path is not a directory: {0}")]
    InvalidDataDirectory(PathBuf),
    #[error("developer data directory failed: {0}")]
    Io(#[from] io::Error),
    #[error("developer catalog failed: {0}")]
    Catalog(#[from] crate::semantic_storage::StorageError),
    #[error("developer embedder failed: {0}")]
    Embedding(#[from] EmbeddingError),
    #[error("developer Zvec index failed: {0}")]
    Zvec(#[from] ZvecStorageError),
    #[error("photo vectors failed: {0}")]
    Photos(#[from] crate::photo_vectors::PhotoVectorError),
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::{IngestionState, WorkerIngestionInput, WorkerQueryInput};

    use super::*;

    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(1);

    /// Pinned upstream revision the developer bundle packs for the quality profile.
    const MULTILINGUAL_TEST_REVISION: &str = "614241f622f53c4eeff9890bdc4f31cfecc418b3";

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(name: &str) -> Self {
            let sequence = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("developer-bundle-tests")
                .join(format!("{name}-{}-{sequence}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("test directory");
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fixture_index_directory(data_directory: &Path) -> PathBuf {
        DeveloperModel::resolve(None, &data_directory.join("development-embedder"))
            .expect("fixture model")
            .index_directory(data_directory)
    }

    #[cfg(feature = "gemma-native")]
    #[test]
    fn gemma_space_marks_dimensions_but_not_media_without_touching_e5_activation() {
        let directory = TestDirectory::new("gemma-index-identity");
        drop(DeveloperWorker::open(&directory.0, None).unwrap());
        let e5_directory = fixture_index_directory(&directory.0);
        let e5_marker = std::fs::read(directory.0.join("active-model-index")).unwrap();
        std::fs::write(e5_directory.join("preserve-me"), b"E5").unwrap();
        let media = GemmaMedia {
            images: false,
            audio: false,
            video: true,
        };
        let gemma_index = directory.0.join("indexes").join("gemma-dimension-media");
        std::fs::create_dir_all(&gemma_index).unwrap();
        prepare_gemma_index_marker(&gemma_index, 512, media).unwrap();
        assert_eq!(
            std::fs::read_to_string(gemma_index.join("embedding-space")).unwrap(),
            "embeddinggemma-2/512/v1"
        );
        prepare_gemma_index_marker(&gemma_index, 512, media).unwrap();
        for other in [
            (
                512,
                GemmaMedia {
                    images: true,
                    ..media
                },
            ),
            (
                512,
                GemmaMedia {
                    audio: true,
                    ..media
                },
            ),
            (
                512,
                GemmaMedia {
                    video: false,
                    ..media
                },
            ),
        ] {
            prepare_gemma_index_marker(&gemma_index, other.0, other.1).unwrap();
        }
        assert!(matches!(
            prepare_gemma_index_marker(&gemma_index, 256, media),
            Err(DeveloperBundleError::GemmaIndexIdentityMismatch)
        ));
        drop(DeveloperWorker::open(&directory.0, None).unwrap());
        assert_eq!(
            std::fs::read(directory.0.join("active-model-index")).unwrap(),
            e5_marker
        );
        assert_eq!(
            std::fs::read(e5_directory.join("preserve-me")).unwrap(),
            b"E5"
        );
    }

    #[cfg(feature = "gemma-native")]
    #[test]
    fn managed_gemma_rejects_incomplete_original_files_without_a_fixture_fallback() {
        let directory = TestDirectory::new("gemma-invalid-originals");
        let files = GemmaNativeFiles::from_directory(&directory.0);
        let media = GemmaMedia {
            images: false,
            audio: false,
            video: false,
        };
        assert!(matches!(
            DeveloperModel::resolve_gemma(&files, 128, media, GemmaBackendSelection::Automatic),
            Err(DeveloperBundleError::InvalidGemmaFile(_))
        ));
        for path in [
            &files.weights,
            &files.tokenizer,
            &files.config,
            &files.visual_processor,
            &files.audio_processor,
        ] {
            std::fs::write(path, b"original").unwrap();
        }
        assert!(matches!(
            DeveloperModel::resolve_gemma(&files, 123, media, GemmaBackendSelection::Automatic),
            Err(DeveloperBundleError::Gemma(_))
        ));
    }

    #[cfg(feature = "gemma-native")]
    #[test]
    #[ignore = "requires PROCYON_GEMMA_PROBE_MODEL_DIR with the pinned original files"]
    fn managed_gemma_auto_selects_metal_and_reports_cpu_fallback() {
        let original = PathBuf::from(
            std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR").expect("pinned checkpoint directory"),
        );
        let files = GemmaNativeFiles::from_directory(&original);
        let images = GemmaMedia {
            images: true,
            audio: false,
            video: false,
        };
        let cpu = DeveloperModel::resolve_gemma(
            &files,
            128,
            images,
            GemmaBackendSelection::DevelopmentCpuBaseline,
        )
        .unwrap();
        assert!(cpu.description.contains("native CPU"));
        drop(cpu);
        #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
        {
            let metal = DeveloperModel::resolve_gemma(
                &files,
                128,
                images,
                GemmaBackendSelection::Automatic,
            )
            .unwrap();
            assert!(metal.description.contains("FP32 Metal"));
            drop(metal);
            let unavailable = DeveloperModel::resolve_gemma_with_device(
                &files,
                128,
                images,
                GemmaBackendSelection::Automatic,
                false,
            )
            .unwrap();
            assert!(
                unavailable
                    .description
                    .contains("Metal unavailable; CPU fallback")
            );
            assert_eq!(unavailable.gemma.unwrap().0.metal_dispatches(), 0);
            let mixed = DeveloperModel::resolve_gemma(
                &files,
                128,
                GemmaMedia {
                    video: true,
                    ..images
                },
                GemmaBackendSelection::Automatic,
            )
            .unwrap();
            assert!(mixed.description.contains("FP32 Metal"));
            assert_eq!(mixed.gemma.unwrap().0.metal_dispatches(), 0);
            let unavailable_mixed = DeveloperModel::resolve_gemma_with_device(
                &files,
                128,
                GemmaMedia {
                    audio: true,
                    video: true,
                    ..images
                },
                GemmaBackendSelection::Automatic,
                false,
            )
            .unwrap();
            assert!(
                unavailable_mixed
                    .description
                    .contains("Metal unavailable; CPU fallback")
            );
            assert_eq!(unavailable_mixed.gemma.unwrap().0.metal_dispatches(), 0);
            let forced = DeveloperModel::resolve_gemma(
                &files,
                128,
                images,
                GemmaBackendSelection::ForcedCpu,
            )
            .unwrap();
            assert!(forced.description.contains(GEMMA_FORCED_CPU_STATUS));
            let forced_encoder = &forced.gemma.as_ref().unwrap().0;
            forced_encoder
                .encode_text(crate::gemma_probe::GemmaTextTask::Search, "test", None)
                .unwrap();
            assert_eq!(forced_encoder.metal_dispatches(), 0);
            for media in [
                GemmaMedia {
                    images: false,
                    audio: false,
                    video: false,
                },
                GemmaMedia {
                    images: false,
                    audio: true,
                    video: false,
                },
            ] {
                let selected = DeveloperModel::resolve_gemma(
                    &files,
                    128,
                    media,
                    GemmaBackendSelection::Automatic,
                )
                .unwrap();
                assert!(selected.description.contains("FP32 Metal"));
                let encoder = &selected.gemma.as_ref().unwrap().0;
                let before = encoder.metal_dispatches();
                encoder
                    .encode_text(crate::gemma_probe::GemmaTextTask::Search, "test", None)
                    .unwrap();
                assert!(encoder.metal_dispatches() > before);
            }
        }
    }

    #[cfg(feature = "gemma-native")]
    #[test]
    #[ignore = "requires PROCYON_GEMMA_PROBE_MODEL_DIR with the pinned checkpoint"]
    fn managed_gemma_ingests_and_retrieves_enabled_media_with_temporal_evidence() {
        use image::{ImageBuffer, ImageFormat, Rgb};

        let original = PathBuf::from(
            std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR").expect("pinned checkpoint directory"),
        );
        let directory = TestDirectory::new("managed-gemma-media");
        let model = ManagedModel::Gemma {
            files: GemmaNativeFiles::from_directory(&original),
            dimensions: 128,
            media: GemmaMedia {
                images: true,
                audio: true,
                video: true,
            },
        };
        let worker = DeveloperWorker::open_managed(
            &directory.0,
            &model,
            None,
            GemmaBackendSelection::Automatic,
        )
        .unwrap();
        let (ingestion, query) = worker.backends();
        let image = ImageBuffer::from_fn(128, 96, |x, y| {
            Rgb([
                ((x * 2 + y) % 256) as u8,
                ((x + y * 2) % 256) as u8,
                ((x + y) % 256) as u8,
            ])
        });
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, ImageFormat::Png).unwrap();

        for (name, media_type, content) in [
            ("image", "image/png", png.into_inner()),
            (
                "audio",
                "audio/mpeg",
                include_bytes!("../tests/fixtures/gemma-audio-440hz-44k.mp3").to_vec(),
            ),
            (
                "video",
                "video/mp4",
                include_bytes!("../tests/fixtures/gemma-video-2s.mp4").to_vec(),
            ),
        ] {
            let job_id = ingestion
                .enqueue(
                    WorkerIngestionInput {
                        job_id: format!("job-{name}"),
                        tenant_id: "tenant".into(),
                        library_id: "library".into(),
                        document_id: format!("document-{name}"),
                        media_type: media_type.into(),
                        pdf_images_consented: false,
                        metadata: BTreeMap::from([
                            ("occurrence_id".into(), format!("occurrence-{name}")),
                            ("source_id".into(), format!("source-{name}")),
                            ("root_id".into(), "root".into()),
                            ("modified_at_ms".into(), "1".into()),
                            ("title".into(), format!("Gemma {name}")),
                        ]),
                        content,
                        #[cfg(feature = "experimental-large-pdf")]
                        pdf_text: None,
                    },
                    CancellationToken::new(),
                )
                .unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(180);
            loop {
                let job = ingestion
                    .job("tenant", "library", &job_id)
                    .unwrap()
                    .unwrap();
                if job.state == IngestionState::Completed {
                    break;
                }
                assert_ne!(job.state, IngestionState::Failed, "{name}: {:?}", job.error);
                assert!(std::time::Instant::now() < deadline, "{name} timed out");
                std::thread::sleep(Duration::from_millis(50));
            }
            let results = query
                .query(
                    WorkerQueryInput {
                        tenant_id: "tenant".into(),
                        library_id: "library".into(),
                        query: format!("Gemma {name}"),
                        intent: fm_semantic_protocol::v1::QueryIntent::Search,
                        concept_query: None,
                        maximum_results: 10,
                    },
                    &CancellationToken::new(),
                )
                .unwrap();
            let result = results
                .iter()
                .find(|result| result.document_id == format!("document-{name}"))
                .expect("media result must be searchable by text");
            assert_eq!(result.metadata.get("media_type").unwrap(), media_type);
            let provenance = result.metadata.get("semantic.provenance").unwrap();
            if name == "video" {
                assert!(provenance.contains("sampledTimestampsMs"), "{provenance}");
                assert!(provenance.contains("1000"), "{provenance}");
                assert!(result.excerpt.contains("partial temporal coverage"));
            }
        }

        let bad_job = ingestion
            .enqueue(
                WorkerIngestionInput {
                    job_id: "job-invalid-video".into(),
                    tenant_id: "tenant".into(),
                    library_id: "library".into(),
                    document_id: "document-invalid-video".into(),
                    media_type: "video/mp4".into(),
                    pdf_images_consented: false,
                    metadata: BTreeMap::from([
                        ("occurrence_id".into(), "occurrence-invalid-video".into()),
                        ("source_id".into(), "source-invalid-video".into()),
                        ("root_id".into(), "root".into()),
                        ("modified_at_ms".into(), "1".into()),
                    ]),
                    content: b"not an H.264 MP4".to_vec(),
                    #[cfg(feature = "experimental-large-pdf")]
                    pdf_text: None,
                },
                CancellationToken::new(),
            )
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let job = ingestion
                .job("tenant", "library", &bad_job)
                .unwrap()
                .unwrap();
            if job.state == IngestionState::Failed {
                assert!(job.error.is_some());
                break;
            }
            assert_ne!(job.state, IngestionState::Completed);
            assert!(
                std::time::Instant::now() < deadline,
                "invalid video timed out"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let results = query
            .query(
                WorkerQueryInput {
                    tenant_id: "tenant".into(),
                    library_id: "library".into(),
                    query: "invalid video".into(),
                    intent: fm_semantic_protocol::v1::QueryIntent::Search,
                    concept_query: None,
                    maximum_results: 10,
                },
                &CancellationToken::new(),
            )
            .unwrap();
        assert!(
            results
                .iter()
                .all(|result| result.document_id != "document-invalid-video")
        );
    }

    #[cfg(feature = "gemma-native")]
    #[test]
    #[ignore = "requires PROCYON_GEMMA_PROBE_MODEL_DIR with the pinned original files"]
    fn managed_gemma_uses_native_document_and_query_routes_and_preserves_e5() {
        let original = PathBuf::from(
            std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR").expect("pinned checkpoint directory"),
        );
        let directory = TestDirectory::new("managed-gemma");
        drop(DeveloperWorker::open(&directory.0, None).unwrap());
        let e5_index = fixture_index_directory(&directory.0);
        std::fs::write(e5_index.join("e5-preserved"), b"old vector space").unwrap();
        let e5_marker = std::fs::read(directory.0.join("active-model-index")).unwrap();
        let files = GemmaNativeFiles::from_directory(&original);
        let model = ManagedModel::Gemma {
            files,
            dimensions: 128,
            media: GemmaMedia {
                images: false,
                audio: false,
                video: false,
            },
        };
        let worker = DeveloperWorker::open_managed(
            &directory.0,
            &model,
            None,
            GemmaBackendSelection::Automatic,
        )
        .unwrap();
        assert_eq!(
            worker.passages.identity().model_id,
            "google-embeddinggemma-2"
        );
        assert_eq!(
            worker.passages.identity().model_revision,
            "914f7f89142e33e77833254d9c9b90c3cef7303b"
        );
        assert_eq!(worker.manifest.dimensions, 128);
        assert_eq!(
            worker.manifest.embedding_preprocessing,
            GEMMA_PREPROCESSING_VERSION
        );
        let documents = worker
            .passages
            .embed(
                &["Case-Sensitive Document".into()],
                &CancellationToken::new(),
            )
            .unwrap();
        let queries = worker
            .queries
            .embed(
                &["Case-Sensitive Document".into()],
                &CancellationToken::new(),
            )
            .unwrap();
        assert_eq!(documents[0].len(), 128);
        assert_ne!(documents, queries);
        for embedder in [
            worker.gemma_question.as_ref().unwrap(),
            worker.gemma_code.as_ref().unwrap(),
        ] {
            let vectors = embedder
                .embed(
                    &["Case-Sensitive Document".into()],
                    &CancellationToken::new(),
                )
                .unwrap();
            assert_eq!(vectors[0].len(), 128);
            assert_ne!(vectors, queries);
        }
        let gemma_index = std::fs::read_dir(directory.0.join("indexes"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("google-embeddinggemma-2-")
            })
            .unwrap();
        assert!(
            gemma_index
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains("-d128-i0-a0-v0-")
        );
        assert!(gemma_index.join("catalog.sqlite").is_file());
        assert_eq!(
            std::fs::read_to_string(gemma_index.join("embedding-space")).unwrap(),
            "embeddinggemma-2/128/images-0/audio-0/video-0/v1"
        );
        let (ingestion, query) = worker.backends();
        let job_id = ingestion
            .enqueue(
                WorkerIngestionInput {
                    job_id: "job-gemma-text".into(),
                    tenant_id: "tenant-gemma".into(),
                    library_id: "library-gemma".into(),
                    document_id: "document-gemma".into(),
                    media_type: "text/plain".into(),
                    pdf_images_consented: false,
                    metadata: BTreeMap::from([
                        ("occurrence_id".into(), "occurrence-gemma".into()),
                        ("source_id".into(), "source-gemma".into()),
                        ("root_id".into(), "root-gemma".into()),
                        ("modified_at_ms".into(), "1".into()),
                        ("title".into(), "Native worker startup".into()),
                    ]),
                    content: b"Native Gemma semantic indexes preserve searchable evidence."
                        .to_vec(),
                    #[cfg(feature = "experimental-large-pdf")]
                    pdf_text: None,
                },
                CancellationToken::new(),
            )
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(45);
        loop {
            let job = ingestion
                .job("tenant-gemma", "library-gemma", &job_id)
                .unwrap()
                .unwrap();
            if job.state == IngestionState::Completed {
                break;
            }
            assert_ne!(job.state, IngestionState::Failed, "{:?}", job.error);
            assert!(
                std::time::Instant::now() < deadline,
                "native ingestion timed out"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let query_input = WorkerQueryInput {
            tenant_id: "tenant-gemma".into(),
            library_id: "library-gemma".into(),
            query: "searchable evidence".into(),
            intent: fm_semantic_protocol::v1::QueryIntent::Search,
            concept_query: None,
            maximum_results: 10,
        };
        let before = query
            .query(query_input.clone(), &CancellationToken::new())
            .unwrap();
        assert_eq!(before[0].document_id, "document-gemma");
        for intent in [
            fm_semantic_protocol::v1::QueryIntent::QuestionAnswering,
            fm_semantic_protocol::v1::QueryIntent::CodeRetrieval,
        ] {
            let results = query
                .query(
                    WorkerQueryInput {
                        intent,
                        ..query_input.clone()
                    },
                    &CancellationToken::new(),
                )
                .unwrap();
            assert_eq!(results[0].document_id, "document-gemma");
        }
        drop(query);
        drop(ingestion);
        drop(worker);
        let reopened = DeveloperWorker::open_managed(
            &directory.0,
            &model,
            None,
            GemmaBackendSelection::Automatic,
        )
        .unwrap();
        let (_, query) = reopened.backends();
        let after = query.query(query_input, &CancellationToken::new()).unwrap();
        assert_eq!(after[0].document_id, "document-gemma");
        drop(query);
        drop(reopened);
        drop(DeveloperWorker::open(&directory.0, None).unwrap());
        assert_eq!(
            std::fs::read(directory.0.join("active-model-index")).unwrap(),
            e5_marker
        );
        assert_eq!(
            std::fs::read(e5_index.join("e5-preserved")).unwrap(),
            b"old vector space"
        );
    }

    fn embedding_runtime(directory: &Path) -> LocalEmbeddingRuntime {
        LocalEmbeddingRuntime::load(
            &CuratedModelPackage {
                identity: development_embedding_identity(),
                directory: directory.to_owned(),
            },
            &DevelopmentEmbeddingLoader,
            EmbeddingResourceProfile::Balanced,
            VectorNormalization::L2,
        )
        .expect("development embedding runtime")
    }

    #[test]
    fn development_embeddings_are_deterministic_normalized_and_overlap_sensitive() {
        let directory = TestDirectory::new("embedding");
        let runtime = embedding_runtime(&directory.0);
        let inputs = vec![
            "durable semantic retrieval index".to_owned(),
            "semantic index with durable storage".to_owned(),
            "painted wooden garden chair".to_owned(),
        ];

        let first = runtime
            .embed(&inputs, &CancellationToken::new())
            .expect("first embeddings");
        let second = runtime
            .embed(&inputs, &CancellationToken::new())
            .expect("second embeddings");
        let unicode_case_variants = runtime
            .embed(
                &["CAFÉ résumé".into(), "café RÉSUMÉ".into()],
                &CancellationToken::new(),
            )
            .expect("Unicode embeddings");

        assert_eq!(first, second);
        assert_eq!(unicode_case_variants[0], unicode_case_variants[1]);
        assert_eq!(
            development_embedding_identity(),
            EmbeddingModelIdentity {
                model_id: "procyon.dev.hashing-embedding".into(),
                model_revision: "sha256-token-hashing-v1".into(),
                tokenizer: "unicode-words-v1".into(),
                dimensions: 384,
                max_input_tokens: 8_192,
            }
        );
        for vector in &first {
            let norm = vector.iter().map(|value| value * value).sum::<f32>();
            assert!((norm - 1.0).abs() < 0.000_01);
        }
        let dot = |left: &[f32], right: &[f32]| {
            left.iter()
                .zip(right)
                .map(|(left, right)| left * right)
                .sum::<f32>()
        };
        assert!(dot(&first[0], &first[1]) > dot(&first[0], &first[2]));
    }

    #[test]
    fn managed_ocr_configuration_uses_only_a_valid_absolute_executable() {
        let directory = TestDirectory::new("managed-ocr");
        // No executable disables OCR.
        assert!(
            OcrConfigSource::ManagedExecutable(None)
                .configuration()
                .is_none()
        );
        // A relative path never yields a runnable command.
        assert!(
            OcrConfigSource::ManagedExecutable(Some(PathBuf::from("ocrmypdf")))
                .configuration()
                .is_none()
        );
        // An absent absolute path never yields a runnable command.
        assert!(
            OcrConfigSource::ManagedExecutable(Some(directory.0.join("absent")))
                .configuration()
                .is_none()
        );
        // An absolute regular file becomes a configuration.
        let executable = directory.0.join("ocrmypdf");
        std::fs::write(&executable, b"#!/bin/sh\n").unwrap();
        assert!(
            OcrConfigSource::ManagedExecutable(Some(executable))
                .configuration()
                .is_some()
        );
    }

    #[test]
    fn development_embedding_honours_cancellation() {
        let directory = TestDirectory::new("cancellation");
        let runtime = embedding_runtime(&directory.0);
        let cancellation = CancellationToken::new();
        cancellation.cancel();

        assert!(matches!(
            runtime.embed(&["semantic retrieval".into()], &cancellation),
            Err(EmbeddingError::Cancelled)
        ));
    }

    #[test]
    fn development_embedding_rejects_oversized_input_without_network_or_inference() {
        let directory = TestDirectory::new("bounded");
        let runtime = embedding_runtime(&directory.0);
        let oversized = "x".repeat(DEVELOPMENT_MAX_INPUT_BYTES + 1);
        let too_many_tokens = "x ".repeat(DEVELOPMENT_MAX_INPUT_TOKENS + 1);

        assert!(matches!(
            runtime.embed(&[oversized], &CancellationToken::new()),
            Err(EmbeddingError::Backend(message)) if message.contains("exceeds")
        ));
        assert!(matches!(
            runtime.embed(&[too_many_tokens], &CancellationToken::new()),
            Err(EmbeddingError::InputTooLarge {
                tokens: 8_193,
                maximum: 8_192,
                ..
            })
        ));
    }

    #[test]
    fn durable_pipeline_and_query_survive_catalog_and_index_reopen() {
        let directory = TestDirectory::new("reopen");
        let worker = DeveloperWorker::open(&directory.0, None).expect("developer worker");
        let (ingestion, query) = worker.backends();
        let job_id = ingestion
            .enqueue(
                WorkerIngestionInput {
                    job_id: "job-development-1".into(),
                    tenant_id: "tenant-development".into(),
                    library_id: "library-development".into(),
                    document_id: "document-development".into(),
                    media_type: "text/plain".into(),
                    pdf_images_consented: false,
                    metadata: BTreeMap::from([
                        ("occurrence_id".into(), "occurrence-development".into()),
                        ("source_id".into(), "source-development".into()),
                        ("root_id".into(), "root-development".into()),
                        ("modified_at_ms".into(), "1".into()),
                    ]),
                    content: b"Durable semantic indexes preserve searchable evidence.".to_vec(),
                    #[cfg(feature = "experimental-large-pdf")]
                    pdf_text: None,
                },
                CancellationToken::new(),
            )
            .expect("enqueue");

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let job = ingestion
                .job("tenant-development", "library-development", &job_id)
                .expect("job")
                .expect("registered job");
            if job.state == IngestionState::Completed {
                break;
            }
            assert_ne!(job.state, IngestionState::Failed, "{:?}", job.error);
            assert!(std::time::Instant::now() < deadline, "ingestion timed out");
            std::thread::sleep(Duration::from_millis(10));
        }

        let before = query
            .query(
                WorkerQueryInput {
                    tenant_id: "tenant-development".into(),
                    library_id: "library-development".into(),
                    query: "semantic evidence".into(),
                    intent: fm_semantic_protocol::v1::QueryIntent::Search,
                    concept_query: None,
                    maximum_results: 10,
                },
                &CancellationToken::new(),
            )
            .expect("query before reopen");
        assert_eq!(before[0].document_id, "document-development");

        drop(query);
        drop(ingestion);
        drop(worker);

        let reopened =
            DeveloperWorker::open(&directory.0, None).expect("reopened developer worker");
        let (_, query) = reopened.backends();
        let after = query
            .query(
                WorkerQueryInput {
                    tenant_id: "tenant-development".into(),
                    library_id: "library-development".into(),
                    query: "semantic evidence".into(),
                    intent: fm_semantic_protocol::v1::QueryIntent::Search,
                    concept_query: None,
                    maximum_results: 10,
                },
                &CancellationToken::new(),
            )
            .expect("query after reopen");
        assert_eq!(after[0].document_id, "document-development");
        let model_directory = fixture_index_directory(&directory.0);
        assert!(model_directory.join("catalog.sqlite").is_file());
        assert!(model_directory.join("zvec").is_dir());

        drop(query);
        drop(reopened);
        std::fs::remove_dir_all(model_directory.join("zvec")).expect("remove derived index");
        let rebuilt =
            DeveloperWorker::open(&directory.0, None).expect("rebuild missing derived index");
        let (_, query) = rebuilt.backends();
        let after_rebuild = query
            .query(
                WorkerQueryInput {
                    tenant_id: "tenant-development".into(),
                    library_id: "library-development".into(),
                    query: "semantic evidence".into(),
                    intent: fm_semantic_protocol::v1::QueryIntent::Search,
                    concept_query: None,
                    maximum_results: 10,
                },
                &CancellationToken::new(),
            )
            .expect("query after rebuilding missing index");
        assert_eq!(after_rebuild[0].document_id, "document-development");
    }

    /// Resolves the packed real model, failing loudly rather than passing
    /// vacuously when an explicitly requested ignored test has no bundle.
    fn required_model_pack() -> PathBuf {
        let pack = std::env::var_os("PROCYON_SEMANTIC_MODEL_PACK")
            .map(PathBuf::from)
            .expect(
                "set PROCYON_SEMANTIC_MODEL_PACK to the packed multilingual model from \
                 `pnpm semantic:bundle:dev`",
            );
        assert!(
            pack.is_file(),
            "PROCYON_SEMANTIC_MODEL_PACK does not point at a model pack file: {}",
            pack.display()
        );
        pack
    }

    fn required_production_model_pack() -> PathBuf {
        let pack = std::env::var_os("PROCYON_SEMANTIC_PRODUCTION_MODEL_PACK")
            .map(PathBuf::from)
            .expect("set PROCYON_SEMANTIC_PRODUCTION_MODEL_PACK to the release model artifact");
        assert!(pack.is_file(), "production model pack is missing");
        pack
    }

    fn write_pack(path: &Path, spec: &fm_semantic_components::ModelPackSpec) {
        std::fs::create_dir_all(path.parent().expect("pack parent")).expect("pack directory");
        fm_semantic_components::write_model_pack(path, spec).expect("model pack");
    }

    fn fixture_pack_spec() -> fm_semantic_components::ModelPackSpec {
        let identity = development_embedding_identity();
        fm_semantic_components::ModelPackSpec {
            kind: ModelPackKind::DeterministicTokenHashing,
            model_id: identity.model_id,
            model_revision: identity.model_revision,
            tokenizer: identity.tokenizer,
            dimensions: 384,
            max_input_tokens: 8_192,
            query_prefix: String::new(),
            passage_prefix: String::new(),
            production: false,
            source: "Procyon deterministic token-hashing fixture".into(),
            files: Vec::new(),
        }
    }

    #[test]
    fn installed_fixture_pack_loads_through_the_same_path_as_a_real_model() {
        let directory = TestDirectory::new("fixture-pack");
        let pack = directory.0.join("artifacts").join("fixture");
        write_pack(&pack, &fixture_pack_spec());

        let model = DeveloperModel::resolve(Some(&pack), &directory.0.join("unused"))
            .expect("fixture pack model");

        assert_eq!(model.identity, development_embedding_identity());
        assert!(model.query_prefix.is_empty());
        assert!(model.passage_prefix.is_empty());
        assert_eq!(model.package_directory, pack.parent().expect("parent"));
        let worker =
            DeveloperWorker::open(&directory.0, Some(&pack)).expect("worker from fixture pack");
        assert_eq!(worker.manifest.dimensions, 384);
    }

    #[test]
    fn rejects_relative_and_production_model_packs() {
        let directory = TestDirectory::new("pack-policy");
        assert!(matches!(
            DeveloperModel::resolve(Some(Path::new("relative/pack")), &directory.0),
            Err(DeveloperBundleError::RelativeModelPack)
        ));

        let mut production = fixture_pack_spec();
        production.production = true;
        let pack = directory.0.join("artifacts").join("production");
        write_pack(&pack, &production);
        assert!(matches!(
            DeveloperModel::resolve(Some(&pack), &directory.0),
            Err(DeveloperBundleError::ProductionModelPack)
        ));

        let mut mismatched = fixture_pack_spec();
        mismatched.model_revision = "not-the-fixture-revision".into();
        let pack = directory.0.join("artifacts").join("mismatched");
        write_pack(&pack, &mismatched);
        assert!(matches!(
            DeveloperModel::resolve(Some(&pack), &directory.0),
            Err(DeveloperBundleError::Embedding(
                EmbeddingError::ModelIdentityMismatch
            ))
        ));

        let foreign = directory.0.join("artifacts").join("foreign");
        std::fs::create_dir_all(foreign.parent().expect("parent")).expect("directory");
        std::fs::write(&foreign, b"{\"production\": false}").expect("foreign");
        assert!(matches!(
            DeveloperModel::resolve(Some(&foreign), &directory.0),
            Err(DeveloperBundleError::ModelPack(_))
        ));
    }

    #[test]
    fn managed_and_developer_workers_reject_each_others_model_packs() {
        let directory = TestDirectory::new("pack-trust");
        let mut production = fixture_pack_spec();
        production.kind = ModelPackKind::OnnxTransformerMeanPool;
        production.production = true;
        production.model_id = "intfloat.multilingual-e5-small".into();
        production.model_revision = "immutable-production-revision".into();
        production.tokenizer = "production-tokenizer".into();
        production.max_input_tokens = 512;
        let production_pack = directory.0.join("artifacts").join("production");
        write_pack(&production_pack, &production);

        assert!(DeveloperModel::resolve_managed(&production_pack).is_ok());
        assert!(matches!(
            DeveloperModel::resolve(Some(&production_pack), &directory.0),
            Err(DeveloperBundleError::ProductionModelPack)
        ));

        let development_pack = directory.0.join("artifacts").join("development");
        write_pack(&development_pack, &fixture_pack_spec());
        assert!(matches!(
            DeveloperModel::resolve_managed(&development_pack),
            Err(DeveloperBundleError::DevelopmentModelPack)
        ));
    }

    #[test]
    fn distinct_models_never_share_one_index_directory() {
        let directory = TestDirectory::new("index-isolation");
        let fixture = DeveloperModel::resolve(None, &directory.0.join("development-embedder"))
            .expect("fixture");
        let mut other = fixture_pack_spec();
        other.kind = ModelPackKind::OnnxTransformerMeanPool;
        other.model_id = "example.other-model".into();
        other.model_revision = "revision-two".into();
        let pack = directory.0.join("artifacts").join("other");
        write_pack(&pack, &other);
        let other = DeveloperModel::resolve(Some(&pack), &directory.0).expect("other model");

        let first = fixture.index_directory(&directory.0);
        let second = other.index_directory(&directory.0);

        assert_ne!(first, second);
        assert!(first.starts_with(directory.0.join("indexes")));
        assert!(second.starts_with(directory.0.join("indexes")));
        assert_eq!(first, fixture.index_directory(&directory.0));
    }

    #[test]
    fn asymmetric_input_roles_are_applied_only_when_the_model_declares_them() {
        let directory = TestDirectory::new("role-prefix");
        let runtime = Arc::new(embedding_runtime(&directory.0));
        let cancellation = CancellationToken::new();

        let unprefixed = RolePrefixedEmbedder::wrap(&runtime, "");
        let prefixed = RolePrefixedEmbedder::wrap(&runtime, "query: ");
        let inputs = vec!["lekkende kraan".to_owned()];
        let baseline = runtime.embed(&inputs, &cancellation).expect("baseline");
        let explicit = runtime
            .embed(&["query: lekkende kraan".to_owned()], &cancellation)
            .expect("explicit");

        assert_eq!(
            unprefixed.embed(&inputs, &cancellation).expect("plain"),
            baseline
        );
        assert_eq!(
            prefixed.embed(&inputs, &cancellation).expect("prefixed"),
            explicit
        );
        assert_ne!(baseline, explicit);
        assert_eq!(prefixed.identity(), runtime.identity());
    }

    #[test]
    fn query_and_passage_inputs_share_unicode_case_folding_before_role_prefixes() {
        assert_eq!(
            prepared_embedding_input("query: ", "TRIZ Straße"),
            "query: triz strasse"
        );
        assert_eq!(
            prepared_embedding_input("passage: ", "Triz STRASSE"),
            "passage: triz strasse"
        );
    }

    #[tokio::test]
    #[ignore = "requires PROCYON_SEMANTIC_MODEL_PACK from a built developer bundle"]
    async fn real_e5_worker_serves_filing_embeddings_without_enrolment() {
        let pack = required_model_pack();
        let directory = TestDirectory::new("filing");
        let runtime_root = tempfile::tempdir().expect("temporary runtime root");
        let runtime = runtime_root.path().join("runtime");
        crate::ensure_runtime_directory(&runtime).expect("owner-only runtime directory");
        let endpoint = crate::Endpoint::for_runtime_directory(&runtime);
        let secret = crate::LaunchSecret::generate();
        let worker = DeveloperWorker::open(&directory.0.join("data"), Some(&pack))
            .expect("load local E5 model");
        let server = tokio::spawn(
            worker
                .into_server(WorkerConfig::new(endpoint.clone(), secret.clone()))
                .run(),
        );
        for _ in 0..200 {
            if endpoint.exists() {
                break;
            }
            if server.is_finished() {
                panic!("worker stopped before connecting: {:?}", server.await);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let client = crate::WorkerClient::connect(&endpoint, secret)
            .await
            .expect("connect");
        let (model, _) = client
            .text_embeddings(&[], false, "")
            .await
            .expect("active model");
        let (_, destinations) = client
            .text_embeddings(
                &[
                    "Receipts: purchase receipts and payment confirmations.".into(),
                    "Schoolwork: geometry lessons and maths worksheets.".into(),
                ],
                false,
                &model,
            )
            .await
            .expect("destination embeddings");
        let (_, content) = client
            .text_embeddings(
                &["Payment received. This receipt confirms your order was paid in full.".into()],
                true,
                &model,
            )
            .await
            .expect("content embedding");
        assert_eq!(content[0].len(), 384);
        let score = |destination: &[f32]| {
            content[0]
                .iter()
                .zip(destination)
                .map(|(a, b)| a * b)
                .sum::<f32>()
        };
        assert!(score(&destinations[0]) > score(&destinations[1]));
        client.shutdown(Duration::from_millis(100)).await.unwrap();
        server.await.unwrap().unwrap();
    }

    /// Runs the real pinned multilingual model. Ignored by default so no
    /// ordinary unit run depends on a multi-hundred-megabyte download; see
    /// `required_model_pack` for how to run it.
    #[test]
    #[ignore = "requires PROCYON_SEMANTIC_MODEL_PACK from a built developer bundle"]
    fn real_multilingual_model_embeds_and_ranks_across_languages() {
        let pack = required_model_pack();
        let directory = TestDirectory::new("multilingual");
        let model = DeveloperModel::resolve(Some(&pack), &directory.0).expect("packed model");
        assert_eq!(model.query_prefix, "query: ");
        assert_eq!(model.passage_prefix, "passage: ");
        assert_eq!(model.identity.dimensions, 384);
        assert_eq!(model.identity.max_input_tokens, 512);

        let runtime = Arc::new(
            LocalEmbeddingRuntime::load(
                &CuratedModelPackage {
                    identity: model.identity.clone(),
                    directory: model.package_directory.clone(),
                },
                model.loader.as_ref(),
                EmbeddingResourceProfile::Balanced,
                VectorNormalization::L2,
            )
            .expect("offline model load"),
        );
        let queries = RolePrefixedEmbedder::wrap(&runtime, &model.query_prefix);
        let passages = RolePrefixedEmbedder::wrap(&runtime, &model.passage_prefix);
        let cancellation = CancellationToken::new();

        let query = queries
            .embed(
                &["hoe herstel ik een lekkende kraan".to_owned()],
                &cancellation,
            )
            .expect("query embedding");
        let corpus = passages
            .embed(
                &[
                    "How to repair a dripping tap in your kitchen sink.".to_owned(),
                    "Recept voor een chocoladetaart met amandelen.".to_owned(),
                ],
                &cancellation,
            )
            .expect("passage embeddings");
        let query_case_variant = queries
            .embed(
                &["HOE HERSTEL IK EEN LEKKENDE KRAAN".to_owned()],
                &cancellation,
            )
            .expect("case-folded query embedding");
        let passage_case_variant = passages
            .embed(
                &["HOW TO REPAIR A DRIPPING TAP IN YOUR KITCHEN SINK.".to_owned()],
                &cancellation,
            )
            .expect("case-folded passage embedding");
        assert_eq!(query, query_case_variant);
        assert_eq!(corpus[0], passage_case_variant[0]);

        for vector in query.iter().chain(corpus.iter()) {
            assert_eq!(vector.len(), 384);
            assert!(vector.iter().all(|value| value.is_finite()));
            let norm = vector.iter().map(|value| value * value).sum::<f32>();
            assert!((norm - 1.0).abs() < 0.001, "vector is not unit length");
        }

        let similarity = |left: &[f32], right: &[f32]| {
            left.iter()
                .zip(right)
                .map(|(left, right)| left * right)
                .sum::<f32>()
        };
        // Cross-language relevance must beat a same-language irrelevant passage.
        assert!(
            similarity(&query[0], &corpus[0]) > similarity(&query[0], &corpus[1]),
            "cross-language retrieval did not outrank an unrelated passage"
        );

        // Truncation, not failure, bounds an input past the model's window.
        let long = "kraan reparatie ".repeat(4_000);
        let truncated = queries
            .embed(&[long], &cancellation)
            .expect("oversized input is truncated rather than rejected");
        assert_eq!(truncated[0].len(), 384);

        assert!(matches!(
            runtime.embed(&["kraan".to_owned()], &{
                let token = CancellationToken::new();
                token.cancel();
                token
            }),
            Err(EmbeddingError::Cancelled)
        ));
    }

    #[test]
    #[ignore = "requires PROCYON_SEMANTIC_PRODUCTION_MODEL_PACK from a release bundle"]
    fn production_model_pack_activates_offline() {
        let pack = required_production_model_pack();
        let model = DeveloperModel::resolve_managed(&pack).expect("production model identity");
        assert_eq!(model.query_prefix, "query: ");
        assert_eq!(model.passage_prefix, "passage: ");
        let runtime = LocalEmbeddingRuntime::load(
            &CuratedModelPackage {
                identity: model.identity.clone(),
                directory: model.package_directory.clone(),
            },
            model.loader.as_ref(),
            EmbeddingResourceProfile::Balanced,
            VectorNormalization::L2,
        )
        .expect("offline production model load");
        let vectors = runtime
            .embed(
                &["query: semantic retrieval".to_owned()],
                &CancellationToken::new(),
            )
            .expect("production model inference");

        assert_eq!(vectors.len(), 1);
        assert_eq!(vectors[0].len(), 384);
        let norm = vectors[0].iter().map(|value| value * value).sum::<f32>();
        assert!((norm - 1.0).abs() < 0.001, "vector is not unit length");
    }

    /// End-to-end proof that the installed real model, not the fixture, drives
    /// ingestion and search, with each side receiving its own input role.
    #[test]
    #[ignore = "requires PROCYON_SEMANTIC_MODEL_PACK from a built developer bundle"]
    fn real_multilingual_model_answers_a_cross_language_query_through_the_pipeline() {
        let pack = required_model_pack();
        let directory = TestDirectory::new("multilingual-pipeline");
        let worker =
            DeveloperWorker::open(&directory.0, Some(&pack)).expect("packed developer worker");
        assert_eq!(worker.manifest.model_revision, MULTILINGUAL_TEST_REVISION);
        let (ingestion, query) = worker.backends();

        for (document, content) in [
            (
                "document-tap",
                "Een lekkende keukenkraan repareer je door de kraan te sluiten, \
                 de knop los te draaien en de versleten rubberen ring te vervangen.",
            ),
            (
                "document-cake",
                "Voor een chocoladetaart met amandelen meng je bloem, cacao en \
                 gemalen amandelen en bak je het beslag drie kwartier.",
            ),
        ] {
            let job_id = ingestion
                .enqueue(
                    WorkerIngestionInput {
                        job_id: format!("job-{document}"),
                        tenant_id: "tenant-multilingual".into(),
                        library_id: "library-multilingual".into(),
                        document_id: document.into(),
                        media_type: "text/plain".into(),
                        pdf_images_consented: false,
                        metadata: BTreeMap::from([
                            ("occurrence_id".into(), format!("occurrence-{document}")),
                            ("source_id".into(), format!("source-{document}")),
                            ("root_id".into(), "root-multilingual".into()),
                            ("modified_at_ms".into(), "1".into()),
                        ]),
                        content: content.as_bytes().to_vec(),
                        #[cfg(feature = "experimental-large-pdf")]
                        pdf_text: None,
                    },
                    CancellationToken::new(),
                )
                .expect("enqueue");
            let deadline = std::time::Instant::now() + Duration::from_secs(120);
            loop {
                let job = ingestion
                    .job("tenant-multilingual", "library-multilingual", &job_id)
                    .expect("job")
                    .expect("registered job");
                if job.state == IngestionState::Completed {
                    break;
                }
                assert_ne!(job.state, IngestionState::Failed, "{:?}", job.error);
                assert!(std::time::Instant::now() < deadline, "ingestion timed out");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        let results = query
            .query(
                WorkerQueryInput {
                    tenant_id: "tenant-multilingual".into(),
                    library_id: "library-multilingual".into(),
                    query: "how do I fix a dripping kitchen tap".into(),
                    intent: fm_semantic_protocol::v1::QueryIntent::Search,
                    concept_query: None,
                    maximum_results: 10,
                },
                &CancellationToken::new(),
            )
            .expect("cross-language query");
        let differently_cased = query
            .query(
                WorkerQueryInput {
                    tenant_id: "tenant-multilingual".into(),
                    library_id: "library-multilingual".into(),
                    query: "HOW DO I FIX A DRIPPING KITCHEN TAP".into(),
                    intent: fm_semantic_protocol::v1::QueryIntent::Search,
                    concept_query: None,
                    maximum_results: 10,
                },
                &CancellationToken::new(),
            )
            .expect("case-folded cross-language query");

        assert_eq!(
            results.first().map(|result| result.document_id.as_str()),
            Some("document-tap"),
            "an English query did not retrieve the relevant Dutch document"
        );
        assert!(
            results
                .first()
                .is_some_and(|result| result.excerpt.starts_with("Een lekkende")),
            "embedding case folding must not alter displayed source text"
        );
        assert_eq!(
            results
                .iter()
                .map(|result| (&result.document_id, result.score))
                .collect::<Vec<_>>(),
            differently_cased
                .iter()
                .map(|result| (&result.document_id, result.score))
                .collect::<Vec<_>>(),
            "query casing changed the production-model ranking"
        );
    }

    #[test]
    fn a_pre_model_scoped_index_is_retired_rather_than_reused() {
        let directory = TestDirectory::new("legacy-layout");
        let worker = DeveloperWorker::open(&directory.0, None).expect("developer worker");
        let model_directory = fixture_index_directory(&directory.0);
        drop(worker);

        // Recreate the task 0190 layout: one catalog and index directly beneath
        // the data root, with no model scoping.
        std::fs::rename(
            model_directory.join("catalog.sqlite"),
            directory.0.join("catalog.sqlite"),
        )
        .expect("legacy catalog");
        std::fs::rename(model_directory.join("zvec"), directory.0.join("zvec"))
            .expect("legacy index");
        std::fs::remove_dir_all(directory.0.join("indexes")).expect("model-scoped indexes");

        let worker = DeveloperWorker::open(&directory.0, None).expect("reopened developer worker");
        drop(worker);

        let retired = directory.0.join("superseded-flat-index");
        assert!(retired.join("catalog.sqlite").is_file());
        assert!(retired.join("zvec").is_dir());
        assert!(!directory.0.join("catalog.sqlite").exists());
        assert!(!directory.0.join("zvec").exists());
        assert!(
            fixture_index_directory(&directory.0)
                .join("catalog.sqlite")
                .is_file()
        );
    }

    #[test]
    fn model_migration_reset_removes_a_previously_used_models_stale_index() {
        let directory = TestDirectory::new("model-reset");
        let worker = DeveloperWorker::open(&directory.0, None).expect("developer worker");
        let model_directory = fixture_index_directory(&directory.0);
        drop(worker);
        std::fs::write(model_directory.join("stale-content"), b"revoked document")
            .expect("stale marker");

        let mut other_model =
            DeveloperModel::resolve(None, &directory.0.join("other-model")).expect("other model");
        other_model.identity.model_id = "procyon.dev.other-embedding".into();
        other_model.identity.model_revision = "other-revision".into();
        prepare_active_model_index(&directory.0, &other_model).expect("activate other model");
        drop(DeveloperWorker::open(&directory.0, None).expect("reactivated original model"));

        assert!(!model_directory.join("stale-content").exists());
        assert!(model_directory.join("catalog.sqlite").is_file());
        assert!(model_directory.join("zvec").is_dir());
    }

    #[test]
    fn legacy_converter_index_is_reset_once_then_rebuilt_content_is_preserved() {
        let directory = TestDirectory::new("converter-reset");
        drop(DeveloperWorker::open(&directory.0, None).expect("developer worker"));
        let model_directory = fixture_index_directory(&directory.0);
        std::fs::write(model_directory.join("baseline-content"), b"legacy chunks")
            .expect("legacy content");
        std::fs::write(
            directory.0.join("active-model-index"),
            format!("{DEVELOPMENT_MODEL_ID}\n{DEVELOPMENT_MODEL_REVISION}\n"),
        )
        .expect("legacy active-model marker");

        drop(DeveloperWorker::open(&directory.0, None).expect("migrated worker"));

        assert!(!model_directory.join("baseline-content").exists());
        std::fs::write(model_directory.join("docling-content"), b"rebuilt chunks")
            .expect("rebuilt content");
        drop(DeveloperWorker::open(&directory.0, None).expect("replacement worker"));

        assert!(model_directory.join("docling-content").is_file());
    }

    #[test]
    fn developer_manifest_identifies_the_docling_first_pipeline() {
        let manifest = developer_manifest(&development_embedding_identity());
        assert_eq!(
            manifest.converter_version,
            DEFAULT_CONVERTER_PIPELINE_VERSION
        );
        assert_eq!(
            manifest.embedding_preprocessing,
            EMBEDDING_PREPROCESSING_VERSION
        );
    }

    #[test]
    fn case_folding_policy_change_resets_the_embedding_index() {
        let directory = TestDirectory::new("casefold-reset");
        drop(DeveloperWorker::open(&directory.0, None).expect("developer worker"));
        let model_directory = fixture_index_directory(&directory.0);
        std::fs::write(
            model_directory.join("case-sensitive-content"),
            b"legacy vectors",
        )
        .expect("legacy content");
        std::fs::write(
            directory.0.join("active-model-index"),
            format!(
                "{DEVELOPMENT_MODEL_ID}\n{DEVELOPMENT_MODEL_REVISION}\n{DEFAULT_CONVERTER_PIPELINE_VERSION}\n"
            ),
        )
        .expect("pre-casefold active-model marker");

        drop(DeveloperWorker::open(&directory.0, None).expect("case-folded worker"));

        assert!(!model_directory.join("case-sensitive-content").exists());
        assert!(model_directory.join("catalog.sqlite").is_file());
        assert!(model_directory.join("zvec").is_dir());
    }

    #[test]
    fn pending_reindex_marker_restarts_an_interrupted_same_model_rebuild() {
        let directory = TestDirectory::new("pending-model-reset");
        drop(DeveloperWorker::open(&directory.0, None).expect("developer worker"));
        let model_directory = fixture_index_directory(&directory.0);
        std::fs::write(model_directory.join("partial-content"), b"partial rebuild")
            .expect("partial marker");
        std::fs::write(directory.0.join("model-reindex-pending"), b"pending\n")
            .expect("pending reindex");

        drop(DeveloperWorker::open(&directory.0, None).expect("retried worker"));

        assert!(!model_directory.join("partial-content").exists());
        assert!(model_directory.join("catalog.sqlite").is_file());
        assert!(model_directory.join("zvec").is_dir());
    }

    #[test]
    fn pending_reindex_generation_clears_only_the_first_worker_launch() {
        let directory = TestDirectory::new("pending-model-reset-once");
        drop(DeveloperWorker::open(&directory.0, None).expect("developer worker"));
        let model_directory = fixture_index_directory(&directory.0);
        std::fs::write(
            directory.0.join("model-reindex-pending"),
            b"migration-generation\n",
        )
        .expect("pending reindex");

        drop(DeveloperWorker::open(&directory.0, None).expect("first reindex worker"));
        std::fs::write(
            model_directory.join("completed-root"),
            b"content rebuilt before worker restart",
        )
        .expect("rebuilt content");
        drop(DeveloperWorker::open(&directory.0, None).expect("replacement reindex worker"));

        assert!(model_directory.join("completed-root").is_file());
    }

    #[test]
    fn reopen_rejects_a_catalog_with_a_different_development_manifest() {
        let directory = TestDirectory::new("manifest-mismatch");
        let worker = DeveloperWorker::open(&directory.0, None).expect("developer worker");
        let model_directory = fixture_index_directory(&directory.0);
        drop(worker);
        let catalog = SemanticCatalog::open(model_directory.join("catalog.sqlite"))
            .expect("developer catalog");
        let mut incompatible = developer_manifest(&development_embedding_identity());
        incompatible.model_revision = "different-development-revision".into();
        catalog
            .register_library("tenant-other", "library-other", &incompatible)
            .expect("incompatible fixture library");
        drop(catalog);

        assert!(matches!(
            DeveloperWorker::open(&directory.0, None),
            Err(DeveloperBundleError::Catalog(
                crate::semantic_storage::StorageError::MigrationRequired { .. }
            ))
        ));
    }

    /// Rewrites every registered manifest exactly as an older worker left it.
    fn rewrite_registered_manifests(
        model_directory: &Path,
        rewrite: impl Fn(&mut LibraryIndexManifest),
    ) {
        let connection =
            rusqlite::Connection::open(model_directory.join("catalog.sqlite")).expect("catalog");
        let rows = connection
            .prepare("SELECT tenant_id, library_id, manifest_json FROM libraries")
            .expect("libraries")
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .expect("library rows")
            .collect::<Result<Vec<_>, _>>()
            .expect("library rows");
        assert!(!rows.is_empty(), "fixture must register a library");
        for (tenant_id, library_id, manifest_json) in rows {
            let mut manifest: LibraryIndexManifest =
                serde_json::from_str(&manifest_json).expect("manifest");
            rewrite(&mut manifest);
            connection
                .execute(
                    "UPDATE libraries SET manifest_json = ?3
                     WHERE tenant_id = ?1 AND library_id = ?2",
                    rusqlite::params![
                        tenant_id,
                        library_id,
                        serde_json::to_string(&manifest).expect("manifest json")
                    ],
                )
                .expect("rewrite manifest");
        }
    }

    fn ingest_and_wait(
        ingestion: &Arc<dyn WorkerIngestionBackend>,
        document_id: &str,
        content: &[u8],
    ) {
        let job_id = ingestion
            .enqueue(
                WorkerIngestionInput {
                    job_id: format!("job-{document_id}"),
                    tenant_id: "tenant-upgrade".into(),
                    library_id: "library-upgrade".into(),
                    document_id: document_id.into(),
                    media_type: "text/plain".into(),
                    pdf_images_consented: false,
                    metadata: BTreeMap::from([
                        ("occurrence_id".into(), format!("occurrence-{document_id}")),
                        ("source_id".into(), format!("source-{document_id}")),
                        ("root_id".into(), "root-upgrade".into()),
                        ("modified_at_ms".into(), "1".into()),
                    ]),
                    content: content.to_vec(),
                    #[cfg(feature = "experimental-large-pdf")]
                    pdf_text: None,
                },
                CancellationToken::new(),
            )
            .expect("enqueue");
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let job = ingestion
                .job("tenant-upgrade", "library-upgrade", &job_id)
                .expect("job")
                .expect("registered job");
            if job.state == IngestionState::Completed {
                return;
            }
            assert_ne!(job.state, IngestionState::Failed, "{:?}", job.error);
            assert!(std::time::Instant::now() < deadline, "ingestion timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn upgrade_query(query: &Arc<dyn WorkerQueryBackend>) -> Vec<String> {
        query
            .query(
                WorkerQueryInput {
                    tenant_id: "tenant-upgrade".into(),
                    library_id: "library-upgrade".into(),
                    query: "orchard harvest".into(),
                    intent: fm_semantic_protocol::v1::QueryIntent::Search,
                    concept_query: None,
                    maximum_results: 10,
                },
                &CancellationToken::new(),
            )
            .expect("query")
            .into_iter()
            .map(|result| result.document_id)
            .collect()
    }

    fn index_built_by_previous_pipeline(name: &str) -> (TestDirectory, PathBuf) {
        let directory = TestDirectory::new(name);
        let worker = DeveloperWorker::open(&directory.0, None).expect("developer worker");
        let (ingestion, query) = worker.backends();
        ingest_and_wait(&ingestion, "document-stale", b"Orchard harvest notes.");
        assert_eq!(upgrade_query(&query), ["document-stale"]);
        drop((ingestion, query, worker));
        let model_directory = fixture_index_directory(&directory.0);
        // The exact identities v0.5.0-2 recorded before the converter and
        // chunker contracts advanced.
        rewrite_registered_manifests(&model_directory, |manifest| {
            manifest.converter_version = "docling-pdf/1036000+baseline/2".into();
            manifest.chunker_version = "structural/3".into();
        });
        std::fs::write(
            model_directory.join("stale-derived-content"),
            b"old pipeline",
        )
        .expect("stale marker");
        (directory, model_directory)
    }

    #[test]
    fn worker_upgrade_discards_an_index_built_by_a_superseded_pipeline_and_reindexes() {
        let (directory, model_directory) = index_built_by_previous_pipeline("superseded-pipeline");

        let upgraded = DeveloperWorker::open(&directory.0, None)
            .expect("an upgraded worker must start instead of failing on stale pipeline records");

        assert!(!model_directory.join("stale-derived-content").exists());
        let (ingestion, query) = upgraded.backends();
        assert!(
            upgrade_query(&query).is_empty(),
            "records from the superseded pipeline must never answer queries"
        );
        ingest_and_wait(&ingestion, "document-fresh", b"Orchard harvest notes.");
        assert_eq!(upgrade_query(&query), ["document-fresh"]);
        drop((ingestion, query, upgraded));
        let reopened = DeveloperWorker::open(&directory.0, None).expect("reopen after reindex");
        let (_, query) = reopened.backends();
        assert_eq!(
            upgrade_query(&query),
            ["document-fresh"],
            "a compatible rebuilt index is preserved across restarts"
        );
    }

    #[test]
    fn pipeline_recovery_finishes_an_interrupted_discard_without_touching_the_active_index() {
        let directory = TestDirectory::new("superseded-pipeline-resume");
        drop(DeveloperWorker::open(&directory.0, None).expect("developer worker"));
        let model_directory = fixture_index_directory(&directory.0);
        std::fs::write(model_directory.join("keep-me"), b"current").expect("current marker");
        let mut retired = model_directory.file_name().expect("name").to_owned();
        retired.push(".superseded-pipeline");
        let retired = model_directory.with_file_name(retired);
        std::fs::create_dir_all(retired.join("zvec")).expect("interrupted discard");
        std::fs::write(retired.join("catalog.sqlite"), b"partial").expect("leftover");

        drop(DeveloperWorker::open(&directory.0, None).expect("resumed worker"));

        assert!(!retired.exists(), "the interrupted discard is completed");
        assert!(model_directory.join("keep-me").is_file());
    }

    #[test]
    fn pipeline_recovery_never_discards_a_different_embedding_space() {
        let (directory, model_directory) =
            index_built_by_previous_pipeline("superseded-pipeline-model");
        rewrite_registered_manifests(&model_directory, |manifest| {
            manifest.tokenizer = "different-tokenizer".into();
        });

        assert!(matches!(
            DeveloperWorker::open(&directory.0, None),
            Err(DeveloperBundleError::Catalog(
                crate::semantic_storage::StorageError::MigrationRequired { .. }
            ))
        ));
        assert!(
            model_directory.join("stale-derived-content").is_file(),
            "an embedding-space mismatch fails closed and keeps the index for inspection"
        );
    }

    #[test]
    fn pipeline_recovery_reports_only_rebuildable_fields_as_discardable() {
        let directory = TestDirectory::new("superseded-pipeline-unit");
        let model_directory = directory.0.join("indexes").join("model");
        std::fs::create_dir_all(&model_directory).expect("model directory");
        let expected = developer_manifest(&development_embedding_identity());
        assert!(
            !discard_superseded_pipeline_index(&directory.0, &model_directory, &expected)
                .expect("empty"),
            "a missing catalog is a fresh index, not a recovery"
        );
        let catalog =
            SemanticCatalog::open(model_directory.join("catalog.sqlite")).expect("catalog");
        catalog
            .register_library("tenant", "library", &expected)
            .expect("compatible library");
        drop(catalog);
        assert!(
            !discard_superseded_pipeline_index(&directory.0, &model_directory, &expected)
                .expect("same")
        );
        assert!(model_directory.is_dir());

        rewrite_registered_manifests(&model_directory, |manifest| {
            manifest.zvec_schema_version += 1;
        });
        assert!(
            !discard_superseded_pipeline_index(&directory.0, &model_directory, &expected)
                .expect("zvec"),
            "Zvec schema changes keep using the in-place derived-index rebuild"
        );

        rewrite_registered_manifests(&model_directory, |manifest| {
            manifest.zvec_schema_version = expected.zvec_schema_version;
            manifest.embedding_preprocessing = "preserve-case/1".into();
        });
        assert!(
            discard_superseded_pipeline_index(&directory.0, &model_directory, &expected)
                .expect("stale")
        );
        assert!(!model_directory.exists());
    }
}
