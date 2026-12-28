//! GIS files that need more than their own bytes to read (task 0532): GeoPackage needs the SQLite
//! engine, a Shapefile its sidecar files and FlatGeobuf random access. Parsing is in `fm-geo`; this module gets the data out of the VFS within bounds.
//!
//! Problems with the file itself come back as a [`GeoMessage`], so the viewer can still offer the
//! raw view; only provider failures are application errors.

mod flatgeobuf;
mod gpkg;
mod shapefile;

use fm_domain::{EntryId, Location};
use fm_geo::{GeoDocument, GeoMessage, Limits, codes};
use fm_transport_dto::GeoLayerDto;
use fm_vfs::{EntryRef, ProviderCapabilities, ProviderRegistry};
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;

/// Which layer of a multi-layer file to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LayerChoice {
    /// The first layer (what the viewer shows when opening).
    First,
    Named(String),
    /// Every layer in one collection (conversion).
    All,
}

impl LayerChoice {
    pub(crate) fn from_request(layer: Option<String>) -> Self {
        layer.map_or(Self::First, Self::Named)
    }
}

/// A read GIS file.
#[derive(Debug)]
pub(crate) struct GisSource {
    pub(crate) document: GeoDocument,
    pub(crate) layers: Vec<GeoLayerDto>,
    pub(crate) layer: Option<String>,
    /// Reading again with the bounds of the view shows other features.
    pub(crate) viewport_query: bool,
}

/// What to read.
#[derive(Debug, Clone)]
pub(crate) struct GisRequest {
    pub(crate) layer: LayerChoice,
    pub(crate) limits: Limits,
    /// West, south, east, north of the view, for files with a spatial index.
    pub(crate) bounds: Option<[f64; 4]>,
}

/// The format identifier when `location` names a file this module reads.
pub(crate) fn gis_format(location: &Location) -> Option<&'static str> {
    let name = location.name().ok()?.to_ascii_lowercase();
    match name.rsplit_once('.')?.1 {
        "gpkg" => Some("gpkg"),
        "fgb" => Some("fgb"),
        "shp" => Some("shp"),
        // A zip is read only for the shapefile it may hold.
        "zip" => Some("zip"),
        _ => None,
    }
}

pub(crate) fn damaged(detail: impl std::fmt::Display) -> GeoMessage {
    let detail = detail.to_string();
    GeoMessage::new(
        codes::GIS_DAMAGED,
        format!("the file is damaged or not readable: {detail}"),
    )
    .with("detail", detail)
}

/// Reads the file at `location`, whose format [`gis_format`] recognised.
pub(crate) async fn load_gis(
    providers: &ProviderRegistry,
    location: &Location,
    request: GisRequest,
    cancellation: CancellationToken,
) -> Result<Result<GisSource, GeoMessage>, ApplicationError> {
    let provider = providers.resolve(location)?;
    provider
        .capabilities_for(location)?
        .require(ProviderCapabilities::READ)?;
    let entry = EntryRef {
        id: EntryId::new(),
        location: location.clone(),
    };
    match gis_format(location) {
        Some("gpkg") => gpkg::load(&provider, &entry, request, cancellation).await,
        Some("fgb") => flatgeobuf::load(&provider, &entry, request, cancellation).await,
        _ => shapefile::load(&provider, &entry, request, cancellation).await,
    }
}
