//! FlatGeobuf, read through `Read + Seek` so that large files are never loaded as a whole.
//!
//! The message schema comes from the `flatgeobuf` crate. The packed Hilbert R-tree is searched
//! and the records are decoded here, so that every size in the file is checked against the file
//! before it is used and a damaged index cannot cause unbounded work.

use std::io::{Read, Seek, SeekFrom};

use flatbuffers::VerifierOptions;
use flatgeobuf::{
    ColumnType, Geometry, GeometryType, Header, size_prefixed_root_as_feature_with_opts,
    size_prefixed_root_as_header_with_opts,
};
use serde_json::{Map, Number, Value, json};

use crate::crs::Crs;
use crate::feature_set::{FeatureSet, charge_property, property_budget};
use crate::message::{GeoMessage, codes};
use crate::model::{Bounds, GeoDocument, GeoFormat, Limits};

/// `fgb`, major version 3, `fgb`; the eighth byte is the patch version.
const MAGIC: &[u8; 7] = b"fgb\x03fgb";
const MAX_HEADER_BYTES: usize = 10 * 1024 * 1024;
const MAX_FEATURE_BYTES: usize = 16 * 1024 * 1024;
const MAX_COLUMNS: usize = 1_024;
const MAX_DEPTH: usize = 8;
const MAX_TEXT_CHARS: usize = 8_192;
const NODE_BYTES: u64 = 40;

/// A read FlatGeobuf file.
#[derive(Debug)]
pub struct FgbDocument {
    /// The features, all of them or those in the requested bounds.
    pub document: GeoDocument,
    /// The file holds more than is shown and has an index, so reading again with the bounds of
    /// the view shows other features.
    pub viewport_query: bool,
}

fn damaged(detail: impl std::fmt::Display) -> GeoMessage {
    let detail = detail.to_string();
    GeoMessage::new(
        codes::GIS_DAMAGED,
        format!("the file is damaged or not readable: {detail}"),
    )
    .with("detail", detail)
}

struct Source<R> {
    reader: R,
    length: u64,
}

impl<R: Read + Seek> Source<R> {
    fn read_at(&mut self, offset: u64, length: usize) -> Result<Vec<u8>, GeoMessage> {
        if offset
            .checked_add(length as u64)
            .is_none_or(|end| end > self.length)
        {
            return Err(damaged("a section lies beyond the end of the file"));
        }
        self.reader.seek(SeekFrom::Start(offset)).map_err(damaged)?;
        let mut bytes = vec![0; length];
        self.reader.read_exact(&mut bytes).map_err(damaged)?;
        Ok(bytes)
    }

    /// A length-prefixed message at `offset`, including its prefix.
    fn message(&mut self, offset: u64, cap: usize) -> Result<Vec<u8>, GeoMessage> {
        let prefix = self.read_at(offset, 4)?;
        let size = u32::from_le_bytes([prefix[0], prefix[1], prefix[2], prefix[3]]) as usize;
        if size == 0 || size > cap {
            return Err(damaged("a record has an impossible size"));
        }
        self.read_at(offset, size + 4)
    }
}

fn verifier() -> VerifierOptions {
    VerifierOptions {
        max_depth: 32,
        max_tables: 100_000,
        ..VerifierOptions::default()
    }
}

/// Node positions of the packed R-tree: leaves are level 0 and stored last.
struct Tree {
    node_size: u64,
    /// First and one past the last node of every level.
    levels: Vec<(u64, u64)>,
    nodes: u64,
}

impl Tree {
    /// `None` when the tree of this many items cannot fit in a file of `length` bytes.
    fn new(items: u64, node_size: u16, length: u64) -> Option<Self> {
        let node_size = u64::from(node_size.max(2));
        if items == 0 || items > length / NODE_BYTES {
            return None;
        }
        let mut counts = vec![items];
        let mut count = items;
        loop {
            count = count.div_ceil(node_size);
            counts.push(count);
            if count == 1 {
                break;
            }
        }
        let nodes: u64 = counts.iter().sum();
        if nodes > length / NODE_BYTES {
            return None;
        }
        let mut end = nodes;
        let levels = counts
            .into_iter()
            .map(|count| {
                let level = (end - count, end);
                end -= count;
                level
            })
            .collect();
        Some(Self {
            node_size,
            levels,
            nodes,
        })
    }

    fn byte_length(&self) -> u64 {
        self.nodes * NODE_BYTES
    }

    /// Offsets (relative to the first feature) of at most `limit` features whose box meets `area`.
    fn search<R: Read + Seek>(
        &self,
        source: &mut Source<R>,
        start: u64,
        area: [f64; 4],
        limit: usize,
    ) -> Result<Vec<u64>, GeoMessage> {
        let mut found = Vec::new();
        let mut visited = 0_u64;
        let mut stack = vec![(0_u64, self.levels.len() - 1)];
        while let Some((first, level)) = stack.pop() {
            let end = first
                .saturating_add(self.node_size)
                .min(self.levels[level].1);
            // Every node of a sound tree is visited once.
            visited += end.saturating_sub(first);
            if visited > self.nodes {
                return Err(damaged("the spatial index is inconsistent"));
            }
            let bytes = source.read_at(
                start + first * NODE_BYTES,
                usize::try_from((end - first) * NODE_BYTES).map_err(damaged)?,
            )?;
            let (nodes, _) = bytes.as_chunks::<8>();
            for node in nodes.chunks(5) {
                let number = |index: usize| f64::from_le_bytes(node[index]);
                let outside = number(0) > area[2]
                    || number(1) > area[3]
                    || number(2) < area[0]
                    || number(3) < area[1];
                if outside {
                    continue;
                }
                let offset = u64::from_le_bytes(node[4]);
                if level == 0 {
                    found.push(offset);
                    if found.len() >= limit {
                        return Ok(found);
                    }
                } else {
                    let (low, high) = self.levels[level - 1];
                    if !(low..high).contains(&offset) {
                        return Err(damaged("the spatial index points outside itself"));
                    }
                    stack.push((offset, level - 1));
                }
            }
        }
        Ok(found)
    }
}

struct Column {
    name: String,
    kind: ColumnType,
}

struct Schema {
    columns: Vec<Column>,
    geometry_type: GeometryType,
    items: u64,
    node_size: u16,
    envelope: Option<[f64; 4]>,
    crs: Result<Crs, String>,
}

fn coordinate_system(header: &Header<'_>) -> Result<Crs, String> {
    let Some(crs) = header.crs() else {
        return Ok(Crs::wgs84());
    };
    let organisation = crs.org().unwrap_or("EPSG");
    if crs.code() > 0
        && organisation.eq_ignore_ascii_case("epsg")
        && let Ok(found) = Crs::parse(&format!("EPSG:{}", crs.code()))
    {
        return Ok(found);
    }
    match crs.wkt() {
        Some(wkt) => Crs::from_wkt(wkt).map_err(|error| error.to_string()),
        None if crs.code() == 0 => Ok(Crs::wgs84()),
        None => Err(format!("{organisation}:{}", crs.code())),
    }
}

fn read_schema(message: &[u8]) -> Result<Schema, GeoMessage> {
    let header = size_prefixed_root_as_header_with_opts(&verifier(), message).map_err(damaged)?;
    let columns = header.columns();
    if columns.is_some_and(|columns| columns.len() > MAX_COLUMNS) {
        return Err(damaged("too many columns"));
    }
    let envelope = header.envelope().filter(|values| values.len() >= 4);
    Ok(Schema {
        columns: columns
            .into_iter()
            .flatten()
            .map(|column| Column {
                name: column.name().chars().take(256).collect(),
                kind: column.type_(),
            })
            .collect(),
        geometry_type: header.geometry_type(),
        items: header.features_count(),
        node_size: header.index_node_size(),
        envelope: envelope.map(|v| [v.get(0), v.get(1), v.get(2), v.get(3)]),
        crs: coordinate_system(&header),
    })
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (head, rest) = bytes.split_first_chunk::<N>()?;
    *bytes = rest;
    Some(*head)
}

fn text(bytes: &[u8]) -> Value {
    Value::String(
        String::from_utf8_lossy(bytes)
            .chars()
            .take(MAX_TEXT_CHARS)
            .collect(),
    )
}

fn float(value: f64) -> Value {
    Number::from_f64(value).map_or(Value::Null, Value::Number)
}

/// One property value; `None` ends decoding because the record is truncated.
fn value(kind: ColumnType, bytes: &mut &[u8]) -> Option<Value> {
    Some(match kind {
        ColumnType::Byte => i8::from_le_bytes(take(bytes)?).into(),
        ColumnType::UByte => u8::from_le_bytes(take(bytes)?).into(),
        ColumnType::Bool => Value::Bool(take::<1>(bytes)?[0] != 0),
        ColumnType::Short => i16::from_le_bytes(take(bytes)?).into(),
        ColumnType::UShort => u16::from_le_bytes(take(bytes)?).into(),
        ColumnType::Int => i32::from_le_bytes(take(bytes)?).into(),
        ColumnType::UInt => u32::from_le_bytes(take(bytes)?).into(),
        ColumnType::Long => i64::from_le_bytes(take(bytes)?).into(),
        ColumnType::ULong => u64::from_le_bytes(take(bytes)?).into(),
        ColumnType::Float => float(f64::from(f32::from_le_bytes(take(bytes)?))),
        ColumnType::Double => float(f64::from_le_bytes(take(bytes)?)),
        ColumnType::String | ColumnType::Json | ColumnType::DateTime | ColumnType::Binary => {
            let length = u32::from_le_bytes(take(bytes)?) as usize;
            let (head, rest) = bytes.split_at_checked(length)?;
            *bytes = rest;
            if kind == ColumnType::Binary {
                Value::String(format!("<{length} bytes>"))
            } else {
                text(head)
            }
        }
        _ => return None,
    })
}

fn properties(columns: &[Column], mut bytes: &[u8], budget: &mut usize) -> Map<String, Value> {
    let mut properties = Map::new();
    while *budget > 0 {
        let Some(column) = take::<2>(&mut bytes)
            .and_then(|index| columns.get(usize::from(u16::from_le_bytes(index))))
        else {
            break;
        };
        let Some(value) = value(column.kind, &mut bytes) else {
            break;
        };
        charge_property(budget, &column.name, &value);
        properties.insert(column.name.clone(), value);
    }
    properties
}

/// Why a geometry could not be turned into GeoJSON.
enum Unreadable {
    Damaged,
    TooManyPositions,
}

fn positions(geometry: &Geometry<'_>, budget: &mut usize) -> Result<Vec<Value>, Unreadable> {
    let Some(xy) = geometry.xy() else {
        return Ok(Vec::new());
    };
    let count = xy.len() / 2;
    *budget = budget
        .checked_sub(count)
        .ok_or(Unreadable::TooManyPositions)?;
    let z = geometry.z().filter(|z| z.len() == count);
    Ok((0..count)
        .map(|index| {
            let (x, y) = (xy.get(index * 2), xy.get(index * 2 + 1));
            match z {
                Some(z) => json!([x, y, z.get(index)]),
                None => json!([x, y]),
            }
        })
        .collect())
}

/// Splits the positions at the ring or line ends.
fn split(geometry: &Geometry<'_>, points: Vec<Value>) -> Result<Vec<Vec<Value>>, Unreadable> {
    let Some(ends) = geometry.ends().filter(|ends| !ends.is_empty()) else {
        return Ok(vec![points]);
    };
    let total = points.len();
    let mut rest = points.into_iter();
    let mut previous = 0;
    ends.iter()
        .map(|end| {
            let end = end as usize;
            if end <= previous || end > total {
                return Err(Unreadable::Damaged);
            }
            let part = rest.by_ref().take(end - previous).collect();
            previous = end;
            Ok(part)
        })
        .collect()
}

fn geometry(
    source: &Geometry<'_>,
    kind: GeometryType,
    depth: usize,
    budget: &mut usize,
) -> Result<Option<Value>, Unreadable> {
    if depth >= MAX_DEPTH {
        return Err(Unreadable::Damaged);
    }
    let kind = if kind == GeometryType::Unknown {
        source.type_()
    } else {
        kind
    };
    let made = |name: &str, coordinates: Value| json!({ "type": name, "coordinates": coordinates });
    let parts = |child: GeometryType, budget: &mut usize| -> Result<Vec<Value>, Unreadable> {
        let mut found = Vec::new();
        for part in source.parts().into_iter().flatten() {
            *budget = budget.checked_sub(1).ok_or(Unreadable::TooManyPositions)?;
            found.extend(geometry(&part, child, depth + 1, budget)?);
        }
        Ok(found)
    };
    Ok(match kind {
        GeometryType::Point => positions(source, budget)?
            .into_iter()
            .next()
            .map(|p| made("Point", p)),
        GeometryType::MultiPoint => Some(made("MultiPoint", positions(source, budget)?.into())),
        GeometryType::LineString => Some(made("LineString", positions(source, budget)?.into())),
        GeometryType::MultiLineString => {
            let points = positions(source, budget)?;
            Some(made("MultiLineString", json!(split(source, points)?)))
        }
        GeometryType::Polygon => {
            let points = positions(source, budget)?;
            Some(made("Polygon", json!(split(source, points)?)))
        }
        GeometryType::MultiPolygon => {
            let coordinates: Vec<Value> = parts(GeometryType::Polygon, budget)?
                .into_iter()
                .filter_map(|mut part| part.get_mut("coordinates").map(Value::take))
                .collect();
            Some(made("MultiPolygon", coordinates.into()))
        }
        GeometryType::GeometryCollection => Some(json!({
            "type": "GeometryCollection",
            "geometries": parts(GeometryType::Unknown, budget)?,
        })),
        _ => return Err(Unreadable::Damaged),
    })
}

/// `west..east` as ranges within -180..180. A map shows copies of the world, so its bounds can lie
/// outside that range or cross the antimeridian, which takes two ranges.
fn longitude_ranges(west: f64, east: f64) -> Vec<(f64, f64)> {
    let width = east - west;
    if width >= 360.0 {
        return vec![(-180.0, 180.0)];
    }
    let west = (west + 180.0).rem_euclid(360.0) - 180.0;
    let east = west + width;
    if east > 180.0 {
        vec![(west, 180.0), (-180.0, east - 360.0)]
    } else {
        vec![(west, east)]
    }
}

/// The boxes in the file's system that cover `bounds` (WGS84), or `None` when the whole file has
/// to be read because the corners do not convert.
fn areas_in(crs: &Crs, bounds: Bounds) -> Option<Vec<[f64; 4]>> {
    let [west, south, east, north] = bounds;
    let (south, north) = (south.max(-90.0), north.min(90.0));
    if !(west.is_finite() && east.is_finite() && west < east && south < north) {
        return None;
    }
    longitude_ranges(west, east)
        .into_iter()
        .map(|(west, east)| area_in(crs, [west, south, east, north]))
        .collect()
}

/// The box in the file's system around a grid of points of `bounds`.
fn area_in(crs: &Crs, bounds: Bounds) -> Option<[f64; 4]> {
    let [west, south, east, north] = bounds;
    let mut area = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    const STEPS: u32 = 4;
    for column in 0..=STEPS {
        for row in 0..=STEPS {
            let at = |low: f64, high: f64, step: u32| {
                low + (high - low) * f64::from(step) / f64::from(STEPS)
            };
            let (x, y) = crs.from_wgs84(at(west, east, column), at(south, north, row))?;
            area = [
                area[0].min(x),
                area[1].min(y),
                area[2].max(x),
                area[3].max(y),
            ];
        }
    }
    Some(area)
}

/// The envelope of the header as WGS84 bounds.
fn extent(envelope: Option<[f64; 4]>, crs: &Crs) -> Option<Bounds> {
    let [west, south, east, north] = envelope?;
    let corners = [(west, south), (west, north), (east, south), (east, north)];
    let mut bounds = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for (x, y) in corners {
        let (x, y) = crs.to_wgs84(x, y)?;
        if !(-180.0..=180.0).contains(&x) || !(-90.0..=90.0).contains(&y) {
            return None;
        }
        bounds = [
            bounds[0].min(x),
            bounds[1].min(y),
            bounds[2].max(x),
            bounds[3].max(y),
        ];
    }
    Some(bounds)
}

/// Decodes one feature message into `set`; `offset` becomes the feature id, so a viewer can find
/// the same feature again after reading other bounds.
fn add_feature(
    message: &[u8],
    offset: u64,
    schema: &Schema,
    set: &mut FeatureSet<'_>,
    budget: &mut usize,
) -> Result<(), GeoMessage> {
    let feature = size_prefixed_root_as_feature_with_opts(&verifier(), message).map_err(damaged)?;
    let mut remaining = set.remaining_positions();
    let shape = match feature
        .geometry()
        .map(|source| geometry(&source, schema.geometry_type, 0, &mut remaining))
    {
        Some(Ok(shape)) => shape,
        Some(Err(Unreadable::TooManyPositions)) => {
            set.mark_full();
            return Ok(());
        }
        Some(Err(Unreadable::Damaged)) => {
            set.skip_geometry();
            None
        }
        None => None,
    };
    let columns = feature.properties().map_or(&[][..], |bytes| bytes.bytes());
    let properties = properties(&schema.columns, columns, budget);
    set.push_with_id(Some(offset), shape, properties);
    if *budget == 0 {
        set.mark_full();
    }
    Ok(())
}

/// Reads a FlatGeobuf file of `length` bytes. With `bounds` (WGS84) and a spatial index, only the
/// features whose box meets them are read.
///
/// # Errors
///
/// Fails when the file is not FlatGeobuf or its header or index is damaged.
pub fn read_fgb<R: Read + Seek>(
    reader: R,
    length: u64,
    bounds: Option<Bounds>,
    limits: Limits,
) -> Result<FgbDocument, GeoMessage> {
    let mut source = Source { reader, length };
    if !source.read_at(0, 8)?.starts_with(MAGIC) {
        return Err(damaged("this is not a FlatGeobuf file"));
    }
    let header = source.message(8, MAX_HEADER_BYTES)?;
    let schema = read_schema(&header)?;
    let index_start = 8 + header.len() as u64;
    let tree = if schema.node_size == 0 || schema.items == 0 {
        None
    } else {
        Some(
            Tree::new(schema.items, schema.node_size, length)
                .ok_or_else(|| damaged("the spatial index is larger than the file"))?,
        )
    };
    let data_start = index_start + tree.as_ref().map_or(0, Tree::byte_length);
    if data_start > length {
        return Err(damaged("the spatial index is larger than the file"));
    }

    let mut set = FeatureSet::new(limits, schema.crs.as_ref().ok());
    if let Err(name) = &schema.crs {
        set.warn(
            GeoMessage::new(
                codes::GIS_UNKNOWN_SYSTEM,
                format!("unknown coordinate system '{name}'; coordinates are shown as stored"),
            )
            .with("name", name),
        );
    }
    let mut budget = property_budget(limits);
    let areas = bounds
        .zip(schema.crs.as_ref().ok())
        .and_then(|(b, crs)| areas_in(crs, b));
    match (&tree, areas) {
        (Some(tree), Some(areas)) => {
            let limit = limits.max_features.saturating_add(1);
            let mut found = Vec::new();
            for area in areas {
                found.extend(tree.search(&mut source, index_start, area, limit)?);
            }
            found.sort_unstable();
            // Features do not overlap, so hostile offsets cannot make bytes be read again.
            let mut end = 0;
            for offset in found {
                if set.is_full() {
                    break;
                }
                if offset < end {
                    continue;
                }
                let at = data_start
                    .checked_add(offset)
                    .ok_or_else(|| damaged("a feature offset is out of range"))?;
                let message = source.message(at, MAX_FEATURE_BYTES)?;
                end = offset + message.len() as u64;
                add_feature(&message, offset, &schema, &mut set, &mut budget)?;
            }
        }
        _ => {
            let mut at = data_start;
            while at < length && !set.is_full() {
                let read = source.message(at, MAX_FEATURE_BYTES).and_then(|message| {
                    add_feature(&message, at - data_start, &schema, &mut set, &mut budget)?;
                    Ok(message.len() as u64)
                });
                match read {
                    Ok(size) => at += size,
                    // Damage part-way through keeps what was read.
                    Err(_) if at > data_start => {
                        set.mark_full();
                        break;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
    }

    let total = usize::try_from(schema.items)
        .ok()
        .filter(|items| *items > 0);
    let large = schema.items > limits.max_features as u64;
    let mut document = set.finish(GeoFormat::FlatGeobuf, total);
    let viewport_query = large && tree.is_some() && schema.crs.is_ok();
    // The map starts on the whole file, not only on what was read first.
    if viewport_query
        && let Ok(crs) = &schema.crs
        && let Some(whole) = extent(schema.envelope, crs)
    {
        document.bounds = Some(whole);
    }
    Ok(FgbDocument {
        document,
        viewport_query,
    })
}

#[cfg(test)]
#[path = "fgb_tests.rs"]
mod tests;
