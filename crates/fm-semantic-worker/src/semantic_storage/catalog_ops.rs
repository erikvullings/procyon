use std::collections::BTreeMap;

use super::*;

impl SemanticCatalog {
    /// Lists occurrence identities that start with `prefix`, in order.
    ///
    /// # Errors
    ///
    /// Returns a typed validation or database error.
    pub fn occurrence_ids_with_prefix(&self, prefix: &str) -> Result<Vec<String>, StorageError> {
        validate_identifier(prefix, "occurrence_id")?;
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT DISTINCT occurrence_id FROM occurrences
             WHERE substr(occurrence_id, 1, length(?1)) = ?1
             ORDER BY occurrence_id",
        )?;
        let ids = statement
            .query_map([prefix], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Deletes one source occurrence and releases its cached-vector references.
    ///
    /// The returned record IDs let the ingestion coordinator remove matching
    /// Zvec rows idempotently. Catalog deletion is authoritative, so those
    /// derived rows stop producing evidence before cleanup finishes.
    ///
    /// # Errors
    ///
    /// Returns a typed validation or database error.
    pub fn delete_occurrence(
        &self,
        occurrence_id: &str,
    ) -> Result<DeletedOccurrence, StorageError> {
        validate_identifier(occurrence_id, "occurrence_id")?;
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let mut statement = transaction
            .prepare("SELECT record_id, cache_key FROM records WHERE occurrence_id = ?1")?;
        let records = statement
            .query_map([occurrence_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        for (record_id, cache_key) in &records {
            transaction.execute("DELETE FROM records WHERE record_id = ?1", [record_id])?;
            transaction.execute(
                "UPDATE vectors SET reference_count = reference_count - 1
                 WHERE cache_key = ?1",
                [cache_key],
            )?;
            transaction.execute(
                "DELETE FROM vectors WHERE cache_key = ?1 AND reference_count <= 0",
                [cache_key],
            )?;
        }
        let owners = {
            let mut statement = transaction.prepare(
                "SELECT DISTINCT tenant_id, library_id FROM occurrences
                 WHERE occurrence_id = ?1",
            )?;
            statement
                .query_map([occurrence_id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        transaction.execute(
            "DELETE FROM occurrences WHERE occurrence_id = ?1",
            [occurrence_id],
        )?;
        crate::corpus_theme_storage::discard_derived_theme_state(&transaction, &owners)?;
        transaction.commit()?;
        Ok(DeletedOccurrence {
            record_ids: records
                .into_iter()
                .map(|(record_id, _)| record_id)
                .collect(),
        })
    }

    /// Removes evidence from disabled Gemma modalities and journals derived
    /// Zvec deletions. Repeating this after interruption is safe: rows already
    /// removed from the catalog cannot be queried, and pending Zvec IDs remain
    /// until their deletion succeeds.
    pub fn revoke_gemma_media(
        &self,
        images: bool,
        audio: bool,
        video: bool,
    ) -> Result<Vec<String>, StorageError> {
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        transaction.execute_batch(
            "CREATE TABLE IF NOT EXISTS media_cleanup_pending (record_id TEXT PRIMARY KEY)",
        )?;
        let ids = {
            let mut statement = transaction.prepare(
                "SELECT r.record_id, r.cache_key FROM records r
                 JOIN occurrences o ON o.occurrence_id = r.occurrence_id
                   AND o.generation = r.generation
                 WHERE ((?1 = 0 AND o.media_type IN ('image/jpeg','image/png','image/webp'))
                    OR (?2 = 0 AND o.media_type IN
                        ('audio/wav','audio/x-wav','audio/mpeg','audio/flac',
                         'audio/aac','audio/mp4'))
                    OR (?3 = 0 AND o.media_type IN ('video/mp4','video/quicktime'))
                    OR (?1 = 0 AND o.media_type = 'application/pdf'
                        AND r.record_kind = 'pdf_image'))",
            )?;
            statement
                .query_map(
                    (i64::from(images), i64::from(audio), i64::from(video)),
                    |row| Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?)),
                )?
                .collect::<Result<Vec<_>, _>>()?
        };
        for (record_id, cache_key) in &ids {
            transaction.execute(
                "INSERT OR IGNORE INTO media_cleanup_pending (record_id) VALUES (?1)",
                [record_id],
            )?;
            transaction.execute("DELETE FROM records WHERE record_id = ?1", [record_id])?;
            transaction.execute(
                "UPDATE vectors SET reference_count = reference_count - 1 WHERE cache_key = ?1",
                [cache_key],
            )?;
            transaction.execute(
                "DELETE FROM vectors WHERE cache_key = ?1 AND reference_count <= 0",
                [cache_key],
            )?;
        }
        transaction.commit()?;
        let mut statement = connection.prepare("SELECT record_id FROM media_cleanup_pending")?;
        let pending = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(pending)
    }

    /// Clears successfully reclaimed derived record IDs after Zvec deletion.
    pub fn finish_gemma_media_cleanup(&self, ids: &[String]) -> Result<(), StorageError> {
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        for id in ids {
            transaction.execute(
                "DELETE FROM media_cleanup_pending WHERE record_id = ?1",
                [id],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Persists one ingestion/reconciliation job state.
    ///
    /// # Errors
    ///
    /// Returns a typed validation or database error.
    pub fn upsert_job(
        &self,
        job_id: &str,
        stage: &str,
        attempts: u32,
        detail: Option<&str>,
    ) -> Result<(), StorageError> {
        self.upsert_job_progress(job_id, stage, attempts, detail, 0, 1)
    }

    /// Persists a job's completed work units with its lifecycle state.
    ///
    /// # Errors
    ///
    /// Returns a typed validation or database error.
    pub fn upsert_job_progress(
        &self,
        job_id: &str,
        stage: &str,
        attempts: u32,
        detail: Option<&str>,
        completed: u64,
        total: u64,
    ) -> Result<(), StorageError> {
        validate_identifier(job_id, "job_id")?;
        if stage.is_empty() {
            return Err(StorageError::InvalidIdentifier("stage"));
        }
        let completed = i64::try_from(completed).map_err(|_| StorageError::CorruptCatalog)?;
        let total = i64::try_from(total).map_err(|_| StorageError::CorruptCatalog)?;
        self.connection()?.execute(
            "INSERT INTO jobs (job_id, stage, attempts, detail, completed, total)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(job_id) DO UPDATE SET
               stage = excluded.stage,
               attempts = excluded.attempts,
               detail = excluded.detail,
               completed = excluded.completed,
               total = excluded.total",
            params![job_id, stage, i64::from(attempts), detail, completed, total],
        )?;
        Ok(())
    }

    /// Replaces the structured invalid-facet counts for one completed job.
    pub fn replace_job_facet_errors(
        &self,
        job_id: &str,
        counts: &BTreeMap<String, u64>,
    ) -> Result<(), StorageError> {
        validate_identifier(job_id, "job_id")?;
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        transaction.execute("DELETE FROM job_facet_errors WHERE job_id = ?1", [job_id])?;
        for (key, count) in counts {
            validate_identifier(key, "facet key")?;
            let count = i64::try_from(*count).map_err(|_| StorageError::CorruptCatalog)?;
            transaction.execute(
                "INSERT INTO job_facet_errors (job_id, key, count) VALUES (?1, ?2, ?3)",
                params![job_id, key, count],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Replaces the invalid-facet counts for one generation and ingest signature.
    pub fn replace_generation_facet_errors(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
        generation: u64,
        signature: &str,
        counts: &BTreeMap<String, u64>,
    ) -> Result<(), StorageError> {
        validate_identifier(tenant_id, "tenant_id")?;
        validate_identifier(library_id, "library_id")?;
        validate_identifier(document_id, "document_id")?;
        validate_identifier(signature, "ingest_signature")?;
        let generation = i64_generation(generation)?;
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        transaction.execute(
            "DELETE FROM generation_facet_errors
             WHERE tenant_id = ?1 AND library_id = ?2 AND document_id = ?3
               AND generation = ?4 AND ingest_signature = ?5",
            params![tenant_id, library_id, document_id, generation, signature],
        )?;
        for (key, count) in counts {
            validate_identifier(key, "facet key")?;
            let count = i64::try_from(*count).map_err(|_| StorageError::CorruptCatalog)?;
            transaction.execute(
                "INSERT INTO generation_facet_errors (
                   tenant_id, library_id, document_id, generation, ingest_signature, key, count
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    tenant_id,
                    library_id,
                    document_id,
                    generation,
                    signature,
                    key,
                    count
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Reads invalid-facet counts for one job in deterministic key order.
    pub fn job_facet_errors(&self, job_id: &str) -> Result<Vec<(String, u64)>, StorageError> {
        validate_identifier(job_id, "job_id")?;
        let connection = self.connection()?;
        let mut statement = connection
            .prepare("SELECT key, count FROM job_facet_errors WHERE job_id = ?1 ORDER BY key")?;
        let rows = statement
            .query_map([job_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(key, count)| {
                Ok((
                    key,
                    u64::try_from(count).map_err(|_| StorageError::CorruptCatalog)?,
                ))
            })
            .collect()
    }

    /// Reads invalid-facet counts for the exact generation and ingest signature being reused.
    pub fn generation_facet_errors(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
        generation: u64,
        signature: &str,
    ) -> Result<Vec<(String, u64)>, StorageError> {
        validate_identifier(tenant_id, "tenant_id")?;
        validate_identifier(library_id, "library_id")?;
        validate_identifier(document_id, "document_id")?;
        validate_identifier(signature, "ingest_signature")?;
        let generation = i64_generation(generation)?;
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT key, count FROM generation_facet_errors
             WHERE tenant_id = ?1 AND library_id = ?2 AND document_id = ?3
               AND generation = ?4 AND ingest_signature = ?5
             ORDER BY key",
        )?;
        let rows = statement
            .query_map(
                params![tenant_id, library_id, document_id, generation, signature],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(key, count)| {
                Ok((
                    key,
                    u64::try_from(count).map_err(|_| StorageError::CorruptCatalog)?,
                ))
            })
            .collect()
    }

    /// Registers the stable scope and document identity of a durable job.
    ///
    /// # Errors
    ///
    /// Returns a typed validation or database error.
    pub fn register_job(
        &self,
        job_id: &str,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
    ) -> Result<(), StorageError> {
        validate_identifier(job_id, "job_id")?;
        validate_identifier(tenant_id, "tenant_id")?;
        validate_identifier(library_id, "library_id")?;
        validate_identifier(document_id, "document_id")?;
        self.connection()?.execute(
            "INSERT INTO jobs (
               job_id, tenant_id, library_id, document_id, stage, attempts, detail
             ) VALUES (?1, ?2, ?3, ?4, 'discovered', 0, NULL)
             ON CONFLICT(job_id) DO NOTHING",
            params![job_id, tenant_id, library_id, document_id],
        )?;
        Ok(())
    }

    /// Reads one persisted ingestion/reconciliation job.
    ///
    /// # Errors
    ///
    /// Returns a typed validation or database error.
    pub fn job(&self, job_id: &str) -> Result<Option<StoredJob>, StorageError> {
        validate_identifier(job_id, "job_id")?;
        self.connection()?
            .query_row(
                "SELECT tenant_id, library_id, document_id, stage, attempts, detail, completed, total
                 FROM jobs WHERE job_id = ?1",
                [job_id],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, i64>(7)?,
                    ))
                },
            )
            .optional()?
            .map(
                |(tenant_id, library_id, document_id, stage, attempts, detail, completed, total)| {
                    Ok(StoredJob {
                        job_id: job_id.to_owned(),
                        tenant_id,
                        library_id,
                        document_id,
                        stage,
                        attempts: u32::try_from(attempts)
                            .map_err(|_| StorageError::CorruptCatalog)?,
                        detail,
                        completed: u64::try_from(completed)
                            .map_err(|_| StorageError::CorruptCatalog)?,
                        total: u64::try_from(total).map_err(|_| StorageError::CorruptCatalog)?,
                    })
                },
            )
            .transpose()
    }
}
