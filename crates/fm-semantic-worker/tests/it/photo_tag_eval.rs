//! Measurement harness for zero-shot photo tags (task 0433): precision and recall per label
//! group, at several thresholds, on a labelled sample the person supplies.
//!
//! No photos live in the repository. The harness skips cleanly (passes, says so on stderr) unless
//! both of these are set:
//!
//! * `PROCYON_GEMMA_PROBE_MODEL_DIR`: the pinned EmbeddingGemma 2 checkpoint (never downloaded).
//! * `PROCYON_PHOTO_TAG_SAMPLES`: a folder with a `samples.json` file and the photos it names:
//!
//! ```json
//! [ { "file": "IMG_0001.jpg", "labels": ["beach", "dog"] },
//!   { "file": "IMG_0002.jpg", "labels": [] } ]
//! ```
//!
//! A photo may also carry `"burst": "any-id"`: photos with the same id are one burst (what a
//! person would accept as sharing a caption). The harness then reports, per similarity
//! threshold, the share of photo pairs above it that are in one burst: the share of caption
//! reuse a person would accept.
//!
//! `labels` are the vocabulary labels (exact text of `labels.json`) a person would accept for the
//! photo; a photo may have none. Every photo is reduced to 768 px as the job does it, embedded
//! as an image, and compared with each label's prompt embedded as search text, exactly like the
//! worker's `score_labels`. One JSON line per group and threshold goes to stderr:
//!
//! ```text
//! PROCYON_GEMMA_PROBE_MODEL_DIR=/path/to/embeddinggemma-2 PROCYON_PHOTO_TAG_SAMPLES=/path/to/sample \
//!   cargo nextest run -p fm-semantic-worker --features gemma-native --test it photo_tag_eval:: --no-capture
//! ```
//!
//! The vocabulary is `crates/fm-application/src/photos/labels.json`, read as the application reads
//! it (group templates, thresholds); the selection rule below (score at or above the threshold,
//! best six) is the one of `LabelVocabulary::select_tags`.
#![cfg(feature = "gemma-probe")]

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::PathBuf;

use fm_semantic_worker::gemma_native::{GemmaMedia, GemmaNativeEncoder};
use fm_semantic_worker::gemma_probe::GemmaTextTask;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

const VOCABULARY: &str = include_str!("../../../fm-application/src/photos/labels.json");
const REDUCED_EDGE: u32 = 768;
const MAX_TAGS: usize = 6;
const THRESHOLDS: [f32; 9] = [0.10, 0.15, 0.20, 0.25, 0.30, 0.35, 0.40, 0.45, 0.50];

#[derive(Deserialize)]
struct GroupRules {
    template: String,
    threshold: f32,
}

#[derive(Deserialize)]
struct RawLabel {
    text: String,
    group: String,
}

#[derive(Deserialize)]
struct RawVocabulary {
    groups: BTreeMap<String, GroupRules>,
    labels: Vec<RawLabel>,
}

#[derive(Deserialize)]
struct Sample {
    file: String,
    labels: Vec<String>,
    #[serde(default)]
    burst: Option<String>,
}

const SIMILARITIES: [f32; 8] = [0.85, 0.88, 0.90, 0.92, 0.94, 0.95, 0.97, 0.99];

/// For each similarity: pairs of photos at least that similar, and how many of those pairs are
/// in one burst.
fn reuse_shares(vectors: &[Vec<f32>], bursts: &[Option<String>], similarity: f32) -> (u32, u32) {
    let (mut pairs, mut accepted) = (0, 0);
    for first in 0..vectors.len() {
        for second in (first + 1)..vectors.len() {
            if cosine(&vectors[first], &vectors[second]) >= similarity {
                pairs += 1;
                if bursts[first].is_some() && bursts[first] == bursts[second] {
                    accepted += 1;
                }
            }
        }
    }
    (pairs, accepted)
}

/// Precision and recall of one group at one threshold.
#[derive(Debug, Default, Clone, PartialEq)]
struct Counts {
    true_positive: u32,
    false_positive: u32,
    false_negative: u32,
}

impl Counts {
    fn precision(&self) -> Option<f64> {
        let predicted = self.true_positive + self.false_positive;
        (predicted > 0).then(|| f64::from(self.true_positive) / f64::from(predicted))
    }

    fn recall(&self) -> Option<f64> {
        let wanted = self.true_positive + self.false_negative;
        (wanted > 0).then(|| f64::from(self.true_positive) / f64::from(wanted))
    }
}

/// Which labels a photo gets at `threshold` (a uniform threshold for the sweep), best first.
fn predicted(scores: &[f32], threshold: f32) -> Vec<usize> {
    let mut passed: Vec<usize> = (0..scores.len())
        .filter(|index| scores[*index] >= threshold)
        .collect();
    passed.sort_by(|a, b| scores[*b].total_cmp(&scores[*a]).then(a.cmp(b)));
    passed.truncate(MAX_TAGS);
    passed
}

/// Per group counts of predicted against accepted labels over all samples.
fn tally(
    groups_of_labels: &[String],
    label_texts: &[String],
    scored: &[(Vec<f32>, BTreeSet<String>)],
    threshold: f32,
) -> BTreeMap<String, Counts> {
    let mut by_group: BTreeMap<String, Counts> = BTreeMap::new();
    for (scores, accepted) in scored {
        let predicted: BTreeSet<usize> = predicted(scores, threshold).into_iter().collect();
        for (index, group) in groups_of_labels.iter().enumerate() {
            let counts = by_group.entry(group.clone()).or_default();
            let wanted = accepted.contains(&label_texts[index]);
            match (predicted.contains(&index), wanted) {
                (true, true) => counts.true_positive += 1,
                (true, false) => counts.false_positive += 1,
                (false, true) => counts.false_negative += 1,
                (false, false) => {}
            }
        }
    }
    by_group
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let (na, nb) = (norm(a), norm(b));
    if na <= f32::EPSILON || nb <= f32::EPSILON {
        0.0
    } else {
        dot / (na * nb)
    }
}

fn reduce(bytes: &[u8]) -> Vec<u8> {
    let image = image::load_from_memory(bytes).expect("a decodable sample photo");
    let reduced = image.thumbnail(REDUCED_EDGE, REDUCED_EDGE);
    let mut out = Cursor::new(Vec::new());
    reduced
        .write_to(&mut out, image::ImageFormat::Jpeg)
        .expect("encode reduced");
    out.into_inner()
}

fn json_number(value: Option<f64>) -> String {
    value.map_or_else(|| "null".to_owned(), |number| format!("{number:.3}"))
}

#[test]
fn zero_shot_tag_precision_and_recall_per_group_when_a_sample_is_supplied() {
    let (Some(model), Some(samples)) = (
        std::env::var_os("PROCYON_GEMMA_PROBE_MODEL_DIR").map(PathBuf::from),
        std::env::var_os("PROCYON_PHOTO_TAG_SAMPLES").map(PathBuf::from),
    ) else {
        eprintln!(
            "skipped: set PROCYON_GEMMA_PROBE_MODEL_DIR and PROCYON_PHOTO_TAG_SAMPLES to measure zero-shot tags"
        );
        return;
    };
    if !model.is_dir() || !samples.join("samples.json").is_file() {
        eprintln!("skipped: the model directory or samples.json is missing");
        return;
    }
    let vocabulary: RawVocabulary = serde_json::from_str(VOCABULARY).expect("vocabulary");
    let sample_list: Vec<Sample> =
        serde_json::from_slice(&std::fs::read(samples.join("samples.json")).expect("samples.json"))
            .expect("samples.json parses");
    let media = GemmaMedia {
        images: true,
        audio: false,
        video: false,
    };
    let encoder = GemmaNativeEncoder::open(&model, 768, media).expect("encoder");
    let cancellation = CancellationToken::new();
    let label_texts: Vec<String> = vocabulary.labels.iter().map(|l| l.text.clone()).collect();
    let label_groups: Vec<String> = vocabulary.labels.iter().map(|l| l.group.clone()).collect();
    let label_vectors: Vec<Vec<f32>> = vocabulary
        .labels
        .iter()
        .map(|label| {
            let template = &vocabulary.groups[&label.group].template;
            encoder
                .encode_text(
                    GemmaTextTask::Search,
                    &template.replace("{label}", &label.text),
                    None,
                )
                .expect("label embedding")
        })
        .collect();
    let mut scored: Vec<(Vec<f32>, BTreeSet<String>)> = Vec::new();
    let mut photo_vectors: Vec<Vec<f32>> = Vec::new();
    let bursts: Vec<Option<String>> = sample_list.iter().map(|s| s.burst.clone()).collect();
    for sample in &sample_list {
        let bytes = std::fs::read(samples.join(&sample.file)).expect("sample photo");
        let vector = encoder
            .encode_image_cancellable(&reduce(&bytes), &cancellation)
            .expect("image embedding");
        photo_vectors.push(vector.clone());
        scored.push((
            label_vectors
                .iter()
                .map(|label| cosine(&vector, label))
                .collect(),
            sample.labels.iter().cloned().collect(),
        ));
    }
    for similarity in SIMILARITIES {
        let (pairs, accepted) = reuse_shares(&photo_vectors, &bursts, similarity);
        eprintln!(
            "{{\"measurement\":\"near-duplicate-reuse\",\"similarity\":{similarity:.2},\"pairs\":{pairs},\"acceptedShare\":{}}}",
            json_number((pairs > 0).then(|| f64::from(accepted) / f64::from(pairs)))
        );
    }
    for threshold in THRESHOLDS {
        for (group, counts) in tally(&label_groups, &label_texts, &scored, threshold) {
            eprintln!(
                "{{\"measurement\":\"zero-shot-tags\",\"group\":\"{group}\",\"threshold\":{threshold:.2},\"photos\":{},\"precision\":{},\"recall\":{},\"defaultThreshold\":{:.2}}}",
                scored.len(),
                json_number(counts.precision()),
                json_number(counts.recall()),
                vocabulary.groups[&group].threshold,
            );
        }
    }
}

#[test]
fn the_tally_counts_predictions_against_accepted_labels_per_group_and_caps_the_tags() {
    let texts = ["beach".to_owned(), "dog".to_owned(), "receipt".to_owned()];
    let groups = [
        "scene".to_owned(),
        "object".to_owned(),
        "documentType".to_owned(),
    ];
    let scored = vec![
        // beach right, dog wrong, receipt missed
        (
            vec![0.4, 0.4, 0.1],
            BTreeSet::from(["beach".to_owned(), "receipt".to_owned()]),
        ),
        // nothing accepted, nothing predicted
        (vec![0.1, 0.1, 0.1], BTreeSet::new()),
    ];

    let counts = tally(&groups, &texts, &scored, 0.3);

    assert_eq!(counts["scene"].precision(), Some(1.0));
    assert_eq!(counts["scene"].recall(), Some(1.0));
    assert_eq!(counts["object"].precision(), Some(0.0));
    assert_eq!(counts["object"].recall(), None, "no photo wanted a dog");
    assert_eq!(
        counts["documentType"].precision(),
        None,
        "nothing predicted"
    );
    assert_eq!(counts["documentType"].recall(), Some(0.0));
    assert_eq!(predicted(&[0.9; 10], 0.5).len(), MAX_TAGS);
    assert!(json_number(None) == "null" && json_number(Some(0.5)) == "0.500");
    assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
}

#[test]
fn reuse_shares_count_pairs_above_the_similarity_and_those_in_one_burst() {
    let vectors = vec![
        vec![1.0, 0.0],
        vec![1.0, 0.01],
        vec![1.0, 0.02],
        vec![0.0, 1.0],
    ];
    let bursts = vec![Some("a".to_owned()), Some("a".to_owned()), None, None];

    assert_eq!(reuse_shares(&vectors, &bursts, 0.95), (3, 1));
    assert_eq!(reuse_shares(&vectors, &bursts, 0.9999999), (0, 0));
}

#[test]
fn the_shipped_vocabulary_names_a_template_for_every_group_in_use() {
    let vocabulary: RawVocabulary = serde_json::from_str(VOCABULARY).expect("vocabulary");

    for label in &vocabulary.labels {
        assert!(
            vocabulary.groups.contains_key(&label.group),
            "{}",
            label.group
        );
    }
}
