use super::*;

impl SemanticCatalog {
    /// Loads complete, non-generated chunks from the visible document generation.
    ///
    /// Existing vectors are returned with their source chunks so representative
    /// selection never performs a second embedding pass.
    ///
    /// # Errors
    ///
    /// Returns a typed storage error for an unknown document or corrupt row.
    pub fn summary_source_chunks(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
    ) -> Result<SummarySourceSet, StorageError> {
        for (value, field) in [
            (tenant_id, "tenant_id"),
            (library_id, "library_id"),
            (document_id, "document_id"),
        ] {
            validate_identifier(value, field)?;
        }
        let connection = self.connection()?;
        let header = connection
            .query_row(
                "SELECT d.content_hash, g.generation, o.occurrence_id, o.root_id,
                        o.workspace_id, o.media_type, o.modified_at_ms, g.source_complete
                 FROM generations g
                 JOIN documents d ON d.document_id = g.document_id
                 JOIN occurrences o
                   ON o.tenant_id = g.tenant_id
                  AND o.library_id = g.library_id
                  AND o.document_id = g.document_id
                  AND o.generation = g.generation
                 WHERE g.tenant_id = ?1 AND g.library_id = ?2
                   AND g.document_id = ?3 AND g.state = 'complete'
                 ORDER BY o.occurrence_id
                 LIMIT 1",
                params![tenant_id, library_id, document_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, bool>(7)?,
                    ))
                },
            )
            .optional()?
            .ok_or(StorageError::DocumentNotFound)?;
        let mut statement = connection.prepare(
            "SELECT r.record_id, r.content, v.vector, r.token_count,
                    r.source_position, r.section_path_json, r.provenance,
                    r.structural_role
             FROM records r
             JOIN vectors v ON v.cache_key = r.cache_key
             WHERE r.tenant_id = ?1 AND r.library_id = ?2
               AND r.document_id = ?3 AND r.generation = ?4
               AND r.record_kind = 'chunk' AND r.generated = 0
             ORDER BY r.source_position, r.record_id",
        )?;
        let chunks = statement
            .query_map(
                params![tenant_id, library_id, document_id, header.1],
                |row| {
                    let vector = row.get::<_, Vec<u8>>(2)?;
                    let section_path = row.get::<_, String>(5)?;
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        vector,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                        section_path,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                    ))
                },
            )?
            .map(|row| {
                let (
                    record_id,
                    content,
                    vector,
                    token_count,
                    source_position,
                    section_path,
                    provenance,
                    structural_role,
                ) = row?;
                Ok(StoredSourceChunk {
                    record_id,
                    content,
                    vector: decode_vector(&vector)?,
                    token_count: u32::try_from(token_count)
                        .map_err(|_| StorageError::CorruptCatalog)?,
                    source_position: u32::try_from(source_position)
                        .map_err(|_| StorageError::CorruptCatalog)?,
                    section_path: serde_json::from_str(&section_path)?,
                    provenance,
                    structural_role,
                })
            })
            .collect::<Result<Vec<_>, StorageError>>()?;
        Ok(SummarySourceSet {
            content_hash: header.0,
            generation: u64::try_from(header.1).map_err(|_| StorageError::CorruptCatalog)?,
            occurrence_id: header.2,
            root_id: header.3,
            workspace_id: header.4,
            media_type: header.5,
            modified_at_ms: header.6,
            chunks,
            source_complete: header.7,
        })
    }

    /// Atomically replaces the visible generated summary metadata and record.
    ///
    /// The caller stages the derived vector first. If this transaction fails,
    /// that vector remains an unauthorized orphan and cannot become evidence.
    ///
    /// # Errors
    ///
    /// Rejects stale source metadata, unsupported evidence IDs, dimensions,
    /// and malformed generated output.
    pub fn publish_summary(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
        publication: &SummaryPublication,
    ) -> Result<Option<String>, StorageError> {
        for (value, field) in [
            (tenant_id, "tenant_id"),
            (library_id, "library_id"),
            (document_id, "document_id"),
            (publication.summary.record_id.as_str(), "record_id"),
            (publication.occurrence_id.as_str(), "occurrence_id"),
        ] {
            validate_identifier(value, field)?;
        }
        if publication.summary.brief_text.trim().is_empty()
            || publication.summary.full_text.trim().is_empty()
            || publication.summary.brief_text.len() > 16 * 1024
            || publication.summary.full_text.len() > 256 * 1024
            || publication.summary.supporting_chunk_ids.is_empty()
            || publication.summary.supporting_chunk_ids.len() > 16_384
            || publication.summary.supporting_chunk_ids.len()
                != publication.summary.supporting_weights.len()
            || publication.summary.authors.len() > 32
            || publication
                .summary
                .supporting_weights
                .iter()
                .any(|weight| !weight.is_finite() || *weight < 0.0 || *weight > 1.0)
        {
            return Err(StorageError::InvalidSummary);
        }
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let manifest = load_manifest(&transaction, tenant_id, library_id)?;
        if publication.vector.len() != manifest.dimensions {
            return Err(StorageError::DimensionMismatch {
                expected: manifest.dimensions,
                actual: publication.vector.len(),
            });
        }
        let current = transaction
            .query_row(
                "SELECT d.content_hash, g.generation
                 FROM generations g
                 JOIN documents d ON d.document_id = g.document_id
                 WHERE g.tenant_id = ?1 AND g.library_id = ?2
                   AND g.document_id = ?3 AND g.state = 'complete'",
                params![tenant_id, library_id, document_id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?
            .ok_or(StorageError::DocumentNotFound)?;
        if current.0 != publication.summary.source_content_hash
            || u64::try_from(current.1).map_err(|_| StorageError::CorruptCatalog)?
                != publication.summary.source_generation
        {
            return Err(StorageError::StaleSummarySource);
        }
        for record_id in &publication.summary.supporting_chunk_ids {
            let exists = transaction.query_row(
                "SELECT EXISTS(
                   SELECT 1 FROM records
                   WHERE record_id = ?1 AND tenant_id = ?2 AND library_id = ?3
                     AND document_id = ?4 AND generation = ?5
                     AND record_kind = 'chunk' AND generated = 0
                 )",
                params![record_id, tenant_id, library_id, document_id, current.1],
                |row| row.get::<_, bool>(0),
            )?;
            if !exists {
                return Err(StorageError::InvalidSummary);
            }
        }
        for attribution in publication
            .summary
            .title
            .iter()
            .chain(&publication.summary.authors)
        {
            if attribution.value.trim().is_empty()
                || attribution.value.len() > 512
                || attribution
                    .provenance
                    .as_ref()
                    .is_some_and(|value| value.len() > 4_096)
                || attribution.supporting_chunk_id.is_some() != attribution.provenance.is_some()
                || attribution
                    .quote
                    .as_ref()
                    .is_some_and(|quote| quote.len() > 512 || !quote.contains(&attribution.value))
                || (attribution.source == SummaryAttributionSource::AiExtracted
                    && attribution.quote.is_none())
                || (attribution.source != SummaryAttributionSource::Metadata
                    && attribution.supporting_chunk_id.is_none())
            {
                return Err(StorageError::InvalidSummary);
            }
            if let (Some(chunk_id), Some(provenance)) =
                (&attribution.supporting_chunk_id, &attribution.provenance)
            {
                let source_passage = transaction
                    .query_row(
                        "SELECT provenance, content FROM records
                         WHERE record_id = ?1 AND tenant_id = ?2 AND library_id = ?3
                           AND document_id = ?4 AND generation = ?5
                           AND record_kind = 'chunk' AND generated = 0",
                        params![chunk_id, tenant_id, library_id, document_id, current.1],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                    )
                    .optional()?;
                if !source_passage.as_ref().is_some_and(|(actual, content)| {
                    actual == provenance
                        && (attribution.source == SummaryAttributionSource::Metadata
                            || content.contains(
                                attribution
                                    .quote
                                    .as_deref()
                                    .unwrap_or(attribution.value.trim()),
                            ))
                }) {
                    return Err(StorageError::InvalidSummary);
                }
            }
        }
        let old = transaction
            .query_row(
                "SELECT record_id FROM document_summaries
                 WHERE tenant_id = ?1 AND library_id = ?2 AND document_id = ?3",
                params![tenant_id, library_id, document_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if let Some(old_record_id) = &old {
            let old_key = transaction
                .query_row(
                    "SELECT cache_key FROM records WHERE record_id = ?1",
                    [old_record_id],
                    |row| row.get::<_, Vec<u8>>(0),
                )
                .optional()?;
            transaction.execute(
                "DELETE FROM document_summaries WHERE record_id = ?1",
                [old_record_id],
            )?;
            transaction.execute("DELETE FROM records WHERE record_id = ?1", [old_record_id])?;
            if let Some(old_key) = old_key {
                transaction.execute(
                    "UPDATE vectors SET reference_count = reference_count - 1
                     WHERE cache_key = ?1",
                    [old_key],
                )?;
            }
        }

        let vector_bytes = encode_vector(&publication.vector);
        transaction.execute(
            "INSERT INTO vectors (cache_key, dimensions, vector, reference_count)
             VALUES (?1, ?2, ?3, 0)
             ON CONFLICT(cache_key) DO NOTHING",
            params![
                publication.cache_key.as_bytes().as_slice(),
                i64::try_from(publication.vector.len())
                    .map_err(|_| StorageError::CorruptCatalog)?,
                vector_bytes,
            ],
        )?;
        transaction.execute(
            "INSERT INTO records
             (record_id, tenant_id, library_id, document_id, occurrence_id,
              generation, cache_key, record_kind, excerpt, content, token_count,
              section_path_json, structural_role, provenance, source_position,
              generated, concept_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'summary', ?8, ?9, 0,
                     '[]', 'body', ?10, 0, 1, NULL)",
            params![
                publication.summary.record_id,
                tenant_id,
                library_id,
                document_id,
                publication.occurrence_id,
                current.1,
                publication.cache_key.as_bytes().as_slice(),
                publication.summary.brief_text,
                publication.summary.full_text,
                publication.provenance,
            ],
        )?;
        transaction.execute(
            "UPDATE vectors SET reference_count = reference_count + 1
             WHERE cache_key = ?1",
            [publication.cache_key.as_bytes().as_slice()],
        )?;
        transaction.execute(
            "INSERT INTO document_summaries
             (tenant_id, library_id, document_id, record_id, source_generation,
              source_content_hash, profile_id, model_id, algorithm_version,
              prompt_version, selection_fingerprint, supporting_chunk_ids_json,
              supporting_weights_json, created_at_ms, brief_text, full_text,
              title_json, authors_json, selection_chunk_ids_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
                     ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
            params![
                tenant_id,
                library_id,
                document_id,
                publication.summary.record_id,
                i64_generation(publication.summary.source_generation)?,
                publication.summary.source_content_hash,
                publication.summary.profile_id,
                publication.summary.model_id,
                publication.summary.algorithm_version,
                publication.summary.prompt_version,
                publication.summary.selection_fingerprint,
                serde_json::to_string(&publication.summary.supporting_chunk_ids)?,
                serde_json::to_string(&publication.summary.supporting_weights)?,
                publication.summary.created_at_ms,
                publication.summary.brief_text,
                publication.summary.full_text,
                publication
                    .summary
                    .title
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                serde_json::to_string(&publication.summary.authors)?,
                publication
                    .summary
                    .selection_chunk_ids
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
            ],
        )?;
        transaction.execute("DELETE FROM vectors WHERE reference_count <= 0", [])?;
        transaction.commit()?;
        Ok(old)
    }

    /// Returns the current generated summary, including stale source identity.
    pub fn document_summary(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
    ) -> Result<Option<StoredDocumentSummary>, StorageError> {
        struct RawSummary {
            record_id: String,
            source_generation: i64,
            source_content_hash: String,
            profile_id: String,
            model_id: String,
            algorithm_version: String,
            prompt_version: String,
            selection_fingerprint: String,
            supporting_chunk_ids_json: String,
            supporting_weights_json: String,
            created_at_ms: i64,
            brief_text: String,
            full_text: String,
            title_json: Option<String>,
            authors_json: String,
            selection_chunk_ids_json: Option<String>,
        }
        let connection = self.connection()?;
        connection
            .query_row(
                "SELECT record_id, source_generation, source_content_hash,
                        profile_id, model_id, algorithm_version, prompt_version,
                        selection_fingerprint, supporting_chunk_ids_json,
                        supporting_weights_json, created_at_ms, brief_text, full_text,
                        title_json, authors_json, selection_chunk_ids_json
                 FROM document_summaries
                 WHERE tenant_id = ?1 AND library_id = ?2 AND document_id = ?3",
                params![tenant_id, library_id, document_id],
                |row| {
                    Ok(RawSummary {
                        record_id: row.get(0)?,
                        source_generation: row.get(1)?,
                        source_content_hash: row.get(2)?,
                        profile_id: row.get(3)?,
                        model_id: row.get(4)?,
                        algorithm_version: row.get(5)?,
                        prompt_version: row.get(6)?,
                        selection_fingerprint: row.get(7)?,
                        supporting_chunk_ids_json: row.get(8)?,
                        supporting_weights_json: row.get(9)?,
                        created_at_ms: row.get(10)?,
                        brief_text: row.get(11)?,
                        full_text: row.get(12)?,
                        title_json: row.get(13)?,
                        authors_json: row.get(14)?,
                        selection_chunk_ids_json: row.get(15)?,
                    })
                },
            )
            .optional()?
            .map(|raw| {
                Ok(StoredDocumentSummary {
                    record_id: raw.record_id,
                    source_generation: u64::try_from(raw.source_generation)
                        .map_err(|_| StorageError::CorruptCatalog)?,
                    source_content_hash: raw.source_content_hash,
                    profile_id: raw.profile_id,
                    model_id: raw.model_id,
                    algorithm_version: raw.algorithm_version,
                    prompt_version: raw.prompt_version,
                    selection_fingerprint: raw.selection_fingerprint,
                    supporting_chunk_ids: serde_json::from_str(&raw.supporting_chunk_ids_json)?,
                    supporting_weights: serde_json::from_str(&raw.supporting_weights_json)?,
                    created_at_ms: raw.created_at_ms,
                    brief_text: raw.brief_text,
                    full_text: raw.full_text,
                    title: raw
                        .title_json
                        .as_deref()
                        .map(serde_json::from_str)
                        .transpose()?,
                    authors: serde_json::from_str(&raw.authors_json)?,
                    selection_chunk_ids: raw
                        .selection_chunk_ids_json
                        .as_deref()
                        .map(serde_json::from_str)
                        .transpose()?,
                })
            })
            .transpose()
    }
}
