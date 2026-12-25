use rusqlite::functions::FunctionFlags;

use super::*;

impl SemanticCatalog {
    /// Remembers the signature of everything that shaped a published generation.
    ///
    /// # Errors
    ///
    /// Returns a typed database error.
    pub fn record_ingest_signature(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
        generation: u64,
        signature: &str,
    ) -> Result<(), StorageError> {
        self.record_signature(
            "ingest_signature",
            tenant_id,
            library_id,
            document_id,
            generation,
            signature,
        )
    }

    /// Remembers the signature computed from a file's size and modification time.
    ///
    /// # Errors
    ///
    /// Returns a typed database error.
    pub fn record_stat_signature(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
        generation: u64,
        signature: &str,
    ) -> Result<(), StorageError> {
        self.record_signature(
            "stat_signature",
            tenant_id,
            library_id,
            document_id,
            generation,
            signature,
        )
    }

    pub(crate) fn record_signature(
        &self,
        column: &'static str,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
        generation: u64,
        signature: &str,
    ) -> Result<(), StorageError> {
        self.connection()?.execute(
            &format!(
                "UPDATE generations SET {column} = ?5
                 WHERE tenant_id = ?1 AND library_id = ?2 AND document_id = ?3
                   AND generation = ?4 AND state = 'complete'"
            ),
            params![
                tenant_id,
                library_id,
                document_id,
                i64_generation(generation)?,
                signature
            ],
        )?;
        Ok(())
    }

    /// The complete generation of a document that was published with exactly `signature`,
    /// with its record count: such a document needs no new ingestion. Signatures are only
    /// recorded for generations that need no retry.
    ///
    /// # Errors
    ///
    /// Returns a typed database or persisted-data error.
    pub fn generation_with_signature(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
        occurrence_id: &str,
        signature: &str,
    ) -> Result<Option<(u64, usize)>, StorageError> {
        self.generation_with(
            "ingest_signature",
            tenant_id,
            library_id,
            document_id,
            occurrence_id,
            signature,
        )
    }

    /// Like [`Self::generation_with_signature`], for the signature computed from a file's size
    /// and modification time.
    ///
    /// # Errors
    ///
    /// Returns a typed database or persisted-data error.
    pub fn generation_with_stat_signature(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
        occurrence_id: &str,
        signature: &str,
    ) -> Result<Option<(u64, usize)>, StorageError> {
        self.generation_with(
            "stat_signature",
            tenant_id,
            library_id,
            document_id,
            occurrence_id,
            signature,
        )
    }

    pub(crate) fn generation_with(
        &self,
        column: &'static str,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
        occurrence_id: &str,
        signature: &str,
    ) -> Result<Option<(u64, usize)>, StorageError> {
        let connection = self.connection()?;
        let generation = connection
            .query_row(
                &format!(
                    "SELECT g.generation FROM generations g
                     JOIN occurrences o
                       ON o.document_id = g.document_id AND o.generation = g.generation
                     WHERE g.tenant_id = ?1 AND g.library_id = ?2 AND g.document_id = ?3
                       AND g.state = 'complete' AND g.{column} = ?5 AND o.occurrence_id = ?4"
                ),
                params![tenant_id, library_id, document_id, occurrence_id, signature],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        let Some(generation) = generation else {
            return Ok(None);
        };
        let records = connection.query_row(
            "SELECT COUNT(*) FROM records
             WHERE tenant_id = ?1 AND library_id = ?2 AND document_id = ?3 AND generation = ?4",
            params![tenant_id, library_id, document_id, generation],
            |row| row.get::<_, i64>(0),
        )?;
        Ok(Some((
            u64::try_from(generation).map_err(|_| StorageError::CorruptCatalog)?,
            usize::try_from(records).map_err(|_| StorageError::CorruptCatalog)?,
        )))
    }

    /// Returns the next generation for one logical document.
    ///
    /// # Errors
    ///
    /// Returns a typed database or persisted-data error.
    pub fn next_generation(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
    ) -> Result<u64, StorageError> {
        let maximum = self.connection()?.query_row(
            "SELECT COALESCE(MAX(generation), 0) FROM generations
             WHERE tenant_id = ?1 AND library_id = ?2 AND document_id = ?3",
            params![tenant_id, library_id, document_id],
            |row| row.get::<_, i64>(0),
        )?;
        u64::try_from(maximum)
            .map_err(|_| StorageError::CorruptCatalog)?
            .checked_add(1)
            .ok_or(StorageError::CorruptCatalog)
    }

    /// Reuses an interrupted staging generation or allocates the next one.
    ///
    /// # Errors
    ///
    /// Returns a typed database or persisted-data error.
    pub fn resume_or_next_generation(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
    ) -> Result<u64, StorageError> {
        let staging = self.connection()?.query_row(
            "SELECT MAX(generation) FROM generations
                 WHERE tenant_id = ?1 AND library_id = ?2
                   AND document_id = ?3 AND state = 'staging'",
            params![tenant_id, library_id, document_id],
            |row| row.get::<_, Option<i64>>(0),
        )?;
        if let Some(staging) = staging {
            return u64::try_from(staging).map_err(|_| StorageError::CorruptCatalog);
        }
        self.next_generation(tenant_id, library_id, document_id)
    }

    /// Reads a globally cached normalized vector.
    ///
    /// # Errors
    ///
    /// Returns a typed database or persisted-data error.
    pub fn cached_vector(
        &self,
        cache_key: EmbeddingCacheKey,
    ) -> Result<Option<Vec<f32>>, StorageError> {
        let bytes = self
            .connection()?
            .query_row(
                "SELECT vector FROM vectors WHERE cache_key = ?1",
                [cache_key.as_bytes().as_slice()],
                |row| row.get::<_, Vec<u8>>(0),
            )
            .optional()?;
        bytes.map(|bytes| decode_vector(&bytes)).transpose()
    }

    /// Checkpoints normalized embeddings before their document generation is staged.
    ///
    /// Zero-reference entries remain invisible to search. A retried ingestion can
    /// reuse them, while normal reclamation may discard them if they are never
    /// attached to a published record.
    ///
    /// # Errors
    ///
    /// Rejects dimension mismatches, non-finite values, and cache-key collisions.
    pub fn cache_vectors(
        &self,
        vectors: &[(EmbeddingCacheKey, Vec<f32>)],
        expected_dimensions: usize,
    ) -> Result<(), StorageError> {
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        for (key, vector) in vectors {
            if vector.len() != expected_dimensions {
                return Err(StorageError::DimensionMismatch {
                    expected: expected_dimensions,
                    actual: vector.len(),
                });
            }
            if vector.iter().any(|value| !value.is_finite()) {
                return Err(StorageError::NonFiniteVector);
            }
            let encoded = encode_vector(vector);
            let existing = transaction
                .query_row(
                    "SELECT vector FROM vectors WHERE cache_key = ?1",
                    [key.as_bytes().as_slice()],
                    |row| row.get::<_, Vec<u8>>(0),
                )
                .optional()?;
            if existing.as_deref().is_some_and(|value| value != encoded) {
                return Err(StorageError::CacheConflict);
            }
            transaction.execute(
                "INSERT INTO vectors (cache_key, dimensions, vector, reference_count)
                 VALUES (?1, ?2, ?3, 0)
                 ON CONFLICT(cache_key) DO NOTHING",
                params![
                    key.as_bytes().as_slice(),
                    i64::try_from(vector.len()).map_err(|_| StorageError::CorruptCatalog)?,
                    encoded,
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Persists the exact installed worker/runtime/model component revision.
    ///
    /// # Errors
    ///
    /// Returns a typed validation or database error.
    pub fn upsert_component(&self, component_id: &str, revision: &str) -> Result<(), StorageError> {
        validate_identifier(component_id, "component_id")?;
        validate_identifier(revision, "component_revision")?;
        self.connection()?.execute(
            "INSERT INTO component_versions (component_id, revision)
             VALUES (?1, ?2)
             ON CONFLICT(component_id) DO UPDATE SET revision = excluded.revision",
            params![component_id, revision],
        )?;
        Ok(())
    }

    pub(crate) fn connection(&self) -> Result<Connection, StorageError> {
        let connection = Connection::open(&self.path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", true)?;
        // Analyst decisions name a chunk by its content, which label queries must match.
        connection.create_scalar_function(
            "chunk_hash",
            1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |context| {
                let content = context.get_raw(0).as_str()?;
                Ok(super::analyst_decisions::chunk_hash(content))
            },
        )?;
        Ok(connection)
    }
}
