//! Runs the real default face models (task 0427): YuNet + AuraFace on real portraits.
//!
//! Skips cleanly (passes, says so on stderr) unless `PROCYON_FACE_MODELS_DIR` names a directory
//! holding the two default-pack model files; it never downloads anything. The portraits come from
//! `PROCYON_FACE_IMAGES_DIR` (default: `face-images` beside the models directory) and must hold
//! `armstrong.jpg` and `aldrin.jpg` (public-domain NASA portraits, see the task notes).
//!
//! ```text
//! PROCYON_FACE_MODELS_DIR=/path/to/face-models \
//!   cargo test -p fm-semantic-worker --features faces-onnx --test it face_models_real:: -- --nocapture
//! ```
#![cfg(feature = "faces-onnx")]

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Instant;

use fm_semantic_worker::face_models::{
    FaceDetectorKind, InstalledFaceModelSpec, LazyFaceEngine, PinnedModelFile,
};
use fm_semantic_worker::face_pipeline::{DetectedFace, FaceEngine};
use image::{DynamicImage, ImageFormat};
use tokio_util::sync::CancellationToken;

/// The clustering threshold of `fm-application`'s `plan_clusters`.
const CLUSTER_THRESHOLD: f32 = 0.45;

struct Pack {
    name: &'static str,
    kind: FaceDetectorKind,
    detector: (&'static str, &'static str),
    recogniser: (&'static str, &'static str),
}

const PACKS: [Pack; 1] = [Pack {
    name: "yunet+auraface",
    kind: FaceDetectorKind::YuNet,
    detector: (
        "face_detection_yunet_2023mar.onnx",
        "8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4",
    ),
    recogniser: (
        "glintr100.onnx",
        "a7933ea5330113b01c9b60351d8f4c33003f145d8470ac5f0e52ee2effe25c60",
    ),
}];

fn inputs() -> Option<(PathBuf, PathBuf)> {
    let Some(models) = std::env::var_os("PROCYON_FACE_MODELS_DIR").map(PathBuf::from) else {
        eprintln!("skipped: set PROCYON_FACE_MODELS_DIR to run the real face models");
        return None;
    };
    let images = std::env::var_os("PROCYON_FACE_IMAGES_DIR")
        .map(PathBuf::from)
        .or_else(|| models.parent().map(|parent| parent.join("face-images")))?;
    if !images.join("armstrong.jpg").exists() || !images.join("aldrin.jpg").exists() {
        eprintln!("skipped: {} lacks the two portraits", images.display());
        return None;
    }
    Some((models, images))
}

fn engine(models: &Path, pack: &Pack) -> LazyFaceEngine {
    let file = |(name, sha): (&str, &str)| PinnedModelFile {
        path: models.join(name),
        sha256: sha.to_owned(),
    };
    LazyFaceEngine::new(InstalledFaceModelSpec {
        detector_kind: pack.kind,
        detector: file(pack.detector),
        recogniser: file(pack.recogniser),
        dimensions: 512,
    })
}

fn encode(image: &DynamicImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Jpeg)
        .expect("encode");
    bytes
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn detect(engine: &LazyFaceEngine, bytes: &[u8], label: &str) -> Vec<DetectedFace> {
    let started = Instant::now();
    let faces = engine
        .detect_and_embed(bytes, &CancellationToken::new())
        .expect("detect");
    eprintln!(
        "  {label}: {} face(s) in {:?}{}",
        faces.len(),
        started.elapsed(),
        faces.first().map_or_else(String::new, |face| format!(
            ", best score {:.3} box ({:.2},{:.2} {:.2}x{:.2})",
            face.score, face.bounds.x, face.bounds.y, face.bounds.width, face.bounds.height
        ))
    );
    faces
}

#[test]
fn both_packs_find_the_face_and_recognise_the_same_person() {
    let Some((models, images)) = inputs() else {
        return;
    };
    let armstrong = image::open(images.join("armstrong.jpg")).expect("armstrong");
    let aldrin = image::open(images.join("aldrin.jpg")).expect("aldrin");
    let (width, height) = (armstrong.width(), armstrong.height());
    let flipped = armstrong.fliph();
    let cropped = armstrong.crop_imm(width / 10, height / 10, width * 8 / 10, height * 8 / 10);
    let small = armstrong.resize(width / 2, height / 2, image::imageops::FilterType::Triangle);

    for pack in &PACKS {
        eprintln!("pack {}", pack.name);
        let engine = engine(&models, pack);
        // The first request loads the models; time it apart from steady-state inference.
        let loading = Instant::now();
        let first = detect(&engine, &encode(&armstrong), "armstrong (includes load)");
        eprintln!("  first request incl. verify+load: {:?}", loading.elapsed());
        let faces = [
            first,
            detect(&engine, &encode(&armstrong), "armstrong"),
            detect(&engine, &encode(&flipped), "armstrong flipped"),
            detect(&engine, &encode(&cropped), "armstrong cropped"),
            detect(&engine, &encode(&small), "armstrong half size"),
            detect(&engine, &encode(&aldrin), "aldrin"),
        ];
        for (index, found) in faces.iter().enumerate() {
            assert!(!found.is_empty(), "image {index} has a face");
            let face = &found[0];
            assert!(face.score >= 0.6 && face.score <= 1.0 + 1e-3);
            assert_eq!(face.embedding.len(), 512);
            let norm: f32 = face.embedding.iter().map(|v| v * v).sum::<f32>().sqrt();
            assert!((norm - 1.0).abs() < 1e-3, "unit vector, got {norm}");
            let b = face.bounds;
            assert!(b.x >= 0.0 && b.y >= 0.0 && b.x + b.width <= 1.001 && b.y + b.height <= 1.001);
            // A head-and-shoulders portrait: the face is a sizeable box in the upper half.
            assert!(
                b.width > 0.1 && b.width < 0.8,
                "plausible width {}",
                b.width
            );
            assert!(b.y + b.height / 2.0 < 0.6, "face centre in the upper part");
        }
        let (a, a2, a_flip, a_crop, a_small, b) = (
            &faces[0][0].embedding,
            &faces[1][0].embedding,
            &faces[2][0].embedding,
            &faces[3][0].embedding,
            &faces[4][0].embedding,
            &faces[5][0].embedding,
        );
        assert!(cosine(a, a2) > 0.99, "deterministic");
        let same = [
            ("flipped", cosine(a, a_flip)),
            ("cropped", cosine(a, a_crop)),
            ("half size", cosine(a, a_small)),
        ];
        let different = cosine(a, b);
        eprintln!("  same person: {same:?}; different people: {different:.3}");
        for (label, similarity) in same {
            assert!(
                similarity >= CLUSTER_THRESHOLD,
                "{label} variant of one person must cluster, got {similarity}"
            );
            assert!(similarity > different, "{label} closer than another person");
        }
        assert!(
            different < CLUSTER_THRESHOLD,
            "two people must stay apart, got {different}"
        );
    }
}
