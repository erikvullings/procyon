//! What the index holds about one passage, for a case file to keep (task 0484).

use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use crate::concept_records::RecordFacetValue;
use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::{CorpusThemeError, CorpusThemeService};
use crate::semantic_storage::analyst_decisions::{
    chunk_hash, load_decision_map, overridden_concept,
};
use crate::semantic_storage::{AnalystDecisionKind, SemanticCatalog, StorageError};

/// Most characters of a passage that are returned.
const MAX_CONTENT_CHARS: usize = 8_192;

/// An indexed passage of an authorized source.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChunkEvidence {
    /// Stored text, bounded.
    pub content: String,
    /// Serialized source provenance.
    pub provenance: String,
    /// SHA-256 of the complete stored text.
    pub chunk_hash: String,
    /// Typed facets of its record.
    pub facets: Vec<RecordFacetValue>,
    /// Confidence of the asked-for concept's annotation.
    pub confidence: Option<f32>,
    /// Concept the passage counts under, after any reassignment.
    pub concept_uri: Option<String>,
    /// Analyst decision about the asked-for concept.
    pub decision: Option<AnalystDecisionKind>,
}

impl CorpusThemeService {
    /// The passage with this identity, when it is current and inside the scope. `concept` is a
    /// vocabulary and the concept the passage was annotated with.
    ///
    /// # Errors
    /// Returns a typed validation or storage error.
    pub fn chunk_evidence(
        &self,
        scope: &CorpusScope,
        chunk_id: &str,
        concept: Option<(&str, &str)>,
    ) -> Result<Option<ChunkEvidence>, CorpusThemeError> {
        scope.validate()?;
        Ok(self.catalog.chunk_evidence(scope, chunk_id, concept)?)
    }
}

impl SemanticCatalog {
    fn chunk_evidence(
        &self,
        scope: &CorpusScope,
        chunk_id: &str,
        concept: Option<(&str, &str)>,
    ) -> Result<Option<ChunkEvidence>, StorageError> {
        let sources = serde_json::to_string(&scope.source_ids)?;
        let found = self
            .connection()?
            .query_row(
                "SELECT r.content, r.provenance
                 FROM records r
                 JOIN generations g
                   ON g.tenant_id = r.tenant_id AND g.library_id = r.library_id
                  AND g.document_id = r.document_id AND g.generation = r.generation
                  AND g.state = 'complete'
                 JOIN occurrences o
                   ON o.occurrence_id = r.occurrence_id AND o.generation = r.generation
                 WHERE r.tenant_id = ?1 AND r.library_id = ?2 AND r.record_id = ?3
                   AND r.record_kind = 'chunk' AND r.generated = 0 AND o.available = 1
                   AND o.source_id IN (SELECT value FROM json_each(?4))",
                params![scope.tenant_id, scope.library_id, chunk_id, sources],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        let Some((content, provenance)) = found else {
            return Ok(None);
        };
        let mut evidence = ChunkEvidence {
            chunk_hash: chunk_hash(&content),
            facets: self.record_facet_values(chunk_id)?,
            provenance,
            content: content.chars().take(MAX_CONTENT_CHARS).collect(),
            ..ChunkEvidence::default()
        };
        if let Some((vocabulary_id, concept_uri)) = concept {
            let connection = self.connection()?;
            evidence.confidence = connection
                .query_row(
                    "SELECT a.confidence
                     FROM concept_annotations a
                     JOIN concept_annotation_generations ag
                       ON ag.tenant_id = a.tenant_id AND ag.library_id = a.library_id
                      AND ag.vocabulary_id = a.vocabulary_id
                      AND ag.generation = a.label_generation AND ag.state = 'complete'
                     WHERE a.tenant_id = ?1 AND a.library_id = ?2 AND a.vocabulary_id = ?3
                       AND a.record_id = ?4 AND a.concept_uri = ?5",
                    params![
                        scope.tenant_id,
                        scope.library_id,
                        vocabulary_id,
                        chunk_id,
                        concept_uri
                    ],
                    |row| row.get::<_, f64>(0),
                )
                .optional()?
                .map(|confidence| {
                    #[allow(clippy::cast_possible_truncation)]
                    let confidence = confidence as f32;
                    confidence
                });
            let decisions = load_decision_map(
                &connection,
                &scope.tenant_id,
                &scope.library_id,
                vocabulary_id,
            )?;
            match overridden_concept(concept_uri, chunk_id, &content, &decisions) {
                Some((effective, decision)) => {
                    evidence.concept_uri = Some(effective);
                    evidence.decision = decision;
                }
                None => {
                    evidence.concept_uri = Some(concept_uri.to_owned());
                    evidence.decision = Some(AnalystDecisionKind::Reject);
                }
            }
        }
        Ok(Some(evidence))
    }
}
