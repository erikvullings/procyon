//! Pure, database-free aggregation of streamed vocabulary concept hits (task 0481).
//!
//! The input is a single pass over [`ConceptHit`] values. Dates come from the
//! metadata element of `section_path`, while numeric facets come from retained
//! JSONL provenance; no catalog or other stored state is consulted here.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::vocabulary_themes::ConceptHit;

const MAX_SOURCES: usize = 50;
const MAX_EDGES: usize = 200;
const MAX_TIMELINE_POINTS: usize = 2_000;
const PASSAGES_PER_CONCEPT: usize = 5;
const EMERGING_BASELINE_BUCKETS: usize = 6;
const MIN_EDGE_COUNT: u64 = 5;
const MIN_EDGE_LIFT: f64 = 1.5;
const MIN_AUTO_BUCKETS: i64 = 20;
const MAX_AUTO_BUCKETS: i64 = 200;
const DAY_MS: i64 = 86_400_000;
const EXCERPT_CHARS: usize = 400;

/// Validation failure local to concept analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AnalysisError {
    /// The supplied analysis configuration is outside its supported bounds.
    #[error("invalid concept analysis configuration")]
    InvalidConfiguration,
}

/// Parameters for a concept analysis pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ConceptAnalysisConfig {
    /// Annotations below this confidence are ignored; must be in `[0, 1]`.
    pub min_confidence: f32,
    /// Inclusive lower bound for the record date, in Unix milliseconds.
    pub date_from_ms: Option<i64>,
    /// Inclusive upper bound for the record date, in Unix milliseconds.
    pub date_to_ms: Option<i64>,
    /// Optional allow-list of source identities.
    pub source_ids: Option<Vec<String>>,
    /// Optional allow-list of concept URIs.
    pub concepts: Option<Vec<String>>,
    /// Optional numeric provenance facet used to weight counts.
    pub weight_by: Option<String>,
    /// Maximum number of sources in the matrix; default 50, maximum 50.
    pub max_sources: usize,
    /// Maximum number of co-occurrence edges; default 200, maximum 200.
    pub max_edges: usize,
}

impl Default for ConceptAnalysisConfig {
    fn default() -> Self {
        Self {
            min_confidence: 0.0,
            date_from_ms: None,
            date_to_ms: None,
            source_ids: None,
            concepts: None,
            weight_by: None,
            max_sources: MAX_SOURCES,
            max_edges: MAX_EDGES,
        }
    }
}

impl ConceptAnalysisConfig {
    /// Checks confidence, date ordering, and the source/edge caps.
    ///
    /// # Errors
    ///
    /// Returns [`AnalysisError::InvalidConfiguration`] for an invalid value.
    pub fn validate(&self) -> Result<(), AnalysisError> {
        if !self.min_confidence.is_finite()
            || !(0.0..=1.0).contains(&self.min_confidence)
            || self
                .date_from_ms
                .zip(self.date_to_ms)
                .is_some_and(|(from, to)| from > to)
            || self.max_sources > MAX_SOURCES
            || self.max_edges > MAX_EDGES
        {
            return Err(AnalysisError::InvalidConfiguration);
        }
        Ok(())
    }
}

/// UTC bucket size used for the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BucketGranularity {
    /// Calendar day, starting at UTC midnight.
    Day,
    /// Monday-starting week, starting at UTC midnight.
    Week,
    /// Calendar month, starting at UTC midnight on the first day.
    Month,
}

/// One concept's count in one timeline bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineSeries {
    /// Concept identity.
    pub concept_uri: String,
    /// Distinct chunks carrying this concept in the bucket.
    pub count: u64,
    /// Sum of the configured facet weights, defaulting to one per chunk.
    pub weighted: f64,
}

/// Counts for all concepts in one timeline bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelinePoint {
    /// UTC start of the bucket in Unix milliseconds.
    pub bucket_start_ms: i64,
    /// Own-concept series, sorted by concept URI.
    pub series: Vec<TimelineSeries>,
}

/// One source/concept cell in the source matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceConceptCell {
    /// Source identity.
    pub source_id: String,
    /// Concept identity.
    pub concept_uri: String,
    /// Distinct chunks carrying this concept in this source.
    pub count: u64,
    /// Cell count divided by the source's total concept count.
    pub share: f32,
    /// Sum of the configured facet weights for the cell.
    pub weighted: f64,
}

/// Ranked source/concept matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceConceptMatrix {
    /// Selected sources, ranked by total count and then by source identity.
    pub sources: Vec<String>,
    /// Concepts observed in the selected sources, sorted by URI.
    pub concepts: Vec<String>,
    /// Observed non-zero cells for the selected sources and concepts.
    pub cells: Vec<SourceConceptCell>,
}

/// A statistically associated pair of concepts in the same chunk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CooccurrenceEdge {
    /// Lexicographically first concept URI.
    pub concept_a: String,
    /// Lexicographically second concept URI.
    pub concept_b: String,
    /// Number of matched chunks containing both concepts.
    pub count: u64,
    /// Pair probability divided by the product of the individual probabilities.
    pub lift: f64,
}

/// A concept whose latest timeline share is rising relative to its baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmergingConcept {
    /// Concept identity.
    pub concept_uri: String,
    /// Start of the latest timeline bucket in Unix milliseconds.
    pub latest_bucket_start_ms: i64,
    /// Distinct chunks carrying the concept in the latest bucket.
    pub latest_count: u64,
    /// Concept count divided by all concept counts in the latest bucket.
    pub latest_share: f32,
    /// Mean concept share over the previous six present timeline buckets.
    pub baseline_share: f32,
    /// Latest share divided by baseline share.
    pub ratio: f32,
}

/// A bounded, high-confidence passage for one concept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysisPassage {
    /// Concept identity.
    pub concept_uri: String,
    /// Chunk identity.
    pub chunk_id: String,
    /// Logical document identity.
    pub document_id: String,
    /// Source identity.
    pub source_id: String,
    /// Position within the source document.
    pub source_position: u32,
    /// Structural heading hierarchy.
    pub section_path: Vec<String>,
    /// Serialized strongest source provenance.
    pub provenance: String,
    /// Chunk text truncated to at most 400 Unicode scalar values.
    pub excerpt: String,
    /// Match confidence.
    pub confidence: f32,
    /// Value of the configured `weight_by` facet, when present and numeric.
    pub facet_value: Option<f64>,
}

/// Complete pure aggregation of a stream of concept hits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptAnalysis {
    /// Granularity selected from the dated input span.
    pub timeline_granularity: BucketGranularity,
    /// Non-empty timeline buckets in ascending UTC order.
    pub timeline: Vec<TimelinePoint>,
    /// Ranked source/concept matrix.
    pub matrix: SourceConceptMatrix,
    /// Strongly associated concept pairs.
    pub edges: Vec<CooccurrenceEdge>,
    /// Concepts flagged as emerging in the latest timeline bucket.
    pub emerging: Vec<EmergingConcept>,
    /// Up to five highest-confidence passages per concept.
    pub passages: Vec<ConceptAnalysisPassage>,
    /// Numeric provenance facet keys discovered in accepted hits.
    pub numeric_facets: Vec<String>,
    /// Number of distinct matched chunks.
    pub matched_chunks: u64,
    /// Number of distinct matched logical documents.
    pub matched_documents: u64,
    /// Number of accepted, distinct concept/chunk hits without a parsable date.
    pub undated_count: u64,
}

#[derive(Debug, Default, Clone, Copy)]
struct WeightedCount {
    count: u64,
    weighted: f64,
}

impl WeightedCount {
    fn add(&mut self, weight: f64) {
        self.count += 1;
        self.weighted += weight;
    }

    fn merge(&mut self, other: Self) {
        self.count += other.count;
        self.weighted += other.weighted;
    }
}

fn increment_count(map: &mut BTreeMap<String, u64>, key: &str) {
    if let Some(count) = map.get_mut(key) {
        *count += 1;
    } else {
        map.insert(key.to_owned(), 1);
    }
}

fn add_weighted(map: &mut BTreeMap<String, WeightedCount>, key: &str, weight: f64) {
    if let Some(value) = map.get_mut(key) {
        value.add(weight);
    } else {
        map.insert(
            key.to_owned(),
            WeightedCount {
                count: 1,
                weighted: weight,
            },
        );
    }
}

/// Best-first ordering for passages: confidence descending, then stable ids.
fn passage_cmp(left: &ConceptAnalysisPassage, right: &ConceptAnalysisPassage) -> Ordering {
    right
        .confidence
        .total_cmp(&left.confidence)
        .then_with(|| left.chunk_id.cmp(&right.chunk_id))
        .then_with(|| left.document_id.cmp(&right.document_id))
        .then_with(|| left.source_id.cmp(&right.source_id))
        .then_with(|| left.source_position.cmp(&right.source_position))
}

/// A simple bounded vec retaining the five best passages for one concept.
#[derive(Debug)]
struct TopPassages {
    items: Vec<ConceptAnalysisPassage>,
}

impl Default for TopPassages {
    fn default() -> Self {
        Self {
            items: Vec::with_capacity(PASSAGES_PER_CONCEPT),
        }
    }
}

impl TopPassages {
    fn worst_index(&self) -> usize {
        // `passage_cmp` is best-first, so its maximum is the worst retained item.
        self.items
            .iter()
            .enumerate()
            .max_by(|(_, left), (_, right)| passage_cmp(left, right))
            .map(|(index, _)| index)
            .expect("a full passage list has a worst item")
    }

    fn can_offer(
        &self,
        confidence: f32,
        chunk_id: &str,
        document_id: &str,
        source_id: &str,
        source_position: u32,
    ) -> bool {
        if self.items.len() < PASSAGES_PER_CONCEPT {
            return true;
        }
        let worst = &self.items[self.worst_index()];
        worst
            .confidence
            .total_cmp(&confidence)
            .then_with(|| chunk_id.cmp(worst.chunk_id.as_str()))
            .then_with(|| document_id.cmp(worst.document_id.as_str()))
            .then_with(|| source_id.cmp(worst.source_id.as_str()))
            .then_with(|| source_position.cmp(&worst.source_position))
            == Ordering::Less
    }

    fn offer(&mut self, passage: ConceptAnalysisPassage) {
        if self.items.len() < PASSAGES_PER_CONCEPT {
            self.items.push(passage);
            return;
        }
        let worst = self.worst_index();
        if passage_cmp(&passage, &self.items[worst]) == Ordering::Less {
            self.items[worst] = passage;
        }
    }

    fn into_ranked(mut self) -> Vec<ConceptAnalysisPassage> {
        self.items.sort_by(passage_cmp);
        self.items
    }
}

/// Aggregates a stream of concept hits without accessing a database.
///
/// Hits are filtered and deduplicated by `(chunk_id, concept_uri)` in one pass.
/// Only bounded per-concept passage lists are retained in addition to the
/// aggregate maps and per-chunk concept sets needed for co-occurrence.
///
/// # Errors
///
/// Returns [`AnalysisError::InvalidConfiguration`] if `config` is invalid.
pub fn analyze_hits(
    hits: impl Iterator<Item = ConceptHit>,
    known_concepts: &BTreeSet<String>,
    config: &ConceptAnalysisConfig,
) -> Result<ConceptAnalysis, AnalysisError> {
    config.validate()?;

    let source_filter = config
        .source_ids
        .as_ref()
        .map(|ids| ids.iter().cloned().collect::<BTreeSet<String>>());
    let concept_filter = config
        .concepts
        .as_ref()
        .map(|concepts| concepts.iter().cloned().collect::<BTreeSet<String>>());

    let mut seen = HashSet::<(Rc<str>, Rc<str>)>::new();
    let mut chunk_concepts = HashMap::<Rc<str>, Vec<Rc<str>>>::new();
    let mut matched_documents = HashSet::<String>::new();
    let mut concept_counts = BTreeMap::<String, u64>::new();
    let mut source_counts = BTreeMap::<String, BTreeMap<String, WeightedCount>>::new();
    let mut source_totals = BTreeMap::<String, u64>::new();
    let mut daily = BTreeMap::<i64, BTreeMap<String, WeightedCount>>::new();
    let mut passages = BTreeMap::<String, TopPassages>::new();
    let mut numeric_facet_keys = BTreeSet::<String>::new();
    let (mut min_day, mut max_day) = (None, None);
    let mut undated_count = 0_u64;

    for hit in hits {
        if !hit.confidence.is_finite() || hit.confidence < config.min_confidence {
            continue;
        }
        if !known_concepts.contains(&hit.concept_uri) {
            continue;
        }
        if source_filter
            .as_ref()
            .is_some_and(|sources| !sources.contains(&hit.source_id))
            || concept_filter
                .as_ref()
                .is_some_and(|concepts| !concepts.contains(&hit.concept_uri))
        {
            continue;
        }

        let date_day = metadata_day(&hit.section_path);
        if config.date_from_ms.is_some() || config.date_to_ms.is_some() {
            let Some(day) = date_day else {
                continue;
            };
            let date_ms = day * DAY_MS;
            if config.date_from_ms.is_some_and(|from| date_ms < from)
                || config.date_to_ms.is_some_and(|to| date_ms > to)
            {
                continue;
            }
        }

        let chunk_id = Rc::<str>::from(hit.chunk_id);
        let concept_uri = Rc::<str>::from(hit.concept_uri);

        // Do not rely on arrival order: the same concept can occur twice in a chunk.
        if !seen.insert((chunk_id.clone(), concept_uri.clone())) {
            continue;
        }
        if let Some(concepts) = chunk_concepts.get_mut(chunk_id.as_ref()) {
            if !concepts.contains(&concept_uri) {
                concepts.push(concept_uri.clone());
            }
        } else {
            chunk_concepts.insert(chunk_id.clone(), vec![concept_uri.clone()]);
        }

        let facets = numeric_facets(&hit.provenance);
        numeric_facet_keys.extend(facets.iter().map(|(key, _)| key.clone()));
        let facet_value = config.weight_by.as_ref().and_then(|wanted| {
            facets
                .iter()
                .find(|(key, _)| key == wanted)
                .map(|(_, value)| *value)
        });
        let weight = facet_value.unwrap_or(1.0);

        increment_count(&mut concept_counts, concept_uri.as_ref());
        increment_count(&mut source_totals, &hit.source_id);
        if let Some(concepts) = source_counts.get_mut(&hit.source_id) {
            add_weighted(concepts, concept_uri.as_ref(), weight);
        } else {
            let mut concepts = BTreeMap::new();
            add_weighted(&mut concepts, concept_uri.as_ref(), weight);
            source_counts.insert(hit.source_id.clone(), concepts);
        }

        if let Some(day) = date_day {
            min_day = Some(min_day.map_or(day, |current: i64| current.min(day)));
            max_day = Some(max_day.map_or(day, |current: i64| current.max(day)));
            if let Some(series) = daily.get_mut(&day) {
                add_weighted(series, concept_uri.as_ref(), weight);
            } else {
                let mut series = BTreeMap::new();
                add_weighted(&mut series, concept_uri.as_ref(), weight);
                daily.insert(day, series);
            }
        } else {
            undated_count += 1;
        }

        let should_offer = passages.get(concept_uri.as_ref()).is_none_or(|top| {
            top.can_offer(
                hit.confidence,
                chunk_id.as_ref(),
                &hit.document_id,
                &hit.source_id,
                hit.source_position,
            )
        });
        if should_offer {
            let passage = ConceptAnalysisPassage {
                concept_uri: concept_uri.to_string(),
                chunk_id: chunk_id.to_string(),
                document_id: hit.document_id.clone(),
                source_id: hit.source_id.clone(),
                source_position: hit.source_position,
                section_path: hit.section_path.clone(),
                provenance: hit.provenance.clone(),
                excerpt: hit.text.chars().take(EXCERPT_CHARS).collect(),
                confidence: hit.confidence,
                facet_value,
            };
            if let Some(top) = passages.get_mut(concept_uri.as_ref()) {
                top.offer(passage);
            } else {
                let mut top = TopPassages::default();
                top.offer(passage);
                passages.insert(concept_uri.to_string(), top);
            }
        }
        matched_documents.insert(hit.document_id);
    }

    let timeline_granularity = match (min_day, max_day) {
        (Some(min), Some(max)) => choose_granularity(min, max),
        _ => BucketGranularity::Day,
    };
    let timeline = build_timeline(daily, timeline_granularity);
    let matrix = build_matrix(source_counts, source_totals, config.max_sources);
    let edges = build_edges(&chunk_concepts, &concept_counts, config.max_edges);
    let emerging = build_emerging(&timeline);
    let passages = passages
        .into_values()
        .flat_map(|top| top.into_ranked())
        .collect();
    let matched_chunks = chunk_concepts.len() as u64;
    let matched_documents = matched_documents.len() as u64;

    Ok(ConceptAnalysis {
        timeline_granularity,
        timeline,
        matrix,
        edges,
        emerging,
        passages,
        numeric_facets: numeric_facet_keys.into_iter().collect(),
        matched_chunks,
        matched_documents,
        undated_count,
    })
}

/// Parses the date in the last metadata-like `channel · date` path element.
fn metadata_day(section_path: &[String]) -> Option<i64> {
    let metadata = section_path
        .iter()
        .rev()
        .find(|element| element.contains(" · "))?;
    let (_, date) = metadata.rsplit_once(" · ")?;
    parse_date(date)
}

/// Parses a strict YYYY-MM-DD date or an ISO date prefix followed by `T`/space.
/// The returned value is a Unix day number, not a timestamp with a time zone.
fn parse_date(value: &str) -> Option<i64> {
    let bytes = value.as_bytes();
    if bytes.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if bytes.len() > 10 && bytes[10] != b'T' && bytes[10] != b' ' {
        return None;
    }
    let year = decimal(&bytes[0..4])?;
    let month = decimal(&bytes[5..7])?;
    let day = decimal(&bytes[8..10])?;
    if !(1..=12).contains(&month) {
        return None;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day < 1 || day > max_day {
        return None;
    }
    Some(days_from_civil(year, month, day))
}

fn decimal(bytes: &[u8]) -> Option<i64> {
    bytes.iter().try_fold(0_i64, |value, byte| {
        if byte.is_ascii_digit() {
            Some(value * 10 + i64::from(byte - b'0'))
        } else {
            None
        }
    })
}

/// Days since 1970-01-01 using the proleptic Gregorian civil calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Inverse of [`days_from_civil`].
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = if shifted >= 0 {
        shifted
    } else {
        shifted - 146_096
    } / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    let year = year + i64::from(month <= 2);
    (year, month, day)
}

fn week_start(day: i64) -> i64 {
    // 1970-01-01 was Thursday; Monday is weekday index zero.
    day - (day + 3).rem_euclid(7)
}

fn bucket_start(day: i64, granularity: BucketGranularity) -> i64 {
    match granularity {
        BucketGranularity::Day => day,
        BucketGranularity::Week => week_start(day),
        BucketGranularity::Month => {
            let (year, month, _) = civil_from_days(day);
            days_from_civil(year, month, 1)
        }
    }
}

fn bucket_count(min_day: i64, max_day: i64, granularity: BucketGranularity) -> i64 {
    match granularity {
        BucketGranularity::Day => max_day - min_day + 1,
        BucketGranularity::Week => (week_start(max_day) - week_start(min_day)) / 7 + 1,
        BucketGranularity::Month => {
            let (min_year, min_month, _) = civil_from_days(min_day);
            let (max_year, max_month, _) = civil_from_days(max_day);
            let min_index = min_year * 12 + min_month - 1;
            let max_index = max_year * 12 + max_month - 1;
            max_index - min_index + 1
        }
    }
}

/// Chooses the coarsest granularity with at least 20 span buckets, falling
/// back to the finest granularity with at most 200 span buckets.
fn choose_granularity(min_day: i64, max_day: i64) -> BucketGranularity {
    for granularity in [
        BucketGranularity::Month,
        BucketGranularity::Week,
        BucketGranularity::Day,
    ] {
        if bucket_count(min_day, max_day, granularity) >= MIN_AUTO_BUCKETS {
            return granularity;
        }
    }
    for granularity in [
        BucketGranularity::Day,
        BucketGranularity::Week,
        BucketGranularity::Month,
    ] {
        if bucket_count(min_day, max_day, granularity) <= MAX_AUTO_BUCKETS {
            return granularity;
        }
    }
    BucketGranularity::Month
}

fn build_timeline(
    daily: BTreeMap<i64, BTreeMap<String, WeightedCount>>,
    granularity: BucketGranularity,
) -> Vec<TimelinePoint> {
    let mut buckets = BTreeMap::<i64, BTreeMap<String, WeightedCount>>::new();
    for (day, series) in daily {
        let start = bucket_start(day, granularity);
        for (concept_uri, value) in series {
            buckets
                .entry(start)
                .or_default()
                .entry(concept_uri)
                .or_default()
                .merge(value);
        }
    }
    let mut points = buckets
        .into_iter()
        .map(|(bucket_start_ms, series)| TimelinePoint {
            bucket_start_ms: bucket_start_ms * DAY_MS,
            series: series
                .into_iter()
                .map(|(concept_uri, value)| TimelineSeries {
                    concept_uri,
                    count: value.count,
                    weighted: value.weighted,
                })
                .collect(),
        })
        .collect::<Vec<_>>();
    // Keep the most recent points so emerging analysis always sees the latest bucket.
    if points.len() > MAX_TIMELINE_POINTS {
        let first = points.len() - MAX_TIMELINE_POINTS;
        points = points.split_off(first);
    }
    points
}

#[allow(clippy::cast_precision_loss)]
fn share(count: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        count as f32 / total as f32
    }
}

fn build_matrix(
    source_counts: BTreeMap<String, BTreeMap<String, WeightedCount>>,
    source_totals: BTreeMap<String, u64>,
    max_sources: usize,
) -> SourceConceptMatrix {
    let mut ranked = source_totals
        .iter()
        .map(|(source, total)| (source.clone(), *total))
        .collect::<Vec<_>>();
    ranked.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
    ranked.truncate(max_sources);
    let sources = ranked
        .into_iter()
        .map(|(source, _)| source)
        .collect::<Vec<_>>();
    let selected = sources.iter().cloned().collect::<BTreeSet<String>>();
    let concepts = source_counts
        .iter()
        .filter(|(source, _)| selected.contains(*source))
        .flat_map(|(_, concepts)| concepts.keys().cloned())
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect::<Vec<_>>();

    let mut cells = Vec::new();
    for source in &sources {
        let total = source_totals.get(source).copied().unwrap_or(0);
        if let Some(concepts) = source_counts.get(source) {
            for (concept_uri, value) in concepts {
                cells.push(SourceConceptCell {
                    source_id: source.clone(),
                    concept_uri: concept_uri.clone(),
                    count: value.count,
                    share: share(value.count, total),
                    weighted: value.weighted,
                });
            }
        }
    }
    SourceConceptMatrix {
        sources,
        concepts,
        cells,
    }
}

#[allow(clippy::cast_precision_loss)]
fn build_edges(
    chunks: &HashMap<Rc<str>, Vec<Rc<str>>>,
    concept_counts: &BTreeMap<String, u64>,
    max_edges: usize,
) -> Vec<CooccurrenceEdge> {
    let matched_chunks = chunks.len() as u64;
    if matched_chunks == 0 || max_edges == 0 {
        return Vec::new();
    }
    let mut pair_counts = BTreeMap::<(Rc<str>, Rc<str>), u64>::new();
    for concepts in chunks.values() {
        for (index, concept_a) in concepts.iter().enumerate() {
            for concept_b in concepts.iter().skip(index + 1) {
                let (concept_a, concept_b) = if concept_a.as_ref() <= concept_b.as_ref() {
                    (concept_a, concept_b)
                } else {
                    (concept_b, concept_a)
                };
                *pair_counts
                    .entry((concept_a.clone(), concept_b.clone()))
                    .or_default() += 1;
            }
        }
    }

    let mut edges = pair_counts
        .into_iter()
        .filter_map(|((concept_a, concept_b), count)| {
            if count < MIN_EDGE_COUNT {
                return None;
            }
            let count_a = concept_counts.get(concept_a.as_ref()).copied().unwrap_or(0);
            let count_b = concept_counts.get(concept_b.as_ref()).copied().unwrap_or(0);
            if count_a == 0 || count_b == 0 {
                return None;
            }
            // P(a,b) / (P(a) P(b)), with all probabilities over matched chunks.
            let lift = (count as f64 * matched_chunks as f64) / (count_a as f64 * count_b as f64);
            if lift > MIN_EDGE_LIFT {
                Some(CooccurrenceEdge {
                    concept_a: concept_a.to_string(),
                    concept_b: concept_b.to_string(),
                    count,
                    lift,
                })
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    edges.sort_by(|left, right| {
        right
            .lift
            .total_cmp(&left.lift)
            .then_with(|| right.count.cmp(&left.count))
            .then_with(|| left.concept_a.cmp(&right.concept_a))
            .then_with(|| left.concept_b.cmp(&right.concept_b))
    });
    edges.truncate(max_edges);
    edges
}

fn build_emerging(timeline: &[TimelinePoint]) -> Vec<EmergingConcept> {
    let Some(latest_index) = timeline.len().checked_sub(1) else {
        return Vec::new();
    };
    let latest = &timeline[latest_index];
    let previous_start = latest_index.saturating_sub(EMERGING_BASELINE_BUCKETS);
    let previous = &timeline[previous_start..latest_index];
    let latest_total = latest.series.iter().map(|series| series.count).sum::<u64>();
    let mut emerging = Vec::new();

    for series in &latest.series {
        if series.count < 10 {
            continue;
        }
        let latest_share = share(series.count, latest_total);
        #[allow(clippy::cast_precision_loss)]
        let baseline_share = if previous.is_empty() {
            0.0
        } else {
            previous
                .iter()
                .map(|point| {
                    let total = point.series.iter().map(|series| series.count).sum::<u64>();
                    let count = point
                        .series
                        .iter()
                        .find(|candidate| candidate.concept_uri == series.concept_uri)
                        .map_or(0, |candidate| candidate.count);
                    share(count, total)
                })
                .sum::<f32>()
                / previous.len() as f32
        };
        let ratio = if baseline_share > 0.0 {
            latest_share / baseline_share
        } else if latest_share > 0.0 {
            f32::INFINITY
        } else {
            0.0
        };
        if ratio >= 2.0 {
            emerging.push(EmergingConcept {
                concept_uri: series.concept_uri.clone(),
                latest_bucket_start_ms: latest.bucket_start_ms,
                latest_count: series.count,
                latest_share,
                baseline_share,
                ratio,
            });
        }
    }
    emerging.sort_by(|left, right| {
        right
            .ratio
            .total_cmp(&left.ratio)
            .then_with(|| left.concept_uri.cmp(&right.concept_uri))
    });
    emerging
}

/// Extracts numeric retained facets from JSONL provenance.
fn numeric_facets(provenance: &str) -> Vec<(String, f64)> {
    // Most retained provenance is absent or unrelated; avoid invoking the JSON
    // parser unless the required kind marker is present at all.
    if !provenance.contains("jsonlRecord") {
        return Vec::new();
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(provenance) else {
        return Vec::new();
    };
    if value.get("kind").and_then(serde_json::Value::as_str) != Some("jsonlRecord") {
        return Vec::new();
    }
    let Some(retained) = value.get("retained").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    retained
        .iter()
        .filter_map(|entry| {
            let key = entry.get("key")?.as_str()?;
            let raw = entry.get("value")?;
            let number = raw
                .as_f64()
                .or_else(|| raw.as_str().and_then(|text| text.parse::<f64>().ok()))?;
            if !number.is_finite() {
                return None;
            }
            Some((key.to_owned(), number))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn hit(
        chunk_id: &str,
        concept_uri: &str,
        date: Option<&str>,
        source_id: &str,
        confidence: f32,
    ) -> ConceptHit {
        ConceptHit {
            chunk_id: chunk_id.to_owned(),
            document_id: format!("document-{chunk_id}"),
            source_id: source_id.to_owned(),
            source_position: 0,
            section_path: vec![format!("channel · {}", date.unwrap_or("undated"))],
            provenance: "{}".to_owned(),
            text: format!("text for {chunk_id}"),
            concept_uri: concept_uri.to_owned(),
            confidence,
        }
    }

    fn with_provenance(mut hit: ConceptHit, provenance: &str) -> ConceptHit {
        hit.provenance = provenance.to_owned();
        hit
    }

    fn known(concepts: &[&str]) -> BTreeSet<String> {
        concepts
            .iter()
            .map(|concept| (*concept).to_owned())
            .collect()
    }

    fn run(
        hits: Vec<ConceptHit>,
        config: ConceptAnalysisConfig,
        concepts: &[&str],
    ) -> ConceptAnalysis {
        analyze_hits(hits.into_iter(), &known(concepts), &config).unwrap()
    }

    fn run_sets(sets: &[Vec<&str>], config: ConceptAnalysisConfig) -> ConceptAnalysis {
        let mut hits = Vec::new();
        for (index, concepts) in sets.iter().enumerate() {
            for concept in concepts {
                hits.push(hit(
                    &format!("chunk-{index}"),
                    concept,
                    Some("2024-01-01"),
                    "source",
                    0.9,
                ));
            }
        }
        let concepts = hits
            .iter()
            .map(|hit| hit.concept_uri.clone())
            .collect::<BTreeSet<_>>();
        analyze_hits(hits.into_iter(), &concepts, &config).unwrap()
    }

    fn date_from_day(day: i64) -> String {
        let (year, month, day) = civil_from_days(day);
        format!("{year:04}-{month:02}-{day:02}")
    }

    #[test]
    fn timeline_auto_bucket_selects_day_and_month_and_caps_points() {
        let few_days = (0..3)
            .map(|day| {
                hit(
                    &format!("chunk-{day}"),
                    "a",
                    Some(&date_from_day(days_from_civil(2024, 1, 1) + day)),
                    "source",
                    0.9,
                )
            })
            .collect();
        let analysis = run(few_days, ConceptAnalysisConfig::default(), &["a"]);
        assert_eq!(analysis.timeline_granularity, BucketGranularity::Day);
        assert_eq!(analysis.timeline.len(), 3);

        let start = days_from_civil(2018, 1, 1);
        let multi_year = (0..2_500)
            .map(|offset| {
                hit(
                    &format!("chunk-{offset}"),
                    "a",
                    Some(&date_from_day(start + offset)),
                    "source",
                    0.9,
                )
            })
            .collect();
        let analysis = run(multi_year, ConceptAnalysisConfig::default(), &["a"]);
        assert_eq!(analysis.timeline_granularity, BucketGranularity::Month);
        assert!(analysis.timeline.len() <= MAX_TIMELINE_POINTS);
    }

    #[test]
    fn source_matrix_counts_shares_and_caps_sources() {
        let hits = vec![
            hit("1", "a", Some("2024-01-01"), "b", 0.9),
            hit("2", "a", Some("2024-01-01"), "b", 0.9),
            hit("3", "b", Some("2024-01-01"), "b", 0.9),
            hit("4", "a", Some("2024-01-01"), "a", 0.9),
            hit("5", "b", Some("2024-01-01"), "a", 0.9),
        ];
        let analysis = run(hits, ConceptAnalysisConfig::default(), &["a", "b"]);
        assert_eq!(analysis.matrix.sources, vec!["b", "a"]);
        assert_eq!(analysis.matrix.concepts, vec!["a", "b"]);
        let cell = analysis
            .matrix
            .cells
            .iter()
            .find(|cell| cell.source_id == "b" && cell.concept_uri == "a")
            .unwrap();
        assert_eq!(cell.count, 2);
        assert!((cell.share - 2.0 / 3.0).abs() < 0.0001);
        let cell = analysis
            .matrix
            .cells
            .iter()
            .find(|cell| cell.source_id == "a" && cell.concept_uri == "b")
            .unwrap();
        assert_eq!(cell.count, 1);
        assert!((cell.share - 0.5).abs() < 0.0001);

        let hits = (0..60)
            .map(|index| {
                hit(
                    &format!("chunk-{index}"),
                    "a",
                    Some("2024-01-01"),
                    &format!("source-{index:02}"),
                    0.9,
                )
            })
            .collect();
        let analysis = run(hits, ConceptAnalysisConfig::default(), &["a"]);
        assert_eq!(analysis.matrix.sources.len(), MAX_SOURCES);
        assert_eq!(analysis.matrix.cells.len(), MAX_SOURCES);
        assert_eq!(analysis.matrix.sources.first().unwrap(), "source-00");
        assert_eq!(analysis.matrix.sources.last().unwrap(), "source-49");
    }

    #[test]
    fn cooccurrence_lift_excludes_chance_and_rare_pairs() {
        let mut chance = vec![vec!["a", "b"]; 64];
        chance.extend(vec![vec!["a"]; 16]);
        chance.extend(vec![vec!["b"]; 16]);
        chance.extend(vec![vec!["c"]; 4]);
        let analysis = run_sets(&chance, ConceptAnalysisConfig::default());
        assert!(
            !analysis
                .edges
                .iter()
                .any(|edge| { edge.concept_a == "a" && edge.concept_b == "b" })
        );

        let mut rare = vec![vec!["a", "b"]; 4];
        rare.extend(vec![vec!["c"]; 6]);
        let analysis = run_sets(&rare, ConceptAnalysisConfig::default());
        assert!(
            !analysis
                .edges
                .iter()
                .any(|edge| { edge.concept_a == "a" && edge.concept_b == "b" })
        );

        let mut strong = vec![vec!["b", "a"]; 5];
        strong.extend(vec![vec!["c"]; 5]);
        let analysis = run_sets(&strong, ConceptAnalysisConfig::default());
        let edge = analysis
            .edges
            .iter()
            .find(|edge| edge.concept_a == "a" && edge.concept_b == "b")
            .unwrap();
        assert_eq!(edge.count, 5);
        assert!((edge.lift - 2.0).abs() < 0.0001);
    }

    #[test]
    fn emerging_flags_a_spike_but_not_a_steady_concept() {
        let start = days_from_civil(2024, 1, 1);
        let mut hits = Vec::new();
        for day in 0..7 {
            let date = date_from_day(start + day);
            for index in 0..10 {
                hits.push(hit(
                    &format!("{day}-steady-{index}"),
                    "steady",
                    Some(&date),
                    "source",
                    0.9,
                ));
            }
            hits.push(hit(
                &format!("{day}-spike"),
                "spike",
                Some(&date),
                "source",
                0.9,
            ));
        }
        let latest = date_from_day(start + 7);
        for index in 0..10 {
            hits.push(hit(
                &format!("latest-steady-{index}"),
                "steady",
                Some(&latest),
                "source",
                0.9,
            ));
            hits.push(hit(
                &format!("latest-spike-{index}"),
                "spike",
                Some(&latest),
                "source",
                0.9,
            ));
        }
        let analysis = run(hits, ConceptAnalysisConfig::default(), &["spike", "steady"]);
        assert_eq!(analysis.emerging.len(), 1);
        assert_eq!(analysis.emerging[0].concept_uri, "spike");
        assert_eq!(analysis.emerging[0].latest_count, 10);
        assert!(analysis.emerging[0].ratio >= 2.0);
    }

    #[test]
    fn undated_hits_are_counted_but_not_in_the_timeline() {
        let hits = vec![
            hit("dated", "a", Some("2024-01-01"), "source", 0.9),
            hit("undated", "a", None, "source", 0.9),
        ];
        let analysis = run(hits, ConceptAnalysisConfig::default(), &["a"]);
        assert_eq!(analysis.undated_count, 1);
        assert_eq!(analysis.matched_chunks, 2);
        assert_eq!(analysis.timeline.len(), 1);
        assert_eq!(analysis.timeline[0].series[0].count, 1);
        assert_eq!(analysis.matrix.cells[0].count, 2);
    }

    #[test]
    fn weight_by_updates_weighted_sums_and_passage_facet_values() {
        let hits = vec![
            with_provenance(
                hit("1", "a", Some("2024-01-01"), "source", 0.9),
                r#"{"kind":"jsonlRecord","retained":[{"key":"size","value":"2.5"},{"key":"label","value":"x"}]}"#,
            ),
            with_provenance(
                hit("2", "a", Some("2024-01-01"), "source", 0.8),
                r#"{"kind":"jsonlRecord","retained":[{"key":"size","value":4}]}"#,
            ),
            with_provenance(
                hit("3", "a", Some("2024-01-01"), "source", 0.7),
                r#"{"kind":"jsonlRecord","retained":[{"key":"label","value":"x"}]}"#,
            ),
        ];
        let config = ConceptAnalysisConfig {
            weight_by: Some("size".to_owned()),
            ..ConceptAnalysisConfig::default()
        };
        let analysis = run(hits, config, &["a"]);
        assert_eq!(analysis.numeric_facets, vec!["size"]);
        assert_eq!(analysis.timeline[0].series[0].count, 3);
        assert!((analysis.timeline[0].series[0].weighted - 7.5).abs() < 0.0001);
        assert!((analysis.matrix.cells[0].weighted - 7.5).abs() < 0.0001);
        assert_eq!(analysis.passages.len(), 3);
        assert_eq!(analysis.passages[0].facet_value, Some(2.5));
        assert_eq!(analysis.passages[1].facet_value, Some(4.0));
        assert_eq!(analysis.passages[2].facet_value, None);
    }

    #[test]
    fn filters_and_min_confidence_are_applied() {
        let hits = vec![
            hit("keep", "a", Some("2024-01-02"), "s1", 0.9),
            hit("late", "a", Some("2024-02-01"), "s1", 0.9),
            hit("undated", "a", None, "s1", 0.9),
            hit("source", "a", Some("2024-01-02"), "s2", 0.9),
            hit("concept", "b", Some("2024-01-02"), "s1", 0.9),
            hit("low", "a", Some("2024-01-02"), "s1", 0.1),
            hit("unknown", "c", Some("2024-01-02"), "s1", 0.9),
        ];
        let config = ConceptAnalysisConfig {
            min_confidence: 0.5,
            date_from_ms: Some(days_from_civil(2024, 1, 1) * DAY_MS),
            date_to_ms: Some(days_from_civil(2024, 1, 31) * DAY_MS),
            source_ids: Some(vec!["s1".to_owned()]),
            concepts: Some(vec!["a".to_owned()]),
            ..ConceptAnalysisConfig::default()
        };
        let analysis = run(hits, config, &["a", "b"]);
        assert_eq!(analysis.matched_chunks, 1);
        assert_eq!(analysis.matched_documents, 1);
        assert_eq!(analysis.timeline.len(), 1);
        assert_eq!(analysis.passages.len(), 1);
        assert_eq!(analysis.passages[0].chunk_id, "keep");
        assert!(
            ConceptAnalysisConfig {
                max_sources: MAX_SOURCES + 1,
                ..ConceptAnalysisConfig::default()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn top_passages_are_bounded_and_deduplicated() {
        let confidences = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8];
        let mut hits = confidences
            .iter()
            .enumerate()
            .map(|(index, confidence)| {
                hit(
                    &format!("chunk-{index}"),
                    "a",
                    Some("2024-01-01"),
                    "source",
                    *confidence,
                )
            })
            .collect::<Vec<_>>();
        hits.push(hit("chunk-0", "a", Some("2024-01-01"), "source", 1.0));
        let analysis = run(hits, ConceptAnalysisConfig::default(), &["a"]);
        assert_eq!(analysis.matched_chunks, 8);
        assert_eq!(analysis.timeline[0].series[0].count, 8);
        assert_eq!(analysis.passages.len(), 5);
        assert_eq!(
            analysis
                .passages
                .iter()
                .map(|passage| passage.confidence)
                .collect::<Vec<_>>(),
            vec![0.8, 0.7, 0.6, 0.5, 0.4]
        );
    }

    #[test]
    #[ignore]
    fn one_million_records_complete_within_budget() {
        let known = known(&["concept"]);
        let config = ConceptAnalysisConfig::default();
        let hits = (0..1_000_000)
            .map(|index| {
                hit(
                    &format!("chunk-{index}"),
                    "concept",
                    Some("2024-01-01"),
                    "source",
                    0.9,
                )
            })
            .collect::<Vec<_>>();
        let started = Instant::now();
        let analysis = analyze_hits(hits.into_iter(), &known, &config).unwrap();
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(analysis.matched_chunks, 1_000_000);
    }
}
