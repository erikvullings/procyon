//! Concept vector sets too large for one labelling message, kept by the worker (task 0483).
//!
//! The host uploads a set in parts under the digest of what it was derived from, and then labels
//! with a request that carries only that digest. One set is kept per vocabulary, for the embedding
//! model that produced it.

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::corpus_theme_storage::CorpusScope;
use crate::corpus_themes::{CorpusThemeError, CorpusThemeService};
use crate::semantic_storage::{SemanticCatalog, StorageError};
use crate::vocabulary_labelling::{ConceptLexicalLabel, ConceptVector};

/// Most parts one set may be uploaded in.
pub const MAX_VECTOR_SET_PARTS: u32 = 4_096;

/// One uploaded part, and the whole set once joined.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConceptVectorSet {
    /// Vectors of the concept texts.
    pub concepts: Vec<ConceptVector>,
    /// Labels matched lexically.
    pub lexical_labels: Vec<ConceptLexicalLabel>,
}

/// Which stored set a call is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorSetKey {
    /// Vocabulary the vectors belong to.
    pub vocabulary_id: String,
    /// Host digest of everything the vectors were derived from.
    pub digest: String,
}

impl CorpusThemeService {
    /// Whether every part of the set is here, for the active embedding model.
    ///
    /// # Errors
    /// Returns a typed validation or storage error.
    pub fn has_concept_vectors(
        &self,
        scope: &CorpusScope,
        key: &VectorSetKey,
    ) -> Result<bool, CorpusThemeError> {
        scope.validate()?;
        Ok(self
            .catalog
            .concept_vectors_complete(scope, key, &self.model_key()?)?)
    }

    /// Stores one part; part 0 replaces whatever the vocabulary had.
    ///
    /// # Errors
    /// Returns a typed validation or storage error.
    pub fn store_concept_vectors(
        &self,
        scope: &CorpusScope,
        key: &VectorSetKey,
        part: u32,
        parts: u32,
        set: &ConceptVectorSet,
    ) -> Result<(), CorpusThemeError> {
        scope.validate()?;
        if part >= parts || parts > MAX_VECTOR_SET_PARTS || key.digest.is_empty() {
            return Err(CorpusThemeError::InvalidConfiguration);
        }
        Ok(self.catalog.store_concept_vector_part(
            scope,
            key,
            &self.model_key()?,
            part,
            parts,
            set,
        )?)
    }

    /// The complete stored set.
    pub(crate) fn stored_concept_vectors(
        &self,
        scope: &CorpusScope,
        key: &VectorSetKey,
    ) -> Result<ConceptVectorSet, CorpusThemeError> {
        let payloads = self
            .catalog
            .concept_vector_parts(scope, key, &self.model_key()?)?
            .ok_or(CorpusThemeError::InvalidConfiguration)?;
        let mut set = ConceptVectorSet::default();
        for payload in payloads {
            let part: ConceptVectorSet =
                serde_json::from_str(&payload).map_err(StorageError::from)?;
            set.concepts.extend(part.concepts);
            set.lexical_labels.extend(part.lexical_labels);
        }
        Ok(set)
    }

    fn model_key(&self) -> Result<String, CorpusThemeError> {
        Ok(serde_json::to_string(self.identity()).map_err(StorageError::from)?)
    }
}

impl SemanticCatalog {
    fn concept_vectors_complete(
        &self,
        scope: &CorpusScope,
        key: &VectorSetKey,
        model: &str,
    ) -> Result<bool, StorageError> {
        let (stored, parts) = self.connection()?.query_row(
            "SELECT COUNT(*), MAX(parts) FROM concept_vector_parts
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
               AND digest = ?4 AND model = ?5",
            params![
                scope.tenant_id,
                scope.library_id,
                key.vocabulary_id,
                key.digest,
                model
            ],
            |row| Ok((row.get::<_, u32>(0)?, row.get::<_, Option<u32>>(1)?)),
        )?;
        Ok(parts == Some(stored))
    }

    fn concept_vector_parts(
        &self,
        scope: &CorpusScope,
        key: &VectorSetKey,
        model: &str,
    ) -> Result<Option<Vec<String>>, StorageError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT parts, payload_json FROM concept_vector_parts
             WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3
               AND digest = ?4 AND model = ?5
             ORDER BY part",
        )?;
        let rows = statement
            .query_map(
                params![
                    scope.tenant_id,
                    scope.library_id,
                    key.vocabulary_id,
                    key.digest,
                    model
                ],
                |row| Ok((row.get::<_, u32>(0)?, row.get::<_, String>(1)?)),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let complete = rows
            .first()
            .is_some_and(|(parts, _)| rows.len() == *parts as usize);
        Ok(complete.then(|| rows.into_iter().map(|(_, payload)| payload).collect()))
    }

    fn store_concept_vector_part(
        &self,
        scope: &CorpusScope,
        key: &VectorSetKey,
        model: &str,
        part: u32,
        parts: u32,
        set: &ConceptVectorSet,
    ) -> Result<(), StorageError> {
        let payload = serde_json::to_string(set)?;
        let connection = self.connection()?;
        if part == 0 {
            connection.execute(
                "DELETE FROM concept_vector_parts
                 WHERE tenant_id = ?1 AND library_id = ?2 AND vocabulary_id = ?3",
                params![scope.tenant_id, scope.library_id, key.vocabulary_id],
            )?;
        }
        connection.execute(
            "INSERT OR REPLACE INTO concept_vector_parts
               (tenant_id, library_id, vocabulary_id, digest, model, part, parts, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                scope.tenant_id,
                scope.library_id,
                key.vocabulary_id,
                key.digest,
                model,
                part,
                parts,
                payload
            ],
        )?;
        Ok(())
    }
}
