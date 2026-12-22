//! Uploads, streamed with bounded memory: one request when the file fits one piece, an upload
//! session (`start`, `append_v2`, `finish`) otherwise.
//!
//! The caller gets one half of a duplex pipe at once; a spawned task reads the other half in
//! [`UPLOAD_CHUNK_BYTES`] pieces. `shutdown()` on the returned writer waits for the real
//! outcome, so a failed upload is a failed `shutdown()`. The `content_hash` of the finished file
//! is compared with the hash of the bytes written.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use fm_vfs::{ProviderWriteStream, VfsError};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use tokio::io::{AsyncReadExt, AsyncWrite, DuplexStream};
use tokio_util::sync::CancellationToken;

use crate::api::{
    DropboxConfig, Metadata, SessionStart, api_arg, bearer, map_failure, send_with_retry,
};
use crate::{ContentHasher, DropboxAccessToken};

/// Bytes sent per request: a multiple of 4 MiB, as Dropbox requires for every piece but the last.
pub const UPLOAD_CHUNK_BYTES: usize = 8 * 1024 * 1024;

const DUPLEX_BUFFER_SIZE: usize = 256 * 1024;

/// Everything one upload needs, resolved before the task starts.
pub(crate) struct UploadJob {
    pub(crate) http: reqwest::Client,
    pub(crate) config: DropboxConfig,
    pub(crate) token: DropboxAccessToken,
    /// The Dropbox path to write.
    pub(crate) path: String,
    /// Replace an existing file (`overwrite`) or refuse (`add`).
    pub(crate) overwrite: bool,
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
                    "the Dropbox upload task ended without reporting a result",
                )))
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

/// Reads until a full piece is held or the writer closed; a short result therefore means the end.
async fn fill(
    reader: &mut DuplexStream,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, VfsError> {
    let mut buffer = Vec::with_capacity(UPLOAD_CHUNK_BYTES.min(1024 * 1024));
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
    Ok(buffer)
}

/// Where a content request goes and what it carries.
struct Call<'a> {
    endpoint: &'a str,
    arg: serde_json::Value,
    body: Vec<u8>,
}

async fn send(job: &UploadJob, call: Call<'_>) -> Result<reqwest::Response, VfsError> {
    let url = job.config.content(call.endpoint);
    let arg = api_arg(&call.arg);
    // Every call here is repeatable: appending at a fixed offset and finishing at a fixed offset
    // are checked by the server, and a single upload either lands or conflicts.
    let response = send_with_retry(
        || {
            job.http
                .post(&url)
                .header(AUTHORIZATION, bearer(&job.token))
                .header("Dropbox-API-Arg", &arg)
                .header(CONTENT_TYPE, "application/octet-stream")
                .body(call.body.clone())
        },
        true,
        &job.config.retry,
        &job.cancellation,
    )
    .await?;
    if response.status().is_success() {
        Ok(response)
    } else {
        Err(map_failure(response, &job.destination_uri).await)
    }
}

fn commit(job: &UploadJob) -> serde_json::Value {
    serde_json::json!({
        "path": job.path,
        "mode": if job.overwrite { "overwrite" } else { "add" },
        "autorename": false,
        "mute": true,
    })
}

fn parse_error() -> VfsError {
    VfsError::Io {
        message: "Dropbox returned a response this provider could not parse".to_owned(),
    }
}

async fn run(job: UploadJob, mut reader: DuplexStream) -> Result<(), VfsError> {
    let mut hasher = ContentHasher::new();
    let mut offset = 0_u64;
    let mut session: Option<String> = None;
    let mut current = fill(&mut reader, &job.cancellation).await?;
    let finished: Metadata = loop {
        // A short piece is the end; after a full one, a peek tells whether anything follows.
        let next = if current.len() < UPLOAD_CHUNK_BYTES {
            Vec::new()
        } else {
            fill(&mut reader, &job.cancellation).await?
        };
        let last = next.is_empty();
        let length = current.len() as u64;
        hasher.update(&current);
        match (&session, last) {
            (None, true) => {
                let response = send(
                    &job,
                    Call {
                        endpoint: "files/upload",
                        arg: commit(&job),
                        body: current,
                    },
                )
                .await?;
                offset += length;
                break response
                    .json::<Metadata>()
                    .await
                    .map_err(|_| parse_error())?;
            }
            (None, false) => {
                let response = send(
                    &job,
                    Call {
                        endpoint: "files/upload_session/start",
                        arg: serde_json::json!({ "close": false }),
                        body: current,
                    },
                )
                .await?;
                let started = response
                    .json::<SessionStart>()
                    .await
                    .map_err(|_| parse_error())?;
                session = Some(started.session_id);
            }
            (Some(id), false) => {
                send(
                    &job,
                    Call {
                        endpoint: "files/upload_session/append_v2",
                        arg: serde_json::json!({
                            "cursor": { "session_id": id, "offset": offset },
                            "close": false,
                        }),
                        body: current,
                    },
                )
                .await?;
            }
            (Some(id), true) => {
                let response = send(
                    &job,
                    Call {
                        endpoint: "files/upload_session/finish",
                        arg: serde_json::json!({
                            "cursor": { "session_id": id, "offset": offset },
                            "commit": commit(&job),
                        }),
                        body: current,
                    },
                )
                .await?;
                offset += length;
                break response
                    .json::<Metadata>()
                    .await
                    .map_err(|_| parse_error())?;
            }
        }
        offset += length;
        current = next;
    };

    if let Some(size) = job.expected_size
        && offset != size
    {
        return Err(VfsError::Io {
            message: format!("wrote {offset} bytes, expected {size}"),
        });
    }
    if let Some(remote) = finished.content_hash.as_deref()
        && !remote.eq_ignore_ascii_case(&hasher.finalize())
    {
        return Err(VfsError::Io {
            message: "the uploaded file's content hash does not match the bytes written".to_owned(),
        });
    }
    Ok(())
}
