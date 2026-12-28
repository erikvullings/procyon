//! FlatGeobuf files. A local file is read through its spatial index without loading it; a file of
//! another provider is read into memory within the usual cap.

use std::io::Cursor;
use std::sync::Arc;

use fm_geo::{GeoMessage, codes, read_fgb};
use fm_vfs::{EntryRef, FileSystemProvider};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use super::{GisRequest, GisSource, damaged};
use crate::error::ApplicationError;
use crate::media::geo_files::MAX_GEO_FILE_BYTES;

enum Input {
    File(std::path::PathBuf, u64),
    Memory(Vec<u8>),
}

pub(super) async fn load(
    provider: &Arc<dyn FileSystemProvider>,
    entry: &EntryRef,
    request: GisRequest,
    cancellation: CancellationToken,
) -> Result<Result<GisSource, GeoMessage>, ApplicationError> {
    let size = provider.file_size(entry, cancellation.clone()).await?;
    let native = entry
        .location
        .to_native_path()
        .ok()
        .filter(|_| entry.location.provider_id.as_str() == "local");
    let input = if let Some(path) = native {
        Input::File(path, size)
    } else {
        if size > MAX_GEO_FILE_BYTES {
            return Ok(Err(GeoMessage::new(
                codes::GIS_TOO_LARGE,
                "the file is too large to open",
            )
            .with("max", MAX_GEO_FILE_BYTES)));
        }
        let mut bytes = Vec::new();
        provider
            .open_read(entry, cancellation)
            .await?
            .take(MAX_GEO_FILE_BYTES)
            .read_to_end(&mut bytes)
            .await
            .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?;
        Input::Memory(bytes)
    };
    tokio::task::spawn_blocking(move || {
        let read = match input {
            Input::File(path, size) => {
                let file = std::fs::File::open(path).map_err(damaged)?;
                read_fgb(file, size, request.bounds, request.limits)
            }
            Input::Memory(bytes) => {
                let size = bytes.len() as u64;
                read_fgb(Cursor::new(bytes), size, request.bounds, request.limits)
            }
        }?;
        Ok(GisSource {
            document: read.document,
            layers: Vec::new(),
            layer: None,
            viewport_query: read.viewport_query,
        })
    })
    .await
    .map_err(|_| ApplicationError::Internal)
}
