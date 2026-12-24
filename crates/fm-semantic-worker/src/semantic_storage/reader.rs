use super::*;

/// Read lease retaining superseded records until evidence materialization ends.
pub struct CatalogReader {
    pub(crate) catalog: SemanticCatalog,
    pub(crate) connection: Connection,
}

impl CatalogReader {
    /// Returns the typed facets persisted for one visible chunk, ordered by key.
    ///
    /// # Errors
    ///
    /// Returns a validation error for an invalid identifier, unauthorized scope, or corrupt catalog data.
    pub fn facets_for_record(
        &self,
        record_id: &str,
        filters: &QueryFilters,
    ) -> Result<Vec<StoredFacet>, StorageError> {
        validate_identifier(record_id, "record_id")?;
        if self
            .filter_visible_candidates(&[record_id.to_owned()], filters)?
            .is_empty()
        {
            return Ok(Vec::new());
        }
        let mut statement = self.connection.prepare(
            "SELECT document_id, record_line, key, type, value_num, value_text
             FROM record_facets WHERE record_id = ?1 ORDER BY key",
        )?;
        let rows = statement
            .query_map([record_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<f64>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(
                |(document_id, record_line, key, kind, value_num, value_text)| {
                    let facet_type = match kind.as_str() {
                        "date" => fm_semantic_conversion::FacetType::Date,
                        "text" => fm_semantic_conversion::FacetType::Text,
                        "number" => fm_semantic_conversion::FacetType::Number,
                        "category" => fm_semantic_conversion::FacetType::Category,
                        _ => return Err(StorageError::CorruptCatalog),
                    };
                    Ok(StoredFacet {
                        record_id: record_id.to_owned(),
                        document_id,
                        record_line: u64::try_from(record_line)
                            .map_err(|_| StorageError::CorruptCatalog)?,
                        key,
                        facet_type,
                        value_num,
                        value_text,
                    })
                },
            )
            .collect()
    }

    /// Filters vector-index candidates against an authoritative visibility snapshot.
    ///
    /// Candidate record IDs are untrusted derived-index output. Tenant and
    /// occurrence filters are reapplied here before evidence leaves storage.
    ///
    /// # Errors
    ///
    /// Rejects empty tenants, excessive candidate sets, and catalog failures.
    pub fn filter_visible_candidates(
        &self,
        candidate_record_ids: &[String],
        filters: &QueryFilters,
    ) -> Result<Vec<QueryEvidence>, StorageError> {
        validate_identifier(&filters.tenant_id, "tenant_id")?;
        if candidate_record_ids.len() > MAX_VISIBILITY_CANDIDATES {
            return Err(StorageError::TooManyCandidates {
                actual: candidate_record_ids.len(),
                maximum: MAX_VISIBILITY_CANDIDATES,
            });
        }
        let generation = filters.generation.map(i64_generation).transpose()?;
        let facet_sql = crate::facet_filter::facet_sql(
            "r",
            &filters.facet_filters,
            crate::facet_filter::CATALOG_VISIBILITY_FACET_PARAMETER_START,
        )?;
        let sql = format!(
            "SELECT r.record_id, r.library_id, r.document_id, o.occurrence_id,
                    o.source_id, r.provenance, r.generation, r.record_kind,
                    r.excerpt, r.content, r.token_count, r.section_path_json,
                    r.source_position, r.generated, d.content_hash,
                    g.pdf_image_skipped_pages,
                    o.available, o.media_type, o.modified_at_ms
             FROM records r
             JOIN generations g
               ON g.tenant_id = r.tenant_id
              AND g.library_id = r.library_id
              AND g.document_id = r.document_id
              AND g.generation = r.generation
             JOIN occurrences o
               ON o.occurrence_id = r.occurrence_id
              AND o.generation = r.generation
              AND o.document_id = r.document_id
             JOIN documents d ON d.document_id = r.document_id
             WHERE r.record_id = ?1
               AND r.tenant_id = ?2
               AND g.state = 'complete'
               AND (?3 IS NULL OR r.library_id = ?3)
               AND (?4 IS NULL OR o.root_id = ?4)
               AND (?5 IS NULL OR o.workspace_id = ?5)
               AND (?6 IS NULL OR o.media_type = ?6)
               AND (?7 IS NULL OR o.modified_at_ms >= ?7)
               AND (?8 IS NULL OR o.modified_at_ms <= ?8)
               AND (?9 IS NULL OR r.concept_id = ?9)
               AND (?10 IS NULL OR r.generation = ?10)
               AND (?11 = 1 OR o.available = 1)
               AND {}",
            facet_sql.condition
        );
        let mut statement = self.connection.prepare(&sql)?;
        let include_unavailable = i64::from(filters.include_unavailable);
        let mut evidence = Vec::new();
        for record_id in candidate_record_ids {
            let mut params = vec![
                rusqlite::types::Value::Text(record_id.clone()),
                rusqlite::types::Value::Text(filters.tenant_id.clone()),
                filters
                    .library_id
                    .clone()
                    .map_or(rusqlite::types::Value::Null, rusqlite::types::Value::Text),
                filters
                    .root_id
                    .clone()
                    .map_or(rusqlite::types::Value::Null, rusqlite::types::Value::Text),
                filters
                    .workspace_id
                    .clone()
                    .map_or(rusqlite::types::Value::Null, rusqlite::types::Value::Text),
                filters
                    .media_type
                    .clone()
                    .map_or(rusqlite::types::Value::Null, rusqlite::types::Value::Text),
                filters.modified_from_ms.map_or(
                    rusqlite::types::Value::Null,
                    rusqlite::types::Value::Integer,
                ),
                filters.modified_to_ms.map_or(
                    rusqlite::types::Value::Null,
                    rusqlite::types::Value::Integer,
                ),
                filters
                    .concept_id
                    .clone()
                    .map_or(rusqlite::types::Value::Null, rusqlite::types::Value::Text),
                generation.map_or(
                    rusqlite::types::Value::Null,
                    rusqlite::types::Value::Integer,
                ),
                rusqlite::types::Value::Integer(include_unavailable),
            ];
            params.extend(facet_sql.params.iter().cloned());
            let result = statement
                .query_row(rusqlite::params_from_iter(params), |row| {
                    let generation = row.get::<_, i64>(6)?;
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        generation,
                        row.get::<_, String>(7)?,
                        row.get::<_, String>(8)?,
                        row.get::<_, String>(9)?,
                        row.get::<_, i64>(10)?,
                        row.get::<_, String>(11)?,
                        row.get::<_, i64>(12)?,
                        row.get::<_, i64>(13)?,
                        row.get::<_, String>(14)?,
                        row.get::<_, Option<i64>>(15)?,
                        row.get::<_, i64>(16)?,
                        row.get::<_, String>(17)?,
                        row.get::<_, i64>(18)?,
                    ))
                })
                .optional()?;
            if let Some((
                record_id,
                library_id,
                document_id,
                occurrence_id,
                source_id,
                provenance,
                generation,
                record_kind,
                excerpt,
                content,
                token_count,
                section_path_json,
                source_position,
                generated,
                content_hash,
                pdf_image_skipped_pages,
                available,
                media_type,
                modified_at_ms,
            )) = result
            {
                evidence.push(QueryEvidence {
                    record_id,
                    library_id,
                    document_id,
                    occurrence_id,
                    source_id,
                    provenance,
                    generation: u64::try_from(generation)
                        .map_err(|_| StorageError::CorruptCatalog)?,
                    pdf_image_skipped_pages: pdf_image_skipped_pages
                        .map(u32::try_from)
                        .transpose()
                        .map_err(|_| StorageError::CorruptCatalog)?,
                    record_kind,
                    excerpt,
                    content,
                    token_count: usize::try_from(token_count)
                        .map_err(|_| StorageError::CorruptCatalog)?,
                    section_path: serde_json::from_str(&section_path_json)
                        .map_err(|_| StorageError::CorruptCatalog)?,
                    source_position: u32::try_from(source_position)
                        .map_err(|_| StorageError::CorruptCatalog)?,
                    generated: generated != 0,
                    content_hash,
                    available: available != 0,
                    media_type,
                    modified_at_ms,
                });
            }
        }
        Ok(evidence)
    }

    /// Resolves visible candidates to their opaque source identity only.
    ///
    /// This is the cheap projection of [`Self::filter_visible_candidates`]: it
    /// applies exactly the same tenant, scope, and publication authority but
    /// loads no content, so an exactly-restricted retrieval can decide which
    /// candidates it may keep while it is still filling its candidate budget.
    /// Results keep the caller's relevance order and omit invisible records.
    ///
    /// # Errors
    ///
    /// Rejects empty tenants, excessive candidate sets, and catalog failures.
    pub fn visible_candidate_sources(
        &self,
        candidate_record_ids: &[String],
        filters: &QueryFilters,
    ) -> Result<Vec<(String, String)>, StorageError> {
        validate_identifier(&filters.tenant_id, "tenant_id")?;
        if candidate_record_ids.len() > MAX_VISIBILITY_CANDIDATES {
            return Err(StorageError::TooManyCandidates {
                actual: candidate_record_ids.len(),
                maximum: MAX_VISIBILITY_CANDIDATES,
            });
        }
        let generation = filters.generation.map(i64_generation).transpose()?;
        let facet_sql = crate::facet_filter::facet_sql(
            "r",
            &filters.facet_filters,
            crate::facet_filter::CATALOG_VISIBILITY_FACET_PARAMETER_START,
        )?;
        let sql = format!(
            "SELECT r.record_id, o.source_id
             FROM records r
             JOIN generations g
               ON g.tenant_id = r.tenant_id
              AND g.library_id = r.library_id
              AND g.document_id = r.document_id
              AND g.generation = r.generation
             JOIN occurrences o
               ON o.occurrence_id = r.occurrence_id
              AND o.generation = r.generation
             WHERE r.record_id = ?1
               AND r.tenant_id = ?2
               AND g.state = 'complete'
               AND (?3 IS NULL OR r.library_id = ?3)
               AND (?4 IS NULL OR o.root_id = ?4)
               AND (?5 IS NULL OR o.workspace_id = ?5)
               AND (?6 IS NULL OR o.media_type = ?6)
               AND (?7 IS NULL OR o.modified_at_ms >= ?7)
               AND (?8 IS NULL OR o.modified_at_ms <= ?8)
               AND (?9 IS NULL OR r.concept_id = ?9)
               AND (?10 IS NULL OR r.generation = ?10)
               AND (?11 = 1 OR o.available = 1)
               AND {}",
            facet_sql.condition
        );
        let mut statement = self.connection.prepare(&sql)?;
        let include_unavailable = i64::from(filters.include_unavailable);
        let mut sources = Vec::new();
        for record_id in candidate_record_ids {
            let mut params = vec![
                rusqlite::types::Value::Text(record_id.clone()),
                rusqlite::types::Value::Text(filters.tenant_id.clone()),
                filters
                    .library_id
                    .clone()
                    .map_or(rusqlite::types::Value::Null, rusqlite::types::Value::Text),
                filters
                    .root_id
                    .clone()
                    .map_or(rusqlite::types::Value::Null, rusqlite::types::Value::Text),
                filters
                    .workspace_id
                    .clone()
                    .map_or(rusqlite::types::Value::Null, rusqlite::types::Value::Text),
                filters
                    .media_type
                    .clone()
                    .map_or(rusqlite::types::Value::Null, rusqlite::types::Value::Text),
                filters.modified_from_ms.map_or(
                    rusqlite::types::Value::Null,
                    rusqlite::types::Value::Integer,
                ),
                filters.modified_to_ms.map_or(
                    rusqlite::types::Value::Null,
                    rusqlite::types::Value::Integer,
                ),
                filters
                    .concept_id
                    .clone()
                    .map_or(rusqlite::types::Value::Null, rusqlite::types::Value::Text),
                generation.map_or(
                    rusqlite::types::Value::Null,
                    rusqlite::types::Value::Integer,
                ),
                rusqlite::types::Value::Integer(include_unavailable),
            ];
            params.extend(facet_sql.params.iter().cloned());
            let result = statement
                .query_row(rusqlite::params_from_iter(params), |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .optional()?;
            if let Some(pair) = result {
                sources.push(pair);
            }
        }
        Ok(sources)
    }

    /// Loads source chunks immediately surrounding an authorized evidence row.
    ///
    /// The returned rows are re-authorized through the same tenant and scope
    /// filters as vector candidates; generated records are never expanded.
    ///
    /// # Errors
    ///
    /// Returns a typed catalog failure or rejects an excessive radius.
    pub fn adjacent_source_chunks(
        &self,
        anchor: &QueryEvidence,
        radius: u32,
        filters: &QueryFilters,
    ) -> Result<Vec<QueryEvidence>, StorageError> {
        if radius > 4 {
            return Err(StorageError::InvalidIdentifier("adjacent_radius"));
        }
        if anchor.record_kind == "pdf_image" {
            return Ok(Vec::new());
        }
        let lower = anchor.source_position.saturating_sub(radius);
        let upper = anchor.source_position.saturating_add(radius);
        let mut statement = self.connection.prepare(
            "SELECT record_id
             FROM records
             WHERE tenant_id = ?1
               AND library_id = ?2
               AND document_id = ?3
               AND occurrence_id = ?4
               AND generation = ?5
               AND generated = 0
               AND record_kind != 'pdf_image'
               AND source_position BETWEEN ?6 AND ?7
             ORDER BY source_position, record_id",
        )?;
        let record_ids = statement
            .query_map(
                params![
                    filters.tenant_id,
                    anchor.library_id,
                    anchor.document_id,
                    anchor.occurrence_id,
                    i64_generation(anchor.generation)?,
                    i64::from(lower),
                    i64::from(upper),
                ],
                |row| row.get::<_, String>(0),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        self.filter_visible_candidates(&record_ids, filters)
    }
}

impl Drop for CatalogReader {
    fn drop(&mut self) {
        self.catalog.active_readers.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Number of derived rows reclaimed after readers drain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReclaimStats {
    /// Removed occurrence-level records.
    pub records: usize,
    /// Removed globally cached vectors.
    pub vectors: usize,
    /// Zvec primary keys that may now be deleted.
    pub record_ids: Vec<String>,
}

/// Derived cleanup requested after authoritative occurrence deletion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedOccurrence {
    /// Zvec primary keys that may now be deleted.
    pub record_ids: Vec<String>,
}

/// Durable ingestion/reconciliation job snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredJob {
    /// Stable job identity.
    pub job_id: String,
    /// Tenant boundary, present for protocol-queued jobs.
    pub tenant_id: Option<String>,
    /// Library boundary, present for protocol-queued jobs.
    pub library_id: Option<String>,
    /// Opaque document identity, present for protocol-queued jobs.
    pub document_id: Option<String>,
    /// Current state-machine stage.
    pub stage: String,
    /// Number of bounded attempts.
    pub attempts: u32,
    /// Sanitized failure, pause, or resume detail.
    pub detail: Option<String>,
    /// Completed work units in this phase.
    pub completed: u64,
    /// Total known work units, or zero when unknown.
    pub total: u64,
}
