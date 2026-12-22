//! Resumable uploads (`uploadType=resumable`), streamed with bounded memory.
//!
//! The caller gets one half of a duplex pipe at once; a spawned task reads the other half in
//! [`UPLOAD_CHUNK_BYTES`] pieces and sends each as one `Content-Range` request. `shutdown()` on
//! the returned writer waits for the real outcome, so a failed upload is a failed `shutdown()`
//! and never a success-shaped background failure. The server's `md5Checksum` is compared with the
//! digest of the bytes that were written (task 0509, "verify uploads").

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use fm_vfs::{ProviderWriteStream, VfsError};
use md5::{Digest, Md5};
use reqwest::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, LOCATION};
use tokio::io::{AsyncReadExt, AsyncWrite, DuplexStream};
use tokio_util::sync::CancellationToken;

use crate::DriveAccessToken;
use crate::api::{DriveConfig, DriveFile, bearer, map_status, send_with_retry};

/// Bytes sent per request: a multiple of 256 KiB, as Drive requires for all but the last piece.
pub const UPLOAD_CHUNK_BYTES: usize = 8 * 1024 * 1024;

const DUPLEX_BUFFER_SIZE: usize = 256 * 1024;

/// Everything one upload needs, resolved before the task starts.
pub(crate) struct UploadJob {
    pub(crate) http: reqwest::Client,
    pub(crate) config: DriveConfig,
    pub(crate) token: DriveAccessToken,
    /// `POST` to create a file, `PATCH` to replace the content of an existing one.
    pub(crate) start_method: reqwest::Method,
    pub(crate) start_url: String,
    pub(crate) metadata: serde_json::Value,
    pub(crate) expected_size: Option<u64>,
    pub(crate) cancellation: CancellationToken,
    /// The caller-facing location, for error messages.
    pub(crate) destination_uri: String,
}

/// Starts the upload and returns the writer half.
pub(crate) fn spawn(job: UploadJob) -> ProviderWriteStream {
    let (writer, reader) = tokio::io::duplex(DUPLEX_BUFFER_SIZE);
    let (result_tx, result_rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _ = result_tx.send(run(job, reader).await);
    });
    Box::pin(ResultAwareWriter {
        inner: writer,
        outcome: Some(result_rx),
    })
}

struct ResultAwareWriter {
    inner: DuplexStream,
    outcome: Option<tokio::sync::oneshot::Receiver<Result<(), VfsError>>>,
}

impl AsyncWrite for ResultAwareWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.get_mut().inner).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        if Pin::new(&mut this.inner).poll_shutdown(cx).is_pending() {
            return Poll::Pending;
        }
        let Some(receiver) = this.outcome.as_mut() else {
            return Poll::Ready(Ok(()));
        };
        match Pin::new(receiver).poll(cx) {
            Poll::Ready(Ok(Ok(()))) => {
                this.outcome = None;
                Poll::Ready(Ok(()))
            }
            Poll::Ready(Ok(Err(error))) => {
                this.outcome = None;
                Poll::Ready(Err(std::io::Error::other(error)))
            }
            Poll::Ready(Err(_)) => {
                this.outcome = None;
                Poll::Ready(Err(std::io::Error::other(
                    "the Google Drive upload task ended without reporting a result",
                )))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

/// Reads until `buffer` is full or the writer closed; a short result therefore means the end.
async fn fill(
    reader: &mut DuplexStream,
    buffer: &mut Vec<u8>,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    buffer.clear();
    let mut piece = vec![0_u8; 64 * 1024];
    while buffer.len() < UPLOAD_CHUNK_BYTES {
        let wanted = piece.len().min(UPLOAD_CHUNK_BYTES - buffer.len());
        let read = tokio::select! {
            () = cancellation.cancelled() => return Err(VfsError::Cancelled),
            result = reader.read(&mut piece[..wanted]) => result.map_err(|error| VfsError::Io {
                message: error.to_string(),
            })?,
        };
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&piece[..read]);
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn run(job: UploadJob, mut reader: DuplexStream) -> Result<(), VfsError> {
    let UploadJob {
        http,
        config,
        token,
        start_method,
        start_url,
        metadata,
        expected_size,
        cancellation,
        destination_uri,
    } = job;

    // 1. Open the session. Creating one is not repeatable after a dropped connection.
    let body = serde_json::to_vec(&metadata).map_err(|_| VfsError::Io {
        message: "could not encode the upload metadata".to_owned(),
    })?;
    let response = send_with_retry(
        || {
            let mut request = http
                .request(start_method.clone(), &start_url)
                .header(AUTHORIZATION, bearer(&token))
                .header(CONTENT_TYPE, "application/json; charset=UTF-8")
                .body(body.clone());
            if let Some(size) = expected_size {
                request = request.header("X-Upload-Content-Length", size);
            }
            request
        },
        false,
        &config.retry,
        &cancellation,
    )
    .await?;
    if !response.status().is_success() {
        return Err(map_status(response.status(), &destination_uri));
    }
    let session = response
        .headers()
        .get(LOCATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .ok_or_else(|| VfsError::Io {
            message: "Google Drive did not return an upload session".to_owned(),
        })?;
    // The session URL is opaque; the token only goes where it points at the API host.
    let send_token = config.is_api_origin(&session);

    // 2. Send the content piece by piece.
    let mut digest = Md5::new();
    let mut offset = 0_u64;
    let mut pending = Vec::with_capacity(UPLOAD_CHUNK_BYTES);
    fill(&mut reader, &mut pending, &cancellation).await?;
    let finished: DriveFile = loop {
        let length = pending.len() as u64;
        let is_last = pending.len() < UPLOAD_CHUNK_BYTES;
        let end = offset + length;
        let total = if is_last {
            end.to_string()
        } else {
            expected_size.map_or_else(|| "*".to_owned(), |size| size.to_string())
        };
        let range = if length == 0 {
            format!("bytes */{total}")
        } else {
            format!("bytes {offset}-{}/{total}", end - 1)
        };
        digest.update(&pending);
        let response = send_with_retry(
            || {
                let mut request = http
                    .put(&session)
                    .header("Content-Range", &range)
                    .header(CONTENT_LENGTH, length)
                    .body(pending.clone());
                if send_token {
                    request = request.header(AUTHORIZATION, bearer(&token));
                }
                request
            },
            true,
            &config.retry,
            &cancellation,
        )
        .await?;
        let status = response.status();
        if status == reqwest::StatusCode::PERMANENT_REDIRECT && !is_last {
            offset = end;
            fill(&mut reader, &mut pending, &cancellation).await?;
            continue;
        }
        if !status.is_success() {
            return Err(map_status(status, &destination_uri));
        }
        let file = response
            .json::<DriveFile>()
            .await
            .map_err(|_| VfsError::Io {
                message: "Google Drive returned an upload result this provider could not parse"
                    .to_owned(),
            })?;
        offset = end;
        if !is_last {
            // The server saw the declared total and finished early: nothing may follow.
            fill(&mut reader, &mut pending, &cancellation).await?;
            if !pending.is_empty() {
                return Err(VfsError::Io {
                    message: "more bytes were written than the declared size".to_owned(),
                });
            }
        }
        break file;
    };

    if let Some(size) = expected_size
        && offset != size
    {
        return Err(VfsError::Io {
            message: format!("wrote {offset} bytes, expected {size}"),
        });
    }
    if let Some(remote) = finished.md5_checksum.as_deref()
        && !remote.eq_ignore_ascii_case(&hex(&digest.finalize()))
    {
        return Err(VfsError::Io {
            message: "the uploaded file's checksum does not match the bytes written".to_owned(),
        });
    }
    Ok(())
}
