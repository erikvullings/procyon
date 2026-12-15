//! Native Gemma text roles at the existing worker embedding boundary.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tokio_util::sync::CancellationToken;

use crate::embedding::{EmbeddingError, EmbeddingModelIdentity};
use crate::gemma_native::{GemmaNativeEncoder, GemmaNativeError, GemmaTextLane};
use crate::gemma_probe::GemmaTextTask;
use crate::ingestion::{DocumentEmbeddingInput, EmbeddingProvider, MediaEmbedding};

/// Case-sensitive model input, distinct from E5's case-folded cache space.
pub const GEMMA_PREPROCESSING_VERSION: &str = "preserve-case/embeddinggemma-2-v1";
const MAX_TEXT_BYTES: usize = 256 * 1024;
const CPU_PDF_IMAGE_PAGE_BUDGET: u32 = 4;

/// An explicit text intent using one shared native multimodal encoder.
pub struct GemmaTextEmbeddingProvider {
    encoder: Arc<GemmaNativeEncoder>,
    identity: EmbeddingModelIdentity,
    task: GemmaTextTask,
}

impl GemmaTextEmbeddingProvider {
    /// Binds the signed checkpoint to one model-owned text prompt.
    #[must_use]
    pub fn new(encoder: Arc<GemmaNativeEncoder>, task: GemmaTextTask) -> Self {
        let identity = EmbeddingModelIdentity {
            model_id: "google-embeddinggemma-2".to_owned(),
            model_revision: "914f7f89142e33e77833254d9c9b90c3cef7303b".to_owned(),
            tokenizer: "google/embeddinggemma-2/tokenizer@914f7f89142e33e77833254d9c9b90c3cef7303b"
                .to_owned(),
            dimensions: encoder.dimensions(),
            max_input_tokens: 8_192,
        };
        Self {
            encoder,
            identity,
            task,
        }
    }
}

impl EmbeddingProvider for GemmaTextEmbeddingProvider {
    fn identity(&self) -> &EmbeddingModelIdentity {
        &self.identity
    }

    fn cpu_pdf_image_page_budget(&self) -> Option<u32> {
        (!self.encoder.uses_metal_compute()).then_some(CPU_PDF_IMAGE_PAGE_BUDGET)
    }

    fn preprocessing_version(&self) -> &'static str {
        GEMMA_PREPROCESSING_VERSION
    }

    fn cache_input(&self, input: &str) -> String {
        input.to_owned()
    }

    fn cache_document_input(&self, title: Option<&str>, input: &str) -> String {
        if self.task == GemmaTextTask::Document {
            // The prompt, including its title, is the exact inference input.
            GemmaTextTask::Document
                .format(input, title)
                .expect("document prompts accept optional titles")
        } else {
            self.cache_input(input)
        }
    }

    fn embed_documents(
        &self,
        inputs: &[DocumentEmbeddingInput],
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        for input in inputs {
            if input.text.len() > MAX_TEXT_BYTES
                || input.title.as_ref().is_some_and(|title| title.len() > 1024)
            {
                return Err(EmbeddingError::Backend(
                    "native Gemma document input exceeds the byte limit".to_owned(),
                ));
            }
        }
        self.encode_all(inputs, cancellation, |lane, input| {
            self.encoder.encode_text_on(
                lane,
                self.task,
                &input.text,
                input.title.as_deref(),
                cancellation,
            )
        })
    }

    fn batch_hint(&self) -> usize {
        self.lane_counts()
            .total()
            .saturating_mul(CHECKPOINT_INPUTS_PER_LANE)
    }

    fn embed_media(
        &self,
        media_type: &str,
        bytes: &[u8],
        cancellation: &CancellationToken,
    ) -> Result<MediaEmbedding, EmbeddingError> {
        let (vector, sampled_timestamps_ms) = match media_type {
            "image/jpeg" | "image/png" | "image/webp" => (
                self.encoder
                    .encode_image_cancellable(bytes, cancellation)
                    .map_err(map_gemma_error)?,
                vec![],
            ),
            "audio/wav" | "audio/mpeg" | "audio/flac" | "audio/aac" | "audio/mp4" => (
                self.encoder
                    .encode_audio_file_cancellable(bytes, cancellation)
                    .map_err(map_gemma_error)?,
                vec![],
            ),
            "video/mp4" | "video/quicktime" => {
                let video = self
                    .encoder
                    .encode_h264_video_cancellable(bytes, cancellation)
                    .map_err(map_gemma_error)?;
                (video.vector, video.timestamps_ms)
            }
            _ => {
                return Err(EmbeddingError::Backend(
                    "unsupported Gemma media MIME type".into(),
                ));
            }
        };
        Ok(MediaEmbedding {
            vector,
            sampled_timestamps_ms,
        })
    }

    fn media_coverage(
        &self,
        media_type: &str,
        bytes: &[u8],
        cancellation: &CancellationToken,
    ) -> Result<Vec<u64>, EmbeddingError> {
        if cancellation.is_cancelled() {
            return Err(EmbeddingError::Cancelled);
        }
        match media_type {
            "video/mp4" | "video/quicktime" if self.encoder.media().video => {
                fm_metadata::sample_video_frames_cancellable(bytes, || cancellation.is_cancelled())
                    .map(|frames| frames.into_iter().map(|frame| frame.timestamp_ms).collect())
                    .map_err(|error| match error {
                        fm_metadata::VideoSamplingError::Cancelled => EmbeddingError::Cancelled,
                        other => EmbeddingError::Backend(other.to_string()),
                    })
            }
            "image/jpeg" | "image/png" | "image/webp" if self.encoder.media().images => Ok(vec![]),
            "audio/wav" | "audio/mpeg" | "audio/flac" | "audio/aac" | "audio/mp4"
                if self.encoder.media().audio =>
            {
                Ok(vec![])
            }
            _ => Err(EmbeddingError::Backend(
                "media type was not enabled for this Gemma library".into(),
            )),
        }
    }

    fn embed(
        &self,
        inputs: &[String],
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        if inputs.iter().any(|input| input.len() > MAX_TEXT_BYTES) {
            return Err(EmbeddingError::Backend(format!(
                "native Gemma input exceeds {MAX_TEXT_BYTES} bytes"
            )));
        }
        self.encode_all(inputs, cancellation, |lane, input| {
            self.encoder
                .encode_text_on(lane, self.task, input, None, cancellation)
        })
    }
}

/// Threads that embed text at once: one GPU lane and several CPU lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LaneCounts {
    gpu: usize,
    cpu: usize,
}

impl LaneCounts {
    fn total(self) -> usize {
        self.gpu + self.cpu
    }
}

/// Overrides the number of CPU text-embedding threads (`0` keeps the CPU out of the GPU run).
const TEXT_THREADS_ENV: &str = "PROCYON_GEMMA_TEXT_THREADS";
const MAX_CPU_LANES: usize = 8;
const CHECKPOINT_INPUTS_PER_LANE: usize = 8;

impl GemmaTextEmbeddingProvider {
    /// A GPU lane (when the encoder has one) plus CPU lanes beside it.
    ///
    /// One text is a few hundred microseconds of tiny GPU kernels, so a single sequence leaves
    /// most of a GPU idle, and CPU cores embed in parallel at a comparable rate. Using both
    /// roughly doubles the GPU-only throughput; on CPU-only builds the lanes are CPU threads.
    fn lane_counts(&self) -> LaneCounts {
        let gpu = usize::from(self.encoder.uses_metal_compute());
        let configured = std::env::var(TEXT_THREADS_ENV)
            .ok()
            .and_then(|value| value.parse::<usize>().ok());
        let cpu = configured.unwrap_or_else(|| {
            let cores = std::thread::available_parallelism().map_or(1, usize::from);
            (cores / 2).clamp(1, MAX_CPU_LANES)
        });
        LaneCounts {
            gpu,
            cpu: if gpu == 0 { cpu.max(1) } else { cpu },
        }
    }

    /// Embeds every item on the available lanes, returning vectors in input order.
    fn encode_all<T: Sync>(
        &self,
        items: &[T],
        cancellation: &CancellationToken,
        encode: impl Fn(GemmaTextLane, &T) -> Result<Vec<f32>, GemmaNativeError> + Sync,
    ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        encode_on_lanes(self.lane_counts(), items, cancellation, encode)
    }
}

/// Lanes pull the next item as they finish, so a fast GPU lane takes more than a slow CPU
/// lane without any static split.
fn encode_on_lanes<T: Sync>(
    lanes: LaneCounts,
    items: &[T],
    cancellation: &CancellationToken,
    encode: impl Fn(GemmaTextLane, &T) -> Result<Vec<f32>, GemmaNativeError> + Sync,
) -> Result<Vec<Vec<f32>>, EmbeddingError> {
    let workers = lanes.total().min(items.len());
    if workers <= 1 {
        return items
            .iter()
            .map(|item| encode(GemmaTextLane::Preferred, item).map_err(map_gemma_error))
            .collect();
    }
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let failure = Mutex::new(None);
    let mut slots = Vec::new();
    std::thread::scope(|scope| {
        let handles = (0..workers)
            .map(|worker| {
                let lane = if worker < lanes.gpu {
                    GemmaTextLane::Preferred
                } else {
                    GemmaTextLane::Cpu
                };
                let (next, failed, failure, encode) = (&next, &failed, &failure, &encode);
                scope.spawn(move || {
                    let mut done = Vec::new();
                    while !failed.load(Ordering::Relaxed) {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else { break };
                        match encode(lane, item) {
                            Ok(vector) => done.push((index, vector)),
                            Err(error) => {
                                failed.store(true, Ordering::Relaxed);
                                if let Ok(mut slot) = failure.lock() {
                                    slot.get_or_insert(error);
                                }
                                break;
                            }
                        }
                    }
                    done
                })
            })
            .collect::<Vec<_>>();
        for handle in handles {
            if let Ok(done) = handle.join() {
                slots.extend(done);
            }
        }
    });
    if let Some(error) = failure.into_inner().ok().flatten() {
        return Err(map_gemma_error(error));
    }
    if cancellation.is_cancelled() || slots.len() != items.len() {
        return Err(EmbeddingError::Cancelled);
    }
    slots.sort_unstable_by_key(|(index, _)| *index);
    Ok(slots.into_iter().map(|(_, vector)| vector).collect())
}

fn map_gemma_error(error: GemmaNativeError) -> EmbeddingError {
    match error {
        GemmaNativeError::Cancelled => EmbeddingError::Cancelled,
        other => EmbeddingError::Backend(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    fn vector(value: usize) -> Vec<f32> {
        vec![value as f32]
    }

    #[test]
    fn lanes_return_vectors_in_input_order_and_share_the_work() {
        let items = (0..200).collect::<Vec<_>>();
        let gpu_items = AtomicUsize::new(0);
        let vectors = encode_on_lanes(
            LaneCounts { gpu: 1, cpu: 3 },
            &items,
            &CancellationToken::new(),
            |lane, item| {
                if lane == GemmaTextLane::Preferred {
                    gpu_items.fetch_add(1, Ordering::Relaxed);
                }
                Ok(vector(*item))
            },
        )
        .unwrap();
        assert_eq!(
            vectors,
            items.iter().map(|i| vector(*i)).collect::<Vec<_>>()
        );
        assert!(gpu_items.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn a_failing_lane_stops_the_batch_with_its_error() {
        let items = (0..50).collect::<Vec<_>>();
        let result = encode_on_lanes(
            LaneCounts { gpu: 0, cpu: 4 },
            &items,
            &CancellationToken::new(),
            |_, item| {
                if *item == 7 {
                    Err(GemmaNativeError::Input("boom"))
                } else {
                    Ok(vector(*item))
                }
            },
        );
        assert!(matches!(result, Err(EmbeddingError::Backend(_))));
    }

    #[test]
    fn a_single_lane_runs_in_order_without_threads() {
        let items = [3, 1, 2];
        let vectors = encode_on_lanes(
            LaneCounts { gpu: 0, cpu: 1 },
            &items,
            &CancellationToken::new(),
            |lane, item| {
                assert_eq!(lane, GemmaTextLane::Preferred);
                Ok(vector(*item))
            },
        )
        .unwrap();
        assert_eq!(vectors, vec![vector(3), vector(1), vector(2)]);
    }
}
