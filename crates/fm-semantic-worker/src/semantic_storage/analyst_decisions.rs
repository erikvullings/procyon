use std::collections::{BTreeSet, HashMap};

use rusqlite::Row;
use sha2::{Digest, Sha256};

use super::*;
use crate::corpus_theme_storage::CorpusScope;

/// Largest note retained with one analyst decision.
pub(crate) const MAX_ANALYST_NOTE_BYTES: usize = 1_024;
/// Most complete texts returned while applying confirmed/rejected examples.
pub(crate) const MAX_VERIFIED_ANALYST_TEXTS: usize = 512;

pub(crate) type AnalystDecisionMap = HashMap<(String, String, String), AnalystDecision>;

type AnalystDecisionRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    i64,
    Option<String>,
);

/// SHA-256 hexadecimal digest of the complete stored chunk content.
#[must_use]
pub fn chunk_hash(content: &str) -> String {
    Sha256::digest(content.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn validate_decision(scope: &CorpusScope, decision: &AnalystDecision) -> Result<(), StorageError> {
    if decision.tenant_id != scope.tenant_id || decision.library_id != scope.library_id {
        return Err(StorageError::InvalidAnalystDecision);
    }
    for (value, field) in [
        (decision.vocabulary_id.as_str(), "vocabulary_id"),
        (decision.concept_uri.as_str(), "concept_uri"),
        (decision.record_id.as_str(), "record_id"),
    ] {
        validate_identifier(value, field).map_err(|_| StorageError::InvalidAnalystDecision)?;
    }
    if !valid_hash(&decision.chunk_hash)
        || decision.at_ms < 0
        || decision
            .note
            .as_ref()
            .is_some_and(|note| note.len() > MAX_ANALYST_NOTE_BYTES || note.contains('\0'))
    {
        return Err(StorageError::InvalidAnalystDecision);
    }
    match decision.decision {
        AnalystDecisionKind::Reassign => {
            let Some(target) = decision.target_concept_uri.as_deref() else {
                return Err(StorageError::InvalidAnalystDecision);
            };
            validate_identifier(target, "target_concept_uri")
                .map_err(|_| StorageError::InvalidAnalystDecision)?;
            if target == decision.concept_uri {
                return Err(StorageError::InvalidAnalystDecision);
            }
        }
        AnalystDecisionKind::Confirm | AnalystDecisionKind::Reject => {
            if decision.target_concept_uri.is_some() {
                return Err(StorageError::InvalidAnalystDecision);
            }
        }
    }
    Ok(())
}

fn row_decision(row: &Row<'_>) -> rusqlite::Result<AnalystDecisionRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
    ))
}

fn decision_from_values(values: AnalystDecisionRow) -> Result<AnalystDecision, StorageError> {
    let (
        tenant_id,
        library_id,
        vocabulary_id,
        concept_uri,
        record_id,
        chunk_hash,
        decision,
        target_concept_uri,
        at_ms,
        note,
    ) = values;
    Ok(AnalystDecision {
        tenant_id,
        library_id,
        vocabulary_id,
        concept_uri,
        record_id,
        chunk_hash,
        decision: AnalystDecisionKind::from_str(&decision).ok_or(StorageError::CorruptCatalog)?,
        target_concept_uri,
        at_ms,
        note,
    })
}

pub(crate) fn load_decision_map(
    connection: &Connection,
    tenant_id: &str,
    library_id: &str,
    vocabulary_id: &str,
) -> Result<AnalystDecisionMap, StorageError> {
    let mut statement = connection.prepare(
        "SELECT tenant_id, library_id, vocabulary_id, concept_uri, record_id, chunk_hash,
                decision, target_concept_uri, at_ms, note
         FROM analyst_decisions
         WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3",
    )?;
    let rows = statement
        .query_map(params![tenant_id, library_id, vocabulary_id], row_decision)?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|values| {
            let decision = decision_from_values(values)?;
            Ok((
                (
                    decision.concept_uri.clone(),
                    decision.record_id.clone(),
                    decision.chunk_hash.clone(),
                ),
                decision,
            ))
        })
        .collect()
}

/// Applies one original annotation identity. Reject removes it; Reassign changes its concept;
/// Confirm passes it through with its decision attached.
pub(crate) fn overridden_concept(
    concept_uri: &str,
    record_id: &str,
    content: &str,
    decisions: &AnalystDecisionMap,
) -> Option<(String, Option<AnalystDecisionKind>)> {
    if decisions.is_empty() {
        return Some((concept_uri.to_owned(), None));
    }
    let hash = chunk_hash(content);
    let key = (concept_uri.to_owned(), record_id.to_owned(), hash);
    let Some(decision) = decisions.get(&key) else {
        return Some((concept_uri.to_owned(), None));
    };
    match decision.decision {
        AnalystDecisionKind::Confirm => {
            Some((concept_uri.to_owned(), Some(AnalystDecisionKind::Confirm)))
        }
        AnalystDecisionKind::Reject => None,
        AnalystDecisionKind::Reassign => Some((
            decision.target_concept_uri.clone()?,
            Some(AnalystDecisionKind::Reassign),
        )),
    }
}

pub(crate) fn overridden_folder_pairs(
    connection: &Connection,
    tenant_id: &str,
    library_id: Option<&str>,
    vocabulary_id: &str,
    selected_concepts: &[String],
) -> Result<Vec<(String, String, String)>, StorageError> {
    let mut statement = connection.prepare(
        "SELECT a.library_id, a.record_id, a.concept_uri, r.content
         FROM concept_annotations a
         JOIN concept_annotation_generations ag
           ON ag.tenant_id = a.tenant_id AND ag.library_id = a.library_id
          AND ag.vocabulary_id = a.vocabulary_id
          AND ag.generation = a.label_generation AND ag.state = 'complete'
         JOIN records r ON r.record_id = a.record_id
          AND r.tenant_id = a.tenant_id AND r.library_id = a.library_id
         WHERE a.tenant_id = ?1 AND a.vocabulary_id = ?2
           AND (?3 IS NULL OR a.library_id = ?3)",
    )?;
    let rows = statement
        .query_map(params![tenant_id, vocabulary_id, library_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    let selected = selected_concepts.iter().collect::<BTreeSet<_>>();
    let mut decisions = HashMap::<String, AnalystDecisionMap>::new();
    let mut pairs = BTreeSet::new();
    for (library, record_id, concept_uri, content) in rows {
        if !decisions.contains_key(&library) {
            decisions.insert(
                library.clone(),
                load_decision_map(connection, tenant_id, &library, vocabulary_id)?,
            );
        }
        let Some((overridden, _)) =
            overridden_concept(&concept_uri, &record_id, &content, &decisions[&library])
        else {
            continue;
        };
        if selected.contains(&overridden) {
            pairs.insert((record_id, concept_uri, overridden));
        }
    }
    Ok(pairs.into_iter().collect())
}

impl SemanticCatalog {
    /// Records or replaces one decision after re-authorizing its exact visible source chunk.
    /// The latest request always wins for the same `(vocabulary, concept, record, hash)` key.
    pub fn record_analyst_decision(
        &self,
        scope: &CorpusScope,
        decision: &AnalystDecision,
    ) -> Result<AnalystDecisionAck, StorageError> {
        scope.validate()?;
        validate_decision(scope, decision)?;
        let sources = serde_json::to_string(&scope.source_ids)?;
        let facet_sql = crate::facet_filter::facet_sql("r", &scope.facet_filters, 7)?;
        let connection = self.connection()?;
        let content = connection
            .query_row(
                &format!(
                    "SELECT r.content
                     FROM records r
                     JOIN generations g
                       ON g.tenant_id = r.tenant_id AND g.library_id = r.library_id
                      AND g.document_id = r.document_id AND g.generation = r.generation
                      AND g.state = 'complete'
                     JOIN occurrences o
                       ON o.occurrence_id = r.occurrence_id AND o.generation = r.generation
                     JOIN concept_annotations a
                       ON a.record_id = r.record_id AND a.tenant_id = r.tenant_id
                      AND a.library_id = r.library_id
                      AND a.vocabulary_id = ?5 AND a.concept_uri = ?6
                     JOIN concept_annotation_generations ag
                       ON ag.tenant_id = a.tenant_id AND ag.library_id = a.library_id
                      AND ag.vocabulary_id = a.vocabulary_id
                      AND ag.generation = a.label_generation AND ag.state = 'complete'
                     WHERE r.tenant_id = ?1 AND r.library_id = ?2 AND r.record_id = ?3
                       AND r.record_kind = 'chunk' AND r.generated = 0 AND o.available = 1
                       AND o.source_id IN (SELECT value FROM json_each(?4))
                       AND {}
                     LIMIT 1",
                    facet_sql.condition
                ),
                rusqlite::params_from_iter(
                    [
                        rusqlite::types::Value::Text(scope.tenant_id.clone()),
                        rusqlite::types::Value::Text(scope.library_id.clone()),
                        rusqlite::types::Value::Text(decision.record_id.clone()),
                        rusqlite::types::Value::Text(sources),
                        rusqlite::types::Value::Text(decision.vocabulary_id.clone()),
                        rusqlite::types::Value::Text(decision.concept_uri.clone()),
                    ]
                    .into_iter()
                    .chain(facet_sql.params),
                ),
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .ok_or(StorageError::AnalystDecisionSourceNotFound)?;
        if chunk_hash(&content) != decision.chunk_hash {
            return Err(StorageError::AnalystDecisionContentMismatch);
        }
        connection.execute(
            "INSERT INTO analyst_decisions
             (tenant_id, library_id, vocabulary_id, concept_uri, record_id, chunk_hash,
              decision, target_concept_uri, at_ms, note)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(
               tenant_id, library_id, vocabulary_id, concept_uri, record_id, chunk_hash
             ) DO UPDATE SET
               decision = excluded.decision,
               target_concept_uri = excluded.target_concept_uri,
               at_ms = excluded.at_ms,
               note = excluded.note",
            params![
                decision.tenant_id,
                decision.library_id,
                decision.vocabulary_id,
                decision.concept_uri,
                decision.record_id,
                decision.chunk_hash,
                decision.decision.as_str(),
                decision.target_concept_uri,
                decision.at_ms,
                decision.note
            ],
        )?;
        let count = connection.query_row(
            "SELECT COUNT(*) FROM analyst_decisions
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
               AND concept_uri = ?4",
            params![
                decision.tenant_id,
                decision.library_id,
                decision.vocabulary_id,
                decision.concept_uri
            ],
            |row| row.get::<_, i64>(0),
        )?;
        Ok(AnalystDecisionAck {
            decision: decision.clone(),
            decisions_for_concept: u64::try_from(count)
                .map_err(|_| StorageError::CorruptCatalog)?,
        })
    }

    /// Lists every stored decision for one original concept, in stable identity order.
    pub fn analyst_decisions_for(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
        concept_uri: &str,
    ) -> Result<Vec<AnalystDecision>, StorageError> {
        validate_identifier(tenant_id, "tenant_id")?;
        validate_identifier(library_id, "library_id")?;
        validate_identifier(vocabulary_id, "vocabulary_id")?;
        validate_identifier(concept_uri, "concept_uri")?;
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT tenant_id, library_id, vocabulary_id, concept_uri, record_id, chunk_hash,
                    decision, target_concept_uri, at_ms, note
             FROM analyst_decisions
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3 AND concept_uri = ?4
             ORDER BY record_id, chunk_hash",
        )?;
        statement
            .query_map(
                params![tenant_id, library_id, vocabulary_id, concept_uri],
                row_decision,
            )?
            .map(|row| decision_from_values(row?))
            .collect()
    }

    /// Returns bounded, scope-authorized full texts for Confirm/Reject decisions of one concept.
    /// Every returned hash is recomputed from the complete stored content before it is exposed.
    pub fn verified_analyst_texts(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        concept_uri: &str,
        limit: usize,
    ) -> Result<Vec<VerifiedAnalystText>, StorageError> {
        self.verified_analyst_texts_page(scope, vocabulary_id, concept_uri, 0, limit)
    }

    /// Returns one bounded page of verified texts, ordered by record and content hash.
    pub fn verified_analyst_texts_page(
        &self,
        scope: &CorpusScope,
        vocabulary_id: &str,
        concept_uri: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<VerifiedAnalystText>, StorageError> {
        scope.validate()?;
        validate_identifier(vocabulary_id, "vocabulary_id")?;
        validate_identifier(concept_uri, "concept_uri")?;
        if limit == 0 || limit > MAX_VERIFIED_ANALYST_TEXTS {
            return Err(StorageError::InvalidLimit);
        }
        let sources = serde_json::to_string(&scope.source_ids)?;
        let facet_sql = crate::facet_filter::facet_sql("r", &scope.facet_filters, 6)?;
        let connection = self.connection()?;
        let mut statement = connection.prepare(&format!(
            "SELECT d.record_id, d.chunk_hash, d.decision, r.content
             FROM analyst_decisions d
             JOIN records r ON r.record_id = d.record_id
              AND r.tenant_id = d.tenant_id AND r.library_id = d.library_id
             JOIN generations g
               ON g.tenant_id = r.tenant_id AND g.library_id = r.library_id
              AND g.document_id = r.document_id AND g.generation = r.generation
              AND g.state = 'complete'
             JOIN occurrences o
               ON o.occurrence_id = r.occurrence_id AND o.generation = r.generation
             WHERE d.tenant_id = ?1 AND d.library_id = ?2 AND d.vocabulary_id = ?3
               AND d.concept_uri = ?4 AND d.decision IN ('confirm', 'reject')
               AND r.record_kind = 'chunk' AND r.generated = 0 AND o.available = 1
               AND o.source_id IN (SELECT value FROM json_each(?5))
               AND {}
             ORDER BY d.record_id, d.chunk_hash",
            facet_sql.condition
        ))?;
        let mut params = vec![
            rusqlite::types::Value::Text(scope.tenant_id.clone()),
            rusqlite::types::Value::Text(scope.library_id.clone()),
            rusqlite::types::Value::Text(vocabulary_id.to_owned()),
            rusqlite::types::Value::Text(concept_uri.to_owned()),
            rusqlite::types::Value::Text(sources),
        ];
        params.extend(facet_sql.params);
        let mut rows = statement.query(rusqlite::params_from_iter(params))?;
        let mut verified = Vec::with_capacity(limit);
        let mut seen = 0_usize;
        while let Some(row) = rows.next()? {
            let hash = row.get::<_, String>(1)?;
            let kind = row.get::<_, String>(2)?;
            let content = row.get::<_, String>(3)?;
            if chunk_hash(&content) != hash {
                continue;
            }
            let Some(decision) = AnalystDecisionKind::from_str(&kind) else {
                continue;
            };
            if !matches!(
                decision,
                AnalystDecisionKind::Confirm | AnalystDecisionKind::Reject
            ) {
                continue;
            }
            if seen < offset {
                seen = seen.saturating_add(1);
                continue;
            }
            seen = seen.saturating_add(1);
            verified.push(VerifiedAnalystText {
                chunk_hash: hash,
                content,
                decision,
            });
            if verified.len() == limit {
                break;
            }
        }
        Ok(verified)
    }
}
