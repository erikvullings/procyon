//! GeoPackage vector layers (OGC 12-128), read with the same hardened read-only SQLite connection
//! as the database viewer. Table and column names come from the file and are always quoted.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fm_geo::{Crs, FeatureSet, GeoFormat, GeoMessage, codes, gpkg_geometry};
use fm_transport_dto::GeoLayerDto;
use fm_vfs::{EntryRef, FileSystemProvider, ProviderCapabilities};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

use super::{GisRequest, GisSource, LayerChoice, damaged};
use crate::error::ApplicationError;
use crate::media::sqlite_view::{
    install_authorizer, local_database, open_read_only, quote_identifier,
};

const MAX_LAYERS: usize = 256;
/// Counting stops here, so a huge layer cannot hold up the viewer.
const MAX_COUNTED: u64 = 10_000_000;
const DEADLINE: Duration = Duration::from_secs(20);
const MAX_TEXT_CHARS: usize = 8_192;
/// Bytes of attribute text kept over all features.
const MAX_PROPERTY_BYTES: usize = 64 * 1024 * 1024;

struct Layer {
    table: String,
    geometry_column: String,
    organization: String,
    code: i64,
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
        let result = read(&path, &request, &cancellation);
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

    let layers = read_layers(&connection).map_err(damaged)?;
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
    let mut property_budget = MAX_PROPERTY_BYTES;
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
        read_features(&connection, layer, &mut set, &mut property_budget)?;
        let total = summaries
            .iter()
            .find(|summary| summary.name == layer.table)
            .and_then(|summary| summary.feature_count)
            .and_then(|count| usize::try_from(count).ok());
        let document = set.finish(GeoFormat::GeoPackage, total);
        limits.max_features -= document.features.len().min(limits.max_features);
        documents.push(document);
    }
    let mut documents = documents.into_iter();
    let mut merged = documents.next().ok_or_else(|| damaged("no layer"))?;
    for document in documents {
        merged.total_features += document.total_features;
        merged.truncated |= document.truncated;
        merged.features.extend(document.features);
        merged.warnings.extend(document.warnings);
        merged.bounds = match (merged.bounds, document.bounds) {
            (Some(a), Some(b)) => Some([
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]),
            (a, b) => a.or(b),
        };
    }
    Ok(GisSource {
        document: merged,
        layer: (chosen.len() == 1).then(|| chosen[0].table.clone()),
        layers: summaries,
    })
}

fn text(value: ValueRef<'_>) -> Option<String> {
    match value {
        ValueRef::Text(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

fn read_layers(connection: &Connection) -> rusqlite::Result<Vec<Layer>> {
    let mut statement = connection.prepare(
        "SELECT c.table_name, g.column_name, s.organization, s.organization_coordsys_id \
         FROM gpkg_contents c \
         JOIN gpkg_geometry_columns g ON g.table_name = c.table_name \
         LEFT JOIN gpkg_spatial_ref_sys s ON s.srs_id = g.srs_id \
         WHERE c.data_type = 'features' \
         ORDER BY c.table_name COLLATE NOCASE LIMIT ?1",
    )?;
    let mut rows = statement.query([MAX_LAYERS as i64])?;
    let mut layers: Vec<Layer> = Vec::new();
    while let Some(row) = rows.next()? {
        let (Some(table), Some(geometry_column)) = (text(row.get_ref(0)?), text(row.get_ref(1)?))
        else {
            continue;
        };
        if layers.iter().any(|layer| layer.table == table) {
            continue;
        }
        layers.push(Layer {
            table,
            geometry_column,
            organization: text(row.get_ref(2)?).unwrap_or_default(),
            code: match row.get_ref(3)? {
                ValueRef::Integer(code) => code,
                _ => 0,
            },
        });
    }
    Ok(layers)
}

/// The layer's coordinate system, or the name of one that cannot be used.
fn layer_crs(layer: &Layer) -> Result<Crs, String> {
    let name = format!("{}:{}", layer.organization, layer.code);
    if layer.organization.eq_ignore_ascii_case("epsg") {
        return Crs::parse(&format!("EPSG:{}", layer.code)).map_err(|_| name);
    }
    Err(name)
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

fn property(value: ValueRef<'_>, budget: &mut usize) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => number.into(),
        ValueRef::Real(number) => number.into(),
        ValueRef::Text(bytes) => {
            let text = String::from_utf8_lossy(bytes);
            let text: String = text.chars().take(MAX_TEXT_CHARS).collect();
            *budget = budget.saturating_sub(text.len());
            Value::String(text)
        }
        ValueRef::Blob(bytes) => Value::String(format!("<{} bytes>", bytes.len())),
    }
}

fn read_features(
    connection: &Connection,
    layer: &Layer,
    set: &mut FeatureSet<'_>,
    property_budget: &mut usize,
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
        let mut budget = set.remaining_positions();
        let geometry = match row.get_ref(geometry_at).map_err(damaged)? {
            ValueRef::Blob(blob) => match gpkg_geometry(blob, &mut budget) {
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
                properties.insert(name.clone(), property(value, property_budget));
            }
        }
        if !set.push(geometry, properties) || *property_budget == 0 {
            set.mark_full();
            break;
        }
    }
    Ok(())
}
