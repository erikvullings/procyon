//! Seeded, score-stratified concept review samples and their durable cohort.
//!
//! Sampling is deliberately pure until the final catalog write. A request without a seed, or one
//! repeating the stored seed and size, reads the stored cohort, so reviewing a sampled passage
//! updates its precision without silently replacing the cohort underneath the analyst.

use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::analyst_decisions::{chunk_hash, load_decision_map};
use super::{AnalystDecisionKind, SemanticCatalog, StorageError, validate_identifier};
use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::{CorpusThemeError, CorpusThemeService};
use crate::vocabulary_themes::{ConceptHit, ConceptPassage, concept_passage_from_hit};

/// Largest number of passages one review request may draw.
pub const MAX_REVIEW_SAMPLE: usize = 200;
const WILSON_Z: f64 = 1.959_963_984_540_054;

/// Precision estimated from decisions on the stored sample cohort only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptPrecisionEstimate {
    /// Sampled passages explicitly confirmed by an analyst.
    pub confirmed: u64,
    /// Sampled passages with Confirm, Reject, or Reassign decisions.
    pub reviewed: u64,
    /// `confirmed / reviewed`.
    pub estimate: f64,
    /// Lower Wilson 95% confidence bound.
    pub lower: f64,
    /// Upper Wilson 95% confidence bound.
    pub upper: f64,
}

/// A reproducible sample and the precision known for that exact cohort.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptReviewSample {
    /// Authoritative seed; generated seeds are returned to the caller.
    pub seed: u64,
    /// Requested sample size.
    pub requested: u64,
    /// Number of passages in the stored cohort.
    pub drawn: u64,
    /// Current number of eligible, unreviewed hits for this concept and scope.
    pub eligible: u64,
    /// Sampled passages, strongest confidence first.
    pub passages: Vec<ConceptPassage>,
    /// Precision from decisions on this cohort, or `None` before any review.
    pub precision: Option<ConceptPrecisionEstimate>,
}

/// Wilson 95% interval for a binomial proportion, or `None` before review.
///
/// The hand-checkable formula is the usual Wilson score interval with z = 1.959963984540054.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn wilson_interval(confirmed: u64, reviewed: u64) -> Option<(f64, f64)> {
    if reviewed == 0 {
        return None;
    }
    let confirmed = confirmed.min(reviewed);
    let n = reviewed as f64;
    let p = confirmed as f64 / n;
    let z_squared = WILSON_Z * WILSON_Z;
    let denominator = 1.0 + z_squared / n;
    let centre = (p + z_squared / (2.0 * n)) / denominator;
    let margin = WILSON_Z * (p * (1.0 - p) / n + z_squared / (4.0 * n * n)).sqrt() / denominator;
    Some(((centre - margin).max(0.0), (centre + margin).min(1.0)))
}

/// Builds the precision projection, including the point estimate and Wilson bounds.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn precision_estimate(confirmed: u64, reviewed: u64) -> Option<ConceptPrecisionEstimate> {
    let (lower, upper) = wilson_interval(confirmed, reviewed)?;
    Some(ConceptPrecisionEstimate {
        confirmed,
        reviewed,
        estimate: confirmed as f64 / reviewed as f64,
        lower,
        upper,
    })
}

fn confidence_decile(confidence: f32) -> usize {
    let confidence = if confidence.is_nan() {
        0.0
    } else {
        confidence.clamp(0.0, 1.0)
    };
    #[allow(clippy::cast_possible_truncation)]
    ((confidence * 10.0) as usize).min(9)
}

/// Proportional largest-remainder allocation over ten confidence deciles.
///
/// Capacities are re-applied after every pass. If a stratum reaches its size, the remaining
/// request is redistributed over the other strata rather than dropping passages.
#[must_use]
pub fn stratified_allocation(sizes: &[usize], requested: usize) -> Vec<usize> {
    let mut allocation = vec![0_usize; sizes.len()];
    let mut remaining = requested;
    loop {
        if remaining == 0 {
            break;
        }
        let capacities = sizes
            .iter()
            .zip(&allocation)
            .map(|(size, taken)| size.saturating_sub(*taken))
            .collect::<Vec<_>>();
        let total_capacity = capacities
            .iter()
            .fold(0_usize, |total, capacity| total.saturating_add(*capacity));
        if total_capacity == 0 {
            break;
        }
        if remaining >= total_capacity {
            for (taken, capacity) in allocation.iter_mut().zip(capacities) {
                *taken = taken.saturating_add(capacity);
            }
            break;
        }

        // numerator/total_capacity is the exact proportional quota. u128 keeps the
        // multiplication bounded even for unusually large catalog strata.
        let mut quotas = Vec::with_capacity(sizes.len());
        let mut assigned = 0_usize;
        for (decile, capacity) in capacities.iter().copied().enumerate() {
            if capacity == 0 {
                continue;
            }
            let numerator = (remaining as u128) * (capacity as u128);
            let quotient = usize::try_from(numerator / total_capacity as u128)
                .unwrap_or(usize::MAX)
                .min(capacity);
            let remainder = numerator % total_capacity as u128;
            assigned = assigned.saturating_add(quotient);
            quotas.push((decile, quotient, remainder));
        }
        let mut leftover = remaining.saturating_sub(assigned);
        quotas.sort_by(|left, right| right.2.cmp(&left.2).then_with(|| left.0.cmp(&right.0)));
        for (decile, taken, _) in &mut quotas {
            if leftover == 0 {
                break;
            }
            if allocation[*decile].saturating_add(*taken) < sizes[*decile] {
                *taken = taken.saturating_add(1);
                leftover = leftover.saturating_sub(1);
            }
        }
        let mut progress = 0_usize;
        for (decile, taken, _) in quotas {
            allocation[decile] = allocation[decile].saturating_add(taken);
            progress = progress.saturating_add(taken);
        }
        remaining = remaining.saturating_sub(progress);
        if progress == 0 && remaining > 0 {
            // This is only a defensive fallback for arithmetic edge cases; ordinary
            // largest-remainder passes always make progress while capacity remains.
            if let Some((decile, capacity)) = capacities
                .iter()
                .enumerate()
                .find(|(_, capacity)| **capacity > 0)
            {
                allocation[decile] += 1;
                remaining -= 1;
                let _ = capacity;
            } else {
                break;
            }
        }
    }
    allocation
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_5EB9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }
}

fn stratum_seed(seed: u64, decile: usize) -> u64 {
    let decile = u64::try_from(decile).unwrap_or(u64::MAX);
    seed ^ decile.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

fn passage_identity(passage: &ConceptPassage) -> (&str, &str) {
    (
        passage.passage.chunk_id.as_str(),
        passage.chunk_hash.as_str(),
    )
}

fn sort_sample(passages: &mut [ConceptPassage]) {
    passages.sort_by(|left, right| {
        let left_confidence = if left.confidence.is_nan() {
            0.0_f32
        } else {
            left.confidence
        };
        let right_confidence = if right.confidence.is_nan() {
            0.0_f32
        } else {
            right.confidence
        };
        right_confidence
            .total_cmp(&left_confidence)
            .then_with(|| left.passage.chunk_id.cmp(&right.passage.chunk_id))
            .then_with(|| left.chunk_hash.cmp(&right.chunk_hash))
    });
}

/// Draws a seeded sample, stratified by confidence decile.
///
/// Within each decile identities are sorted before Fisher–Yates, making the result independent
/// of SQLite's visit order. The final presentation order is confidence descending, then record id.
#[must_use]
pub fn draw_stratified(
    passages: Vec<ConceptPassage>,
    requested: usize,
    seed: u64,
) -> Vec<ConceptPassage> {
    if requested >= passages.len() {
        let mut all = passages;
        sort_sample(&mut all);
        return all;
    }
    let mut strata: [Vec<ConceptPassage>; 10] = std::array::from_fn(|_| Vec::new());
    for passage in passages {
        strata[confidence_decile(passage.confidence)].push(passage);
    }
    let sizes = strata.each_ref().map(Vec::len);
    let allocation = stratified_allocation(&sizes, requested);
    let mut sampled = Vec::with_capacity(requested);
    for (decile, mut stratum) in strata.into_iter().enumerate() {
        stratum.sort_by(|left, right| passage_identity(left).cmp(&passage_identity(right)));
        let mut random = SplitMix64::new(stratum_seed(seed, decile));
        for index in (1..stratum.len()).rev() {
            let upper = u64::try_from(index).unwrap_or(u64::MAX).saturating_add(1);
            let other = usize::try_from(random.next_u64() % upper).unwrap_or(0);
            stratum.swap(index, other);
        }
        sampled.extend(stratum.into_iter().take(allocation[decile]));
    }
    sort_sample(&mut sampled);
    sampled
}

#[derive(Debug, Clone)]
struct StoredMembership {
    original_concept_uri: String,
    record_id: String,
    chunk_hash: String,
}

#[allow(clippy::cast_possible_wrap)]
fn seed_to_sql(seed: u64) -> i64 {
    seed as i64
}

#[allow(clippy::cast_sign_loss)]
fn seed_from_sql(seed: i64) -> u64 {
    seed as u64
}

fn generated_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let bytes = nanos.to_le_bytes();
    u64::from_le_bytes(bytes[..8].try_into().unwrap_or([0; 8]))
}

fn drawn_at_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn stored_metadata(
    connection: &Connection,
    scope: &CorpusScope,
    vocabulary_id: &str,
    concept_uri: &str,
    seed: u64,
) -> Result<Option<(u64, u64)>, StorageError> {
    let row = connection
        .query_row(
            "SELECT requested, drawn FROM analyst_review_samples
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
               AND concept_uri = ?4 AND seed = ?5
             LIMIT 1",
            params![
                scope.tenant_id,
                scope.library_id,
                vocabulary_id,
                concept_uri,
                seed_to_sql(seed)
            ],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()?;
    row.map(|(requested, drawn)| {
        Ok((
            u64::try_from(requested).map_err(|_| StorageError::CorruptCatalog)?,
            u64::try_from(drawn).map_err(|_| StorageError::CorruptCatalog)?,
        ))
    })
    .transpose()
}

/// Seed of the concept's stored cohort, if it has one with passages in it.
fn stored_seed(
    connection: &Connection,
    scope: &CorpusScope,
    vocabulary_id: &str,
    concept_uri: &str,
) -> Result<Option<u64>, StorageError> {
    let seed = connection
        .query_row(
            "SELECT seed FROM analyst_review_samples
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
               AND concept_uri = ?4 AND drawn > 0
             LIMIT 1",
            params![
                scope.tenant_id,
                scope.library_id,
                vocabulary_id,
                concept_uri
            ],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    Ok(seed.map(seed_from_sql))
}

fn stored_memberships(
    connection: &Connection,
    scope: &CorpusScope,
    vocabulary_id: &str,
    concept_uri: &str,
    seed: u64,
) -> Result<Vec<StoredMembership>, StorageError> {
    let mut statement = connection.prepare(
        "SELECT original_concept_uri, record_id, chunk_hash, confidence
         FROM analyst_review_samples
         WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
           AND concept_uri = ?4 AND seed = ?5
         ORDER BY record_id, chunk_hash",
    )?;
    let rows = statement
        .query_map(
            params![
                scope.tenant_id,
                scope.library_id,
                vocabulary_id,
                concept_uri,
                seed_to_sql(seed)
            ],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, f64>(3)?,
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    rows.into_iter()
        .map(
            |(original_concept_uri, record_id, chunk_hash, _confidence)| {
                Ok(StoredMembership {
                    original_concept_uri,
                    record_id,
                    chunk_hash,
                })
            },
        )
        .collect()
}

fn load_stored_review_sample(
    catalog: &SemanticCatalog,
    scope: &CorpusScope,
    vocabulary_id: &str,
    concept_uri: &str,
    seed: u64,
    eligible: usize,
) -> Result<Option<ConceptReviewSample>, StorageError> {
    let connection = catalog.connection()?;
    let Some((requested, drawn)) =
        stored_metadata(&connection, scope, vocabulary_id, concept_uri, seed)?
    else {
        return Ok(None);
    };
    let memberships = stored_memberships(&connection, scope, vocabulary_id, concept_uri, seed)?;
    let decisions = load_decision_map(
        &connection,
        &scope.tenant_id,
        &scope.library_id,
        vocabulary_id,
    )?;
    let mut confirmed = 0_u64;
    let mut reviewed = 0_u64;
    for membership in &memberships {
        // An empty identity is the metadata-only row used for an empty cohort.
        if membership.record_id.is_empty() {
            continue;
        }
        let key = (
            membership.original_concept_uri.clone(),
            membership.record_id.clone(),
            membership.chunk_hash.clone(),
        );
        if let Some(decision) = decisions.get(&key) {
            reviewed = reviewed.saturating_add(1);
            if decision.decision == AnalystDecisionKind::Confirm {
                confirmed = confirmed.saturating_add(1);
            }
        }
    }

    let mut passages = Vec::new();
    if drawn > 0 && !scope.source_ids.is_empty() {
        let sources = serde_json::to_string(&scope.source_ids)?;
        let facet_sql = crate::facet_filter::facet_sql("r", &scope.facet_filters, 7)?;
        let mut statement = connection.prepare(&format!(
            "SELECT s.original_concept_uri, s.record_id, s.chunk_hash, s.confidence,
                    r.document_id, o.source_id, r.source_position,
                    r.section_path_json, r.provenance, r.content
             FROM analyst_review_samples s
             JOIN records r ON r.record_id = s.record_id
              AND r.tenant_id = s.tenant_id AND r.library_id = s.library_id
             JOIN generations g
               ON g.tenant_id = r.tenant_id AND g.library_id = r.library_id
              AND g.document_id = r.document_id AND g.generation = r.generation
              AND g.state = 'complete'
             JOIN occurrences o
               ON o.occurrence_id = r.occurrence_id AND o.generation = r.generation
             JOIN concept_annotations a
               ON a.record_id = r.record_id AND a.tenant_id = r.tenant_id
              AND a.library_id = r.library_id AND a.vocabulary_id = s.vocabulary_id
              AND a.concept_uri = s.original_concept_uri
             JOIN concept_annotation_generations ag
               ON ag.tenant_id = a.tenant_id AND ag.library_id = a.library_id
              AND ag.vocabulary_id = a.vocabulary_id
              AND ag.generation = a.label_generation AND ag.state = 'complete'
             WHERE s.tenant_id = ?1 AND s.library_id = ?2 AND s.vocabulary_id = ?3
               AND s.concept_uri = ?4 AND s.seed = ?5
               AND r.record_kind = 'chunk' AND r.generated = 0 AND o.available = 1
               AND o.source_id IN (SELECT value FROM json_each(?6))
               AND {}
             ORDER BY s.record_id, s.chunk_hash",
            facet_sql.condition
        ))?;
        let mut query_params = vec![
            rusqlite::types::Value::Text(scope.tenant_id.clone()),
            rusqlite::types::Value::Text(scope.library_id.clone()),
            rusqlite::types::Value::Text(vocabulary_id.to_owned()),
            rusqlite::types::Value::Text(concept_uri.to_owned()),
            rusqlite::types::Value::Integer(seed_to_sql(seed)),
            rusqlite::types::Value::Text(sources),
        ];
        query_params.extend(facet_sql.params);
        let raw = statement
            .query_map(rusqlite::params_from_iter(query_params), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, f64>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        for (
            original_concept_uri,
            record_id,
            stored_hash,
            confidence,
            document_id,
            source_id,
            source_position,
            section_path,
            provenance,
            content,
        ) in raw
        {
            if chunk_hash(&content) != stored_hash {
                continue;
            }
            let decision = decisions
                .get(&(
                    original_concept_uri.clone(),
                    record_id.clone(),
                    stored_hash.clone(),
                ))
                .map(|decision| decision.decision);
            let hit = ConceptHit {
                chunk_id: record_id,
                document_id,
                source_id,
                source_position: u32::try_from(source_position)
                    .map_err(|_| StorageError::CorruptCatalog)?,
                section_path: serde_json::from_str(&section_path)?,
                provenance,
                text: content.chars().take(4_096).collect(),
                concept_uri: original_concept_uri.clone(),
                original_concept_uri,
                #[allow(clippy::cast_possible_truncation)]
                confidence: confidence as f32,
                chunk_hash: stored_hash,
                decision,
            };
            if fm_semantic_conversion::is_back_matter(&hit.section_path, &hit.text) {
                continue;
            }
            passages.push(concept_passage_from_hit(&hit));
        }
    }
    sort_sample(&mut passages);
    Ok(Some(ConceptReviewSample {
        seed,
        requested,
        drawn,
        eligible: u64::try_from(eligible).unwrap_or(u64::MAX),
        passages,
        precision: precision_estimate(confirmed, reviewed),
    }))
}

impl SemanticCatalog {
    /// Draws or re-reads one durable, score-stratified concept review cohort.
    ///
    /// Without a seed this re-reads the concept's stored cohort, whatever its size, and only draws
    /// when there is none (or it is empty). Repeating the stored seed and requested size re-reads
    /// it too. Any other seed replaces the previous membership in one transaction.
    ///
    /// # Errors
    ///
    /// Returns validation, authorization, or catalog failures.
    pub fn review_concept_sample(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        concept_uri: &str,
        sample_size: usize,
        seed: Option<u64>,
    ) -> Result<ConceptReviewSample, StorageError> {
        scope.validate().map_err(|error| match error {
            StorageError::InvalidFacetFilter(_) => error,
            _ => StorageError::InvalidReviewSample,
        })?;
        for (value, field) in [
            (vocabulary_id, "vocabulary_id"),
            (concept_uri, "concept_uri"),
        ] {
            validate_identifier(value, field).map_err(|_| StorageError::InvalidReviewSample)?;
        }
        if !(1..=MAX_REVIEW_SAMPLE).contains(&sample_size) {
            return Err(StorageError::InvalidReviewSample);
        }

        let mut eligible_passages = Vec::new();
        self.visit_concept_hits(scope, vocabulary_id, 0.0, |hit| {
            if hit.original_concept_uri == concept_uri && hit.decision.is_none() {
                eligible_passages.push(concept_passage_from_hit(&hit));
            }
            true
        })?;
        let eligible = eligible_passages.len();
        let requested = u64::try_from(sample_size).unwrap_or(u64::MAX);
        let connection = self.connection()?;
        let reread = match seed {
            Some(requested_seed) => stored_metadata(
                &connection,
                scope,
                vocabulary_id,
                concept_uri,
                requested_seed,
            )?
            .is_some_and(|(stored_requested, _)| stored_requested == requested)
            .then_some(requested_seed),
            None => stored_seed(&connection, scope, vocabulary_id, concept_uri)?,
        };
        drop(connection);
        if let Some(stored) = reread
            && let Some(sample) = load_stored_review_sample(
                self,
                scope,
                vocabulary_id,
                concept_uri,
                stored,
                eligible,
            )?
        {
            return Ok(sample);
        }

        let actual_seed = seed.unwrap_or_else(generated_seed);
        let passages = draw_stratified(eligible_passages, sample_size, actual_seed);
        let drawn = passages.len();
        let requested_sql = i64::try_from(sample_size).map_err(|_| StorageError::CorruptCatalog)?;
        let drawn_sql = i64::try_from(drawn).map_err(|_| StorageError::CorruptCatalog)?;
        let drawn_at = drawn_at_ms();
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        transaction.execute(
            "DELETE FROM analyst_review_samples
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
               AND concept_uri = ?4",
            params![
                scope.tenant_id,
                scope.library_id,
                vocabulary_id,
                concept_uri
            ],
        )?;
        for passage in &passages {
            transaction.execute(
                "INSERT INTO analyst_review_samples
                 (tenant_id, library_id, vocabulary_id, concept_uri, seed, requested, drawn,
                  original_concept_uri, record_id, chunk_hash, confidence, drawn_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    scope.tenant_id,
                    scope.library_id,
                    vocabulary_id,
                    concept_uri,
                    seed_to_sql(actual_seed),
                    requested_sql,
                    drawn_sql,
                    passage.original_concept_uri,
                    passage.passage.chunk_id,
                    passage.chunk_hash,
                    f64::from(passage.confidence),
                    drawn_at
                ],
            )?;
        }
        if drawn == 0 {
            // The table stores cohort metadata on membership rows. Keep an empty, metadata-only
            // row so even a zero-hit draw retains its authoritative seed and request size.
            transaction.execute(
                "INSERT INTO analyst_review_samples
                 (tenant_id, library_id, vocabulary_id, concept_uri, seed, requested, drawn,
                  original_concept_uri, record_id, chunk_hash, confidence, drawn_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '', '', 0.0, ?9)",
                params![
                    scope.tenant_id,
                    scope.library_id,
                    vocabulary_id,
                    concept_uri,
                    seed_to_sql(actual_seed),
                    requested_sql,
                    drawn_sql,
                    concept_uri,
                    drawn_at
                ],
            )?;
        }
        transaction.commit()?;
        drop(connection);
        load_stored_review_sample(
            self,
            scope,
            vocabulary_id,
            concept_uri,
            actual_seed,
            eligible,
        )?
        .ok_or(StorageError::CorruptCatalog)
    }
}

impl CorpusThemeService {
    /// Thin service delegation for the legacy JSON corpus-theme operation.
    pub fn review_concept_sample(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        concept_uri: &str,
        sample_size: usize,
        seed: Option<u64>,
    ) -> Result<ConceptReviewSample, CorpusThemeError> {
        Ok(self.catalog.review_concept_sample(
            scope,
            vocabulary_id,
            concept_uri,
            sample_size,
            seed,
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passage(index: usize) -> ConceptPassage {
        ConceptPassage {
            confidence: (index % 10) as f32 / 10.0,
            chunk_hash: format!("hash-{index:03}"),
            original_concept_uri: "urn:concept:a".to_owned(),
            decision: None,
            passage: crate::corpus_themes::ThemePassage {
                chunk_id: format!("record-{index:03}"),
                document_id: "document".to_owned(),
                source_id: "source".to_owned(),
                source_position: index as u32,
                section_path: Vec::new(),
                provenance: String::new(),
                excerpt: format!("passage {index}"),
                distance: 0.0,
            },
        }
    }

    #[test]
    fn wilson_interval_matches_hand_computed_values() {
        let (lower, upper) = wilson_interval(5, 10).expect("reviewed cohort");
        assert!((lower - 0.236_593_090_512_564).abs() < 1e-12);
        assert!((upper - 0.763_406_909_487_436).abs() < 1e-12);
        let estimate = precision_estimate(5, 10).expect("precision");
        assert_eq!(estimate.estimate, 0.5);
        assert_eq!(estimate.confirmed, 5);
        assert_eq!(estimate.reviewed, 10);
        assert!(wilson_interval(0, 0).is_none());
        let (zero_lower, zero_upper) = wilson_interval(0, 10).expect("zero successes");
        assert_eq!(zero_lower, 0.0);
        assert!(zero_upper > 0.0 && zero_upper < 1.0);
    }

    #[test]
    fn allocation_is_proportional_and_never_exceeds_stratum_size() {
        assert_eq!(stratified_allocation(&[50, 30, 20], 10), vec![5, 3, 2]);
        assert_eq!(stratified_allocation(&[0, 1, 9], 5), vec![0, 1, 4]);
        assert_eq!(stratified_allocation(&[0, 1, 1], 3), vec![0, 1, 1]);
        assert_eq!(stratified_allocation(&[1, 1, 1], 8), vec![1, 1, 1]);
        for sizes in [vec![1, 2, 7], vec![0, 3, 17, 2], vec![1, 1, 8, 4]] {
            for requested in 0..=20 {
                let allocation = stratified_allocation(&sizes, requested);
                assert_eq!(
                    allocation.iter().sum::<usize>(),
                    requested.min(sizes.iter().sum())
                );
                assert!(
                    allocation
                        .iter()
                        .zip(&sizes)
                        .all(|(taken, size)| taken <= size)
                );
            }
        }
    }

    #[test]
    fn same_seed_is_identical_and_different_seed_changes_the_draw() {
        let passages = (0..100).map(passage).collect::<Vec<_>>();
        let first = draw_stratified(passages.clone(), 30, 42);
        let second = draw_stratified(passages.clone(), 30, 42);
        let different = draw_stratified(passages, 30, 43);
        assert_eq!(first, second);
        assert_ne!(first, different);
        assert_eq!(first.len(), 30);
        assert!(first.windows(2).all(|pair| {
            pair[0].confidence >= pair[1].confidence
                || (pair[0].confidence == pair[1].confidence
                    && pair[0].passage.chunk_id <= pair[1].passage.chunk_id)
        }));
    }
}
