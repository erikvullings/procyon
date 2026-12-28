//! Well-Known Binary and GeoPackage geometry blobs to GeoJSON geometry.
//!
//! Input is untrusted: every count is checked against the bytes that remain before anything is
//! allocated, nesting is bounded and malformed input is an error, never a panic. Measures (M) are
//! dropped; elevation (Z) is kept as the third position value.

use serde_json::{Value, json};
use thiserror::Error;

const MAX_DEPTH: usize = 8;

/// Why a geometry could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum WkbError {
    /// The blob ends early or a count exceeds what follows.
    #[error("the geometry is truncated")]
    Truncated,
    /// The GeoPackage header is wrong.
    #[error("the geometry header is not a GeoPackage header")]
    Header,
    /// Curves, surfaces and other types without a GeoJSON form.
    #[error("unsupported geometry type {0}")]
    Unsupported(u32),
    /// Geometry collections nested too deeply.
    #[error("the geometry is nested too deeply")]
    TooDeep,
    /// The geometry has more positions than the remaining budget.
    #[error("the geometry has too many positions")]
    TooManyPositions,
}

struct Reader<'a> {
    bytes: &'a [u8],
    little: bool,
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], WkbError> {
        let (head, rest) = self
            .bytes
            .split_first_chunk::<N>()
            .ok_or(WkbError::Truncated)?;
        self.bytes = rest;
        Ok(*head)
    }

    fn u8(&mut self) -> Result<u8, WkbError> {
        Ok(self.take::<1>()?[0])
    }

    fn u32(&mut self) -> Result<u32, WkbError> {
        let raw = self.take()?;
        Ok(if self.little {
            u32::from_le_bytes(raw)
        } else {
            u32::from_be_bytes(raw)
        })
    }

    fn f64(&mut self) -> Result<f64, WkbError> {
        let raw = self.take()?;
        Ok(if self.little {
            f64::from_le_bytes(raw)
        } else {
            f64::from_be_bytes(raw)
        })
    }

    /// A count whose items each need at least `size` bytes.
    fn count(&mut self, size: usize) -> Result<usize, WkbError> {
        let count = self.u32()? as usize;
        if count > self.bytes.len() / size {
            return Err(WkbError::Truncated);
        }
        Ok(count)
    }
}

#[derive(Clone, Copy)]
struct Dimensions {
    z: bool,
    m: bool,
}

impl Dimensions {
    fn size(self) -> usize {
        8 * (2 + usize::from(self.z) + usize::from(self.m))
    }
}

/// Byte order, base type and dimensions; accepts ISO (`type + 1000 n`) and extended WKB flags.
fn header(reader: &mut Reader<'_>) -> Result<(u32, Dimensions), WkbError> {
    reader.little = match reader.u8()? {
        0 => false,
        1 => true,
        _ => return Err(WkbError::Header),
    };
    let raw = reader.u32()?;
    let flags = raw & 0xe000_0000;
    let code = raw & 0x1fff_ffff;
    if flags & 0x2000_0000 != 0 {
        reader.u32()?; // SRID
    }
    let (kind, iso) = (code % 1000, code / 1000);
    if iso > 3 {
        return Err(WkbError::Unsupported(raw));
    }
    Ok((
        kind,
        Dimensions {
            z: flags & 0x8000_0000 != 0 || iso == 1 || iso == 3,
            m: flags & 0x4000_0000 != 0 || iso >= 2,
        },
    ))
}

/// One position, or `None` for the NaN pair that encodes an empty point.
fn position(
    reader: &mut Reader<'_>,
    dimensions: Dimensions,
    budget: &mut usize,
) -> Result<Option<Value>, WkbError> {
    *budget = budget.checked_sub(1).ok_or(WkbError::TooManyPositions)?;
    let x = reader.f64()?;
    let y = reader.f64()?;
    let z = if dimensions.z {
        Some(reader.f64()?)
    } else {
        None
    };
    if dimensions.m {
        reader.f64()?;
    }
    if !x.is_finite() || !y.is_finite() {
        return Ok(None);
    }
    Ok(Some(match z.filter(|z| z.is_finite()) {
        Some(z) => json!([x, y, z]),
        None => json!([x, y]),
    }))
}

fn line(
    reader: &mut Reader<'_>,
    dimensions: Dimensions,
    budget: &mut usize,
) -> Result<Vec<Value>, WkbError> {
    let count = reader.count(dimensions.size())?;
    if count > *budget {
        return Err(WkbError::TooManyPositions);
    }
    let mut points = Vec::with_capacity(count);
    for _ in 0..count {
        points.extend(position(reader, dimensions, budget)?);
    }
    Ok(points)
}

fn rings(
    reader: &mut Reader<'_>,
    dimensions: Dimensions,
    budget: &mut usize,
) -> Result<Vec<Value>, WkbError> {
    let count = reader.count(4)?;
    let mut rings = Vec::new();
    for _ in 0..count {
        rings.push(Value::Array(line(reader, dimensions, budget)?));
    }
    Ok(rings)
}

fn geometry(
    reader: &mut Reader<'_>,
    depth: usize,
    budget: &mut usize,
) -> Result<Option<Value>, WkbError> {
    if depth >= MAX_DEPTH {
        return Err(WkbError::TooDeep);
    }
    let (kind, dimensions) = header(reader)?;
    let typed = |name: &str, coordinates: Vec<Value>| {
        (!coordinates.is_empty()).then(|| json!({ "type": name, "coordinates": coordinates }))
    };
    Ok(match kind {
        1 => position(reader, dimensions, budget)?
            .map(|coordinates| json!({ "type": "Point", "coordinates": coordinates })),
        2 => typed("LineString", line(reader, dimensions, budget)?),
        3 => typed("Polygon", rings(reader, dimensions, budget)?),
        4..=7 => {
            let count = reader.count(5)?;
            let mut parts = Vec::new();
            for _ in 0..count {
                parts.extend(geometry(reader, depth + 1, budget)?);
            }
            if kind == 7 {
                (!parts.is_empty())
                    .then(|| json!({ "type": "GeometryCollection", "geometries": parts }))
            } else {
                let name = match kind {
                    4 => "MultiPoint",
                    5 => "MultiLineString",
                    _ => "MultiPolygon",
                };
                let coordinates = parts
                    .into_iter()
                    .filter_map(|mut part| part.get_mut("coordinates").map(Value::take))
                    .collect();
                typed(name, coordinates)
            }
        }
        other => return Err(WkbError::Unsupported(other)),
    })
}

/// Decodes WKB; `None` is an empty geometry. `budget` is the number of positions still allowed and
/// is reduced by those read.
///
/// # Errors
///
/// Fails on truncated, unsupported, too deeply nested or too large geometry.
pub fn wkb_geometry(bytes: &[u8], budget: &mut usize) -> Result<Option<Value>, WkbError> {
    geometry(
        &mut Reader {
            bytes,
            little: true,
        },
        0,
        budget,
    )
}

/// Decodes a GeoPackage geometry blob: `GP`, version, flags, SRS id, envelope, then WKB.
///
/// # Errors
///
/// Fails when the header is not a GeoPackage header or the WKB cannot be decoded.
pub fn gpkg_geometry(blob: &[u8], budget: &mut usize) -> Result<Option<Value>, WkbError> {
    let [b'G', b'P', _version, flags, ..] = blob else {
        return Err(WkbError::Header);
    };
    let envelope = match (flags >> 1) & 0x07 {
        0 => 0,
        1 => 32,
        2 | 3 => 48,
        4 => 64,
        _ => return Err(WkbError::Header),
    };
    if flags & 0x10 != 0 {
        return Ok(None); // empty geometry
    }
    let body = blob.get(8 + envelope..).ok_or(WkbError::Truncated)?;
    wkb_geometry(body, budget)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> Vec<u8> {
        let mut bytes = vec![1, 1, 0, 0, 0];
        bytes.extend(x.to_le_bytes());
        bytes.extend(y.to_le_bytes());
        bytes
    }

    fn decode(bytes: &[u8]) -> Result<Option<Value>, WkbError> {
        wkb_geometry(bytes, &mut 100)
    }

    #[test]
    fn decodes_points_lines_polygons_and_multi_geometries() {
        assert_eq!(
            decode(&point(4.5, 52.0)).unwrap(),
            Some(json!({"type": "Point", "coordinates": [4.5, 52.0]}))
        );
        let mut multi = vec![1, 4, 0, 0, 0, 2, 0, 0, 0];
        multi.extend(point(1.0, 2.0));
        multi.extend(point(3.0, 4.0));
        assert_eq!(
            decode(&multi).unwrap(),
            Some(json!({"type": "MultiPoint", "coordinates": [[1.0, 2.0], [3.0, 4.0]]}))
        );
        // Big-endian ISO LineString Z.
        let mut line = vec![0];
        line.extend(1002_u32.to_be_bytes());
        line.extend(2_u32.to_be_bytes());
        for value in [1.0_f64, 2.0, 3.0, 4.0, 5.0, 6.0] {
            line.extend(value.to_be_bytes());
        }
        assert_eq!(
            decode(&line).unwrap(),
            Some(json!({"type": "LineString", "coordinates": [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]}))
        );
    }

    #[test]
    fn skips_the_gpkg_header_and_envelope() {
        let mut blob = vec![b'G', b'P', 0, 0b0000_0011, 0, 0, 0, 0];
        blob.extend([0_u8; 32]);
        blob.extend(point(1.0, 2.0));
        assert!(gpkg_geometry(&blob, &mut 10).unwrap().is_some());
        let empty = [b'G', b'P', 0, 0b0001_0001, 0, 0, 0, 0];
        assert_eq!(gpkg_geometry(&empty, &mut 10).unwrap(), None);
        assert_eq!(gpkg_geometry(b"XX", &mut 10), Err(WkbError::Header));
    }

    #[test]
    fn hostile_counts_and_nesting_fail_without_allocating_or_panicking() {
        let mut huge = vec![1, 2, 0, 0, 0];
        huge.extend(u32::MAX.to_le_bytes());
        assert_eq!(decode(&huge), Err(WkbError::Truncated));
        let mut deep = Vec::new();
        for _ in 0..100 {
            deep.extend([1, 7, 0, 0, 0, 1, 0, 0, 0]);
        }
        deep.extend(point(0.0, 0.0));
        assert_eq!(decode(&deep), Err(WkbError::TooDeep));
        assert_eq!(
            wkb_geometry(&point(0.0, 0.0), &mut 0),
            Err(WkbError::TooManyPositions)
        );
        for length in 0..point(1.0, 1.0).len() {
            assert!(decode(&point(1.0, 1.0)[..length]).is_err());
        }
        assert_eq!(decode(&[1, 8, 0, 0, 0]), Err(WkbError::Unsupported(8)));
    }
}
