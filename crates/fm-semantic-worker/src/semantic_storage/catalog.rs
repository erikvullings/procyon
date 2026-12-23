use super::*;

/// Authoritative worker-side semantic catalog.
#[derive(Clone)]
pub struct SemanticCatalog {
    pub(crate) path: PathBuf,
    pub(crate) active_readers: Arc<AtomicUsize>,
}

impl SemanticCatalog {
    /// Opens or creates a catalog and applies its bounded schema migration.
    ///
    /// # Errors
    ///
    /// Returns a typed storage error when the parent, database, or schema
    /// cannot be opened safely.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, StorageError> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let catalog = Self {
            path,
            active_readers: Arc::new(AtomicUsize::new(0)),
        };
        let connection = catalog.connection()?;
        initialize_schema(&connection)?;
        Ok(catalog)
    }

    /// Returns the durable database path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Registers a new library or verifies exact manifest compatibility.
    ///
    /// # Errors
    ///
    /// Existing incompatible state returns [`StorageError::MigrationRequired`]
    /// before any derived index is opened.
    pub fn register_library(
        &self,
        tenant_id: &str,
        library_id: &str,
        manifest: &LibraryIndexManifest,
    ) -> Result<(), StorageError> {
        validate_identifier(tenant_id, "tenant_id")?;
        validate_identifier(library_id, "library_id")?;
        manifest.validate()?;
        let connection = self.connection()?;
        let existing = connection
            .query_row(
                "SELECT manifest_json FROM libraries
                 WHERE tenant_id = ?1 AND library_id = ?2",
                params![tenant_id, library_id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if let Some(existing) = existing {
            let existing: LibraryIndexManifest = serde_json::from_str(&existing)?;
            let fields = existing.incompatible_fields(manifest);
            if !fields.is_empty() {
                return Err(StorageError::MigrationRequired {
                    incompatible_fields: fields,
                });
            }
            return Ok(());
        }
        connection.execute(
            "INSERT INTO libraries (tenant_id, library_id, manifest_json)
             VALUES (?1, ?2, ?3)",
            params![tenant_id, library_id, serde_json::to_string(manifest)?],
        )?;
        Ok(())
    }

    /// Verifies that every registered library uses one exact manifest.
    ///
    /// This is used by fixed-manifest worker assemblies before reopening their
    /// shared derived index. Ordinary production registration remains
    /// library-specific and unchanged.
    ///
    /// # Errors
    ///
    /// Returns a migration requirement before the derived index is opened
    /// when any registered library has an incompatible manifest.
    pub fn validate_registered_library_manifests(
        &self,
        expected: &LibraryIndexManifest,
    ) -> Result<(), StorageError> {
        expected.validate()?;
        let connection = self.connection()?;
        let mut statement = connection
            .prepare("SELECT manifest_json FROM libraries ORDER BY tenant_id, library_id")?;
        let manifests = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for manifest in manifests {
            let manifest: LibraryIndexManifest = serde_json::from_str(&manifest)?;
            manifest.validate()?;
            let incompatible_fields = manifest.incompatible_fields(expected);
            if !incompatible_fields.is_empty() {
                return Err(StorageError::MigrationRequired {
                    incompatible_fields,
                });
            }
        }
        Ok(())
    }

    /// Every registered library's manifest, for diagnostics.
    ///
    /// # Errors
    ///
    /// Returns a typed database or serialization error.
    pub fn registered_manifests(&self) -> Result<Vec<LibraryIndexManifest>, StorageError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare("SELECT manifest_json FROM libraries")?;
        let manifests = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        manifests
            .iter()
            .map(|manifest| serde_json::from_str(manifest).map_err(StorageError::from))
            .collect()
    }

    /// Returns every manifest field on which any registered library differs
    /// from `expected`, without changing the catalog.
    ///
    /// Fields are reported once each, in manifest declaration order.
    ///
    /// # Errors
    ///
    /// Returns a typed database, serialization, or manifest error.
    pub fn registered_manifest_incompatibilities(
        &self,
        expected: &LibraryIndexManifest,
    ) -> Result<Vec<&'static str>, StorageError> {
        expected.validate()?;
        let connection = self.connection()?;
        let mut statement = connection.prepare("SELECT manifest_json FROM libraries")?;
        let manifests = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut differing = std::collections::BTreeSet::new();
        for manifest in manifests {
            let manifest: LibraryIndexManifest = serde_json::from_str(&manifest)?;
            manifest.validate()?;
            differing.extend(manifest.incompatible_fields(expected));
        }
        let all = LibraryIndexManifest::incompatible_fields_order();
        Ok(all
            .into_iter()
            .filter(|field| differing.contains(field))
            .collect())
    }

    /// Loads one stable keyset page used to reconstruct the derived Zvec collection.
    ///
    /// # Errors
    ///
    /// Returns a typed database or corruption error.
    pub fn derived_index_record_batch(
        &self,
        after_record_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<DerivedIndexRecord>, StorageError> {
        if limit == 0 {
            return Err(StorageError::InvalidLimit);
        }
        let limit = i64::try_from(limit).map_err(|_| StorageError::InvalidLimit)?;
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT r.record_id, r.tenant_id, r.library_id, o.root_id, o.workspace_id,
                    o.media_type, o.modified_at_ms, r.generation, r.content, v.vector,
                    r.concept_id
             FROM records r
             JOIN occurrences o
               ON o.occurrence_id = r.occurrence_id
              AND o.generation = r.generation
             JOIN vectors v ON v.cache_key = r.cache_key
             WHERE (?1 IS NULL OR r.record_id > ?1)
             ORDER BY r.record_id
             LIMIT ?2",
        )?;
        let rows = statement
            .query_map(params![after_record_id, limit], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, Vec<u8>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(
                |(
                    record_id,
                    tenant_id,
                    library_id,
                    root_id,
                    workspace_id,
                    media_type,
                    modified_at_ms,
                    generation,
                    content,
                    vector,
                    concept_id,
                )| {
                    Ok(DerivedIndexRecord {
                        record_id,
                        tenant_id,
                        library_id,
                        root_id,
                        workspace_id,
                        media_type,
                        modified_at_ms,
                        generation: u64::try_from(generation)
                            .map_err(|_| StorageError::CorruptCatalog)?,
                        content,
                        vector: decode_vector(&vector)?,
                        concept_id,
                    })
                },
            )
            .collect()
    }

    /// Commits a completed derived-index schema migration to every library manifest.
    ///
    /// Only the Zvec schema version may differ. This prevents an index rebuild
    /// from silently accepting a model, tokenizer, converter, or chunker change.
    ///
    /// # Errors
    ///
    /// Returns a migration requirement when any other manifest field differs.
    pub fn complete_zvec_schema_migration(
        &self,
        expected: &LibraryIndexManifest,
    ) -> Result<(), StorageError> {
        expected.validate()?;
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let mut statement = transaction.prepare(
            "SELECT tenant_id, library_id, manifest_json
             FROM libraries
             ORDER BY tenant_id, library_id",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        for (tenant_id, library_id, manifest_json) in rows {
            let mut manifest: LibraryIndexManifest = serde_json::from_str(&manifest_json)?;
            manifest.validate()?;
            if manifest.zvec_schema_version > expected.zvec_schema_version {
                return Err(StorageError::MigrationRequired {
                    incompatible_fields: vec!["zvec_schema_version"],
                });
            }
            let incompatible_fields = manifest
                .incompatible_fields(expected)
                .into_iter()
                .filter(|field| *field != "zvec_schema_version")
                .collect::<Vec<_>>();
            if !incompatible_fields.is_empty() {
                return Err(StorageError::MigrationRequired {
                    incompatible_fields,
                });
            }
            manifest.zvec_schema_version = expected.zvec_schema_version;
            transaction.execute(
                "UPDATE libraries SET manifest_json = ?3
                 WHERE tenant_id = ?1 AND library_id = ?2",
                params![tenant_id, library_id, serde_json::to_string(&manifest)?],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Stages one complete generation while leaving the published generation visible.
    ///
    /// # Errors
    ///
    /// Rejects missing libraries, dimensions that do not match the manifest,
    /// inconsistent cache entries, and invalid identities.
    pub fn stage_generation(&self, staged: &StagedGeneration) -> Result<(), StorageError> {
        validate_staged_generation(staged)?;
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let manifest = load_manifest(&transaction, &staged.tenant_id, &staged.library_id)?;
        for record in &staged.records {
            if record.vector.len() != manifest.dimensions {
                return Err(StorageError::DimensionMismatch {
                    expected: manifest.dimensions,
                    actual: record.vector.len(),
                });
            }
            if record.vector.iter().any(|value| !value.is_finite()) {
                return Err(StorageError::NonFiniteVector);
            }
        }

        transaction.execute(
            "INSERT INTO documents (document_id, content_hash)
             VALUES (?1, ?2)
             ON CONFLICT(document_id) DO UPDATE SET content_hash = excluded.content_hash",
            params![staged.document_id, staged.content_hash],
        )?;
        transaction.execute(
            "INSERT INTO generations
             (tenant_id, library_id, document_id, generation, state, source_complete,
              pdf_image_skipped_pages)
             VALUES (?1, ?2, ?3, ?4, 'staging', ?5, ?6)
             ON CONFLICT(tenant_id, library_id, document_id, generation)
             DO UPDATE SET source_complete = excluded.source_complete,
               pdf_image_skipped_pages = excluded.pdf_image_skipped_pages
               WHERE generations.state = 'staging'",
            params![
                staged.tenant_id,
                staged.library_id,
                staged.document_id,
                i64_generation(staged.generation)?,
                staged.source_complete,
                staged.pdf_image_skipped_pages.map(i64::from)
            ],
        )?;

        let generation = i64_generation(staged.generation)?;
        let mut previous_documents = Vec::new();
        for occurrence in &staged.occurrences {
            if let Some(previous) = transaction
                .query_row(
                    "SELECT tenant_id, library_id, document_id, generation
                     FROM occurrences
                     WHERE occurrence_id = ?1 AND generation = ?2",
                    params![occurrence.occurrence_id, generation],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, i64>(3)?,
                        ))
                    },
                )
                .optional()?
                && !previous_documents.contains(&previous)
            {
                previous_documents.push(previous);
            }
            insert_occurrence(&transaction, staged, occurrence)?;
        }
        for record in &staged.records {
            insert_record(&transaction, staged, record)?;
        }
        for (tenant_id, library_id, document_id, generation) in previous_documents {
            transaction.execute(
                "UPDATE generations SET state = 'superseded'
                 WHERE tenant_id = ?1 AND library_id = ?2 AND document_id = ?3
                   AND generation = ?4 AND state = 'complete'
                   AND NOT EXISTS (
                     SELECT 1 FROM occurrences o
                     WHERE o.tenant_id = ?1 AND o.library_id = ?2
                       AND o.document_id = ?3 AND o.generation = ?4
                   )",
                params![tenant_id, library_id, document_id, generation],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Atomically replaces the visible generation for one document.
    ///
    /// # Errors
    ///
    /// Returns [`StorageError::GenerationNotStaged`] unless the requested
    /// generation was durably staged first.
    pub fn publish_generation(
        &self,
        tenant_id: &str,
        library_id: &str,
        document_id: &str,
        generation: u64,
    ) -> Result<(), StorageError> {
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let generation = i64_generation(generation)?;
        let state = transaction
            .query_row(
                "SELECT state FROM generations
                 WHERE tenant_id = ?1 AND library_id = ?2
                   AND document_id = ?3 AND generation = ?4",
                params![tenant_id, library_id, document_id, generation],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if state.as_deref() != Some("staging") && state.as_deref() != Some("complete") {
            return Err(StorageError::GenerationNotStaged);
        }
        transaction.execute(
            "UPDATE records
             SET generation = ?4,
                 occurrence_id = (
                   SELECT MIN(occurrence_id) FROM occurrences
                   WHERE tenant_id = ?1 AND library_id = ?2
                     AND document_id = ?3 AND generation = ?4
                 )
             WHERE record_id = (
               SELECT record_id FROM document_summaries
               WHERE tenant_id = ?1 AND library_id = ?2 AND document_id = ?3
             )",
            params![tenant_id, library_id, document_id, generation],
        )?;
        transaction.execute(
            "UPDATE generations SET state = 'superseded'
             WHERE tenant_id = ?1 AND library_id = ?2 AND document_id = ?3
               AND state = 'complete' AND generation <> ?4",
            params![tenant_id, library_id, document_id, generation],
        )?;
        transaction.execute(
            "UPDATE generations SET state = 'complete'
             WHERE tenant_id = ?1 AND library_id = ?2
               AND document_id = ?3 AND generation = ?4",
            params![tenant_id, library_id, document_id, generation],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Starts an in-process read lease that delays derived-record reclamation.
    pub fn begin_read(&self) -> Result<CatalogReader, StorageError> {
        let connection = self.connection()?;
        connection.execute_batch("BEGIN DEFERRED")?;
        self.active_readers.fetch_add(1, Ordering::AcqRel);
        Ok(CatalogReader {
            catalog: self.clone(),
            connection,
        })
    }

    /// Reclaims superseded records and unreferenced cached vectors.
    ///
    /// # Errors
    ///
    /// Reclamation is deferred while an in-flight reader may still refer to a
    /// superseded record.
    pub fn reclaim_superseded(&self) -> Result<ReclaimStats, StorageError> {
        if self.active_readers.load(Ordering::Acquire) != 0 {
            return Err(StorageError::ReadersActive);
        }
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let mut statement = transaction.prepare(
            "SELECT r.record_id, r.cache_key
             FROM records r
             JOIN generations g
               ON g.tenant_id = r.tenant_id
              AND g.library_id = r.library_id
              AND g.document_id = r.document_id
              AND g.generation = r.generation
             WHERE g.state = 'superseded'",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        let mut removed_vectors = 0;
        for (record_id, cache_key) in &rows {
            transaction.execute("DELETE FROM records WHERE record_id = ?1", [record_id])?;
            transaction.execute(
                "UPDATE vectors SET reference_count = reference_count - 1
                 WHERE cache_key = ?1",
                [cache_key],
            )?;
            removed_vectors += transaction.execute(
                "DELETE FROM vectors WHERE cache_key = ?1 AND reference_count <= 0",
                [cache_key],
            )?;
        }
        transaction.execute(
            "DELETE FROM occurrences
             WHERE EXISTS (
               SELECT 1 FROM generations g
               WHERE g.state = 'superseded'
                 AND g.tenant_id = occurrences.tenant_id
                 AND g.library_id = occurrences.library_id
                 AND g.document_id = occurrences.document_id
                 AND g.generation = occurrences.generation
             )",
            [],
        )?;
        transaction.execute("DELETE FROM generations WHERE state = 'superseded'", [])?;
        crate::corpus_theme_storage::discard_orphaned_centroids(&transaction)?;
        transaction.commit()?;
        Ok(ReclaimStats {
            records: rows.len(),
            vectors: removed_vectors,
            record_ids: rows.into_iter().map(|(record_id, _)| record_id).collect(),
        })
    }

    /// Returns one cache key's authoritative reference count.
    ///
    /// # Errors
    ///
    /// Returns a database error when the catalog cannot be read.
    pub fn vector_reference_count(
        &self,
        cache_key: EmbeddingCacheKey,
    ) -> Result<Option<u64>, StorageError> {
        let connection = self.connection()?;
        let count = connection
            .query_row(
                "SELECT reference_count FROM vectors WHERE cache_key = ?1",
                [cache_key.as_bytes().as_slice()],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        count
            .map(|value| u64::try_from(value).map_err(|_| StorageError::CorruptCatalog))
            .transpose()
    }
}
