//! What the published labelling of a vocabulary was computed from (task 0485).
//!
//! The memo outlives the worker, so an unchanged index is not labelled again after a restart, and
//! keeps each labelled text's matches under its content hash, so only new or changed text is
//! compared with the concepts. Chunk identities change when a document is indexed again; content
//! hashes do not.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::{OptionalExtension, params};

use super::*;

/// The inputs of the published labelling of one vocabulary.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LabellingRecord {
    /// Host digest of the concept texts.
    pub request_digest: String,
    /// Digest of the lexical labels and matching configuration.
    pub matching_digest: String,
    /// Score each concept needs, from the background of the last full pass.
    pub thresholds: BTreeMap<String, f32>,
    /// Distinct texts labelled by the last full pass.
    pub full_pass_texts: u64,
    /// Distinct texts labelled incrementally since.
    pub added_texts: u64,
}

/// One publication's changes to the memo.
pub(crate) struct LabellingUpdate<'a> {
    pub record: &'a LabellingRecord,
    /// Forget everything remembered for other concept texts or configurations.
    pub reset: bool,
    /// Newly compared texts: content hash and their matches.
    pub matches: &'a HashMap<String, Vec<ConceptAnnotation>>,
    pub scope_key: &'a str,
    pub source_ids: &'a [String],
    pub documents_revision: &'a str,
}

impl SemanticCatalog {
    pub(crate) fn labelling_record(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
    ) -> Result<Option<LabellingRecord>, StorageError> {
        let row = self
            .connection()?
            .query_row(
                "SELECT request_digest, matching_digest, thresholds_json, full_pass_texts,
                        added_texts
                 FROM concept_labelling_memos
                 WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3",
                params![tenant_id, library_id, vocabulary_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                },
            )
            .optional()?;
        row.map(
            |(request_digest, matching_digest, thresholds, full, added)| {
                Ok(LabellingRecord {
                    request_digest,
                    matching_digest,
                    thresholds: serde_json::from_str(&thresholds)?,
                    full_pass_texts: u64::try_from(full)
                        .map_err(|_| StorageError::CorruptCatalog)?,
                    added_texts: u64::try_from(added).map_err(|_| StorageError::CorruptCatalog)?,
                })
            },
        )
        .transpose()
    }

    /// Matches of every remembered text, by content hash.
    pub(crate) fn labelled_texts(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
    ) -> Result<HashMap<String, Vec<ConceptAnnotation>>, StorageError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT chunk_hash, matches_json FROM concept_labelled_texts
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3",
        )?;
        let rows = statement.query_map(params![tenant_id, library_id, vocabulary_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut texts = HashMap::new();
        for row in rows {
            let (hash, matches) = row?;
            texts.insert(hash, serde_json::from_str(&matches)?);
        }
        Ok(texts)
    }

    /// The documents revision last labelled for one scope.
    pub(crate) fn labelled_scope_revision(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
        scope_key: &str,
    ) -> Result<Option<String>, StorageError> {
        Ok(self
            .connection()?
            .query_row(
                "SELECT documents_revision FROM concept_labelled_scopes
                 WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
                   AND scope_key = ?4",
                params![tenant_id, library_id, vocabulary_id, scope_key],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Every source of every scope labelled so far.
    pub(crate) fn labelled_sources(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
    ) -> Result<BTreeSet<String>, StorageError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT sources_json FROM concept_labelled_scopes
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3",
        )?;
        let rows = statement.query_map(params![tenant_id, library_id, vocabulary_id], |row| {
            row.get::<_, String>(0)
        })?;
        let mut sources = BTreeSet::new();
        for row in rows {
            sources.extend(serde_json::from_str::<Vec<String>>(&row?)?);
        }
        Ok(sources)
    }

    pub(crate) fn forget_labelling_record(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
    ) -> Result<(), StorageError> {
        self.connection()?.execute(
            "DELETE FROM concept_labelling_memos
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3",
            params![tenant_id, library_id, vocabulary_id],
        )?;
        Ok(())
    }

    pub(crate) fn remember_labelling(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
        update: &LabellingUpdate<'_>,
    ) -> Result<(), StorageError> {
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        // Texts no scope shows any more are dropped here too: a full pass compares all again.
        if update.reset {
            transaction.execute(
                "DELETE FROM concept_labelled_texts
                 WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3",
                params![tenant_id, library_id, vocabulary_id],
            )?;
        }
        let record = update.record;
        transaction.execute(
            "INSERT OR REPLACE INTO concept_labelling_memos
             (tenant_id, library_id, vocabulary_id, request_digest, matching_digest,
              thresholds_json, full_pass_texts, added_texts)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                tenant_id,
                library_id,
                vocabulary_id,
                record.request_digest,
                record.matching_digest,
                serde_json::to_string(&record.thresholds)?,
                i64_generation(record.full_pass_texts)?,
                i64_generation(record.added_texts)?,
            ],
        )?;
        {
            let mut insert = transaction.prepare(
                "INSERT OR REPLACE INTO concept_labelled_texts
                 (tenant_id, library_id, vocabulary_id, chunk_hash, matches_json)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (hash, matches) in update.matches {
                insert.execute(params![
                    tenant_id,
                    library_id,
                    vocabulary_id,
                    hash,
                    serde_json::to_string(matches)?
                ])?;
            }
        }
        transaction.execute(
            "INSERT OR REPLACE INTO concept_labelled_scopes
             (tenant_id, library_id, vocabulary_id, scope_key, documents_revision, sources_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                tenant_id,
                library_id,
                vocabulary_id,
                update.scope_key,
                update.documents_revision,
                serde_json::to_string(update.source_ids)?
            ],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// The published annotations of records that are still visible, exactly as stored: analyst
    /// decisions are not applied.
    pub(crate) fn published_annotations(
        &self,
        tenant_id: &str,
        library_id: &str,
        vocabulary_id: &str,
    ) -> Result<Vec<ConceptAnnotation>, StorageError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT a.record_id, a.concept_uri, a.confidence, a.supporting_chunk_ids_json,
                    a.evidence_kind, a.best_label_text, a.score, a.threshold
             FROM concept_annotations a
             JOIN concept_annotation_generations cg
               ON cg.tenant_id = a.tenant_id AND cg.library_id = a.library_id
              AND cg.vocabulary_id = a.vocabulary_id AND cg.generation = a.label_generation
              AND cg.state = 'complete'
             JOIN records r
               ON r.record_id = a.record_id AND r.tenant_id = a.tenant_id
              AND r.library_id = a.library_id
             JOIN generations g
               ON g.tenant_id = r.tenant_id AND g.library_id = r.library_id
              AND g.document_id = r.document_id AND g.generation = r.generation
              AND g.state = 'complete'
             WHERE a.tenant_id = ?1 AND a.library_id = ?2 AND a.vocabulary_id = ?3
             ORDER BY a.record_id, a.concept_uri",
        )?;
        let rows = statement.query_map(params![tenant_id, library_id, vocabulary_id], |row| {
            Ok((
                (row.get(0)?, row.get(1)?, row.get(2)?),
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                (row.get(5)?, row.get(6)?, row.get(7)?),
            ))
        })?;
        rows.map(|row| {
            let (
                (record_id, concept_uri, confidence),
                supporting,
                kind,
                (best_label_text, score, threshold),
            ) = row?;
            Ok(ConceptAnnotation {
                record_id,
                concept_uri,
                confidence,
                supporting_chunk_ids: serde_json::from_str(&supporting)?,
                evidence_kind: serde_json::from_value(serde_json::Value::String(kind))?,
                best_label_text,
                score,
                threshold,
            })
        })
        .collect()
    }
}
