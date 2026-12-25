//! Gold-file evaluation for vocabulary concept annotations (tasks 0478 and 0480).
//!
//! The functions in this module score annotations; they do not run a labeller or
//! manufacture judgments. A threshold sweep therefore accepts one actual
//! annotation generation per spread factor, rather than pretending that a single
//! generation can be re-thresholded without its background statistics.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use fm_semantic_worker::semantic_storage::ConceptAnnotation;
use fm_semantic_worker::vocabulary_labelling::LabellingConfig;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// One human relevance judgment for a record/concept pair.
///
/// `label` is deliberately a binary integer so the CSV representation is
/// exactly `record_id,concept_uri,label`, with `label` equal to `1` or `0`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GoldRow {
    /// Stable record or chunk identity used by `ConceptAnnotation::record_id`.
    pub record_id: String,
    /// Stable SKOS concept URI used by `ConceptAnnotation::concept_uri`.
    pub concept_uri: String,
    /// Human relevance: `1` for relevant and `0` for not relevant.
    pub label: u8,
}

impl GoldRow {
    /// Whether this row is a positive relevance judgment.
    #[must_use]
    pub const fn is_positive(&self) -> bool {
        self.label == 1
    }
}

/// The exact corpus/scope evaluation universe against which gold completeness is measured.
///
/// `expected_pairs` contains every record/concept pair that must receive a gold
/// judgment. A gold file with fewer pairs is incomplete even when every machine
/// prediction happens to have a gold row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluationUniverse {
    /// Target corpus identity.
    pub corpus_id: String,
    /// Authorized corpus scope identity.
    pub scope_id: String,
    /// Every `(record_id, concept_uri)` pair requiring a judgment.
    ///
    /// This set must come from the independent corpus inventory, not be inferred
    /// from the gold file itself; otherwise the completeness check is vacuous.
    pub expected_pairs: BTreeSet<(String, String)>,
}

/// Confusion counts and binary classification metrics for one concept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptMetrics {
    /// Number of human judgments for this concept.
    pub gold_rows: usize,
    /// Relevant rows with an annotation.
    pub true_positives: usize,
    /// Non-relevant rows with an annotation.
    pub false_positives: usize,
    /// Relevant rows without an annotation.
    pub false_negatives: usize,
    /// Non-relevant rows without an annotation.
    pub true_negatives: usize,
    /// `TP / (TP + FP)`, or zero when the denominator is zero.
    pub precision: f64,
    /// `TP / (TP + FN)`, or zero when the denominator is zero.
    pub recall: f64,
    /// Harmonic mean of precision and recall, or zero when both are zero.
    pub f1: f64,
}

/// Per-concept results for one annotation generation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerConceptMetrics {
    /// Metrics keyed by stable concept URI.
    pub concepts: BTreeMap<String, ConceptMetrics>,
    /// Unweighted mean of per-concept F1 over concepts present in the gold file.
    pub macro_f1: f64,
    /// Annotations whose record/concept pair was not present in the gold sample.
    ///
    /// These are not silently treated as negative judgments. A complete gold
    /// file can therefore be distinguished from a sampled evaluation.
    pub unjudged_annotations: usize,
}

impl PerConceptMetrics {
    /// Returns the metrics for one concept URI.
    #[must_use]
    pub fn get(&self, concept_uri: &str) -> Option<&ConceptMetrics> {
        self.concepts.get(concept_uri)
    }
}

/// The concept-matching implementation that produced a labelling run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConceptMatchingMethod {
    /// The 0460 control: one averaged vector per concept.
    AveragedVector0460,
    /// The current multi-vector, example, negative-example and lexical method.
    MultiVector,
}

/// Spread factors required for the 0478/0480 threshold sweep.
pub const THRESHOLD_SWEEP_SPREAD_FACTORS: [f32; 7] = [3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];

/// One actual labelling run and the provenance needed to compare it safely.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelledRun {
    /// Which matching implementation produced these annotations.
    pub method: ConceptMatchingMethod,
    /// Host request digest identifying concept texts and non-threshold matching input.
    ///
    /// Spread factor is intentionally absent; the worker separately binds it to each annotation
    /// generation. All runs in one threshold sweep must have the same host request digest.
    pub request_digest: String,
    /// Complete labelling configuration used for this run.
    pub config: LabellingConfig,
    /// The complete annotation generation produced by that run.
    pub annotations: Vec<ConceptAnnotation>,
}

impl LabelledRun {
    /// The spread factor used by this run.
    #[must_use]
    pub fn spread_factor(&self) -> f32 {
        self.config.spread_factor
    }
}

/// One spread factor and its scored annotation generation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThresholdSweepPoint {
    /// Spread factor used by the labeller for this observation.
    pub spread_factor: f32,
    /// Per-concept metrics for this observation.
    pub metrics: PerConceptMetrics,
}

/// Complete threshold sweep, ordered from spread factor 3 through 9.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThresholdSweep {
    /// Seven observations in stable spread-factor order.
    pub points: Vec<ThresholdSweepPoint>,
    /// Matching implementation shared by all seven runs.
    pub method: ConceptMatchingMethod,
    /// Host request digest shared by all seven runs.
    pub request_digest: String,
    /// Digest of the exact gold rows used for every observation.
    pub gold_fingerprint: String,
    /// Explicit evaluation universe when supplied; `None` for an unverified sweep.
    pub universe: Option<EvaluationUniverse>,
    /// Whether gold covers every pair in `universe` (always false without one).
    pub gold_coverage_complete: bool,
    /// Exact run fingerprints in spread-factor order.
    pub run_fingerprints: Vec<String>,
}

/// Sealed attestation bound to one exact comparison and evaluation universe.
///
/// The evidence is intentionally not cloneable and has no public constructor.
/// A trusted integration inside `fm-knowledge` derives it from a comparison only
/// after validating the actual corpus, scope, runs, and human judgments. It cannot
/// be attached to a comparison with different annotations or configuration.
#[derive(Debug, PartialEq, Eq)]
pub struct RealLabelledSampleEvidence {
    corpus_id: String,
    scope_id: String,
    gold_fingerprint: String,
    comparison_fingerprint: String,
}

impl RealLabelledSampleEvidence {
    /// Derives sealed evidence for a trusted in-crate evaluation integration.
    #[allow(
        dead_code,
        reason = "constructed only by trusted real-sample integrations"
    )]
    pub(crate) fn for_comparison(comparison: &MethodComparison) -> Option<Self> {
        let universe = comparison.universe.as_ref()?;
        if comparison.comparison_fingerprint.is_empty() || comparison.gold_fingerprint.is_empty() {
            return None;
        }
        Some(Self {
            corpus_id: universe.corpus_id.clone(),
            scope_id: universe.scope_id.clone(),
            gold_fingerprint: comparison.gold_fingerprint.clone(),
            comparison_fingerprint: comparison.comparison_fingerprint.clone(),
        })
    }

    /// Target corpus identity attested by the trusted integration.
    #[must_use]
    pub fn corpus_id(&self) -> &str {
        &self.corpus_id
    }

    /// Authorized scope identity attested by the trusted integration.
    #[must_use]
    pub fn scope_id(&self) -> &str {
        &self.scope_id
    }

    /// Gold-row digest attested by the trusted integration.
    #[must_use]
    pub fn gold_fingerprint(&self) -> &str {
        &self.gold_fingerprint
    }

    /// Exact comparison fingerprint attested by the trusted integration.
    #[must_use]
    pub fn comparison_fingerprint(&self) -> &str {
        &self.comparison_fingerprint
    }
}

/// Side-by-side evaluation of the 0460 control and the new candidate method.
///
/// Publicly constructed comparisons are unverified and can never authorize a
/// default switch. Attach [`RealLabelledSampleEvidence`] only through the sealed
/// evidence API after a trusted real-corpus evaluation with an explicit universe.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MethodComparison {
    baseline: PerConceptMetrics,
    candidate: PerConceptMetrics,
    macro_f1_delta: f64,
    baseline_method: ConceptMatchingMethod,
    candidate_method: ConceptMatchingMethod,
    spread_factor: f32,
    #[serde(skip, default)]
    universe: Option<EvaluationUniverse>,
    #[serde(skip, default)]
    gold_coverage_complete: bool,
    #[serde(skip, default)]
    gold_fingerprint: String,
    #[serde(skip, default)]
    comparison_fingerprint: String,
    #[serde(skip, default)]
    real_sample: Option<RealLabelledSampleEvidence>,
}

impl MethodComparison {
    /// Metrics from the 0460 averaged-vector run.
    #[must_use]
    pub fn baseline(&self) -> &PerConceptMetrics {
        &self.baseline
    }

    /// Metrics from the new-method run.
    #[must_use]
    pub fn candidate(&self) -> &PerConceptMetrics {
        &self.candidate
    }

    /// Candidate macro F1 minus 0460 macro F1.
    #[must_use]
    pub fn macro_f1_delta(&self) -> f64 {
        self.macro_f1_delta
    }

    /// Matching implementation used for the baseline.
    #[must_use]
    pub const fn baseline_method(&self) -> ConceptMatchingMethod {
        self.baseline_method
    }

    /// Matching implementation used for the candidate.
    #[must_use]
    pub const fn candidate_method(&self) -> ConceptMatchingMethod {
        self.candidate_method
    }

    /// Shared spread factor of the compared runs.
    #[must_use]
    pub fn spread_factor(&self) -> f32 {
        self.spread_factor
    }

    /// Explicit evaluation universe, when this is a universe-aware comparison.
    #[must_use]
    pub fn universe(&self) -> Option<&EvaluationUniverse> {
        self.universe.as_ref()
    }

    /// Whether gold covers every pair in the explicit evaluation universe.
    #[must_use]
    pub fn gold_coverage_complete(&self) -> bool {
        self.gold_coverage_complete
    }

    /// Digest of the exact gold rows used for both evaluations.
    #[must_use]
    pub fn gold_fingerprint(&self) -> &str {
        &self.gold_fingerprint
    }

    /// Fingerprint of gold, universe, and both exact labelling runs.
    #[must_use]
    pub fn comparison_fingerprint(&self) -> &str {
        &self.comparison_fingerprint
    }

    /// Sealed real-sample evidence, when a trusted integration attached it.
    #[must_use]
    pub fn real_sample(&self) -> Option<&RealLabelledSampleEvidence> {
        self.real_sample.as_ref()
    }

    /// Whether the candidate has a strict, finite macro-F1 improvement.
    #[must_use]
    pub fn f1_improved(&self) -> bool {
        self.macro_f1_delta.is_finite() && self.macro_f1_delta > 0.0
    }

    /// Attaches sealed evidence after checking the exact comparison and coverage.
    pub fn with_real_sample(
        mut self,
        evidence: RealLabelledSampleEvidence,
    ) -> Result<Self, VocabularyEvaluationError> {
        let universe_matches = self.universe.as_ref().is_some_and(|universe| {
            universe.corpus_id == evidence.corpus_id && universe.scope_id == evidence.scope_id
        });
        if !universe_matches
            || evidence.comparison_fingerprint != self.comparison_fingerprint
            || self.comparison_fingerprint.is_empty()
            || evidence.gold_fingerprint != self.gold_fingerprint
            || self.gold_fingerprint.is_empty()
            || !self.gold_coverage_complete
            || self.baseline.concepts.is_empty()
            || self.baseline.unjudged_annotations != 0
            || self.candidate.unjudged_annotations != 0
            || self.baseline_method != ConceptMatchingMethod::AveragedVector0460
            || self.candidate_method != ConceptMatchingMethod::MultiVector
        {
            return Err(VocabularyEvaluationError::InvalidEvidence(
                "real-sample evidence does not match the exact complete comparison".into(),
            ));
        }
        self.real_sample = Some(evidence);
        Ok(self)
    }
}

/// Result of the fail-closed default-switch policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DefaultSwitchDecision {
    /// Keep the existing 0460 default because the candidate did not improve.
    Keep0460,
    /// Switch only after a strict improvement on a real labelled sample.
    SwitchToCandidate,
    /// Keep the existing default because the evidence is not sufficient.
    InsufficientEvidence,
}

/// Failure while reading or scoring vocabulary evaluation data.
#[derive(Debug, thiserror::Error)]
pub enum VocabularyEvaluationError {
    /// The gold CSV could not be parsed.
    #[error("gold CSV could not be parsed: {0}")]
    Csv(#[from] csv::Error),
    /// The gold CSV file could not be read.
    #[error("gold CSV filesystem failed: {0}")]
    Io(#[from] std::io::Error),
    /// A gold row or header has the wrong shape or value.
    #[error("gold row {row} is invalid: {reason}")]
    InvalidGoldRow {
        /// One-based CSV row number, including the header.
        row: usize,
        /// Human-readable validation detail.
        reason: String,
    },
    /// The same record/concept judgment occurs more than once.
    #[error("duplicate gold judgment for `{0}`")]
    DuplicateGoldRow(String),
    /// The same record/concept annotation occurs more than once in one generation.
    #[error("duplicate annotation for `{0}`")]
    DuplicateAnnotation(String),
    /// An annotation has an empty record or concept identity.
    #[error("annotation identity is invalid: {0}")]
    InvalidAnnotation(String),
    /// A sweep does not contain exactly one run for every factor from 3 through 9.
    #[error(
        "threshold sweep must contain exactly one run for every spread factor from 3 through 9"
    )]
    InvalidThresholdSweep,
    /// A labelling run lacks consistent method, request or configuration provenance.
    #[error("labelling run provenance is invalid: {0}")]
    InvalidLabellingRun(String),
    /// Real-sample evidence is incomplete, mismatched, or not sealed correctly.
    #[error("real labelled-sample evidence is invalid: {0}")]
    InvalidEvidence(String),
    /// The explicit evaluation universe or its gold coverage is invalid.
    #[error("evaluation universe is invalid: {0}")]
    InvalidEvaluationUniverse(String),
}

/// Validates programmatically constructed gold rows as well as parsed rows.
///
/// Duplicate pairs are rejected even when their labels agree: silently choosing
/// one would make precision and recall depend on input order.
pub fn validate_gold(gold: &[GoldRow]) -> Result<(), VocabularyEvaluationError> {
    if gold.is_empty() {
        return Err(VocabularyEvaluationError::InvalidGoldRow {
            row: 1,
            reason: "at least one gold judgment is required".into(),
        });
    }
    let mut seen = BTreeSet::new();
    for (index, row) in gold.iter().enumerate() {
        let row_number = index + 1;
        if row.record_id.trim().is_empty() || row.concept_uri.trim().is_empty() {
            return Err(VocabularyEvaluationError::InvalidGoldRow {
                row: row_number,
                reason: "record_id and concept_uri must not be empty".into(),
            });
        }
        if row.label > 1 {
            return Err(VocabularyEvaluationError::InvalidGoldRow {
                row: row_number,
                reason: "label must be 1 or 0".into(),
            });
        }
        let key = gold_key(&row.record_id, &row.concept_uri);
        if !seen.insert(key.clone()) {
            return Err(VocabularyEvaluationError::DuplicateGoldRow(format!(
                "{key:?}"
            )));
        }
    }
    Ok(())
}

/// Parses `record_id,concept_uri,label` CSV, where each label is `1` or `0`.
///
/// The header `label(1|0)` is accepted as an explicit alias for `label`.
/// Quoted CSV fields are handled by the `csv` crate. Empty files and files with
/// no judgments are rejected so an empty evaluation cannot look like a measured
/// result.
pub fn parse_gold_csv(input: &str) -> Result<Vec<GoldRow>, VocabularyEvaluationError> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .from_reader(input.as_bytes());
    let headers = reader.headers()?.clone();
    let valid_header = headers.len() == 3
        && headers
            .get(0)
            .is_some_and(|header| header.trim_start_matches('\u{feff}') == "record_id")
        && headers.get(1) == Some("concept_uri")
        && headers
            .get(2)
            .is_some_and(|header| matches!(header, "label" | "label(1|0)"));
    if !valid_header {
        return Err(VocabularyEvaluationError::InvalidGoldRow {
            row: 1,
            reason: "expected record_id,concept_uri,label (or label(1|0))".into(),
        });
    }

    let mut rows = Vec::new();
    for (index, record) in reader.records().enumerate() {
        let row_number = index + 2;
        let record = record?;
        if record.len() != 3 {
            return Err(VocabularyEvaluationError::InvalidGoldRow {
                row: row_number,
                reason: "expected three columns".into(),
            });
        }
        let record_id = record.get(0).unwrap_or_default();
        let concept_uri = record.get(1).unwrap_or_default();
        let label = match record.get(2).unwrap_or_default().trim() {
            "1" => 1,
            "0" => 0,
            _ => {
                return Err(VocabularyEvaluationError::InvalidGoldRow {
                    row: row_number,
                    reason: "label must be 1 or 0".into(),
                });
            }
        };
        if record_id.trim().is_empty() || concept_uri.trim().is_empty() {
            return Err(VocabularyEvaluationError::InvalidGoldRow {
                row: row_number,
                reason: "record_id and concept_uri must not be empty".into(),
            });
        }
        rows.push(GoldRow {
            record_id: record_id.into(),
            concept_uri: concept_uri.into(),
            label,
        });
    }
    if rows.is_empty() {
        return Err(VocabularyEvaluationError::InvalidGoldRow {
            row: 1,
            reason: "at least one gold judgment is required".into(),
        });
    }
    validate_gold(&rows)?;
    Ok(rows)
}

/// Reads and parses a gold CSV file.
pub fn load_gold_csv(path: impl AsRef<Path>) -> Result<Vec<GoldRow>, VocabularyEvaluationError> {
    parse_gold_csv(&std::fs::read_to_string(path)?)
}

/// Scores one complete annotation generation against human gold judgments.
///
/// An annotation is a predicted positive for its exact `(record_id,
/// concept_uri)` pair. Missing annotations on positive gold rows are false
/// negatives; annotations on negative gold rows are false positives. Predictions
/// outside the gold sample are counted as `unjudged_annotations`, not guessed to
/// be either positive or negative.
///
/// The caller must supply one active annotation generation. Duplicate pairs are
/// rejected rather than resolved by input order.
pub fn evaluate_vocabulary(
    gold: &[GoldRow],
    annotations: &[ConceptAnnotation],
) -> Result<PerConceptMetrics, VocabularyEvaluationError> {
    validate_gold(gold)?;
    let mut predicted = BTreeMap::new();
    for annotation in annotations {
        if annotation.record_id.trim().is_empty() || annotation.concept_uri.trim().is_empty() {
            return Err(VocabularyEvaluationError::InvalidAnnotation(format!(
                "{:?}",
                gold_key(&annotation.record_id, &annotation.concept_uri)
            )));
        }
        let key = gold_key(&annotation.record_id, &annotation.concept_uri);
        if predicted.insert(key.clone(), annotation).is_some() {
            return Err(VocabularyEvaluationError::DuplicateAnnotation(format!(
                "{key:?}"
            )));
        }
    }

    let gold_keys = gold
        .iter()
        .map(|row| gold_key(&row.record_id, &row.concept_uri))
        .collect::<BTreeSet<_>>();
    let unjudged_annotations = predicted
        .keys()
        .filter(|key| !gold_keys.contains(*key))
        .count();
    let mut counts: BTreeMap<&str, Counts> = BTreeMap::new();
    for row in gold {
        let key = gold_key(&row.record_id, &row.concept_uri);
        let is_predicted = predicted.contains_key(&key);
        let concept = counts.entry(row.concept_uri.as_str()).or_default();
        concept.gold_rows += 1;
        match (row.is_positive(), is_predicted) {
            (true, true) => concept.true_positives += 1,
            (true, false) => concept.false_negatives += 1,
            (false, true) => concept.false_positives += 1,
            (false, false) => concept.true_negatives += 1,
        }
    }

    let mut concepts = BTreeMap::new();
    let mut f1_sum = 0.0;
    for (concept_uri, counts) in counts {
        let precision = ratio(
            counts.true_positives,
            counts.true_positives + counts.false_positives,
        );
        let recall = ratio(
            counts.true_positives,
            counts.true_positives + counts.false_negatives,
        );
        let f1 = if precision + recall > 0.0 {
            2.0 * precision * recall / (precision + recall)
        } else {
            0.0
        };
        f1_sum += f1;
        concepts.insert(
            concept_uri.to_owned(),
            ConceptMetrics {
                gold_rows: counts.gold_rows,
                true_positives: counts.true_positives,
                false_positives: counts.false_positives,
                false_negatives: counts.false_negatives,
                true_negatives: counts.true_negatives,
                precision,
                recall,
                f1,
            },
        );
    }
    let macro_f1 = if concepts.is_empty() {
        0.0
    } else {
        f1_sum / concepts.len() as f64
    };
    Ok(PerConceptMetrics {
        concepts,
        macro_f1,
        unjudged_annotations,
    })
}

/// Scores seven actual labelling runs, one for each spread factor from 3 through 9.
///
/// Every run must carry the same method and request digest, and all configuration
/// fields except `spread_factor` must be identical. This makes the compared
/// inputs explicit and rejects a sweep that silently changes vocabulary, method,
/// minimum score, concept cap, or another setting between thresholds. Missing,
/// duplicate, or out-of-range factors are rejected.
pub fn evaluate_vocabulary_threshold_sweep(
    gold: &[GoldRow],
    runs: &[LabelledRun],
) -> Result<ThresholdSweep, VocabularyEvaluationError> {
    evaluate_vocabulary_threshold_sweep_impl(gold, None, runs)
}

/// Scores a threshold sweep against an explicit evaluation universe.
///
/// This is the universe-aware form for real evaluation. It records whether gold
/// covers every expected pair and fingerprints every exact run; an incomplete
/// universe is reported but cannot be used for default-switch attestation.
pub fn evaluate_vocabulary_threshold_sweep_in_universe(
    gold: &[GoldRow],
    universe: &EvaluationUniverse,
    runs: &[LabelledRun],
) -> Result<ThresholdSweep, VocabularyEvaluationError> {
    evaluate_vocabulary_threshold_sweep_impl(gold, Some(universe), runs)
}

fn evaluate_vocabulary_threshold_sweep_impl(
    gold: &[GoldRow],
    universe: Option<&EvaluationUniverse>,
    runs: &[LabelledRun],
) -> Result<ThresholdSweep, VocabularyEvaluationError> {
    if runs.len() != THRESHOLD_SWEEP_SPREAD_FACTORS.len() {
        return Err(VocabularyEvaluationError::InvalidThresholdSweep);
    }
    let gold_coverage_complete = if let Some(universe) = universe {
        validate_gold_against_universe(gold, universe)?
    } else {
        false
    };
    let first = &runs[0];
    validate_run(first)?;
    let method = first.method;
    let request_digest = first.request_digest.clone();
    let base_config = config_without_spread(&first.config);
    for run in runs {
        validate_run(run)?;
        if run.method != method
            || run.request_digest != request_digest
            || config_without_spread(&run.config) != base_config
        {
            return Err(VocabularyEvaluationError::InvalidLabellingRun(
                "sweep runs must share method, request digest, and non-spread configuration".into(),
            ));
        }
    }
    if runs
        .iter()
        .any(|run| !THRESHOLD_SWEEP_SPREAD_FACTORS.contains(&run.spread_factor()))
    {
        return Err(VocabularyEvaluationError::InvalidThresholdSweep);
    }

    let mut points = Vec::with_capacity(THRESHOLD_SWEEP_SPREAD_FACTORS.len());
    let mut run_fingerprints = Vec::with_capacity(THRESHOLD_SWEEP_SPREAD_FACTORS.len());
    for factor in THRESHOLD_SWEEP_SPREAD_FACTORS {
        let matching = runs
            .iter()
            .filter(|run| run.spread_factor() == factor)
            .collect::<Vec<_>>();
        if matching.len() != 1 {
            return Err(VocabularyEvaluationError::InvalidThresholdSweep);
        }
        let run = matching[0];
        points.push(ThresholdSweepPoint {
            spread_factor: factor,
            metrics: evaluate_vocabulary(gold, &run.annotations)?,
        });
        run_fingerprints.push(run_fingerprint(run)?);
    }
    Ok(ThresholdSweep {
        points,
        method,
        request_digest,
        gold_fingerprint: gold_fingerprint(gold),
        universe: universe.cloned(),
        gold_coverage_complete,
        run_fingerprints,
    })
}

/// Compares caller-supplied 0460 and new-method annotation generations on the
/// same gold rows and with identical labelling configuration.
///
/// The baseline must come from the old averaged-vector labeller, not from a
/// multi-vector run relabelled with different thresholds. The current worker does
/// not expose that old labeller, so this harness compares actual runs rather than
/// attempting to reconstruct 0460 from new annotations. The returned comparison
/// is deliberately unverified for default-switch purposes; only sealed real-sample
/// evidence can change that.
pub fn compare_vocabulary_methods(
    gold: &[GoldRow],
    baseline: &LabelledRun,
    candidate: &LabelledRun,
) -> Result<MethodComparison, VocabularyEvaluationError> {
    compare_vocabulary_methods_impl(gold, None, baseline, candidate)
}

/// Compares two runs against an explicit corpus/scope evaluation universe.
///
/// Unlike the unverified compatibility wrapper, this form records exact universe
/// coverage and run fingerprints so a trusted integration can bind sealed real-
/// sample evidence to the precise comparison.
pub fn compare_vocabulary_methods_in_universe(
    gold: &[GoldRow],
    universe: &EvaluationUniverse,
    baseline: &LabelledRun,
    candidate: &LabelledRun,
) -> Result<MethodComparison, VocabularyEvaluationError> {
    compare_vocabulary_methods_impl(gold, Some(universe), baseline, candidate)
}

fn compare_vocabulary_methods_impl(
    gold: &[GoldRow],
    universe: Option<&EvaluationUniverse>,
    baseline: &LabelledRun,
    candidate: &LabelledRun,
) -> Result<MethodComparison, VocabularyEvaluationError> {
    validate_run(baseline)?;
    validate_run(candidate)?;
    if baseline.method != ConceptMatchingMethod::AveragedVector0460
        || candidate.method != ConceptMatchingMethod::MultiVector
    {
        return Err(VocabularyEvaluationError::InvalidLabellingRun(
            "comparison requires an AveragedVector0460 baseline and MultiVector candidate".into(),
        ));
    }
    if baseline.config != candidate.config {
        return Err(VocabularyEvaluationError::InvalidLabellingRun(
            "method comparison requires identical labelling configurations".into(),
        ));
    }
    let gold_coverage_complete = if let Some(universe) = universe {
        validate_gold_against_universe(gold, universe)?
    } else {
        false
    };
    let baseline_metrics = evaluate_vocabulary(gold, &baseline.annotations)?;
    let candidate_metrics = evaluate_vocabulary(gold, &candidate.annotations)?;
    let baseline_run_fingerprint = run_fingerprint(baseline)?;
    let candidate_run_fingerprint = run_fingerprint(candidate)?;
    let gold_fingerprint = gold_fingerprint(gold);
    let comparison_fingerprint = comparison_fingerprint(
        &gold_fingerprint,
        universe,
        &baseline_run_fingerprint,
        &candidate_run_fingerprint,
    );
    Ok(MethodComparison {
        macro_f1_delta: candidate_metrics.macro_f1 - baseline_metrics.macro_f1,
        baseline: baseline_metrics,
        candidate: candidate_metrics,
        baseline_method: baseline.method,
        candidate_method: candidate.method,
        spread_factor: baseline.config.spread_factor,
        universe: universe.cloned(),
        gold_coverage_complete,
        gold_fingerprint,
        comparison_fingerprint,
        real_sample: None,
    })
}

/// Applies the default-switch policy without changing any labelling configuration.
///
/// A switch requires sealed real-target-corpus evidence, a matching non-empty gold
/// fingerprint, complete judged coverage on both sides, the expected method pair,
/// and a strict macro-F1 improvement over 0460. Publicly evaluated comparisons and
/// synthetic evidence always return `InsufficientEvidence`; ties and regressions
/// return `Keep0460` once valid real-sample evidence is present.
#[must_use]
pub fn default_switch_decision(comparison: &MethodComparison) -> DefaultSwitchDecision {
    let evidence_is_valid = comparison.real_sample.as_ref().is_some_and(|evidence| {
        let universe_matches = comparison.universe.as_ref().is_some_and(|universe| {
            universe.corpus_id == evidence.corpus_id && universe.scope_id == evidence.scope_id
        });
        universe_matches
            && !comparison.comparison_fingerprint.is_empty()
            && evidence.comparison_fingerprint == comparison.comparison_fingerprint
            && !comparison.gold_fingerprint.is_empty()
            && evidence.gold_fingerprint == comparison.gold_fingerprint
    });
    if !evidence_is_valid
        || !comparison.gold_coverage_complete
        || comparison.baseline.concepts.is_empty()
        || comparison.baseline.unjudged_annotations != 0
        || comparison.candidate.unjudged_annotations != 0
        || comparison.baseline_method != ConceptMatchingMethod::AveragedVector0460
        || comparison.candidate_method != ConceptMatchingMethod::MultiVector
    {
        DefaultSwitchDecision::InsufficientEvidence
    } else if comparison.f1_improved() {
        DefaultSwitchDecision::SwitchToCandidate
    } else {
        DefaultSwitchDecision::Keep0460
    }
}

fn validate_gold_against_universe(
    gold: &[GoldRow],
    universe: &EvaluationUniverse,
) -> Result<bool, VocabularyEvaluationError> {
    validate_gold(gold)?;
    validate_universe(universe)?;
    for row in gold {
        let pair = (row.record_id.clone(), row.concept_uri.clone());
        if !universe.expected_pairs.contains(&pair) {
            return Err(VocabularyEvaluationError::InvalidEvaluationUniverse(
                format!(
                    "gold pair `{}/{}` is outside the evaluation universe",
                    row.record_id, row.concept_uri
                ),
            ));
        }
    }
    Ok(gold.len() == universe.expected_pairs.len())
}

fn validate_universe(universe: &EvaluationUniverse) -> Result<(), VocabularyEvaluationError> {
    if universe.corpus_id.trim().is_empty() || universe.scope_id.trim().is_empty() {
        return Err(VocabularyEvaluationError::InvalidEvaluationUniverse(
            "corpus_id and scope_id must not be empty".into(),
        ));
    }
    if universe.expected_pairs.is_empty()
        || universe
            .expected_pairs
            .iter()
            .any(|(record_id, concept_uri)| {
                record_id.trim().is_empty() || concept_uri.trim().is_empty()
            })
    {
        return Err(VocabularyEvaluationError::InvalidEvaluationUniverse(
            "expected_pairs must be non-empty and contain valid identities".into(),
        ));
    }
    Ok(())
}

fn run_fingerprint(run: &LabelledRun) -> Result<String, VocabularyEvaluationError> {
    let bytes = serde_json::to_vec(run).map_err(|error| {
        VocabularyEvaluationError::InvalidLabellingRun(format!(
            "could not fingerprint labelling run: {error}"
        ))
    })?;
    Ok(fingerprint_bytes(b"labelling-run/1", &bytes))
}

fn comparison_fingerprint(
    gold_fingerprint: &str,
    universe: Option<&EvaluationUniverse>,
    baseline_run_fingerprint: &str,
    candidate_run_fingerprint: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"vocabulary-comparison/1");
    hash_evaluation_field(&mut hasher, gold_fingerprint.as_bytes());
    if let Some(universe) = universe {
        hash_evaluation_field(&mut hasher, universe_fingerprint(universe).as_bytes());
    } else {
        hash_evaluation_field(&mut hasher, b"no-explicit-universe");
    }
    hash_evaluation_field(&mut hasher, baseline_run_fingerprint.as_bytes());
    hash_evaluation_field(&mut hasher, candidate_run_fingerprint.as_bytes());
    finish_hash(hasher)
}

fn universe_fingerprint(universe: &EvaluationUniverse) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"vocabulary-universe/1");
    hash_evaluation_field(&mut hasher, universe.corpus_id.as_bytes());
    hash_evaluation_field(&mut hasher, universe.scope_id.as_bytes());
    hasher.update((universe.expected_pairs.len() as u64).to_le_bytes());
    for (record_id, concept_uri) in &universe.expected_pairs {
        hash_evaluation_field(&mut hasher, record_id.as_bytes());
        hash_evaluation_field(&mut hasher, concept_uri.as_bytes());
    }
    finish_hash(hasher)
}

fn fingerprint_bytes(marker: &[u8], bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(marker);
    hasher.update(bytes);
    finish_hash(hasher)
}

fn finish_hash(hasher: Sha256) -> String {
    hasher
        .finalize()
        .iter()
        .fold(String::new(), |mut hex, byte| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

fn validate_run(run: &LabelledRun) -> Result<(), VocabularyEvaluationError> {
    if run.request_digest.trim().is_empty() {
        return Err(VocabularyEvaluationError::InvalidLabellingRun(
            "request_digest must not be empty".into(),
        ));
    }
    run.config
        .validate()
        .map_err(|error| VocabularyEvaluationError::InvalidLabellingRun(error.to_string()))
}

fn config_without_spread(config: &LabellingConfig) -> LabellingConfig {
    let mut config = config.clone();
    config.spread_factor = 0.0;
    config
}

fn gold_fingerprint(gold: &[GoldRow]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"vocabulary-gold/1");
    hasher.update((gold.len() as u64).to_le_bytes());
    for row in gold {
        hash_evaluation_field(&mut hasher, row.record_id.as_bytes());
        hash_evaluation_field(&mut hasher, row.concept_uri.as_bytes());
        hasher.update([row.label]);
    }
    hasher
        .finalize()
        .iter()
        .fold(String::new(), |mut hex, byte| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

fn hash_evaluation_field(hasher: &mut Sha256, value: &[u8]) {
    hasher.update((value.len() as u64).to_le_bytes());
    hasher.update(value);
}

#[derive(Debug, Default)]
struct Counts {
    gold_rows: usize,
    true_positives: usize,
    false_positives: usize,
    false_negatives: usize,
    true_negatives: usize,
}

fn ratio(numerator: usize, denominator: usize) -> f64 {
    if denominator == 0 {
        0.0
    } else {
        numerator as f64 / denominator as f64
    }
}

fn gold_key(record_id: &str, concept_uri: &str) -> (String, String) {
    (record_id.into(), concept_uri.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_semantic_worker::semantic_storage::ConceptEvidenceKind;

    #[test]
    fn gold_csv_parser_accepts_binary_labels() {
        let rows = parse_gold_csv(
            "record_id,concept_uri,label\nrecord-1,urn:concept:a,1\nrecord-2,urn:concept:a,0\n",
        )
        .expect("valid gold CSV");

        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].record_id, "record-1");
        assert_eq!(rows[0].concept_uri, "urn:concept:a");
        assert_eq!(rows[0].label, 1);
        assert_eq!(rows[1].label, 0);
    }

    const TEN_ROW_GOLD_CSV: &str = concat!(
        "record_id,concept_uri,label\n",
        "r1,urn:concept:a,1\n",
        "r2,urn:concept:a,1\n",
        "r3,urn:concept:a,1\n",
        "r4,urn:concept:a,0\n",
        "r5,urn:concept:b,1\n",
        "r6,urn:concept:b,1\n",
        "r7,urn:concept:b,0\n",
        "r8,urn:concept:b,0\n",
        "r9,urn:concept:b,1\n",
        "r10,urn:concept:b,0\n",
    );

    fn synthetic_gold() -> Vec<GoldRow> {
        parse_gold_csv(TEN_ROW_GOLD_CSV).expect("synthetic gold")
    }

    fn evaluation_universe() -> EvaluationUniverse {
        let gold = synthetic_gold();
        EvaluationUniverse {
            corpus_id: "synthetic-corpus".into(),
            scope_id: "synthetic-scope".into(),
            expected_pairs: gold
                .iter()
                .map(|row| (row.record_id.clone(), row.concept_uri.clone()))
                .collect(),
        }
    }

    fn annotation(record_id: &str, concept_uri: &str) -> ConceptAnnotation {
        ConceptAnnotation {
            record_id: record_id.into(),
            concept_uri: concept_uri.into(),
            confidence: 0.8,
            supporting_chunk_ids: Vec::new(),
            evidence_kind: ConceptEvidenceKind::Vector,
            best_label_text: "synthetic label".into(),
            score: 0.8,
            threshold: 0.2,
        }
    }

    fn fixed_annotations() -> Vec<ConceptAnnotation> {
        vec![
            annotation("r1", "urn:concept:a"),
            annotation("r3", "urn:concept:a"),
            annotation("r4", "urn:concept:a"),
            annotation("r5", "urn:concept:b"),
            annotation("r7", "urn:concept:b"),
            annotation("r9", "urn:concept:b"),
            annotation("r11", "urn:concept:a"),
        ]
    }

    fn complete_fixed_annotations() -> Vec<ConceptAnnotation> {
        fixed_annotations().into_iter().take(6).collect()
    }

    fn sweep_annotations(spread_factor: i32) -> Vec<ConceptAnnotation> {
        match spread_factor {
            3 => (1..=10)
                .map(|number| {
                    let concept = if number <= 4 { "a" } else { "b" };
                    annotation(&format!("r{number}"), &format!("urn:concept:{concept}"))
                })
                .collect(),
            6 => fixed_annotations(),
            9 => vec![
                annotation("r1", "urn:concept:a"),
                annotation("r3", "urn:concept:a"),
                annotation("r5", "urn:concept:b"),
                annotation("r9", "urn:concept:b"),
            ],
            _ => Vec::new(),
        }
    }

    fn run(
        method: ConceptMatchingMethod,
        request_digest: &str,
        spread_factor: f32,
        annotations: Vec<ConceptAnnotation>,
    ) -> LabelledRun {
        LabelledRun {
            method,
            request_digest: request_digest.into(),
            config: LabellingConfig {
                spread_factor,
                ..LabellingConfig::default()
            },
            annotations,
        }
    }

    #[test]
    fn ten_row_gold_file_matches_hand_computed_metrics() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("gold.csv");
        std::fs::write(&path, TEN_ROW_GOLD_CSV).expect("write synthetic gold file");
        let gold = load_gold_csv(path).expect("read synthetic gold file");
        assert_eq!(gold.len(), 10);

        // The last prediction was not judged by the ten-row sample. It is
        // reported separately and cannot silently become a false positive.
        let annotations = fixed_annotations();
        let report = evaluate_vocabulary(&gold, &annotations).expect("evaluate synthetic rows");

        let a = report.concepts.get("urn:concept:a").expect("concept A");
        assert_eq!(a.true_positives, 2);
        assert_eq!(a.false_positives, 1);
        assert_eq!(a.false_negatives, 1);
        assert_eq!(a.true_negatives, 0);
        assert!((a.precision - 2.0 / 3.0).abs() < 1e-12);
        assert!((a.recall - 2.0 / 3.0).abs() < 1e-12);
        assert!((a.f1 - 2.0 / 3.0).abs() < 1e-12);

        let b = report.concepts.get("urn:concept:b").expect("concept B");
        assert_eq!(b.true_positives, 2);
        assert_eq!(b.false_positives, 1);
        assert_eq!(b.false_negatives, 1);
        assert_eq!(b.true_negatives, 2);
        assert!((b.precision - 2.0 / 3.0).abs() < 1e-12);
        assert!((b.recall - 2.0 / 3.0).abs() < 1e-12);
        assert!((b.f1 - 2.0 / 3.0).abs() < 1e-12);
        assert!((report.macro_f1 - 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(report.unjudged_annotations, 1);
    }

    #[test]
    fn threshold_sweep_covers_three_through_nine_with_hand_computed_points() {
        let gold = synthetic_gold();
        let universe = evaluation_universe();
        let runs = (3..=9)
            .map(|spread_factor| {
                run(
                    ConceptMatchingMethod::MultiVector,
                    "synthetic-request",
                    spread_factor as f32,
                    sweep_annotations(spread_factor),
                )
            })
            .collect::<Vec<_>>();

        let sweep = evaluate_vocabulary_threshold_sweep_in_universe(&gold, &universe, &runs)
            .expect("complete synthetic threshold sweep");
        assert_eq!(sweep.points.len(), 7);
        assert_eq!(sweep.run_fingerprints.len(), 7);
        assert!(sweep.gold_coverage_complete);
        assert_eq!(
            sweep.universe.as_ref().map(|item| item.corpus_id.as_str()),
            Some("synthetic-corpus")
        );
        assert_eq!(sweep.method, ConceptMatchingMethod::MultiVector);
        assert_eq!(sweep.request_digest, "synthetic-request");
        assert_eq!(
            sweep
                .points
                .iter()
                .map(|point| point.spread_factor)
                .collect::<Vec<_>>(),
            vec![3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]
        );

        let at_three = &sweep.points[0].metrics;
        assert!((at_three.macro_f1 - 16.0 / 21.0).abs() < 1e-12);
        assert!((at_three.concepts["urn:concept:a"].f1 - 6.0 / 7.0).abs() < 1e-12);
        assert!((at_three.concepts["urn:concept:b"].f1 - 2.0 / 3.0).abs() < 1e-12);

        let at_six = &sweep.points[3].metrics;
        assert!((at_six.macro_f1 - 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(at_six.unjudged_annotations, 1);

        let at_nine = &sweep.points[6].metrics;
        assert!((at_nine.macro_f1 - 0.8).abs() < 1e-12);
        assert!((at_nine.concepts["urn:concept:a"].recall - 2.0 / 3.0).abs() < 1e-12);
        assert!((at_nine.concepts["urn:concept:b"].precision - 1.0).abs() < 1e-12);
    }

    #[test]
    fn sweep_requires_method_config_and_request_provenance() {
        let gold = synthetic_gold();
        let runs = (3..=9)
            .map(|spread_factor| {
                run(
                    ConceptMatchingMethod::MultiVector,
                    "synthetic-request",
                    spread_factor as f32,
                    sweep_annotations(spread_factor),
                )
            })
            .collect::<Vec<_>>();
        let sweep = evaluate_vocabulary_threshold_sweep(&gold, &runs)
            .expect("provenance-complete synthetic sweep");
        assert_eq!(sweep.points.len(), 7);

        let mut wrong_method = runs.clone();
        wrong_method[0].method = ConceptMatchingMethod::AveragedVector0460;
        assert!(matches!(
            evaluate_vocabulary_threshold_sweep(&gold, &wrong_method),
            Err(VocabularyEvaluationError::InvalidLabellingRun(_))
        ));

        let mut changed_config = runs.clone();
        changed_config[0].config.min_score = 0.4;
        assert!(matches!(
            evaluate_vocabulary_threshold_sweep(&gold, &changed_config),
            Err(VocabularyEvaluationError::InvalidLabellingRun(_))
        ));

        let mut changed_request = runs.clone();
        changed_request[0].request_digest = "different-request".into();
        assert!(matches!(
            evaluate_vocabulary_threshold_sweep(&gold, &changed_request),
            Err(VocabularyEvaluationError::InvalidLabellingRun(_))
        ));
    }

    #[test]
    fn threshold_sweep_rejects_missing_and_duplicate_factors() {
        let gold = synthetic_gold();
        let runs = (3..=9)
            .map(|spread_factor| {
                run(
                    ConceptMatchingMethod::MultiVector,
                    "synthetic-request",
                    spread_factor as f32,
                    sweep_annotations(spread_factor),
                )
            })
            .collect::<Vec<_>>();
        assert!(matches!(
            evaluate_vocabulary_threshold_sweep(&gold, &runs[..6]),
            Err(VocabularyEvaluationError::InvalidThresholdSweep)
        ));

        let mut duplicate = runs.clone();
        duplicate[1].config.spread_factor = 3.0;
        assert!(matches!(
            evaluate_vocabulary_threshold_sweep(&gold, &duplicate),
            Err(VocabularyEvaluationError::InvalidThresholdSweep)
        ));
    }

    #[test]
    fn default_switch_requires_sealed_real_sample_complete_gold_and_strict_improvement() {
        let gold = synthetic_gold();
        let universe = evaluation_universe();
        let baseline = run(
            ConceptMatchingMethod::AveragedVector0460,
            "baseline-request",
            6.0,
            fixed_annotations(),
        );
        let candidate = run(
            ConceptMatchingMethod::MultiVector,
            "candidate-request",
            6.0,
            sweep_annotations(9),
        );
        let comparison = compare_vocabulary_methods(&gold, &baseline, &candidate)
            .expect("compare synthetic method runs");
        assert!(comparison.f1_improved());
        assert!((comparison.macro_f1_delta() - (0.8 - 2.0 / 3.0)).abs() < 1e-12);
        // Public evaluation never self-attests real-sample provenance.
        assert_eq!(
            default_switch_decision(&comparison),
            DefaultSwitchDecision::InsufficientEvidence
        );

        // This is a unit-test fixture for the sealed policy branch, not a real
        // corpus evaluation. Remove the unjudged prediction for complete coverage.
        let complete_baseline = run(
            ConceptMatchingMethod::AveragedVector0460,
            "baseline-request",
            6.0,
            complete_fixed_annotations(),
        );
        let complete_candidate = run(
            ConceptMatchingMethod::MultiVector,
            "candidate-request",
            6.0,
            sweep_annotations(9),
        );
        let complete = compare_vocabulary_methods_in_universe(
            &gold,
            &universe,
            &complete_baseline,
            &complete_candidate,
        )
        .expect("compare complete synthetic policy fixture");
        let evidence = RealLabelledSampleEvidence::for_comparison(&complete)
            .expect("sealed evidence for complete policy fixture");
        let attested = complete
            .with_real_sample(evidence)
            .expect("complete policy fixture attestation");
        assert_eq!(
            default_switch_decision(&attested),
            DefaultSwitchDecision::SwitchToCandidate
        );
        let encoded = serde_json::to_string(&attested).expect("serialize comparison");
        let decoded: MethodComparison =
            serde_json::from_str(&encoded).expect("deserialize comparison");
        assert_eq!(
            default_switch_decision(&decoded),
            DefaultSwitchDecision::InsufficientEvidence
        );

        let no_improvement = compare_vocabulary_methods_in_universe(
            &gold,
            &universe,
            &complete_baseline,
            &run(
                ConceptMatchingMethod::MultiVector,
                "candidate-request",
                6.0,
                complete_fixed_annotations(),
            ),
        )
        .expect("compare identical complete runs");
        let evidence = RealLabelledSampleEvidence::for_comparison(&no_improvement)
            .expect("sealed evidence for no-improvement fixture");
        let attested = no_improvement
            .with_real_sample(evidence)
            .expect("complete no-improvement fixture");
        assert_eq!(
            default_switch_decision(&attested),
            DefaultSwitchDecision::Keep0460
        );

        // An incomplete gold sample cannot be attested for a switch even when
        // the candidate has a higher macro F1.
        let incomplete =
            compare_vocabulary_methods_in_universe(&gold, &universe, &baseline, &candidate)
                .expect("compare incomplete synthetic fixture");
        let evidence = RealLabelledSampleEvidence::for_comparison(&incomplete)
            .expect("sealed evidence for incomplete fixture");
        assert!(matches!(
            incomplete.with_real_sample(evidence),
            Err(VocabularyEvaluationError::InvalidEvidence(_))
        ));
        assert_eq!(LabellingConfig::default().spread_factor, 6.0);
    }

    #[test]
    fn real_sample_evidence_is_bound_to_exact_comparison_and_universe() {
        let gold = synthetic_gold();
        let universe = EvaluationUniverse {
            corpus_id: "synthetic-corpus".into(),
            scope_id: "synthetic-scope".into(),
            expected_pairs: gold
                .iter()
                .map(|row| (row.record_id.clone(), row.concept_uri.clone()))
                .collect(),
        };
        let baseline = run(
            ConceptMatchingMethod::AveragedVector0460,
            "baseline-request",
            6.0,
            complete_fixed_annotations(),
        );
        let candidate = run(
            ConceptMatchingMethod::MultiVector,
            "candidate-request",
            6.0,
            sweep_annotations(9),
        );
        let comparison =
            compare_vocabulary_methods_in_universe(&gold, &universe, &baseline, &candidate)
                .expect("compare complete synthetic fixture");
        let evidence = RealLabelledSampleEvidence::for_comparison(&comparison)
            .expect("sealed evidence for comparison");
        let attested = comparison
            .with_real_sample(evidence)
            .expect("attest complete comparison");
        assert_eq!(
            default_switch_decision(&attested),
            DefaultSwitchDecision::SwitchToCandidate
        );

        let different = compare_vocabulary_methods_in_universe(
            &gold,
            &universe,
            &baseline,
            &run(
                ConceptMatchingMethod::MultiVector,
                "candidate-request",
                6.0,
                sweep_annotations(3),
            ),
        )
        .expect("compare a different annotation run");
        let wrong_evidence = RealLabelledSampleEvidence::for_comparison(&different)
            .expect("evidence for different comparison");
        let comparison_for_wrong_evidence =
            compare_vocabulary_methods_in_universe(&gold, &universe, &baseline, &candidate)
                .expect("compare original annotation run again");
        assert!(matches!(
            comparison_for_wrong_evidence.with_real_sample(wrong_evidence),
            Err(VocabularyEvaluationError::InvalidEvidence(_))
        ));

        let mut incomplete_universe = universe.clone();
        incomplete_universe
            .expected_pairs
            .insert(("unjudged-record".into(), "urn:concept:a".into()));
        let incomplete = compare_vocabulary_methods_in_universe(
            &gold,
            &incomplete_universe,
            &baseline,
            &candidate,
        )
        .expect("compare with incomplete universe");
        assert!(!incomplete.gold_coverage_complete());
        let evidence = RealLabelledSampleEvidence::for_comparison(&incomplete)
            .expect("evidence for incomplete comparison");
        assert!(matches!(
            incomplete.with_real_sample(evidence),
            Err(VocabularyEvaluationError::InvalidEvidence(_))
        ));
    }

    #[test]
    fn empty_programmatic_gold_is_rejected() {
        let results = [
            validate_gold(&[]),
            evaluate_vocabulary(&[], &[]).map(|_| ()),
        ];
        assert!(results.into_iter().all(|result| matches!(
            result,
            Err(VocabularyEvaluationError::InvalidGoldRow { .. })
        )));
    }

    #[test]
    fn nul_characters_cannot_collide_pair_keys() {
        let gold = vec![
            GoldRow {
                record_id: "a\0b".into(),
                concept_uri: "c".into(),
                label: 1,
            },
            GoldRow {
                record_id: "a".into(),
                concept_uri: "b\0c".into(),
                label: 0,
            },
        ];
        let annotations = gold
            .iter()
            .map(|row| annotation(&row.record_id, &row.concept_uri))
            .collect::<Vec<_>>();
        let report = evaluate_vocabulary(&gold, &annotations).expect("distinct tuple keys");
        assert_eq!(report.concepts.len(), 2);
        assert_eq!(report.unjudged_annotations, 0);
    }

    #[test]
    fn gold_csv_rejects_invalid_labels_and_duplicate_pairs() {
        assert!(matches!(
            parse_gold_csv("record_id,concept_uri,label\nr1,urn:a,2\n"),
            Err(VocabularyEvaluationError::InvalidGoldRow { .. })
        ));
        assert!(matches!(
            parse_gold_csv("record_id,concept_uri,label(1|0)\nr1,urn:a,1\nr1,urn:a,0\n"),
            Err(VocabularyEvaluationError::DuplicateGoldRow(_))
        ));
        let alias = parse_gold_csv("record_id,concept_uri,label(1|0)\nr1,urn:a,1\n")
            .expect("explicit binary-label header");
        assert_eq!(alias[0].label, 1);
    }
}
