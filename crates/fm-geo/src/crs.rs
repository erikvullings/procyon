//! Coordinate reference systems: any EPSG code (or PROJ string) to WGS84 longitude/latitude.
//!
//! Definitions come from the `crs-definitions` EPSG table and are applied with `proj4rs`, a pure
//! Rust PROJ.4. Datum shifts use the Helmert parameters of the definition (for example
//! `+towgs84` for the Dutch RD New), which is accurate to about a metre: plenty for display, not
//! for surveying. Grid-based shifts (`+nadgrids`) are not available.
//!
//! Input coordinates are always read as (easting or longitude, northing or latitude), whatever
//! axis order the EPSG registry prescribes for a geographic system: files written by tools
//! almost never follow the registry's lat/lon order.

use proj4rs::proj::Proj;
use serde_json::Value;

/// Why a coordinate reference system could not be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CrsError {
    /// The text names no EPSG code and is not a PROJ string.
    #[error("'{0}' is not an EPSG code or a PROJ definition")]
    Unrecognised(String),
    /// The EPSG code is not in the definition table.
    #[error("EPSG:{0} is not a known coordinate reference system")]
    UnknownCode(u16),
    /// The definition cannot be inverted to WGS84 (for example a vertical or engineering system).
    #[error("{0} cannot be converted to longitude/latitude")]
    Unsupported(String),
}

impl CrsError {
    /// The localisable description of the failure.
    #[must_use]
    pub fn message(&self) -> crate::GeoMessage {
        use crate::{GeoMessage, codes};
        match self {
            Self::Unrecognised(text) => {
                GeoMessage::new(codes::CRS_UNRECOGNISED, self.to_string()).with("text", text)
            }
            Self::UnknownCode(code) => {
                GeoMessage::new(codes::CRS_UNKNOWN_CODE, self.to_string()).with("code", code)
            }
            Self::Unsupported(name) => {
                GeoMessage::new(codes::CRS_UNSUPPORTED, self.to_string()).with("name", name)
            }
        }
    }
}

/// A coordinate reference system that can convert positions to WGS84.
pub struct Crs {
    proj: Proj,
    wgs84: Proj,
    geographic: bool,
    is_wgs84: bool,
    label: String,
    name: String,
}

impl std::fmt::Debug for Crs {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Crs")
            .field("label", &self.label)
            .field("name", &self.name)
            .finish()
    }
}

const WGS84_PROJ: &str = "+proj=longlat +datum=WGS84 +no_defs";

/// Extracts the EPSG code from the notations files use: `EPSG:28992`, `28992`,
/// `urn:ogc:def:crs:EPSG::28992`, `urn:ogc:def:crs:EPSG:6.9:28992`,
/// `http://www.opengis.net/def/crs/EPSG/0/28992`.
fn epsg_code(text: &str) -> Option<u16> {
    let trimmed = text.trim();
    if let Ok(code) = trimmed.parse::<u16>() {
        return Some(code);
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.contains("epsg") {
        return None;
    }
    let tail = trimmed.rsplit([':', '/']).next()?;
    tail.trim().parse().ok()
}

fn wkt_name(wkt: &str) -> Option<String> {
    let start = wkt.find('"')? + 1;
    let end = start + wkt[start..].find('"')?;
    Some(wkt[start..end].to_owned())
}

/// Longest `.prj` / definition text and deepest nesting read; real definitions are far smaller.
const MAX_WKT_BYTES: usize = 32 * 1024;
const MAX_WKT_DEPTH: usize = 32;

/// The EPSG code of the outermost `AUTHORITY["EPSG","n"]` / `ID["EPSG",n]`, or `None`; fails when
/// the text is nested too deeply to hand to a recursive parser.
fn wkt_authority(wkt: &str) -> Option<Option<u16>> {
    let mut depth = 0_usize;
    let mut quoted = false;
    let mut code = None;
    for (at, byte) in wkt.bytes().enumerate() {
        match byte {
            b'"' => quoted = !quoted,
            b'[' | b'(' if !quoted => {
                depth += 1;
                if depth > MAX_WKT_DEPTH {
                    return None;
                }
                let head = wkt[..at].trim_end();
                let keyword = head
                    .rsplit(|c: char| !c.is_ascii_alphabetic())
                    .next()
                    .unwrap_or_default();
                if depth == 2
                    && (keyword.eq_ignore_ascii_case("authority")
                        || keyword.eq_ignore_ascii_case("id"))
                {
                    let mut parts = wkt[at + 1..].split([',', ']', ')']);
                    let trim = |part: Option<&str>| {
                        part.map(|p| p.trim().trim_matches('"'))
                            .unwrap_or_default()
                            .to_owned()
                    };
                    if trim(parts.next()).eq_ignore_ascii_case("epsg") {
                        code = trim(parts.next()).parse().ok();
                    }
                }
            }
            b']' | b')' if !quoted => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Some(code)
}

/// A name without punctuation and with the year suffixes Esri writes folded to the EPSG spelling.
fn normalised_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let plain = plain.strip_prefix("gcs").unwrap_or(&plain);
    plain
        .replace("wgs1984", "wgs84")
        .replace("etrs1989", "etrs89")
        .replace("nad1983", "nad83")
        .replace("nad1927", "nad27")
}

/// The EPSG code with this (normalised) name. Esri `.prj` files name the system but carry no code
/// and no datum shift, so the name is the only way to apply the shift of, say, the Dutch RD New.
fn code_of_name(name: &str) -> Option<u16> {
    static NAMES: std::sync::OnceLock<std::collections::HashMap<String, u16>> =
        std::sync::OnceLock::new();
    match name {
        "wgs84webmercatorauxiliarysphere" => return Some(3857),
        "britishnationalgrid" => return Some(27700),
        _ => {}
    }
    NAMES
        .get_or_init(|| {
            let mut names = std::collections::HashMap::new();
            for code in 1..=u16::MAX {
                if let Some(definition) = crs_definitions::from_code(code)
                    && let Some(name) = wkt_name(definition.wkt)
                {
                    names.entry(normalised_name(&name)).or_insert(code);
                }
            }
            names
        })
        .get(name)
        .copied()
}

impl Crs {
    /// Reads an OGC or Esri WKT definition (a shapefile `.prj`, a GeoPackage SRS definition): by
    /// its EPSG code, else by its name, else by converting its parameters to PROJ.
    ///
    /// # Errors
    ///
    /// Returns why the definition cannot be used.
    pub fn from_wkt(wkt: &str) -> Result<Self, CrsError> {
        let wkt = wkt.trim_start_matches('\u{feff}').trim();
        let name = wkt
            .get(..wkt.len().min(256))
            .and_then(wkt_name)
            .unwrap_or_else(|| "?".to_owned());
        if wkt.len() > MAX_WKT_BYTES {
            return Err(CrsError::Unrecognised(name));
        }
        let Some(authority) = wkt_authority(wkt) else {
            return Err(CrsError::Unrecognised(name));
        };
        let known = authority
            .filter(|code| crs_definitions::from_code(*code).is_some())
            .or_else(|| code_of_name(&normalised_name(&name)));
        if let Some(code) = known {
            return Self::parse(&format!("EPSG:{code}"));
        }
        let definition =
            proj4wkt::wkt_to_projstring(wkt).map_err(|_| CrsError::Unrecognised(name.clone()))?;
        Self::from_parts(&definition, name.clone(), name, false)
    }

    /// WGS84 longitude/latitude.
    ///
    /// # Panics
    ///
    /// Never: the definition is a constant.
    #[must_use]
    pub fn wgs84() -> Self {
        Self::from_parts(WGS84_PROJ, "EPSG:4326".into(), "WGS 84".into(), true)
            .expect("the WGS84 definition is valid")
    }

    fn from_parts(
        definition: &str,
        label: String,
        name: String,
        is_wgs84: bool,
    ) -> Result<Self, CrsError> {
        let proj =
            Proj::from_proj_string(definition).map_err(|_| CrsError::Unsupported(label.clone()))?;
        let wgs84 =
            Proj::from_proj_string(WGS84_PROJ).map_err(|_| CrsError::Unsupported(label.clone()))?;
        if !proj.has_inverse() {
            return Err(CrsError::Unsupported(label));
        }
        let geographic = proj.is_latlong();
        Ok(Self {
            proj,
            wgs84,
            geographic,
            is_wgs84,
            label,
            name,
        })
    }

    /// Reads an EPSG code in any common notation, `CRS84`, or a `+proj=...` string.
    ///
    /// # Errors
    ///
    /// Returns why the text is not a usable coordinate reference system.
    pub fn parse(text: &str) -> Result<Self, CrsError> {
        let trimmed = text.trim();
        if trimmed.eq_ignore_ascii_case("crs84")
            || trimmed.to_ascii_lowercase().ends_with("crs84")
            || trimmed.eq_ignore_ascii_case("wgs84")
        {
            return Ok(Self::wgs84());
        }
        if trimmed.starts_with('+') {
            return Self::from_parts(trimmed, trimmed.to_owned(), trimmed.to_owned(), false);
        }
        let code = epsg_code(trimmed).ok_or_else(|| CrsError::Unrecognised(trimmed.to_owned()))?;
        if code == 4326 {
            return Ok(Self::wgs84());
        }
        let definition = crs_definitions::from_code(code).ok_or(CrsError::UnknownCode(code))?;
        let name = wkt_name(definition.wkt).unwrap_or_else(|| format!("EPSG:{code}"));
        Self::from_parts(definition.proj4, format!("EPSG:{code}"), name, false)
    }

    /// `EPSG:28992`, or the PROJ string the system was created from.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Human-readable name, for example `Amersfoort / RD New`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether positions are already WGS84 longitude/latitude.
    #[must_use]
    pub fn is_wgs84(&self) -> bool {
        self.is_wgs84
    }

    /// Whether the system uses angles (degrees) rather than metres or feet.
    #[must_use]
    pub fn is_geographic(&self) -> bool {
        self.geographic
    }

    /// Converts WGS84 (longitude, latitude) in degrees to (x, y) in this system.
    #[must_use]
    pub fn from_wgs84(&self, longitude: f64, latitude: f64) -> Option<(f64, f64)> {
        if self.is_wgs84 {
            return Some((longitude, latitude));
        }
        let mut point = (longitude.to_radians(), latitude.to_radians());
        proj4rs::transform::transform(&self.wgs84, &self.proj, &mut point).ok()?;
        if self.geographic {
            point = (point.0.to_degrees(), point.1.to_degrees());
        }
        (point.0.is_finite() && point.1.is_finite()).then_some(point)
    }

    /// Converts (x, y) in this system to WGS84 (longitude, latitude) in degrees.
    #[must_use]
    pub fn to_wgs84(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        if self.is_wgs84 {
            return Some((x, y));
        }
        let mut point = if self.geographic {
            (x.to_radians(), y.to_radians())
        } else {
            (x, y)
        };
        proj4rs::transform::transform(&self.proj, &self.wgs84, &mut point).ok()?;
        let (longitude, latitude) = (point.0.to_degrees(), point.1.to_degrees());
        (longitude.is_finite() && latitude.is_finite()).then_some((longitude, latitude))
    }
}

fn reproject_position(position: &mut Value, crs: &Crs) -> bool {
    let Some(items) = position.as_array_mut() else {
        return false;
    };
    let (Some(x), Some(y)) = (
        items.first().and_then(Value::as_f64),
        items.get(1).and_then(Value::as_f64),
    ) else {
        return false;
    };
    let Some((longitude, latitude)) = crs.to_wgs84(x, y) else {
        return false;
    };
    if let (Some(first), Some(second)) = (
        serde_json::Number::from_f64(longitude),
        serde_json::Number::from_f64(latitude),
    ) {
        items[0] = Value::Number(first);
        items[1] = Value::Number(second);
        return true;
    }
    false
}

fn reproject_coordinates(value: &mut Value, crs: &Crs, failed: &mut usize) {
    let is_position = value
        .as_array()
        .is_some_and(|items| items.len() >= 2 && items.iter().all(Value::is_number));
    if is_position {
        if !reproject_position(value, crs) {
            *failed += 1;
        }
    } else if let Some(items) = value.as_array_mut() {
        for item in items {
            reproject_coordinates(item, crs, failed);
        }
    }
}

/// Converts every position of a GeoJSON value (collection, feature or geometry) to WGS84 in
/// place and returns how many positions could not be converted (they are left as they were).
pub fn reproject_geojson(value: &mut Value, crs: &Crs) -> usize {
    let mut failed = 0;
    reproject_node(value, crs, &mut failed);
    failed
}

fn reproject_node(value: &mut Value, crs: &Crs, failed: &mut usize) {
    let Some(object) = value.as_object_mut() else {
        return;
    };
    if let Some(coordinates) = object.get_mut("coordinates") {
        reproject_coordinates(coordinates, crs, failed);
    }
    for key in ["geometry", "geometries", "features"] {
        match object.get_mut(key) {
            Some(Value::Array(items)) => {
                for item in items {
                    reproject_node(item, crs, failed);
                }
            }
            Some(nested @ Value::Object(_)) => reproject_node(nested, crs, failed),
            _ => {}
        }
    }
}

/// A guess at the coordinate system of a set of (x, y) samples when the file does not say.
#[must_use]
pub fn guess_crs(samples: &[(f64, f64)]) -> Option<&'static str> {
    if samples.is_empty() {
        return None;
    }
    let within = |range: (f64, f64), value: f64| value >= range.0 && value <= range.1;
    if samples
        .iter()
        .all(|&(x, y)| within((-180.0, 180.0), x) && within((-90.0, 90.0), y))
    {
        return Some("EPSG:4326");
    }
    // The Dutch RD New grid is common enough to recognise by its characteristic extent.
    if samples
        .iter()
        .all(|&(x, y)| within((-7_000.0, 300_000.0), x) && within((289_000.0, 629_000.0), y))
    {
        return Some("EPSG:28992");
    }
    None
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn understands_the_common_epsg_notations() {
        for text in [
            "EPSG:28992",
            "epsg:28992",
            "28992",
            "urn:ogc:def:crs:EPSG::28992",
            "urn:ogc:def:crs:EPSG:6.9:28992",
            "http://www.opengis.net/def/crs/EPSG/0/28992",
        ] {
            let crs = Crs::parse(text).unwrap_or_else(|error| panic!("{text}: {error}"));
            assert_eq!(crs.label(), "EPSG:28992", "{text}");
            assert!(crs.name().contains("RD New"), "{}", crs.name());
        }
        assert!(
            Crs::parse("urn:ogc:def:crs:OGC:1.3:CRS84")
                .unwrap()
                .is_wgs84()
        );
        assert!(Crs::parse("EPSG:4326").unwrap().is_wgs84());
        assert!(matches!(
            Crs::parse("nonsense"),
            Err(CrsError::Unrecognised(_))
        ));
        assert!(matches!(
            Crs::parse("EPSG:1"),
            Err(CrsError::UnknownCode(1))
        ));
    }

    const ESRI_RD_NEW: &str = r#"PROJCS["Amersfoort_RD_New",GEOGCS["GCS_Amersfoort",DATUM["D_Amersfoort",SPHEROID["Bessel_1841",6377397.155,299.1528128]],PRIMEM["Greenwich",0.0],UNIT["Degree",0.0174532925199433]],PROJECTION["Double_Stereographic"],PARAMETER["False_Easting",155000.0],PARAMETER["False_Northing",463000.0],PARAMETER["Central_Meridian",5.38763888888889],PARAMETER["Scale_Factor",0.9999079],PARAMETER["Latitude_Of_Origin",52.1561605555556],UNIT["Meter",1.0]]"#;

    #[test]
    fn reads_wkt_by_code_name_or_parameters() {
        let esri = Crs::from_wkt(ESRI_RD_NEW).unwrap();
        assert_eq!(esri.label(), "EPSG:28992");
        let ogc = r#"PROJCS["my grid",GEOGCS["x",DATUM["d",SPHEROID["s",6378137,298.257]]],AUTHORITY["EPSG","3857"]]"#;
        assert_eq!(Crs::from_wkt(ogc).unwrap().label(), "EPSG:3857");
        let wgs = r#"GEOGCS["GCS_WGS_1984",DATUM["D_WGS_1984",SPHEROID["WGS_1984",6378137.0,298.257223563]],PRIMEM["Greenwich",0.0],UNIT["Degree",0.0174532925199433]]"#;
        assert!(Crs::from_wkt(wgs).unwrap().is_wgs84());
        let custom = r#"PROJCS["site grid",GEOGCS["GCS_WGS_1984",DATUM["D_WGS_1984",SPHEROID["WGS_1984",6378137.0,298.257223563]],PRIMEM["Greenwich",0.0],UNIT["Degree",0.0174532925199433]],PROJECTION["Transverse_Mercator"],PARAMETER["False_Easting",500000.0],PARAMETER["False_Northing",0.0],PARAMETER["Central_Meridian",3.0],PARAMETER["Scale_Factor",0.9996],PARAMETER["Latitude_Of_Origin",0.0],UNIT["Meter",1.0]]"#;
        let (longitude, _) = Crs::from_wkt(custom)
            .unwrap()
            .to_wgs84(500_000.0, 5_700_000.0)
            .unwrap();
        assert!((longitude - 3.0).abs() < 1e-6, "{longitude}");
    }

    #[test]
    fn hostile_wkt_is_refused_without_recursing() {
        let deep = format!("PROJCS[\"a\",{}{}]", "X[".repeat(5_000), "]".repeat(5_000));
        assert!(Crs::from_wkt(&deep).is_err());
        assert!(Crs::from_wkt(&"x".repeat(100_000)).is_err());
        for text in ["", "\"", "PROJCS[", "é[é["] {
            assert!(Crs::from_wkt(text).is_err(), "{text}");
        }
    }

    #[test]
    fn converts_the_amersfoort_tower_from_rd_new() {
        // The Onze Lieve Vrouwetoren in Amersfoort is the origin of RD New (155000, 463000);
        // it stands at about 52.155172 N, 5.387206 E.
        let rd = Crs::parse("EPSG:28992").unwrap();
        let (longitude, latitude) = rd.to_wgs84(155_000.0, 463_000.0).unwrap();
        assert!((longitude - 5.3872).abs() < 0.001, "{longitude}");
        assert!((latitude - 52.1552).abs() < 0.001, "{latitude}");
    }

    #[test]
    fn converts_projected_systems_around_the_world() {
        // Web Mercator, UTM 18N (New York) and a Japanese plane system.
        let mercator = Crs::parse("EPSG:3857").unwrap();
        let (longitude, latitude) = mercator.to_wgs84(1_113_194.9, 0.0).unwrap();
        assert!((longitude - 10.0).abs() < 1e-4 && latitude.abs() < 1e-4);
        let utm = Crs::parse("EPSG:32618").unwrap();
        // The Empire State Building: UTM zone 18N 585628 E, 4511322 N.
        let (longitude, latitude) = utm.to_wgs84(585_628.0, 4_511_322.0).unwrap();
        assert!((longitude + 73.9857).abs() < 0.001 && (latitude - 40.7484).abs() < 0.001);
        assert!(
            Crs::parse("EPSG:2451")
                .unwrap()
                .to_wgs84(-8_000.0, -35_000.0)
                .is_some()
        );
    }

    #[test]
    fn geographic_systems_pass_degrees_through_a_datum_shift() {
        let etrs = Crs::parse("EPSG:4258").unwrap();
        let (longitude, latitude) = etrs.to_wgs84(5.0, 52.0).unwrap();
        assert!((longitude - 5.0).abs() < 1e-3 && (latitude - 52.0).abs() < 1e-3);
    }

    #[test]
    fn reprojects_every_position_of_a_feature_collection() {
        let mut value = json!({
            "type": "FeatureCollection",
            "features": [
                {"type": "Feature", "properties": {}, "geometry": {"type": "Point", "coordinates": [155000.0, 463000.0]}},
                {"type": "Feature", "properties": {}, "geometry": {"type": "LineString", "coordinates": [[155000.0, 463000.0], [156000.0, 464000.0]]}},
            ]
        });
        let failed = reproject_geojson(&mut value, &Crs::parse("EPSG:28992").unwrap());
        assert_eq!(failed, 0);
        let first = value
            .pointer("/features/0/geometry/coordinates/0")
            .and_then(Value::as_f64)
            .unwrap();
        assert!((first - 5.3872).abs() < 0.001);
        let last = value
            .pointer("/features/1/geometry/coordinates/1/1")
            .and_then(Value::as_f64)
            .unwrap();
        assert!((last - 52.164).abs() < 0.01);
    }

    #[test]
    fn guesses_wgs84_and_rd_but_not_unrelated_metres() {
        assert_eq!(guess_crs(&[(4.9, 52.3), (5.1, 52.0)]), Some("EPSG:4326"));
        assert_eq!(
            guess_crs(&[(121_000.0, 487_000.0), (155_000.0, 463_000.0)]),
            Some("EPSG:28992")
        );
        assert_eq!(guess_crs(&[(583_960.0, 4_507_523.0)]), None);
        assert_eq!(guess_crs(&[]), None);
    }
}
