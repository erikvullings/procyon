//! SQLite index of photo annotations with per-field provenance (task 0425).
//!
//! Lives beside the semantic library data (`<semantic-data root>/photos/annotations.sqlite`) and
//! follows the same rules: it is derived data, rows exist only for photos in consented folders,
//! and excluding a folder deletes its rows ([`PhotoAnnotationStore::remove_under`]). Schema
//! changes go through `PRAGMA user_version` migrations; concurrent processes are serialised by
//! SQLite itself (WAL plus a busy timeout), and one connection is shared behind a mutex.
//!
//! # Provenance rule
//!
//! * [`PhotoAnnotationStore::apply_xmp`] replaces every previous `xmp` value of the photo, and
//!   drops generated values of every field the XMP now supplies.
//! * [`PhotoAnnotationStore::apply_generated`] never writes a field that has `xmp` values.
//!
//! # Resumability
//!
//! A stage that finished for a photo is recorded ([`PhotoAnnotationStore::mark_stage_done`]) and
//! cleared when the photo, or for the XMP stage its sidecar, changes
//! ([`PhotoAnnotationStore::observe`]). A restarted job therefore skips finished work.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use fm_domain::Location;
use fm_metadata::{FaceRegion, NormalizedBox, PhotoAnnotations, RegionKind};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::model::{
    FieldSource, GeneratedFields, PhotoChangeKey, PhotoField, PhotoRecord, Sourced,
};

/// Directory of the annotation index below the semantic-data root.
pub const PHOTO_INDEX_DIRECTORY: &str = "photos";
const DATABASE_FILE: &str = "annotations.sqlite";
const SCHEMA_VERSION: i64 = 2;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Why the annotation index failed.
#[derive(Debug, Error)]
pub enum PhotoStoreError {
    /// The database failed.
    #[error("photo annotation database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// The directory of the database could not be prepared.
    #[error("photo annotation index directory error: {0}")]
    Io(#[from] std::io::Error),
    /// The database was written by a newer version.
    #[error("photo annotation index schema {0} is newer than this version supports")]
    UnsupportedSchema(i64),
    /// A location could not be taken apart structurally.
    #[error("invalid photo location")]
    InvalidLocation,
    /// A stored value does not parse.
    #[error("stored photo annotation is corrupt: {0}")]
    Corrupt(String),
}

/// What [`PhotoAnnotationStore::observe`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Observation {
    /// The photo was not indexed before.
    New,
    /// Neither the photo nor its sidecar changed.
    Unchanged,
    /// The photo changed: generated values and all finished stages were dropped.
    PhotoChanged,
    /// Only the sidecar appeared, changed or disappeared: the XMP stage must run again.
    SidecarChanged,
}

/// The annotation index.
#[derive(Debug)]
pub struct PhotoAnnotationStore {
    connection: Mutex<Connection>,
    path: PathBuf,
}

/// A stage id; stage code owns the names.
pub const XMP_IMPORT_STAGE: &str = "import-xmp";

impl PhotoAnnotationStore {
    /// Opens (creating and migrating) the index below a semantic-data root.
    ///
    /// # Errors
    ///
    /// Filesystem, database or schema failures.
    pub fn open(semantic_data_root: &Path) -> Result<Self, PhotoStoreError> {
        let directory = semantic_data_root.join(PHOTO_INDEX_DIRECTORY);
        std::fs::create_dir_all(&directory)?;
        let path = directory.join(DATABASE_FILE);
        let connection = Connection::open(&path)?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        migrate(&connection)?;
        Ok(Self {
            connection: Mutex::new(connection),
            path,
        })
    }

    /// The database file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn connection(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Records what the walk saw of a photo and invalidates what that makes stale.
    ///
    /// # Errors
    ///
    /// Database failures or an unparseable location.
    pub fn observe(
        &self,
        photo: &Location,
        folder: &Location,
        key: &PhotoChangeKey,
        sidecar: Option<&Location>,
    ) -> Result<Observation, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let existing: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT photo_key, sidecar_key FROM photos WHERE location = ?1",
                [&photo.uri],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let observation = match &existing {
            None => Observation::New,
            Some((photo_key, _)) if *photo_key != key.photo => Observation::PhotoChanged,
            Some((_, sidecar_key)) if *sidecar_key != key.sidecar => Observation::SidecarChanged,
            Some(_) => Observation::Unchanged,
        };
        match observation {
            Observation::New => {
                tx.execute(
                    "INSERT INTO photos(location, folder, photo_key, sidecar_key, sidecar_location)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        photo.uri,
                        folder.uri,
                        key.photo,
                        key.sidecar,
                        sidecar.map(|location| location.uri.as_str())
                    ],
                )?;
                for ancestor in ancestors(folder)? {
                    tx.execute(
                        "INSERT INTO ancestors(location, ancestor) VALUES (?1, ?2)",
                        params![photo.uri, ancestor],
                    )?;
                }
            }
            Observation::Unchanged => {}
            Observation::PhotoChanged => {
                tx.execute("DELETE FROM stages WHERE location = ?1", [&photo.uri])?;
                tx.execute(
                    "DELETE FROM fields WHERE location = ?1 AND source = 'generated'",
                    [&photo.uri],
                )?;
                update_keys(&tx, photo, key, sidecar)?;
            }
            Observation::SidecarChanged => {
                tx.execute(
                    "DELETE FROM stages WHERE location = ?1 AND stage = ?2",
                    params![photo.uri, XMP_IMPORT_STAGE],
                )?;
                update_keys(&tx, photo, key, sidecar)?;
            }
        }
        tx.commit()?;
        Ok(observation)
    }

    /// Whether `stage` finished for the photo's current keys.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn is_stage_done(&self, photo: &Location, stage: &str) -> Result<bool, PhotoStoreError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT 1 FROM stages WHERE location = ?1 AND stage = ?2",
                params![photo.uri, stage],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Records that `stage` finished for the photo's current keys.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn mark_stage_done(&self, photo: &Location, stage: &str) -> Result<(), PhotoStoreError> {
        self.connection().execute(
            "INSERT OR IGNORE INTO stages(location, stage) SELECT location, ?2 FROM photos WHERE location = ?1",
            params![photo.uri, stage],
        )?;
        Ok(())
    }

    /// Stores what an XMP packet carries, replacing earlier `xmp` values.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn apply_xmp(
        &self,
        photo: &Location,
        annotations: &PhotoAnnotations,
    ) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        tx.execute(
            "DELETE FROM fields WHERE location = ?1 AND source = 'xmp'",
            [&photo.uri],
        )?;
        let mut supplied: Vec<PhotoField> = Vec::new();
        if let Some(description) = &annotations.description {
            insert_values(
                &tx,
                photo,
                PhotoField::Description,
                FieldSource::Xmp,
                std::slice::from_ref(description),
            )?;
            supplied.push(PhotoField::Description);
        }
        for (field, values) in [
            (PhotoField::Tag, &annotations.tags),
            (PhotoField::HierarchicalTag, &annotations.hierarchical_tags),
            (PhotoField::Person, &annotations.persons),
        ] {
            if !values.is_empty() {
                insert_values(&tx, photo, field, FieldSource::Xmp, values)?;
                supplied.push(field);
            }
        }
        if !annotations.face_regions.is_empty() {
            let faces: Vec<String> = annotations
                .face_regions
                .iter()
                .map(encode_face)
                .collect::<Result<_, _>>()?;
            insert_values(&tx, photo, PhotoField::Face, FieldSource::Xmp, &faces)?;
            supplied.push(PhotoField::Face);
        }
        for field in supplied {
            tx.execute(
                "DELETE FROM fields WHERE location = ?1 AND kind = ?2 AND source = 'generated'",
                params![photo.uri, field.as_str()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Stores generated values, skipping every field that already has `xmp` values and replacing
    /// earlier generated values of the others.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn apply_generated(
        &self,
        photo: &Location,
        fields: &GeneratedFields,
    ) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let faces: Vec<String> = fields
            .faces
            .iter()
            .map(encode_face)
            .collect::<Result<_, _>>()?;
        let description: Vec<String> = fields.description.iter().cloned().collect();
        for (field, values) in [
            (PhotoField::Description, &description),
            (PhotoField::Tag, &fields.tags),
            (PhotoField::Person, &fields.persons),
            (PhotoField::Face, &faces),
        ] {
            if values.is_empty() || has_xmp(&tx, photo, field)? {
                continue;
            }
            tx.execute(
                "DELETE FROM fields WHERE location = ?1 AND kind = ?2 AND source = 'generated'",
                params![photo.uri, field.as_str()],
            )?;
            insert_values(&tx, photo, field, FieldSource::Generated, values)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Everything stored for a photo.
    ///
    /// # Errors
    ///
    /// Database failures or a corrupt stored value.
    pub fn record(&self, photo: &Location) -> Result<Option<PhotoRecord>, PhotoStoreError> {
        let connection = self.connection();
        let keys: Option<(String, Option<String>)> = connection
            .query_row(
                "SELECT photo_key, sidecar_key FROM photos WHERE location = ?1",
                [&photo.uri],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((photo_key, sidecar_key)) = keys else {
            return Ok(None);
        };
        let mut record = PhotoRecord {
            location: photo.clone(),
            change_key: PhotoChangeKey {
                photo: photo_key,
                sidecar: sidecar_key,
            },
            description: None,
            tags: Vec::new(),
            hierarchical_tags: Vec::new(),
            persons: Vec::new(),
            faces: Vec::new(),
        };
        let mut statement = connection.prepare(
            "SELECT kind, source, value FROM fields WHERE location = ?1
             ORDER BY kind, source DESC, position",
        )?;
        let rows = statement.query_map([&photo.uri], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (kind, source, value) = row?;
            let source = FieldSource::parse(&source)
                .ok_or_else(|| PhotoStoreError::Corrupt(format!("source {source}")))?;
            let text = |value: String| Sourced { value, source };
            match kind.as_str() {
                "description" => record.description = Some(text(value)),
                "tag" => record.tags.push(text(value)),
                "hierarchical_tag" => record.hierarchical_tags.push(text(value)),
                "person" => record.persons.push(text(value)),
                "face" => record.faces.push(Sourced {
                    value: decode_face(&value)?,
                    source,
                }),
                other => return Err(PhotoStoreError::Corrupt(format!("field {other}"))),
            }
        }
        Ok(Some(record))
    }

    /// Deletes every photo at or below `folder` (a folder exclusion, or a root being removed) and
    /// returns their locations, so derived stores keyed by photo (vectors, later) can follow.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn remove_under(&self, folder: &Location) -> Result<Vec<Location>, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let removed = {
            let mut statement =
                tx.prepare("SELECT location FROM ancestors WHERE ancestor = ?1 ORDER BY location")?;
            statement
                .query_map([&folder.uri], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        for uri in &removed {
            queue_vector_delete(&tx, uri)?;
            tx.execute("DELETE FROM photos WHERE location = ?1", [uri])?;
        }
        tx.commit()?;
        locations_from_uris(removed)
    }

    /// Deletes the photos of `folder` (not of its subfolders) that are not in `keep`: they were
    /// deleted or renamed since the last walk. Returns the removed locations.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn prune_folder(
        &self,
        folder: &Location,
        keep: &HashSet<String>,
    ) -> Result<Vec<Location>, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let stale = {
            let mut statement = tx.prepare("SELECT location FROM photos WHERE folder = ?1")?;
            statement
                .query_map([&folder.uri], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .filter(|uri| !keep.contains(uri))
                .collect::<Vec<_>>()
        };
        for uri in &stale {
            queue_vector_delete(&tx, uri)?;
            tx.execute("DELETE FROM photos WHERE location = ?1", [uri])?;
        }
        tx.commit()?;
        locations_from_uris(stale)
    }

    /// Records that a vector for `photo` is about to be sent to the worker and returns its
    /// opaque id. The mapping is written *before* the vector exists, so an exclusion that
    /// arrives while the embedding is in flight still finds it and queues its deletion.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn begin_vector(&self, photo: &Location) -> Result<String, PhotoStoreError> {
        let id = vector_id(photo);
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        // A deletion queued for this id (the folder was excluded and later re-included) must
        // not destroy the vector that is about to replace the old one.
        tx.execute(
            "DELETE FROM pending_vector_deletes WHERE vector_id = ?1",
            [&id],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO photo_vectors(vector_id, location) VALUES (?1, ?2)",
            params![id, photo.uri],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Whether `vector_id` still belongs to an indexed photo (an exclusion or a vanished photo
    /// removes the mapping and queues the deletion).
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn vector_is_mapped(&self, vector_id: &str) -> Result<bool, PhotoStoreError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT 1 FROM photo_vectors WHERE vector_id = ?1",
                [vector_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// The photos behind vector ids, in the order of `ids`; unknown ids (vectors of photos that
    /// were excluded or vanished) are left out.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn locations_for_vectors(
        &self,
        ids: &[String],
    ) -> Result<Vec<(String, Location)>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement =
            connection.prepare("SELECT location FROM photo_vectors WHERE vector_id = ?1")?;
        let mut found = Vec::new();
        for id in ids {
            if let Some(uri) = statement
                .query_row([id], |row| row.get::<_, String>(0))
                .optional()?
            {
                found.push((id.clone(), uri));
            }
        }
        let uris = found.iter().map(|(_, uri)| uri.clone()).collect();
        let locations = locations_from_uris(uris)?;
        Ok(found.into_iter().map(|(id, _)| id).zip(locations).collect())
    }

    /// Up to `limit` vector ids the worker still has to delete.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn pending_vector_deletes(&self, limit: usize) -> Result<Vec<String>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement = connection
            .prepare("SELECT vector_id FROM pending_vector_deletes ORDER BY vector_id LIMIT ?1")?;
        let ids = statement
            .query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Forgets deletions the worker confirmed.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn clear_pending_vector_deletes(&self, ids: &[String]) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        for id in ids {
            tx.execute(
                "DELETE FROM pending_vector_deletes WHERE vector_id = ?1",
                [id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Queues the deletion of one photo's vector (an embedding that finished after its photo
    /// was excluded) and drops the mapping.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn discard_vector(&self, vector_id: &str) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO pending_vector_deletes(vector_id) VALUES (?1)",
            [vector_id],
        )?;
        tx.execute(
            "DELETE FROM photo_vectors WHERE vector_id = ?1",
            [vector_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Every folder that holds indexed photos (for reconciling with the consent policy).
    ///
    /// # Errors
    ///
    /// Database failures or a corrupt location.
    pub fn photo_folders(&self) -> Result<Vec<Location>, PhotoStoreError> {
        let uris = {
            let connection = self.connection();
            let mut statement =
                connection.prepare("SELECT DISTINCT folder FROM photos ORDER BY folder")?;
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        locations_from_uris(uris)
    }

    /// Number of photos with a vector mapping.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn vector_count(&self) -> Result<u64, PhotoStoreError> {
        let count: i64 =
            self.connection()
                .query_row("SELECT COUNT(*) FROM photo_vectors", [], |row| row.get(0))?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    /// Number of indexed photos.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn photo_count(&self) -> Result<u64, PhotoStoreError> {
        let count: i64 = self
            .connection()
            .query_row("SELECT COUNT(*) FROM photos", [], |row| row.get(0))?;
        Ok(u64::try_from(count).unwrap_or(0))
    }
}

/// The opaque id the worker knows a photo by: a digest of its location, so the worker never
/// sees a path and the same photo always has the same id.
#[must_use]
pub fn vector_id(photo: &Location) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"procyon-photo/1\0");
    hasher.update(photo.uri.as_bytes());
    let digest = hasher.finalize();
    let mut id = String::with_capacity(6 + digest.len() * 2);
    id.push_str("photo-");
    for byte in digest {
        id.push_str(&format!("{byte:02x}"));
    }
    id
}

/// Moves a photo's vector mapping into the pending deletes (same transaction as the photo's
/// removal, so the two never disagree after a crash).
fn queue_vector_delete(tx: &Transaction<'_>, uri: &str) -> Result<(), PhotoStoreError> {
    tx.execute(
        "INSERT OR IGNORE INTO pending_vector_deletes(vector_id)
         SELECT vector_id FROM photo_vectors WHERE location = ?1",
        [uri],
    )?;
    tx.execute("DELETE FROM photo_vectors WHERE location = ?1", [uri])?;
    Ok(())
}

fn locations_from_uris(uris: Vec<String>) -> Result<Vec<Location>, PhotoStoreError> {
    uris.into_iter()
        .map(|uri| {
            Location::parse(&uri)
                .map_err(|error| PhotoStoreError::Corrupt(format!("location {uri}: {error}")))
        })
        .collect()
}

fn update_keys(
    tx: &Transaction<'_>,
    photo: &Location,
    key: &PhotoChangeKey,
    sidecar: Option<&Location>,
) -> Result<(), PhotoStoreError> {
    tx.execute(
        "UPDATE photos SET photo_key = ?2, sidecar_key = ?3, sidecar_location = ?4 WHERE location = ?1",
        params![
            photo.uri,
            key.photo,
            key.sidecar,
            sidecar.map(|location| location.uri.as_str())
        ],
    )?;
    Ok(())
}

/// The folder and every ancestor, as structural walks of the owning provider's rules.
fn ancestors(folder: &Location) -> Result<Vec<String>, PhotoStoreError> {
    let mut uris = Vec::new();
    let mut current = Some(folder.clone());
    while let Some(location) = current {
        current = location
            .parent()
            .map_err(|_| PhotoStoreError::InvalidLocation)?;
        uris.push(location.uri);
    }
    Ok(uris)
}

fn has_xmp(
    tx: &Transaction<'_>,
    photo: &Location,
    field: PhotoField,
) -> Result<bool, PhotoStoreError> {
    Ok(tx
        .query_row(
            "SELECT 1 FROM fields WHERE location = ?1 AND kind = ?2 AND source = 'xmp' LIMIT 1",
            params![photo.uri, field.as_str()],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn insert_values(
    tx: &Transaction<'_>,
    photo: &Location,
    field: PhotoField,
    source: FieldSource,
    values: &[String],
) -> Result<(), PhotoStoreError> {
    for (position, value) in values.iter().enumerate() {
        tx.execute(
            "INSERT INTO fields(location, kind, source, position, value) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                photo.uri,
                field.as_str(),
                source.as_str(),
                i64::try_from(position).unwrap_or(i64::MAX),
                value
            ],
        )?;
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct StoredFace {
    name: Option<String>,
    kind: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn encode_face(face: &FaceRegion) -> Result<String, PhotoStoreError> {
    let kind = match &face.kind {
        RegionKind::Face => "face".to_owned(),
        RegionKind::Pet => "pet".to_owned(),
        RegionKind::Focus => "focus".to_owned(),
        RegionKind::BarCode => "barcode".to_owned(),
        RegionKind::Other(other) => format!("other:{other}"),
    };
    serde_json::to_string(&StoredFace {
        name: face.name.clone(),
        kind,
        x: face.area.x,
        y: face.area.y,
        w: face.area.w,
        h: face.area.h,
    })
    .map_err(|error| PhotoStoreError::Corrupt(error.to_string()))
}

fn decode_face(value: &str) -> Result<FaceRegion, PhotoStoreError> {
    let stored: StoredFace =
        serde_json::from_str(value).map_err(|error| PhotoStoreError::Corrupt(error.to_string()))?;
    let kind = match stored.kind.as_str() {
        "face" => RegionKind::Face,
        "pet" => RegionKind::Pet,
        "focus" => RegionKind::Focus,
        "barcode" => RegionKind::BarCode,
        other => RegionKind::Other(other.strip_prefix("other:").unwrap_or(other).to_owned()),
    };
    Ok(FaceRegion {
        name: stored.name,
        kind,
        area: NormalizedBox {
            x: stored.x,
            y: stored.y,
            w: stored.w,
            h: stored.h,
        },
    })
}

fn migrate(connection: &Connection) -> Result<(), PhotoStoreError> {
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    match version {
        0 => {
            connection.execute_batch(
                "BEGIN;
                 CREATE TABLE photos(
                   location TEXT PRIMARY KEY,
                   folder TEXT NOT NULL,
                   photo_key TEXT NOT NULL,
                   sidecar_key TEXT,
                   sidecar_location TEXT
                 );
                 CREATE INDEX photos_by_folder ON photos(folder);
                 CREATE TABLE ancestors(
                   location TEXT NOT NULL REFERENCES photos(location) ON DELETE CASCADE,
                   ancestor TEXT NOT NULL,
                   PRIMARY KEY(location, ancestor)
                 );
                 CREATE INDEX ancestors_by_ancestor ON ancestors(ancestor);
                 CREATE TABLE fields(
                   location TEXT NOT NULL REFERENCES photos(location) ON DELETE CASCADE,
                   kind TEXT NOT NULL,
                   source TEXT NOT NULL,
                   position INTEGER NOT NULL,
                   value TEXT NOT NULL,
                   PRIMARY KEY(location, kind, source, position)
                 );
                 CREATE TABLE stages(
                   location TEXT NOT NULL REFERENCES photos(location) ON DELETE CASCADE,
                   stage TEXT NOT NULL,
                   PRIMARY KEY(location, stage)
                 );
                 PRAGMA user_version = 1;
                 COMMIT;",
            )?;
            migrate_to_vectors(connection)
        }
        1 => migrate_to_vectors(connection),
        SCHEMA_VERSION => Ok(()),
        newer => Err(PhotoStoreError::UnsupportedSchema(newer)),
    }
}

/// Version 2: the map between photos and the opaque ids of their vectors in the semantic
/// worker, and the vector deletions the worker still has to hear about.
fn migrate_to_vectors(connection: &Connection) -> Result<(), PhotoStoreError> {
    connection.execute_batch(
        "BEGIN;
         CREATE TABLE photo_vectors(
           vector_id TEXT PRIMARY KEY,
           location TEXT NOT NULL UNIQUE
         );
         CREATE TABLE pending_vector_deletes(
           vector_id TEXT PRIMARY KEY
         );
         PRAGMA user_version = 2;
         COMMIT;",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photos::test_support::local;

    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        store: PhotoAnnotationStore,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().to_owned();
        let store = PhotoAnnotationStore::open(&root).expect("open store");
        Fixture {
            _dir: dir,
            root,
            store,
        }
    }

    fn key(photo: &str, sidecar: Option<&str>) -> PhotoChangeKey {
        PhotoChangeKey {
            photo: photo.to_owned(),
            sidecar: sidecar.map(str::to_owned),
        }
    }

    fn annotations(description: Option<&str>, tags: &[&str]) -> PhotoAnnotations {
        PhotoAnnotations {
            description: description.map(str::to_owned),
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            ..PhotoAnnotations::default()
        }
    }

    fn generated(description: &str, tags: &[&str]) -> GeneratedFields {
        GeneratedFields {
            description: Some(description.to_owned()),
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            ..GeneratedFields::default()
        }
    }

    fn tag_values(record: &PhotoRecord) -> Vec<(String, FieldSource)> {
        record
            .tags
            .iter()
            .map(|tag| (tag.value.clone(), tag.source))
            .collect()
    }

    #[test]
    fn observe_reports_new_unchanged_and_changed_photos_and_invalidates_what_is_stale() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let photo = folder.join("a.jpg").unwrap();
        let k1 = key("p1", Some("s1"));

        assert_eq!(
            f.store.observe(&photo, &folder, &k1, None).unwrap(),
            Observation::New
        );
        f.store.mark_stage_done(&photo, XMP_IMPORT_STAGE).unwrap();
        f.store.mark_stage_done(&photo, "embedding").unwrap();
        f.store
            .apply_generated(&photo, &generated("a cat", &[]))
            .unwrap();
        assert_eq!(
            f.store.observe(&photo, &folder, &k1, None).unwrap(),
            Observation::Unchanged
        );
        assert!(f.store.is_stage_done(&photo, "embedding").unwrap());

        // Only the sidecar changed: the XMP stage runs again, the rest stays done.
        assert_eq!(
            f.store
                .observe(&photo, &folder, &key("p1", Some("s2")), None)
                .unwrap(),
            Observation::SidecarChanged
        );
        assert!(!f.store.is_stage_done(&photo, XMP_IMPORT_STAGE).unwrap());
        assert!(f.store.is_stage_done(&photo, "embedding").unwrap());
        assert!(
            f.store
                .record(&photo)
                .unwrap()
                .unwrap()
                .description
                .is_some()
        );

        // The photo changed: generated values and every finished stage are gone.
        f.store.mark_stage_done(&photo, XMP_IMPORT_STAGE).unwrap();
        assert_eq!(
            f.store
                .observe(&photo, &folder, &key("p2", Some("s2")), None)
                .unwrap(),
            Observation::PhotoChanged
        );
        assert!(!f.store.is_stage_done(&photo, "embedding").unwrap());
        assert!(!f.store.is_stage_done(&photo, XMP_IMPORT_STAGE).unwrap());
        assert!(
            f.store
                .record(&photo)
                .unwrap()
                .unwrap()
                .description
                .is_none()
        );
    }

    #[test]
    fn generated_values_never_replace_xmp_values() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let photo = folder.join("a.jpg").unwrap();
        f.store
            .observe(&photo, &folder, &key("p", None), None)
            .unwrap();

        f.store
            .apply_xmp(&photo, &annotations(Some("from xmp"), &["xmp-tag"]))
            .unwrap();
        f.store
            .apply_generated(&photo, &generated("from model", &["model-tag"]))
            .unwrap();

        let record = f.store.record(&photo).unwrap().unwrap();
        let description = record.description.clone().expect("description");
        assert_eq!(description.value, "from xmp");
        assert_eq!(description.source, FieldSource::Xmp);
        assert_eq!(
            tag_values(&record),
            [("xmp-tag".to_owned(), FieldSource::Xmp)]
        );
    }

    #[test]
    fn generated_values_fill_the_fields_xmp_did_not_supply() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let photo = folder.join("a.jpg").unwrap();
        f.store
            .observe(&photo, &folder, &key("p", None), None)
            .unwrap();

        f.store
            .apply_xmp(&photo, &annotations(None, &["xmp-tag"]))
            .unwrap();
        f.store
            .apply_generated(&photo, &generated("from model", &["model-tag"]))
            .unwrap();

        let record = f.store.record(&photo).unwrap().unwrap();
        assert_eq!(
            record.description.clone().unwrap().source,
            FieldSource::Generated
        );
        assert_eq!(
            tag_values(&record),
            [("xmp-tag".to_owned(), FieldSource::Xmp)]
        );
        assert!(!record.has(PhotoField::Person));
    }

    #[test]
    fn a_reimported_sidecar_replaces_earlier_xmp_values_and_supersedes_generated_ones() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let photo = folder.join("a.jpg").unwrap();
        f.store
            .observe(&photo, &folder, &key("p", None), None)
            .unwrap();
        f.store
            .apply_xmp(&photo, &annotations(Some("old"), &["old-tag", "shared"]))
            .unwrap();
        f.store
            .apply_generated(&photo, &generated("unused", &[]))
            .unwrap();

        f.store
            .apply_xmp(&photo, &annotations(Some("new"), &["shared"]))
            .unwrap();

        let record = f.store.record(&photo).unwrap().unwrap();
        assert_eq!(record.description.clone().unwrap().value, "new");
        assert_eq!(
            tag_values(&record),
            [("shared".to_owned(), FieldSource::Xmp)]
        );
    }

    #[test]
    fn an_empty_import_clears_xmp_values_but_keeps_generated_ones() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let photo = folder.join("a.jpg").unwrap();
        f.store
            .observe(&photo, &folder, &key("p", Some("s")), None)
            .unwrap();
        f.store
            .apply_xmp(&photo, &annotations(None, &["t"]))
            .unwrap();
        f.store
            .apply_generated(&photo, &generated("model", &[]))
            .unwrap();

        f.store
            .apply_xmp(&photo, &PhotoAnnotations::default())
            .unwrap();

        let record = f.store.record(&photo).unwrap().unwrap();
        assert!(record.tags.is_empty());
        assert_eq!(record.description.unwrap().source, FieldSource::Generated);
    }

    #[test]
    fn faces_round_trip_with_their_box_kind_and_source() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let photo = folder.join("a.jpg").unwrap();
        f.store
            .observe(&photo, &folder, &key("p", None), None)
            .unwrap();
        let xmp = PhotoAnnotations {
            face_regions: vec![
                FaceRegion {
                    name: Some("Anna".to_owned()),
                    kind: RegionKind::Face,
                    area: NormalizedBox {
                        x: 0.5,
                        y: 0.4,
                        w: 0.1,
                        h: 0.2,
                    },
                },
                FaceRegion {
                    name: None,
                    kind: RegionKind::Other("Thing".to_owned()),
                    area: NormalizedBox {
                        x: 0.1,
                        y: 0.1,
                        w: 0.1,
                        h: 0.1,
                    },
                },
            ],
            ..PhotoAnnotations::default()
        };

        f.store.apply_xmp(&photo, &xmp).unwrap();

        let record = f.store.record(&photo).unwrap().unwrap();
        let faces: Vec<FaceRegion> = record.faces.iter().map(|face| face.value.clone()).collect();
        assert_eq!(faces, xmp.face_regions);
        assert!(
            record
                .faces
                .iter()
                .all(|face| face.source == FieldSource::Xmp)
        );
    }

    #[test]
    fn excluding_a_folder_deletes_its_rows_structurally_and_nothing_else() {
        let f = fixture();
        let root = local(&f.root.join("photos"));
        let trip = root.join("trip").unwrap();
        let deep = trip.join("day1").unwrap();
        // A sibling whose name merely starts with the excluded folder's name.
        let trip_two = root.join("trip2").unwrap();
        for (folder, name) in [
            (&trip, "a.jpg"),
            (&deep, "b.jpg"),
            (&trip_two, "c.jpg"),
            (&root, "d.jpg"),
        ] {
            let photo = folder.join(name).unwrap();
            f.store
                .observe(&photo, folder, &key(name, None), None)
                .unwrap();
            f.store
                .apply_xmp(&photo, &annotations(Some(name), &[]))
                .unwrap();
        }

        let removed = f.store.remove_under(&trip).unwrap();

        let mut removed: Vec<String> = removed.into_iter().map(|location| location.uri).collect();
        removed.sort();
        let mut expected = vec![
            trip.join("a.jpg").unwrap().uri,
            deep.join("b.jpg").unwrap().uri,
        ];
        expected.sort();
        assert_eq!(removed, expected);
        assert_eq!(f.store.photo_count().unwrap(), 2);
        assert!(
            f.store
                .record(&trip_two.join("c.jpg").unwrap())
                .unwrap()
                .is_some()
        );
        assert!(
            f.store
                .record(&root.join("d.jpg").unwrap())
                .unwrap()
                .is_some()
        );
        assert!(
            f.store
                .record(&deep.join("b.jpg").unwrap())
                .unwrap()
                .is_none()
        );
    }

    fn indexed(f: &Fixture, folder: &Location, name: &str) -> Location {
        let photo = folder.join(name).unwrap();
        f.store
            .observe(&photo, folder, &key(name, None), None)
            .unwrap();
        photo
    }

    #[test]
    fn vector_ids_are_stable_opaque_digests_without_the_path() {
        let f = fixture();
        let root = local(&f.root.join("secret-holiday"));
        let photo = indexed(&f, &root, "anna.jpg");
        let id = vector_id(&photo);
        assert_eq!(id, vector_id(&photo));
        assert!(id.starts_with("photo-") && id.len() == 6 + 64);
        assert!(!id.contains("secret") && !id.contains("anna"));
        assert_ne!(id, vector_id(&indexed(&f, &root, "bert.jpg")));
    }

    #[test]
    fn excluding_a_folder_queues_exactly_its_vectors_for_deletion() {
        let f = fixture();
        let root = local(&f.root.join("photos"));
        let trip = root.join("trip").unwrap();
        let kept = indexed(&f, &root, "kept.jpg");
        let gone = indexed(&f, &trip, "gone.jpg");
        let unembedded = indexed(&f, &trip, "never-embedded.jpg");
        let kept_id = f.store.begin_vector(&kept).unwrap();
        let gone_id = f.store.begin_vector(&gone).unwrap();

        f.store.remove_under(&trip).unwrap();

        assert_eq!(
            f.store.pending_vector_deletes(10).unwrap(),
            std::slice::from_ref(&gone_id)
        );
        assert!(f.store.vector_is_mapped(&kept_id).unwrap());
        assert!(!f.store.vector_is_mapped(&gone_id).unwrap());
        assert!(!f.store.vector_is_mapped(&vector_id(&unembedded)).unwrap());
        // Idempotent: removing again queues nothing new, and confirmed deletions are forgotten.
        f.store.remove_under(&trip).unwrap();
        assert_eq!(f.store.pending_vector_deletes(10).unwrap().len(), 1);
        f.store.clear_pending_vector_deletes(&[gone_id]).unwrap();
        assert!(f.store.pending_vector_deletes(10).unwrap().is_empty());
        assert_eq!(f.store.vector_count().unwrap(), 1);
    }

    #[test]
    fn a_vanished_photo_queues_its_vector_for_deletion() {
        let f = fixture();
        let folder = local(&f.root.join("photos"));
        let stays = indexed(&f, &folder, "stays.jpg");
        let vanishes = indexed(&f, &folder, "vanishes.jpg");
        f.store.begin_vector(&stays).unwrap();
        let vanished_id = f.store.begin_vector(&vanishes).unwrap();

        f.store
            .prune_folder(&folder, &HashSet::from([stays.uri.clone()]))
            .unwrap();

        assert_eq!(f.store.pending_vector_deletes(10).unwrap(), [vanished_id]);
    }

    #[test]
    fn vector_ids_resolve_to_locations_and_unknown_ids_are_left_out() {
        let f = fixture();
        let folder = local(&f.root.join("photos"));
        let a = indexed(&f, &folder, "a.jpg");
        let b = indexed(&f, &folder, "b.jpg");
        let (a_id, b_id) = (
            f.store.begin_vector(&a).unwrap(),
            f.store.begin_vector(&b).unwrap(),
        );
        let found = f
            .store
            .locations_for_vectors(&[b_id.clone(), "photo-unknown".to_owned(), a_id.clone()])
            .unwrap();
        assert_eq!(found, [(b_id, b), (a_id, a)]);
    }

    #[test]
    fn a_version_one_database_gains_the_vector_tables() {
        let dir = tempfile::tempdir().unwrap();
        {
            let store = PhotoAnnotationStore::open(dir.path()).unwrap();
            let folder = local(&dir.path().join("p"));
            let photo = folder.join("a.jpg").unwrap();
            store
                .observe(&photo, &folder, &key("a", None), None)
                .unwrap();
            let connection = Connection::open(store.path()).unwrap();
            connection
                .execute_batch(
                    "DROP TABLE photo_vectors; DROP TABLE pending_vector_deletes;
                     PRAGMA user_version = 1;",
                )
                .unwrap();
        }
        let store = PhotoAnnotationStore::open(dir.path()).unwrap();
        assert_eq!(store.photo_count().unwrap(), 1);
        assert_eq!(store.vector_count().unwrap(), 0);
    }

    #[test]
    fn prune_folder_removes_vanished_photos_of_that_folder_only() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let sub = folder.join("sub").unwrap();
        let keep = folder.join("keep.jpg").unwrap();
        let gone = folder.join("gone.jpg").unwrap();
        let in_sub = sub.join("x.jpg").unwrap();
        for (parent, photo) in [(&folder, &keep), (&folder, &gone), (&sub, &in_sub)] {
            f.store
                .observe(photo, parent, &key("k", None), None)
                .unwrap();
        }

        let removed = f
            .store
            .prune_folder(&folder, &HashSet::from([keep.uri.clone()]))
            .unwrap();

        assert_eq!(removed, std::slice::from_ref(&gone));
        assert!(f.store.record(&keep).unwrap().is_some());
        assert!(f.store.record(&in_sub).unwrap().is_some());
    }

    #[test]
    fn the_index_and_finished_stages_survive_reopening() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let photo = folder.join("a.jpg").unwrap();
        f.store
            .observe(&photo, &folder, &key("p", None), None)
            .unwrap();
        f.store
            .apply_xmp(&photo, &annotations(Some("kept"), &[]))
            .unwrap();
        f.store.mark_stage_done(&photo, XMP_IMPORT_STAGE).unwrap();
        drop(f.store);

        let reopened = PhotoAnnotationStore::open(&f.root).unwrap();

        assert!(reopened.is_stage_done(&photo, XMP_IMPORT_STAGE).unwrap());
        assert_eq!(
            reopened
                .record(&photo)
                .unwrap()
                .unwrap()
                .description
                .unwrap()
                .value,
            "kept"
        );
    }

    #[test]
    fn a_database_from_a_newer_version_is_refused() {
        let f = fixture();
        let path = f.store.path().to_owned();
        drop(f.store);
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", 99)
            .unwrap();

        assert!(matches!(
            PhotoAnnotationStore::open(&f.root),
            Err(PhotoStoreError::UnsupportedSchema(99))
        ));
    }

    #[test]
    fn marking_a_stage_of_an_unknown_photo_is_a_no_op() {
        let f = fixture();
        let photo = local(&f.root.join("never-observed.jpg"));

        f.store.mark_stage_done(&photo, "x").unwrap();

        assert!(!f.store.is_stage_done(&photo, "x").unwrap());
    }
}
