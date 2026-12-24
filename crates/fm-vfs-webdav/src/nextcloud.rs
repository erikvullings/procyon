//! Nextcloud/ownCloud chunked uploads (task 0508).
//!
//! A single `PUT` of a large file fails behind proxies with a body limit and on servers with an
//! upload limit. Nextcloud's chunked upload v2 sends the file as numbered chunks into an upload
//! folder and then `MOVE`s the assembled `.file` to its destination, so no request is larger than
//! one chunk and a chunk that was lost can be sent again on its own.

use md5::{Digest as _, Md5};
use reqwest::{Method, StatusCode};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::provider::{WebDavConnectionParameters, map_reqwest, map_status};
use crate::xml::parse_multistatus;
use fm_vfs::VfsError;

/// Files at least this large are uploaded in chunks when the server supports it.
pub(crate) const CHUNKED_THRESHOLD: u64 = 50 * 1024 * 1024;
/// Size of one chunk.
pub(crate) const CHUNK_SIZE: usize = 10 * 1024 * 1024;
/// How often one chunk is tried before the upload is given up.
const CHUNK_ATTEMPTS: u32 = 3;

/// Where a Nextcloud-style server keeps its files and chunked uploads, read from a base URL such
/// as `https://cloud.example/remote.php/dav/files/erik`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NextcloudLayout {
    /// The server's root, ahead of `remote.php` (a Nextcloud may live below a path prefix).
    root: Url,
    user: String,
}

impl NextcloudLayout {
    /// The layout a base URL implies, or `None` when it does not look like Nextcloud's.
    pub(crate) fn from_base_url(base_url: &str) -> Option<Self> {
        let url = Url::parse(base_url).ok()?;
        let segments: Vec<&str> = url.path_segments()?.collect();
        let at = segments.windows(4).position(|window| {
            window[..3] == ["remote.php", "dav", "files"] && !window[3].is_empty()
        })?;
        let user = percent_encoding::percent_decode_str(segments[at + 3])
            .decode_utf8()
            .ok()?
            .into_owned();
        let mut root = url.clone();
        root.set_path(&format!("/{}", segments[..at].join("/")));
        root.set_query(None);
        Some(Self { root, user })
    }

    /// `status.php`, which names the product without authentication.
    pub(crate) fn status_url(&self) -> Url {
        self.child(&["status.php"])
    }

    /// The upload folder (or, with `tail`, something inside it) of one chunked upload.
    fn upload_url(&self, tail: &[&str]) -> Url {
        let mut segments = vec!["remote.php", "dav", "uploads", self.user.as_str()];
        segments.extend_from_slice(tail);
        self.child(&segments)
    }

    fn child(&self, segments: &[&str]) -> Url {
        let mut url = self.root.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty();
            path.extend(segments);
        }
        url
    }
}

/// Whether the server behind `layout` is a Nextcloud or ownCloud (`status.php` names it).
pub(crate) async fn is_nextcloud(client: &reqwest::Client, layout: &NextcloudLayout) -> bool {
    let Ok(response) = client.get(layout.status_url()).send().await else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    let Ok(text) = response.text().await else {
        return false;
    };
    let lower = text.to_ascii_lowercase();
    lower.contains("\"installed\"") && (lower.contains("nextcloud") || lower.contains("owncloud"))
}

/// Everything one chunked upload needs.
pub(crate) struct ChunkedUpload<'a> {
    pub(crate) client: &'a reqwest::Client,
    pub(crate) parameters: &'a WebDavConnectionParameters,
    pub(crate) layout: &'a NextcloudLayout,
    /// The file's URL in the files collection.
    pub(crate) destination: Url,
    pub(crate) destination_uri: &'a str,
    /// Bytes the caller promised to write.
    pub(crate) total: u64,
    pub(crate) modified_unix_seconds: Option<i64>,
    pub(crate) cancellation: &'a CancellationToken,
}

impl ChunkedUpload<'_> {
    fn request(&self, method: Method, url: Url) -> reqwest::RequestBuilder {
        self.client
            .request(method, url)
            .basic_auth(&self.parameters.username, Some(&self.parameters.password))
            .header("OC-Total-Length", self.total.to_string())
    }

    /// Reads `reader` to its end, sending it in chunks, then assembles the destination. A failed
    /// upload removes its folder again.
    pub(crate) async fn run<R: AsyncRead + Unpin>(self, mut reader: R) -> Result<(), VfsError> {
        let id = format!("procyon-{}", uuid::Uuid::new_v4().simple());
        let folder = self.layout.upload_url(&[&id]);
        let outcome = self.upload(&mut reader, &id, &folder).await;
        if outcome.is_err() {
            // Best effort: a folder left behind only costs the server some space.
            let _ = self
                .client
                .delete(folder)
                .basic_auth(&self.parameters.username, Some(&self.parameters.password))
                .send()
                .await;
        }
        outcome
    }

    async fn upload<R: AsyncRead + Unpin>(
        &self,
        reader: &mut R,
        id: &str,
        folder: &Url,
    ) -> Result<(), VfsError> {
        let destination = self.destination.as_str();
        let made = self
            .request(mkcol(), folder.clone())
            .header("Destination", destination)
            .send()
            .await
            .map_err(map_reqwest)?;
        if !made.status().is_success() {
            return Err(map_status(made.status(), self.destination_uri));
        }

        let mut checksum = Md5::new();
        let mut sent: u64 = 0;
        let mut number: u32 = 1;
        loop {
            let chunk = read_chunk(reader, self.cancellation).await?;
            if chunk.is_empty() {
                break;
            }
            checksum.update(&chunk);
            sent += chunk.len() as u64;
            if sent > self.total {
                return Err(VfsError::Io {
                    message: format!(
                        "more than the promised {} bytes were written to a chunked upload",
                        self.total
                    ),
                });
            }
            self.send_chunk(id, number, chunk).await?;
            number += 1;
        }
        if sent != self.total {
            return Err(VfsError::Io {
                message: format!(
                    "a chunked upload was promised {} bytes but received {sent}",
                    self.total
                ),
            });
        }

        let digest: String = checksum
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let mut assemble = self
            .request(move_method(), self.layout.upload_url(&[id, ".file"]))
            .header("Destination", destination)
            .header("OC-Checksum", format!("MD5:{digest}"));
        if let Some(modified) = self.modified_unix_seconds {
            assemble = assemble.header("X-OC-Mtime", modified);
        }
        let assembled = assemble.send().await.map_err(map_reqwest)?;
        if assembled.status().is_success() {
            Ok(())
        } else {
            Err(map_status(assembled.status(), self.destination_uri))
        }
    }

    /// Sends one chunk. After a failed attempt the upload folder is listed first: a chunk the
    /// server already holds in full (the answer was lost, not the chunk) is not sent again.
    async fn send_chunk(&self, id: &str, number: u32, chunk: Vec<u8>) -> Result<(), VfsError> {
        let name = format!("{number:05}");
        let url = self.layout.upload_url(&[id, &name]);
        let mut last = VfsError::Io {
            message: "the chunk was not sent".to_owned(),
        };
        for attempt in 1..=CHUNK_ATTEMPTS {
            if attempt > 1 && self.server_holds(id, &name, chunk.len() as u64).await {
                return Ok(());
            }
            if self.cancellation.is_cancelled() {
                return Err(VfsError::Cancelled);
            }
            let sent = self
                .request(Method::PUT, url.clone())
                .header("Destination", self.destination.as_str())
                .body(chunk.clone())
                .send()
                .await;
            match sent {
                Ok(response) if response.status().is_success() => return Ok(()),
                Ok(response)
                    if response.status().is_client_error()
                        && response.status() != StatusCode::REQUEST_TIMEOUT =>
                {
                    return Err(map_status(response.status(), self.destination_uri));
                }
                Ok(response) => last = map_status(response.status(), self.destination_uri),
                Err(error) => last = map_reqwest(error),
            }
        }
        Err(last)
    }

    /// Whether the upload folder already holds chunk `name` with all `length` bytes.
    async fn server_holds(&self, id: &str, name: &str, length: u64) -> bool {
        let Ok(response) = self
            .client
            .request(propfind(), self.layout.upload_url(&[id]))
            .basic_auth(&self.parameters.username, Some(&self.parameters.password))
            .header("Depth", "1")
            .send()
            .await
        else {
            return false;
        };
        let Ok(body) = response.bytes().await else {
            return false;
        };
        parse_multistatus(&body).is_ok_and(|entries| {
            entries.iter().any(|entry| {
                !entry.is_collection
                    && entry
                        .href
                        .trim_end_matches('/')
                        .ends_with(&format!("/{name}"))
                    && entry.content_length == Some(length)
            })
        })
    }
}

/// Reads up to one chunk; fewer bytes mean the end of the stream.
async fn read_chunk<R: AsyncRead + Unpin>(
    reader: &mut R,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, VfsError> {
    let mut chunk = vec![0_u8; CHUNK_SIZE];
    let mut filled = 0;
    while filled < CHUNK_SIZE {
        let read = tokio::select! {
            read = reader.read(&mut chunk[filled..]) => read,
            () = cancellation.cancelled() => return Err(VfsError::Cancelled),
        }
        .map_err(|error| VfsError::Io {
            message: error.to_string(),
        })?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    chunk.truncate(filled);
    Ok(chunk)
}

fn mkcol() -> Method {
    Method::from_bytes(b"MKCOL").expect("MKCOL is a valid HTTP method token")
}

fn move_method() -> Method {
    Method::from_bytes(b"MOVE").expect("MOVE is a valid HTTP method token")
}

fn propfind() -> Method {
    Method::from_bytes(b"PROPFIND").expect("PROPFIND is a valid HTTP method token")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_is_read_from_a_files_url() {
        let layout =
            NextcloudLayout::from_base_url("https://cloud.example/remote.php/dav/files/erik")
                .expect("a Nextcloud base URL");
        assert_eq!(
            layout.status_url().as_str(),
            "https://cloud.example/status.php"
        );
        assert_eq!(
            layout.upload_url(&["abc", "00001"]).as_str(),
            "https://cloud.example/remote.php/dav/uploads/erik/abc/00001"
        );
    }

    #[test]
    fn a_server_below_a_path_prefix_keeps_its_prefix() {
        let layout = NextcloudLayout::from_base_url(
            "https://example.org/nextcloud/remote.php/dav/files/erik%20v",
        )
        .expect("a prefixed Nextcloud base URL");
        assert_eq!(
            layout.status_url().as_str(),
            "https://example.org/nextcloud/status.php"
        );
        assert_eq!(
            layout.upload_url(&["abc"]).as_str(),
            "https://example.org/nextcloud/remote.php/dav/uploads/erik%20v/abc"
        );
    }

    #[test]
    fn other_base_urls_are_not_nextcloud() {
        assert_eq!(
            NextcloudLayout::from_base_url("https://dav.example/files"),
            None
        );
        assert_eq!(
            NextcloudLayout::from_base_url("https://cloud.example/remote.php/dav/files/"),
            None
        );
    }
}
