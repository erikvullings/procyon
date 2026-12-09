//! Graph-thumbnail previews (task 0424).
//!
//! `GET .../thumbnails?select=c{N}x{N}` (authenticated) names a pre-authenticated URL for a
//! reduced copy of an image; a second, **unauthenticated** request fetches it. That URL is a
//! bearer secret exactly like `@microsoft.graph.downloadUrl` (task 0110): it is never logged,
//! never put in an error and never sent our token. Bytes are buffered in memory under a hard
//! bound and never written to disk.

use fm_domain::Location;
use fm_vfs::{PreviewRequest, ProviderPreview, VfsError};
use futures::StreamExt;
use reqwest::header::{AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE};
use serde::Deserialize;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::graph::{
    GraphConfig, Parsed, RetryClass, bearer_header_value, build_url, map_status, send_with_retry,
};
use crate::resolver::OneDriveAccessToken;

/// One page of `GET .../thumbnails`: thumbnail sets, each a map of size name to facet (plus an
/// `id`, which is not a facet).
#[derive(Debug, Deserialize)]
struct ThumbnailSets {
    #[serde(default)]
    value: Vec<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Debug, Deserialize)]
struct ThumbnailFacet {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
}

fn io(message: &str) -> VfsError {
    VfsError::Io {
        message: message.to_owned(),
    }
}

pub(crate) async fn read_preview(
    http: &reqwest::Client,
    config: &GraphConfig,
    token: &OneDriveAccessToken,
    location: &Location,
    request: PreviewRequest,
    cancellation: &CancellationToken,
) -> Result<Option<ProviderPreview>, VfsError> {
    let parsed = Parsed::parse(location)?;
    if parsed.is_root() {
        return Err(VfsError::IsADirectory {
            location: location.uri.clone(),
        });
    }

    let size_name = format!("c{0}x{0}", request.max_edge);
    let sets_url = build_url(
        config,
        &format!("{}?select={size_name}", parsed.thumbnails_relative_path()),
    )?;
    let response = send_with_retry(
        || {
            http.get(sets_url.clone())
                .header(AUTHORIZATION, bearer_header_value(token))
        },
        RetryClass::Idempotent,
        &config.retry,
        cancellation,
    )
    .await?;
    let status = response.status();
    if !status.is_success() {
        return Err(map_status(status, &location.uri));
    }
    let sets: ThumbnailSets = response.json().await.map_err(|_| {
        io("Microsoft Graph returned a thumbnail list this provider could not parse")
    })?;

    let Some(facet) = sets
        .value
        .into_iter()
        .find_map(|mut set| set.remove(&size_name))
        .and_then(|value| serde_json::from_value::<ThumbnailFacet>(value).ok())
    else {
        return Ok(None);
    };
    let Some(thumbnail_url) = facet.url.filter(|url| !url.is_empty()) else {
        return Ok(None);
    };
    let thumbnail_url = Url::parse(&thumbnail_url)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .ok_or_else(|| io("Microsoft Graph returned an unusable thumbnail link"))?;

    // Pre-authenticated: no `Authorization`, and the client never follows redirects, so the
    // token cannot reach another host.
    let response = send_with_retry(
        || http.get(thumbnail_url.clone()),
        RetryClass::Idempotent,
        &config.retry,
        cancellation,
    )
    .await?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
        // The link expired or the thumbnail was dropped: the caller falls back.
        return Ok(None);
    }
    if !status.is_success() {
        return Err(map_status(status, &location.uri));
    }

    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| value.starts_with("image/"))
        .ok_or_else(|| io("Microsoft Graph thumbnail was not an image"))?;

    let too_large = || io("Microsoft Graph thumbnail is too large");
    if response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|length| length > request.max_bytes)
    {
        return Err(too_large());
    }

    let mut bytes = Vec::new();
    let mut body = response.bytes_stream();
    loop {
        let chunk = tokio::select! {
            () = cancellation.cancelled() => return Err(VfsError::Cancelled),
            chunk = body.next() => chunk,
        };
        let Some(chunk) = chunk else { break };
        let chunk = chunk.map_err(|_| io("Microsoft Graph thumbnail download failed"))?;
        if (bytes.len() as u64).saturating_add(chunk.len() as u64) > request.max_bytes {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }

    Ok(Some(ProviderPreview {
        bytes,
        content_type,
        width: facet.width,
        height: facet.height,
    }))
}
