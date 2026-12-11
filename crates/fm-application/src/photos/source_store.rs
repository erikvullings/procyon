//! Storage and queries of photo source classifications (task 0431): `photo_sources` (verdict,
//! evidence, rule-table version, size) and `photo_mine` (the person's "this is mine" marks).
//!
//! Both tables hang off `photos` (`ON DELETE CASCADE`), so a photo deleted through Procyon
//! (`forget`) or excluded takes them along, and [`PhotoAnnotationStore::relocate`] re-keys them
//! with the photo. A mark lives in its own table, so re-classifying a photo (a new rule table, a
//! changed file) never drops it.

use std::collections::HashMap;

use fm_domain::Location;
use fm_metadata::PhotoSource;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};

use super::job::PhotoConsent;
use super::source::{SourceEvidence, SourceVerdict};
use super::store::{PhotoAnnotationStore, PhotoStoreError};

/// The stage id of the source classification.
pub const SOURCE_STAGE: &str = "photo-source";

/// Which photos a source query returns.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SourceFilter {
    /// Only these sources; empty means every source.
    pub sources: Vec<PhotoSource>,
    /// Only photos in this folder.
    pub folder: Option<Location>,
    /// With a folder: include its subfolders.
    pub recursive: bool,
    /// Only photos at or after this time (milliseconds since the epoch).
    pub from_ms: Option<i64>,
    /// Only photos before this time (milliseconds since the epoch).
    pub to_ms: Option<i64>,
    /// Include photos the person marked as "mine" for their source (excluded by default).
    pub include_mine: bool,
}

/// A classified photo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourcedPhoto {
    /// The photo.
    pub location: Location,
    /// Its source.
    pub source: PhotoSource,
    /// The rules that decided it.
    pub evidence: Vec<SourceEvidence>,
    /// The rule-table version that decided it.
    pub rule_version: u32,
    /// Size in bytes, when the listing had one.
    pub size_bytes: Option<u64>,
    /// When the photo was taken or last modified (milliseconds since the epoch).
    pub time_ms: Option<i64>,
    /// The person marked it as "mine" for this very source.
    pub mine: bool,
}

/// One page of a source query, with totals over everything that matched.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SourcePage {
    /// The page, newest first.
    pub photos: Vec<SourcedPhoto>,
    /// Photos that matched in all.
    pub total_count: u64,
    /// Their size in bytes (photos without a known size count as 0).
    pub total_size_bytes: u64,
}

/// Version 9: classifications and "mine" marks (task 0431).
pub(super) fn migrate_to_sources(connection: &Connection) -> Result<(), PhotoStoreError> {
    connection.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS photo_sources(
           location TEXT PRIMARY KEY REFERENCES photos(location) ON DELETE CASCADE,
           source TEXT NOT NULL,
           evidence TEXT NOT NULL,
           rule_version INTEGER NOT NULL,
           size_bytes INTEGER,
           classified_ms INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS photo_sources_by_source ON photo_sources(source);
         CREATE TABLE IF NOT EXISTS photo_mine(
           location TEXT PRIMARY KEY REFERENCES photos(location) ON DELETE CASCADE,
           source TEXT NOT NULL,
           marked_ms INTEGER NOT NULL
         );
         PRAGMA user_version = 9;
         COMMIT;",
    )?;
    Ok(())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

const SELECT_COLUMNS: &str = "SELECT s.location, p.folder, s.source, s.evidence, s.rule_version, \
     s.size_bytes, t.at_ms, m.source \
     FROM photo_sources s \
     JOIN photos p ON p.location = s.location \
     LEFT JOIN photo_times t ON t.location = s.location \
     LEFT JOIN photo_mine m ON m.location = s.location";

struct RawRow {
    location: String,
    folder: String,
    source: String,
    evidence: String,
    rule_version: i64,
    size_bytes: Option<i64>,
    time_ms: Option<i64>,
    mine_source: Option<String>,
}

fn raw_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawRow> {
    Ok(RawRow {
        location: row.get(0)?,
        folder: row.get(1)?,
        source: row.get(2)?,
        evidence: row.get(3)?,
        rule_version: row.get(4)?,
        size_bytes: row.get(5)?,
        time_ms: row.get(6)?,
        mine_source: row.get(7)?,
    })
}

fn into_photo(raw: RawRow) -> Result<SourcedPhoto, PhotoStoreError> {
    let corrupt = |what: &str| PhotoStoreError::Corrupt(format!("photo source {what}"));
    let source = PhotoSource::parse(&raw.source).ok_or_else(|| corrupt("name"))?;
    Ok(SourcedPhoto {
        location: Location::parse(&raw.location).map_err(|_| corrupt("location"))?,
        source,
        evidence: serde_json::from_str(&raw.evidence).map_err(|_| corrupt("evidence"))?,
        rule_version: u32::try_from(raw.rule_version).unwrap_or(0),
        size_bytes: raw.size_bytes.and_then(|size| u64::try_from(size).ok()),
        time_ms: raw.time_ms,
        mine: raw.mine_source.as_deref() == Some(source.as_str()),
    })
}

impl PhotoAnnotationStore {
    /// Stores where a photo came from. Photos not in the index are ignored.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn set_source(
        &self,
        photo: &Location,
        verdict: &SourceVerdict,
    ) -> Result<(), PhotoStoreError> {
        let evidence = serde_json::to_string(&verdict.evidence)
            .map_err(|error| PhotoStoreError::Corrupt(error.to_string()))?;
        self.connection().execute(
            "INSERT INTO photo_sources(location, source, evidence, rule_version, size_bytes, classified_ms)
             SELECT location, ?2, ?3, ?4, ?5, ?6 FROM photos WHERE location = ?1
             ON CONFLICT(location) DO UPDATE SET source = excluded.source,
               evidence = excluded.evidence, rule_version = excluded.rule_version,
               size_bytes = excluded.size_bytes, classified_ms = excluded.classified_ms",
            params![
                photo.uri,
                verdict.source.as_str(),
                evidence,
                verdict.rule_version,
                verdict.size_bytes.and_then(|size| i64::try_from(size).ok()),
                now_ms(),
            ],
        )?;
        Ok(())
    }

    /// What the index holds about the source of one photo.
    ///
    /// # Errors
    ///
    /// Database failures or a corrupt stored value.
    pub fn source_of(&self, photo: &Location) -> Result<Option<SourcedPhoto>, PhotoStoreError> {
        let raw = self
            .connection()
            .query_row(
                &format!("{SELECT_COLUMNS} WHERE s.location = ?1"),
                [&photo.uri],
                raw_row,
            )
            .optional()?;
        raw.map(into_photo).transpose()
    }

    /// Marks photos as "this is mine": each is excluded from the source it is classified as now,
    /// from then on (through re-classification, moves and renames). Photos without a
    /// classification are ignored. Returns how many were marked.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn mark_mine(&self, photos: &[Location]) -> Result<usize, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let now = now_ms();
        let mut marked = 0;
        for photo in photos {
            marked += tx.execute(
                "INSERT INTO photo_mine(location, source, marked_ms)
                 SELECT location, source, ?2 FROM photo_sources WHERE location = ?1
                 ON CONFLICT(location) DO UPDATE SET source = excluded.source,
                   marked_ms = excluded.marked_ms",
                params![photo.uri, now],
            )?;
        }
        tx.commit()?;
        Ok(marked)
    }

    /// Takes the "this is mine" mark off photos. Returns how many had one.
    ///
    /// # Errors
    ///
    /// Database failures.
    pub fn unmark_mine(&self, photos: &[Location]) -> Result<usize, PhotoStoreError> {
        let mut connection = self.connection();
        let tx = connection.transaction()?;
        let mut removed = 0;
        for photo in photos {
            removed += tx.execute("DELETE FROM photo_mine WHERE location = ?1", [&photo.uri])?;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// The photos matching `filter`, newest first, `limit` of them from `offset`, with the count
    /// and total size of everything that matched. Photos of folders `consent` does not allow
    /// (now) are left out of the page and of the totals.
    ///
    /// # Errors
    ///
    /// Database failures or a corrupt stored value.
    pub fn query_sources(
        &self,
        filter: &SourceFilter,
        consent: &dyn PhotoConsent,
        offset: u64,
        limit: u64,
    ) -> Result<SourcePage, PhotoStoreError> {
        let mut sql = SELECT_COLUMNS.to_owned();
        let mut values: Vec<Value> = Vec::new();
        let mut conditions: Vec<String> = Vec::new();
        if let Some(folder) = &filter.folder {
            if filter.recursive {
                sql = sql.replace(
                    "LEFT JOIN photo_times",
                    "JOIN ancestors a ON a.location = s.location AND a.ancestor = ? \
                     LEFT JOIN photo_times",
                );
                // The join placeholder comes first in the statement.
                values.insert(0, Value::Text(folder.uri.clone()));
            } else {
                conditions.push("p.folder = ?".to_owned());
                values.push(Value::Text(folder.uri.clone()));
            }
        }
        if !filter.sources.is_empty() {
            let marks = vec!["?"; filter.sources.len()].join(", ");
            conditions.push(format!("s.source IN ({marks})"));
            values.extend(
                filter
                    .sources
                    .iter()
                    .map(|source| Value::Text(source.as_str().to_owned())),
            );
        }
        if let Some(from) = filter.from_ms {
            conditions.push("COALESCE(t.at_ms, 0) >= ?".to_owned());
            values.push(Value::Integer(from));
        }
        if let Some(to) = filter.to_ms {
            conditions.push("COALESCE(t.at_ms, 0) < ?".to_owned());
            values.push(Value::Integer(to));
        }
        if !filter.include_mine {
            conditions.push("(m.source IS NULL OR m.source <> s.source)".to_owned());
        }
        if !conditions.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&conditions.join(" AND "));
        }
        sql.push_str(" ORDER BY COALESCE(t.at_ms, 0) DESC, s.location ASC");

        let connection = self.connection();
        let mut statement = connection.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(values), raw_row)?;
        let mut allowed: HashMap<String, bool> = HashMap::new();
        let mut page = SourcePage::default();
        let mut index: u64 = 0;
        for row in rows {
            let raw = row?;
            let folder_allowed = *allowed.entry(raw.folder.clone()).or_insert_with(|| {
                Location::parse(&raw.folder).is_ok_and(|folder| consent.allows(&folder))
            });
            if !folder_allowed {
                continue;
            }
            page.total_count += 1;
            page.total_size_bytes += raw
                .size_bytes
                .and_then(|size| u64::try_from(size).ok())
                .unwrap_or(0);
            if index >= offset && index - offset < limit {
                page.photos.push(into_photo(raw)?);
            }
            index += 1;
        }
        Ok(page)
    }
}
