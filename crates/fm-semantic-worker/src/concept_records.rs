//! A concept's matches per record (task 0482).
//!
//! Labels attach to chunks, but a person reads messages: one JSON Lines record, or a whole
//! document. This groups a concept's chunks by record, so a long transcript is one row that says
//! how often and how strongly it matched, and can be opened to show every matching passage.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::concept_analysis::{ExcludedHits, counts, date_of, source_of, weight_of};
use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::{CorpusThemeError, CorpusThemeService, excerpt_of, truncate_at_word};
use crate::semantic_storage::{SemanticCatalog, StorageError};
use crate::vocabulary_themes::{
    ConceptHit, ConceptPassage, VocabularyConceptNode, concept_passage_from_hit,
};

/// Most records one answer lists.
pub const MAX_RECORDS: usize = 200;
/// Most passages one opened record returns.
pub const MAX_RECORD_PASSAGES: usize = 50;
/// Serialized size an answer is kept under, below the transport's 1 MiB message limit.
const ANSWER_BYTES: usize = 700 * 1024;
/// Longest facet text returned.
pub(crate) const FACET_CHARS: usize = 200;

/// One record: a JSON Lines line, or a whole document when `record_line` is absent.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RecordKey {
    /// Logical document.
    pub document_id: String,
    /// One-based line of the record inside it.
    pub record_line: Option<u64>,
}

/// What the rows are ordered by, largest or newest first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordSort {
    /// Strongest match.
    #[default]
    Strength,
    /// Number of matching chunks.
    Count,
    /// The record's date facet.
    Date,
    /// The record's reach: a `views` or `reach` facet, otherwise its first number.
    Reach,
}

/// Which records of which concept to list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConceptRecordsQuery {
    /// Concept whose matches, and its narrower concepts' matches, count.
    pub concept_uri: String,
    /// Row order.
    pub sort: RecordSort,
    /// Open one record: it alone is returned, with all its matching passages.
    pub record: Option<RecordKey>,
    /// Narrows the list to what an analysis panel showed (task 0481).
    #[serde(default)]
    pub narrow: RecordNarrowing,
}

/// The cell, edge or period a record list was opened from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordNarrowing {
    /// Leave the narrower concepts of both concepts out.
    #[serde(default)]
    pub exact: bool,
    /// Records must also carry this concept.
    #[serde(default)]
    pub also: Option<String>,
    /// Records of this source; an empty name means records that name none.
    #[serde(default)]
    pub source: Option<String>,
    /// Records dated in this inclusive range.
    #[serde(default)]
    pub period: Option<(i64, i64)>,
    /// Numeric facet that "reach" sorts by.
    #[serde(default)]
    pub weight_key: Option<String>,
    /// Hits ruled out by a stance verdict.
    #[serde(default)]
    pub excluded: ExcludedHits,
}

/// Why a chunk matched.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MatchEvidence {
    /// `dense`, `lexical` or `fused`.
    pub kind: String,
    /// The concept label or example with the strongest contribution.
    pub label: String,
    /// The chunk's score.
    pub score: f32,
    /// The score the concept needs.
    pub threshold: f32,
}

/// One matching chunk with its explanation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordPassage {
    /// The match; an opened record carries the chunk's whole text as its excerpt.
    pub hit: ConceptPassage,
    /// Why it matched.
    pub evidence: MatchEvidence,
}

/// One typed facet of a record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordFacetValue {
    /// Facet name.
    pub key: String,
    /// `date`, `text`, `number` or `category`.
    pub kind: String,
    /// Numeric or date (Unix milliseconds) value.
    pub value_num: Option<f64>,
    /// Text value, bounded.
    pub value_text: Option<String>,
}

/// One record that carries the concept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConceptRecord {
    /// Record identity.
    pub key: RecordKey,
    /// Authorized source holding it.
    pub source_id: String,
    /// Typed facets, ordered by key.
    pub facets: Vec<RecordFacetValue>,
    /// Chunks of the record carrying the concept.
    pub matching_chunks: u32,
    /// All chunks of the record.
    pub total_chunks: u32,
    /// Strongest match.
    pub confidence: f32,
    /// The strongest passage, or every passage in document order for an opened record.
    pub passages: Vec<RecordPassage>,
}

/// The records of one concept in a scope.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConceptRecords {
    /// Rows in the requested order, at most [`MAX_RECORDS`].
    pub records: Vec<ConceptRecord>,
    /// Records that matched, including those not listed.
    pub total_records: u64,
}

impl CorpusThemeService {
    /// Lists the records carrying a concept, or opens one of them.
    ///
    /// # Errors
    /// Returns a typed validation or storage error.
    pub fn concept_records(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        hierarchy: &[VocabularyConceptNode],
        query: &ConceptRecordsQuery,
    ) -> Result<ConceptRecords, CorpusThemeError> {
        scope.validate()?;
        let narrow = &query.narrow;
        let concepts = if narrow.exact {
            BTreeSet::from([query.concept_uri.clone()])
        } else {
            with_narrower(hierarchy, &query.concept_uri)
        };
        let also = narrow.also.as_deref().map(|uri| {
            if narrow.exact {
                BTreeSet::from([uri.to_owned()])
            } else {
                with_narrower(hierarchy, uri)
            }
        });
        let mut carrying_also = BTreeSet::new();
        let mut matches: BTreeMap<RecordKey, Vec<(ConceptHit, MatchEvidence)>> = BTreeMap::new();
        self.catalog.visit_concept_hits_with_evidence(
            scope,
            vocabulary_id,
            0.0,
            |hit, record_line, evidence| {
                let key = RecordKey {
                    document_id: hit.document_id.clone(),
                    record_line,
                };
                if !counts(&hit, &narrow.excluded) {
                    return true;
                }
                if also
                    .as_ref()
                    .is_some_and(|also| also.contains(&hit.concept_uri))
                {
                    carrying_also.insert(key.clone());
                }
                if !concepts.contains(&hit.concept_uri)
                    || query.record.as_ref().is_some_and(|wanted| *wanted != key)
                {
                    return true;
                }
                let chunks = matches.entry(key).or_default();
                // Rows of one chunk are adjacent; keep its strongest concept.
                match chunks.last_mut() {
                    Some(last) if last.0.chunk_id == hit.chunk_id => {
                        if hit.confidence > last.0.confidence {
                            *last = (hit, evidence);
                        }
                    }
                    _ => chunks.push((hit, evidence)),
                }
                true
            },
        )?;
        if also.is_some() {
            matches.retain(|key, _| carrying_also.contains(key));
        }
        let mut records = matches
            .into_iter()
            .map(|(key, chunks)| {
                let facets = self.catalog.record_facet_values(&chunks[0].0.chunk_id)?;
                Ok::<_, StorageError>((key, chunks, facets))
            })
            .collect::<Result<Vec<_>, _>>()?;
        records.retain(|(_, _, facets)| {
            narrow
                .source
                .as_deref()
                .is_none_or(|source| source_of(facets).unwrap_or_default() == source)
                && narrow.period.is_none_or(|(from, to)| {
                    date_of(facets).is_some_and(|date| (from..=to).contains(&date))
                })
        });
        let total_records = records.len() as u64;
        let weight_key = narrow.weight_key.as_deref();
        records.sort_by(|left, right| {
            sort_value(query.sort, weight_key, &right.1, &right.2)
                .total_cmp(&sort_value(query.sort, weight_key, &left.1, &left.2))
                .then_with(|| left.0.cmp(&right.0))
        });
        records.truncate(MAX_RECORDS);
        let totals = self.catalog.record_chunk_totals(
            scope,
            records.iter().map(|(key, _, _)| key.document_id.as_str()),
        )?;
        let opened = query.record.is_some();
        let mut answer = ConceptRecords {
            total_records,
            records: records
                .into_iter()
                .map(|(key, chunks, facets)| {
                    let confidence = strength(&chunks);
                    let matching_chunks = u32::try_from(chunks.len()).unwrap_or(u32::MAX);
                    let source_id = chunks[0].0.source_id.clone();
                    let passages = if opened {
                        strongest_in_document_order(chunks, MAX_RECORD_PASSAGES)
                    } else {
                        chunks
                            .into_iter()
                            .max_by(|left, right| left.0.confidence.total_cmp(&right.0.confidence))
                            .into_iter()
                            .collect::<Vec<_>>()
                    };
                    ConceptRecord {
                        total_chunks: totals.get(&key).copied().unwrap_or(matching_chunks),
                        passages: passages
                            .into_iter()
                            .map(|(hit, evidence)| {
                                let mut passage = concept_passage_from_hit(&hit);
                                if opened {
                                    passage.passage.excerpt = excerpt_of(&hit.text);
                                }
                                RecordPassage {
                                    hit: passage,
                                    evidence,
                                }
                            })
                            .collect(),
                        key,
                        source_id,
                        facets,
                        matching_chunks,
                        confidence,
                    }
                })
                .collect(),
        };
        fit(&mut answer, ANSWER_BYTES)?;
        Ok(answer)
    }
}

/// The `limit` strongest chunks, back in the order the document has them.
fn strongest_in_document_order(
    mut chunks: Vec<(ConceptHit, MatchEvidence)>,
    limit: usize,
) -> Vec<(ConceptHit, MatchEvidence)> {
    chunks.sort_by(|left, right| right.0.confidence.total_cmp(&left.0.confidence));
    chunks.truncate(limit);
    chunks.sort_by_key(|(hit, _)| hit.source_position);
    chunks
}

/// Drops the last rows, then the weakest passages of a single row, until the answer fits.
/// `total_records` and `matching_chunks` keep saying how much there was.
fn fit(answer: &mut ConceptRecords, budget: usize) -> Result<(), CorpusThemeError> {
    let size = |value: &ConceptRecord| {
        serde_json::to_vec(value)
            .map(|bytes| bytes.len())
            .map_err(|_| CorpusThemeError::InvalidConfiguration)
    };
    let mut used = 0;
    let mut kept = 0;
    for record in &answer.records {
        used += size(record)?;
        if used > budget {
            break;
        }
        kept += 1;
    }
    answer.records.truncate(kept.max(1));
    if let [only] = answer.records.as_mut_slice() {
        while only.passages.len() > 1 && size(only)? > budget {
            let weakest = only
                .passages
                .iter()
                .enumerate()
                .min_by(|left, right| left.1.hit.confidence.total_cmp(&right.1.hit.confidence))
                .map_or(0, |(index, _)| index);
            only.passages.remove(weakest);
        }
    }
    Ok(())
}

fn strength(chunks: &[(ConceptHit, MatchEvidence)]) -> f32 {
    chunks
        .iter()
        .map(|(hit, _)| hit.confidence)
        .fold(0.0, f32::max)
}

#[allow(clippy::cast_precision_loss)]
fn sort_value(
    sort: RecordSort,
    weight_key: Option<&str>,
    chunks: &[(ConceptHit, MatchEvidence)],
    facets: &[RecordFacetValue],
) -> f64 {
    // A record without the facet sorts last.
    match sort {
        RecordSort::Strength => f64::from(strength(chunks)),
        RecordSort::Count => chunks.len() as f64,
        RecordSort::Date => date_of(facets).map_or(f64::NEG_INFINITY, |date| date as f64),
        RecordSort::Reach => weight_of(facets, weight_key).unwrap_or(f64::NEG_INFINITY),
    }
}

pub(crate) fn with_narrower(
    hierarchy: &[VocabularyConceptNode],
    concept: &str,
) -> BTreeSet<String> {
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for node in hierarchy {
        for parent in &node.broader {
            children.entry(parent).or_default().push(&node.uri);
        }
    }
    let mut found = BTreeSet::from([concept.to_owned()]);
    let mut stack = vec![concept];
    while let Some(current) = stack.pop() {
        for child in children.get(current).into_iter().flatten() {
            if found.insert((*child).to_owned()) {
                stack.push(child);
            }
        }
    }
    found
}

impl SemanticCatalog {
    pub(crate) fn record_facet_values(
        &self,
        record_id: &str,
    ) -> Result<Vec<RecordFacetValue>, StorageError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare_cached(
            "SELECT key, type, value_num, value_text FROM record_facets
             WHERE record_id = ?1 ORDER BY key",
        )?;
        let rows = statement.query_map([record_id], |row| {
            Ok(RecordFacetValue {
                key: row.get(0)?,
                kind: row.get(1)?,
                value_num: row.get(2)?,
                value_text: row
                    .get::<_, Option<String>>(3)?
                    .map(|text| truncate_at_word(&text, FACET_CHARS)),
            })
        })?;
        rows.collect::<Result<_, _>>().map_err(StorageError::from)
    }

    /// Chunks per record of the named documents, in their complete generation.
    fn record_chunk_totals<'a>(
        &self,
        scope: &CorpusScope,
        documents: impl Iterator<Item = &'a str>,
    ) -> Result<HashMap<RecordKey, u32>, StorageError> {
        let documents = serde_json::to_string(&documents.collect::<BTreeSet<_>>())?;
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT r.document_id, r.record_line, COUNT(*)
             FROM records r
             JOIN generations g
               ON g.tenant_id = r.tenant_id AND g.library_id = r.library_id
              AND g.document_id = r.document_id AND g.generation = r.generation
              AND g.state = 'complete'
             WHERE r.tenant_id = ?1 AND r.library_id = ?2
               AND r.record_kind = 'chunk' AND r.generated = 0
               AND r.document_id IN (SELECT value FROM json_each(?3))
             GROUP BY r.document_id, r.record_line",
        )?;
        let rows = statement.query_map(
            params![scope.tenant_id, scope.library_id, documents],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            },
        )?;
        let mut totals = HashMap::new();
        for row in rows {
            let (document_id, record_line, count) = row?;
            totals.insert(
                RecordKey {
                    document_id,
                    record_line: record_line.and_then(|line| u64::try_from(line).ok()),
                },
                u32::try_from(count).map_err(|_| StorageError::CorruptCatalog)?,
            );
        }
        Ok(totals)
    }
}
