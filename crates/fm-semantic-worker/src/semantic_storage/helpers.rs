use super::*;

/// Persistent semantic-storage failure.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// SQLite operation failed.
    #[error("semantic catalog database failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// Filesystem setup failed.
    #[error("semantic catalog filesystem failed: {0}")]
    Io(#[from] std::io::Error),
    /// Durable manifest serialization failed.
    #[error("semantic manifest serialization failed: {0}")]
    Serialization(#[from] serde_json::Error),
    /// Identifier is missing or unsafe.
    #[error("invalid semantic storage identifier: {0}")]
    InvalidIdentifier(&'static str),
    /// A typed record-facet predicate is malformed or exceeds its bounds.
    #[error("invalid semantic storage facet filter")]
    InvalidFacetFilter(#[from] crate::facet_filter::FacetFilterError),
    /// A bounded storage page requested no records or exceeded SQLite's range.
    #[error("invalid semantic storage page limit")]
    InvalidLimit,
    /// Manifest contains a zero or empty compatibility field.
    #[error("invalid semantic library manifest")]
    InvalidManifest,
    /// Existing storage cannot be opened under a different contract.
    #[error("semantic library requires migration: {incompatible_fields:?}")]
    MigrationRequired {
        /// Exact compatibility fields that differ.
        incompatible_fields: Vec<&'static str>,
    },
    /// Library has not been registered with a manifest.
    #[error("semantic library is not registered")]
    LibraryNotRegistered,
    /// Stored or staged vector dimensions differ from the manifest.
    #[error("vector has {actual} dimensions, expected {expected}")]
    DimensionMismatch {
        /// Manifest dimensions.
        expected: usize,
        /// Actual dimensions.
        actual: usize,
    },
    /// Vector contains NaN or infinity.
    #[error("vector contains a non-finite value")]
    NonFiniteVector,
    /// Existing cache key resolves to different vector bytes.
    #[error("embedding cache key collision or incompatible cached vector")]
    CacheConflict,
    /// Publication requires a durable staging generation.
    #[error("document generation was not staged")]
    GenerationNotStaged,
    /// Requested document has no complete visible generation.
    #[error("document has no complete semantic generation")]
    DocumentNotFound,
    /// Generated summary metadata or provenance is invalid.
    #[error("generated summary is invalid")]
    InvalidSummary,
    /// Source generation changed before summary publication.
    #[error("summary source generation is stale")]
    StaleSummarySource,
    /// A concept label points at a record outside the current visible generation.
    #[error("concept annotation source record is not visible")]
    ConceptAnnotationSourceNotFound,
    /// Analyst feedback has no valid source identity, concept, target, content hash, or bounded
    /// note.
    #[error("analyst decision is invalid")]
    InvalidAnalystDecision,
    /// Analyst feedback names a record outside the authorized visible scope.
    #[error("analyst decision source record is not visible")]
    AnalystDecisionSourceNotFound,
    /// Analyst feedback names content other than the stored full chunk.
    #[error("analyst decision chunk content hash does not match")]
    AnalystDecisionContentMismatch,
    /// A review-sample request has an invalid size or identifier.
    #[error("concept review sample request is invalid")]
    InvalidReviewSample,
    /// Concept score or evidence exceeds the bounded annotation contract.
    #[error("concept annotation is invalid")]
    InvalidConceptAnnotation,
    /// Publication requires a durable staging relabelling generation.
    #[error("concept annotation generation was not staged")]
    ConceptAnnotationGenerationNotStaged,
    /// Concept folder URI set or paging request exceeds bounded limits.
    #[error("concept folder query is invalid")]
    InvalidConceptFolderQuery,
    /// Reclamation must wait for active evidence readers.
    #[error("semantic records are still in use by active readers")]
    ReadersActive,
    /// Query candidate set exceeds the bounded worker limit.
    #[error("query supplied {actual} candidates, maximum is {maximum}")]
    TooManyCandidates {
        /// Candidate count.
        actual: usize,
        /// Maximum candidate count.
        maximum: usize,
    },
    /// Durable integer cannot be represented by the public type.
    #[error("semantic catalog contains invalid persisted data")]
    CorruptCatalog,
    /// A streaming catalog operation was cancelled by its caller.
    #[error("semantic catalog operation was cancelled")]
    Cancelled,
}

pub(crate) fn initialize_schema(connection: &Connection) -> Result<(), StorageError> {
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "synchronous", "FULL")?;
    connection.execute_batch(
        "BEGIN IMMEDIATE;
         CREATE TABLE IF NOT EXISTS catalog_meta (
           schema_version INTEGER NOT NULL
         );
         INSERT INTO catalog_meta (schema_version)
           SELECT 6 WHERE NOT EXISTS (SELECT 1 FROM catalog_meta);
         CREATE TABLE IF NOT EXISTS libraries (
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           manifest_json TEXT NOT NULL,
           PRIMARY KEY (tenant_id, library_id)
         );
         CREATE TABLE IF NOT EXISTS documents (
           document_id TEXT PRIMARY KEY,
           content_hash TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS generations (
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           document_id TEXT NOT NULL,
           generation INTEGER NOT NULL,
           state TEXT NOT NULL CHECK (state IN ('staging', 'complete', 'superseded')),
           PRIMARY KEY (tenant_id, library_id, document_id, generation),
           FOREIGN KEY (tenant_id, library_id) REFERENCES libraries (tenant_id, library_id),
           FOREIGN KEY (document_id) REFERENCES documents (document_id)
         );
         CREATE UNIQUE INDEX IF NOT EXISTS one_complete_generation
           ON generations (tenant_id, library_id, document_id)
           WHERE state = 'complete';
         CREATE TABLE IF NOT EXISTS occurrences (
           occurrence_id TEXT NOT NULL,
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           document_id TEXT NOT NULL,
           generation INTEGER NOT NULL,
           source_id TEXT NOT NULL,
           root_id TEXT NOT NULL,
           workspace_id TEXT,
           media_type TEXT NOT NULL,
           modified_at_ms INTEGER NOT NULL,
           available INTEGER NOT NULL,
           provenance TEXT NOT NULL,
           PRIMARY KEY (occurrence_id, generation),
           FOREIGN KEY (tenant_id, library_id) REFERENCES libraries (tenant_id, library_id),
           FOREIGN KEY (document_id) REFERENCES documents (document_id)
         );
         CREATE TABLE IF NOT EXISTS vectors (
           cache_key BLOB PRIMARY KEY,
           dimensions INTEGER NOT NULL,
           vector BLOB NOT NULL,
           reference_count INTEGER NOT NULL CHECK (reference_count >= 0)
         );
         CREATE TABLE IF NOT EXISTS records (
           record_id TEXT PRIMARY KEY,
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           document_id TEXT NOT NULL,
           occurrence_id TEXT NOT NULL,
           generation INTEGER NOT NULL,
           cache_key BLOB NOT NULL,
           record_kind TEXT NOT NULL,
           excerpt TEXT NOT NULL,
           content TEXT NOT NULL,
           token_count INTEGER NOT NULL,
           section_path_json TEXT NOT NULL,
           structural_role TEXT NOT NULL,
           provenance TEXT NOT NULL,
           source_position INTEGER NOT NULL,
           generated INTEGER NOT NULL,
           concept_id TEXT,
           FOREIGN KEY (occurrence_id, generation)
             REFERENCES occurrences (occurrence_id, generation),
           FOREIGN KEY (cache_key) REFERENCES vectors (cache_key)
         );
         CREATE INDEX IF NOT EXISTS record_scope
           ON records (tenant_id, library_id, document_id, generation);
         CREATE TABLE IF NOT EXISTS record_facets (
           record_id TEXT NOT NULL,
           document_id TEXT NOT NULL,
           record_line INTEGER NOT NULL,
           key TEXT NOT NULL,
           type TEXT NOT NULL,
           value_num REAL,
           value_text TEXT,
           PRIMARY KEY (record_id, key),
           FOREIGN KEY (record_id) REFERENCES records (record_id) ON DELETE CASCADE
         );
         CREATE INDEX IF NOT EXISTS record_facet_scope
           ON record_facets (document_id, record_line, key);
         CREATE TABLE IF NOT EXISTS document_summaries (
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           document_id TEXT NOT NULL,
           record_id TEXT NOT NULL UNIQUE,
           source_generation INTEGER NOT NULL,
           source_content_hash TEXT NOT NULL,
           profile_id TEXT NOT NULL,
           model_id TEXT NOT NULL,
           algorithm_version TEXT NOT NULL,
           prompt_version TEXT NOT NULL,
           selection_fingerprint TEXT NOT NULL,
           supporting_chunk_ids_json TEXT NOT NULL,
           supporting_weights_json TEXT NOT NULL,
           created_at_ms INTEGER NOT NULL,
           brief_text TEXT NOT NULL,
           full_text TEXT NOT NULL,
           title_json TEXT,
           authors_json TEXT NOT NULL DEFAULT '[]',
           selection_chunk_ids_json TEXT,
           PRIMARY KEY (tenant_id, library_id, document_id),
           FOREIGN KEY (record_id) REFERENCES records (record_id) ON DELETE CASCADE
         );
         CREATE TABLE IF NOT EXISTS document_centroids (
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           document_id TEXT NOT NULL,
           generation INTEGER NOT NULL,
           content_hash TEXT NOT NULL,
           model_tag TEXT NOT NULL,
           normalization TEXT NOT NULL,
           algorithm_version TEXT NOT NULL,
           dimensions INTEGER NOT NULL,
           chunk_count INTEGER NOT NULL,
           vector BLOB NOT NULL,
           PRIMARY KEY (tenant_id, library_id, document_id)
         );
         CREATE TABLE IF NOT EXISTS corpus_theme_runs (
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           scope_key TEXT NOT NULL,
           fingerprint TEXT NOT NULL,
           run_json TEXT NOT NULL,
           PRIMARY KEY (tenant_id, library_id, scope_key)
         );
         CREATE TABLE IF NOT EXISTS jobs (
           job_id TEXT PRIMARY KEY,
           tenant_id TEXT,
           library_id TEXT,
           document_id TEXT,
           stage TEXT NOT NULL,
           attempts INTEGER NOT NULL,
           detail TEXT,
           completed INTEGER NOT NULL DEFAULT 0,
           total INTEGER NOT NULL DEFAULT 1
         );
         CREATE TABLE IF NOT EXISTS job_facet_errors (
           job_id TEXT NOT NULL,
           key TEXT NOT NULL,
           count INTEGER NOT NULL,
           PRIMARY KEY (job_id, key),
           FOREIGN KEY (job_id) REFERENCES jobs (job_id) ON DELETE CASCADE
         );
         CREATE TABLE IF NOT EXISTS generation_facet_errors (
            tenant_id TEXT NOT NULL,
            library_id TEXT NOT NULL,
            document_id TEXT NOT NULL,
            generation INTEGER NOT NULL,
            ingest_signature TEXT NOT NULL,
            key TEXT NOT NULL,
            count INTEGER NOT NULL,
            PRIMARY KEY (
              tenant_id, library_id, document_id, generation, ingest_signature, key
            ),
            FOREIGN KEY (tenant_id, library_id, document_id, generation)
              REFERENCES generations (tenant_id, library_id, document_id, generation)
              ON DELETE CASCADE
          );
          CREATE TABLE IF NOT EXISTS photo_vectors (
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           photo_id TEXT NOT NULL,
           media_type TEXT NOT NULL,
           modified_at_ms INTEGER NOT NULL,
           dimensions INTEGER NOT NULL,
           vector BLOB NOT NULL,
           PRIMARY KEY (tenant_id, library_id, photo_id)
         );
         CREATE TABLE IF NOT EXISTS photo_index_journal (
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           photo_id TEXT NOT NULL,
           PRIMARY KEY (tenant_id, library_id, photo_id)
         );
         CREATE TABLE IF NOT EXISTS photo_meta (
           key TEXT PRIMARY KEY,
           value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS component_versions (
           component_id TEXT PRIMARY KEY,
           revision TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS concept_annotation_generations (
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           vocabulary_id TEXT NOT NULL,
           generation INTEGER NOT NULL,
           state TEXT NOT NULL CHECK (state IN ('staging', 'complete', 'superseded')),
           PRIMARY KEY (tenant_id, library_id, vocabulary_id, generation),
           FOREIGN KEY (tenant_id, library_id)
             REFERENCES libraries (tenant_id, library_id)
         );
         CREATE UNIQUE INDEX IF NOT EXISTS one_complete_concept_annotation_generation
           ON concept_annotation_generations (tenant_id, library_id, vocabulary_id)
           WHERE state = 'complete';
         CREATE TABLE IF NOT EXISTS concept_annotations (
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           vocabulary_id TEXT NOT NULL,
           label_generation INTEGER NOT NULL,
           record_id TEXT NOT NULL,
           concept_uri TEXT NOT NULL,
           confidence REAL NOT NULL,
           supporting_chunk_ids_json TEXT NOT NULL,
           evidence_kind TEXT NOT NULL DEFAULT 'vector',
           best_label_text TEXT NOT NULL DEFAULT '',
           score REAL NOT NULL DEFAULT 0,
           threshold REAL NOT NULL DEFAULT 0,
           PRIMARY KEY (
             tenant_id, library_id, vocabulary_id, label_generation, record_id, concept_uri
           ),
           FOREIGN KEY (tenant_id, library_id, vocabulary_id, label_generation)
             REFERENCES concept_annotation_generations
               (tenant_id, library_id, vocabulary_id, generation)
             ON DELETE CASCADE,
           FOREIGN KEY (record_id) REFERENCES records (record_id) ON DELETE CASCADE
         );
         CREATE TABLE IF NOT EXISTS analyst_decisions (
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           vocabulary_id TEXT NOT NULL,
           concept_uri TEXT NOT NULL,
           record_id TEXT NOT NULL,
           chunk_hash TEXT NOT NULL,
           decision TEXT NOT NULL CHECK (decision IN ('confirm', 'reject', 'reassign')),
           target_concept_uri TEXT,
           at_ms INTEGER NOT NULL,
           note TEXT,
           PRIMARY KEY (
             tenant_id, library_id, vocabulary_id, concept_uri, record_id, chunk_hash
           ),
           FOREIGN KEY (tenant_id, library_id)
             REFERENCES libraries (tenant_id, library_id)
         );
         CREATE INDEX IF NOT EXISTS analyst_decision_concept
           ON analyst_decisions (tenant_id, library_id, vocabulary_id, concept_uri);
         CREATE TABLE IF NOT EXISTS analyst_review_samples (
           tenant_id TEXT NOT NULL,
           library_id TEXT NOT NULL,
           vocabulary_id TEXT NOT NULL,
           concept_uri TEXT NOT NULL,
           seed INTEGER NOT NULL,
           requested INTEGER NOT NULL,
           drawn INTEGER NOT NULL,
           original_concept_uri TEXT NOT NULL,
           record_id TEXT NOT NULL,
           chunk_hash TEXT NOT NULL,
           confidence REAL NOT NULL,
           drawn_at_ms INTEGER NOT NULL,
           PRIMARY KEY (
             tenant_id, library_id, vocabulary_id, concept_uri, record_id, chunk_hash, seed
           ),
           FOREIGN KEY (tenant_id, library_id)
             REFERENCES libraries (tenant_id, library_id)
         );
         CREATE INDEX IF NOT EXISTS analyst_review_sample_concept
           ON analyst_review_samples (tenant_id, library_id, vocabulary_id, concept_uri, seed);
         CREATE INDEX IF NOT EXISTS concept_annotation_lookup
           ON concept_annotations (tenant_id, vocabulary_id, concept_uri);
         COMMIT;",
    )?;
    let mut version =
        connection.query_row("SELECT schema_version FROM catalog_meta", [], |row| {
            row.get::<_, i64>(0)
        })?;
    if version == 3 {
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             ALTER TABLE records ADD COLUMN content TEXT NOT NULL DEFAULT '';
             ALTER TABLE records ADD COLUMN token_count INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE records ADD COLUMN section_path_json TEXT NOT NULL DEFAULT '[]';
             ALTER TABLE records ADD COLUMN structural_role TEXT NOT NULL DEFAULT 'body';
             UPDATE catalog_meta SET schema_version = 4;
             COMMIT;",
        )?;
        version = 4;
    }
    if version == 4 {
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE IF NOT EXISTS concept_annotation_generations (
               tenant_id TEXT NOT NULL,
               library_id TEXT NOT NULL,
               vocabulary_id TEXT NOT NULL,
               generation INTEGER NOT NULL,
               state TEXT NOT NULL CHECK (state IN ('staging', 'complete', 'superseded')),
               PRIMARY KEY (tenant_id, library_id, vocabulary_id, generation),
               FOREIGN KEY (tenant_id, library_id)
                 REFERENCES libraries (tenant_id, library_id)
             );
             CREATE UNIQUE INDEX IF NOT EXISTS one_complete_concept_annotation_generation
               ON concept_annotation_generations (tenant_id, library_id, vocabulary_id)
               WHERE state = 'complete';
             CREATE TABLE IF NOT EXISTS concept_annotations (
               tenant_id TEXT NOT NULL,
               library_id TEXT NOT NULL,
               vocabulary_id TEXT NOT NULL,
               label_generation INTEGER NOT NULL,
               record_id TEXT NOT NULL,
               concept_uri TEXT NOT NULL,
               confidence REAL NOT NULL,
               supporting_chunk_ids_json TEXT NOT NULL,
               PRIMARY KEY (
                 tenant_id, library_id, vocabulary_id, label_generation, record_id, concept_uri
               ),
               FOREIGN KEY (tenant_id, library_id, vocabulary_id, label_generation)
                 REFERENCES concept_annotation_generations
                   (tenant_id, library_id, vocabulary_id, generation)
                 ON DELETE CASCADE,
               FOREIGN KEY (record_id) REFERENCES records (record_id) ON DELETE CASCADE
             );
             CREATE INDEX IF NOT EXISTS concept_annotation_lookup
               ON concept_annotations (tenant_id, vocabulary_id, concept_uri);
             UPDATE catalog_meta SET schema_version = 5;
             COMMIT;",
        )?;
        version = 5;
    }
    if version == 5 {
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             ALTER TABLE document_summaries ADD COLUMN title_json TEXT;
             ALTER TABLE document_summaries ADD COLUMN authors_json TEXT NOT NULL DEFAULT '[]';
             ALTER TABLE document_summaries ADD COLUMN selection_chunk_ids_json TEXT;
             UPDATE catalog_meta SET schema_version = 6;
             COMMIT;",
        )?;
        version = 6;
    }
    if version == 6 {
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             ALTER TABLE generations ADD COLUMN source_complete INTEGER NOT NULL DEFAULT 0;
             UPDATE catalog_meta SET schema_version = 7;
             COMMIT;",
        )?;
        version = 7;
    }
    if version == 7 {
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             ALTER TABLE generations
               ADD COLUMN pdf_image_skipped_pages INTEGER;
             UPDATE catalog_meta SET schema_version = 8;
             COMMIT;",
        )?;
        version = 8;
    }
    if version == 8 {
        // The signature of everything that shaped a published generation, so an unchanged
        // document can be recognised without converting and embedding it again.
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             ALTER TABLE generations ADD COLUMN ingest_signature TEXT;
             UPDATE catalog_meta SET schema_version = 9;
             COMMIT;",
        )?;
        version = 9;
    }
    if version == 9 {
        // The same, computed from the file's size and modification time instead of its bytes,
        // so the host can ask whether a file is unchanged without reading it.
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             ALTER TABLE generations ADD COLUMN stat_signature TEXT;
             UPDATE catalog_meta SET schema_version = 10;
             COMMIT;",
        )?;
        version = 10;
    }
    if version == 10 {
        // Typed JSON Lines facets, their source record lines, and diagnostics
        // keyed by the exact generation/signature that can be reused.
        let has_record_line = {
            let mut statement = connection.prepare("PRAGMA table_info(records)")?;
            let columns = statement
                .query_map([], |row| row.get::<_, String>(1))?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            columns.iter().any(|column| column == "record_line")
        };
        connection.execute_batch("BEGIN IMMEDIATE;")?;
        if !has_record_line {
            connection.execute_batch("ALTER TABLE records ADD COLUMN record_line INTEGER;")?;
        }
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS record_facets (
               record_id TEXT NOT NULL,
               document_id TEXT NOT NULL,
               record_line INTEGER NOT NULL,
               key TEXT NOT NULL,
               type TEXT NOT NULL,
               value_num REAL,
               value_text TEXT,
               PRIMARY KEY (record_id, key),
               FOREIGN KEY (record_id) REFERENCES records (record_id) ON DELETE CASCADE
             );
             CREATE INDEX IF NOT EXISTS record_facet_scope
               ON record_facets (document_id, record_line, key);
             CREATE TABLE IF NOT EXISTS job_facet_errors (
               job_id TEXT NOT NULL,
               key TEXT NOT NULL,
               count INTEGER NOT NULL,
               PRIMARY KEY (job_id, key),
               FOREIGN KEY (job_id) REFERENCES jobs (job_id) ON DELETE CASCADE
             );
             CREATE TABLE IF NOT EXISTS generation_facet_errors (
               tenant_id TEXT NOT NULL,
               library_id TEXT NOT NULL,
               document_id TEXT NOT NULL,
               generation INTEGER NOT NULL,
               ingest_signature TEXT NOT NULL,
               key TEXT NOT NULL,
               count INTEGER NOT NULL,
               PRIMARY KEY (
                 tenant_id, library_id, document_id, generation, ingest_signature, key
               ),
               FOREIGN KEY (tenant_id, library_id, document_id, generation)
                 REFERENCES generations (tenant_id, library_id, document_id, generation)
                 ON DELETE CASCADE
             );
             UPDATE catalog_meta SET schema_version = 11;
             COMMIT;",
        )?;
        version = 11;
    }
    if version == 11 {
        // Add evidence metadata without confusing a real zero score with a missing value. The
        // backfill is tied to the actual ALTER, so reopening an already-migrated catalog (including
        // one containing legitimate zero scores) is a no-op.
        connection.execute_batch("BEGIN IMMEDIATE;")?;
        // Column state and the backfill decision must be made under the same write lock. Two
        // openers can both observe schema v11; the second must not backfill columns added by the
        // first after its stale pre-transaction snapshot.
        let score_added = {
            let mut statement = connection.prepare("PRAGMA table_info(concept_annotations)")?;
            let columns = statement
                .query_map([], |row| row.get::<_, String>(1))?
                .collect::<Result<Vec<_>, _>>()?;
            drop(statement);
            !columns.iter().any(|column| column == "score")
        };
        for (name, definition) in [
            ("evidence_kind", "TEXT NOT NULL DEFAULT 'vector'"),
            ("best_label_text", "TEXT NOT NULL DEFAULT ''"),
            ("score", "REAL NOT NULL DEFAULT 0"),
            ("threshold", "REAL NOT NULL DEFAULT 0"),
        ] {
            let exists = {
                let mut statement = connection.prepare("PRAGMA table_info(concept_annotations)")?;
                let columns = statement
                    .query_map([], |row| row.get::<_, String>(1))?
                    .collect::<Result<Vec<_>, _>>()?;
                drop(statement);
                columns.iter().any(|column| column == name)
            };
            if !exists {
                connection.execute_batch(&format!(
                    "ALTER TABLE concept_annotations ADD COLUMN {name} {definition}"
                ))?;
            }
        }
        if score_added {
            connection.execute_batch("UPDATE concept_annotations SET score = confidence")?;
        }
        connection.execute_batch("UPDATE catalog_meta SET schema_version = 12; COMMIT;")?;
        version = 12;
    }
    if version == 12 {
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE IF NOT EXISTS analyst_decisions (
               tenant_id TEXT NOT NULL,
               library_id TEXT NOT NULL,
               vocabulary_id TEXT NOT NULL,
               concept_uri TEXT NOT NULL,
               record_id TEXT NOT NULL,
               chunk_hash TEXT NOT NULL,
               decision TEXT NOT NULL CHECK (decision IN ('confirm', 'reject', 'reassign')),
               target_concept_uri TEXT,
               at_ms INTEGER NOT NULL,
               note TEXT,
               PRIMARY KEY (
                 tenant_id, library_id, vocabulary_id, concept_uri, record_id, chunk_hash
               ),
               FOREIGN KEY (tenant_id, library_id)
                 REFERENCES libraries (tenant_id, library_id)
             );
             CREATE INDEX IF NOT EXISTS analyst_decision_concept
               ON analyst_decisions (tenant_id, library_id, vocabulary_id, concept_uri);
             UPDATE catalog_meta SET schema_version = 13;
             COMMIT;",
        )?;
        version = 13;
    }
    if version == 13 {
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE IF NOT EXISTS analyst_review_samples (
               tenant_id TEXT NOT NULL,
               library_id TEXT NOT NULL,
               vocabulary_id TEXT NOT NULL,
               concept_uri TEXT NOT NULL,
               seed INTEGER NOT NULL,
               requested INTEGER NOT NULL,
               drawn INTEGER NOT NULL,
               original_concept_uri TEXT NOT NULL,
               record_id TEXT NOT NULL,
               chunk_hash TEXT NOT NULL,
               confidence REAL NOT NULL,
               drawn_at_ms INTEGER NOT NULL,
               PRIMARY KEY (
                 tenant_id, library_id, vocabulary_id, concept_uri, record_id, chunk_hash, seed
               ),
               FOREIGN KEY (tenant_id, library_id)
                 REFERENCES libraries (tenant_id, library_id)
             );
             CREATE INDEX IF NOT EXISTS analyst_review_sample_concept
               ON analyst_review_samples (tenant_id, library_id, vocabulary_id, concept_uri, seed);
             UPDATE catalog_meta SET schema_version = 14;
             COMMIT;",
        )?;
        version = 14;
    }
    if version == 14 {
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE IF NOT EXISTS concept_labelling_memos (
               tenant_id TEXT NOT NULL,
               library_id TEXT NOT NULL,
               vocabulary_id TEXT NOT NULL,
               request_digest TEXT NOT NULL,
               matching_digest TEXT NOT NULL,
               thresholds_json TEXT NOT NULL,
               full_pass_texts INTEGER NOT NULL,
               added_texts INTEGER NOT NULL,
               PRIMARY KEY (tenant_id, library_id, vocabulary_id)
             );
             CREATE TABLE IF NOT EXISTS concept_labelled_texts (
               tenant_id TEXT NOT NULL,
               library_id TEXT NOT NULL,
               vocabulary_id TEXT NOT NULL,
               chunk_hash TEXT NOT NULL,
               matches_json TEXT NOT NULL,
               PRIMARY KEY (tenant_id, library_id, vocabulary_id, chunk_hash)
             );
             CREATE TABLE IF NOT EXISTS concept_labelled_scopes (
               tenant_id TEXT NOT NULL,
               library_id TEXT NOT NULL,
               vocabulary_id TEXT NOT NULL,
               scope_key TEXT NOT NULL,
               documents_revision TEXT NOT NULL,
               sources_json TEXT NOT NULL,
               PRIMARY KEY (tenant_id, library_id, vocabulary_id, scope_key)
             );
             UPDATE catalog_meta SET schema_version = 15;
             COMMIT;",
        )?;
        version = 15;
    }
    if version == 15 {
        connection.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE IF NOT EXISTS concept_vector_parts (
               tenant_id TEXT NOT NULL,
               library_id TEXT NOT NULL,
               vocabulary_id TEXT NOT NULL,
               digest TEXT NOT NULL,
               model TEXT NOT NULL,
               part INTEGER NOT NULL,
               parts INTEGER NOT NULL,
               payload_json TEXT NOT NULL,
               PRIMARY KEY (tenant_id, library_id, vocabulary_id, part)
             );
             UPDATE catalog_meta SET schema_version = 16;
             COMMIT;",
        )?;
        version = 16;
    }
    if version != CATALOG_SCHEMA_VERSION {
        return Err(StorageError::MigrationRequired {
            incompatible_fields: vec!["catalog_schema_version"],
        });
    }
    connection.execute_batch("BEGIN IMMEDIATE;")?;
    let mut statement = connection.prepare("PRAGMA table_info(jobs)")?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    for (name, definition) in [
        ("completed", "INTEGER NOT NULL DEFAULT 0"),
        ("total", "INTEGER NOT NULL DEFAULT 1"),
    ] {
        if !columns.iter().any(|column| column == name) {
            connection
                .execute_batch(&format!("ALTER TABLE jobs ADD COLUMN {name} {definition}"))?;
        }
    }
    connection.execute_batch("COMMIT;")?;
    Ok(())
}

pub(crate) fn load_manifest(
    transaction: &Transaction<'_>,
    tenant_id: &str,
    library_id: &str,
) -> Result<LibraryIndexManifest, StorageError> {
    let manifest = transaction
        .query_row(
            "SELECT manifest_json FROM libraries
             WHERE tenant_id = ?1 AND library_id = ?2",
            params![tenant_id, library_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .ok_or(StorageError::LibraryNotRegistered)?;
    Ok(serde_json::from_str(&manifest)?)
}

pub(crate) fn insert_occurrence(
    transaction: &Transaction<'_>,
    staged: &StagedGeneration,
    occurrence: &Occurrence,
) -> Result<(), StorageError> {
    for (value, field) in [
        (occurrence.occurrence_id.as_str(), "occurrence_id"),
        (occurrence.source_id.as_str(), "source_id"),
        (occurrence.root_id.as_str(), "root_id"),
        (occurrence.media_type.as_str(), "media_type"),
    ] {
        validate_identifier(value, field)?;
    }
    if let Some(workspace_id) = &occurrence.workspace_id {
        validate_identifier(workspace_id, "workspace_id")?;
    }
    transaction.execute(
        "INSERT INTO occurrences
         (occurrence_id, tenant_id, library_id, document_id, generation,
          source_id, root_id, workspace_id, media_type, modified_at_ms,
          available, provenance)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(occurrence_id, generation) DO UPDATE SET
           tenant_id = excluded.tenant_id,
           library_id = excluded.library_id,
           document_id = excluded.document_id,
           source_id = excluded.source_id,
           root_id = excluded.root_id,
           workspace_id = excluded.workspace_id,
           media_type = excluded.media_type,
           modified_at_ms = excluded.modified_at_ms,
           available = excluded.available,
           provenance = excluded.provenance",
        params![
            occurrence.occurrence_id,
            staged.tenant_id,
            staged.library_id,
            staged.document_id,
            i64_generation(staged.generation)?,
            occurrence.source_id,
            occurrence.root_id,
            occurrence.workspace_id,
            occurrence.media_type,
            occurrence.modified_at_ms,
            i64::from(occurrence.available),
            occurrence.provenance
        ],
    )?;
    Ok(())
}

pub(crate) fn insert_record(
    transaction: &Transaction<'_>,
    staged: &StagedGeneration,
    record: &StagedRecord,
) -> Result<(), StorageError> {
    validate_identifier(&record.record_id, "record_id")?;
    validate_identifier(&record.occurrence_id, "occurrence_id")?;
    validate_identifier(&record.record_kind, "record_kind")?;
    if let Some(concept_id) = &record.concept_id {
        validate_identifier(concept_id, "concept_id")?;
    }
    if !staged
        .occurrences
        .iter()
        .any(|occurrence| occurrence.occurrence_id == record.occurrence_id)
    {
        return Err(StorageError::InvalidIdentifier("record occurrence"));
    }
    let existing_record_key = transaction
        .query_row(
            "SELECT cache_key FROM records WHERE record_id = ?1",
            [&record.record_id],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .optional()?;
    if let Some(existing_record_key) = existing_record_key {
        if existing_record_key.as_slice() == record.cache_key.as_bytes() {
            replace_record_facets(transaction, staged, record)?;
            return Ok(());
        }
        return Err(StorageError::CacheConflict);
    }
    let record_line = record
        .record_line
        .map(|line| i64::try_from(line).map_err(|_| StorageError::CorruptCatalog))
        .transpose()?;
    let vector_bytes = encode_vector(&record.vector);
    let existing = transaction
        .query_row(
            "SELECT vector FROM vectors WHERE cache_key = ?1",
            [record.cache_key.as_bytes().as_slice()],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .optional()?;
    if existing
        .as_deref()
        .is_some_and(|value| value != vector_bytes)
    {
        return Err(StorageError::CacheConflict);
    }

    transaction.execute(
        "INSERT INTO vectors (cache_key, dimensions, vector, reference_count)
         VALUES (?1, ?2, ?3, 0)
         ON CONFLICT(cache_key) DO NOTHING",
        params![
            record.cache_key.as_bytes().as_slice(),
            i64::try_from(record.vector.len()).map_err(|_| StorageError::CorruptCatalog)?,
            vector_bytes,
        ],
    )?;
    let inserted = transaction.execute(
        "INSERT INTO records
         (record_id, tenant_id, library_id, document_id, occurrence_id,
          generation, record_line, cache_key, record_kind, excerpt, content, token_count,
          section_path_json, structural_role, provenance, source_position,
          generated, concept_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                 ?14, ?15, ?16, ?17, ?18)
         ON CONFLICT(record_id) DO NOTHING",
        params![
            record.record_id,
            staged.tenant_id,
            staged.library_id,
            staged.document_id,
            record.occurrence_id,
            i64_generation(staged.generation)?,
            record_line,
            record.cache_key.as_bytes().as_slice(),
            record.record_kind,
            record.excerpt,
            record.content,
            i64::from(record.token_count),
            serde_json::to_string(&record.section_path)?,
            record.structural_role,
            record.provenance,
            i64::from(record.source_position),
            i64::from(record.generated),
            record.concept_id,
        ],
    )?;
    if inserted != 0 {
        transaction.execute(
            "UPDATE vectors SET reference_count = reference_count + 1
             WHERE cache_key = ?1",
            [record.cache_key.as_bytes().as_slice()],
        )?;
        replace_record_facets(transaction, staged, record)?;
    }
    Ok(())
}

fn replace_record_facets(
    transaction: &Transaction<'_>,
    staged: &StagedGeneration,
    record: &StagedRecord,
) -> Result<(), StorageError> {
    let record_line = record
        .record_line
        .map(|line| i64::try_from(line).map_err(|_| StorageError::CorruptCatalog))
        .transpose()?;
    transaction.execute(
        "UPDATE records SET record_line = ?2 WHERE record_id = ?1",
        params![record.record_id, record_line],
    )?;
    transaction.execute(
        "DELETE FROM record_facets WHERE record_id = ?1",
        [&record.record_id],
    )?;
    for (key, value) in &record.facets {
        validate_identifier(key, "facet key")?;
        let line = record
            .record_line
            .ok_or(StorageError::InvalidIdentifier("record_line"))?;
        let line = i64::try_from(line).map_err(|_| StorageError::CorruptCatalog)?;
        let (kind, value_num, value_text) = match value {
            fm_semantic_conversion::FacetValue::Date { unix_ms, raw } => {
                ("date", Some(*unix_ms as f64), Some(raw.clone()))
            }
            fm_semantic_conversion::FacetValue::Text(text) => ("text", None, Some(text.clone())),
            fm_semantic_conversion::FacetValue::Number(number) => {
                if !number.is_finite() {
                    return Err(StorageError::CorruptCatalog);
                }
                ("number", Some(*number), None)
            }
            fm_semantic_conversion::FacetValue::Category(text) => {
                ("category", None, Some(text.clone()))
            }
        };
        transaction.execute(
            "INSERT INTO record_facets
             (record_id, document_id, record_line, key, type, value_num, value_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                record.record_id,
                staged.document_id,
                line,
                key,
                kind,
                value_num,
                value_text
            ],
        )?;
    }
    Ok(())
}

pub(crate) fn validate_staged_generation(staged: &StagedGeneration) -> Result<(), StorageError> {
    for (value, field) in [
        (staged.tenant_id.as_str(), "tenant_id"),
        (staged.library_id.as_str(), "library_id"),
        (staged.document_id.as_str(), "document_id"),
        (staged.content_hash.as_str(), "content_hash"),
    ] {
        validate_identifier(value, field)?;
    }
    if staged.generation == 0 {
        return Err(StorageError::InvalidIdentifier("generation"));
    }
    Ok(())
}

pub(crate) fn validate_identifier(value: &str, field: &'static str) -> Result<(), StorageError> {
    if value.is_empty()
        || value.len() > 1_024
        || value
            .bytes()
            .any(|byte| byte == 0 || byte.is_ascii_control())
    {
        return Err(StorageError::InvalidIdentifier(field));
    }
    Ok(())
}

pub(crate) fn i64_generation(value: u64) -> Result<i64, StorageError> {
    i64::try_from(value).map_err(|_| StorageError::CorruptCatalog)
}

pub(crate) fn encode_vector(vector: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(std::mem::size_of_val(vector));
    for value in vector {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

pub(crate) fn decode_vector(bytes: &[u8]) -> Result<Vec<f32>, StorageError> {
    if !bytes.len().is_multiple_of(std::mem::size_of::<f32>()) {
        return Err(StorageError::CorruptCatalog);
    }
    Ok(bytes
        .as_chunks::<{ std::mem::size_of::<f32>() }>()
        .0
        .iter()
        .map(|encoded| f32::from_le_bytes(*encoded))
        .collect())
}
