//! Photo vectors in the worker's semantic storage (task 0425).
//!
//! Photos are identified by opaque ids chosen by the host; the worker never sees a path, a name
//! or a caption. Vectors live in the same storage as document vectors, with the same rules:
//!
//! * the SQLite catalogue (`photo_vectors`, in the worker's `catalog.sqlite`) is authoritative
//!   and holds each vector, so the Zvec collection is derived data that can always be rebuilt
//!   from it ([`PhotoVectorStore::open`] rebuilds when the collection is missing, has another
//!   schema version, or disagrees with the catalogue);
//! * a write goes catalogue first, together with a write-ahead journal row
//!   (`photo_index_journal`), then to Zvec, then the journal row is cleared; a crash in between
//!   is replayed on the next open, like the document path's pending media cleanup;
//! * the collection is a dedicated Zvec collection (`zvec-photos` beside the document
//!   collection) behind the same single-writer lock, with its own schema version
//!   ([`PHOTO_COLLECTION_SCHEMA_VERSION`]) that never forces a document reindex;
//! * search candidates from Zvec are untrusted: they are re-authorised against the catalogue
//!   before they leave storage.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use rusqlite::{OptionalExtension, params};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

use crate::embedding::EmbeddingError;
use crate::ingestion::EmbeddingProvider;
use crate::photo_clusters::{
    MAX_CLUSTER_PHOTOS, PhotoClusterError, PhotoClusterRequest, PhotoClusters, cluster_vectors,
};
use crate::semantic_storage::{
    QueryFilters, SemanticCatalog, StorageError, VectorIndexKind, decode_vector, encode_vector,
    validate_identifier,
};
use crate::zvec_storage::{ZvecRecord, ZvecStorage, ZvecStorageError};

/// Schema version of the photos collection. Independent of the document collection's.
pub const PHOTO_COLLECTION_SCHEMA_VERSION: u32 = 1;
/// Name of the photos collection directory beside the document collection.
pub const PHOTO_COLLECTION_DIRECTORY: &str = "zvec-photos";
/// Largest reduced image accepted for embedding; below the 1 MiB protocol message ceiling.
pub const MAX_PHOTO_BYTES: usize = 960 * 1024;
/// Longest caption text accepted for embedding, in bytes.
pub const MAX_PHOTO_TEXT_BYTES: usize = 16 * 1024;
/// Most ids in one delete request.
pub const MAX_PHOTO_DELETE_BATCH: usize = 1_024;
/// Most hits one search returns.
pub const MAX_PHOTO_SEARCH_RESULTS: usize = 500;
/// Most photos scored against labels in one request (task 0433).
pub const MAX_LABEL_SCORE_PHOTOS: usize = 64;
/// Most labels in one scoring request.
pub const MAX_LABELS: usize = 512;
/// Longest label text, in bytes.
pub const MAX_LABEL_BYTES: usize = 256;
/// Label vectors kept per model; the cache is cleared when it would grow past this.
const LABEL_CACHE_LIMIT: usize = 4_096;

const PHOTO_ROOT_ID: &str = "photos";
const SCHEMA_META_KEY: &str = "collection_schema_version";
const REBUILD_BATCH: usize = 256;

/// Why a photo-vector operation failed.
#[derive(Debug, Error)]
pub enum PhotoVectorError {
    /// The catalogue failed.
    #[error("photo catalogue failed: {0}")]
    Storage(#[from] StorageError),
    /// The Zvec collection failed.
    #[error("photo collection failed: {0}")]
    Zvec(#[from] ZvecStorageError),
    /// The model could not embed the input.
    #[error("embedding failed: {0}")]
    Embedding(String),
    /// The operation was cancelled.
    #[error("cancelled")]
    Cancelled,
    /// The request exceeds a bound or is malformed.
    #[error("invalid photo request: {0}")]
    Invalid(&'static str),
    /// A stored vector has another size than the active model produces.
    #[error("photo vector has {actual} dimensions, expected {expected}")]
    DimensionMismatch {
        /// Dimensions of the active model.
        expected: usize,
        /// Dimensions supplied.
        actual: usize,
    },
}

impl From<EmbeddingError> for PhotoVectorError {
    fn from(error: EmbeddingError) -> Self {
        match error {
            EmbeddingError::Cancelled => Self::Cancelled,
            other => Self::Embedding(other.to_string()),
        }
    }
}

/// One search hit.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoHit {
    /// The host's opaque photo id.
    pub photo_id: String,
    /// Cosine similarity.
    pub score: f64,
}

/// One reduced image to embed.
#[derive(Debug, Clone, Copy)]
pub struct PhotoImage<'a> {
    /// The host's opaque photo id.
    pub photo_id: &'a str,
    /// Media type of `bytes`.
    pub media_type: &'a str,
    /// Source modification time in Unix milliseconds.
    pub modified_at_ms: i64,
    /// Bounded reduced-image bytes.
    pub bytes: &'a [u8],
}

/// What is stored, for status reporting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoStoreStatus {
    /// Vectors in the scope.
    pub stored: u64,
    /// Version of the photos collection schema.
    pub collection_schema_version: u32,
}

fn record_id(tenant_id: &str, library_id: &str, photo_id: &str) -> String {
    format!("photo/{tenant_id}/{library_id}/{photo_id}")
}

/// Catalogue operations for photo vectors.
impl SemanticCatalog {
    fn photo_validate(
        tenant_id: &str,
        library_id: &str,
        photo_id: &str,
    ) -> Result<(), StorageError> {
        validate_identifier(tenant_id, "tenant_id")?;
        validate_identifier(library_id, "library_id")?;
        validate_identifier(photo_id, "photo_id")
    }

    /// Stores (or replaces) a photo vector and journals the pending index write.
    pub(crate) fn photo_vector_put(
        &self,
        tenant_id: &str,
        library_id: &str,
        photo_id: &str,
        media_type: &str,
        modified_at_ms: i64,
        vector: &[f32],
    ) -> Result<(), StorageError> {
        Self::photo_validate(tenant_id, library_id, photo_id)?;
        if vector.iter().any(|value| !value.is_finite()) {
            return Err(StorageError::NonFiniteVector);
        }
        let dimensions = i64::try_from(vector.len()).map_err(|_| StorageError::CorruptCatalog)?;
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        transaction.execute(
            "INSERT INTO photo_vectors
               (tenant_id, library_id, photo_id, media_type, modified_at_ms, dimensions, vector)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (tenant_id, library_id, photo_id) DO UPDATE SET
               media_type = excluded.media_type,
               modified_at_ms = excluded.modified_at_ms,
               dimensions = excluded.dimensions,
               vector = excluded.vector",
            params![
                tenant_id,
                library_id,
                photo_id,
                media_type,
                modified_at_ms,
                dimensions,
                encode_vector(vector)
            ],
        )?;
        transaction.execute(
            "INSERT OR IGNORE INTO photo_index_journal (tenant_id, library_id, photo_id)
             VALUES (?1, ?2, ?3)",
            params![tenant_id, library_id, photo_id],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Removes photo vectors and journals the pending index deletes. Returns the ids that
    /// existed (and therefore are in the collection, by the write protocol's invariant).
    pub(crate) fn photo_vector_remove(
        &self,
        tenant_id: &str,
        library_id: &str,
        photo_ids: &[String],
    ) -> Result<Vec<String>, StorageError> {
        validate_identifier(tenant_id, "tenant_id")?;
        validate_identifier(library_id, "library_id")?;
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        let mut removed = Vec::new();
        for photo_id in photo_ids {
            validate_identifier(photo_id, "photo_id")?;
            let deleted = transaction.execute(
                "DELETE FROM photo_vectors
                 WHERE tenant_id = ?1 AND library_id = ?2 AND photo_id = ?3",
                params![tenant_id, library_id, photo_id],
            )?;
            if deleted > 0 {
                removed.push(photo_id.clone());
            }
            transaction.execute(
                "INSERT OR IGNORE INTO photo_index_journal (tenant_id, library_id, photo_id)
                 VALUES (?1, ?2, ?3)",
                params![tenant_id, library_id, photo_id],
            )?;
        }
        transaction.commit()?;
        Ok(removed)
    }

    /// Journalled index writes not yet confirmed.
    pub(crate) fn photo_journal(&self) -> Result<Vec<(String, String, String)>, StorageError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT tenant_id, library_id, photo_id FROM photo_index_journal
             ORDER BY tenant_id, library_id, photo_id",
        )?;
        let rows = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Clears journal rows whose index write was applied.
    pub(crate) fn photo_journal_clear(
        &self,
        entries: &[(String, String, String)],
    ) -> Result<(), StorageError> {
        let mut connection = self.connection()?;
        let transaction = connection.transaction()?;
        for (tenant_id, library_id, photo_id) in entries {
            transaction.execute(
                "DELETE FROM photo_index_journal
                 WHERE tenant_id = ?1 AND library_id = ?2 AND photo_id = ?3",
                params![tenant_id, library_id, photo_id],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    fn photo_vector_row(
        &self,
        tenant_id: &str,
        library_id: &str,
        photo_id: &str,
    ) -> Result<Option<PhotoRow>, StorageError> {
        let row = self
            .connection()?
            .query_row(
                "SELECT media_type, modified_at_ms, vector FROM photo_vectors
                 WHERE tenant_id = ?1 AND library_id = ?2 AND photo_id = ?3",
                params![tenant_id, library_id, photo_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, Vec<u8>>(2)?,
                    ))
                },
            )
            .optional()?;
        row.map(|(media_type, modified_at_ms, vector)| {
            Ok(PhotoRow {
                media_type,
                modified_at_ms,
                vector: decode_vector(&vector)?,
            })
        })
        .transpose()
    }

    /// One page of every stored photo vector, ordered, for rebuilding the collection.
    fn photo_vector_batch(
        &self,
        after: Option<&(String, String, String)>,
        limit: usize,
    ) -> Result<Vec<(String, String, String, PhotoRow)>, StorageError> {
        let limit = i64::try_from(limit).map_err(|_| StorageError::InvalidLimit)?;
        let (after_tenant, after_library, after_photo) = after
            .map(|(t, l, p)| (t.as_str(), l.as_str(), p.as_str()))
            .unwrap_or(("", "", ""));
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT tenant_id, library_id, photo_id, media_type, modified_at_ms, vector
             FROM photo_vectors
             WHERE (tenant_id, library_id, photo_id) > (?1, ?2, ?3)
             ORDER BY tenant_id, library_id, photo_id
             LIMIT ?4",
        )?;
        let rows = statement
            .query_map(
                params![after_tenant, after_library, after_photo, limit],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, Vec<u8>>(5)?,
                    ))
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(
                |(tenant, library, photo, media_type, modified_at_ms, vector)| {
                    Ok((
                        tenant,
                        library,
                        photo,
                        PhotoRow {
                            media_type,
                            modified_at_ms,
                            vector: decode_vector(&vector)?,
                        },
                    ))
                },
            )
            .collect()
    }

    /// Vectors stored, all scopes (`None`) or one.
    pub(crate) fn photo_vector_count(
        &self,
        scope: Option<(&str, &str)>,
    ) -> Result<u64, StorageError> {
        let connection = self.connection()?;
        let count: i64 = match scope {
            Some((tenant, library)) => connection.query_row(
                "SELECT COUNT(*) FROM photo_vectors WHERE tenant_id = ?1 AND library_id = ?2",
                params![tenant, library],
                |row| row.get(0),
            )?,
            None => {
                connection.query_row("SELECT COUNT(*) FROM photo_vectors", [], |row| row.get(0))?
            }
        };
        Ok(u64::try_from(count).unwrap_or(0))
    }

    fn photo_meta(&self, key: &str) -> Result<Option<String>, StorageError> {
        Ok(self
            .connection()?
            .query_row(
                "SELECT value FROM photo_meta WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?)
    }

    fn photo_meta_set(&self, key: &str, value: &str) -> Result<(), StorageError> {
        self.connection()?.execute(
            "INSERT INTO photo_meta (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// The photo ids of a scope that the catalogue authorises, out of `candidates`.
    fn photo_authorized(
        &self,
        tenant_id: &str,
        library_id: &str,
        candidates: &[String],
    ) -> Result<BTreeSet<String>, StorageError> {
        let connection = self.connection()?;
        let mut statement = connection.prepare(
            "SELECT 1 FROM photo_vectors
             WHERE tenant_id = ?1 AND library_id = ?2 AND photo_id = ?3",
        )?;
        let mut allowed = BTreeSet::new();
        for candidate in candidates {
            if statement
                .query_row(params![tenant_id, library_id, candidate], |_| Ok(()))
                .optional()?
                .is_some()
            {
                allowed.insert(candidate.clone());
            }
        }
        Ok(allowed)
    }
}

struct PhotoRow {
    media_type: String,
    modified_at_ms: i64,
    vector: Vec<f32>,
}

/// The photo vectors of one worker: catalogue rows plus the derived Zvec collection.
pub struct PhotoVectorStore {
    catalog: SemanticCatalog,
    index: ZvecStorage,
    dimensions: usize,
}

impl PhotoVectorStore {
    /// Opens the store, rebuilding the collection from the catalogue when it is missing, has
    /// another schema version or disagrees with the catalogue, and replaying the journal.
    ///
    /// # Errors
    ///
    /// Catalogue, collection or lock failures.
    pub fn open(
        catalog: SemanticCatalog,
        collection_directory: &Path,
        dimensions: usize,
    ) -> Result<Self, PhotoVectorError> {
        let version_matches = catalog.photo_meta(SCHEMA_META_KEY)?.as_deref()
            == Some(PHOTO_COLLECTION_SCHEMA_VERSION.to_string().as_str());
        let mut index = if version_matches
            && collection_directory.exists()
            && !ZvecStorage::migration_pending(collection_directory)
        {
            ZvecStorage::open(collection_directory, dimensions, false).ok()
        } else {
            None
        };
        if let Some(open) = &index {
            // Replay first, then compare: the journal explains any legitimate difference.
            replay_journal(&catalog, open)?;
            let expected = catalog.photo_vector_count(None)?;
            if open.document_count()? != expected {
                index = None;
            }
        }
        let index = match index {
            Some(index) => index,
            None => {
                rebuild(&catalog, collection_directory, dimensions)?;
                let index = ZvecStorage::open(collection_directory, dimensions, false)?;
                // The rebuilt collection contains exactly the catalogue: nothing left to replay.
                let pending = catalog.photo_journal()?;
                catalog.photo_journal_clear(&pending)?;
                index
            }
        };
        catalog.photo_meta_set(
            SCHEMA_META_KEY,
            &PHOTO_COLLECTION_SCHEMA_VERSION.to_string(),
        )?;
        Ok(Self {
            catalog,
            index,
            dimensions,
        })
    }

    /// Stores the vector of one photo (replacing an earlier one).
    ///
    /// # Errors
    ///
    /// Dimension, catalogue or collection failures.
    pub fn put(
        &self,
        tenant_id: &str,
        library_id: &str,
        photo_id: &str,
        media_type: &str,
        modified_at_ms: i64,
        vector: Vec<f32>,
    ) -> Result<(), PhotoVectorError> {
        if vector.len() != self.dimensions {
            return Err(PhotoVectorError::DimensionMismatch {
                expected: self.dimensions,
                actual: vector.len(),
            });
        }
        self.catalog.photo_vector_put(
            tenant_id,
            library_id,
            photo_id,
            media_type,
            modified_at_ms,
            &vector,
        )?;
        let record = zvec_record(
            tenant_id,
            library_id,
            photo_id,
            &PhotoRow {
                media_type: media_type.to_owned(),
                modified_at_ms,
                vector,
            },
        );
        self.index.upsert(&[record])?;
        self.catalog.photo_journal_clear(&[(
            tenant_id.to_owned(),
            library_id.to_owned(),
            photo_id.to_owned(),
        )])?;
        Ok(())
    }

    /// Deletes photo vectors; ids that are not stored are ignored. Returns how many were stored.
    ///
    /// # Errors
    ///
    /// Catalogue or collection failures.
    pub fn delete(
        &self,
        tenant_id: &str,
        library_id: &str,
        photo_ids: &[String],
    ) -> Result<usize, PhotoVectorError> {
        if photo_ids.len() > MAX_PHOTO_DELETE_BATCH {
            return Err(PhotoVectorError::Invalid("too many photo ids"));
        }
        let removed = self
            .catalog
            .photo_vector_remove(tenant_id, library_id, photo_ids)?;
        // Only ids the catalogue held are in the collection (Zvec reports a delete of an
        // absent key as a failure), so the common path needs no scan of the collection.
        let ids: Vec<String> = removed
            .iter()
            .map(|id| record_id(tenant_id, library_id, id))
            .collect();
        if !ids.is_empty() {
            self.index
                .delete(&ids.iter().map(String::as_str).collect::<Vec<_>>())?;
        }
        let journal: Vec<_> = photo_ids
            .iter()
            .map(|id| (tenant_id.to_owned(), library_id.to_owned(), id.clone()))
            .collect();
        self.catalog.photo_journal_clear(&journal)?;
        Ok(removed.len())
    }

    /// The nearest photos to `vector`, best first, authorised against the catalogue.
    ///
    /// # Errors
    ///
    /// Bound, catalogue or collection failures.
    pub fn search(
        &self,
        tenant_id: &str,
        library_id: &str,
        vector: &[f32],
        maximum: usize,
    ) -> Result<Vec<PhotoHit>, PhotoVectorError> {
        if maximum == 0 || maximum > MAX_PHOTO_SEARCH_RESULTS {
            return Err(PhotoVectorError::Invalid("result count out of range"));
        }
        validate_identifier(tenant_id, "tenant_id")?;
        validate_identifier(library_id, "library_id")?;
        let filters = QueryFilters {
            tenant_id: tenant_id.to_owned(),
            library_id: Some(library_id.to_owned()),
            root_id: Some(PHOTO_ROOT_ID.to_owned()),
            ..QueryFilters::default()
        };
        let candidates = self.index.query_scored_records(vector, maximum, &filters)?;
        let prefix = record_id(tenant_id, library_id, "");
        let ids: Vec<String> = candidates
            .iter()
            .filter_map(|candidate| candidate.record_id.strip_prefix(&prefix).map(str::to_owned))
            .collect();
        let allowed = self.catalog.photo_authorized(tenant_id, library_id, &ids)?;
        Ok(candidates
            .into_iter()
            .filter_map(|candidate| {
                let photo_id = candidate.record_id.strip_prefix(&prefix)?.to_owned();
                allowed.contains(&photo_id).then_some(PhotoHit {
                    photo_id,
                    score: f64::from(candidate.score),
                })
            })
            .collect())
    }

    /// What is stored for a scope.
    ///
    /// # Errors
    ///
    /// Catalogue failures.
    pub fn status(
        &self,
        tenant_id: &str,
        library_id: &str,
    ) -> Result<PhotoStoreStatus, PhotoVectorError> {
        validate_identifier(tenant_id, "tenant_id")?;
        validate_identifier(library_id, "library_id")?;
        Ok(PhotoStoreStatus {
            stored: self
                .catalog
                .photo_vector_count(Some((tenant_id, library_id)))?,
            collection_schema_version: PHOTO_COLLECTION_SCHEMA_VERSION,
        })
    }

    /// Whether a vector is stored.
    ///
    /// # Errors
    ///
    /// Catalogue failures.
    pub fn contains(
        &self,
        tenant_id: &str,
        library_id: &str,
        photo_id: &str,
    ) -> Result<bool, PhotoVectorError> {
        Ok(self
            .catalog
            .photo_vector_row(tenant_id, library_id, photo_id)?
            .is_some())
    }

    /// The stored vector of a photo, when there is one.
    ///
    /// # Errors
    ///
    /// Catalogue failures.
    pub fn vector(
        &self,
        tenant_id: &str,
        library_id: &str,
        photo_id: &str,
    ) -> Result<Option<Vec<f32>>, PhotoVectorError> {
        Ok(self
            .catalog
            .photo_vector_row(tenant_id, library_id, photo_id)?
            .map(|row| row.vector))
    }

    /// Dimensions of the stored vectors.
    #[must_use]
    pub const fn dimensions(&self) -> usize {
        self.dimensions
    }
}

/// Cosine similarity; 0 for a zero vector or vectors of different sizes.
#[must_use]
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    let (mut dot, mut norm_a, mut norm_b) = (0.0_f32, 0.0_f32, 0.0_f32);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if norm_a <= f32::EPSILON || norm_b <= f32::EPSILON {
        0.0
    } else {
        dot / (norm_a.sqrt() * norm_b.sqrt())
    }
}

/// One photo's similarity to each requested label.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoLabelRow {
    /// The host's opaque photo id.
    pub photo_id: String,
    /// Cosine similarity per label, in the order of the request.
    pub scores: Vec<f32>,
}

fn zvec_record(tenant_id: &str, library_id: &str, photo_id: &str, row: &PhotoRow) -> ZvecRecord {
    ZvecRecord {
        record_id: record_id(tenant_id, library_id, photo_id),
        tenant_id: tenant_id.to_owned(),
        library_id: library_id.to_owned(),
        root_id: PHOTO_ROOT_ID.to_owned(),
        workspace_id: None,
        media_type: row.media_type.clone(),
        modified_at_ms: row.modified_at_ms,
        concept_id: None,
        generation: 1,
        content: String::new(),
        embedding: row.vector.clone(),
    }
}

/// Deletes ids from the collection, tolerating ids it does not hold (journal replay only: it
/// scans the collection's ids).
fn delete_from_index(
    index: &ZvecStorage,
    entries: &[(String, String, String)],
) -> Result<(), PhotoVectorError> {
    if entries.is_empty() {
        return Ok(());
    }
    let present: BTreeSet<String> = index.record_ids()?.into_iter().collect();
    let ids: Vec<String> = entries
        .iter()
        .map(|(tenant, library, photo)| record_id(tenant, library, photo))
        .filter(|id| present.contains(id))
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    index.delete(&ids.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(())
}

/// Applies journalled writes to the collection: the catalogue row decides upsert or delete.
fn replay_journal(catalog: &SemanticCatalog, index: &ZvecStorage) -> Result<(), PhotoVectorError> {
    let pending = catalog.photo_journal()?;
    if pending.is_empty() {
        return Ok(());
    }
    let mut upserts = Vec::new();
    let mut deletes = Vec::new();
    for entry in &pending {
        match catalog.photo_vector_row(&entry.0, &entry.1, &entry.2)? {
            Some(row) => upserts.push(zvec_record(&entry.0, &entry.1, &entry.2, &row)),
            None => deletes.push(entry.clone()),
        }
    }
    index.upsert(&upserts)?;
    delete_from_index(index, &deletes)?;
    index.flush()?;
    catalog.photo_journal_clear(&pending)?;
    Ok(())
}

/// Rebuilds the collection from the catalogue, replacing any existing one.
fn rebuild(
    catalog: &SemanticCatalog,
    collection_directory: &Path,
    dimensions: usize,
) -> Result<(), PhotoVectorError> {
    // `migrate_vector_only_with` keeps a current collection as it is; a forced rebuild starts
    // from nothing.
    if collection_directory.exists() && !ZvecStorage::migration_pending(collection_directory) {
        std::fs::remove_dir_all(collection_directory).map_err(ZvecStorageError::from)?;
    }
    ZvecStorage::migrate_vector_only_with::<PhotoVectorError, _>(
        collection_directory,
        dimensions,
        VectorIndexKind::Flat,
        |staging| {
            let mut after: Option<(String, String, String)> = None;
            let mut written = 0_u64;
            loop {
                let batch = catalog.photo_vector_batch(after.as_ref(), REBUILD_BATCH)?;
                if batch.is_empty() {
                    break;
                }
                after = batch.last().map(|(tenant, library, photo, _)| {
                    (tenant.clone(), library.clone(), photo.clone())
                });
                let mut records = Vec::with_capacity(batch.len());
                for (tenant, library, photo, row) in &batch {
                    if row.vector.len() != dimensions {
                        // A vector of another model cannot be searched; it is re-embedded
                        // when its photo is next processed.
                        continue;
                    }
                    records.push(zvec_record(tenant, library, photo, row));
                }
                staging.upsert(&records)?;
                written += records.len() as u64;
            }
            Ok(written)
        },
    )?;
    Ok(())
}

/// Embeds photos and text queries with the active EmbeddingGemma 2 model and keeps the vectors.
pub struct PhotoVectorService {
    store: Arc<PhotoVectorStore>,
    images: Arc<dyn EmbeddingProvider>,
    queries: Arc<dyn EmbeddingProvider>,
    model: String,
    images_enabled: bool,
    /// Label text vectors of this model (task 0433); the service is built per library and
    /// model, so the cache is too.
    label_vectors: Mutex<HashMap<String, Vec<f32>>>,
    /// Face detection and face vectors (task 0427); `None` unless the faces component is
    /// installed.
    #[cfg(feature = "faces")]
    faces: Option<Arc<crate::face_vectors::FaceVectorService>>,
}

impl PhotoVectorService {
    /// `images` embeds reduced images (the document-role provider) and caption text, `queries`
    /// embeds search text into the same space. `images_enabled` says whether the library can
    /// embed images at all; caption text works on every library (task 0426).
    #[must_use]
    pub fn new(
        store: Arc<PhotoVectorStore>,
        images: Arc<dyn EmbeddingProvider>,
        queries: Arc<dyn EmbeddingProvider>,
        images_enabled: bool,
    ) -> Self {
        let identity = images.identity();
        let model = format!("{}@{}", identity.model_id, identity.model_revision);
        Self {
            store,
            images,
            queries,
            model,
            images_enabled,
            label_vectors: Mutex::new(HashMap::new()),
            #[cfg(feature = "faces")]
            faces: None,
        }
    }

    /// Serves face detection and face vectors too (task 0427).
    #[cfg(feature = "faces")]
    #[must_use]
    pub fn with_faces(mut self, faces: Arc<crate::face_vectors::FaceVectorService>) -> Self {
        self.faces = Some(faces);
        self
    }

    /// The face service, when the faces component is loaded.
    #[cfg(feature = "faces")]
    #[must_use]
    pub fn faces(&self) -> Option<&Arc<crate::face_vectors::FaceVectorService>> {
        self.faces.as_ref()
    }

    /// Whether the library embeds images.
    #[must_use]
    pub const fn images_enabled(&self) -> bool {
        self.images_enabled
    }

    /// Embeds a photo's caption text with the library's text model (document role) and stores
    /// it, replacing the photo's earlier text vector. Call it with the host's text scope.
    ///
    /// # Errors
    ///
    /// Bound, embedding, catalogue or collection failures; cancellation.
    pub fn embed_caption(
        &self,
        tenant_id: &str,
        library_id: &str,
        photo_id: &str,
        text: &str,
        cancellation: &CancellationToken,
    ) -> Result<(), PhotoVectorError> {
        if text.trim().is_empty() || text.len() > MAX_PHOTO_TEXT_BYTES {
            return Err(PhotoVectorError::Invalid("text length out of range"));
        }
        validate_identifier(photo_id, "photo_id")?;
        let vectors = self.images.embed(&[text.to_owned()], cancellation)?;
        let vector = vectors
            .into_iter()
            .next()
            .ok_or(PhotoVectorError::Embedding("no vector returned".to_owned()))?;
        if cancellation.is_cancelled() {
            return Err(PhotoVectorError::Cancelled);
        }
        self.store
            .put(tenant_id, library_id, photo_id, "text/plain", 0, vector)
    }

    /// The embedding model identity the stored vectors belong to.
    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The underlying store.
    #[must_use]
    pub fn store(&self) -> &PhotoVectorStore {
        &self.store
    }

    /// Embeds one reduced image and stores its vector.
    ///
    /// # Errors
    ///
    /// Bound, embedding, catalogue or collection failures; cancellation.
    pub fn embed_photo(
        &self,
        tenant_id: &str,
        library_id: &str,
        image: &PhotoImage<'_>,
        cancellation: &CancellationToken,
    ) -> Result<(), PhotoVectorError> {
        let PhotoImage {
            photo_id,
            media_type,
            modified_at_ms,
            bytes,
        } = *image;
        if !self.images_enabled {
            return Err(PhotoVectorError::Invalid(
                "this library does not embed images",
            ));
        }
        if bytes.is_empty() || bytes.len() > MAX_PHOTO_BYTES {
            return Err(PhotoVectorError::Invalid("image size out of range"));
        }
        if !matches!(media_type, "image/jpeg" | "image/png" | "image/webp") {
            return Err(PhotoVectorError::Invalid("unsupported image media type"));
        }
        validate_identifier(photo_id, "photo_id")?;
        let embedding = self.images.embed_media(media_type, bytes, cancellation)?;
        if cancellation.is_cancelled() {
            return Err(PhotoVectorError::Cancelled);
        }
        self.store.put(
            tenant_id,
            library_id,
            photo_id,
            media_type,
            modified_at_ms,
            embedding.vector,
        )
    }

    /// The photos nearest to a stored photo, best first, without the photo itself (task 0433).
    /// A photo with no stored vector has no neighbours.
    ///
    /// # Errors
    ///
    /// Bound, catalogue or collection failures.
    pub fn neighbours(
        &self,
        tenant_id: &str,
        library_id: &str,
        photo_id: &str,
        maximum: usize,
    ) -> Result<Vec<PhotoHit>, PhotoVectorError> {
        validate_identifier(photo_id, "photo_id")?;
        if maximum == 0 || maximum >= MAX_PHOTO_SEARCH_RESULTS {
            return Err(PhotoVectorError::Invalid("result count out of range"));
        }
        let Some(vector) = self.store.vector(tenant_id, library_id, photo_id)? else {
            return Ok(Vec::new());
        };
        let mut hits = self
            .store
            .search(tenant_id, library_id, &vector, maximum + 1)?;
        hits.retain(|hit| hit.photo_id != photo_id);
        hits.truncate(maximum);
        Ok(hits)
    }

    /// Scores stored photos against label texts (task 0433): the cosine similarity of each
    /// photo vector with each label, embedded as search text. Label vectors are computed once
    /// per label text and kept for this model. Photos without a stored vector are left out.
    ///
    /// # Errors
    ///
    /// Bound, embedding or catalogue failures; cancellation.
    pub fn score_labels(
        &self,
        tenant_id: &str,
        library_id: &str,
        photo_ids: &[String],
        labels: &[String],
        cancellation: &CancellationToken,
    ) -> Result<Vec<PhotoLabelRow>, PhotoVectorError> {
        if photo_ids.len() > MAX_LABEL_SCORE_PHOTOS
            || labels.is_empty()
            || labels.len() > MAX_LABELS
            || labels
                .iter()
                .any(|label| label.trim().is_empty() || label.len() > MAX_LABEL_BYTES)
        {
            return Err(PhotoVectorError::Invalid("label request out of range"));
        }
        let label_vectors = self.label_vectors_for(labels, cancellation)?;
        let mut rows = Vec::with_capacity(photo_ids.len());
        for photo_id in photo_ids {
            validate_identifier(photo_id, "photo_id")?;
            let Some(vector) = self.store.vector(tenant_id, library_id, photo_id)? else {
                continue;
            };
            rows.push(PhotoLabelRow {
                photo_id: photo_id.clone(),
                scores: label_vectors
                    .iter()
                    .map(|label| cosine(&vector, label))
                    .collect(),
            });
        }
        Ok(rows)
    }

    /// Clusters the photos of `request` (k-means, `k` in the given range chosen by silhouette over
    /// image vector plus extra features) and names one representative per cluster. Photos without
    /// a stored vector are left out.
    ///
    /// # Errors
    ///
    /// More than [`MAX_CLUSTER_PHOTOS`] ids, catalogue failures, cancellation.
    pub fn cluster_photos(
        &self,
        tenant_id: &str,
        library_id: &str,
        request: &PhotoClusterRequest,
        cancellation: &CancellationToken,
    ) -> Result<PhotoClusters, PhotoVectorError> {
        if request.photo_ids.len() > MAX_CLUSTER_PHOTOS {
            return Err(PhotoVectorError::Invalid("too many photos to cluster"));
        }
        let mut items = Vec::with_capacity(request.photo_ids.len());
        let mut seen = BTreeSet::new();
        for photo_id in &request.photo_ids {
            validate_identifier(photo_id, "photo_id")?;
            if !seen.insert(photo_id.as_str()) {
                continue;
            }
            if cancellation.is_cancelled() {
                return Err(PhotoVectorError::Cancelled);
            }
            if let Some(vector) = self.store.vector(tenant_id, library_id, photo_id)? {
                items.push((photo_id.clone(), vector));
            }
        }
        cluster_vectors(
            items,
            &request.features,
            request.min_clusters,
            request.max_clusters,
            request.max_iterations,
            request.seed,
            cancellation,
        )
        .map_err(|error| match error {
            PhotoClusterError::Invalid(reason) => PhotoVectorError::Invalid(reason),
            PhotoClusterError::Cancelled => PhotoVectorError::Cancelled,
        })
    }

    fn label_vectors_for(
        &self,
        labels: &[String],
        cancellation: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, PhotoVectorError> {
        let missing: Vec<String> = {
            let cache = self
                .label_vectors
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut missing: Vec<String> = labels
                .iter()
                .filter(|label| !cache.contains_key(*label))
                .cloned()
                .collect();
            missing.sort();
            missing.dedup();
            missing
        };
        if !missing.is_empty() {
            let embedded = self.queries.embed(&missing, cancellation)?;
            if embedded.len() != missing.len() {
                return Err(PhotoVectorError::Embedding("no vector returned".to_owned()));
            }
            let mut cache = self
                .label_vectors
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if cache.len() + missing.len() > LABEL_CACHE_LIMIT {
                cache.clear();
            }
            cache.extend(missing.into_iter().zip(embedded));
        }
        let cache = self
            .label_vectors
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        labels
            .iter()
            .map(|label| {
                cache
                    .get(label)
                    .cloned()
                    .ok_or_else(|| PhotoVectorError::Embedding("label vector missing".to_owned()))
            })
            .collect()
    }

    /// Embeds `query` and returns the nearest photos.
    ///
    /// # Errors
    ///
    /// Bound, embedding or collection failures; cancellation.
    pub fn search_text(
        &self,
        tenant_id: &str,
        library_id: &str,
        query: &str,
        maximum: usize,
        cancellation: &CancellationToken,
    ) -> Result<Vec<PhotoHit>, PhotoVectorError> {
        if query.trim().is_empty() || query.len() > 8192 {
            return Err(PhotoVectorError::Invalid("query length out of range"));
        }
        let vectors = self.queries.embed(&[query.to_owned()], cancellation)?;
        let vector = vectors
            .first()
            .ok_or(PhotoVectorError::Embedding("no vector returned".to_owned()))?;
        self.store.search(tenant_id, library_id, vector, maximum)
    }
}

/// Where the photos collection lives for a model directory.
#[must_use]
pub fn photo_collection_directory(model_directory: &Path) -> PathBuf {
    model_directory.join(PHOTO_COLLECTION_DIRECTORY)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::embedding::EmbeddingModelIdentity;
    use crate::ingestion::MediaEmbedding;

    const TENANT: &str = "device-local";
    const LIBRARY: &str = "library";

    /// Embeds an "image" whose bytes are a colour word, and text containing that word, into
    /// one shared 4-dimensional space.
    pub(crate) struct ColourEmbedder {
        identity: EmbeddingModelIdentity,
    }

    impl ColourEmbedder {
        pub(crate) fn new() -> Self {
            Self {
                identity: EmbeddingModelIdentity {
                    model_id: "test-gemma".to_owned(),
                    model_revision: "r1".to_owned(),
                    tokenizer: "t".to_owned(),
                    dimensions: 4,
                    max_input_tokens: 128,
                },
            }
        }

        fn vector(text: &str) -> Vec<f32> {
            let mut vector = [0.01_f32; 4];
            for (index, colour) in ["red", "green", "blue", "grey"].iter().enumerate() {
                if text.contains(colour) {
                    vector[index] = 1.0;
                }
            }
            let norm = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
            vector.iter().map(|v| v / norm).collect()
        }
    }

    impl EmbeddingProvider for ColourEmbedder {
        fn identity(&self) -> &EmbeddingModelIdentity {
            &self.identity
        }

        fn embed_media(
            &self,
            media_type: &str,
            bytes: &[u8],
            _cancellation: &CancellationToken,
        ) -> Result<MediaEmbedding, EmbeddingError> {
            if media_type != "image/jpeg" {
                return Err(EmbeddingError::Backend("unsupported".to_owned()));
            }
            Ok(MediaEmbedding {
                vector: Self::vector(&String::from_utf8_lossy(bytes)),
                sampled_timestamps_ms: vec![],
            })
        }

        fn embed(
            &self,
            inputs: &[String],
            _cancellation: &CancellationToken,
        ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
            Ok(inputs.iter().map(|text| Self::vector(text)).collect())
        }
    }

    pub(crate) fn service(directory: &Path) -> PhotoVectorService {
        let catalog = SemanticCatalog::open(directory.join("catalog.sqlite")).expect("catalog");
        let store = Arc::new(
            PhotoVectorStore::open(catalog, &photo_collection_directory(directory), 4)
                .expect("store"),
        );
        let embedder = Arc::new(ColourEmbedder::new());
        PhotoVectorService::new(store, embedder.clone(), embedder, true)
    }

    fn embed(service: &PhotoVectorService, id: &str, colour: &str) {
        service
            .embed_photo(
                TENANT,
                LIBRARY,
                &PhotoImage {
                    photo_id: id,
                    media_type: "image/jpeg",
                    modified_at_ms: 1,
                    bytes: colour.as_bytes(),
                },
                &CancellationToken::new(),
            )
            .expect("embed");
    }

    fn search(service: &PhotoVectorService, text: &str) -> Vec<String> {
        service
            .search_text(TENANT, LIBRARY, text, 10, &CancellationToken::new())
            .expect("search")
            .into_iter()
            .map(|hit| hit.photo_id)
            .collect()
    }

    #[test]
    fn a_text_query_finds_the_photo_with_the_matching_content_first() {
        let dir = tempfile::tempdir().expect("dir");
        let service = service(dir.path());
        embed(&service, "p-red", "a red car");
        embed(&service, "p-blue", "blue sea");
        let hits = search(&service, "red");
        assert_eq!(hits.first().map(String::as_str), Some("p-red"));
        assert_eq!(hits.len(), 2);
        let status = service.store().status(TENANT, LIBRARY).expect("status");
        assert_eq!(status.stored, 2);
        assert_eq!(
            status.collection_schema_version,
            PHOTO_COLLECTION_SCHEMA_VERSION
        );
    }

    #[test]
    fn photos_of_another_scope_are_never_returned() {
        let dir = tempfile::tempdir().expect("dir");
        let service = service(dir.path());
        embed(&service, "mine", "red");
        service
            .embed_photo(
                "other-tenant",
                LIBRARY,
                &PhotoImage {
                    photo_id: "theirs",
                    media_type: "image/jpeg",
                    modified_at_ms: 1,
                    bytes: b"red",
                },
                &CancellationToken::new(),
            )
            .expect("embed");
        assert_eq!(search(&service, "red"), ["mine"]);
    }

    #[test]
    fn deleting_removes_vectors_is_idempotent_and_ignores_unknown_ids() {
        let dir = tempfile::tempdir().expect("dir");
        let service = service(dir.path());
        embed(&service, "a", "red");
        embed(&service, "b", "red");
        let ids = vec!["a".to_owned(), "never-stored".to_owned()];
        assert_eq!(
            service
                .store()
                .delete(TENANT, LIBRARY, &ids)
                .expect("delete"),
            1
        );
        assert_eq!(
            service
                .store()
                .delete(TENANT, LIBRARY, &ids)
                .expect("again"),
            0
        );
        assert_eq!(search(&service, "red"), ["b"]);
    }

    #[test]
    fn re_embedding_a_photo_replaces_its_vector() {
        let dir = tempfile::tempdir().expect("dir");
        let service = service(dir.path());
        embed(&service, "a", "red");
        embed(&service, "a", "blue");
        assert_eq!(
            service
                .store()
                .status(TENANT, LIBRARY)
                .expect("status")
                .stored,
            1
        );
        let hits = service
            .search_text(TENANT, LIBRARY, "blue", 1, &CancellationToken::new())
            .expect("search");
        assert!(hits[0].score > 0.9, "{hits:?}");
    }

    #[test]
    fn the_collection_is_rebuilt_from_the_catalogue_when_it_is_lost() {
        let dir = tempfile::tempdir().expect("dir");
        {
            let service = service(dir.path());
            embed(&service, "a", "red");
            embed(&service, "b", "green");
        }
        std::fs::remove_dir_all(photo_collection_directory(dir.path())).expect("lose collection");
        let service = service(dir.path());
        assert_eq!(
            search(&service, "green").first().map(String::as_str),
            Some("b")
        );
        assert_eq!(
            service
                .store()
                .status(TENANT, LIBRARY)
                .expect("status")
                .stored,
            2
        );
    }

    #[test]
    fn a_collection_with_another_schema_version_is_rebuilt_without_touching_documents() {
        let dir = tempfile::tempdir().expect("dir");
        {
            let service = service(dir.path());
            embed(&service, "a", "red");
        }
        let catalog = SemanticCatalog::open(dir.path().join("catalog.sqlite")).expect("catalog");
        catalog
            .photo_meta_set(SCHEMA_META_KEY, "0")
            .expect("older version");
        let store =
            PhotoVectorStore::open(catalog.clone(), &photo_collection_directory(dir.path()), 4)
                .expect("reopen");
        assert_eq!(
            catalog
                .photo_meta(SCHEMA_META_KEY)
                .expect("meta")
                .as_deref(),
            Some("1")
        );
        assert_eq!(
            store
                .search(TENANT, LIBRARY, &[1.0, 0.0, 0.0, 0.0], 5)
                .expect("search")
                .len(),
            1
        );
    }

    #[test]
    fn a_collection_that_disagrees_with_the_catalogue_is_rebuilt() {
        let dir = tempfile::tempdir().expect("dir");
        let catalog = SemanticCatalog::open(dir.path().join("catalog.sqlite")).expect("catalog");
        {
            let service = service(dir.path());
            embed(&service, "a", "red");
        }
        // A crash after the catalogue write but before the collection write, journal lost.
        catalog
            .photo_vector_put(
                TENANT,
                LIBRARY,
                "late",
                "image/jpeg",
                1,
                &[0.0, 1.0, 0.0, 0.0],
            )
            .expect("catalogue only");
        catalog
            .photo_journal_clear(&[(TENANT.to_owned(), LIBRARY.to_owned(), "late".to_owned())])
            .expect("journal lost");
        let store = PhotoVectorStore::open(catalog, &photo_collection_directory(dir.path()), 4)
            .expect("reopen");
        let hits = store
            .search(TENANT, LIBRARY, &[0.0, 1.0, 0.0, 0.0], 5)
            .expect("search");
        assert_eq!(hits.first().map(|hit| hit.photo_id.as_str()), Some("late"));
    }

    #[test]
    fn the_journal_is_replayed_after_a_crash_between_catalogue_and_collection() {
        let dir = tempfile::tempdir().expect("dir");
        let catalog = SemanticCatalog::open(dir.path().join("catalog.sqlite")).expect("catalog");
        {
            let service = service(dir.path());
            embed(&service, "gone", "red");
        }
        // Crashed put: catalogue and journal written, collection not.
        catalog
            .photo_vector_put(
                TENANT,
                LIBRARY,
                "new",
                "image/jpeg",
                1,
                &[0.0, 0.0, 1.0, 0.0],
            )
            .expect("put");
        // Crashed delete: catalogue row removed and journalled, collection still has it.
        catalog
            .photo_vector_remove(TENANT, LIBRARY, &["gone".to_owned()])
            .expect("remove");
        let store =
            PhotoVectorStore::open(catalog.clone(), &photo_collection_directory(dir.path()), 4)
                .expect("reopen");
        let all = store
            .search(TENANT, LIBRARY, &[1.0, 1.0, 1.0, 1.0], 10)
            .expect("search");
        assert_eq!(
            all.iter()
                .map(|hit| hit.photo_id.as_str())
                .collect::<Vec<_>>(),
            ["new"]
        );
        assert!(catalog.photo_journal().expect("journal").is_empty());
    }

    #[test]
    fn a_stale_collection_candidate_without_a_catalogue_row_is_not_returned() {
        let dir = tempfile::tempdir().expect("dir");
        let service = service(dir.path());
        embed(&service, "a", "red");
        // Remove the catalogue row behind the collection's back.
        service
            .store()
            .catalog
            .connection()
            .expect("connection")
            .execute("DELETE FROM photo_vectors", [])
            .expect("delete");
        assert!(search(&service, "red").is_empty());
    }

    #[test]
    fn oversized_empty_and_unsupported_images_are_refused() {
        let dir = tempfile::tempdir().expect("dir");
        let service = service(dir.path());
        let token = CancellationToken::new();
        for (media, bytes) in [
            ("image/jpeg", Vec::new()),
            ("image/jpeg", vec![0_u8; MAX_PHOTO_BYTES + 1]),
            ("application/pdf", b"red".to_vec()),
        ] {
            assert!(matches!(
                service.embed_photo(
                    TENANT,
                    LIBRARY,
                    &PhotoImage {
                        photo_id: "x",
                        media_type: media,
                        modified_at_ms: 1,
                        bytes: &bytes
                    },
                    &token
                ),
                Err(PhotoVectorError::Invalid(_))
            ));
        }
    }

    #[test]
    fn cancellation_stops_an_embedding_without_storing_anything() {
        let dir = tempfile::tempdir().expect("dir");
        let service = service(dir.path());
        struct Cancelling(ColourEmbedder);
        impl EmbeddingProvider for Cancelling {
            fn identity(&self) -> &EmbeddingModelIdentity {
                self.0.identity()
            }
            fn embed_media(
                &self,
                _: &str,
                _: &[u8],
                cancellation: &CancellationToken,
            ) -> Result<MediaEmbedding, EmbeddingError> {
                cancellation.cancel();
                Ok(MediaEmbedding {
                    vector: vec![1.0; 4],
                    sampled_timestamps_ms: vec![],
                })
            }
            fn embed(
                &self,
                i: &[String],
                c: &CancellationToken,
            ) -> Result<Vec<Vec<f32>>, EmbeddingError> {
                self.0.embed(i, c)
            }
        }
        let cancelling = PhotoVectorService::new(
            Arc::clone(&service.store),
            Arc::new(Cancelling(ColourEmbedder::new())),
            Arc::new(ColourEmbedder::new()),
            true,
        );
        let result = cancelling.embed_photo(
            TENANT,
            LIBRARY,
            &PhotoImage {
                photo_id: "x",
                media_type: "image/jpeg",
                modified_at_ms: 1,
                bytes: b"red",
            },
            &CancellationToken::new(),
        );
        assert!(matches!(result, Err(PhotoVectorError::Cancelled)));
        assert_eq!(
            service
                .store()
                .status(TENANT, LIBRARY)
                .expect("status")
                .stored,
            0
        );
    }

    #[test]
    fn caption_text_is_stored_in_its_own_scope_searched_replaced_and_deleted() {
        let directory = tempfile::tempdir().expect("directory");
        let service = service(directory.path());
        let never = CancellationToken::new();
        let captions = "library-captions";
        embed(&service, "image-1", "red");
        service
            .embed_caption(TENANT, captions, "p1", "red", &never)
            .expect("embed text");
        service
            .embed_caption(TENANT, captions, "p2", "green", &never)
            .expect("embed text");

        let found = |scope: &str, text: &str| -> Vec<String> {
            service
                .search_text(TENANT, scope, text, 10, &never)
                .expect("search")
                .into_iter()
                .map(|hit| hit.photo_id)
                .collect()
        };
        assert_eq!(found(captions, "red")[0], "p1");
        assert_eq!(found(captions, "red").len(), 2);
        assert_eq!(
            found(LIBRARY, "red"),
            ["image-1"],
            "image vectors stay in their scope"
        );

        // A changed caption replaces the vector.
        service
            .embed_caption(TENANT, captions, "p2", "red", &never)
            .expect("re-embed");
        assert_eq!(
            service
                .store()
                .status(TENANT, captions)
                .expect("status")
                .stored,
            2
        );
        service
            .store()
            .delete(TENANT, captions, &["p1".to_owned(), "gone".to_owned()])
            .expect("delete");
        assert_eq!(found(captions, "red"), ["p2"]);
    }

    #[test]
    fn caption_text_is_bounded_and_images_can_be_switched_off() {
        let directory = tempfile::tempdir().expect("directory");
        let catalog =
            SemanticCatalog::open(directory.path().join("catalog.sqlite")).expect("catalog");
        let store = Arc::new(
            PhotoVectorStore::open(catalog, &photo_collection_directory(directory.path()), 4)
                .expect("store"),
        );
        let embedder = Arc::new(ColourEmbedder::new());
        let text_only = PhotoVectorService::new(store, embedder.clone(), embedder, false);
        let never = CancellationToken::new();

        assert!(matches!(
            text_only.embed_caption(TENANT, LIBRARY, "p", "  ", &never),
            Err(PhotoVectorError::Invalid(_))
        ));
        let long = "x".repeat(MAX_PHOTO_TEXT_BYTES + 1);
        assert!(matches!(
            text_only.embed_caption(TENANT, LIBRARY, "p", &long, &never),
            Err(PhotoVectorError::Invalid(_))
        ));
        text_only
            .embed_caption(TENANT, LIBRARY, "p", "red", &never)
            .expect("text works without images");
        let image = PhotoImage {
            photo_id: "p",
            media_type: "image/jpeg",
            modified_at_ms: 1,
            bytes: b"red",
        };
        assert!(matches!(
            text_only.embed_photo(TENANT, LIBRARY, &image, &never),
            Err(PhotoVectorError::Invalid(_))
        ));
    }

    #[test]
    fn neighbours_of_a_stored_photo_exclude_itself_and_unknown_photos_have_none() {
        let dir = tempfile::tempdir().expect("dir");
        let service = service(dir.path());
        embed(&service, "red-one", "red");
        embed(&service, "red-two", "red");
        embed(&service, "blue-one", "blue");

        let hits = service
            .neighbours(TENANT, LIBRARY, "red-one", 5)
            .expect("neighbours");

        assert_eq!(hits[0].photo_id, "red-two");
        assert!(hits.iter().all(|hit| hit.photo_id != "red-one"));
        assert!(
            service
                .neighbours(TENANT, LIBRARY, "missing", 5)
                .expect("none")
                .is_empty()
        );
    }

    #[test]
    fn label_scores_rank_labels_per_photo_and_embed_each_label_once() {
        let dir = tempfile::tempdir().expect("dir");
        let service = service(dir.path());
        embed(&service, "p-red", "red");
        embed(&service, "p-blue", "blue");
        let labels = vec!["red".to_owned(), "blue".to_owned()];
        let ids = vec![
            "p-red".to_owned(),
            "p-blue".to_owned(),
            "never-embedded".to_owned(),
        ];

        let rows = service
            .score_labels(TENANT, LIBRARY, &ids, &labels, &CancellationToken::new())
            .expect("scores");

        assert_eq!(rows.len(), 2, "a photo without a vector is left out");
        assert!(rows[0].scores[0] > rows[0].scores[1]);
        assert!(rows[1].scores[1] > rows[1].scores[0]);
        assert_eq!(service.label_vectors.lock().expect("cache").len(), 2);
        service
            .score_labels(TENANT, LIBRARY, &ids, &labels, &CancellationToken::new())
            .expect("again");
        assert_eq!(service.label_vectors.lock().expect("cache").len(), 2);
    }

    #[test]
    fn label_requests_are_bounded() {
        let dir = tempfile::tempdir().expect("dir");
        let service = service(dir.path());
        let cancel = CancellationToken::new();
        let one = vec!["red".to_owned()];

        assert!(
            service
                .score_labels(TENANT, LIBRARY, &[], &[], &cancel)
                .is_err()
        );
        assert!(
            service
                .score_labels(TENANT, LIBRARY, &[], &["  ".to_owned()], &cancel)
                .is_err()
        );
        let many = vec!["p".to_owned(); MAX_LABEL_SCORE_PHOTOS + 1];
        assert!(
            service
                .score_labels(TENANT, LIBRARY, &many, &one, &cancel)
                .is_err()
        );
        assert_eq!(cosine(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 0.0]), 0.0);
        assert!((cosine(&[2.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
    }
}
