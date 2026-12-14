//! Experimental offline CPU inference for the pinned multimodal checkpoint.

use std::fs::File;
use std::path::Path;
#[cfg(all(target_os = "macos", feature = "gemma-metal"))]
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use fm_metadata::{VideoSamplingError, sample_video_frames_cancellable};
use lattice_model_embeddinggemma2::image::EmbeddingGemma2Rgb8Image;
#[cfg(all(target_os = "macos", feature = "gemma-metal"))]
use lattice_model_embeddinggemma2::metal::MetalEmbeddingGemma2State;
use lattice_model_embeddinggemma2::model::{EmbeddingGemma2Model, EmbeddingGemma2Part};
use tokenizers::Tokenizer;
use tokio_util::sync::CancellationToken;

use crate::gemma_audio::{GemmaAudioError, GemmaAudioTower};
use crate::gemma_audio_decode::{AudioDecodeError, decode_audio_16k_cancellable};
use crate::gemma_audio_features::{GemmaAudioFeatureExtractor, GemmaAudioFeaturesError};
use crate::gemma_compute::GemmaCompute;
use crate::gemma_fusion::{GemmaFusionEncoder, GemmaFusionError};
use crate::gemma_multimodal::{GemmaModality, GemmaProjection, GemmaProjectionError};
use crate::gemma_probe::{GemmaProbeError, GemmaTextTask};
use crate::gemma_vision::{GemmaVisionError, GemmaVisionTower};
use crate::gemma_visual::{
    GemmaVisualError, VisualKind, decode_rgb8_bounded, prepare_frame_cancellable,
    validate_processor_config_file,
};

pub use crate::gemma_launch::{GemmaMedia, GemmaNativeFiles};

/// Which compute a text embedding runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GemmaTextLane {
    /// The encoder's own compute: the GPU when opened with Metal, otherwise the CPU.
    Preferred,
    /// The CPU, even when the encoder also has a GPU.
    Cpu,
}

/// A video embedding and the sampled source timestamps that support it.
pub struct GemmaVideoEmbedding {
    /// Unit-length vector with the selected embedding dimension.
    pub vector: Vec<f32>,
    /// Presentation timestamps, in milliseconds, for every retained frame.
    pub timestamps_ms: Vec<u64>,
}

/// Native text and optional media encoder.
///
/// Text and still images run on the upstream Lattice EmbeddingGemma 2 model, which keeps the
/// whole forward pass resident on the GPU when Metal is selected. Audio and video need the
/// fusion encoder and towers owned here, so those are loaded only when the consent asks for
/// them.
pub struct GemmaNativeEncoder {
    compute: GemmaCompute,
    upstream: EmbeddingGemma2Model,
    /// Link directory the upstream model may reopen weights from after loading; it must
    /// outlive the model.
    _upstream_staging: Option<tempfile::TempDir>,
    #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
    upstream_metal: Option<Mutex<MetalEmbeddingGemma2State>>,
    upstream_gpu_passes: AtomicUsize,
    language: Option<GemmaFusionEncoder>,
    vision: Option<(GemmaVisionTower, GemmaProjection)>,
    audio: Option<(GemmaAudioFeatureExtractor, GemmaAudioTower, GemmaProjection)>,
    media: GemmaMedia,
    dimensions: usize,
    bos: u32,
    eos: u32,
    boi: u32,
    eoi: u32,
    boa: u32,
    eoa: u32,
    image_id: u32,
    video_id: u32,
    audio_id: u32,
}

impl GemmaNativeEncoder {
    /// Media towers enabled at construction.
    #[must_use]
    pub const fn media(&self) -> GemmaMedia {
        self.media
    }
    /// Selected Matryoshka embedding width.
    #[must_use]
    pub const fn dimensions(&self) -> usize {
        self.dimensions
    }

    /// Whether this worker initialized a Metal compute backend.
    #[must_use]
    pub(crate) fn uses_metal_compute(&self) -> bool {
        self.compute.uses_metal()
    }

    /// GPU work actually executed: upstream whole-model Metal passes plus FP32 GEMM dispatches
    /// made by the audio/video fusion path.
    #[must_use]
    pub fn metal_dispatches(&self) -> usize {
        self.compute.dispatches() + self.upstream_gpu_passes.load(Ordering::Relaxed)
    }

    /// Explicit local-only Metal probe.
    #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
    pub fn open_metal(
        directory: &Path,
        dimensions: usize,
        media: GemmaMedia,
    ) -> Result<Self, GemmaNativeError> {
        Self::open_metal_files(
            &GemmaNativeFiles::from_directory(directory),
            dimensions,
            media,
        )
    }

    /// Load host-verified original files for a macOS Metal worker.
    #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
    pub fn open_metal_files(
        files: &GemmaNativeFiles,
        dimensions: usize,
        media: GemmaMedia,
    ) -> Result<Self, GemmaNativeError> {
        let compute = GemmaCompute::metal().ok_or(GemmaNativeError::MetalUnavailable)?;
        Self::open_files_with_compute(files, dimensions, media, compute)
    }

    /// Load the pinned local BF16/F32 checkpoint for FP32 CPU inference.
    pub fn open(
        directory: &Path,
        dimensions: usize,
        media: GemmaMedia,
    ) -> Result<Self, GemmaNativeError> {
        Self::open_files(
            &GemmaNativeFiles::from_directory(directory),
            dimensions,
            media,
        )
    }

    /// Load the original pinned model files at independent verified paths, offline.
    pub fn open_files(
        files: &GemmaNativeFiles,
        dimensions: usize,
        media: GemmaMedia,
    ) -> Result<Self, GemmaNativeError> {
        Self::open_files_with_compute(files, dimensions, media, GemmaCompute::Cpu)
    }

    fn open_files_with_compute(
        files: &GemmaNativeFiles,
        dimensions: usize,
        media: GemmaMedia,
        compute: GemmaCompute,
    ) -> Result<Self, GemmaNativeError> {
        if ![128, 256, 512, 768].contains(&dimensions) {
            return Err(GemmaNativeError::Input("unsupported embedding dimension"));
        }
        let config: serde_json::Value = serde_json::from_reader(File::open(&files.config)?)?;
        let id = |name: &str| {
            config[name]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or(GemmaNativeError::Input("missing media token ID"))
        };
        let text_id = |name: &str| {
            config["text_config"][name]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or(GemmaNativeError::Input("missing text token ID"))
        };
        let bos = text_id("bos_token_id")?;
        let eos = text_id("eos_token_id")?;
        let boi = id("boi_token_id")?;
        let eoi = id("eoi_token_id")?;
        let boa = id("boa_token_id")?;
        let image_id = id("image_token_id")?;
        let video_id = id("video_token_id")?;
        let audio_id = id("audio_token_id")?;
        let tokenizer =
            Tokenizer::from_file(&files.tokenizer).map_err(GemmaNativeError::Tokenizer)?;
        let eoa = tokenizer
            .token_to_id("<audio|>")
            .ok_or(GemmaNativeError::Input("missing end-of-audio token"))?;
        let (upstream, upstream_staging) = open_upstream(files)?;
        #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
        let upstream_metal = if compute.uses_metal() {
            Some(Mutex::new(
                MetalEmbeddingGemma2State::new(&upstream)
                    .map_err(|_| GemmaNativeError::MetalUnavailable)?,
            ))
        } else {
            None
        };
        let language = if media.audio || media.video {
            Some(GemmaFusionEncoder::open_files_with_compute(
                &files.config,
                &files.weights,
                compute.clone(),
            )?)
        } else {
            None
        };
        let vision = if media.video {
            validate_processor_config_file(&files.visual_processor)?;
            Some((
                GemmaVisionTower::open_files_with_compute(
                    &files.config,
                    &files.weights,
                    compute.clone(),
                )?,
                GemmaProjection::open_files_with_compute(
                    &files.config,
                    &files.weights,
                    GemmaModality::Vision,
                    compute.clone(),
                )?,
            ))
        } else {
            None
        };
        let audio = if media.audio {
            Some((
                GemmaAudioFeatureExtractor::open_file(&files.audio_processor)?,
                GemmaAudioTower::open_files(&files.config, &files.weights)?,
                GemmaProjection::open_files(&files.config, &files.weights, GemmaModality::Audio)?,
            ))
        } else {
            None
        };
        Ok(Self {
            compute,
            upstream,
            _upstream_staging: upstream_staging,
            #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
            upstream_metal,
            upstream_gpu_passes: AtomicUsize::new(0),
            language,
            vision,
            audio,
            media,
            dimensions,
            bos,
            eos,
            boi,
            eoi,
            boa,
            eoa,
            image_id,
            video_id,
            audio_id,
        })
    }

    /// Embed a model-formatted text query or titled document.
    pub fn encode_text(
        &self,
        task: GemmaTextTask,
        text: &str,
        title: Option<&str>,
    ) -> Result<Vec<f32>, GemmaNativeError> {
        self.encode_text_cancellable(task, text, title, &CancellationToken::new())
    }

    /// Embed a text query or document while honoring cancellation.
    ///
    /// Runs on the GPU when this encoder was opened with Metal, otherwise on the CPU.
    pub fn encode_text_cancellable(
        &self,
        task: GemmaTextTask,
        text: &str,
        title: Option<&str>,
        cancellation: &CancellationToken,
    ) -> Result<Vec<f32>, GemmaNativeError> {
        self.encode_text_on(GemmaTextLane::Preferred, task, text, title, cancellation)
    }

    /// Embed a text query or document on a chosen compute lane.
    ///
    /// [`GemmaTextLane::Cpu`] bypasses Metal, so a caller can keep the GPU and several CPU
    /// threads busy at once. Both lanes agree within the parity tolerance of the CPU reference.
    pub fn encode_text_on(
        &self,
        lane: GemmaTextLane,
        task: GemmaTextTask,
        text: &str,
        title: Option<&str>,
        cancellation: &CancellationToken,
    ) -> Result<Vec<f32>, GemmaNativeError> {
        if cancellation.is_cancelled() {
            return Err(GemmaNativeError::Cancelled);
        }
        let formatted = task.format(text, title)?;
        let ids = self.upstream.tokenize(&formatted)?;
        if cancellation.is_cancelled() {
            return Err(GemmaNativeError::Cancelled);
        }
        #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
        if lane == GemmaTextLane::Preferred
            && let Some(state) = &self.upstream_metal
        {
            let mut state = state.lock().map_err(|_| GemmaNativeError::Poisoned)?;
            let mut vectors =
                self.upstream
                    .encode_ids_at_widths_metal(&mut state, &ids, &[self.dimensions])?;
            self.upstream_gpu_passes.fetch_add(1, Ordering::Relaxed);
            return vectors
                .pop()
                .ok_or(GemmaNativeError::Input("empty embedding"));
        }
        #[cfg(not(all(target_os = "macos", feature = "gemma-metal")))]
        let _ = lane;
        let mut vectors = self
            .upstream
            .encode_ids_at_widths(&ids, &[self.dimensions])?;
        vectors
            .pop()
            .ok_or(GemmaNativeError::Input("empty embedding"))
    }

    /// Embed a standalone bounded PNG or JPEG image.
    pub fn encode_image(&self, encoded: &[u8]) -> Result<Vec<f32>, GemmaNativeError> {
        self.encode_image_cancellable(encoded, &CancellationToken::new())
    }

    /// Embed an image while honoring the owning job's cancellation.
    pub fn encode_image_cancellable(
        &self,
        encoded: &[u8],
        cancellation: &CancellationToken,
    ) -> Result<Vec<f32>, GemmaNativeError> {
        if cancellation.is_cancelled() {
            return Err(GemmaNativeError::Cancelled);
        }
        if !self.media.images {
            return Err(GemmaNativeError::Input("image embedding is disabled"));
        }
        let rgb = decode_rgb8_bounded(encoded, &|| cancellation.is_cancelled())?;
        let image = EmbeddingGemma2Rgb8Image::new(
            rgb.width() as usize,
            rgb.height() as usize,
            rgb.into_raw(),
        )?;
        let parts = [EmbeddingGemma2Part::Image(image)];
        let widths = [self.dimensions];
        let mut cancelled = || cancellation.is_cancelled();
        #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
        let encoding = if let Some(state) = &self.upstream_metal {
            let mut state = state.lock().map_err(|_| GemmaNativeError::Poisoned)?;
            let (encoding, _) = self.upstream.encode_parts_at_widths_metal(
                &mut state,
                &parts,
                &widths,
                &mut cancelled,
            )?;
            self.upstream_gpu_passes.fetch_add(1, Ordering::Relaxed);
            encoding
        } else {
            self.upstream
                .encode_parts_at_widths(&parts, &widths, &mut cancelled)?
        };
        #[cfg(not(all(target_os = "macos", feature = "gemma-metal")))]
        let encoding = self
            .upstream
            .encode_parts_at_widths(&parts, &widths, &mut cancelled)?;
        if cancellation.is_cancelled() {
            return Err(GemmaNativeError::Cancelled);
        }
        encoding
            .embeddings
            .into_iter()
            .next()
            .ok_or(GemmaNativeError::Input("empty embedding"))
    }

    /// Embed up to 32 timestamped, already decoded video frames. The caller
    /// owns source-authoritative sampling, decoding, and temporal evidence.
    pub fn encode_video_frames(
        &self,
        frames: &[(&[u8], u64)],
    ) -> Result<Vec<f32>, GemmaNativeError> {
        self.encode_video_frames_cancellable(frames, &CancellationToken::new())
    }

    /// Embed timestamped frames while honoring the owning job's cancellation.
    pub fn encode_video_frames_cancellable(
        &self,
        frames: &[(&[u8], u64)],
        cancellation: &CancellationToken,
    ) -> Result<Vec<f32>, GemmaNativeError> {
        if cancellation.is_cancelled() {
            return Err(GemmaNativeError::Cancelled);
        }
        if !self.media.video {
            return Err(GemmaNativeError::Input("video embedding is disabled"));
        }
        if frames.is_empty()
            || frames.len() > 32
            || frames.iter().map(|(bytes, _)| bytes.len()).sum::<usize>() > 64 * 1024 * 1024
            || frames
                .windows(2)
                .any(|pair| pair[1].1 / 1_000 <= pair[0].1 / 1_000)
        {
            return Err(GemmaNativeError::Input("invalid sampled video frames"));
        }
        let mut ids = vec![self.bos];
        let mut replacements = Vec::new();
        for &(encoded, _) in frames {
            self.append_frame(
                encoded,
                VisualKind::VideoFrame,
                &mut ids,
                &mut replacements,
                cancellation,
            )?;
        }
        ids.push(self.eos);
        self.fuse(&ids, &replacements, cancellation)
    }

    /// Decode and embed a bounded H.264-in-MP4/MOV clip at up to one frame per second.
    pub fn encode_h264_video(&self, bytes: &[u8]) -> Result<GemmaVideoEmbedding, GemmaNativeError> {
        self.encode_h264_video_cancellable(bytes, &CancellationToken::new())
    }

    /// Decode, sample, and embed a bounded clip while honoring cancellation.
    pub fn encode_h264_video_cancellable(
        &self,
        bytes: &[u8],
        cancellation: &CancellationToken,
    ) -> Result<GemmaVideoEmbedding, GemmaNativeError> {
        if cancellation.is_cancelled() {
            return Err(GemmaNativeError::Cancelled);
        }
        if !self.media.video {
            return Err(GemmaNativeError::Input("video embedding is disabled"));
        }
        let frames = sample_video_frames_cancellable(bytes, || cancellation.is_cancelled())?;
        let references: Vec<_> = frames
            .iter()
            .map(|frame| (frame.bytes.as_slice(), frame.timestamp_ms))
            .collect();
        let vector = self.encode_video_frames_cancellable(&references, cancellation)?;
        Ok(GemmaVideoEmbedding {
            vector,
            timestamps_ms: frames.iter().map(|frame| frame.timestamp_ms).collect(),
        })
    }

    /// Embed at most 30 seconds of decoded, normalized mono 16-kHz PCM.
    pub fn encode_audio_pcm16k(&self, pcm: &[f32]) -> Result<Vec<f32>, GemmaNativeError> {
        self.encode_audio_pcm16k_cancellable(pcm, &CancellationToken::new())
    }

    /// Embed bounded PCM while honoring cancellation throughout preprocessing and inference.
    pub fn encode_audio_pcm16k_cancellable(
        &self,
        pcm: &[f32],
        cancellation: &CancellationToken,
    ) -> Result<Vec<f32>, GemmaNativeError> {
        if cancellation.is_cancelled() {
            return Err(GemmaNativeError::Cancelled);
        }
        let (extractor, tower, projection) = self
            .audio
            .as_ref()
            .ok_or(GemmaNativeError::Input("audio embedding is disabled"))?;
        let features =
            extractor.extract_pcm16k_cancellable(pcm, pcm.len(), || cancellation.is_cancelled())?;
        let tokens = tower.encode_features_cancellable(
            &features.features,
            features.frame_count,
            features.valid_frames,
            cancellation,
        )?;
        let mut ids = vec![self.bos, self.boa];
        let mut replacements = Vec::with_capacity(tokens.len());
        for token in tokens {
            if cancellation.is_cancelled() {
                return Err(GemmaNativeError::Cancelled);
            }
            replacements.push(projection.project(&token)?);
            ids.push(self.audio_id);
        }
        ids.extend([self.eoa, self.eos]);
        self.fuse(&ids, &replacements, cancellation)
    }

    /// Decode a bounded WAV, FLAC, MP3, or M4A/AAC file before embedding.
    pub fn encode_audio_file(&self, encoded: &[u8]) -> Result<Vec<f32>, GemmaNativeError> {
        self.encode_audio_file_cancellable(encoded, &CancellationToken::new())
    }

    /// Decode and embed bounded audio while honoring cancellation.
    pub fn encode_audio_file_cancellable(
        &self,
        encoded: &[u8],
        cancellation: &CancellationToken,
    ) -> Result<Vec<f32>, GemmaNativeError> {
        if cancellation.is_cancelled() {
            return Err(GemmaNativeError::Cancelled);
        }
        if !self.media.audio {
            return Err(GemmaNativeError::Input("audio embedding is disabled"));
        }
        let pcm = decode_audio_16k_cancellable(encoded, || cancellation.is_cancelled())?;
        self.encode_audio_pcm16k_cancellable(&pcm, cancellation)
    }

    fn append_frame(
        &self,
        encoded: &[u8],
        kind: VisualKind,
        ids: &mut Vec<u32>,
        replacements: &mut Vec<Vec<f32>>,
        cancellation: &CancellationToken,
    ) -> Result<(), GemmaNativeError> {
        if cancellation.is_cancelled() {
            return Err(GemmaNativeError::Cancelled);
        }
        let (tower, projection) = self
            .vision
            .as_ref()
            .ok_or(GemmaNativeError::Input("vision encoder is disabled"))?;
        let prepared = prepare_frame_cancellable(encoded, kind, || cancellation.is_cancelled())?;
        let tokens = tower.encode_patches_cancellable(
            &prepared.pixels,
            &prepared.positions,
            prepared.valid_patches,
            cancellation,
        )?;
        if tokens.len() != prepared.soft_tokens {
            return Err(GemmaNativeError::Input("vision soft-token count mismatch"));
        }
        ids.push(self.boi);
        for token in tokens {
            if cancellation.is_cancelled() {
                return Err(GemmaNativeError::Cancelled);
            }
            replacements.push(projection.project(&token)?);
            ids.push(match kind {
                VisualKind::Image => self.image_id,
                VisualKind::VideoFrame => self.video_id,
            });
        }
        ids.push(self.eoi);
        Ok(())
    }

    fn fuse(
        &self,
        ids: &[u32],
        tokens: &[Vec<f32>],
        cancellation: &CancellationToken,
    ) -> Result<Vec<f32>, GemmaNativeError> {
        if cancellation.is_cancelled() {
            return Err(GemmaNativeError::Cancelled);
        }
        let replacements: Vec<_> = ids
            .iter()
            .enumerate()
            .filter(|(_, id)| [self.image_id, self.video_id, self.audio_id].contains(id))
            .zip(tokens)
            .map(|((position, _), token)| (position, token.as_slice()))
            .collect();
        if replacements.len() != tokens.len() {
            return Err(GemmaNativeError::Input("media token count mismatch"));
        }
        let language = self
            .language
            .as_ref()
            .ok_or(GemmaNativeError::Input("fusion encoder is not loaded"))?;
        Ok(language.encode_cancellable(ids, &replacements, self.dimensions, cancellation)?)
    }
}

/// Loads the upstream model from independently located verified files.
///
/// Upstream loads from a directory with canonical names, so files that do not already share
/// one are exposed through a private staging directory of links; the weights stay memory
/// mapped from their original location.
fn open_upstream(
    files: &GemmaNativeFiles,
) -> Result<(EmbeddingGemma2Model, Option<tempfile::TempDir>), GemmaNativeError> {
    let canonical = |path: &Path, name: &str| path.file_name().is_some_and(|value| value == name);
    let shared = files.weights.parent().filter(|directory| {
        canonical(&files.weights, "model.safetensors")
            && canonical(&files.config, "config.json")
            && canonical(&files.tokenizer, "tokenizer.json")
            && files.config.parent() == Some(*directory)
            && files.tokenizer.parent() == Some(*directory)
    });
    if let Some(directory) = shared {
        return Ok((EmbeddingGemma2Model::from_model_dir(directory)?, None));
    }
    let staging = tempfile::tempdir()?;
    for (source, name) in [
        (&files.weights, "model.safetensors"),
        (&files.config, "config.json"),
        (&files.tokenizer, "tokenizer.json"),
    ] {
        link_file(&std::fs::canonicalize(source)?, &staging.path().join(name))?;
    }
    let model = EmbeddingGemma2Model::from_model_dir(staging.path())?;
    Ok((model, Some(staging)))
}

#[cfg(unix)]
fn link_file(source: &Path, target: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(source, target)
}

#[cfg(windows)]
fn link_file(source: &Path, target: &Path) -> std::io::Result<()> {
    std::fs::hard_link(source, target)
        .or_else(|_| std::os::windows::fs::symlink_file(source, target))
}

/// Rejected native checkpoint, media input, or inference result.
#[derive(Debug, thiserror::Error)]
pub enum GemmaNativeError {
    /// The owning job no longer permits inference.
    #[error("Gemma inference cancelled")]
    Cancelled,
    /// No Metal device supports the required FP32 GEMM path.
    #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
    #[error("Metal FP32 GEMM is unavailable")]
    MetalUnavailable,
    /// Checkpoint file could not be read.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Checkpoint configuration is invalid JSON.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// Media or dimension is disabled or invalid.
    #[error("invalid native Gemma input: {0}")]
    Input(&'static str),
    /// Source video could not be safely decoded and sampled.
    #[error(transparent)]
    Video(VideoSamplingError),
    /// Local tokenizer could not be read or used.
    #[error("Gemma tokenization failed: {0}")]
    Tokenizer(Box<dyn std::error::Error + Send + Sync>),
    /// Text prompt cannot be formatted for this task.
    #[error(transparent)]
    Prompt(#[from] GemmaProbeError),
    /// Visual decoding or preprocessing failed.
    #[error(transparent)]
    Visual(GemmaVisualError),
    /// Vision inference failed.
    #[error(transparent)]
    Vision(GemmaVisionError),
    /// Audio preprocessing failed.
    #[error(transparent)]
    AudioFeatures(GemmaAudioFeaturesError),
    /// Audio source decoding or resampling failed.
    #[error(transparent)]
    AudioDecode(AudioDecodeError),
    /// Audio inference failed.
    #[error(transparent)]
    Audio(GemmaAudioError),
    /// Projection failed.
    #[error(transparent)]
    Projection(#[from] GemmaProjectionError),
    /// Language-model fusion failed.
    #[error(transparent)]
    Fusion(GemmaFusionError),
    /// The upstream text/image model failed.
    #[error(transparent)]
    Upstream(#[from] lattice_inference::InferenceError),
    /// A previous GPU pass panicked and left the shared Metal state unusable.
    #[error("Gemma Metal state is poisoned")]
    Poisoned,
}

macro_rules! map_stage_cancellation {
    ($($error:ty => $variant:ident),+ $(,)?) => {
        $(
            impl From<$error> for GemmaNativeError {
                fn from(error: $error) -> Self {
                    match error {
                        <$error>::Cancelled => Self::Cancelled,
                        other => Self::$variant(other),
                    }
                }
            }
        )+
    };
}

map_stage_cancellation!(
    VideoSamplingError => Video,
    GemmaVisualError => Visual,
    GemmaVisionError => Vision,
    GemmaAudioFeaturesError => AudioFeatures,
    AudioDecodeError => AudioDecode,
    GemmaAudioError => Audio,
    GemmaFusionError => Fusion,
);
