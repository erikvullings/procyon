//! Opt-in text embedding throughput probe: Metal vs CPU, sequential vs threaded.
//!
//! usage: bench_gemma_text MODEL_DIR SAMPLES_FILE [COUNT] [THREADS]
//! SAMPLES_FILE holds one passage per line (e.g. chunk text from a real index).

use std::error::Error;
use std::path::Path;
use std::time::Instant;

use fm_semantic_worker::gemma_native::{GemmaMedia, GemmaNativeEncoder};
use fm_semantic_worker::gemma_probe::GemmaTextTask;

const MEDIA: GemmaMedia = GemmaMedia {
    images: false,
    audio: false,
    video: false,
};

fn run(label: &str, encoder: &GemmaNativeEncoder, texts: &[String], threads: usize) {
    let started = Instant::now();
    let per_thread = texts.len().div_ceil(threads);
    std::thread::scope(|scope| {
        for part in texts.chunks(per_thread) {
            scope.spawn(move || {
                for text in part {
                    encoder
                        .encode_text(GemmaTextTask::Document, text, None)
                        .expect("encode");
                }
            });
        }
    });
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "{label}: {} texts, {threads} thread(s), {:.1} texts/s ({:.1} ms each)",
        texts.len(),
        texts.len() as f64 / seconds,
        seconds * 1000.0 / texts.len() as f64
    );
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let directory = Path::new(args.first().ok_or("MODEL_DIR")?);
    let samples = std::fs::read_to_string(args.get(1).ok_or("SAMPLES_FILE")?)?;
    let count: usize = args.get(2).map_or(Ok(128), |value| value.parse())?;
    let threads: usize = args.get(3).map_or(Ok(8), |value| value.parse())?;
    let texts = samples
        .lines()
        .filter(|line| !line.is_empty())
        .take(count)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
    {
        let metal = GemmaNativeEncoder::open_metal(directory, 256, MEDIA)?;
        run("warmup metal", &metal, &texts[..8.min(texts.len())], 1);
        run("metal", &metal, &texts, 1);
        run("metal", &metal, &texts, 4);
    }
    let cpu = GemmaNativeEncoder::open(directory, 256, MEDIA)?;
    run("warmup cpu", &cpu, &texts[..8.min(texts.len())], 1);
    run("cpu", &cpu, &texts, 1);
    run("cpu", &cpu, &texts, threads);
    run("cpu", &cpu, &texts, threads * 2);
    #[cfg(all(target_os = "macos", feature = "gemma-metal"))]
    {
        // GPU and CPU working different halves at once.
        let metal = GemmaNativeEncoder::open_metal(directory, 256, MEDIA)?;
        let split = texts.len() / 2;
        let started = Instant::now();
        std::thread::scope(|scope| {
            scope.spawn(|| run("  mixed/metal part", &metal, &texts[..split], 1));
            scope.spawn(|| run("  mixed/cpu part", &cpu, &texts[split..], threads));
        });
        let seconds = started.elapsed().as_secs_f64();
        println!(
            "mixed: {} texts in {seconds:.2}s = {:.1} texts/s",
            texts.len(),
            texts.len() as f64 / seconds
        );
    }
    Ok(())
}
