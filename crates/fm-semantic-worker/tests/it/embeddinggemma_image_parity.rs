//! Full offline RGB-to-embedding comparison against pinned upstream inference.
#![cfg(feature = "gemma-probe")]

use std::path::PathBuf;

use fm_metadata::VideoSamplingError;
use fm_semantic_worker::gemma_audio::GemmaAudioError;
use fm_semantic_worker::gemma_audio_decode::AudioDecodeError;
use fm_semantic_worker::gemma_audio_features::GemmaAudioFeaturesError;
use fm_semantic_worker::gemma_fusion::GemmaFusionEncoder;
use fm_semantic_worker::gemma_fusion::GemmaFusionError;
use fm_semantic_worker::gemma_multimodal::{GemmaModality, GemmaProjection};
use fm_semantic_worker::gemma_native::{GemmaMedia, GemmaNativeEncoder, GemmaNativeError};
// Only the Metal parity test reads the pinned text tasks, so the import carries the same gate:
// without it `--features gemma-native` fails `-D warnings` on an unused import.
#[cfg(all(target_os = "macos", feature = "gemma-metal"))]
use fm_semantic_worker::gemma_probe::GemmaTextTask;
use fm_semantic_worker::gemma_vision::{GemmaVisionError, GemmaVisionTower};
use fm_semantic_worker::gemma_visual::{GemmaVisualError, VisualKind, prepare_frame};
use image::{ImageBuffer, ImageFormat, Rgb};
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

#[derive(Deserialize)]
struct Reference {
    revision: String,
    ids: Vec<u32>,
    vector: Vec<f32>,
    soft_tokens: Option<Vec<Vec<f32>>>,
}

fn patterned_png() -> Vec<u8> {
    let image = ImageBuffer::from_fn(128, 96, |x, y| {
        Rgb([
            ((x * 2 + y) % 256) as u8,
            ((x + y * 2) % 256) as u8,
            ((x + y) % 256) as u8,
        ])
    });
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).expect("PNG");
    png.into_inner()
}

#[cfg(all(target_os = "macos", feature = "gemma-metal"))]
#[test]
fn metal_probe_accepts_all_media_selections_before_loading_weights() {
    for media in [
        GemmaMedia {
            images: false,
            audio: false,
            video: false,
        },
        GemmaMedia {
            images: true,
            audio: true,
            video: true,
        },
    ] {
        assert!(matches!(
            GemmaNativeEncoder::open_metal(std::path::Path::new("/nonexistent"), 768, media),
            Err(GemmaNativeError::Io(_))
        ));
    }
}

#[cfg(all(target_os = "macos", feature = "gemma-metal"))]
#[test]
#[ignore = "requires PROCYON_GEMMA_PROBE_MODEL_DIR with the pinned checkpoint and Apple Metal"]
fn metal_image_matches_cpu_and_upstream_at_every_dimension() {
    use std::time::Instant;

    let directory = PathBuf::from(
        std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR")
            .expect("set PROCYON_GEMMA_PROBE_MODEL_DIR"),
    );
    let reference: Reference =
        serde_json::from_str(include_str!("../embeddinggemma-image-reference-v1.json"))
            .expect("Python reference");
    assert_eq!(
        reference.revision,
        "914f7f89142e33e77833254d9c9b90c3cef7303b"
    );
    let media = GemmaMedia {
        images: true,
        audio: false,
        video: false,
    };
    let png = patterned_png();
    for dimensions in [128, 256, 512, 768] {
        let cpu = GemmaNativeEncoder::open(&directory, dimensions, media).expect("CPU encoder");
        let start = Instant::now();
        let expected = cpu.encode_image(&png).expect("CPU image vector");
        let cpu_time = start.elapsed();
        assert_eq!(cpu.metal_dispatches(), 0);
        drop(cpu);
        let metal =
            GemmaNativeEncoder::open_metal(&directory, dimensions, media).expect("Metal encoder");
        let before = metal.metal_dispatches();
        let start = Instant::now();
        let actual = metal.encode_image(&png).expect("Metal image vector");
        let metal_time = start.elapsed();
        let dispatches = metal.metal_dispatches() - before;
        drop(metal);
        assert_eq!(
            dispatches, 1,
            "the upstream image pass must run on Metal at dimension {dimensions}"
        );
        assert_eq!(actual.len(), dimensions);
        let cosine = |a: &[f32], b: &[f32]| -> f64 {
            a.iter()
                .zip(b)
                .map(|(a, b)| f64::from(*a) * f64::from(*b))
                .sum()
        };
        let mut upstream = reference.vector[..dimensions].to_vec();
        let norm = upstream
            .iter()
            .map(|x| f64::from(*x).powi(2))
            .sum::<f64>()
            .sqrt();
        for value in &mut upstream {
            *value = (f64::from(*value) / norm) as f32;
        }
        let cpu_cosine = cosine(&expected, &upstream);
        let metal_cosine = cosine(&actual, &upstream);
        let parity = cosine(&expected, &actual);
        eprintln!(
            "image dimension={dimensions} CPU={cpu_time:?} Metal={metal_time:?} dispatches={dispatches} CPU/reference={cpu_cosine:.9} Metal/reference={metal_cosine:.9} Metal/CPU={parity:.9}"
        );
        assert!(cpu_cosine > 0.99999);
        assert!(metal_cosine > 0.99999);
        assert!(parity > 0.99999);
    }
}

#[cfg(all(target_os = "macos", feature = "gemma-metal"))]
#[test]
#[ignore = "requires PROCYON_GEMMA_PROBE_MODEL_DIR with the pinned checkpoint and Apple Metal"]
fn metal_mixed_library_matches_cpu_and_upstream_for_every_modality() {
    use std::time::Instant;

    #[derive(Deserialize)]
    struct AudioReference {
        revision: String,
        samples: usize,
        vector: Vec<f32>,
    }
    #[derive(Deserialize)]
    struct TextReference {
        revision: String,
        cases: Vec<TextCase>,
    }
    #[derive(Deserialize)]
    struct TextCase {
        task: String,
        dimensions: usize,
        text: String,
        title: Option<String>,
        vector: Vec<f32>,
    }
    fn cosine(left: &[f32], right: &[f32]) -> f64 {
        left.iter()
            .zip(right)
            .map(|(left, right)| f64::from(*left) * f64::from(*right))
            .sum()
    }
    fn truncated(reference: &[f32], dimensions: usize) -> Vec<f32> {
        let mut result = reference[..dimensions].to_vec();
        let norm = result
            .iter()
            .map(|value| f64::from(*value).powi(2))
            .sum::<f64>()
            .sqrt();
        for value in &mut result {
            *value = (f64::from(*value) / norm) as f32;
        }
        result
    }

    let directory = PathBuf::from(
        std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR")
            .expect("set PROCYON_GEMMA_PROBE_MODEL_DIR"),
    );
    let image: Reference =
        serde_json::from_str(include_str!("../embeddinggemma-image-reference-v1.json")).unwrap();
    let video: Reference =
        serde_json::from_str(include_str!("../embeddinggemma-video-reference-v1.json")).unwrap();
    let audio: AudioReference = serde_json::from_str(include_str!(
        "../embeddinggemma-audio-vector-reference-v1.json"
    ))
    .unwrap();
    let text: TextReference =
        serde_json::from_str(include_str!("../embeddinggemma-reference-v1.json")).unwrap();
    for revision in [
        &image.revision,
        &video.revision,
        &audio.revision,
        &text.revision,
    ] {
        assert_eq!(revision, "914f7f89142e33e77833254d9c9b90c3cef7303b");
    }
    let png = patterned_png();
    let pcm: Vec<_> = (0..audio.samples)
        .map(|sample| {
            let t = sample as f32 / 16_000.0;
            0.3 * (std::f32::consts::TAU * 440.0 * t).sin()
                + 0.1 * (std::f32::consts::TAU * 880.0 * t).sin()
        })
        .collect();
    let frames = [(png.as_slice(), 0)];
    let media = GemmaMedia {
        images: true,
        audio: true,
        video: true,
    };
    for dimensions in [128, 256, 512, 768] {
        let text_case = text
            .cases
            .iter()
            .find(|case| case.dimensions == dimensions)
            .expect("pinned text vector at each width");
        let text_task = match text_case.task.as_str() {
            "document" => GemmaTextTask::Document,
            "code" => GemmaTextTask::Code,
            "question" => GemmaTextTask::Question,
            "search" => GemmaTextTask::Search,
            task => panic!("unknown pinned text task: {task}"),
        };
        let cpu = GemmaNativeEncoder::open(&directory, dimensions, media).expect("CPU encoder");
        let metal =
            GemmaNativeEncoder::open_metal(&directory, dimensions, media).expect("Metal encoder");
        for (modality, reference, encode) in [
            (
                "text",
                text_case.vector.as_slice(),
                Box::new(|encoder: &GemmaNativeEncoder| {
                    encoder.encode_text(text_task, &text_case.text, text_case.title.as_deref())
                })
                    as Box<dyn Fn(&GemmaNativeEncoder) -> Result<Vec<f32>, GemmaNativeError> + '_>,
            ),
            (
                "image",
                image.vector.as_slice(),
                Box::new(|encoder: &GemmaNativeEncoder| encoder.encode_image(&png)),
            ),
            (
                "audio",
                audio.vector.as_slice(),
                Box::new(|encoder: &GemmaNativeEncoder| encoder.encode_audio_pcm16k(&pcm)),
            ),
            (
                "video",
                video.vector.as_slice(),
                Box::new(|encoder: &GemmaNativeEncoder| encoder.encode_video_frames(&frames)),
            ),
        ] {
            let start = Instant::now();
            let expected = encode(&cpu).expect("CPU vector");
            let cpu_time = start.elapsed();
            let before = metal.metal_dispatches();
            let start = Instant::now();
            let actual = encode(&metal).expect("Metal vector");
            let metal_time = start.elapsed();
            let dispatches = metal.metal_dispatches() - before;
            let upstream = truncated(reference, dimensions);
            let parity = cosine(&expected, &actual);
            let agreement = cosine(&actual, &upstream);
            eprintln!(
                "{modality} dimension={dimensions} CPU={cpu_time:?} Metal={metal_time:?} dispatches={dispatches} Metal/CPU={parity:.9} Metal/reference={agreement:.9}"
            );
            assert!(
                dispatches > 0,
                "{modality} at {dimensions} did not use Metal"
            );
            assert!(
                parity > 0.99999,
                "{modality} at {dimensions} CPU/Metal cosine {parity}"
            );
            assert!(
                agreement > 0.99999,
                "{modality} at {dimensions} Metal/reference cosine {agreement}"
            );
        }
    }
}

#[test]
fn all_native_stages_report_a_single_cancellation_error() {
    assert!(matches!(
        GemmaNativeError::from(VideoSamplingError::Cancelled),
        GemmaNativeError::Cancelled
    ));
    assert!(matches!(
        GemmaNativeError::from(GemmaVisualError::Cancelled),
        GemmaNativeError::Cancelled
    ));
    assert!(matches!(
        GemmaNativeError::from(GemmaVisionError::Cancelled),
        GemmaNativeError::Cancelled
    ));
    assert!(matches!(
        GemmaNativeError::from(AudioDecodeError::Cancelled),
        GemmaNativeError::Cancelled
    ));
    assert!(matches!(
        GemmaNativeError::from(GemmaAudioFeaturesError::Cancelled),
        GemmaNativeError::Cancelled
    ));
    assert!(matches!(
        GemmaNativeError::from(GemmaAudioError::Cancelled),
        GemmaNativeError::Cancelled
    ));
    assert!(matches!(
        GemmaNativeError::from(GemmaFusionError::Cancelled),
        GemmaNativeError::Cancelled
    ));
}

#[test]
#[ignore = "requires PROCYON_GEMMA_PROBE_MODEL_DIR with the pinned checkpoint"]
fn encoded_image_and_video_frame_match_upstream_multimodal_vectors() {
    let directory = PathBuf::from(
        std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR")
            .expect("set PROCYON_GEMMA_PROBE_MODEL_DIR"),
    );
    let png = patterned_png();
    let encoder = GemmaNativeEncoder::open(
        &directory,
        768,
        GemmaMedia {
            images: true,
            audio: false,
            video: true,
        },
    )
    .expect("native multimodal model");
    for (video_frames, fixture) in [
        (0, include_str!("../embeddinggemma-image-reference-v1.json")),
        (1, include_str!("../embeddinggemma-video-reference-v1.json")),
        (
            2,
            include_str!("../embeddinggemma-video-two-frames-reference-v1.json"),
        ),
    ] {
        let reference: Reference = serde_json::from_str(fixture).expect("Python reference");
        assert_eq!(
            reference.revision,
            "914f7f89142e33e77833254d9c9b90c3cef7303b"
        );
        let actual = if video_frames == 0 {
            encoder.encode_image(&png).expect("image vector")
        } else {
            let frames: Vec<_> = (0..video_frames)
                .map(|second| (png.as_slice(), second * 1_000))
                .collect();
            encoder.encode_video_frames(&frames).expect("video vector")
        };
        let cosine: f64 = actual
            .iter()
            .zip(&reference.vector)
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum();
        eprintln!("video_frames={video_frames} full embedding cosine {cosine}");
        assert!(
            cosine > 0.99999,
            "video_frames={video_frames} embedding differs from Python: cosine {cosine}"
        );
    }
}

#[test]
#[ignore = "requires PROCYON_GEMMA_PROBE_MODEL_DIR with the pinned checkpoint"]
fn video_soft_tokens_and_fusion_match_upstream() {
    let directory = PathBuf::from(
        std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR")
            .expect("set PROCYON_GEMMA_PROBE_MODEL_DIR"),
    );
    let reference: Reference =
        serde_json::from_str(include_str!("../embeddinggemma-video-reference-v1.json"))
            .expect("Python video reference");
    let expected = reference
        .soft_tokens
        .expect("upstream projected video tokens");
    let frame = prepare_frame(&patterned_png(), VisualKind::VideoFrame).expect("video frame");
    let tower = GemmaVisionTower::open(&directory).expect("vision tower");
    let projection = GemmaProjection::open(&directory, GemmaModality::Vision).expect("projection");
    let actual: Vec<_> = tower
        .encode_patches(&frame.pixels, &frame.positions, frame.valid_patches)
        .expect("vision tokens")
        .iter()
        .map(|token| projection.project(token).expect("projected token"))
        .collect();
    assert_eq!(actual.len(), expected.len());
    let max_delta = actual
        .iter()
        .flatten()
        .zip(expected.iter().flatten())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        max_delta < 0.02,
        "video projected token max absolute error {max_delta}"
    );

    let media_id = reference.ids[2];
    let replacements: Vec<_> = reference
        .ids
        .iter()
        .enumerate()
        .filter(|(_, id)| **id == media_id)
        .zip(&expected)
        .map(|((position, _), token)| (position, token.as_slice()))
        .collect();
    let language = GemmaFusionEncoder::open(&directory).expect("language model");
    let vector = language
        .encode(&reference.ids, &replacements, 768)
        .expect("fuse upstream soft tokens");
    let cosine: f64 = vector
        .iter()
        .zip(&reference.vector)
        .map(|(a, b)| f64::from(*a) * f64::from(*b))
        .sum();
    eprintln!("video upstream-token fusion cosine {cosine}");
    assert!(cosine > 0.99999, "video fusion cosine {cosine}");
}

#[test]
#[ignore = "requires PROCYON_GEMMA_PROBE_MODEL_DIR with the pinned checkpoint"]
fn h264_video_file_retains_frame_timestamps() {
    let directory = PathBuf::from(
        std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR")
            .expect("set PROCYON_GEMMA_PROBE_MODEL_DIR"),
    );
    let encoder = GemmaNativeEncoder::open(
        &directory,
        128,
        GemmaMedia {
            images: false,
            audio: false,
            video: true,
        },
    )
    .expect("native video encoder");
    let embedding = encoder
        .encode_h264_video(include_bytes!("../fixtures/gemma-video-2s.mp4"))
        .expect("decode and embed MP4");
    assert_eq!(embedding.timestamps_ms, [0, 1000]);
    assert_eq!(embedding.vector.len(), 128);
    let norm: f64 = embedding
        .vector
        .iter()
        .map(|value| f64::from(*value).powi(2))
        .sum::<f64>()
        .sqrt();
    assert!((norm - 1.0).abs() < 1e-5);
}

#[test]
#[ignore = "requires PROCYON_GEMMA_PROBE_MODEL_DIR with the pinned checkpoint"]
fn cancelled_image_request_does_not_decode_or_infer() {
    let directory = PathBuf::from(
        std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR")
            .expect("set PROCYON_GEMMA_PROBE_MODEL_DIR"),
    );
    let encoder = GemmaNativeEncoder::open(
        &directory,
        768,
        GemmaMedia {
            images: true,
            audio: false,
            video: false,
        },
    )
    .expect("native image encoder");
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    assert!(matches!(
        encoder.encode_image_cancellable(&patterned_png(), &cancellation),
        Err(GemmaNativeError::Cancelled)
    ));
    #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
    {
        drop(encoder);
        let encoder = GemmaNativeEncoder::open_metal(
            &directory,
            768,
            GemmaMedia {
                images: true,
                audio: false,
                video: false,
            },
        )
        .expect("Metal image encoder");
        assert!(matches!(
            encoder.encode_image_cancellable(&patterned_png(), &cancellation),
            Err(GemmaNativeError::Cancelled)
        ));
        assert_eq!(encoder.metal_dispatches(), 0);
    }
}

#[cfg(all(target_os = "macos", feature = "gemma-metal"))]
#[test]
#[ignore = "requires PROCYON_GEMMA_PROBE_MODEL_DIR with the pinned checkpoint"]
fn concurrent_metal_images_match_sequential_embedding() {
    let directory = PathBuf::from(
        std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR")
            .expect("set PROCYON_GEMMA_PROBE_MODEL_DIR"),
    );
    let encoder = GemmaNativeEncoder::open_metal(
        &directory,
        128,
        GemmaMedia {
            images: true,
            audio: false,
            video: false,
        },
    )
    .expect("Metal image encoder");
    let png = patterned_png();
    let expected = encoder.encode_image(&png).unwrap();
    std::thread::scope(|scope| {
        let results: Vec<_> = (0..2)
            .map(|_| scope.spawn(|| encoder.encode_image(&png).unwrap()))
            .collect();
        for result in results {
            let actual = result.join().unwrap();
            let cosine: f64 = actual
                .iter()
                .zip(&expected)
                .map(|(a, b)| f64::from(*a) * f64::from(*b))
                .sum();
            assert!(cosine > 0.99999, "concurrent image cosine {cosine}");
        }
    });
    assert_eq!(encoder.metal_dispatches(), 3);
}

#[test]
#[ignore = "requires PROCYON_GEMMA_PROBE_MODEL_DIR with the pinned checkpoint"]
fn cancelled_video_request_does_not_sample_or_infer() {
    let directory = PathBuf::from(
        std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR")
            .expect("set PROCYON_GEMMA_PROBE_MODEL_DIR"),
    );
    let encoder = GemmaNativeEncoder::open(
        &directory,
        128,
        GemmaMedia {
            images: false,
            audio: false,
            video: true,
        },
    )
    .expect("native video encoder");
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    assert!(matches!(
        encoder.encode_h264_video_cancellable(
            include_bytes!("../fixtures/gemma-video-2s.mp4"),
            &cancellation
        ),
        Err(GemmaNativeError::Cancelled)
    ));
}
