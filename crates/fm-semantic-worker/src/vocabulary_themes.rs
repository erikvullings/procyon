//! Themes taken from a user-supplied SKOS vocabulary (task 0456).
//!
//! The k-means themes of [`crate::corpus_themes`] are discovered bottom-up. An
//! investigator who already knows which themes matter instead brings a concept
//! scheme and asks which of its concepts occur in the corpus and which
//! documents carry them. Chunks are already labelled with concepts by the
//! post-index labelling phase (task 0187), so this is a single pass over the
//! *active* annotations of one vocabulary: no vectors are read and nothing is
//! recomputed.
//!
//! A chunk may carry several concepts, so counts are exact distinct counts, not
//! sums. A broader concept includes everything its narrower concepts matched
//! (counted once per chunk and per document).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::concept_records::MatchEvidence;
use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::{
    CorpusThemeError, CorpusThemeService, ThemePassage, excerpt_of, truncate_at_word,
};
use crate::semantic_storage::analyst_decisions::{
    chunk_hash, load_decision_map, overridden_concept,
};
use crate::semantic_storage::{
    AnalystDecision, AnalystDecisionAck, AnalystDecisionKind, SemanticCatalog, StorageError,
    VerifiedAnalystText,
};

/// Longest passage text returned per hit.
const PASSAGE_CHARS: usize = 400;
/// Most concepts a request may name.
const MAX_CONCEPTS: usize = crate::vocabulary_labelling::MAX_LABEL_CONCEPTS;
/// Upper bounds on the per-concept lists.
const MAX_PASSAGES: usize = 50;
const MAX_SOURCES: usize = 500;
/// Most chunks carrying a concept that the map shows; the rest are thinned by a fixed stride.
const MAP_LABELLED_MAX: u64 = 700;
/// Most unlabelled chunks the map shows as grey context.
const MAP_BACKGROUND_MAX: u64 = 300;
/// Longest passage text on a map point (the details panel loads nothing more).
const MAP_PASSAGE_CHARS: usize = 240;

/// One concept of the vocabulary's hierarchy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VocabularyConceptNode {
    /// Concept identity as stored on annotations.
    pub uri: String,
    /// Broader concepts (parents).
    pub broader: Vec<String>,
}

/// Bounded analysis parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VocabularyThemeConfig {
    /// Annotations below this confidence are ignored.
    pub min_confidence: f32,
    /// Best distinct documents shown per concept.
    pub passages_per_concept: usize,
    /// Distinct source ids kept per concept for "search within this concept".
    pub sources_per_concept: usize,
}

impl Default for VocabularyThemeConfig {
    fn default() -> Self {
        Self {
            min_confidence: 0.0,
            passages_per_concept: 5,
            sources_per_concept: 100,
        }
    }
}

impl VocabularyThemeConfig {
    fn validate(&self) -> Result<(), CorpusThemeError> {
        if !(0.0..=1.0).contains(&self.min_confidence)
            || self.passages_per_concept > MAX_PASSAGES
            || self.sources_per_concept > MAX_SOURCES
        {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        Ok(())
    }
}

/// A chunk that carries a concept, with the confidence of the match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConceptPassage {
    /// Match confidence in `[0, 1]`.
    pub confidence: f32,
    /// The matching chunk; `distance` is unused (zero).
    pub passage: ThemePassage,
    /// SHA-256 of the complete stored chunk content.
    #[serde(default)]
    pub chunk_hash: String,
    /// Original annotation concept, before any analyst reassignment or hierarchy roll-up.
    #[serde(default)]
    pub original_concept_uri: String,
    /// The analyst decision attached to this original concept/chunk identity, when present.
    #[serde(default)]
    pub decision: Option<AnalystDecisionKind>,
}

/// What one concept (with its narrower concepts) matched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConceptTheme {
    /// Concept identity.
    pub concept_uri: String,
    /// Distinct chunks carrying the concept or a narrower one.
    pub chunk_count: u64,
    /// Distinct documents with such a chunk.
    pub document_count: u32,
    /// Distinct chunks carrying exactly this concept.
    pub own_chunk_count: u64,
    /// Distinct documents with a chunk carrying exactly this concept.
    pub own_document_count: u32,
    /// Share of all analysed chunks.
    pub share: f32,
    /// Strongest match confidence.
    pub max_confidence: f32,
    /// Best matching documents, strongest first, one passage per document.
    pub passages: Vec<ConceptPassage>,
    /// Sources of the strongest matching documents, strongest first.
    pub source_ids: Vec<String>,
    /// Whether more documents matched than `source_ids` lists.
    pub sources_truncated: bool,
}

/// One chunk on the concept map. Only projected coordinates are exposed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConceptMapPoint {
    /// Horizontal coordinate in `[-1, 1]`.
    pub x: f32,
    /// Vertical coordinate in `[-1, 1]`.
    pub y: f32,
    /// The chunk's strongest matching concept, or `None` for a chunk no concept matched.
    pub concept_uri: Option<String>,
    /// The chunk, so the point can show its text and open its source; `distance` is unused.
    pub passage: ThemePassage,
}

/// Complete result for one vocabulary and scope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VocabularyThemes {
    /// Vocabulary analysed.
    pub vocabulary_id: String,
    /// Digest of the documents and labelling visible when the result was made.
    pub index_revision: String,
    /// Eligible chunks in the scope.
    pub chunk_count: u64,
    /// Documents in the scope.
    pub document_count: u32,
    /// Chunks carrying at least one concept of the vocabulary.
    pub matched_chunk_count: u64,
    /// Documents with at least one such chunk.
    pub matched_document_count: u32,
    /// Chunks carrying no concept of the vocabulary.
    pub unmatched_chunk_count: u64,
    /// Whether any active annotation of the vocabulary exists, i.e. whether the labelling
    /// phase has run for this library.
    pub labelled: bool,
    /// Every concept of the hierarchy, those without matches included.
    pub concepts: Vec<ConceptTheme>,
    /// Deterministic PCA projection of the matched chunks (thinned) plus a grey sample of the
    /// others, so concepts show up as groups among the whole corpus.
    #[serde(default)]
    pub map_points: Vec<ConceptMapPoint>,
    /// Whether the map shows a sample rather than every chunk.
    #[serde(default)]
    pub map_sampled: bool,
    /// Whether the transport omitted a non-sampleable response section. Such a
    /// response is rejected by the typed host rather than returned as complete.
    #[serde(default)]
    pub response_truncated: bool,
    /// Whether stream bounds omitted map-point pages. This is deliberately
    /// separate from the analysis's `map_sampled` policy flag.
    #[serde(default)]
    pub map_points_truncated: bool,
}

/// One annotation joined to its chunk, in document order.
#[derive(Debug, Clone)]
pub struct ConceptHit {
    /// Chunk identity.
    pub chunk_id: String,
    /// Logical document identity.
    pub document_id: String,
    /// Authorized source identity.
    pub source_id: String,
    /// Position within the document.
    pub source_position: u32,
    /// Structural heading hierarchy.
    pub section_path: Vec<String>,
    /// Serialized strongest source provenance.
    pub provenance: String,
    /// Bounded chunk text.
    pub text: String,
    /// Matched concept.
    pub concept_uri: String,
    /// Original annotation concept, before any analyst reassignment.
    pub original_concept_uri: String,
    /// Match confidence.
    pub confidence: f32,
    /// SHA-256 of the complete stored chunk content.
    pub chunk_hash: String,
    /// Analyst decision applied to the original concept/chunk identity.
    pub decision: Option<AnalystDecisionKind>,
}

impl SemanticCatalog {
    /// Streams the active annotations of one vocabulary on the eligible chunks of a
    /// scope, ordered by document, position, chunk and concept.
    ///
    /// Only complete generations of available occurrences inside the exact scope
    /// count, and only the vocabulary's active (complete) labelling generation;
    /// superseded and staging generations never do.
    ///
    /// # Errors
    ///
    /// Returns a typed validation, database, or persisted-data error.
    pub fn visit_concept_hits(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        min_confidence: f32,
        mut visitor: impl FnMut(ConceptHit) -> bool,
    ) -> Result<(), StorageError> {
        self.visit_concept_hits_with_evidence(scope, vocabulary_id, min_confidence, |hit, _, _| {
            visitor(hit)
        })
    }

    /// [`Self::visit_concept_hits`] with each hit's record line and why it matched.
    pub(crate) fn visit_concept_hits_with_evidence(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        min_confidence: f32,
        mut visitor: impl FnMut(ConceptHit, Option<u64>, MatchEvidence) -> bool,
    ) -> Result<(), StorageError> {
        scope.validate()?;
        if scope.source_ids.is_empty() {
            return Ok(());
        }
        let sources = serde_json::to_string(&scope.source_ids)?;
        let facet_sql = crate::facet_filter::facet_sql("r", &scope.facet_filters, 6)?;
        let connection = self.connection()?;
        let decisions = load_decision_map(
            &connection,
            &scope.tenant_id,
            &scope.library_id,
            vocabulary_id,
        )?;
        let mut statement = connection.prepare(&format!(
            "SELECT r.record_id, r.document_id, o.source_id, r.source_position,
                    r.section_path_json, r.provenance, r.content,
                    a.concept_uri, a.confidence, r.record_line, a.evidence_kind,
                    a.best_label_text, a.score, a.threshold
             FROM records r
             JOIN generations g
               ON g.tenant_id = r.tenant_id AND g.library_id = r.library_id
              AND g.document_id = r.document_id AND g.generation = r.generation
              AND g.state = 'complete'
             JOIN occurrences o
               ON o.occurrence_id = r.occurrence_id AND o.generation = r.generation
             JOIN concept_annotations a
               ON a.record_id = r.record_id AND a.tenant_id = r.tenant_id
              AND a.library_id = r.library_id AND a.vocabulary_id = ?4
             JOIN concept_annotation_generations ag
               ON ag.tenant_id = a.tenant_id AND ag.library_id = a.library_id
              AND ag.vocabulary_id = a.vocabulary_id
              AND ag.generation = a.label_generation AND ag.state = 'complete'
             WHERE r.tenant_id = ?1 AND r.library_id = ?2
               AND r.record_kind = 'chunk' AND r.generated = 0 AND o.available = 1
               AND o.source_id IN (SELECT value FROM json_each(?3))
               AND a.confidence >= ?5
               AND {}
             ORDER BY r.document_id, r.source_position, r.record_id, a.concept_uri",
            facet_sql.condition
        ))?;
        let mut params = vec![
            rusqlite::types::Value::Text(scope.tenant_id.clone()),
            rusqlite::types::Value::Text(scope.library_id.clone()),
            rusqlite::types::Value::Text(sources),
            rusqlite::types::Value::Text(vocabulary_id.to_owned()),
            rusqlite::types::Value::Real(f64::from(min_confidence)),
        ];
        params.extend(facet_sql.params);
        let mut rows = statement.query(rusqlite::params_from_iter(params))?;
        while let Some(row) = rows.next()? {
            let section_path: String = row.get(4)?;
            let record_id: String = row.get(0)?;
            let content: String = row.get(6)?;
            let original_concept: String = row.get(7)?;
            let hash = chunk_hash(&content);
            let Some((concept_uri, decision)) =
                overridden_concept(&original_concept, &record_id, &content, &decisions)
            else {
                continue;
            };
            let hit = ConceptHit {
                chunk_id: record_id,
                document_id: row.get(1)?,
                source_id: row.get(2)?,
                source_position: u32::try_from(row.get::<_, i64>(3)?)
                    .map_err(|_| StorageError::CorruptCatalog)?,
                section_path: serde_json::from_str(&section_path)?,
                provenance: row.get(5)?,
                text: content.chars().take(4_096).collect(),
                concept_uri,
                original_concept_uri: original_concept,
                #[allow(clippy::cast_possible_truncation)]
                confidence: row.get::<_, f64>(8)? as f32,
                chunk_hash: hash,
                decision,
            };
            // Contents pages and bibliographies are never themes (same rule as clustering).
            if fm_semantic_conversion::is_back_matter(&hit.section_path, &hit.text) {
                continue;
            }
            let record_line = row
                .get::<_, Option<i64>>(9)?
                .and_then(|line| u64::try_from(line).ok());
            #[allow(clippy::cast_possible_truncation)]
            let evidence = MatchEvidence {
                kind: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
                label: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
                score: row.get::<_, Option<f64>>(12)?.unwrap_or_default() as f32,
                threshold: row.get::<_, Option<f64>>(13)?.unwrap_or_default() as f32,
            };
            if !visitor(hit, record_line, evidence) {
                break;
            }
        }
        Ok(())
    }

    /// Whether the vocabulary has an active labelling generation for the library.
    ///
    /// # Errors
    ///
    /// Returns a typed database error.
    pub fn vocabulary_is_labelled(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
    ) -> Result<bool, StorageError> {
        Ok(self
            .active_concept_generations(tenant_id, library_id)?
            .iter()
            .any(|(vocabulary, _)| vocabulary == vocabulary_id))
    }
}

/// Distinct documents kept best-first, bounded; a better match for a document already
/// held replaces its entry.
struct TopDocuments<T> {
    capacity: usize,
    items: Vec<(f32, u32, T)>,
}

impl<T: Clone> TopDocuments<T> {
    const fn new(capacity: usize) -> Self {
        Self {
            capacity,
            items: Vec::new(),
        }
    }

    fn offer(&mut self, confidence: f32, document: u32, value: &T) {
        if self.capacity == 0 {
            return;
        }
        if let Some(existing) = self.items.iter_mut().find(|item| item.1 == document) {
            if confidence > existing.0 {
                *existing = (confidence, document, value.clone());
            }
            return;
        }
        if self.items.len() < self.capacity {
            self.items.push((confidence, document, value.clone()));
            return;
        }
        if let Some((worst, entry)) = self
            .items
            .iter()
            .enumerate()
            .min_by(|(_, left), (_, right)| left.0.total_cmp(&right.0))
            && confidence > entry.0
        {
            self.items[worst] = (confidence, document, value.clone());
        }
    }

    fn merge(&mut self, other: &Self) {
        for (confidence, document, value) in &other.items {
            self.offer(*confidence, *document, value);
        }
    }

    fn ranked(mut self) -> Vec<(f32, u32, T)> {
        self.items
            .sort_by(|left, right| right.0.total_cmp(&left.0).then(left.1.cmp(&right.1)));
        self.items
    }
}

#[derive(Default)]
struct Tally {
    chunks: Vec<u32>,
    documents: Vec<u32>,
    max_confidence: f32,
}

impl Tally {
    /// Chunks and documents arrive in increasing order, so duplicates are adjacent.
    fn record(&mut self, chunk: u32, document: u32, confidence: f32) {
        if self.chunks.last() != Some(&chunk) {
            self.chunks.push(chunk);
        }
        if self.documents.last() != Some(&document) {
            self.documents.push(document);
        }
        self.max_confidence = self.max_confidence.max(confidence);
    }
}

fn union_len(parts: &[&[u32]]) -> usize {
    let mut all = parts
        .iter()
        .flat_map(|part| part.iter().copied())
        .collect::<Vec<_>>();
    all.sort_unstable();
    all.dedup();
    all.len()
}

/// Every descendant of `concept` (itself excluded), guarding against cycles.
fn descendants(children: &BTreeMap<&str, Vec<&str>>, concept: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut stack = vec![concept];
    while let Some(current) = stack.pop() {
        for child in children.get(current).into_iter().flatten() {
            if *child != concept && seen.insert((*child).to_owned()) {
                stack.push(child);
            }
        }
    }
    seen.into_iter().collect()
}

/// Builds the public passage projection used by vocabulary analysis and sampled review.
pub(crate) fn concept_passage_from_hit(hit: &ConceptHit) -> ConceptPassage {
    ConceptPassage {
        confidence: hit.confidence,
        chunk_hash: hit.chunk_hash.clone(),
        original_concept_uri: hit.original_concept_uri.clone(),
        decision: hit.decision,
        passage: ThemePassage {
            chunk_id: hit.chunk_id.clone(),
            document_id: hit.document_id.clone(),
            source_id: hit.source_id.clone(),
            source_position: hit.source_position,
            section_path: hit.section_path.clone(),
            provenance: hit.provenance.clone(),
            excerpt: truncate_at_word(&excerpt_of(&hit.text), PASSAGE_CHARS),
            distance: 0.0,
        },
    }
}

impl CorpusThemeService {
    /// Records one analyst decision after checking the vocabulary identity and exact source.
    pub fn record_analyst_decision(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        decision: &AnalystDecision,
    ) -> Result<AnalystDecisionAck, CorpusThemeError> {
        if decision.vocabulary_id != vocabulary_id {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        Ok(self.catalog.record_analyst_decision(scope, decision)?)
    }

    /// Returns one bounded page of verified Confirm/Reject texts for example application.
    pub fn analyst_examples(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        concept_uri: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<VerifiedAnalystText>, CorpusThemeError> {
        if limit == 0 || limit > 16 {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        for (value, field) in [
            (vocabulary_id, "vocabulary_id"),
            (concept_uri, "concept_uri"),
        ] {
            crate::semantic_storage::validate_identifier(value, field)
                .map_err(|_| CorpusThemeError::InvalidConfiguration)?;
        }
        Ok(self.catalog.verified_analyst_texts_page(
            scope,
            vocabulary_id,
            concept_uri,
            offset,
            limit,
        )?)
    }

    /// Groups the scope's chunks by the concepts of one vocabulary.
    ///
    /// # Errors
    ///
    /// Returns configuration, cancellation and storage failures.
    pub fn analyze_vocabulary(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        hierarchy: &[VocabularyConceptNode],
        config: &VocabularyThemeConfig,
        cancellation: &CancellationToken,
    ) -> Result<VocabularyThemes, CorpusThemeError> {
        config.validate()?;
        if hierarchy.is_empty() || hierarchy.len() > MAX_CONCEPTS {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        scope.validate()?;
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }
        let catalog = &self.catalog;
        let documents = catalog.corpus_documents(scope)?;
        if documents.is_empty() {
            return Err(CorpusThemeError::EmptyScope);
        }
        let index_revision = self.index_revision(scope)?;
        let chunk_count = documents
            .iter()
            .map(|document| u64::from(document.chunk_count))
            .sum::<u64>();
        let known = hierarchy
            .iter()
            .map(|node| node.uri.as_str())
            .collect::<BTreeSet<_>>();

        let mut best_concept = HashMap::<String, (String, f32)>::new();
        let mut tallies = BTreeMap::<String, Tally>::new();
        let mut passages = BTreeMap::<String, TopDocuments<ConceptPassage>>::new();
        let mut sources = BTreeMap::<String, TopDocuments<String>>::new();
        let (mut chunk_index, mut document_index) = (0_u32, 0_u32);
        let mut previous: Option<(String, String)> = None;
        let mut matched = Tally::default();
        let mut failure = None;
        let mut seen = 0_u64;
        catalog.visit_concept_hits(scope, vocabulary_id, config.min_confidence, |hit| {
            seen += 1;
            if seen.is_multiple_of(1_024) && cancellation.is_cancelled() {
                failure = Some(CorpusThemeError::Cancelled);
                return false;
            }
            if !known.contains(hit.concept_uri.as_str()) {
                return true;
            }
            match &previous {
                Some((document, chunk)) if *document == hit.document_id => {
                    if *chunk != hit.chunk_id {
                        chunk_index += 1;
                    }
                }
                Some(_) => {
                    document_index += 1;
                    chunk_index += 1;
                }
                None => {}
            }
            previous = Some((hit.document_id.clone(), hit.chunk_id.clone()));
            match best_concept.get(&hit.chunk_id) {
                Some((_, held)) if *held >= hit.confidence => {}
                _ => {
                    best_concept.insert(
                        hit.chunk_id.clone(),
                        (hit.concept_uri.clone(), hit.confidence),
                    );
                }
            }
            matched.record(chunk_index, document_index, hit.confidence);
            tallies.entry(hit.concept_uri.clone()).or_default().record(
                chunk_index,
                document_index,
                hit.confidence,
            );
            let passage = concept_passage_from_hit(&hit);
            passages
                .entry(hit.concept_uri.clone())
                .or_insert_with(|| TopDocuments::new(config.passages_per_concept))
                .offer(hit.confidence, document_index, &passage);
            sources
                .entry(hit.concept_uri)
                .or_insert_with(|| TopDocuments::new(config.sources_per_concept))
                .offer(hit.confidence, document_index, &hit.source_id);
            true
        })?;
        if let Some(error) = failure {
            return Err(error);
        }
        if cancellation.is_cancelled() {
            return Err(CorpusThemeError::Cancelled);
        }

        let mut children = BTreeMap::<&str, Vec<&str>>::new();
        for node in hierarchy {
            for parent in &node.broader {
                children
                    .entry(parent.as_str())
                    .or_default()
                    .push(node.uri.as_str());
            }
        }
        let empty = Tally::default();
        let mut concepts = Vec::with_capacity(hierarchy.len());
        for node in hierarchy {
            let below = descendants(&children, &node.uri);
            let own = tallies.get(&node.uri).unwrap_or(&empty);
            let mut chunk_sets: Vec<&[u32]> = vec![&own.chunks];
            let mut document_sets: Vec<&[u32]> = vec![&own.documents];
            let mut top_passages = TopDocuments::new(config.passages_per_concept);
            let mut top_sources = TopDocuments::new(config.sources_per_concept);
            let mut max_confidence = own.max_confidence;
            for uri in std::iter::once(&node.uri).chain(&below) {
                if let Some(tally) = tallies.get(uri) {
                    chunk_sets.push(&tally.chunks);
                    document_sets.push(&tally.documents);
                    max_confidence = max_confidence.max(tally.max_confidence);
                }
                if let Some(held) = passages.get(uri) {
                    top_passages.merge(held);
                }
                if let Some(held) = sources.get(uri) {
                    top_sources.merge(held);
                }
            }
            let rolled_documents = union_len(&document_sets);
            let chunks = union_len(&chunk_sets) as u64;
            let source_hits = top_sources.ranked();
            let sources_truncated = rolled_documents > source_hits.len();
            concepts.push(ConceptTheme {
                concept_uri: node.uri.clone(),
                chunk_count: chunks,
                document_count: u32::try_from(rolled_documents).unwrap_or(u32::MAX),
                own_chunk_count: own.chunks.len() as u64,
                own_document_count: u32::try_from(own.documents.len()).unwrap_or(u32::MAX),
                #[allow(clippy::cast_precision_loss)]
                share: if chunk_count == 0 {
                    0.0
                } else {
                    chunks as f32 / chunk_count as f32
                },
                max_confidence,
                passages: top_passages
                    .ranked()
                    .into_iter()
                    .map(|(_, _, passage)| passage)
                    .collect(),
                source_ids: source_hits
                    .into_iter()
                    .map(|(_, _, source)| source)
                    .collect(),
                sources_truncated,
            });
        }
        concepts.sort_by(|left, right| {
            right
                .chunk_count
                .cmp(&left.chunk_count)
                .then_with(|| left.concept_uri.cmp(&right.concept_uri))
        });
        let matched_chunks = matched.chunks.len() as u64;
        let (map_points, map_sampled) = self.concept_map(
            scope,
            &best_concept,
            matched_chunks,
            chunk_count,
            cancellation,
        )?;
        Ok(VocabularyThemes {
            vocabulary_id: vocabulary_id.to_owned(),
            index_revision,
            chunk_count,
            document_count: u32::try_from(documents.len()).unwrap_or(u32::MAX),
            matched_chunk_count: matched_chunks,
            matched_document_count: u32::try_from(matched.documents.len()).unwrap_or(u32::MAX),
            unmatched_chunk_count: chunk_count.saturating_sub(matched_chunks),
            labelled: catalog.vocabulary_is_labelled(
                &scope.tenant_id,
                &scope.library_id,
                vocabulary_id,
            )?,
            concepts,
            map_points,
            map_sampled,
            response_truncated: false,
            map_points_truncated: false,
        })
    }

    /// Projects a bounded sample of the scope's chunks: every n-th matched chunk (coloured by its
    /// strongest concept) and every m-th unmatched one (grey).
    fn concept_map(
        &self,
        scope: &CorpusScope,
        best_concept: &HashMap<String, (String, f32)>,
        matched_chunks: u64,
        chunk_count: u64,
        cancellation: &CancellationToken,
    ) -> Result<(Vec<ConceptMapPoint>, bool), CorpusThemeError> {
        let labelled_stride = matched_chunks.div_ceil(MAP_LABELLED_MAX).max(1);
        let background_stride = chunk_count
            .saturating_sub(matched_chunks)
            .div_ceil(MAP_BACKGROUND_MAX)
            .max(1);
        let (mut labelled_seen, mut background_seen, mut visited) = (0_u64, 0_u64, 0_u64);
        let mut failure = None;
        let mut vectors: Vec<Vec<f32>> = Vec::new();
        let mut points: Vec<(Option<String>, ThemePassage)> = Vec::new();
        self.catalog.visit_corpus_chunks(scope, |chunk| {
            visited += 1;
            if visited.is_multiple_of(1_024) && cancellation.is_cancelled() {
                failure = Some(CorpusThemeError::Cancelled);
                return false;
            }
            let concept = best_concept
                .get(&chunk.chunk_id)
                .map(|(uri, _)| uri.clone());
            let (seen, stride) = if concept.is_some() {
                (&mut labelled_seen, labelled_stride)
            } else {
                (&mut background_seen, background_stride)
            };
            let take = (*seen).is_multiple_of(stride);
            *seen += 1;
            if take {
                points.push((
                    concept,
                    ThemePassage {
                        chunk_id: chunk.chunk_id,
                        document_id: chunk.document_id,
                        source_id: chunk.source_id,
                        source_position: chunk.source_position,
                        section_path: chunk.section_path,
                        provenance: chunk.provenance,
                        excerpt: truncate_at_word(&excerpt_of(&chunk.text), MAP_PASSAGE_CHARS),
                        distance: 0.0,
                    },
                ));
                vectors.push(chunk.vector);
            }
            true
        })?;
        if let Some(error) = failure {
            return Err(error);
        }
        let coordinates = crate::corpus_projection::project_2d(
            &vectors.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        );
        let sampled = (points.len() as u64) < chunk_count;
        let map_points = points
            .into_iter()
            .zip(coordinates)
            .map(|((concept_uri, passage), (x, y))| ConceptMapPoint {
                x,
                y,
                concept_uri,
                passage,
            })
            .collect();
        Ok((map_points, sampled))
    }
}
