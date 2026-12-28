//! The label vocabulary of the zero-shot photo tagger and its scoring (task 0433).
//!
//! Everything here is pure: no I/O, no model. The worker returns the cosine similarity of a photo
//! with each label's text ([`PhotoLabelScores`](fm_knowledge::semantic::PhotoVectorOperation));
//! this module decides which labels become tags, so thresholds can be tested and tuned offline
//! (see the measurement harness in `tests/it/photo_tag_eval.rs`).
//!
//! The built-in vocabulary is data (`labels.json`, versioned): labels with a group, a prompt
//! template per group and a threshold per group, overridable per label. The text that is embedded
//! stays English; the UI localises the label for display. The person adds labels in Settings;
//! they use their group's threshold.

use std::sync::OnceLock;

use fm_settings::{PhotoLabelGroup, PhotoLabelSetting};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Most tags one photo gets, best score first.
pub const MAX_TAGS_PER_PHOTO: usize = 6;
/// A label becomes a tag only when its score stands this many standard deviations above the mean
/// of all labels for the same photo. The raw scores sit in a narrow band (about 0.55 to 0.75 for
/// every label and photo), so an absolute threshold alone admits every label.
pub(crate) const MIN_TAG_Z: f32 = 2.0;
/// A tag must also score this far above the photo's mean. A flat photo, where every label sits
/// near the same score, otherwise yields a tag from the smallest bump (a white house tagged
/// "whiteboard").
pub(crate) const MIN_TAG_MARGIN: f32 = 0.08;

const BUILTIN: &str = include_str!("labels.json");
/// Bumped when how tags are chosen from scores changes (see [`LabelCalibration`]).
const SELECTION_VERSION: &[u8] = b"calibrated-selection-v1";

/// Template and threshold of a label group.
#[derive(Debug, Clone, Deserialize)]
struct GroupRules {
    template: String,
    threshold: f32,
}

#[derive(Debug, Clone, Deserialize)]
struct GroupTable {
    scene: GroupRules,
    object: GroupRules,
    event: GroupRules,
    #[serde(rename = "documentType")]
    document_type: GroupRules,
    messaging: GroupRules,
    screenshot: GroupRules,
}

impl GroupTable {
    fn rules(&self, group: PhotoLabelGroup) -> &GroupRules {
        match group {
            PhotoLabelGroup::Scene => &self.scene,
            PhotoLabelGroup::Object => &self.object,
            PhotoLabelGroup::Event => &self.event,
            PhotoLabelGroup::DocumentType => &self.document_type,
            PhotoLabelGroup::Messaging => &self.messaging,
            PhotoLabelGroup::Screenshot => &self.screenshot,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct RawLabel {
    text: String,
    group: PhotoLabelGroup,
    #[serde(default)]
    threshold: Option<f32>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawVocabulary {
    version: u32,
    groups: GroupTable,
    labels: Vec<RawLabel>,
}

/// One label of the vocabulary.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoLabel {
    /// The label as stored as a tag; English.
    pub text: String,
    /// Its group.
    pub group: PhotoLabelGroup,
    /// The lowest similarity that makes it a tag.
    pub threshold: f32,
    /// What is embedded for it (the group's template filled in).
    pub prompt: String,
    /// Whether the person added it.
    pub custom: bool,
}

/// A label that passed its threshold.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoredLabel {
    /// The label text.
    pub text: String,
    /// Its group.
    pub group: PhotoLabelGroup,
    /// Cosine similarity of the photo and the label.
    pub score: f32,
}

/// The labels a photo is compared with.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelVocabulary {
    version: u32,
    labels: Vec<PhotoLabel>,
    group_thresholds: Vec<(PhotoLabelGroup, f32)>,
    templates: Vec<(PhotoLabelGroup, String)>,
}

const GROUPS: [PhotoLabelGroup; 6] = [
    PhotoLabelGroup::Scene,
    PhotoLabelGroup::Object,
    PhotoLabelGroup::Event,
    PhotoLabelGroup::DocumentType,
    PhotoLabelGroup::Messaging,
    PhotoLabelGroup::Screenshot,
];

fn fill(template: &str, label: &str) -> String {
    template.replace("{label}", label)
}

impl LabelVocabulary {
    fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let raw: RawVocabulary = serde_json::from_str(json)?;
        let labels = raw
            .labels
            .into_iter()
            .map(|label| {
                let rules = raw.groups.rules(label.group);
                PhotoLabel {
                    prompt: fill(&rules.template, &label.text),
                    threshold: label.threshold.unwrap_or(rules.threshold),
                    text: label.text,
                    group: label.group,
                    custom: false,
                }
            })
            .collect();
        Ok(Self {
            version: raw.version,
            labels,
            group_thresholds: GROUPS
                .iter()
                .map(|group| (*group, raw.groups.rules(*group).threshold))
                .collect(),
            templates: GROUPS
                .iter()
                .map(|group| (*group, raw.groups.rules(*group).template.clone()))
                .collect(),
        })
    }

    /// The built-in vocabulary (empty if the shipped data were malformed, which a test rules out).
    #[must_use]
    pub fn builtin() -> &'static Self {
        static VOCABULARY: OnceLock<LabelVocabulary> = OnceLock::new();
        VOCABULARY.get_or_init(|| {
            Self::from_json(BUILTIN).unwrap_or_else(|error| {
                tracing::error!(%error, "the built-in photo label vocabulary is malformed");
                Self {
                    version: 0,
                    labels: Vec::new(),
                    group_thresholds: Vec::new(),
                    templates: Vec::new(),
                }
            })
        })
    }

    /// This vocabulary plus the labels the person added. A custom label whose text equals an
    /// existing one (any case) is ignored; custom labels use their group's threshold.
    #[must_use]
    pub fn with_custom(&self, custom: &[PhotoLabelSetting]) -> Self {
        let mut merged = self.clone();
        for label in custom {
            let text = label.text.trim();
            if text.is_empty()
                || merged
                    .labels
                    .iter()
                    .any(|known| known.text.eq_ignore_ascii_case(text))
            {
                continue;
            }
            let template = merged
                .templates
                .iter()
                .find(|(group, _)| *group == label.group)
                .map_or("{label}", |(_, template)| template.as_str());
            let threshold = merged
                .group_thresholds
                .iter()
                .find(|(group, _)| *group == label.group)
                .map_or(1.0, |(_, threshold)| *threshold);
            merged.labels.push(PhotoLabel {
                text: text.to_owned(),
                group: label.group,
                threshold,
                prompt: fill(template, text),
                custom: true,
            });
        }
        merged
    }

    /// The version of the built-in data.
    #[must_use]
    pub const fn version(&self) -> u32 {
        self.version
    }

    /// The labels, in the order scores are aligned with.
    #[must_use]
    pub fn labels(&self) -> &[PhotoLabel] {
        &self.labels
    }

    /// The texts to embed, aligned with [`Self::labels`].
    #[must_use]
    pub fn prompts(&self) -> Vec<String> {
        self.labels
            .iter()
            .map(|label| label.prompt.clone())
            .collect()
    }

    /// What the vocabulary's output depends on: the version, every prompt, its group and its
    /// threshold. A stage compares it with the one a photo was tagged under.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.version.to_be_bytes());
        // Selection rules are part of the vocabulary's identity: tags made under other rules are redone.
        hasher.update(SELECTION_VERSION);
        for label in &self.labels {
            hasher.update(label.prompt.as_bytes());
            hasher.update([0]);
            hasher.update(label.text.as_bytes());
            hasher.update([0]);
            hasher.update(format!("{:?}{}", label.group, label.threshold).as_bytes());
            hasher.update([1]);
        }
        hasher
            .finalize()
            .iter()
            .take(12)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// The labels that stand out for this photo, best first, at most [`MAX_TAGS_PER_PHOTO`]: the
    /// score reaches the label's threshold, is at least [`MIN_TAG_Z`] standard deviations above
    /// the mean of all the photo's scores, and at least [`MIN_TAG_MARGIN`] above that mean. A flat photo gets no tags. `scores` is aligned
    /// with [`Self::labels`]; a length mismatch gives no tags rather than wrong ones.
    #[must_use]
    pub fn select_tags(&self, scores: &[f32]) -> Vec<ScoredLabel> {
        self.select_from(scores, scores)
    }

    /// [`Self::select_tags`] on scores made relative to each label's average over the library:
    /// a label most photos score high on (a generic prompt such as "screenshot") stops standing
    /// out, and a label becomes a tag only when this photo scores clearly above its usual value.
    /// The threshold still applies to the raw score.
    #[must_use]
    pub fn select_tags_calibrated(
        &self,
        scores: &[f32],
        calibration: &LabelCalibration,
    ) -> Vec<ScoredLabel> {
        if calibration.means().len() != self.labels.len() || scores.len() != self.labels.len() {
            return Vec::new();
        }
        let adjusted: Vec<f32> = scores
            .iter()
            .zip(calibration.means())
            .map(|(score, mean)| score - mean)
            .collect();
        self.select_from(scores, &adjusted)
    }

    /// The labels that stand out in `adjusted` (the scores the statistics read) and reach their
    /// threshold in the raw `scores`, best first, at most [`MAX_TAGS_PER_PHOTO`].
    fn select_from(&self, scores: &[f32], adjusted: &[f32]) -> Vec<ScoredLabel> {
        if scores.len() != self.labels.len() || adjusted.len() != self.labels.len() {
            return Vec::new();
        }
        let finite: Vec<f32> = adjusted.iter().copied().filter(|s| s.is_finite()).collect();
        let count = u16::try_from(finite.len()).map_or(f32::MAX, f32::from);
        if count < 2.0 {
            return Vec::new();
        }
        let mean = finite.iter().sum::<f32>() / count;
        let variance = finite.iter().map(|s| (s - mean).powi(2)).sum::<f32>() / count;
        let deviation = variance.sqrt();
        if deviation.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            return Vec::new();
        }
        let mut passed: Vec<(f32, ScoredLabel)> = self
            .labels
            .iter()
            .zip(scores)
            .zip(adjusted)
            .filter(|((label, score), relative)| {
                score.is_finite()
                    && relative.is_finite()
                    && **score >= label.threshold
                    && (**relative - mean) / deviation >= MIN_TAG_Z
                    && **relative - mean >= MIN_TAG_MARGIN
            })
            .map(|((label, score), relative)| {
                (
                    *relative,
                    ScoredLabel {
                        text: label.text.clone(),
                        group: label.group,
                        score: *score,
                    },
                )
            })
            .collect();
        passed.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.text.cmp(&b.1.text)));
        passed
            .into_iter()
            .map(|(_, tag)| tag)
            .take(MAX_TAGS_PER_PHOTO)
            .collect()
    }

    /// The raw scores of the labels of `groups`, whatever their threshold, in label order: what
    /// the photo source filter (task 0431) reads for "messaging/meme" and "screenshot".
    #[must_use]
    pub fn scores_of_groups(&self, scores: &[f32], groups: &[PhotoLabelGroup]) -> Vec<ScoredLabel> {
        if scores.len() != self.labels.len() {
            return Vec::new();
        }
        self.labels
            .iter()
            .zip(scores)
            .filter(|(label, _)| groups.contains(&label.group))
            .map(|(label, score)| ScoredLabel {
                text: label.text.clone(),
                group: label.group,
                score: *score,
            })
            .collect()
    }
}

/// Each label's average similarity over the library: what a photo scores on a label when nothing
/// about the photo is special. Built from the stored photo vectors by the tag stage.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelCalibration {
    means: Vec<f32>,
}

impl LabelCalibration {
    /// Averages each label over the rows with a finite score for it, in label order. `rows` that
    /// do not carry `label_count` scores are skipped. `None` when nothing could be averaged.
    #[must_use]
    pub fn from_scores(rows: &[Vec<f32>], label_count: usize) -> Option<Self> {
        let mut sums = vec![0.0_f32; label_count];
        let mut counts = vec![0_u32; label_count];
        for row in rows.iter().filter(|row| row.len() == label_count) {
            for (index, score) in row.iter().enumerate() {
                if score.is_finite() {
                    sums[index] += score;
                    counts[index] += 1;
                }
            }
        }
        if counts.iter().all(|count| *count == 0) {
            return None;
        }
        let means = sums
            .iter()
            .zip(&counts)
            .map(|(sum, count)| {
                if *count == 0 {
                    0.0
                } else {
                    sum / (*count as f32)
                }
            })
            .collect();
        Some(Self { means })
    }

    /// The average of each label, aligned with the vocabulary's labels.
    #[must_use]
    pub fn means(&self) -> &[f32] {
        &self.means
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(text: &str, group: PhotoLabelGroup) -> PhotoLabelSetting {
        PhotoLabelSetting {
            text: text.to_owned(),
            group,
        }
    }

    #[test]
    fn the_built_in_vocabulary_is_versioned_grouped_and_conservative() {
        let vocabulary = LabelVocabulary::builtin();

        assert_eq!(vocabulary.version(), 3);
        assert!(vocabulary.labels().len() >= 40);
        for group in GROUPS {
            assert!(
                vocabulary.labels().iter().any(|label| label.group == group),
                "{group:?} has labels"
            );
        }
        assert!(
            vocabulary
                .labels()
                .iter()
                .all(|label| label.threshold >= 0.3)
        );
        let unique: std::collections::BTreeSet<_> = vocabulary
            .labels()
            .iter()
            .map(|label| label.text.to_lowercase())
            .collect();
        assert_eq!(unique.len(), vocabulary.labels().len());
    }

    #[test]
    fn prompts_fill_the_group_template_in_label_order() {
        let vocabulary = LabelVocabulary::builtin();
        let prompts = vocabulary.prompts();

        assert_eq!(prompts.len(), vocabulary.labels().len());
        let beach = vocabulary
            .labels()
            .iter()
            .position(|label| label.text == "beach")
            .expect("beach");
        assert_eq!(prompts[beach], "a photo of beach");
        let receipt = vocabulary
            .labels()
            .iter()
            .position(|label| label.text == "receipt")
            .expect("receipt");
        assert_eq!(prompts[receipt], "a photo of a receipt");
    }

    #[test]
    fn only_labels_that_stand_out_become_tags_best_first_and_capped() {
        let vocabulary = LabelVocabulary::builtin();
        let n = vocabulary.labels().len();
        let mut scores = vec![0.0_f32; n];
        scores[2] = 0.9;
        scores[5] = 0.6;
        scores[3] = f32::NAN;

        let tags = vocabulary.select_tags(&scores);

        assert_eq!(
            tags.iter().map(|tag| tag.text.as_str()).collect::<Vec<_>>(),
            [
                vocabulary.labels()[2].text.as_str(),
                vocabulary.labels()[5].text.as_str()
            ]
        );
        // Eight clear outliers among zeros: capped, not all of them.
        let mut crowd = vec![0.0_f32; n];
        for score in crowd.iter_mut().take(8) {
            *score = 0.9;
        }
        assert_eq!(vocabulary.select_tags(&crowd).len(), MAX_TAGS_PER_PHOTO);
        assert!(
            vocabulary.select_tags(&vec![0.6_f32; n]).is_empty(),
            "a flat photo has no label that stands out"
        );
        assert!(
            vocabulary.select_tags(&[0.9]).is_empty(),
            "misaligned scores give nothing"
        );
    }

    #[test]
    fn a_small_bump_on_a_flat_photo_is_not_a_tag() {
        let vocabulary = LabelVocabulary::builtin();
        let n = vocabulary.labels().len();
        // Every label near 0.6, one only 0.04 higher: a flat photo, no real standout.
        let mut scores = vec![0.6_f32; n];
        scores[0] = 0.64;
        scores[1] = 0.61;

        assert!(vocabulary.select_tags(&scores).is_empty());
    }

    #[test]
    fn a_label_just_above_the_rest_but_below_its_threshold_is_not_a_tag() {
        let vocabulary = LabelVocabulary::builtin();
        let mut scores = vec![0.0_f32; vocabulary.labels().len()];
        scores[0] = 0.2;

        assert!(vocabulary.select_tags(&scores).is_empty());
    }

    #[test]
    fn custom_labels_use_their_groups_threshold_and_never_duplicate_a_known_label() {
        let base = LabelVocabulary::builtin();
        let merged = base.with_custom(&[
            custom("  my cat Tom ", PhotoLabelGroup::Object),
            custom("BEACH", PhotoLabelGroup::Scene),
            custom("", PhotoLabelGroup::Event),
        ]);

        assert_eq!(merged.labels().len(), base.labels().len() + 1);
        let added = merged.labels().last().expect("custom label");
        assert_eq!(added.text, "my cat Tom");
        assert!(added.custom);
        assert_eq!(added.prompt, "a photo of my cat Tom");
        assert!((added.threshold - 0.3).abs() < f32::EPSILON);
    }

    #[test]
    fn a_label_most_photos_score_high_on_stops_standing_out_once_calibrated() {
        let vocabulary = LabelVocabulary::builtin();
        let n = vocabulary.labels().len();
        // Label 0 is high on every photo of the library; this photo also stands out on label 4.
        let library: Vec<Vec<f32>> = (0..20)
            .map(|_| {
                let mut row = vec![0.0_f32; n];
                row[0] = 0.7;
                row
            })
            .collect();
        let calibration = LabelCalibration::from_scores(&library, n).expect("averages");
        let mut photo = vec![0.0_f32; n];
        photo[0] = 0.7;
        photo[4] = 0.9;

        let tags = vocabulary.select_tags_calibrated(&photo, &calibration);

        assert_eq!(
            tags.iter().map(|tag| tag.text.as_str()).collect::<Vec<_>>(),
            [vocabulary.labels()[4].text.as_str()]
        );
    }

    #[test]
    fn calibration_averages_each_label_and_needs_usable_rows() {
        let calibration =
            LabelCalibration::from_scores(&[vec![0.2, f32::NAN], vec![0.4, 0.6], vec![1.0]], 2)
                .expect("averages");
        assert_eq!(calibration.means(), [0.3, 0.6]);
        assert!(LabelCalibration::from_scores(&[], 2).is_none());
        assert!(LabelCalibration::from_scores(&[vec![1.0]], 2).is_none());
    }

    #[test]
    fn the_fingerprint_changes_with_the_vocabulary_and_nothing_else() {
        let base = LabelVocabulary::builtin();
        let same = base.with_custom(&[]);
        let more = base.with_custom(&[custom("my cat", PhotoLabelGroup::Object)]);

        assert_eq!(base.fingerprint(), same.fingerprint());
        assert_ne!(base.fingerprint(), more.fingerprint());
    }

    #[test]
    fn group_scores_expose_the_raw_values_for_the_photo_source_filter() {
        let vocabulary = LabelVocabulary::builtin();
        let scores = vec![0.1_f32; vocabulary.labels().len()];

        let rows = vocabulary.scores_of_groups(
            &scores,
            &[PhotoLabelGroup::Messaging, PhotoLabelGroup::Screenshot],
        );

        assert!(!rows.is_empty());
        assert!(rows.iter().all(|row| matches!(
            row.group,
            PhotoLabelGroup::Messaging | PhotoLabelGroup::Screenshot
        )));
        assert!(rows.iter().any(|row| row.text == "meme with text"));
        assert!(
            rows.iter().any(|row| row.score < 0.3),
            "below threshold still reported"
        );
    }
}
