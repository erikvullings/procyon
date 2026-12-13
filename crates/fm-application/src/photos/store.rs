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
    DescriptionOrigin, FieldSource, GeneratedFields, GenerationMethod, PhotoCapture,
    PhotoChangeKey, PhotoField, PhotoPlace, PhotoRecord, Sourced, TagOrigin, TagScore,
};

/// Directory of the annotation index below the semantic-data root.
pub const PHOTO_INDEX_DIRECTORY: &str = "photos";
const DATABASE_FILE: &str = "annotations.sqlite";
const SCHEMA_VERSION: i64 = 10;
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

/// A folder of a provider change feed (OneDrive `/delta`): its item id, its parent's and its
/// name, from which paths are rebuilt without a path in the feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeltaFolder {
    /// The provider-native item id.
    pub id: String,
    /// The containing folder's id; `None` for the feed's root folder.
    pub parent_id: Option<String>,
    /// The folder's name.
    pub name: String,
}

/// What a job remembers of a root's change feed between runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeltaState {
    /// The opaque token to ask for the next changes with.
    pub token: String,
    /// The root folder's item id.
    pub root_id: String,
    /// Every folder below the root the index knows.
    pub folders: Vec<DeltaFolder>,
}

/// Accumulated time of the successful runs of a stage over earlier jobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageHistory {
    /// The stage id.
    pub stage: String,
    /// Successful runs.
    pub runs: u64,
    /// Time of all runs added up.
    pub total: Duration,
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

    pub(in crate::photos) fn connection(&self) -> std::sync::MutexGuard<'_, Connection> {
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
            Observation::Unchanged => {
                // The sidecar's name can differ for the same key (a moved pair): keep it current
                // so a later orphan check knows which file belonged to this photo.
                tx.execute(
                    "UPDATE photos SET sidecar_location = ?2 WHERE location = ?1 AND sidecar_location IS NOT ?2",
                    params![photo.uri, sidecar.map(|location| location.uri.as_str())],
                )?;
            }
            Observation::PhotoChanged => {
                tx.execute("DELETE FROM stages WHERE location = ?1", [&photo.uri])?;
                tx.execute(
                    "DELETE FROM fields WHERE location = ?1 AND source = 'generated'",
                    [&photo.uri],
                )?;
                tx.execute(
                    "DELETE FROM generated_tags WHERE location = ?1",
                    [&photo.uri],
                )?;
                tx.execute(
                    "DELETE FROM description_origins WHERE location = ?1",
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
        if let Some(rating) = annotations.rating {
            insert_values(
                &tx,
                photo,
                PhotoField::Rating,
                FieldSource::Xmp,
                &[rating.to_string()],
            )?;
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
        // Names in the sidecar are seeds for the faces detected in this photo (task 0427).
        super::faces::store::rematch_xmp_names(&tx, &photo.uri)?;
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
            if field == PhotoField::Description {
                tx.execute(
                    "DELETE FROM description_origins WHERE location = ?1",
                    [&photo.uri],
                )?;
            }
            insert_values(&tx, photo, field, FieldSource::Generated, values)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Stores a description copied from a near-duplicate photo (task 0433): `generated`, method
    /// `reused`, with the photo it came from. Returns `false` and stores nothing when the photo
    /// already has a description of any source.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn apply_reused_description(
        &self,
        photo: &Location,
        description: &str,
        from: &Location,
    ) -> Result<bool, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let has: bool = tx
            .query_row(
                "SELECT 1 FROM fields WHERE location = ?1 AND kind = 'description'",
                [&photo.uri],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if has {
            return Ok(false);
        }
        insert_values(
            &tx,
            photo,
            PhotoField::Description,
            FieldSource::Generated,
            &[description.to_owned()],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO description_origins(location, method, from_location)
             VALUES (?1, ?2, ?3)",
            params![photo.uri, GenerationMethod::Reused.as_str(), from.uri],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Takes the reused description off the given photos and makes the caption stage run for
    /// them again (task 0433: "replace with a real caption"). The reuse stage stays done, so the
    /// photo is not given a reused caption again. Returns how many photos were reset.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn reset_reused_captions(
        &self,
        photos: &[Location],
        caption_stage: &str,
    ) -> Result<usize, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let mut reset = 0;
        for photo in photos {
            let reused: bool = tx
                .query_row(
                    "SELECT 1 FROM description_origins WHERE location = ?1 AND method = 'reused'",
                    [&photo.uri],
                    |_| Ok(()),
                )
                .optional()?
                .is_some();
            if !reused {
                continue;
            }
            tx.execute(
                "DELETE FROM fields WHERE location = ?1 AND kind = 'description' AND source = 'generated'",
                [&photo.uri],
            )?;
            tx.execute(
                "DELETE FROM description_origins WHERE location = ?1",
                [&photo.uri],
            )?;
            tx.execute(
                "DELETE FROM stages WHERE location = ?1 AND stage = ?2",
                params![photo.uri, caption_stage],
            )?;
            reset += 1;
        }
        tx.commit()?;
        Ok(reset)
    }

    /// Replaces the photo's zero-shot tags (task 0433). Tags that equal an XMP tag (any case)
    /// are not stored; XMP tags are never touched.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn set_zero_shot_tags(
        &self,
        photo: &Location,
        tags: &[TagScore],
    ) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let xmp: Vec<String> = tx
            .prepare(
                "SELECT value FROM fields WHERE location = ?1 AND kind = 'tag' AND source = 'xmp'",
            )?
            .query_map([&photo.uri], |row| row.get::<_, String>(0))?
            .collect::<Result<_, _>>()?;
        tx.execute(
            "DELETE FROM generated_tags WHERE location = ?1",
            [&photo.uri],
        )?;
        for tag in tags {
            if xmp.iter().any(|kept| kept.eq_ignore_ascii_case(&tag.tag)) {
                continue;
            }
            tx.execute(
                "INSERT OR REPLACE INTO generated_tags(location, tag, method, score)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    photo.uri,
                    tag.tag,
                    GenerationMethod::ZeroShot.as_str(),
                    f64::from(tag.score)
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Remembers when the photo was modified, in milliseconds since the epoch (task 0433: the
    /// window of caption reuse), as the stand-in for a capture time. It never replaces a time read
    /// from the photo's EXIF ([`Self::set_capture`]). 0 and negative values are not stored.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn set_photo_time(&self, photo: &Location, at_ms: i64) -> Result<(), PhotoStoreError> {
        if at_ms <= 0 {
            return Ok(());
        }
        self.connection().execute(
            "INSERT INTO photo_times(location, at_ms, captured) SELECT location, ?2, 0 FROM photos WHERE location = ?1
             ON CONFLICT(location) DO UPDATE SET at_ms = excluded.at_ms WHERE captured = 0",
            params![photo.uri, at_ms],
        )?;
        Ok(())
    }

    /// Stores what the photo's own metadata says: the EXIF capture time (replacing the
    /// modification-time stand-in) and the GPS position. Without a capture time the stand-in
    /// `fallback_ms` (the modification time, when known) is stored instead; without a position
    /// any earlier one is removed. A photo not in the index is ignored.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn set_capture(
        &self,
        photo: &Location,
        capture: &PhotoCapture,
        fallback_ms: i64,
    ) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        match capture.taken_at_ms.filter(|at| *at > 0) {
            Some(at_ms) => {
                tx.execute(
                    "INSERT INTO photo_times(location, at_ms, captured) SELECT location, ?2, 1 FROM photos WHERE location = ?1
                     ON CONFLICT(location) DO UPDATE SET at_ms = excluded.at_ms, captured = 1",
                    params![photo.uri, at_ms],
                )?;
            }
            None if fallback_ms > 0 => {
                tx.execute(
                    "INSERT INTO photo_times(location, at_ms, captured) SELECT location, ?2, 0 FROM photos WHERE location = ?1
                     ON CONFLICT(location) DO UPDATE SET at_ms = excluded.at_ms, captured = 0",
                    params![photo.uri, fallback_ms],
                )?;
            }
            None => {
                tx.execute("DELETE FROM photo_times WHERE location = ?1", [&photo.uri])?;
            }
        }
        match capture.place {
            Some(place) => {
                tx.execute(
                    "INSERT INTO photo_places(location, latitude, longitude) SELECT location, ?2, ?3 FROM photos WHERE location = ?1
                     ON CONFLICT(location) DO UPDATE SET latitude = excluded.latitude, longitude = excluded.longitude",
                    params![photo.uri, place.latitude, place.longitude],
                )?;
            }
            None => {
                tx.execute("DELETE FROM photo_places WHERE location = ?1", [&photo.uri])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The GPS position stored by [`Self::set_capture`], when the photo had one.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn photo_place(&self, photo: &Location) -> Result<Option<PhotoPlace>, PhotoStoreError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT latitude, longitude FROM photo_places WHERE location = ?1",
                [&photo.uri],
                |row| {
                    Ok(PhotoPlace {
                        latitude: row.get(0)?,
                        longitude: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// The capture time (or, without EXIF, the modification time) stored for the photo.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn photo_time(&self, photo: &Location) -> Result<Option<i64>, PhotoStoreError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT at_ms FROM photo_times WHERE location = ?1",
                [&photo.uri],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Notes that the person opened or searched for these photos (task 0433): they are
    /// captioned before the rest. Photos not in the index are ignored.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn mark_interest(&self, photos: &[Location], at_ms: i64) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        for photo in photos {
            tx.execute(
                "INSERT INTO photo_interest(location, at_ms) SELECT location, ?2 FROM photos WHERE location = ?1
                 ON CONFLICT(location) DO UPDATE SET at_ms = excluded.at_ms",
                params![photo.uri, at_ms],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Whether the person opened or searched for the photo.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn has_interest(&self, photo: &Location) -> Result<bool, PhotoStoreError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT 1 FROM photo_interest WHERE location = ?1",
                [&photo.uri],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Records what `stage`'s output depends on (the label vocabulary, say). When it differs from
    /// the stored one, every photo's mark for the stage and the zero-shot tags are dropped, so
    /// the stage runs again. Returns whether anything was reset.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn reset_stage_on_new_fingerprint(
        &self,
        stage: &str,
        fingerprint: &str,
    ) -> Result<bool, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let stored: Option<String> = tx
            .query_row(
                "SELECT fingerprint FROM stage_fingerprints WHERE stage = ?1",
                [stage],
                |row| row.get(0),
            )
            .optional()?;
        if stored.as_deref() == Some(fingerprint) {
            return Ok(false);
        }
        tx.execute(
            "INSERT OR REPLACE INTO stage_fingerprints(stage, fingerprint) VALUES (?1, ?2)",
            params![stage, fingerprint],
        )?;
        let reset = stored.is_some();
        if reset {
            tx.execute("DELETE FROM stages WHERE stage = ?1", [stage])?;
        }
        tx.commit()?;
        Ok(reset)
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
            rating: None,
            tag_origins: Vec::new(),
            description_origin: None,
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
                "rating" => record.rating = value.parse().ok(),
                "face" => record.faces.push(Sourced {
                    value: decode_face(&value)?,
                    source,
                }),
                other => return Err(PhotoStoreError::Corrupt(format!("field {other}"))),
            }
        }
        drop(statement);
        let mut generated = connection.prepare(
            "SELECT tag, method, score FROM generated_tags WHERE location = ?1
             ORDER BY score DESC, tag",
        )?;
        let rows = generated.query_map([&photo.uri], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, f64>(2)?,
            ))
        })?;
        for row in rows {
            let (tag, method, score) = row?;
            let method = GenerationMethod::parse(&method)
                .ok_or_else(|| PhotoStoreError::Corrupt(format!("method {method}")))?;
            // A tag the photo already has (from XMP or the caption model) is not listed twice.
            if record
                .tags
                .iter()
                .any(|known| known.value.eq_ignore_ascii_case(&tag))
            {
                continue;
            }
            record.tags.push(Sourced {
                value: tag.clone(),
                source: FieldSource::Generated,
            });
            record.tag_origins.push(TagOrigin {
                tag,
                method,
                score: Some(score as f32),
            });
        }
        drop(generated);
        // People the person named in the face clusters (task 0427) are people in the photo.
        for name in super::faces::store::labels_of_photo(&connection, &photo.uri)? {
            if !record
                .persons
                .iter()
                .any(|known| known.value.eq_ignore_ascii_case(&name))
            {
                record.persons.push(Sourced {
                    value: name,
                    source: FieldSource::Generated,
                });
            }
        }
        if record
            .description
            .as_ref()
            .is_some_and(|description| description.source == FieldSource::Generated)
        {
            let origin: Option<(String, Option<String>)> = connection
                .query_row(
                    "SELECT method, from_location FROM description_origins WHERE location = ?1",
                    [&photo.uri],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if let Some((method, from)) = origin {
                record.description_origin = Some(DescriptionOrigin {
                    method: GenerationMethod::parse(&method)
                        .ok_or_else(|| PhotoStoreError::Corrupt(format!("method {method}")))?,
                    from: from
                        .as_deref()
                        .map(|uri| {
                            Location::parse(uri)
                                .map_err(|_| PhotoStoreError::Corrupt(format!("location {uri}")))
                        })
                        .transpose()?,
                });
            }
        }
        Ok(Some(record))
    }

    /// Photos whose description, keywords, hierarchical keywords or person names contain every
    /// word of `query` (case-insensitive; folding is ASCII only), best match first (task 0426:
    /// captions are searchable as text). The caller filters by consent.
    ///
    /// # Errors
    ///
    /// Database failures or a corrupt stored location.
    pub fn search_annotations(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<(Location, u32)>, PhotoStoreError> {
        let words: Vec<String> = query
            .split_whitespace()
            .take(MAX_SEARCH_WORDS)
            .map(str::to_lowercase)
            .collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT location, COUNT(*) FROM (
               SELECT location, value FROM fields
                WHERE kind IN ('description', 'tag', 'hierarchical_tag', 'person')
               UNION ALL
               SELECT location, tag AS value FROM generated_tags
             ) WHERE instr(lower(value), ?1) > 0
             GROUP BY location",
        )?;
        let mut matches: Option<std::collections::HashMap<String, u32>> = None;
        for word in &words {
            let found = statement
                .query_map([word], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            matches = Some(match matches {
                None => found.into_iter().collect(),
                Some(mut so_far) => {
                    let next: std::collections::HashMap<String, u32> = found.into_iter().collect();
                    so_far.retain(|uri, count| match next.get(uri) {
                        Some(more) => {
                            *count += more;
                            true
                        }
                        None => false,
                    });
                    so_far
                }
            });
        }
        let mut ranked: Vec<(String, u32)> = matches.unwrap_or_default().into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        ranked.truncate(limit);
        ranked
            .into_iter()
            .map(|(uri, count)| {
                Location::parse(&uri)
                    .map(|location| (location, count))
                    .map_err(|_| PhotoStoreError::Corrupt(format!("location {uri}")))
            })
            .collect()
    }

    /// Photos at or below `root` for which `stage` has not been marked done, with their sidecar
    /// (task 0426: what a resumed deferred phase still owes).
    ///
    /// # Errors
    ///
    /// Database failures or a corrupt stored location.
    pub fn unfinished_photos(
        &self,
        root: &Location,
        stage: &str,
    ) -> Result<Vec<(Location, Option<Location>)>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT p.location, p.sidecar_location FROM photos p
             JOIN ancestors a ON a.location = p.location
             WHERE a.ancestor = ?1
               AND NOT EXISTS (SELECT 1 FROM stages s WHERE s.location = p.location AND s.stage = ?2)
             ORDER BY p.location",
        )?;
        let rows = statement
            .query_map(params![root.uri, stage], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(photo, sidecar)| {
                let parse = |uri: &str| {
                    Location::parse(uri)
                        .map_err(|_| PhotoStoreError::Corrupt(format!("location {uri}")))
                };
                Ok((parse(&photo)?, sidecar.as_deref().map(parse).transpose()?))
            })
            .collect()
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
        delete_orphans_under(&tx, &folder.uri)?;
        // Forgetting a folder must not hide it from a later, incremental run (a re-included
        // folder has no changes to report): the next job over any root walks everything again.
        tx.execute("DELETE FROM delta_roots", [])?;
        tx.commit()?;
        locations_from_uris(removed)
    }

    /// Forgets what the index holds for `location`, a photo or a folder (a deletion done by
    /// Procyon, task 0432): the rows, and the vectors, which are queued for deletion in the same
    /// transaction. Returns the photos removed.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn forget(&self, location: &Location) -> Result<Vec<Location>, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let mut removed: Vec<String> = tx
            .prepare("SELECT location FROM photos WHERE location = ?1")?
            .query_map([&location.uri], |row| row.get::<_, String>(0))?
            .collect::<Result<_, _>>()?;
        removed.extend(
            tx.prepare("SELECT location FROM ancestors WHERE ancestor = ?1 ORDER BY location")?
                .query_map([&location.uri], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?,
        );
        for uri in &removed {
            queue_vector_delete(&tx, uri)?;
            tx.execute("DELETE FROM photos WHERE location = ?1", [uri])?;
        }
        tx.execute(
            "DELETE FROM orphan_sidecars WHERE location = ?1",
            [&location.uri],
        )?;
        delete_orphans_under(&tx, &location.uri)?;
        tx.commit()?;
        locations_from_uris(removed)
    }

    /// Re-keys the photo at `from` (or every photo below it, when `from` is a folder) to `to`
    /// after a move or rename (task 0432). Annotations, generated fields, finished stages and the
    /// photo's vector (same opaque id) are kept. A photo already indexed at the new location is
    /// replaced: what moved there is the real one. Returns the new locations.
    ///
    /// # Errors
    ///
    /// Database failures or an unparseable location.
    pub fn relocate(
        &self,
        from: &Location,
        to: &Location,
    ) -> Result<Vec<Location>, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let prefix = format!("{}/", from.uri.trim_end_matches('/'));
        let mut moved: Vec<(String, String)> = Vec::new();
        let exact: Option<String> = tx
            .query_row(
                "SELECT location FROM photos WHERE location = ?1",
                [&from.uri],
                |row| row.get(0),
            )
            .optional()?;
        if exact.is_some() {
            moved.push((from.uri.clone(), to.uri.clone()));
        }
        let below: Vec<String> = tx
            .prepare("SELECT location FROM ancestors WHERE ancestor = ?1 ORDER BY location")?
            .query_map([&from.uri], |row| row.get::<_, String>(0))?
            .collect::<Result<_, _>>()?;
        for old in below {
            if let Some(rest) = old.strip_prefix(&prefix) {
                moved.push((
                    old.clone(),
                    format!("{}/{rest}", to.uri.trim_end_matches('/')),
                ));
            }
        }
        let mut relocated = Vec::with_capacity(moved.len());
        for (old, new) in moved {
            if old == new {
                continue;
            }
            let new_location = Location::parse(&new)
                .map_err(|error| PhotoStoreError::Corrupt(format!("location {new}: {error}")))?;
            let folder = new_location
                .parent()
                .map_err(|_| PhotoStoreError::InvalidLocation)?
                .ok_or(PhotoStoreError::InvalidLocation)?;
            // What the index thinks is at the target is stale: the moved photo replaces it.
            queue_vector_delete(&tx, &new)?;
            tx.execute("DELETE FROM photos WHERE location = ?1", [&new])?;
            tx.execute(
                "INSERT INTO photos(location, folder, photo_key, sidecar_key, sidecar_location)
                 SELECT ?2, ?3, photo_key, sidecar_key, NULL FROM photos WHERE location = ?1",
                params![old, new, folder.uri],
            )?;
            for table in [
                "fields",
                "stages",
                "photo_vectors",
                "photo_texts",
                "generated_tags",
                "description_origins",
                "photo_times",
                "photo_places",
                "photo_interest",
                "faces",
                "written_fields",
                "photo_sources",
                "photo_mine",
            ] {
                tx.execute(
                    &format!("UPDATE {table} SET location = ?2 WHERE location = ?1"),
                    params![old, new],
                )?;
            }
            for ancestor in ancestors(&folder)? {
                tx.execute(
                    "INSERT INTO ancestors(location, ancestor) VALUES (?1, ?2)",
                    params![new, ancestor],
                )?;
            }
            tx.execute("DELETE FROM photos WHERE location = ?1", [&old])?;
            relocated.push(new_location);
        }
        // Orphans keyed by the old location are re-found by the next scan of their folder.
        tx.execute(
            "DELETE FROM orphan_sidecars WHERE location = ?1",
            [&from.uri],
        )?;
        delete_orphans_under(&tx, &from.uri)?;
        tx.commit()?;
        Ok(relocated)
    }

    /// The sidecar the index last saw next to a photo, if any (task 0428).
    ///
    /// # Errors
    ///
    /// Database failures or a corrupt stored location.
    pub fn sidecar_location(&self, photo: &Location) -> Result<Option<Location>, PhotoStoreError> {
        let uri: Option<Option<String>> = self
            .connection()
            .query_row(
                "SELECT sidecar_location FROM photos WHERE location = ?1",
                [&photo.uri],
                |row| row.get(0),
            )
            .optional()?;
        uri.flatten()
            .map(|uri| {
                Location::parse(&uri)
                    .map_err(|_| PhotoStoreError::Corrupt(format!("location {uri}")))
            })
            .transpose()
    }

    /// Records that `fields` of a photo were written to `target`, and brings the stored change
    /// key up to date with what the write produced, so the next scan sees the written file as
    /// the one the index already knows rather than as a change (task 0428). Stored values and
    /// finished stages stay: a write-back is not a change of the photo.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn record_written(
        &self,
        photo: &Location,
        key: &PhotoChangeKey,
        sidecar: Option<&Location>,
        fields: &[PhotoField],
        target: &str,
        at_ms: i64,
    ) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let known: bool = tx
            .query_row(
                "SELECT 1 FROM photos WHERE location = ?1",
                [&photo.uri],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if !known {
            return Ok(());
        }
        update_keys(&tx, photo, key, sidecar)?;
        for field in fields {
            tx.execute(
                "INSERT OR REPLACE INTO written_fields(location, kind, target, written_ms)
                 VALUES (?1, ?2, ?3, ?4)",
                params![photo.uri, field.as_str(), target, at_ms],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The fields an earlier write-back wrote for a photo, as `(field kind, target)`.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn written_fields(
        &self,
        photo: &Location,
    ) -> Result<Vec<(String, String)>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT kind, target FROM written_fields WHERE location = ?1 ORDER BY kind, target",
        )?;
        let rows = statement
            .query_map([&photo.uri], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// The sidecars of photos of `folder` (not of its subfolders) that are not in `keep`: the
    /// photos vanished, and these files may now be orphans. Call before [`Self::prune_folder`].
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn sidecars_of_missing_photos(
        &self,
        folder: &Location,
        keep: &HashSet<String>,
    ) -> Result<HashSet<String>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT location, sidecar_location FROM photos WHERE folder = ?1 AND sidecar_location IS NOT NULL",
        )?;
        let rows = statement
            .query_map([&folder.uri], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .filter(|(photo, _)| !keep.contains(photo))
            .map(|(_, sidecar)| sidecar)
            .collect())
    }

    /// The orphaned sidecars recorded for exactly `folder`.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn orphans_in_folder(&self, folder: &Location) -> Result<HashSet<String>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement =
            connection.prepare("SELECT location FROM orphan_sidecars WHERE folder = ?1")?;
        Ok(statement
            .query_map([&folder.uri], |row| row.get::<_, String>(0))?
            .collect::<Result<_, _>>()?)
    }

    /// Replaces the orphans recorded for exactly `folder` with what its latest listing found.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn replace_orphans(
        &self,
        folder: &Location,
        orphans: &[Location],
    ) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        tx.execute(
            "DELETE FROM orphan_sidecars WHERE folder = ?1",
            [&folder.uri],
        )?;
        for orphan in orphans {
            tx.execute(
                "INSERT OR REPLACE INTO orphan_sidecars(location, folder) VALUES (?1, ?2)",
                params![orphan.uri, folder.uri],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// A page of the orphaned sidecars at or below `root`, sorted by location, with the total.
    ///
    /// # Errors
    ///
    /// Database failures or a corrupt location.
    pub fn orphans_under(
        &self,
        root: &Location,
        offset: u64,
        limit: u16,
    ) -> Result<(u64, Vec<Location>), PhotoStoreError> {
        let connection = self.connection();
        let prefix = format!("{}/", root.uri.trim_end_matches('/'));
        let filter = "(folder = ?1 OR substr(folder, 1, length(?2)) = ?2)";
        let total: i64 = connection.query_row(
            &format!("SELECT COUNT(*) FROM orphan_sidecars WHERE {filter}"),
            params![root.uri, prefix],
            |row| row.get(0),
        )?;
        let uris = connection
            .prepare(&format!(
                "SELECT location FROM orphan_sidecars WHERE {filter} ORDER BY location LIMIT ?3 OFFSET ?4"
            ))?
            .query_map(
                params![
                    root.uri,
                    prefix,
                    i64::from(limit),
                    i64::try_from(offset).unwrap_or(i64::MAX)
                ],
                |row| row.get::<_, String>(0),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok((
            u64::try_from(total).unwrap_or(0),
            locations_from_uris(uris)?,
        ))
    }

    /// The change-feed state saved for `root`, if any.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn delta_state(&self, root: &Location) -> Result<Option<DeltaState>, PhotoStoreError> {
        let connection = self.connection();
        let Some((token, root_id)) = connection
            .query_row(
                "SELECT token, root_id FROM delta_roots WHERE root = ?1",
                [&root.uri],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let mut statement = connection
            .prepare("SELECT id, parent_id, name FROM delta_folders WHERE root = ?1 ORDER BY id")?;
        let folders = statement
            .query_map([&root.uri], |row| {
                Ok(DeltaFolder {
                    id: row.get(0)?,
                    parent_id: row.get(1)?,
                    name: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(DeltaState {
            token,
            root_id,
            folders,
        }))
    }

    /// Replaces the change-feed state of `root` (token and folder map) atomically.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn save_delta_state(
        &self,
        root: &Location,
        state: &DeltaState,
    ) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        tx.execute("DELETE FROM delta_folders WHERE root = ?1", [&root.uri])?;
        tx.execute(
            "INSERT OR REPLACE INTO delta_roots(root, token, root_id) VALUES (?1, ?2, ?3)",
            params![root.uri, state.token, state.root_id],
        )?;
        for folder in &state.folders {
            tx.execute(
                "INSERT OR REPLACE INTO delta_folders(root, id, parent_id, name)
                 VALUES (?1, ?2, ?3, ?4)",
                params![root.uri, folder.id, folder.parent_id, folder.name],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Forgets the change-feed state of `root`: the next job walks it completely.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn clear_delta_state(&self, root: &Location) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        tx.execute("DELETE FROM delta_folders WHERE root = ?1", [&root.uri])?;
        tx.execute("DELETE FROM delta_roots WHERE root = ?1", [&root.uri])?;
        tx.commit()?;
        Ok(())
    }

    /// The indexed photos whose own key or sidecar key was made from the provider item `item_id`
    /// (`rev:<id>:<cTag>`): how a deletion in a change feed, which names only an id, finds its
    /// photos.
    ///
    /// # Errors
    ///
    /// Database failures or a corrupt location.
    pub fn locations_for_item(&self, item_id: &str) -> Result<Vec<Location>, PhotoStoreError> {
        let prefix = format!("rev:{item_id}:");
        let length = i64::try_from(prefix.chars().count()).unwrap_or(i64::MAX);
        let uris = {
            let connection = self.connection();
            let mut statement = connection.prepare(
                "SELECT location FROM photos
                 WHERE substr(photo_key, 1, ?2) = ?1 OR substr(sidecar_key, 1, ?2) = ?1
                 ORDER BY location",
            )?;
            statement
                .query_map(params![prefix, length], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        locations_from_uris(uris)
    }

    /// Adds the stage timings of a finished job to the history that pre-run estimates use.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn add_stage_history(&self, timings: &[StageHistory]) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        for timing in timings {
            let runs = i64::try_from(timing.runs).unwrap_or(i64::MAX);
            let micros = i64::try_from(timing.total.as_micros()).unwrap_or(i64::MAX);
            tx.execute(
                "INSERT INTO stage_history(stage, runs, total_micros) VALUES (?1, ?2, ?3)
                 ON CONFLICT(stage) DO UPDATE SET
                   runs = runs + excluded.runs,
                   total_micros = total_micros + excluded.total_micros",
                params![timing.stage, runs, micros],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The accumulated stage timings of earlier jobs.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn stage_history(&self) -> Result<Vec<StageHistory>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement = connection
            .prepare("SELECT stage, runs, total_micros FROM stage_history ORDER BY stage")?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows
            .into_iter()
            .map(|(stage, runs, micros)| StageHistory {
                stage,
                runs: u64::try_from(runs).unwrap_or(0),
                total: Duration::from_micros(u64::try_from(micros).unwrap_or(0)),
            })
            .collect())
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
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        // A photo keeps the id it was first embedded under, also after a move or rename
        // re-keyed it (task 0432): the vector in the worker stays valid.
        let existing: Option<String> = tx
            .query_row(
                "SELECT vector_id FROM photo_vectors WHERE location = ?1",
                [&photo.uri],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            tx.commit()?;
            return Ok(id);
        }
        let id = fresh_vector_id(&tx, photo)?;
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

    /// Hash of the caption text last embedded for `photo`, if any.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn text_hash(&self, photo: &Location) -> Result<Option<String>, PhotoStoreError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT hash FROM photo_texts WHERE location = ?1",
                [&photo.uri],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Forgets the recorded caption text hash of `photo`.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn clear_text_hash(&self, photo: &Location) -> Result<(), PhotoStoreError> {
        self.connection()
            .execute("DELETE FROM photo_texts WHERE location = ?1", [&photo.uri])?;
        Ok(())
    }

    /// Records the hash of the caption text just embedded for `photo`. A photo that left the
    /// index in the meantime records nothing.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn set_text_hash(&self, photo: &Location, hash: &str) -> Result<(), PhotoStoreError> {
        self.connection().execute(
            "INSERT INTO photo_texts(location, hash)
             SELECT location, ?2 FROM photos WHERE location = ?1
             ON CONFLICT(location) DO UPDATE SET hash = excluded.hash",
            params![photo.uri, hash],
        )?;
        Ok(())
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

    /// Up to `limit` mapped photo vector ids, in id order. A stable sample of the library: the ids
    /// are digests of the locations, so an order by id is unrelated to the photos' content.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn mapped_vector_ids(&self, limit: usize) -> Result<Vec<String>, PhotoStoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let connection = self.connection();
        let mut statement = connection
            .prepare("SELECT vector_id FROM photo_vectors ORDER BY vector_id LIMIT ?1")?;
        let ids = statement
            .query_map([limit], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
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

/// The opaque id the worker first knows a photo by: a digest of its location, so the worker
/// never sees a path. A photo keeps its id when a move re-keys it (see
/// [`PhotoAnnotationStore::relocate`]), so only a photo's *first* id is this digest.
#[must_use]
pub fn vector_id(photo: &Location) -> String {
    vector_id_variant(photo, 0)
}

fn vector_id_variant(photo: &Location, variant: u32) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"procyon-photo/1\0");
    hasher.update(photo.uri.as_bytes());
    if variant > 0 {
        hasher.update(b"\0");
        hasher.update(variant.to_be_bytes());
    }
    let digest = hasher.finalize();
    let mut id = String::with_capacity(6 + digest.len() * 2);
    id.push_str("photo-");
    for byte in digest {
        id.push_str(&format!("{byte:02x}"));
    }
    id
}

/// An id no other photo holds: the digest of the location, unless a photo that moved away from
/// this location still carries it (then the next variant).
fn fresh_vector_id(tx: &Transaction<'_>, photo: &Location) -> Result<String, PhotoStoreError> {
    for variant in 0..u32::MAX {
        let id = vector_id_variant(photo, variant);
        let taken = tx
            .query_row(
                "SELECT 1 FROM photo_vectors WHERE vector_id = ?1",
                [&id],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !taken {
            return Ok(id);
        }
    }
    Err(PhotoStoreError::Corrupt("no free vector id".to_owned()))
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
    // The photo's faces go with it: their vectors are queued, the rows follow by cascade.
    super::faces::store::queue_face_deletes(tx, uri)?;
    Ok(())
}

/// Drops the orphan records of every folder at or below `uri`.
fn delete_orphans_under(tx: &Transaction<'_>, uri: &str) -> Result<(), PhotoStoreError> {
    let prefix = format!("{}/", uri.trim_end_matches('/'));
    tx.execute(
        "DELETE FROM orphan_sidecars WHERE folder = ?1 OR substr(folder, 1, length(?2)) = ?2",
        params![uri, prefix],
    )?;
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

/// Most words of a text query that are matched.
const MAX_SEARCH_WORDS: usize = 8;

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

pub(super) fn decode_face(value: &str) -> Result<FaceRegion, PhotoStoreError> {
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

/// One schema migration step.
type MigrationStep = fn(&Connection) -> Result<(), PhotoStoreError>;

fn migrate(connection: &Connection) -> Result<(), PhotoStoreError> {
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(PhotoStoreError::UnsupportedSchema(version));
    }
    // Step `n` moves the schema from version `n` to `n + 1`.
    let steps: [MigrationStep; SCHEMA_VERSION as usize] = [
        migrate_to_base,
        migrate_to_vectors,
        migrate_to_delta,
        migrate_to_orphans,
        migrate_to_texts,
        migrate_to_generated,
        super::faces::store::migrate_to_faces,
        migrate_to_written,
        super::source_store::migrate_to_sources,
        migrate_to_places,
    ];
    let done = usize::try_from(version).unwrap_or(0);
    for step in steps.iter().skip(done) {
        step(connection)?;
    }
    Ok(())
}

/// Version 1: photos, ancestors, fields and finished stages.
fn migrate_to_base(connection: &Connection) -> Result<(), PhotoStoreError> {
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
    Ok(())
}

/// Version 6 (task 0433): zero-shot tags with method and score, where a generated description
/// came from, the photo's time, the signal that the person looked at or searched for a photo,
/// and a fingerprint per stage (what a stage's output depended on, to redo it when that changes).
fn migrate_to_generated(connection: &Connection) -> Result<(), PhotoStoreError> {
    connection.execute_batch(
        "BEGIN;
         CREATE TABLE generated_tags(
           location TEXT NOT NULL REFERENCES photos(location) ON DELETE CASCADE,
           tag TEXT NOT NULL,
           method TEXT NOT NULL,
           score REAL NOT NULL,
           PRIMARY KEY(location, tag)
         );
         CREATE TABLE description_origins(
           location TEXT PRIMARY KEY REFERENCES photos(location) ON DELETE CASCADE,
           method TEXT NOT NULL,
           from_location TEXT
         );
         CREATE TABLE photo_times(
           location TEXT PRIMARY KEY REFERENCES photos(location) ON DELETE CASCADE,
           at_ms INTEGER NOT NULL
         );
         CREATE TABLE photo_interest(
           location TEXT PRIMARY KEY REFERENCES photos(location) ON DELETE CASCADE,
           at_ms INTEGER NOT NULL
         );
         CREATE TABLE stage_fingerprints(
           stage TEXT PRIMARY KEY,
           fingerprint TEXT NOT NULL
         );
         PRAGMA user_version = 6;
         COMMIT;",
    )?;
    Ok(())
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

/// Version 3: the change-feed token and folder map per root, and stage timings of earlier jobs.
fn migrate_to_delta(connection: &Connection) -> Result<(), PhotoStoreError> {
    connection.execute_batch(
        "BEGIN;
         CREATE TABLE delta_roots(
           root TEXT PRIMARY KEY,
           token TEXT NOT NULL,
           root_id TEXT NOT NULL
         );
         CREATE TABLE delta_folders(
           root TEXT NOT NULL REFERENCES delta_roots(root) ON DELETE CASCADE,
           id TEXT NOT NULL,
           parent_id TEXT,
           name TEXT NOT NULL,
           PRIMARY KEY(root, id)
         );
         CREATE TABLE stage_history(
           stage TEXT PRIMARY KEY,
           runs INTEGER NOT NULL,
           total_micros INTEGER NOT NULL
         );
         PRAGMA user_version = 3;
         COMMIT;",
    )?;
    Ok(())
}

/// Version 4: sidecars found without their photo (task 0432).
fn migrate_to_orphans(connection: &Connection) -> Result<(), PhotoStoreError> {
    connection.execute_batch(
        "BEGIN;
         CREATE TABLE orphan_sidecars(
           location TEXT PRIMARY KEY,
           folder TEXT NOT NULL
         );
         CREATE INDEX orphan_sidecars_by_folder ON orphan_sidecars(folder);
         PRAGMA user_version = 4;
         COMMIT;",
    )?;
    Ok(())
}

/// Version 8: which fields were written back to a sidecar or file (task 0428).
fn migrate_to_written(connection: &Connection) -> Result<(), PhotoStoreError> {
    connection.execute_batch(
        "BEGIN;
         CREATE TABLE written_fields(
           location TEXT NOT NULL REFERENCES photos(location) ON DELETE CASCADE,
           kind TEXT NOT NULL,
           target TEXT NOT NULL,
           written_ms INTEGER NOT NULL,
           PRIMARY KEY(location, kind, target)
         );
         PRAGMA user_version = 8;
         COMMIT;",
    )?;
    Ok(())
}

/// Version 10: whether a photo's stored time came from its EXIF (`captured`) rather than from its
/// modification time, and the EXIF GPS position of photos that have one.
fn migrate_to_places(connection: &Connection) -> Result<(), PhotoStoreError> {
    connection.execute_batch(
        "BEGIN;
         ALTER TABLE photo_times ADD COLUMN captured INTEGER NOT NULL DEFAULT 0;
         CREATE TABLE IF NOT EXISTS photo_places(
           location TEXT PRIMARY KEY REFERENCES photos(location) ON DELETE CASCADE,
           latitude REAL NOT NULL,
           longitude REAL NOT NULL
         );
         PRAGMA user_version = 10;
         COMMIT;",
    )?;
    Ok(())
}

/// Version 5: the hash of the caption text last embedded per photo (task 0426), so a changed
/// description or keyword set is embedded again and an unchanged one is not.
fn migrate_to_texts(connection: &Connection) -> Result<(), PhotoStoreError> {
    connection.execute_batch(
        "BEGIN;
         CREATE TABLE photo_texts(
           location TEXT PRIMARY KEY REFERENCES photos(location) ON DELETE CASCADE,
           hash TEXT NOT NULL
         );
         PRAGMA user_version = 5;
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
                    "DROP TABLE pending_face_deletes; DROP TABLE faces; DROP TABLE face_clusters; DROP TABLE generated_tags; DROP TABLE description_origins; DROP TABLE photo_places; DROP TABLE photo_times; DROP TABLE photo_interest; DROP TABLE stage_fingerprints; DROP TABLE photo_vectors; DROP TABLE pending_vector_deletes;
                     DROP TABLE delta_folders; DROP TABLE delta_roots; DROP TABLE stage_history; DROP TABLE orphan_sidecars; DROP TABLE photo_texts; DROP TABLE written_fields;
                     PRAGMA user_version = 1;",
                )
                .unwrap();
        }
        let store = PhotoAnnotationStore::open(dir.path()).unwrap();
        assert_eq!(store.photo_count().unwrap(), 1);
        assert_eq!(store.vector_count().unwrap(), 0);
    }

    #[test]
    fn a_version_five_database_gains_the_generated_value_tables_and_keeps_its_rows() {
        let dir = tempfile::tempdir().unwrap();
        let photo = local(&dir.path().join("album/a.jpg"));
        {
            let store = PhotoAnnotationStore::open(dir.path()).unwrap();
            let folder = photo.parent().unwrap().unwrap();
            store
                .observe(&photo, &folder, &key("k", None), None)
                .unwrap();
            store
                .apply_generated(&photo, &generated("A beach", &["sea"]))
                .unwrap();
            let connection = Connection::open(store.path()).unwrap();
            connection
                .execute_batch(
                    "DROP TABLE pending_face_deletes; DROP TABLE faces; DROP TABLE face_clusters; DROP TABLE generated_tags; DROP TABLE description_origins; DROP TABLE photo_places; DROP TABLE photo_times;
                     DROP TABLE photo_interest; DROP TABLE stage_fingerprints; DROP TABLE written_fields; PRAGMA user_version = 5;",
                )
                .unwrap();
        }

        let store = PhotoAnnotationStore::open(dir.path()).unwrap();

        let record = store.record(&photo).unwrap().unwrap();
        assert_eq!(record.description.unwrap().value, "A beach");
        assert!(record.tag_origins.is_empty() && record.description_origin.is_none());
        store
            .set_zero_shot_tags(
                &photo,
                &[TagScore {
                    tag: "beach".to_owned(),
                    score: 0.4,
                }],
            )
            .unwrap();
        assert_eq!(store.record(&photo).unwrap().unwrap().tag_origins.len(), 1);
    }

    #[test]
    fn zero_shot_tags_sit_beside_xmp_and_model_tags_without_duplicates_and_are_replaced_as_a_set() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let photo = folder.join("a.jpg").unwrap();
        f.store
            .observe(&photo, &folder, &key("p", None), None)
            .unwrap();
        f.store
            .apply_xmp(&photo, &annotations(None, &["Beach", "holiday"]))
            .unwrap();
        let model_tagged = folder.join("m.jpg").unwrap();
        f.store
            .observe(&model_tagged, &folder, &key("m", None), None)
            .unwrap();
        f.store
            .apply_generated(&model_tagged, &generated("", &["sea", "waves"]))
            .unwrap();
        let tag = |name: &str, score: f32| TagScore {
            tag: name.to_owned(),
            score,
        };

        f.store
            .set_zero_shot_tags(
                &photo,
                &[tag("beach", 0.5), tag("dog", 0.31), tag("SEA", 0.4)],
            )
            .unwrap();

        let record = f.store.record(&photo).unwrap().unwrap();
        let values: Vec<&str> = record.tags.iter().map(|t| t.value.as_str()).collect();
        assert_eq!(
            values
                .iter()
                .filter(|v| v.eq_ignore_ascii_case("beach"))
                .count(),
            1
        );
        assert!(values.contains(&"dog") && values.contains(&"holiday"));
        assert_eq!(
            record.tag_origins.len(),
            2,
            "beach is XMP: dog and SEA are new"
        );
        // A tag the caption model already gave is not listed twice either.
        f.store
            .set_zero_shot_tags(&model_tagged, &[tag("Sea", 0.4), tag("dog", 0.4)])
            .unwrap();
        let model_record = f.store.record(&model_tagged).unwrap().unwrap();
        assert_eq!(
            model_record
                .tags
                .iter()
                .filter(|t| t.value.eq_ignore_ascii_case("sea"))
                .count(),
            1
        );
        assert_eq!(model_record.tag_origins.len(), 1);

        f.store
            .set_zero_shot_tags(&photo, &[tag("cat", 0.9)])
            .unwrap();
        let again = f.store.record(&photo).unwrap().unwrap();
        assert!(!again.tags.iter().any(|t| t.value == "dog"));
        assert!(again.tags.iter().any(|t| t.value == "cat"));
        assert!(
            f.store
                .search_annotations("cat", 5)
                .unwrap()
                .iter()
                .any(|(l, _)| *l == photo)
        );
        // A changed photo drops its generated values.
        f.store
            .observe(&photo, &folder, &key("changed", None), None)
            .unwrap();
        assert!(
            f.store
                .record(&photo)
                .unwrap()
                .unwrap()
                .tag_origins
                .is_empty()
        );
    }

    #[test]
    fn a_reused_description_records_its_source_never_overwrites_and_is_reset_on_request() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let (a, b, c) = (
            folder.join("a.jpg").unwrap(),
            folder.join("b.jpg").unwrap(),
            folder.join("c.jpg").unwrap(),
        );
        for photo in [&a, &b, &c] {
            f.store
                .observe(photo, &folder, &key("p", None), None)
                .unwrap();
        }
        f.store
            .apply_xmp(&c, &annotations(Some("mine"), &[]))
            .unwrap();

        assert!(f.store.apply_reused_description(&a, "Dunes", &b).unwrap());
        assert!(
            !f.store.apply_reused_description(&c, "Dunes", &b).unwrap(),
            "XMP wins"
        );
        assert!(
            !f.store.apply_reused_description(&a, "Other", &b).unwrap(),
            "no overwrite"
        );

        let record = f.store.record(&a).unwrap().unwrap();
        let origin = record.description_origin.unwrap();
        assert_eq!(
            (origin.method, origin.from),
            (GenerationMethod::Reused, Some(b.clone()))
        );
        assert_eq!(record.description.unwrap().source, FieldSource::Generated);
        f.store.mark_stage_done(&a, "caption").unwrap();
        f.store.mark_stage_done(&a, "caption-reuse").unwrap();

        let reset = f
            .store
            .reset_reused_captions(&[a.clone(), b.clone(), c.clone()], "caption")
            .unwrap();

        assert_eq!(reset, 1);
        let cleared = f.store.record(&a).unwrap().unwrap();
        assert!(cleared.description.is_none() && cleared.description_origin.is_none());
        assert!(!f.store.is_stage_done(&a, "caption").unwrap());
        assert!(f.store.is_stage_done(&a, "caption-reuse").unwrap());
        assert_eq!(
            f.store
                .record(&c)
                .unwrap()
                .unwrap()
                .description
                .unwrap()
                .value,
            "mine"
        );
        // A model caption replaces the origin.
        f.store.apply_reused_description(&a, "Dunes", &b).unwrap();
        f.store
            .apply_generated(&a, &generated("Real", &[]))
            .unwrap();
        assert!(
            f.store
                .record(&a)
                .unwrap()
                .unwrap()
                .description_origin
                .is_none()
        );
    }

    #[test]
    fn a_capture_time_beats_the_modification_time_and_a_place_is_stored_only_when_given() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let photo = folder.join("a.jpg").unwrap();
        let moved = local(&f.root.join("other")).join("a.jpg").unwrap();
        let bare = folder.join("bare.jpg").unwrap();
        for location in [&photo, &bare] {
            f.store
                .observe(location, &folder, &key("p", None), None)
                .unwrap();
        }
        f.store.set_photo_time(&photo, 9_000).unwrap();
        f.store.set_photo_time(&bare, 9_000).unwrap();
        let place = PhotoPlace {
            latitude: 52.5,
            longitude: 4.9,
        };
        f.store
            .set_capture(
                &photo,
                &PhotoCapture {
                    taken_at_ms: Some(1_000),
                    place: Some(place),
                },
                9_000,
            )
            .unwrap();
        // A later modification-time write does not replace the EXIF time.
        f.store.set_photo_time(&photo, 20_000).unwrap();
        assert_eq!(f.store.photo_time(&photo).unwrap(), Some(1_000));
        assert_eq!(f.store.photo_place(&photo).unwrap(), Some(place));

        // No EXIF: the modification time stands in and there is no place.
        f.store
            .set_capture(&bare, &PhotoCapture::default(), 9_000)
            .unwrap();
        assert_eq!(f.store.photo_time(&bare).unwrap(), Some(9_000));
        assert_eq!(f.store.photo_place(&bare).unwrap(), None);

        // Both follow a move, and a re-read that finds no tags clears them.
        f.store.relocate(&photo, &moved).unwrap();
        assert_eq!(f.store.photo_time(&moved).unwrap(), Some(1_000));
        assert_eq!(f.store.photo_place(&moved).unwrap(), Some(place));
        f.store
            .set_capture(&moved, &PhotoCapture::default(), 30_000)
            .unwrap();
        assert_eq!(f.store.photo_time(&moved).unwrap(), Some(30_000));
        assert_eq!(f.store.photo_place(&moved).unwrap(), None);
    }

    #[test]
    fn a_place_without_a_capture_time_is_stored() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let photo = folder.join("gps_only.jpg").unwrap();
        f.store
            .observe(&photo, &folder, &key("p", None), None)
            .unwrap();
        let place = PhotoPlace {
            latitude: 52.5,
            longitude: 4.9,
        };
        f.store
            .set_capture(
                &photo,
                &PhotoCapture {
                    taken_at_ms: None,
                    place: Some(place),
                },
                0,
            )
            .unwrap();
        assert_eq!(f.store.photo_place(&photo).unwrap(), Some(place));
        assert_eq!(f.store.photo_time(&photo).unwrap(), None);
    }

    #[test]
    fn a_version_nine_database_gains_the_capture_columns() {
        let dir = tempfile::tempdir().unwrap();
        {
            let store = PhotoAnnotationStore::open(dir.path()).unwrap();
            let folder = local(&dir.path().join("p"));
            let photo = folder.join("a.jpg").unwrap();
            store
                .observe(&photo, &folder, &key("a", None), None)
                .unwrap();
            store.set_photo_time(&photo, 5_000).unwrap();
            let connection = Connection::open(store.path()).unwrap();
            connection
                .execute_batch(
                    "DROP TABLE photo_places;
                     ALTER TABLE photo_times DROP COLUMN captured;
                     PRAGMA user_version = 9;",
                )
                .unwrap();
        }
        let store = PhotoAnnotationStore::open(dir.path()).unwrap();
        let photo = local(&dir.path().join("p")).join("a.jpg").unwrap();
        assert_eq!(store.photo_time(&photo).unwrap(), Some(5_000));
        assert_eq!(store.photo_place(&photo).unwrap(), None);
    }

    #[test]
    fn times_interest_and_fingerprints_are_kept_per_photo_and_follow_a_move() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let photo = folder.join("a.jpg").unwrap();
        let moved = local(&f.root.join("other")).join("a.jpg").unwrap();
        f.store
            .observe(&photo, &folder, &key("p", None), None)
            .unwrap();

        f.store.set_photo_time(&photo, 1_000).unwrap();
        f.store.set_photo_time(&photo, 2_000).unwrap();
        f.store
            .mark_interest(std::slice::from_ref(&photo), 5)
            .unwrap();
        f.store
            .mark_interest(&[local(&f.root.join("album/unknown.jpg"))], 5)
            .unwrap();

        assert_eq!(f.store.photo_time(&photo).unwrap(), Some(2_000));
        assert!(f.store.has_interest(&photo).unwrap());
        f.store.relocate(&photo, &moved).unwrap();
        assert_eq!(f.store.photo_time(&moved).unwrap(), Some(2_000));
        assert!(f.store.has_interest(&moved).unwrap());

        f.store.mark_stage_done(&moved, "zero-shot-tags").unwrap();
        assert!(
            !f.store
                .reset_stage_on_new_fingerprint("zero-shot-tags", "one")
                .unwrap(),
            "first fingerprint resets nothing"
        );
        assert!(
            !f.store
                .reset_stage_on_new_fingerprint("zero-shot-tags", "one")
                .unwrap()
        );
        assert!(f.store.is_stage_done(&moved, "zero-shot-tags").unwrap());
        assert!(
            f.store
                .reset_stage_on_new_fingerprint("zero-shot-tags", "two")
                .unwrap()
        );
        assert!(!f.store.is_stage_done(&moved, "zero-shot-tags").unwrap());
    }

    #[test]
    fn a_version_two_database_gains_the_change_feed_tables() {
        let dir = tempfile::tempdir().unwrap();
        {
            let store = PhotoAnnotationStore::open(dir.path()).unwrap();
            let connection = Connection::open(store.path()).unwrap();
            connection
                .execute_batch(
                    "DROP TABLE pending_face_deletes; DROP TABLE faces; DROP TABLE face_clusters; DROP TABLE generated_tags; DROP TABLE description_origins; DROP TABLE photo_places; DROP TABLE photo_times; DROP TABLE photo_interest; DROP TABLE stage_fingerprints; DROP TABLE delta_folders; DROP TABLE delta_roots; DROP TABLE stage_history; DROP TABLE orphan_sidecars; DROP TABLE photo_texts; DROP TABLE written_fields;
                     PRAGMA user_version = 2;",
                )
                .unwrap();
        }
        let store = PhotoAnnotationStore::open(dir.path()).unwrap();
        assert!(
            store
                .delta_state(&local(&dir.path().join("p")))
                .unwrap()
                .is_none()
        );
        assert!(store.stage_history().unwrap().is_empty());
    }

    fn state(token: &str) -> DeltaState {
        DeltaState {
            token: token.to_owned(),
            root_id: "root".to_owned(),
            folders: vec![
                DeltaFolder {
                    id: "a".to_owned(),
                    parent_id: Some("root".to_owned()),
                    name: "Album".to_owned(),
                },
                DeltaFolder {
                    id: "b".to_owned(),
                    parent_id: Some("a".to_owned()),
                    name: "Sub".to_owned(),
                },
            ],
        }
    }

    #[test]
    fn change_feed_state_is_saved_replaced_and_cleared_per_root() {
        let f = fixture();
        let root = local(&f.root.join("drive"));
        let other = local(&f.root.join("other"));
        assert!(f.store.delta_state(&root).unwrap().is_none());

        f.store.save_delta_state(&root, &state("t1")).unwrap();
        f.store.save_delta_state(&other, &state("o1")).unwrap();
        f.store.save_delta_state(&root, &state("t2")).unwrap();

        assert_eq!(f.store.delta_state(&root).unwrap(), Some(state("t2")));
        f.store.clear_delta_state(&root).unwrap();
        assert!(f.store.delta_state(&root).unwrap().is_none());
        assert_eq!(f.store.delta_state(&other).unwrap(), Some(state("o1")));
    }

    #[test]
    fn removing_a_folder_forgets_change_feed_state_so_a_re_included_folder_is_walked_again() {
        let f = fixture();
        let root = local(&f.root.join("drive"));
        f.store.save_delta_state(&root, &state("t")).unwrap();

        f.store
            .remove_under(&root.join("private").unwrap())
            .unwrap();

        assert!(f.store.delta_state(&root).unwrap().is_none());
    }

    #[test]
    fn photos_and_sidecars_are_found_by_the_provider_item_id_in_their_keys() {
        let f = fixture();
        let folder = local(&f.root.join("album"));
        let by_photo = folder.join("a.jpg").unwrap();
        let by_sidecar = folder.join("b.jpg").unwrap();
        let other = folder.join("c.jpg").unwrap();
        for (photo, photo_key, sidecar_key) in [
            (&by_photo, "rev:id1:ctag", None),
            (&by_sidecar, "rev:id2:ctag", Some("rev:id1x:c".to_owned())),
            (&other, "rev:id10:ctag", Some("rev:id3:c".to_owned())),
        ] {
            f.store
                .observe(
                    photo,
                    &folder,
                    &PhotoChangeKey {
                        photo: photo_key.to_owned(),
                        sidecar: sidecar_key,
                    },
                    None,
                )
                .unwrap();
        }
        let sidecar_of_b = folder.join("b.jpg.xmp").unwrap();
        f.store
            .observe(
                &by_sidecar,
                &folder,
                &PhotoChangeKey {
                    photo: "rev:id2:ctag".to_owned(),
                    sidecar: Some("rev:id1:cs".to_owned()),
                },
                Some(&sidecar_of_b),
            )
            .unwrap();

        // `id1` is the key of a.jpg and the sidecar of b.jpg; `id10` and `id1x` do not match it.
        assert_eq!(
            f.store.locations_for_item("id1").unwrap(),
            [by_photo, by_sidecar]
        );
        assert!(f.store.locations_for_item("id").unwrap().is_empty());
    }

    #[test]
    fn stage_history_accumulates_over_jobs() {
        let f = fixture();
        let timing = |runs, secs| StageHistory {
            stage: "image-embedding".to_owned(),
            runs,
            total: Duration::from_secs(secs),
        };
        f.store.add_stage_history(&[timing(10, 20)]).unwrap();
        f.store.add_stage_history(&[timing(5, 10)]).unwrap();

        assert_eq!(f.store.stage_history().unwrap(), [timing(15, 30)]);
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

    fn album(f: &Fixture, name: &str) -> Location {
        local(&f.root.join(name))
    }

    #[test]
    fn relocating_a_photo_keeps_annotations_stages_and_its_vector_id() {
        let f = fixture();
        let from = album(&f, "a");
        let to = album(&f, "b");
        let photo = indexed(&f, &from, "x.jpg");
        f.store
            .apply_generated(&photo, &generated("a cat", &["cat"]))
            .unwrap();
        f.store.mark_stage_done(&photo, "image-embedding").unwrap();
        let id = f.store.begin_vector(&photo).unwrap();

        let moved = to.join("renamed.jpg").unwrap();
        let relocated = f.store.relocate(&photo, &moved).unwrap();

        assert_eq!(relocated, ::std::slice::from_ref(&moved));
        assert!(f.store.record(&photo).unwrap().is_none());
        let record = f.store.record(&moved).unwrap().expect("re-keyed");
        assert_eq!(record.description.unwrap().value, "a cat");
        assert!(f.store.is_stage_done(&moved, "image-embedding").unwrap());
        assert_eq!(f.store.begin_vector(&moved).unwrap(), id, "same opaque id");
        assert!(f.store.pending_vector_deletes(10).unwrap().is_empty());
        assert_eq!(f.store.photo_folders().unwrap(), [to]);
    }

    #[test]
    fn a_new_photo_at_a_vacated_location_never_shares_the_moved_photos_vector_id() {
        let f = fixture();
        let folder = album(&f, "a");
        let old = indexed(&f, &folder, "x.jpg");
        let first = f.store.begin_vector(&old).unwrap();
        let moved = folder.join("y.jpg").unwrap();
        f.store.relocate(&old, &moved).unwrap();

        let newcomer = indexed(&f, &folder, "x.jpg");
        let second = f.store.begin_vector(&newcomer).unwrap();

        assert_ne!(first, second);
        assert_eq!(f.store.begin_vector(&moved).unwrap(), first);
    }

    #[test]
    fn relocating_a_folder_re_keys_every_photo_below_it() {
        let f = fixture();
        let trip = album(&f, "trip");
        let nested = trip.join("day1").unwrap();
        let a = indexed(&f, &trip, "a.jpg");
        let b = indexed(&f, &nested, "b.jpg");
        let id = f.store.begin_vector(&b).unwrap();
        let renamed = album(&f, "holiday");

        let relocated = f.store.relocate(&trip, &renamed).unwrap();

        assert_eq!(relocated.len(), 2);
        assert!(f.store.record(&a).unwrap().is_none());
        let new_b = renamed.join("day1").unwrap().join("b.jpg").unwrap();
        assert!(f.store.record(&new_b).unwrap().is_some());
        assert_eq!(f.store.begin_vector(&new_b).unwrap(), id);
        // The ancestors follow: removing the new folder removes both.
        assert_eq!(f.store.remove_under(&renamed).unwrap().len(), 2);
    }

    #[test]
    fn forgetting_a_photo_or_folder_removes_rows_and_queues_vectors() {
        let f = fixture();
        let folder = album(&f, "a");
        let one = indexed(&f, &folder, "one.jpg");
        let two = indexed(&f, &folder, "two.jpg");
        f.store.begin_vector(&one).unwrap();
        f.store.begin_vector(&two).unwrap();

        assert_eq!(f.store.forget(&one).unwrap(), ::std::slice::from_ref(&one));
        assert_eq!(f.store.pending_vector_deletes(10).unwrap().len(), 1);
        assert!(f.store.forget(&one).unwrap().is_empty(), "idempotent");
        assert_eq!(f.store.forget(&folder).unwrap(), [two]);
        assert_eq!(f.store.pending_vector_deletes(10).unwrap().len(), 2);
        assert_eq!(f.store.vector_count().unwrap(), 0);
    }

    #[test]
    fn orphans_are_replaced_per_folder_listed_under_a_root_and_forgotten_with_their_file() {
        let f = fixture();
        let a = album(&f, "root/a");
        let b = album(&f, "root/b");
        let root = album(&f, "root");
        let s1 = a.join("x.jpg.xmp").unwrap();
        let s2 = b.join("y.jpg.xmp").unwrap();
        f.store
            .replace_orphans(&a, std::slice::from_ref(&s1))
            .unwrap();
        f.store
            .replace_orphans(&b, std::slice::from_ref(&s2))
            .unwrap();

        let (total, page) = f.store.orphans_under(&root, 0, 10).unwrap();
        assert_eq!((total, page.len()), (2, 2));
        assert_eq!(
            f.store.orphans_under(&a, 0, 10).unwrap().1,
            ::std::slice::from_ref(&s1)
        );

        f.store.forget(&s1).unwrap();
        assert_eq!(f.store.orphans_under(&root, 0, 10).unwrap().1, [s2]);
        f.store.replace_orphans(&b, &[]).unwrap();
        assert_eq!(f.store.orphans_under(&root, 0, 10).unwrap().0, 0);
    }

    #[test]
    fn a_version_three_database_gains_the_orphan_table() {
        let dir = tempfile::tempdir().unwrap();
        {
            let store = PhotoAnnotationStore::open(dir.path()).unwrap();
            let connection = Connection::open(store.path()).unwrap();
            connection
                .execute_batch(
                    "DROP TABLE pending_face_deletes; DROP TABLE faces; DROP TABLE face_clusters; DROP TABLE generated_tags; DROP TABLE description_origins; DROP TABLE photo_places; DROP TABLE photo_times; DROP TABLE photo_interest; DROP TABLE stage_fingerprints; DROP TABLE orphan_sidecars; DROP TABLE photo_texts; DROP TABLE written_fields; PRAGMA user_version = 3;",
                )
                .unwrap();
        }
        let store = PhotoAnnotationStore::open(dir.path()).unwrap();
        assert_eq!(store.orphans_under(&local(dir.path()), 0, 1).unwrap().0, 0);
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
