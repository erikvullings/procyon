//! Collects the features of a binary GIS source into a [`GeoDocument`]: reprojection to WGS84,
//! bounds, display limits and the counts of what could not be represented.

use serde_json::{Map, Value, json};

use crate::crs::{Crs, reproject_geojson};
use crate::message::{GeoMessage, codes};
use crate::model::{Bounds, GeoDocument, GeoFormat, GeoIssue, Limits};

/// Memory, roughly, that the attributes of all features of one layer may take.
#[must_use]
pub fn property_budget(limits: Limits) -> usize {
    let megabytes = if limits.lossless { 256 } else { 64 };
    megabytes * 1024 * 1024
}

/// Charges one attribute against a [`property_budget`].
pub fn charge_property(budget: &mut usize, name: &str, value: &Value) {
    let text = value.as_str().map_or(0, str::len);
    *budget = budget.saturating_sub(name.len() + 32 + text);
}

/// Accumulates features up to the limits.
pub struct FeatureSet<'a> {
    limits: Limits,
    /// Converts positions to WGS84; `None` keeps them as stored.
    crs: Option<&'a Crs>,
    features: Vec<Value>,
    positions: usize,
    bounds: Option<Bounds>,
    full: bool,
    skipped_geometry: usize,
    failed_positions: usize,
    warnings: Vec<GeoIssue>,
}

fn visit_positions(value: &Value, visit: &mut impl FnMut(f64, f64)) {
    if let Some(items) = value.as_array() {
        match (
            items.first().and_then(Value::as_f64),
            items.get(1).and_then(Value::as_f64),
        ) {
            (Some(x), Some(y)) => visit(x, y),
            _ => items.iter().for_each(|item| visit_positions(item, visit)),
        }
    } else if let Some(object) = value.as_object() {
        for key in ["coordinates", "geometries"] {
            if let Some(nested) = object.get(key) {
                visit_positions(nested, visit);
            }
        }
    }
}

impl<'a> FeatureSet<'a> {
    /// An empty set.
    #[must_use]
    pub fn new(limits: Limits, crs: Option<&'a Crs>) -> Self {
        Self {
            limits,
            crs: crs.filter(|crs| !crs.is_wgs84()),
            features: Vec::new(),
            positions: 0,
            bounds: None,
            full: false,
            skipped_geometry: 0,
            failed_positions: 0,
            warnings: Vec::new(),
        }
    }

    /// Whether the limits are reached, so reading more features is pointless.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Positions still allowed.
    #[must_use]
    pub fn remaining_positions(&self) -> usize {
        self.limits.max_positions.saturating_sub(self.positions)
    }

    /// Notes a feature whose geometry could not be decoded.
    pub fn skip_geometry(&mut self) {
        self.skipped_geometry += 1;
    }

    /// Adds a warning.
    pub fn warn(&mut self, message: GeoMessage) {
        self.warnings.push(GeoIssue::new("", message));
    }

    /// Marks the set as cut short by a limit of the reader.
    pub fn mark_full(&mut self) {
        self.full = true;
    }

    /// Adds a feature; returns `false` once the limits are reached.
    pub fn push(&mut self, geometry: Option<Value>, properties: Map<String, Value>) -> bool {
        self.push_with_id(None, geometry, properties)
    }

    /// Adds a feature that the source can identify again.
    pub fn push_with_id(
        &mut self,
        id: Option<u64>,
        geometry: Option<Value>,
        properties: Map<String, Value>,
    ) -> bool {
        if self.full || self.features.len() >= self.limits.max_features {
            self.full = true;
            return false;
        }
        let mut geometry = geometry.unwrap_or(Value::Null);
        if let Some(crs) = self.crs {
            let failed = reproject_geojson(&mut geometry, crs);
            self.failed_positions += failed;
            // A converted file must never hold stored coordinates as longitude/latitude.
            if failed > 0 && self.limits.lossless {
                geometry = Value::Null;
            }
        }
        let mut count = 0;
        let mut bounds = self.bounds;
        visit_positions(&geometry, &mut |x, y| {
            count += 1;
            // Unconverted or damaged positions must not blow up the extent of the map.
            if (-180.0..=180.0).contains(&x) && (-90.0..=90.0).contains(&y) {
                bounds = Some(match bounds {
                    None => [x, y, x, y],
                    Some([w, s, e, n]) => [w.min(x), s.min(y), e.max(x), n.max(y)],
                });
            }
        });
        if self.positions + count > self.limits.max_positions {
            self.full = true;
            return false;
        }
        self.positions += count;
        self.bounds = bounds;
        let mut feature = json!({
            "type": "Feature",
            "geometry": geometry,
            "properties": properties,
        });
        if let Some(id) = id {
            feature["id"] = id.into();
        }
        self.features.push(feature);
        true
    }

    /// The document; `total` is the number of features in the source, when known.
    #[must_use]
    pub fn finish(mut self, format: GeoFormat, total: Option<usize>) -> GeoDocument {
        if self.skipped_geometry > 0 {
            let message = GeoMessage::new(
                codes::GIS_GEOMETRY_SKIPPED,
                format!(
                    "{} feature(s) have no readable geometry",
                    self.skipped_geometry
                ),
            )
            .with("count", self.skipped_geometry);
            self.warn(message);
        }
        if self.failed_positions > 0 {
            let message = GeoMessage::new(
                codes::GIS_POSITIONS_FAILED,
                format!(
                    "{} position(s) could not be converted to longitude/latitude",
                    self.failed_positions
                ),
            )
            .with("count", self.failed_positions);
            self.warn(message);
        }
        let kept = self.features.len();
        let total_features = total.unwrap_or(kept).max(kept);
        GeoDocument {
            format,
            total_features,
            truncated: self.full || total_features > kept,
            features: self.features,
            bounds: self.bounds,
            warnings: self.warnings,
            skipped: Vec::new(),
            tracks: Vec::new(),
            resources: std::collections::BTreeMap::new(),
            overlays: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_at_the_limits_and_reports_the_extent() {
        let limits = Limits {
            max_features: 2,
            max_positions: 3,
            lossless: false,
        };
        let mut set = FeatureSet::new(limits, None);
        let point = |x: f64| Some(json!({"type": "Point", "coordinates": [x, 1.0]}));
        assert!(set.push(point(1.0), Map::new()));
        assert!(set.push(point(3.0), Map::new()));
        assert!(!set.push(point(9.0), Map::new()));
        let document = set.finish(GeoFormat::GeoPackage, Some(10));
        assert_eq!(document.bounds, Some([1.0, 1.0, 3.0, 1.0]));
        assert_eq!((document.total_features, document.truncated), (10, true));
    }

    #[test]
    fn a_conversion_never_keeps_positions_that_could_not_be_reprojected() {
        // A position far outside the disc an orthographic projection can invert.
        let crs = Crs::parse("+proj=ortho +lat_0=0 +lon_0=0 +ellps=sphere").expect("ortho");
        let point = json!({"type": "Point", "coordinates": [1e8, 1e8]});
        for lossless in [true, false] {
            let limits = Limits {
                lossless,
                ..Limits::default()
            };
            let mut set = FeatureSet::new(limits, Some(&crs));
            set.push(Some(point.clone()), Map::new());
            let document = set.finish(GeoFormat::Shapefile, None);
            assert_eq!(document.warnings[0].code, codes::GIS_POSITIONS_FAILED);
            assert_eq!(document.features[0]["geometry"].is_null(), lossless);
        }
    }
}
