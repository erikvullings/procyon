//! Throughput evidence for photo embeddings (task 0425): photos per hour of EmbeddingGemma 2 on
//! a small synthetic sample of reduced (768 px) images, per backend (CPU, and Metal on macOS
//! with `gemma-metal`).
//!
//! Skips cleanly (passes, says so on stderr) unless `PROCYON_GEMMA_PROBE_MODEL_DIR` names the
//! pinned checkpoint; it never downloads a model. `PROCYON_PHOTO_THROUGHPUT_SAMPLES` sets the
//! sample size (default 6). The measured numbers go to stderr as one JSON line per backend:
//!
//! ```text
//! PROCYON_GEMMA_PROBE_MODEL_DIR=/path/to/embeddinggemma-2 \
//!   cargo nextest run -p fm-semantic-worker --features gemma-native photo_throughput --no-capture
//! ```
#![cfg(feature = "gemma-probe")]

use std::io::Cursor;
use std::path::PathBuf;
use std::time::Instant;

use fm_semantic_worker::gemma_native::{GemmaMedia, GemmaNativeEncoder};
use image::{ImageBuffer, ImageFormat, Rgb};
use tokio_util::sync::CancellationToken;

const REDUCED_EDGE: u32 = 768;

/// A distinct, photo-like 768 x 512 JPEG per `seed`.
fn synthetic_photo(seed: u32) -> Vec<u8> {
    let image = ImageBuffer::from_fn(REDUCED_EDGE, 512, |x, y| {
        Rgb([
            ((x * (2 + seed % 3) + y + seed * 17) % 256) as u8,
            ((x + y * (2 + seed % 5) + seed * 31) % 256) as u8,
            (((x ^ y) + seed * 53) % 256) as u8,
        ])
    });
    let mut bytes = Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, ImageFormat::Jpeg)
        .expect("encode JPEG");
    bytes.into_inner()
}

fn measure(label: &str, encoder: &GemmaNativeEncoder, photos: &[Vec<u8>]) {
    let cancellation = CancellationToken::new();
    // The first image warms caches and kernels; it is not counted.
    encoder
        .encode_image_cancellable(&photos[0], &cancellation)
        .expect("warm-up embedding");
    let started = Instant::now();
    for photo in photos {
        let vector = encoder
            .encode_image_cancellable(photo, &cancellation)
            .expect("embedding");
        assert_eq!(vector.len(), encoder.dimensions());
        assert!(vector.iter().all(|value| value.is_finite()));
    }
    let seconds = started.elapsed().as_secs_f64();
    let per_hour = photos.len() as f64 / seconds * 3600.0;
    assert!(per_hour > 0.0);
    eprintln!(
        "{{\"measurement\":\"photo-embedding-throughput\",\"backend\":\"{label}\",\"photos\":{},\"seconds\":{seconds:.3},\"photosPerHour\":{per_hour:.0},\"os\":\"{}\",\"arch\":\"{}\"}}",
        photos.len(),
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
}

#[test]
fn photo_throughput_per_backend_when_the_model_is_available() {
    let Some(directory) = std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR").map(PathBuf::from)
    else {
        eprintln!("skipped: set PROCYON_GEMMA_PROBE_MODEL_DIR to measure photo throughput");
        return;
    };
    if !directory.is_dir() {
        eprintln!("skipped: {} is not a directory", directory.display());
        return;
    }
    let samples = std::env::var("PROCYON_PHOTO_THROUGHPUT_SAMPLES")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(6)
        .clamp(1, 200);
    let photos: Vec<Vec<u8>> = (0..samples).map(synthetic_photo).collect();
    let media = GemmaMedia {
        images: true,
        audio: false,
        video: false,
    };
    let cpu = GemmaNativeEncoder::open(&directory, 768, media).expect("CPU encoder");
    measure("cpu", &cpu, &photos);
    drop(cpu);
    #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
    {
        let metal = GemmaNativeEncoder::open_metal(&directory, 768, media).expect("Metal encoder");
        measure("metal", &metal, &photos);
    }
}

#[test]
fn the_synthetic_sample_is_distinct_reduced_size_jpegs() {
    let (a, b) = (synthetic_photo(0), synthetic_photo(1));
    assert_ne!(a, b);
    let decoded = image::load_from_memory(&a).expect("decodes");
    assert_eq!((decoded.width(), decoded.height()), (REDUCED_EDGE, 512));
}
