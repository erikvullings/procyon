//! Folder and multi-selection downloads as a ZIP built on the fly (task 0527).
//!
//! Nothing is staged: each file is read through its provider and written into the archive as the
//! browser pulls the response, so memory stays bounded and the server needs no temporary space.
//! The archive stores entries without compression (most downloads are already compressed, and
//! it keeps the server's CPU free); a failure part-way aborts the response, so a truncated file
//! is never mistaken for a complete archive.

use std::io::Write;
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::{Extension, Query, State};
use axum::http::{Response, StatusCode, header};
use fm_application::ApplicationError;
use fm_application::media_stream::{MediaOutcome, MediaRangeRequest};
use fm_domain::Location;
use fm_transport_dto::{ApplicationErrorDto, LocationDto};
use serde::Deserialize;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;
use tower_http::request_id::RequestId;
use utoipa::IntoParams;
use zip::write::SimpleFileOptions;

use crate::error::{ApiError, extract_request_id, require_within_roots};
use crate::state::AppState;

/// Query string of the ZIP download route.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct ZipQuery {
    /// JSON array of the `LocationDto`s to include.
    locations: String,
    /// Media token, for requests that cannot set headers.
    #[serde(default)]
    #[allow(dead_code)]
    token: Option<String>,
}

/// Collects what the zip writer emits so the async side can forward it.
#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Sink {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

fn zip_error(error: &impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(error.to_string())
}

/// Streams the selection as `download.zip`.
#[utoipa::path(
    get,
    path = "/api/v1/download/zip",
    operation_id = "downloadZip",
    params(ZipQuery),
    responses(
        (status = 200, description = "The ZIP archive", content_type = "application/zip"),
        (status = 400, description = "Invalid selection", body = ApplicationErrorDto),
        (status = 403, description = "A location is outside the accessible roots", body = ApplicationErrorDto),
    )
)]
pub(crate) async fn download_zip(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    session_id: crate::audit::SessionIdHeader,
    Query(query): Query<ZipQuery>,
) -> Result<Response<Body>, ApiError> {
    let request_id = extract_request_id(&request_id);
    let locations: Vec<LocationDto> = serde_json::from_str(&query.locations).map_err(|error| {
        ApiError::new(
            ApplicationError::InvalidRequest(format!("locations must be a JSON array: {error}")),
            request_id,
        )
    })?;
    if locations.is_empty() {
        return Err(ApiError::new(
            ApplicationError::InvalidRequest("select at least one file or folder".into()),
            request_id,
        ));
    }
    for location in &locations {
        require_within_roots(location, &state.accessible_roots, request_id)?;
    }
    let roots: Vec<Location> = locations.into_iter().map(Into::into).collect();
    let (files, body) = zip_body(&state, &roots)
        .await
        .map_err(|error| ApiError::new(error, request_id))?;
    crate::audit::AuditEvent::new(
        crate::audit::AuditOperation::Download,
        format!("zip of {} item(s), {files} file(s)", roots.len()),
        session_id.0,
    )
    .log();
    attachment(body, "download.zip").map_err(|error| ApiError::new(error, request_id))
}

/// A ZIP of `roots` as a response body built while it is sent, and how many files it holds.
/// The caller has checked that the roots may be read.
pub(crate) async fn zip_body(
    state: &AppState,
    roots: &[Location],
) -> Result<(usize, Body), ApplicationError> {
    let cancellation = CancellationToken::new();
    let entries = state
        .service
        .list_download_entries(roots, &cancellation)
        .await?;
    let files = entries.len();
    let (sender, receiver) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    let guard = cancellation.clone().drop_guard();
    let service = Arc::clone(&state.service);
    tokio::spawn(async move {
        let _guard = guard;
        let outcome = write_archive(&service, entries, &sender, &cancellation).await;
        if let Err(error) = outcome {
            // Surface the failure to the browser as a broken transfer.
            let _ = sender.send(Err(error)).await;
        }
    });
    let body = Body::from_stream(futures::stream::unfold(receiver, |mut receiver| async {
        receiver.recv().await.map(|item| (item, receiver))
    }));
    Ok((files, body))
}

/// A ZIP response the browser saves as `name`.
pub(crate) fn attachment(body: Body, name: &str) -> Result<Response<Body>, ApplicationError> {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/zip")
        .header(
            header::CONTENT_DISPOSITION,
            super::media::attachment_disposition(name),
        )
        .body(body)
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
}

async fn write_archive(
    service: &fm_application::FileManagerService,
    entries: Vec<fm_application::download_tree::DownloadEntry>,
    sender: &tokio::sync::mpsc::Sender<Result<Bytes, std::io::Error>>,
    cancellation: &CancellationToken,
) -> Result<(), std::io::Error> {
    let sink = Sink::default();
    let mut archive = zip::ZipWriter::new_stream(sink.clone());
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        // Sizes are not known up front in stream mode, and a file may pass 4 GiB.
        .large_file(true);
    let flush = |sink: &Sink| {
        let bytes = sink.take();
        async move {
            if bytes.is_empty() {
                return Ok(());
            }
            sender
                .send(Ok(Bytes::from(bytes)))
                .await
                .map_err(|_| std::io::Error::other("the browser stopped the download"))
        }
    };
    for entry in entries {
        archive
            .start_file(entry.archive_path.as_str(), options)
            .map_err(|error| zip_error(&error))?;
        flush(&sink).await?;
        let outcome = service
            .open_media_range(MediaRangeRequest {
                location: entry.location,
                range_header: None,
                max_response_bytes: None,
            })
            .await
            .map_err(|error| zip_error(&error))?;
        let MediaOutcome::Content(mut content) = outcome else {
            continue; // an empty file has no content stream
        };
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            if cancellation.is_cancelled() {
                return Err(std::io::Error::other("cancelled"));
            }
            let read = content.reader.read(&mut buffer).await?;
            if read == 0 {
                break;
            }
            archive.write_all(&buffer[..read])?;
            flush(&sink).await?;
        }
    }
    archive.finish().map_err(|error| zip_error(&error))?;
    flush(&sink).await
}
