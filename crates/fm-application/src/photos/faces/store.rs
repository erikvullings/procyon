//! The face tables of the photo annotation index (task 0427, schema version 7).
//!
//! Faces, clusters, names and rejections are application data: they live beside the annotations,
//! keyed by photo location, so everything that removes a photo (exclusion, vanishing, deletion by
//! Procyon, a move re-key) reaches them in the same transaction. The worker only ever holds the
//! opaque face ids and vectors; the ids of deleted faces wait in `pending_face_deletes` until the
//! worker confirmed their removal.

use std::collections::{BTreeMap, BTreeSet};

use fm_domain::Location;
use fm_metadata::{FaceRegion, RegionKind};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::{ClusterId, ClusterSummary, FaceBounds, FaceRecord, NewFace};
use crate::photos::store::{PhotoAnnotationStore, PhotoStoreError, decode_face};

/// Intersection over union above which a detected face takes the name of an XMP region.
pub const XMP_MATCH_IOU: f32 = 0.3;
/// Longest name a cluster can carry.
pub const MAX_NAME_CHARS: usize = 120;
/// Sample faces listed per cluster.
pub(crate) const SAMPLE_FACES: usize = 6;

/// Version 7: faces, clusters and the queue of face vectors the worker has to delete.
pub(in crate::photos) fn migrate_to_faces(connection: &Connection) -> Result<(), PhotoStoreError> {
    connection.execute_batch(
        "BEGIN;
         CREATE TABLE face_clusters(
           cluster_id INTEGER PRIMARY KEY AUTOINCREMENT,
           name TEXT
         );
         CREATE TABLE faces(
           face_id TEXT PRIMARY KEY,
           location TEXT NOT NULL REFERENCES photos(location) ON DELETE CASCADE,
           idx INTEGER NOT NULL,
           x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL,
           score REAL NOT NULL,
           xmp_name TEXT,
           cluster_id INTEGER REFERENCES face_clusters(cluster_id) ON DELETE SET NULL,
           rejected INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX faces_location ON faces(location);
         CREATE INDEX faces_cluster ON faces(cluster_id);
         CREATE TABLE pending_face_deletes(face_id TEXT PRIMARY KEY);
         PRAGMA user_version = 7;
         COMMIT;",
    )?;
    Ok(())
}

/// Queues the vectors of the faces of `uri` for deletion (same transaction as the photo's
/// removal). The rows themselves go by cascade.
pub(in crate::photos) fn queue_face_deletes(
    tx: &Transaction<'_>,
    uri: &str,
) -> Result<(), PhotoStoreError> {
    tx.execute(
        "INSERT OR IGNORE INTO pending_face_deletes(face_id)
         SELECT face_id FROM faces WHERE location = ?1",
        [uri],
    )?;
    Ok(())
}

/// The names the person gave to clusters that contain a face of `uri`.
pub(in crate::photos) fn labels_of_photo(
    connection: &Connection,
    uri: &str,
) -> Result<Vec<String>, PhotoStoreError> {
    let mut statement = connection.prepare(
        "SELECT DISTINCT c.name FROM faces f JOIN face_clusters c ON c.cluster_id = f.cluster_id
         WHERE f.location = ?1 AND f.rejected = 0 AND c.name IS NOT NULL ORDER BY c.name",
    )?;
    Ok(statement
        .query_map([uri], |row| row.get::<_, String>(0))?
        .collect::<Result<_, _>>()?)
}

/// Gives detected faces of `uri` the names of the XMP regions they overlap. Called inside the
/// transaction that imported the regions and after the faces were stored. Faces without a match
/// lose a name an earlier import gave them (the sidecar no longer names the region).
pub(in crate::photos) fn rematch_xmp_names(
    tx: &Transaction<'_>,
    uri: &str,
) -> Result<(), PhotoStoreError> {
    let faces: Vec<(String, FaceBounds)> = tx
        .prepare("SELECT face_id, x, y, w, h FROM faces WHERE location = ?1 ORDER BY idx")?
        .query_map([uri], |row| {
            Ok((
                row.get::<_, String>(0)?,
                FaceBounds {
                    x: row.get(1)?,
                    y: row.get(2)?,
                    width: row.get(3)?,
                    height: row.get(4)?,
                },
            ))
        })?
        .collect::<Result<_, _>>()?;
    if faces.is_empty() {
        return Ok(());
    }
    let values: Vec<String> = tx
        .prepare(
            "SELECT value FROM fields WHERE location = ?1 AND kind = 'face' AND source = 'xmp'
             ORDER BY position",
        )?
        .query_map([uri], |row| row.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    let regions = values
        .iter()
        .map(|value| decode_face(value))
        .collect::<Result<Vec<_>, _>>()?;
    let matches = match_xmp_regions(&faces, &regions);
    tx.execute(
        "UPDATE faces SET xmp_name = NULL WHERE location = ?1",
        [uri],
    )?;
    for (face_id, name) in matches {
        tx.execute(
            "UPDATE faces SET xmp_name = ?2 WHERE face_id = ?1",
            params![face_id, name],
        )?;
    }
    Ok(())
}

/// Pairs named XMP face regions with detected faces, best overlap first, one region per face and
/// one face per region. The result does not depend on the order of the inputs.
#[must_use]
pub fn match_xmp_regions(
    faces: &[(String, FaceBounds)],
    regions: &[FaceRegion],
) -> Vec<(String, String)> {
    let mut pairs: Vec<(f32, &str, usize, &str)> = Vec::new();
    for (index, region) in regions.iter().enumerate() {
        let Some(name) = region
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
        else {
            continue;
        };
        if region.kind != RegionKind::Face {
            continue;
        }
        let area = FaceBounds {
            x: (region.area.left()) as f32,
            y: (region.area.top()) as f32,
            width: region.area.w as f32,
            height: region.area.h as f32,
        };
        for (face_id, bounds) in faces {
            let overlap = bounds.iou(&area);
            if overlap >= XMP_MATCH_IOU {
                pairs.push((overlap, face_id, index, name));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(b.1)).then(a.2.cmp(&b.2)));
    let mut used_faces = BTreeSet::new();
    let mut used_regions = BTreeSet::new();
    let mut matched = Vec::new();
    for (_, face_id, index, name) in pairs {
        if used_faces.contains(face_id) || used_regions.contains(&index) {
            continue;
        }
        used_faces.insert(face_id);
        used_regions.insert(index);
        matched.push((face_id.to_owned(), name.to_owned()));
    }
    matched.sort();
    matched
}

fn face_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, String, FaceRecordRaw)> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        FaceRecordRaw {
            idx: row.get(2)?,
            x: row.get(3)?,
            y: row.get(4)?,
            w: row.get(5)?,
            h: row.get(6)?,
            score: row.get(7)?,
            xmp_name: row.get(8)?,
            cluster: row.get(9)?,
            rejected: row.get::<_, i64>(10)? != 0,
        },
    ))
}

struct FaceRecordRaw {
    idx: i64,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    score: f32,
    xmp_name: Option<String>,
    cluster: Option<i64>,
    rejected: bool,
}

const FACE_COLUMNS: &str =
    "face_id, location, idx, x, y, w, h, score, xmp_name, cluster_id, rejected";

fn record(face_id: String, uri: &str, raw: FaceRecordRaw) -> Result<FaceRecord, PhotoStoreError> {
    Ok(FaceRecord {
        face_id,
        location: Location::parse(uri)
            .map_err(|_| PhotoStoreError::Corrupt(format!("location {uri}")))?,
        index: usize::try_from(raw.idx).unwrap_or(0),
        bounds: FaceBounds {
            x: raw.x,
            y: raw.y,
            width: raw.w,
            height: raw.h,
        },
        score: raw.score,
        xmp_name: raw.xmp_name,
        cluster: raw.cluster.map(ClusterId),
        rejected: raw.rejected,
    })
}

fn clean_name(name: &str) -> Option<String> {
    let trimmed: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let clipped: String = trimmed.chars().take(MAX_NAME_CHARS).collect();
    (!clipped.is_empty()).then_some(clipped)
}

impl PhotoAnnotationStore {
    /// How many faces an earlier detection stored for `photo`.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn face_count(&self, photo: &Location) -> Result<usize, PhotoStoreError> {
        let count: i64 = self.connection().query_row(
            "SELECT COUNT(*) FROM faces WHERE location = ?1",
            [&photo.uri],
            |row| row.get(0),
        )?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Replaces the faces of `photo` with the detected ones, matching XMP names. The old faces
    /// are dropped (their ids are reused, so the worker overwrites the vectors); rejections and
    /// cluster membership of the old faces are lost, names belong to clusters and stay.
    ///
    /// # Errors
    ///
    /// Database failures; an unknown photo stores nothing.
    pub fn replace_faces(
        &self,
        photo: &Location,
        faces: &[NewFace],
    ) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let known: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM photos WHERE location = ?1",
                [&photo.uri],
                |row| row.get(0),
            )
            .optional()?;
        if known.is_none() {
            return Ok(());
        }
        tx.execute("DELETE FROM faces WHERE location = ?1", [&photo.uri])?;
        for (index, face) in faces.iter().enumerate() {
            tx.execute(
                "INSERT INTO faces(face_id, location, idx, x, y, w, h, score)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    face.face_id,
                    photo.uri,
                    i64::try_from(index).unwrap_or(i64::MAX),
                    face.bounds.x,
                    face.bounds.y,
                    face.bounds.width,
                    face.bounds.height,
                    face.score
                ],
            )?;
            // The id may wait in the delete queue (the folder was excluded and re-included).
            tx.execute(
                "DELETE FROM pending_face_deletes WHERE face_id = ?1",
                [&face.face_id],
            )?;
        }
        rematch_xmp_names(&tx, &photo.uri)?;
        tx.commit()?;
        Ok(())
    }

    /// The faces of a photo, in detection order.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn faces_of(&self, photo: &Location) -> Result<Vec<FaceRecord>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement = connection.prepare(&format!(
            "SELECT {FACE_COLUMNS} FROM faces WHERE location = ?1 ORDER BY idx"
        ))?;
        let rows = statement
            .query_map([&photo.uri], face_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(id, uri, raw)| record(id, &uri, raw))
            .collect()
    }

    /// The faces of a photo that sit in a cluster the person named, with that name: the only
    /// face names that are person-confirmed (task 0428). Rejected faces are left out.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn named_faces_of(
        &self,
        photo: &Location,
    ) -> Result<Vec<(FaceRecord, String)>, PhotoStoreError> {
        let named: std::collections::HashMap<String, String> = {
            let connection = self.connection();
            let mut statement = connection.prepare(
                "SELECT f.face_id, c.name FROM faces f
                 JOIN face_clusters c ON c.cluster_id = f.cluster_id
                 WHERE f.location = ?1 AND f.rejected = 0 AND c.name IS NOT NULL",
            )?;
            statement
                .query_map([&photo.uri], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?
        };
        Ok(self
            .faces_of(photo)?
            .into_iter()
            .filter_map(|face| {
                let name = named.get(&face.face_id)?.clone();
                Some((face, name))
            })
            .collect())
    }

    /// One face by its opaque id.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn face(&self, face_id: &str) -> Result<Option<FaceRecord>, PhotoStoreError> {
        let connection = self.connection();
        let row = connection
            .query_row(
                &format!("SELECT {FACE_COLUMNS} FROM faces WHERE face_id = ?1"),
                [face_id],
                face_from_row,
            )
            .optional()?;
        row.map(|(id, uri, raw)| record(id, &uri, raw)).transpose()
    }

    /// Faces by id, in the order of `ids`; unknown ids are left out.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn faces_by_id(&self, ids: &[String]) -> Result<Vec<FaceRecord>, PhotoStoreError> {
        let mut found = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(face) = self.face(id)? {
                found.push(face);
            }
        }
        Ok(found)
    }

    /// Every face that has no cluster yet and is not rejected, ordered by id (so clustering a
    /// batch does not depend on the order the photos arrived in).
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn unassigned_faces(&self, limit: usize) -> Result<Vec<FaceRecord>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement = connection.prepare(&format!(
            "SELECT {FACE_COLUMNS} FROM faces WHERE cluster_id IS NULL AND rejected = 0
             ORDER BY face_id LIMIT ?1"
        ))?;
        let rows = statement
            .query_map([i64::try_from(limit).unwrap_or(i64::MAX)], face_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(id, uri, raw)| record(id, &uri, raw))
            .collect()
    }

    /// Puts faces into clusters in one transaction. `new_clusters` are groups of unassigned
    /// faces that start a cluster each; `joins` attach faces to existing clusters. Faces that
    /// already have a cluster or are rejected are not touched (assignments the person made stay).
    /// A cluster a new group forms takes the name of its members' XMP regions only as a
    /// suggestion (see [`ClusterSummary::suggested_name`]), never as its name.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn assign_clusters(
        &self,
        new_clusters: &[Vec<String>],
        joins: &[(ClusterId, String)],
    ) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        for (cluster, face_id) in joins {
            tx.execute(
                "UPDATE faces SET cluster_id = ?1 WHERE face_id = ?2
                 AND cluster_id IS NULL AND rejected = 0
                 AND EXISTS (SELECT 1 FROM face_clusters WHERE cluster_id = ?1)",
                params![cluster.0, face_id],
            )?;
        }
        for group in new_clusters {
            tx.execute("INSERT INTO face_clusters(name) VALUES (NULL)", [])?;
            let id = tx.last_insert_rowid();
            let mut any = false;
            for face_id in group {
                any |= tx.execute(
                    "UPDATE faces SET cluster_id = ?1 WHERE face_id = ?2
                     AND cluster_id IS NULL AND rejected = 0",
                    params![id, face_id],
                )? > 0;
            }
            if !any {
                tx.execute("DELETE FROM face_clusters WHERE cluster_id = ?1", [id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Sets (or, with `None` or an empty name, clears) the name of a cluster. Names apply to all
    /// members. Returns false for an unknown cluster.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn name_cluster(
        &self,
        cluster: ClusterId,
        name: Option<&str>,
    ) -> Result<bool, PhotoStoreError> {
        let name = name.and_then(clean_name);
        Ok(self.connection().execute(
            "UPDATE face_clusters SET name = ?2 WHERE cluster_id = ?1",
            params![cluster.0, name],
        )? > 0)
    }

    /// Merges `sources` into `target`: every face moves, the target keeps its name (else takes the
    /// first named source's), the sources disappear. Returns false when `target` is unknown.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn merge_clusters(
        &self,
        target: ClusterId,
        sources: &[ClusterId],
    ) -> Result<bool, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let target_name: Option<Option<String>> = tx
            .query_row(
                "SELECT name FROM face_clusters WHERE cluster_id = ?1",
                [target.0],
                |row| row.get(0),
            )
            .optional()?;
        let Some(mut name) = target_name else {
            return Ok(false);
        };
        let mut ordered: Vec<i64> = sources
            .iter()
            .map(|source| source.0)
            .filter(|source| *source != target.0)
            .collect();
        ordered.sort_unstable();
        ordered.dedup();
        for source in ordered {
            let source_name: Option<Option<String>> = tx
                .query_row(
                    "SELECT name FROM face_clusters WHERE cluster_id = ?1",
                    [source],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(source_name) = source_name else {
                continue;
            };
            if name.is_none() {
                name = source_name;
            }
            tx.execute(
                "UPDATE faces SET cluster_id = ?1 WHERE cluster_id = ?2",
                params![target.0, source],
            )?;
            tx.execute("DELETE FROM face_clusters WHERE cluster_id = ?1", [source])?;
        }
        tx.execute(
            "UPDATE face_clusters SET name = ?2 WHERE cluster_id = ?1",
            params![target.0, name],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Moves the given faces out of `cluster` into a new, unnamed cluster. Faces that are not in
    /// `cluster` are ignored. Returns the new cluster, or `None` when nothing moved or when the
    /// move would leave `cluster` empty (that is a rename, not a split).
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn split_cluster(
        &self,
        cluster: ClusterId,
        face_ids: &[String],
    ) -> Result<Option<ClusterId>, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let members: BTreeSet<String> = tx
            .prepare("SELECT face_id FROM faces WHERE cluster_id = ?1 AND rejected = 0")?
            .query_map([cluster.0], |row| row.get::<_, String>(0))?
            .collect::<Result<_, _>>()?;
        let moving: BTreeSet<&String> =
            face_ids.iter().filter(|id| members.contains(*id)).collect();
        if moving.is_empty() || moving.len() >= members.len() {
            return Ok(None);
        }
        tx.execute("INSERT INTO face_clusters(name) VALUES (NULL)", [])?;
        let new = tx.last_insert_rowid();
        for face_id in moving {
            tx.execute(
                "UPDATE faces SET cluster_id = ?1 WHERE face_id = ?2",
                params![new, face_id],
            )?;
        }
        tx.commit()?;
        Ok(Some(ClusterId(new)))
    }

    /// Marks faces as "not a face" (or not wanted): they leave their cluster and are never
    /// clustered again. Returns how many faces changed.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn reject_faces(&self, face_ids: &[String]) -> Result<usize, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let mut changed = 0;
        for face_id in face_ids {
            changed += tx.execute(
                "UPDATE faces SET rejected = 1, cluster_id = NULL WHERE face_id = ?1 AND rejected = 0",
                [face_id],
            )?;
        }
        tx.execute(
            "DELETE FROM face_clusters WHERE cluster_id NOT IN
               (SELECT cluster_id FROM faces WHERE cluster_id IS NOT NULL)",
            [],
        )?;
        tx.commit()?;
        Ok(changed)
    }

    /// Rejects every face of a cluster and removes the cluster. Returns the faces rejected.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn reject_cluster(&self, cluster: ClusterId) -> Result<usize, PhotoStoreError> {
        let ids = self.cluster_face_ids(cluster)?;
        self.reject_faces(&ids)
    }

    /// The faces of a cluster, best detection first.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn cluster_face_ids(&self, cluster: ClusterId) -> Result<Vec<String>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT face_id FROM faces WHERE cluster_id = ?1 AND rejected = 0
             ORDER BY score DESC, face_id",
        )?;
        Ok(statement
            .query_map([cluster.0], |row| row.get::<_, String>(0))?
            .collect::<Result<_, _>>()?)
    }

    /// The cluster of a face, if it has one.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn cluster_of(&self, face_id: &str) -> Result<Option<ClusterId>, PhotoStoreError> {
        let cluster: Option<Option<i64>> = self
            .connection()
            .query_row(
                "SELECT cluster_id FROM faces WHERE face_id = ?1 AND rejected = 0",
                [face_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(cluster.flatten().map(ClusterId))
    }

    /// Clusters, largest first (ties by id), with a name suggestion and sample faces. `offset`
    /// and `limit` page the list.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn clusters(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<ClusterSummary>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT c.cluster_id, c.name, COUNT(f.face_id), COUNT(DISTINCT f.location)
             FROM face_clusters c JOIN faces f ON f.cluster_id = c.cluster_id AND f.rejected = 0
             GROUP BY c.cluster_id
             ORDER BY COUNT(f.face_id) DESC, c.cluster_id
             LIMIT ?1 OFFSET ?2",
        )?;
        let rows: Vec<(i64, Option<String>, i64, i64)> = statement
            .query_map(
                params![
                    i64::try_from(limit).unwrap_or(i64::MAX),
                    i64::try_from(offset).unwrap_or(i64::MAX)
                ],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?
            .collect::<Result<_, _>>()?;
        drop(statement);
        let mut summaries = Vec::with_capacity(rows.len());
        for (id, name, faces, photos) in rows {
            let samples: Vec<String> = connection
                .prepare(
                    "SELECT face_id FROM faces WHERE cluster_id = ?1 AND rejected = 0
                     ORDER BY score DESC, face_id LIMIT ?2",
                )?
                .query_map(params![id, SAMPLE_FACES as i64], |row| {
                    row.get::<_, String>(0)
                })?
                .collect::<Result<_, _>>()?;
            let suggested = suggest_name(&connection, id)?;
            summaries.push(ClusterSummary {
                id: ClusterId(id),
                name,
                suggested_name: suggested,
                face_count: usize::try_from(faces).unwrap_or(0),
                photo_count: usize::try_from(photos).unwrap_or(0),
                sample_face_ids: samples,
            });
        }
        Ok(summaries)
    }

    /// The clusters that carry a name; named clusters anchor new faces.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn named_clusters(&self) -> Result<BTreeSet<ClusterId>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement =
            connection.prepare("SELECT cluster_id FROM face_clusters WHERE name IS NOT NULL")?;
        Ok(statement
            .query_map([], |row| row.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(ClusterId)
            .collect())
    }

    /// Number of clusters with at least one face.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn cluster_count(&self) -> Result<usize, PhotoStoreError> {
        let count: i64 = self.connection().query_row(
            "SELECT COUNT(DISTINCT cluster_id) FROM faces WHERE cluster_id IS NOT NULL AND rejected = 0",
            [],
            |row| row.get(0),
        )?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Photos that show `name`, by cluster label or XMP region name, matched word by word against
    /// `query` ("photos with anna" finds "Anna"). Best (most faces of that person) first, then by
    /// location. The caller filters by consent.
    ///
    /// # Errors
    ///
    /// Database failures or a corrupt stored location.
    pub fn photos_of_people_in(&self, query: &str) -> Result<Vec<Location>, PhotoStoreError> {
        let words: BTreeSet<String> = query
            .split_whitespace()
            .map(|word| word.to_lowercase())
            .collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let connection = self.connection();
        let mut statement = connection.prepare(
            "SELECT f.location, COALESCE(c.name, f.xmp_name) AS person, COUNT(*)
             FROM faces f LEFT JOIN face_clusters c ON c.cluster_id = f.cluster_id
             WHERE f.rejected = 0 AND COALESCE(c.name, f.xmp_name) IS NOT NULL
             GROUP BY f.location, person",
        )?;
        let rows: Vec<(String, String, i64)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<Result<_, _>>()?;
        let mut by_location: BTreeMap<String, i64> = BTreeMap::new();
        for (uri, person, count) in rows {
            let name_words: Vec<String> = person
                .split_whitespace()
                .map(|w| w.to_lowercase())
                .collect();
            if !name_words.is_empty() && name_words.iter().all(|word| words.contains(word)) {
                *by_location.entry(uri).or_default() += count;
            }
        }
        let mut ordered: Vec<(String, i64)> = by_location.into_iter().collect();
        ordered.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        ordered
            .into_iter()
            .map(|(uri, _)| {
                Location::parse(&uri)
                    .map_err(|_| PhotoStoreError::Corrupt(format!("location {uri}")))
            })
            .collect()
    }

    /// Up to `limit` face ids the worker still has to delete.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn pending_face_deletes(&self, limit: usize) -> Result<Vec<String>, PhotoStoreError> {
        let connection = self.connection();
        let mut statement = connection
            .prepare("SELECT face_id FROM pending_face_deletes ORDER BY face_id LIMIT ?1")?;
        Ok(statement
            .query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<_, _>>()?)
    }

    /// Forgets face deletions the worker confirmed.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn clear_pending_face_deletes(&self, ids: &[String]) -> Result<(), PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        for id in ids {
            tx.execute("DELETE FROM pending_face_deletes WHERE face_id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Drops every face row and cluster and queues all their vectors for deletion (removing the
    /// faces component). Names go with the clusters.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn erase_all_faces(&self) -> Result<usize, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO pending_face_deletes(face_id) SELECT face_id FROM faces",
            [],
        )?;
        let count = tx.execute("DELETE FROM faces", [])?;
        tx.execute("DELETE FROM face_clusters", [])?;
        // A removed component also forgets that photos were face-scanned, so enabling it again
        // processes them once more.
        tx.execute("DELETE FROM stages WHERE stage = ?1", [super::FACE_STAGE])?;
        tx.commit()?;
        Ok(count)
    }

    /// Whether any face vector deletion is queued or any face is stored.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn has_face_data(&self) -> Result<bool, PhotoStoreError> {
        let connection = self.connection();
        let any: i64 = connection.query_row(
            "SELECT (SELECT COUNT(*) FROM faces) + (SELECT COUNT(*) FROM face_clusters)
                    + (SELECT COUNT(*) FROM pending_face_deletes)",
            [],
            |row| row.get(0),
        )?;
        Ok(any > 0)
    }
}

/// The most common XMP name among a cluster's members (ties alphabetical).
fn suggest_name(connection: &Connection, cluster: i64) -> Result<Option<String>, PhotoStoreError> {
    let suggestion: Option<String> = connection
        .query_row(
            "SELECT xmp_name FROM faces
             WHERE cluster_id = ?1 AND rejected = 0 AND xmp_name IS NOT NULL
             GROUP BY xmp_name ORDER BY COUNT(*) DESC, xmp_name LIMIT 1",
            [cluster],
            |row| row.get(0),
        )
        .optional()?;
    Ok(suggestion)
}
