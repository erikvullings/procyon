//! Shapefiles: loose `.shp` files with their sidecars next to them (also inside an archive being
//! browsed), or a zip holding them.

use std::sync::Arc;

use fm_domain::{EntryId, EntryKind, Location};
use fm_geo::{
    GeoDocument, GeoMessage, Limits, ShapefileParts, ShapefileZip, codes, read_shapefile,
};
use fm_transport_dto::GeoLayerDto;
use fm_vfs::{EntryRef, FileSystemProvider};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use super::{GisRequest, GisSource, LayerChoice, damaged};
use crate::error::ApplicationError;
use crate::media::geo_files::MAX_GEO_FILE_BYTES;

/// Largest `.shp`, `.shx` or `.dbf` read.
const MAX_PART_BYTES: u64 = 128 * 1024 * 1024;
const MAX_TEXT_PART_BYTES: u64 = 64 * 1024;

fn too_large(max: u64) -> GeoMessage {
    GeoMessage::new(codes::GIS_TOO_LARGE, "the file is too large to open").with("max", max)
}

async fn read_capped(
    provider: &Arc<dyn FileSystemProvider>,
    entry: &EntryRef,
    cap: u64,
    cancellation: &CancellationToken,
) -> Result<Result<Vec<u8>, GeoMessage>, ApplicationError> {
    if provider.file_size(entry, cancellation.clone()).await? > cap {
        return Ok(Err(too_large(cap)));
    }
    let mut bytes = Vec::new();
    provider
        .open_read(entry, cancellation.clone())
        .await?
        .take(cap + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
    Ok(if bytes.len() as u64 > cap {
        Err(too_large(cap))
    } else {
        Ok(bytes)
    })
}

/// The file beside `shp` with another extension, in the case the `.shp` uses or the other one.
/// Only regular files count: a link could point outside what the caller was allowed to read.
async fn sidecar(
    provider: &Arc<dyn FileSystemProvider>,
    shp: &Location,
    extension: &str,
    cap: u64,
    cancellation: &CancellationToken,
) -> Result<Result<Option<Vec<u8>>, GeoMessage>, ApplicationError> {
    let Some((stem, own)) = shp.uri.rsplit_once('.') else {
        return Ok(Ok(None));
    };
    let upper = extension.to_ascii_uppercase();
    let mut names = [extension, upper.as_str()];
    if own.chars().all(|c| !c.is_ascii_lowercase()) {
        names.reverse();
    }
    for name in names {
        let location = Location {
            provider_id: shp.provider_id.clone(),
            uri: format!("{stem}.{name}"),
        };
        let entry = EntryRef {
            id: EntryId::new(),
            location,
        };
        if provider
            .inspect(&entry, cancellation.clone())
            .await
            .is_ok_and(|summary| summary.kind == EntryKind::File)
        {
            return Ok(read_capped(provider, &entry, cap, cancellation)
                .await?
                .map(Some));
        }
    }
    Ok(Ok(None))
}

struct Files {
    shp: Vec<u8>,
    sidecars: [Option<Vec<u8>>; 4],
}

pub(super) async fn load(
    provider: &Arc<dyn FileSystemProvider>,
    entry: &EntryRef,
    request: GisRequest,
    cancellation: CancellationToken,
) -> Result<Result<GisSource, GeoMessage>, ApplicationError> {
    let zipped = entry.location.uri.to_ascii_lowercase().ends_with(".zip");
    let cap = if zipped {
        MAX_GEO_FILE_BYTES
    } else {
        MAX_PART_BYTES
    };
    let bytes = match read_capped(provider, entry, cap, &cancellation).await? {
        Ok(bytes) => bytes,
        Err(message) => return Ok(Err(message)),
    };
    if zipped {
        return tokio::task::spawn_blocking(move || read_zip(&bytes, &request))
            .await
            .map_err(|_| ApplicationError::Internal);
    }
    let mut files = Files {
        shp: bytes,
        sidecars: [None, None, None, None],
    };
    let wanted = [
        ("shx", MAX_PART_BYTES),
        ("dbf", MAX_PART_BYTES),
        ("prj", MAX_TEXT_PART_BYTES),
        ("cpg", MAX_TEXT_PART_BYTES),
    ];
    for (slot, (extension, cap)) in files.sidecars.iter_mut().zip(wanted) {
        match sidecar(provider, &entry.location, extension, cap, &cancellation).await? {
            Ok(bytes) => *slot = bytes,
            Err(message) => return Ok(Err(message)),
        }
    }
    tokio::task::spawn_blocking(move || {
        let [shx, dbf, prj, cpg] = &files.sidecars;
        let parts = ShapefileParts {
            shp: &files.shp,
            shx: shx.as_deref(),
            dbf: dbf.as_deref(),
            prj: prj.as_deref(),
            cpg: cpg.as_deref(),
        };
        read_shapefile(parts, request.limits).map(|document| GisSource {
            document,
            layers: Vec::new(),
            layer: None,
            viewport_query: false,
        })
    })
    .await
    .map_err(|_| ApplicationError::Internal)
}

fn read_zip(bytes: &[u8], request: &GisRequest) -> Result<GisSource, GeoMessage> {
    let mut archive = ShapefileZip::open(bytes)?;
    let names = archive.layers();
    let chosen: Vec<usize> = match &request.layer {
        LayerChoice::First => vec![0],
        LayerChoice::All => (0..names.len()).collect(),
        LayerChoice::Named(name) => {
            vec![names.iter().position(|n| n == name).ok_or_else(|| {
                GeoMessage::new(
                    codes::GIS_UNKNOWN_LAYER,
                    format!("there is no layer '{name}'"),
                )
                .with("name", name)
            })?]
        }
    };
    let mut limits: Limits = request.limits;
    let mut merged: Option<GeoDocument> = None;
    for index in &chosen {
        let document = archive.read(*index, limits)?;
        limits.max_features -= document.features.len().min(limits.max_features);
        match &mut merged {
            Some(merged) => merged.append(document),
            None => merged = Some(document),
        }
    }
    Ok(GisSource {
        document: merged.ok_or_else(|| damaged("no layer"))?,
        layer: (chosen.len() == 1).then(|| names[chosen[0]].clone()),
        layers: names
            .into_iter()
            .map(|name| GeoLayerDto {
                name,
                feature_count: None,
            })
            .collect(),
        viewport_query: false,
    })
}
