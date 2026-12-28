//! Esri Shapefiles: `.shp` geometry with `.dbf` attributes and a `.prj` coordinate system, as
//! loose files or inside a zip archive.
//!
//! Every record is checked against its own length before the `shapefile` crate parses it, so
//! hostile counts cannot make it allocate or index beyond the file. Zip entries are read from
//! memory with size caps; nothing is extracted to disk.

use std::io::{Cursor, Read};

use serde_json::{Value, json};
use shapefile::{PolygonRing, ReadableShape, Shape};
use zip::ZipArchive;

use crate::crs::{Crs, guess_crs};
use crate::dbf::{Encoding, Table};
use crate::feature_set::{FeatureSet, property_budget};
use crate::message::{GeoMessage, codes};
use crate::model::{GeoDocument, GeoFormat, Limits};

const HEADER_BYTES: usize = 100;
const MAX_ZIP_ENTRIES: usize = 10_000;
const MAX_ZIP_LAYERS: usize = 256;
/// Largest single part, and all parts read together, after decompression.
const MAX_PART_BYTES: u64 = 128 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;

/// The files of one shapefile.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShapefileParts<'a> {
    /// The geometry.
    pub shp: &'a [u8],
    /// Record offsets; records are read in file order without it.
    pub shx: Option<&'a [u8]>,
    /// Attributes, one record per shape.
    pub dbf: Option<&'a [u8]>,
    /// Coordinate system as WKT.
    pub prj: Option<&'a [u8]>,
    /// Name of the text encoding of the `.dbf`.
    pub cpg: Option<&'a [u8]>,
}

fn damaged(detail: &str) -> GeoMessage {
    GeoMessage::new(
        codes::GIS_DAMAGED,
        format!("the file is damaged or not readable: {detail}"),
    )
    .with("detail", detail)
}

fn i32_at(bytes: &[u8], at: usize, big: bool) -> Option<i32> {
    let raw: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(if big {
        i32::from_be_bytes(raw)
    } else {
        i32::from_le_bytes(raw)
    })
}

/// A non-negative count stored at `at`.
fn count_at(content: &[u8], at: usize) -> Option<usize> {
    usize::try_from(i32_at(content, at, false)?).ok()
}

/// Whether the counts inside a record fit its length and its part indices are in order.
fn is_consistent(content: &[u8]) -> bool {
    let Some(kind) = i32_at(content, 0, false) else {
        return false;
    };
    let fits = |points: usize, per_point: usize, base: usize| {
        points
            .checked_mul(per_point)
            .and_then(|size| size.checked_add(base))
            .is_some_and(|size| size <= content.len())
    };
    match kind {
        1 | 11 | 21 => content.len() >= 20,
        // Type, box, point count, points (and a Z range and values).
        8 | 18 | 28 => count_at(content, 36).is_some_and(|points| {
            let z = if kind == 18 { 8 } else { 0 };
            points > 0 && fits(points, if kind == 18 { 24 } else { 16 }, 40 + 2 * z)
        }),
        // Type, box, part count, point count, part starts, points.
        3 | 5 | 13 | 15 | 23 | 25 => {
            let (Some(parts), Some(points)) = (count_at(content, 36), count_at(content, 40)) else {
                return false;
            };
            let z = matches!(kind, 13 | 15);
            if parts == 0 || !fits(parts, 4, 44) {
                return false;
            }
            if !fits(
                points,
                if z { 24 } else { 16 },
                44 + 4 * parts + if z { 16 } else { 0 },
            ) {
                return false;
            }
            let mut previous = None;
            (0..parts).all(|part| {
                let Some(start) = count_at(content, 44 + 4 * part) else {
                    return false;
                };
                let ordered = previous.map_or(start == 0, |before| start > before);
                previous = Some(start);
                ordered && start < points
            })
        }
        _ => false,
    }
}

fn line<P>(points: &[P], position: &impl Fn(&P) -> Value) -> Value {
    Value::Array(points.iter().map(position).collect())
}

fn lines<P>(kind_parts: &[Vec<P>], position: impl Fn(&P) -> Value) -> Value {
    if let [only] = kind_parts {
        json!({ "type": "LineString", "coordinates": line(only, &position) })
    } else {
        let coordinates: Vec<Value> = kind_parts
            .iter()
            .map(|part| line(part, &position))
            .collect();
        json!({ "type": "MultiLineString", "coordinates": coordinates })
    }
}

/// Groups rings into polygons: a hole belongs to the outer ring before it. Rings are reversed
/// because Shapefile outer rings run clockwise and GeoJSON ones counter-clockwise.
fn polygons<P>(rings: &[PolygonRing<P>], position: impl Fn(&P) -> Value) -> Value {
    let mut polygons: Vec<Vec<Value>> = Vec::new();
    for ring in rings {
        let (points, outer) = match ring {
            PolygonRing::Outer(points) => (points, true),
            PolygonRing::Inner(points) => (points, false),
        };
        let coordinates = Value::Array(points.iter().rev().map(&position).collect());
        match polygons.last_mut() {
            Some(polygon) if !outer => polygon.push(coordinates),
            _ => polygons.push(vec![coordinates]),
        }
    }
    if polygons.len() == 1 {
        json!({ "type": "Polygon", "coordinates": polygons.remove(0) })
    } else {
        json!({ "type": "MultiPolygon", "coordinates": polygons })
    }
}

fn geometry(shape: &Shape) -> Option<Value> {
    fn xy(x: f64, y: f64) -> Value {
        json!([x, y])
    }
    fn xyz(x: f64, y: f64, z: f64) -> Value {
        json!([x, y, z])
    }
    let point = |coordinates| json!({ "type": "Point", "coordinates": coordinates });
    let multi = |coordinates| json!({ "type": "MultiPoint", "coordinates": coordinates });
    Some(match shape {
        Shape::NullShape | Shape::Multipatch(_) => return None,
        Shape::Point(p) => point(xy(p.x, p.y)),
        Shape::PointM(p) => point(xy(p.x, p.y)),
        Shape::PointZ(p) => point(xyz(p.x, p.y, p.z)),
        Shape::Multipoint(s) => multi(line(s.points(), &|p| xy(p.x, p.y))),
        Shape::MultipointM(s) => multi(line(s.points(), &|p| xy(p.x, p.y))),
        Shape::MultipointZ(s) => multi(line(s.points(), &|p| xyz(p.x, p.y, p.z))),
        Shape::Polyline(s) => lines(s.parts(), |p| xy(p.x, p.y)),
        Shape::PolylineM(s) => lines(s.parts(), |p| xy(p.x, p.y)),
        Shape::PolylineZ(s) => lines(s.parts(), |p| xyz(p.x, p.y, p.z)),
        Shape::Polygon(s) => polygons(s.rings(), |p| xy(p.x, p.y)),
        Shape::PolygonM(s) => polygons(s.rings(), |p| xy(p.x, p.y)),
        Shape::PolygonZ(s) => polygons(s.rings(), |p| xyz(p.x, p.y, p.z)),
    })
}

/// Byte offsets of the records, from the `.shx` when there is a usable one.
fn record_offsets<'a>(
    shp: &'a [u8],
    shx: Option<&'a [u8]>,
) -> Box<dyn Iterator<Item = usize> + 'a> {
    if let Some(index) = shx.and_then(|shx| shx.get(HEADER_BYTES..))
        && !index.is_empty()
    {
        // Offsets must move forward past the previous record, so hostile indexes cannot make the
        // same bytes be checked over and over.
        let mut end = HEADER_BYTES;
        let (entries, _) = index.as_chunks::<8>();
        return Box::new(entries.iter().filter_map(move |entry| {
            let offset = usize::try_from(i32_at(entry, 0, true)?)
                .ok()?
                .checked_mul(2)?;
            let content = content_at(shp, offset).filter(|_| offset >= end)?;
            end = offset + 8 + content.len();
            Some(offset)
        }));
    }
    let mut at = HEADER_BYTES;
    Box::new(std::iter::from_fn(move || {
        let start = at;
        let length = usize::try_from(i32_at(shp, start + 4, true)?).ok()?;
        at = start.checked_add(8)?.checked_add(length.checked_mul(2)?)?;
        Some(start)
    }))
}

fn content_at(shp: &[u8], offset: usize) -> Option<&[u8]> {
    let length = usize::try_from(i32_at(shp, offset.checked_add(4)?, true)?)
        .ok()?
        .checked_mul(2)?;
    let start = offset.checked_add(8)?;
    shp.get(start..start.checked_add(length)?)
}

fn coordinate_system(parts: &ShapefileParts<'_>) -> (Option<Crs>, Vec<GeoMessage>) {
    let mut warnings = Vec::new();
    if let Some(prj) = parts.prj {
        return match Crs::from_wkt(&String::from_utf8_lossy(prj)) {
            Ok(crs) => (Some(crs), warnings),
            Err(error) => {
                let name = error.to_string();
                warnings.push(
                    GeoMessage::new(
                        codes::GIS_UNKNOWN_SYSTEM,
                        format!(
                            "unknown coordinate system; coordinates are shown as stored: {name}"
                        ),
                    )
                    .with("name", name),
                );
                (None, warnings)
            }
        };
    }
    warnings.push(GeoMessage::new(
        codes::SHP_NO_PRJ,
        "there is no .prj file, so the coordinate system was guessed from the extent",
    ));
    let number = |at: usize| {
        parts
            .shp
            .get(at..at + 8)
            .and_then(|raw| raw.try_into().ok())
            .map(f64::from_le_bytes)
    };
    let guessed = match (number(36), number(44), number(52), number(60)) {
        (Some(west), Some(south), Some(east), Some(north)) => {
            guess_crs(&[(west, south), (east, north)])
        }
        _ => None,
    };
    (guessed.and_then(|code| Crs::parse(code).ok()), warnings)
}

/// Reads one shapefile.
///
/// # Errors
///
/// Fails when the `.shp` is not a shapefile.
pub fn read_shapefile(
    parts: ShapefileParts<'_>,
    limits: Limits,
) -> Result<GeoDocument, GeoMessage> {
    if parts.shp.len() < HEADER_BYTES || i32_at(parts.shp, 0, true) != Some(9994) {
        return Err(damaged("this is not a shapefile"));
    }
    let (crs, warnings) = coordinate_system(&parts);
    let mut set = FeatureSet::new(limits, crs.as_ref());
    for warning in warnings {
        set.warn(warning);
    }
    let table = parts
        .dbf
        .and_then(|dbf| Table::open(dbf, Encoding::from_cpg(parts.cpg)));
    if table.is_none() {
        set.warn(GeoMessage::new(
            codes::SHP_NO_DBF,
            "there is no readable .dbf file, so features have no attributes",
        ));
    }
    let mut budget = property_budget(limits);
    let mut total = 0_usize;
    for (index, offset) in record_offsets(parts.shp, parts.shx).enumerate() {
        let Some(content) = content_at(parts.shp, offset) else {
            break;
        };
        total += 1;
        if set.is_full() {
            continue;
        }
        let null = i32_at(content, 0, false) == Some(0);
        let shape = (!null && is_consistent(content)).then(|| {
            let length = i32::try_from(content.len()).ok()?;
            Shape::read_from(&mut Cursor::new(content), length).ok()
        });
        let geometry = match shape.flatten() {
            Some(shape) => geometry(&shape),
            None => {
                if !null {
                    set.skip_geometry();
                }
                None
            }
        };
        let properties = table
            .as_ref()
            .map(|table| table.record(index, &mut budget))
            .unwrap_or_default();
        if budget == 0 {
            set.mark_full();
        }
        set.push(geometry, properties);
    }
    Ok(set.finish(GeoFormat::Shapefile, Some(total)))
}

/// A zip archive holding one or more shapefiles.
pub struct ShapefileZip<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    /// Entry names of the `.shp` files.
    shapes: Vec<String>,
    remaining: u64,
}

fn no_shapefile() -> GeoMessage {
    GeoMessage::new(codes::SHP_ZIP_NONE, "the archive contains no shapefile")
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

impl<'a> ShapefileZip<'a> {
    /// Lists the shapefiles of the archive.
    ///
    /// # Errors
    ///
    /// Fails when this is no zip archive, holds no shapefile or has too many entries.
    pub fn open(bytes: &'a [u8]) -> Result<Self, GeoMessage> {
        let zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| no_shapefile())?;
        if zip.len() > MAX_ZIP_ENTRIES {
            return Err(no_shapefile());
        }
        let mut shapes: Vec<String> = zip
            .file_names()
            .filter_map(Result::ok)
            .map(std::borrow::Cow::into_owned)
            .filter(|name| {
                !name.starts_with("__MACOSX/") && name.to_ascii_lowercase().ends_with(".shp")
            })
            .collect();
        shapes.sort();
        shapes.truncate(MAX_ZIP_LAYERS);
        if shapes.is_empty() {
            return Err(no_shapefile());
        }
        Ok(Self {
            zip,
            shapes,
            remaining: MAX_TOTAL_BYTES,
        })
    }

    /// Layer names: the entry paths without their extension.
    #[must_use]
    pub fn layers(&self) -> Vec<String> {
        self.shapes
            .iter()
            .map(|name| stem(name).to_owned())
            .collect()
    }

    fn part(&mut self, wanted: &str) -> Result<Option<Vec<u8>>, GeoMessage> {
        let Some(name) = self
            .zip
            .file_names()
            .filter_map(Result::ok)
            .find(|name| name.eq_ignore_ascii_case(wanted))
            .map(std::borrow::Cow::into_owned)
        else {
            return Ok(None);
        };
        let allowed = self.remaining.min(MAX_PART_BYTES);
        let too_large = || {
            GeoMessage::new(codes::GIS_TOO_LARGE, "the file is too large to open")
                .with("max", MAX_PART_BYTES)
        };
        let entry = self
            .zip
            .by_name(&name)
            .map_err(|error| damaged(&error.to_string()))?;
        if entry.size() > allowed {
            return Err(too_large());
        }
        let mut data = Vec::new();
        entry
            .take(allowed + 1)
            .read_to_end(&mut data)
            .map_err(|error| damaged(&error.to_string()))?;
        if data.len() as u64 > allowed {
            return Err(too_large());
        }
        self.remaining -= data.len() as u64;
        Ok(Some(data))
    }

    /// Reads the layer at `index` of [`Self::layers`].
    ///
    /// # Errors
    ///
    /// Fails when a part is damaged or the decompressed sizes exceed the caps.
    pub fn read(&mut self, index: usize, limits: Limits) -> Result<GeoDocument, GeoMessage> {
        let shp_name = self.shapes.get(index).cloned().ok_or_else(no_shapefile)?;
        let base = stem(&shp_name).to_owned();
        let shp = self.part(&shp_name)?.unwrap_or_default();
        let shx = self.part(&format!("{base}.shx"))?;
        let dbf = self.part(&format!("{base}.dbf"))?;
        let prj = self.part(&format!("{base}.prj"))?;
        let cpg = self.part(&format!("{base}.cpg"))?;
        read_shapefile(
            ShapefileParts {
                shp: &shp,
                shx: shx.as_deref(),
                dbf: dbf.as_deref(),
                prj: prj.as_deref(),
                cpg: cpg.as_deref(),
            },
            limits,
        )
    }
}

#[cfg(test)]
#[path = "shp_tests.rs"]
mod tests;
