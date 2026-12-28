//! GeoPackage vector layers (OGC 12-128), read with the same hardened read-only SQLite connection
//! as the database viewer. Table and column names come from the file and are always quoted.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fm_geo::{
    Crs, FeatureSet, GeoFormat, GeoIssue, GeoMessage, charge_property, codes, gpkg_geometry,
    property_budget,
};
use fm_transport_dto::GeoLayerDto;
use fm_vfs::{EntryRef, FileSystemProvider, ProviderCapabilities};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

use super::{GisRequest, GisSource, LayerChoice, damaged};
use crate::error::ApplicationError;
use crate::media::sqlite_view::{
    install_authorizer, local_database, open_read_only, quote_identifier, wal_warning,
};

const MAX_LAYERS: usize = 256;
/// Counting stops here, so a huge layer cannot hold up the viewer.
const MAX_COUNTED: u64 = 10_000_000;
const DEADLINE: Duration = Duration::from_secs(20);
const MAX_TEXT_CHARS: usize = 8_192;

struct Layer {
    table: String,
    geometry_column: String,
    organization: String,
    code: i64,
    definition: String,
}

pub(super) async fn load(
    provider: &Arc<dyn FileSystemProvider>,
    entry: &EntryRef,
    request: GisRequest,
    cancellation: CancellationToken,
) -> Result<Result<GisSource, GeoMessage>, ApplicationError> {
    let size = provider.file_size(entry, cancellation.clone()).await?;
    let random_access = provider
        .capabilities_for(&entry.location)?
        .contains(ProviderCapabilities::RANDOM_ACCESS);
    let (path, temp) =
        match local_database(provider, entry, size, random_access, cancellation.clone()).await {
            Ok(database) => database,
            Err(ApplicationError::Rejected(rejection)) => {
                return Ok(Err(damaged(rejection.message)));
            }
            Err(error) => return Err(error),
        };
    tokio::task::spawn_blocking(move || {
        let wal = wal_warning(&path, temp.is_some());
        let mut result = read(&path, &request, &cancellation);
        if let (Ok(source), Some(warning)) = (&mut result, wal) {
            source.document.warnings.push(GeoIssue::new(
                "",
                GeoMessage::new(codes::GIS_WAL_NOT_SHOWN, warning.text),
            ));
        }
        drop(temp);
        result
    })
    .await
    .map_err(|_| ApplicationError::Internal)
}

fn read(
    path: &Path,
    request: &GisRequest,
    cancellation: &CancellationToken,
) -> Result<GisSource, GeoMessage> {
    let mut connection = open_read_only(path).map_err(damaged)?;
    install_authorizer(&mut connection).map_err(damaged)?;
    let deadline = Instant::now() + DEADLINE;
    let cancelled = cancellation.clone();
    connection
        .progress_handler(
            2_000,
            Some(move || cancelled.is_cancelled() || Instant::now() >= deadline),
        )
        .map_err(damaged)?;

    let (layers, cut) = read_layers(&connection).map_err(damaged)?;
    if layers.is_empty() {
        return Err(GeoMessage::new(
            codes::GIS_NO_LAYERS,
            "no vector layers were found in this file",
        ));
    }
    let chosen: Vec<&Layer> = match &request.layer {
        LayerChoice::First => vec![&layers[0]],
        LayerChoice::All => layers.iter().collect(),
        LayerChoice::Named(name) => vec![
            layers
                .iter()
                .find(|layer| &layer.table == name)
                .ok_or_else(|| {
                    GeoMessage::new(
                        codes::GIS_UNKNOWN_LAYER,
                        format!("there is no layer '{name}'"),
                    )
                    .with("name", name)
                })?,
        ],
    };
    let summaries: Vec<GeoLayerDto> = layers
        .iter()
        .map(|layer| GeoLayerDto {
            name: layer.table.clone(),
            feature_count: count(&connection, &layer.table),
        })
        .collect();

    let mut documents = Vec::with_capacity(chosen.len());
    let mut limits = request.limits;
    let mut budget = property_budget(limits);
    for layer in &chosen {
        let crs = layer_crs(layer);
        let mut set = FeatureSet::new(limits, crs.as_ref().ok());
        if let Err(name) = &crs {
            set.warn(
                GeoMessage::new(
                    codes::GIS_UNKNOWN_SYSTEM,
                    format!("unknown coordinate system '{name}'; coordinates are shown as stored"),
                )
                .with("name", name),
            );
        }
        read_features(&connection, layer, &mut set, &mut budget)?;
        let total = summaries
            .iter()
            .find(|summary| summary.name == layer.table)
            .and_then(|summary| summary.feature_count)
            .and_then(|count| usize::try_from(count).ok());
        limits.max_positions = set.remaining_positions();
        let document = set.finish(GeoFormat::GeoPackage, total);
        limits.max_features -= document.features.len().min(limits.max_features);
        documents.push(document);
    }
    let mut documents = documents.into_iter();
    let mut merged = documents.next().ok_or_else(|| damaged("no layer"))?;
    for document in documents {
        merged.append(document);
    }
    merged.truncated |= cut;
    Ok(GisSource {
        document: merged,
        layer: (chosen.len() == 1).then(|| chosen[0].table.clone()),
        layers: summaries,
        viewport_query: false,
    })
}

fn text(value: ValueRef<'_>) -> Option<String> {
    match value {
        ValueRef::Text(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

/// The first [`MAX_LAYERS`] vector layers, and whether there are more.
fn read_layers(connection: &Connection) -> rusqlite::Result<(Vec<Layer>, bool)> {
    let mut statement = connection.prepare(
        "SELECT c.table_name, g.column_name, s.organization, s.organization_coordsys_id, \
                s.definition \
         FROM gpkg_contents c \
         JOIN gpkg_geometry_columns g ON g.table_name = c.table_name \
         LEFT JOIN gpkg_spatial_ref_sys s ON s.srs_id = g.srs_id \
         WHERE c.data_type = 'features' \
         ORDER BY c.table_name COLLATE NOCASE",
    )?;
    let mut rows = statement.query([])?;
    let mut layers: Vec<Layer> = Vec::new();
    while let Some(row) = rows.next()? {
        let (Some(table), Some(geometry_column)) = (text(row.get_ref(0)?), text(row.get_ref(1)?))
        else {
            continue;
        };
        if layers.iter().any(|layer| layer.table == table) {
            continue;
        }
        if layers.len() == MAX_LAYERS {
            return Ok((layers, true));
        }
        layers.push(Layer {
            table,
            geometry_column,
            organization: text(row.get_ref(2)?).unwrap_or_default(),
            code: match row.get_ref(3)? {
                ValueRef::Integer(code) => code,
                _ => 0,
            },
            definition: text(row.get_ref(4)?).unwrap_or_default(),
        });
    }
    Ok((layers, false))
}

/// The layer's coordinate system, or the name of one that cannot be used.
fn layer_crs(layer: &Layer) -> Result<Crs, String> {
    let name = format!("{}:{}", layer.organization, layer.code);
    if layer.organization.eq_ignore_ascii_case("epsg")
        && let Ok(crs) = Crs::parse(&format!("EPSG:{}", layer.code))
    {
        return Ok(crs);
    }
    Crs::from_wkt(&layer.definition).map_err(|_| name)
}

fn count(connection: &Connection, table: &str) -> Option<u64> {
    connection
        .query_row(
            &format!(
                "SELECT count(*) FROM (SELECT 1 FROM {} LIMIT {MAX_COUNTED})",
                quote_identifier(table)
            ),
            [],
            |row| row.get::<_, i64>(0),
        )
        .ok()
        .and_then(|count| u64::try_from(count).ok())
}

fn property(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => number.into(),
        ValueRef::Real(number) => number.into(),
        ValueRef::Text(bytes) => {
            let text = String::from_utf8_lossy(bytes);
            Value::String(text.chars().take(MAX_TEXT_CHARS).collect())
        }
        ValueRef::Blob(bytes) => Value::String(format!("<{} bytes>", bytes.len())),
    }
}

fn read_features(
    connection: &Connection,
    layer: &Layer,
    set: &mut FeatureSet<'_>,
    budget: &mut usize,
) -> Result<(), GeoMessage> {
    let mut statement = connection
        .prepare(&format!("SELECT * FROM {}", quote_identifier(&layer.table)))
        .map_err(damaged)?;
    let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let geometry_at = names
        .iter()
        .position(|name| name.eq_ignore_ascii_case(&layer.geometry_column))
        .ok_or_else(|| damaged("the geometry column is missing"))?;
    let mut rows = statement.query([]).map_err(damaged)?;
    let mut read = 0_usize;
    loop {
        let row = match rows.next() {
            Ok(Some(row)) => row,
            Ok(None) => break,
            // A time limit or damage part-way through keeps what was read.
            Err(_) if read > 0 => {
                set.mark_full();
                break;
            }
            Err(error) => return Err(damaged(error)),
        };
        read += 1;
        let mut positions = set.remaining_positions();
        let geometry = match row.get_ref(geometry_at).map_err(damaged)? {
            ValueRef::Blob(blob) => match gpkg_geometry(blob, &mut positions) {
                Ok(geometry) => geometry,
                Err(fm_geo::WkbError::TooManyPositions) => {
                    set.mark_full();
                    break;
                }
                Err(_) => {
                    set.skip_geometry();
                    None
                }
            },
            _ => None,
        };
        let mut properties = Map::new();
        for (index, name) in names.iter().enumerate() {
            if index != geometry_at {
                let value = row.get_ref(index).map_err(damaged)?;
                let value = property(value);
                charge_property(budget, name, &value);
                properties.insert(name.clone(), value);
            }
        }
        if !set.push(geometry, properties) || *budget == 0 {
            set.mark_full();
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_geo::Limits;

    /// `layers` point tables in WGS 84, one point each.
    fn geopackage(path: &Path, layers: usize) {
        let db = Connection::open(path).expect("fixture");
        db.execute_batch(
            "BEGIN;
             CREATE TABLE gpkg_spatial_ref_sys (srs_id INTEGER, organization TEXT,
                 organization_coordsys_id INTEGER, definition TEXT);
             INSERT INTO gpkg_spatial_ref_sys VALUES (4326, 'EPSG', 4326, '');
             CREATE TABLE gpkg_contents (table_name TEXT, data_type TEXT);
             CREATE TABLE gpkg_geometry_columns (table_name TEXT, column_name TEXT, srs_id INTEGER);",
        )
        .expect("fixture");
        // A point blob without envelope.
        let mut blob = vec![b'G', b'P', 0, 1];
        blob.extend(4326_i32.to_le_bytes());
        blob.extend([1, 1, 0, 0, 0]);
        blob.extend(5.0_f64.to_le_bytes());
        blob.extend(52.0_f64.to_le_bytes());
        for n in 0..layers {
            let table = format!("layer{n:03}");
            db.execute_batch(&format!(
                "INSERT INTO gpkg_contents VALUES ('{table}', 'features');
                 INSERT INTO gpkg_geometry_columns VALUES ('{table}', 'geom', 4326);
                 CREATE TABLE {table} (geom BLOB);"
            ))
            .expect("fixture");
            db.execute(&format!("INSERT INTO {table} VALUES (?1)"), [&blob])
                .expect("fixture");
        }
        db.execute_batch("COMMIT").expect("fixture");
    }

    fn all(path: &Path, limits: Limits) -> GisSource {
        let request = GisRequest {
            layer: LayerChoice::All,
            limits,
            bounds: None,
        };
        read(path, &request, &CancellationToken::new()).expect("read")
    }

    #[test]
    fn layers_share_the_position_limit() {
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("a.gpkg");
        geopackage(&path, 3);
        let limits = Limits {
            max_positions: 2,
            ..Limits::default()
        };
        let document = all(&path, limits).document;
        assert_eq!((document.features.len(), document.truncated), (2, true));
    }

    #[test]
    fn layers_beyond_the_cap_mark_the_document_truncated() {
        for (layers, cut) in [(MAX_LAYERS, false), (MAX_LAYERS + 1, true)] {
            let root = tempfile::tempdir().expect("root");
            let path = root.path().join("a.gpkg");
            geopackage(&path, layers);
            let source = all(&path, Limits::default());
            assert_eq!(source.layers.len(), MAX_LAYERS);
            assert_eq!(source.document.truncated, cut, "{layers}");
        }
    }
}
