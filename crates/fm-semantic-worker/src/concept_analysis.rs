//! Counts of concept matches over time, sources and each other (task 0481).
//!
//! Every panel is computed here in one pass over the active annotations, so a response holds
//! bounded aggregates and never one row per record.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

use crate::concept_records::{FACET_CHARS, RecordFacetValue, RecordKey, with_narrower};
use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::{CorpusThemeError, CorpusThemeService, truncate_at_word};
use crate::semantic_storage::{AnalystDecisionKind, SemanticCatalog, StorageError};
use crate::vocabulary_themes::{ConceptHit, VocabularyConceptNode};

/// Most concepts that get a matrix column.
pub const MAX_COLUMNS: usize = 20;
/// Most concepts stacked in the timeline.
pub const MAX_TIMELINE_CONCEPTS: usize = 10;
/// Most sources listed in the matrix.
pub const MAX_SOURCES: usize = 50;
/// Most co-occurrence edges returned.
pub const MAX_PAIRS: usize = 100;
/// Most buckets of a timeline.
const MAX_BUCKETS: i64 = 200;
/// A pair needs this many records and this lift to be an edge.
const MIN_PAIR_RECORDS: u64 = 5;
const MIN_PAIR_LIFT: f64 = 1.5;
/// A concept is emerging above this count and this ratio to its baseline.
const MIN_EMERGING_RECORDS: u64 = 10;
const MIN_EMERGING_RATIO: f64 = 2.0;
const BASELINE_BUCKETS: usize = 6;
const DAY_MS: i64 = 86_400_000;

/// Hits verdicts have ruled out: per concept the annotation was made for, the first
/// [`EXCLUDED_HASH_CHARS`] of each chunk hash. Compact, because it travels in the request.
pub type ExcludedHits = BTreeMap<String, BTreeSet<String>>;

/// Sixty-four bits of a chunk hash tell the chunks of one concept apart.
pub const EXCLUDED_HASH_CHARS: usize = 16;

/// Whether a hit still counts. What an analyst confirmed or moved always does.
pub(crate) fn counts(hit: &ConceptHit, excluded: &ExcludedHits) -> bool {
    matches!(
        hit.decision,
        Some(AnalystDecisionKind::Confirm | AnalystDecisionKind::Reassign)
    ) || !excluded
        .get(&hit.original_concept_uri)
        .is_some_and(|hashes| {
            hit.chunk_hash
                .get(..EXCLUDED_HASH_CHARS)
                .is_some_and(|prefix| hashes.contains(prefix))
        })
}

/// The record's publication time in Unix milliseconds.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn date_of(facets: &[RecordFacetValue]) -> Option<i64> {
    preferred(facets, "date", &["published_at", "date"])
        .and_then(|facet| facet.value_num)
        .filter(|value| value.is_finite())
        .map(|value| value as i64)
}

/// Who published the record, as its source-like text facet says.
pub(crate) fn source_of(facets: &[RecordFacetValue]) -> Option<&str> {
    ["source", "channel", "author"].iter().find_map(|name| {
        facets
            .iter()
            .find(|facet| facet.key == *name)
            .and_then(|facet| facet.value_text.as_deref())
    })
}

/// The named facet of a kind, else the first of that kind.
fn preferred<'a>(
    facets: &'a [RecordFacetValue],
    kind: &str,
    names: &[&str],
) -> Option<&'a RecordFacetValue> {
    let of_kind = || facets.iter().filter(move |facet| facet.kind == kind);
    of_kind()
        .find(|facet| names.contains(&facet.key.as_str()))
        .or_else(|| of_kind().next())
}

/// The number a record weighs: the chosen facet, else its reach or views.
pub(crate) fn weight_of(facets: &[RecordFacetValue], key: Option<&str>) -> Option<f64> {
    let names: &[&str] = match &key {
        Some(key) => std::slice::from_ref(key),
        None => &["reach", "views"],
    };
    names
        .iter()
        .find_map(|name| {
            facets
                .iter()
                .find(|facet| facet.kind == "number" && facet.key == *name)
        })
        .and_then(|facet| facet.value_num)
        .filter(|value| value.is_finite())
}

/// What to count.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConceptAnalysisQuery {
    /// Break this concept down into its narrower ones; otherwise the top concepts.
    #[serde(default)]
    pub focus: Option<String>,
    /// Limit every panel but the timeline to records dated in this inclusive range.
    #[serde(default)]
    pub period: Option<(i64, i64)>,
    /// Numeric facet that weighs records.
    #[serde(default)]
    pub weight_key: Option<String>,
    /// Hits ruled out by a stance verdict.
    #[serde(default)]
    pub excluded: ExcludedHits,
}

/// The width of a timeline bucket.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TimeBucket {
    /// One day.
    #[default]
    Day,
    /// A week from Monday.
    Week,
    /// A calendar month.
    Month,
}

/// Records and their summed weight.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Volume {
    /// Records.
    pub records: u64,
    /// Sum of the weighing facet.
    pub weight: f64,
}

impl Volume {
    fn add(&mut self, weight: f64) {
        self.records += 1;
        self.weight += weight;
    }
}

/// A column concept and its volume in the period.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConceptVolume {
    /// Concept.
    pub concept_uri: String,
    /// Volume, including narrower concepts unless it is the focus itself.
    pub volume: Volume,
}

/// One concept in one bucket; empty buckets are left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimelinePoint {
    /// Start of the bucket, Unix milliseconds.
    pub start_ms: i64,
    /// Concept.
    pub concept_uri: String,
    /// Volume.
    pub volume: Volume,
}

/// One source and how much of each concept it carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceRow {
    /// Source facet, absent for records that name none.
    pub source: Option<String>,
    /// Records of the source carrying any column concept.
    pub total: Volume,
    /// Non-empty cells.
    pub cells: Vec<ConceptVolume>,
}

/// Two concepts found together more often than chance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConceptPair {
    /// One concept.
    pub first: String,
    /// The other.
    pub second: String,
    /// Records carrying both.
    pub records: u64,
    /// P(both) / (P(first) P(second)).
    pub lift: f64,
}

/// A concept whose share in the latest bucket rose above its baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmergingConcept {
    /// Concept.
    pub concept_uri: String,
    /// Records in the latest bucket.
    pub records: u64,
    /// Share of the bucket's records.
    pub share: f64,
    /// Mean share of the buckets before.
    pub baseline: f64,
}

/// The aggregates of one scope.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConceptAnalysis {
    /// Width of the timeline buckets.
    pub bucket: TimeBucket,
    /// Ordered by bucket, then concept.
    pub timeline: Vec<TimelinePoint>,
    /// Columns, most records first.
    pub concepts: Vec<ConceptVolume>,
    /// Largest sources first.
    pub sources: Vec<SourceRow>,
    /// Edges, highest lift first.
    pub pairs: Vec<ConceptPair>,
    /// Latest-bucket risers.
    pub emerging: Vec<EmergingConcept>,
    /// Start of the latest bucket.
    pub latest_bucket_ms: Option<i64>,
    /// Records carrying a column concept in the period.
    pub matching_records: u64,
    /// Matching records without a date, so missing from the timeline.
    pub undated_records: u64,
    /// Numeric facet keys that can weigh records.
    pub numeric_keys: Vec<String>,
}

/// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The year and month of a day since 1970-01-01.
fn civil_month(days: i64) -> (i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let month = shifted_month + if shifted_month < 10 { 3 } else { -9 };
    (year_of_era + era * 400 + i64::from(month <= 2), month)
}

impl TimeBucket {
    /// The narrowest bucket that keeps the span within the bucket limit.
    fn for_span(first_ms: i64, last_ms: i64) -> Self {
        let days = last_ms.div_euclid(DAY_MS) - first_ms.div_euclid(DAY_MS) + 1;
        if days <= MAX_BUCKETS {
            Self::Day
        } else if days <= MAX_BUCKETS * 7 {
            Self::Week
        } else {
            Self::Month
        }
    }

    /// Position of the bucket holding a time; consecutive buckets differ by one.
    fn index(self, ms: i64) -> i64 {
        let days = ms.div_euclid(DAY_MS);
        match self {
            Self::Day => days,
            // 1970-01-01 was a Thursday.
            Self::Week => (days + 3).div_euclid(7),
            Self::Month => {
                let (year, month) = civil_month(days);
                year * 12 + month - 1
            }
        }
    }

    fn start_ms(self, index: i64) -> i64 {
        let days = match self {
            Self::Day => index,
            Self::Week => index * 7 - 3,
            Self::Month => days_from_civil(index.div_euclid(12), index.rem_euclid(12) + 1, 1),
        };
        days * DAY_MS
    }
}

/// What the records of a scope say about themselves.
#[derive(Default)]
struct Record {
    date: Option<i64>,
    source: Option<String>,
    weight: f64,
    concepts: BTreeSet<usize>,
}

impl CorpusThemeService {
    /// Aggregates one vocabulary's matches in a scope.
    ///
    /// # Errors
    /// Returns a typed validation or storage error.
    pub fn concept_analysis(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        hierarchy: &[VocabularyConceptNode],
        query: &ConceptAnalysisQuery,
    ) -> Result<ConceptAnalysis, CorpusThemeError> {
        scope.validate()?;
        let (mut records, numeric_keys) = self
            .catalog
            .analysis_records(scope, query.weight_key.as_deref())?;
        let mut uris: Vec<String> = Vec::new();
        let mut positions: HashMap<String, usize> = HashMap::new();
        self.catalog.visit_concept_hits_with_evidence(
            scope,
            vocabulary_id,
            0.0,
            |hit, record_line, _| {
                if !counts(&hit, &query.excluded) {
                    return true;
                }
                if let Some(record) = records.get_mut(&RecordKey {
                    document_id: hit.document_id,
                    record_line,
                }) {
                    let position = *positions.entry(hit.concept_uri.clone()).or_insert_with(|| {
                        uris.push(hit.concept_uri);
                        uris.len() - 1
                    });
                    record.concepts.insert(position);
                }
                true
            },
        )?;
        let mut answer = aggregate(&records, &uris, hierarchy, query);
        answer.numeric_keys = numeric_keys;
        Ok(answer)
    }
}

/// The columns of the panels: each with the concepts it stands for.
fn columns(
    hierarchy: &[VocabularyConceptNode],
    focus: Option<&str>,
) -> Vec<(String, BTreeSet<String>)> {
    let rolled = |uri: &str| (uri.to_owned(), with_narrower(hierarchy, uri));
    match focus {
        Some(focus) => std::iter::once((focus.to_owned(), BTreeSet::from([focus.to_owned()])))
            .chain(
                hierarchy
                    .iter()
                    .filter(|node| node.broader.iter().any(|parent| parent == focus))
                    .map(|node| rolled(&node.uri)),
            )
            .collect(),
        None => hierarchy
            .iter()
            .filter(|node| node.broader.is_empty())
            .map(|node| rolled(&node.uri))
            .collect(),
    }
}

fn aggregate(
    records: &HashMap<RecordKey, Record>,
    uris: &[String],
    hierarchy: &[VocabularyConceptNode],
    query: &ConceptAnalysisQuery,
) -> ConceptAnalysis {
    let columns = columns(hierarchy, query.focus.as_deref());
    // Which columns each matched concept belongs to.
    let member: Vec<Vec<usize>> = uris
        .iter()
        .map(|uri| {
            (0..columns.len())
                .filter(|column| columns[*column].1.contains(uri))
                .collect()
        })
        .collect();
    let columns_of = |record: &Record| -> BTreeSet<usize> {
        record
            .concepts
            .iter()
            .flat_map(|concept| member[*concept].iter().copied())
            .collect()
    };
    let in_period = |record: &Record| {
        query
            .period
            .is_none_or(|(from, to)| record.date.is_some_and(|date| (from..=to).contains(&date)))
    };

    let mut answer = ConceptAnalysis::default();
    let mut totals = vec![Volume::default(); columns.len()];
    let mut sources: BTreeMap<Option<&str>, (Volume, BTreeMap<usize, Volume>)> = BTreeMap::new();
    let mut dated: Vec<(i64, BTreeSet<usize>, f64)> = Vec::new();
    for record in records.values() {
        let found = columns_of(record);
        if found.is_empty() {
            continue;
        }
        if let Some(date) = record.date {
            dated.push((date, found.clone(), record.weight));
        }
        if !in_period(record) {
            continue;
        }
        answer.matching_records += 1;
        answer.undated_records += u64::from(record.date.is_none());
        let (total, cells) = sources.entry(record.source.as_deref()).or_default();
        total.add(record.weight);
        for column in found {
            totals[column].add(record.weight);
            cells.entry(column).or_default().add(record.weight);
        }
    }

    let mut ranked: Vec<usize> = (0..columns.len())
        .filter(|column| totals[*column].records > 0)
        .collect();
    ranked.sort_by(|left, right| {
        totals[*right]
            .records
            .cmp(&totals[*left].records)
            .then_with(|| columns[*left].0.cmp(&columns[*right].0))
    });
    ranked.truncate(MAX_COLUMNS);
    let shown: BTreeSet<usize> = ranked.iter().copied().collect();
    let volume_of = |column: usize, volume: Volume| ConceptVolume {
        concept_uri: columns[column].0.clone(),
        volume,
    };
    answer.concepts = ranked
        .iter()
        .map(|column| volume_of(*column, totals[*column]))
        .collect();

    let mut rows: Vec<SourceRow> = sources
        .into_iter()
        .map(|(source, (total, cells))| SourceRow {
            source: source.map(str::to_owned),
            total,
            cells: cells
                .into_iter()
                .filter(|(column, _)| shown.contains(column))
                .map(|(column, volume)| volume_of(column, volume))
                .collect(),
        })
        .collect();
    rows.sort_by(|left, right| {
        right
            .total
            .records
            .cmp(&left.total.records)
            .then_with(|| left.source.cmp(&right.source))
    });
    rows.truncate(MAX_SOURCES);
    answer.sources = rows;

    let first = dated.iter().map(|(date, _, _)| *date).min();
    let last = dated.iter().map(|(date, _, _)| *date).max();
    if let (Some(first), Some(last)) = (first, last) {
        let bucket = TimeBucket::for_span(first, last);
        answer.bucket = bucket;
        // Ranked over all time, so a brushed period does not take concepts off the timeline.
        let mut overall = vec![0_u64; columns.len()];
        for column in dated.iter().flat_map(|(_, found, _)| found) {
            overall[*column] += 1;
        }
        let mut stacked: Vec<usize> = (0..columns.len())
            .filter(|column| overall[*column] > 0)
            .collect();
        stacked.sort_by(|left, right| {
            overall[*right]
                .cmp(&overall[*left])
                .then_with(|| columns[*left].0.cmp(&columns[*right].0))
        });
        stacked.truncate(MAX_TIMELINE_CONCEPTS);
        let stacked: BTreeSet<usize> = stacked.into_iter().collect();
        let mut points: BTreeMap<(i64, usize), Volume> = BTreeMap::new();
        for (date, found, weight) in &dated {
            for column in found.intersection(&stacked) {
                points
                    .entry((bucket.index(*date), *column))
                    .or_default()
                    .add(*weight);
            }
        }
        // Centuries of months would overflow the response; the newest ones matter.
        let earliest = bucket.index(last) - MAX_BUCKETS + 1;
        answer.timeline = points
            .into_iter()
            .filter(|((index, _), _)| *index >= earliest)
            .map(|((index, column), volume)| TimelinePoint {
                start_ms: bucket.start_ms(index),
                concept_uri: columns[column].0.clone(),
                volume,
            })
            .collect();
        // As of the brushed period: its end is "now".
        let now = bucket.index(query.period.map_or(last, |(_, to)| to.min(last)));
        answer.latest_bucket_ms = Some(bucket.start_ms(now));
        answer.emerging = emerging(records, &columns, &member, bucket, now);
    }

    answer.pairs = pairs(
        records.values().filter(|record| in_period(record)),
        uris,
        &member,
        hierarchy,
        query.focus.is_some(),
    );
    answer
}

fn pairs<'a>(
    records: impl Iterator<Item = &'a Record>,
    uris: &[String],
    member: &[Vec<usize>],
    hierarchy: &[VocabularyConceptNode],
    focused: bool,
) -> Vec<ConceptPair> {
    let mut total = 0_u64;
    let mut single = vec![0_u64; uris.len()];
    let mut both: HashMap<(usize, usize), u64> = HashMap::new();
    for record in records {
        total += 1;
        for first in &record.concepts {
            single[*first] += 1;
            for second in record.concepts.range(first + 1..) {
                *both.entry((*first, *second)).or_default() += 1;
            }
        }
    }
    let narrower: Vec<BTreeSet<String>> = uris
        .iter()
        .map(|uri| with_narrower(hierarchy, uri))
        .collect();
    #[allow(clippy::cast_precision_loss)]
    let mut found: Vec<ConceptPair> = both
        .into_iter()
        .filter(|((first, second), records)| {
            *records >= MIN_PAIR_RECORDS
                // A concept beside its own narrower concept says nothing.
                && !narrower[*first].contains(&uris[*second])
                && !narrower[*second].contains(&uris[*first])
                && (!focused || !member[*first].is_empty() || !member[*second].is_empty())
        })
        .map(|((first, second), records)| {
            let mut ends = [uris[first].clone(), uris[second].clone()];
            ends.sort();
            let [first_uri, second_uri] = ends;
            ConceptPair {
                first: first_uri,
                second: second_uri,
                records,
                lift: records as f64 * total as f64
                    / (single[first] as f64 * single[second] as f64),
            }
        })
        .filter(|pair| pair.lift > MIN_PAIR_LIFT)
        .collect();
    found.sort_by(|left, right| {
        right
            .lift
            .total_cmp(&left.lift)
            .then(right.records.cmp(&left.records))
            .then_with(|| (&left.first, &left.second).cmp(&(&right.first, &right.second)))
    });
    found.truncate(MAX_PAIRS);
    found
}

/// Concepts whose share of the latest bucket is at least twice their recent mean share.
#[allow(clippy::cast_precision_loss)]
fn emerging(
    records: &HashMap<RecordKey, Record>,
    columns: &[(String, BTreeSet<String>)],
    member: &[Vec<usize>],
    bucket: TimeBucket,
    latest: i64,
) -> Vec<EmergingConcept> {
    // Slot 0 is the latest bucket, the rest the baseline behind it.
    let mut totals = [0_u64; BASELINE_BUCKETS + 1];
    let mut counts = vec![[0_u64; BASELINE_BUCKETS + 1]; columns.len()];
    for record in records.values() {
        let Some(date) = record.date else { continue };
        let Ok(slot) = usize::try_from(latest - bucket.index(date)) else {
            continue;
        };
        if slot > BASELINE_BUCKETS {
            continue;
        }
        totals[slot] += 1;
        let found: BTreeSet<usize> = record
            .concepts
            .iter()
            .flat_map(|concept| member[*concept].iter().copied())
            .collect();
        for column in found {
            counts[column][slot] += 1;
        }
    }
    let measured: Vec<usize> = (1..=BASELINE_BUCKETS)
        .filter(|slot| totals[*slot] > 0)
        .collect();
    // One earlier bucket is no baseline.
    if measured.len() < 2 {
        return Vec::new();
    }
    let mut found: Vec<EmergingConcept> = counts
        .iter()
        .enumerate()
        .filter(|(_, slots)| slots[0] >= MIN_EMERGING_RECORDS)
        .filter_map(|(column, slots)| {
            let share = slots[0] as f64 / totals[0] as f64;
            let baseline = measured
                .iter()
                .map(|slot| slots[*slot] as f64 / totals[*slot] as f64)
                .sum::<f64>()
                / measured.len() as f64;
            (share >= MIN_EMERGING_RATIO * baseline).then(|| EmergingConcept {
                concept_uri: columns[column].0.clone(),
                records: slots[0],
                share,
                baseline,
            })
        })
        .collect();
    found.sort_by(|left, right| {
        (right.share - right.baseline)
            .total_cmp(&(left.share - left.baseline))
            .then_with(|| left.concept_uri.cmp(&right.concept_uri))
    });
    found.truncate(MAX_COLUMNS);
    found
}

impl SemanticCatalog {
    /// Every record of the scope with its date, source and weight, and the numeric facet keys.
    fn analysis_records(
        &self,
        scope: &CorpusScope,
        weight_key: Option<&str>,
    ) -> Result<(HashMap<RecordKey, Record>, Vec<String>), StorageError> {
        let mut records = HashMap::new();
        let mut numeric_keys = BTreeSet::new();
        if scope.source_ids.is_empty() {
            return Ok((records, Vec::new()));
        }
        let facet_sql = crate::facet_filter::facet_sql("r", &scope.facet_filters, 4)?;
        let connection = self.connection()?;
        let mut statement = connection.prepare(&format!(
            "SELECT r.document_id, r.record_line, f.key, f.type, f.value_num, f.value_text
             FROM records r
             JOIN generations g
               ON g.tenant_id = r.tenant_id AND g.library_id = r.library_id
              AND g.document_id = r.document_id AND g.generation = r.generation
              AND g.state = 'complete'
             JOIN occurrences o
               ON o.occurrence_id = r.occurrence_id AND o.generation = r.generation
             LEFT JOIN record_facets f ON f.record_id = r.record_id
             WHERE r.tenant_id = ?1 AND r.library_id = ?2
               AND r.record_kind = 'chunk' AND r.generated = 0 AND o.available = 1
               AND o.source_id IN (SELECT value FROM json_each(?3))
               AND {}
             ORDER BY r.document_id, r.record_line, r.source_position, r.record_id, f.key",
            facet_sql.condition
        ))?;
        let mut params = vec![
            Value::Text(scope.tenant_id.clone()),
            Value::Text(scope.library_id.clone()),
            Value::Text(serde_json::to_string(&scope.source_ids)?),
        ];
        params.extend(facet_sql.params);
        let mut rows = statement.query(rusqlite::params_from_iter(params))?;
        let mut current: Option<(RecordKey, Vec<RecordFacetValue>)> = None;
        let mut close = |found: Option<(RecordKey, Vec<RecordFacetValue>)>| {
            if let Some((key, facets)) = found {
                records.insert(
                    key,
                    Record {
                        date: date_of(&facets),
                        source: source_of(&facets).map(str::to_owned),
                        weight: weight_of(&facets, weight_key).unwrap_or_default(),
                        concepts: BTreeSet::new(),
                    },
                );
            }
        };
        while let Some(row) = rows.next()? {
            let key = RecordKey {
                document_id: row.get(0)?,
                record_line: row
                    .get::<_, Option<i64>>(1)?
                    .and_then(|line| u64::try_from(line).ok()),
            };
            if current.as_ref().is_none_or(|(open, _)| *open != key) {
                close(current.replace((key, Vec::new())));
            }
            if let (Some((_, facets)), Some(name)) =
                (current.as_mut(), row.get::<_, Option<String>>(2)?)
            {
                let kind: String = row.get(3)?;
                if kind == "number" {
                    numeric_keys.insert(name.clone());
                }
                // The record's chunks repeat its facets; the first one speaks.
                if !facets.iter().any(|facet| facet.key == name) {
                    facets.push(RecordFacetValue {
                        key: name,
                        kind,
                        value_num: row.get(4)?,
                        value_text: row
                            .get::<_, Option<String>>(5)?
                            .map(|text| truncate_at_word(&text, FACET_CHARS)),
                    });
                }
            }
        }
        close(current);
        Ok((records, numeric_keys.into_iter().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weeks_start_on_monday_and_months_on_the_first() {
        // 2026-03-04 was a Wednesday.
        let wednesday = days_from_civil(2026, 3, 4) * DAY_MS + 5;
        let start = |bucket: TimeBucket| bucket.start_ms(bucket.index(wednesday)) / DAY_MS;
        assert_eq!(start(TimeBucket::Day), days_from_civil(2026, 3, 4));
        assert_eq!(start(TimeBucket::Week), days_from_civil(2026, 3, 2));
        assert_eq!(start(TimeBucket::Month), days_from_civil(2026, 3, 1));
        assert_eq!(civil_month(days_from_civil(2024, 2, 29)), (2024, 2));
        assert_eq!(civil_month(-1), (1969, 12));
    }

    #[test]
    fn a_concept_is_emerging_when_its_latest_share_doubles() {
        let mut records = HashMap::new();
        let mut add = |line: u64, week: i64, tagged: bool| {
            records.insert(
                RecordKey {
                    document_id: "d".to_owned(),
                    record_line: Some(line),
                },
                Record {
                    date: Some(week * 7 * DAY_MS),
                    concepts: tagged.then_some(0).into_iter().collect(),
                    ..Record::default()
                },
            );
        };
        // One in ten before, ten in twenty now.
        for line in 0..20 {
            add(line, 2900 + i64::try_from(line % 2).unwrap(), line < 2);
        }
        for line in 20..40 {
            add(line, 2902, line < 30);
        }
        let found = emerging(
            &records,
            &[("urn:a".to_owned(), BTreeSet::new())],
            &[vec![0]],
            TimeBucket::Week,
            TimeBucket::Week.index(2902 * 7 * DAY_MS),
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].records, 10);
        assert!((found[0].share - 0.5).abs() < 1e-9);
        assert!((found[0].baseline - 0.1).abs() < 1e-9);
    }

    #[test]
    fn the_bucket_widens_with_the_span() {
        let span = |days: i64| TimeBucket::for_span(0, (days - 1) * DAY_MS);
        assert_eq!(span(200), TimeBucket::Day);
        assert_eq!(span(201), TimeBucket::Week);
        assert_eq!(span(1401), TimeBucket::Month);
    }
}
