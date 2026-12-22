//! Dropbox API v2 plumbing: configuration, JSON shapes, error mapping and a retrying sender.

use std::time::Duration;

use fm_vfs::VfsError;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::DropboxAccessToken;

/// The scheme and provider id of Dropbox locations.
pub(crate) const DROPBOX_PROVIDER: &str = "dropbox";

/// Production RPC host (metadata calls).
pub const PRODUCTION_API_BASE: &str = "https://api.dropboxapi.com";
/// Production content host (downloads and uploads).
pub const PRODUCTION_CONTENT_BASE: &str = "https://content.dropboxapi.com";

/// Where the provider talks to, and how it retries.
#[derive(Debug, Clone)]
pub struct DropboxConfig {
    /// RPC origin without a trailing slash.
    pub api_base: String,
    /// Content origin without a trailing slash.
    pub content_base: String,
    /// Retry timings.
    pub retry: RetryPolicy,
}

impl Default for DropboxConfig {
    fn default() -> Self {
        Self {
            api_base: PRODUCTION_API_BASE.to_owned(),
            content_base: PRODUCTION_CONTENT_BASE.to_owned(),
            retry: RetryPolicy::default(),
        }
    }
}

impl DropboxConfig {
    /// A configuration for a fixture serving both hosts at `base`, with fast retries.
    #[must_use]
    pub fn for_tests(base: impl Into<String>) -> Self {
        let base = base.into().trim_end_matches('/').to_owned();
        Self {
            api_base: base.clone(),
            content_base: base,
            retry: RetryPolicy::for_tests(Duration::from_millis(1)),
        }
    }

    pub(crate) fn rpc(&self, endpoint: &str) -> String {
        format!("{}/2/{endpoint}", self.api_base)
    }

    pub(crate) fn content(&self, endpoint: &str) -> String {
        format!("{}/2/{endpoint}", self.content_base)
    }
}

/// Retry timings for throttled (429, 503) requests and dropped connections.
#[derive(Debug, Clone, Copy)]
pub struct RetryPolicy {
    /// Attempts including the first.
    pub max_attempts: u32,
    /// Wait before the first retry; doubled each time.
    pub base_backoff: Duration,
    /// The wait never exceeds this.
    pub max_backoff: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 5,
            base_backoff: Duration::from_millis(500),
            max_backoff: Duration::from_secs(30),
        }
    }
}

impl RetryPolicy {
    /// Short timings for tests.
    #[must_use]
    pub fn for_tests(base_backoff: Duration) -> Self {
        Self {
            max_attempts: 4,
            base_backoff,
            max_backoff: base_backoff * 4,
        }
    }

    fn backoff(&self, attempt: u32) -> Duration {
        let scale = 1_u32.checked_shl(attempt).unwrap_or(u32::MAX);
        self.base_backoff
            .saturating_mul(scale)
            .min(self.max_backoff)
    }
}

/// A file or folder as the API reports it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Metadata {
    #[serde(rename = ".tag")]
    pub(crate) tag: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) size: Option<u64>,
    #[serde(default)]
    pub(crate) client_modified: Option<String>,
    #[serde(default)]
    pub(crate) server_modified: Option<String>,
    #[serde(default)]
    pub(crate) content_hash: Option<String>,
}

impl Metadata {
    pub(crate) fn is_folder(&self) -> bool {
        self.tag == "folder"
    }
}

/// One page of `list_folder` or `list_folder/continue`.
#[derive(Debug, Deserialize)]
pub(crate) struct FolderPage {
    #[serde(default)]
    pub(crate) entries: Vec<Metadata>,
    #[serde(default)]
    pub(crate) cursor: String,
    #[serde(default)]
    pub(crate) has_more: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct SessionStart {
    pub(crate) session_id: String,
}

pub(crate) fn bearer(token: &DropboxAccessToken) -> String {
    format!("Bearer {}", token.as_str())
}

/// `Dropbox-API-Arg` must be ASCII, so every other character is written as a JSON escape.
pub(crate) fn api_arg(value: &serde_json::Value) -> String {
    let mut out = String::new();
    for character in value.to_string().chars() {
        if character.is_ascii() {
            out.push(character);
        } else {
            let mut units = [0_u16; 2];
            for unit in character.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

/// Maps an unsuccessful response to an error naming the caller-facing location, never a URL.
/// Dropbox reports API-level failures as HTTP 409 with an `error_summary` such as
/// `path/not_found/..`.
pub(crate) async fn map_failure(response: reqwest::Response, location: &str) -> VfsError {
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return VfsError::CredentialRequired;
    }
    let summary = if status == reqwest::StatusCode::CONFLICT {
        response
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|body| body["error_summary"].as_str().map(str::to_owned))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let location = location.to_owned();
    if summary.contains("not_found") {
        VfsError::NotFound { location }
    } else if summary.contains("conflict") {
        VfsError::AlreadyExists { location }
    } else if summary.contains("not_folder") {
        VfsError::NotADirectory { location }
    } else if summary.contains("not_file") {
        VfsError::IsADirectory { location }
    } else if summary.contains("insufficient_space") {
        VfsError::InsufficientSpace {
            available: None,
            required: None,
        }
    } else if summary.contains("no_write_permission")
        || summary.contains("restricted")
        || status == reqwest::StatusCode::FORBIDDEN
    {
        VfsError::PermissionDenied { location }
    } else {
        VfsError::Io {
            message: format!("Dropbox request failed with status {status}"),
        }
    }
}

fn is_throttled(status: reqwest::StatusCode) -> bool {
    status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || status == reqwest::StatusCode::SERVICE_UNAVAILABLE
}

fn retry_after(response: &reqwest::Response) -> Option<Duration> {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
}

async fn sleep_cancellably(
    duration: Duration,
    cancellation: &CancellationToken,
) -> Result<(), VfsError> {
    tokio::select! {
        () = cancellation.cancelled() => Err(VfsError::Cancelled),
        () = tokio::time::sleep(duration) => Ok(()),
    }
}

/// Sends a request, retrying 429 and 503 (honouring `Retry-After`) and, for requests that are
/// safe to repeat, dropped connections. `build` makes a fresh request for every attempt.
pub(crate) async fn send_with_retry<F>(
    build: F,
    repeatable: bool,
    policy: &RetryPolicy,
    cancellation: &CancellationToken,
) -> Result<reqwest::Response, VfsError>
where
    F: Fn() -> reqwest::RequestBuilder,
{
    let mut attempt = 0_u32;
    loop {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        attempt += 1;
        let last = attempt >= policy.max_attempts;
        match build().send().await {
            Ok(response) if is_throttled(response.status()) && !last => {
                let wait = retry_after(&response).unwrap_or_else(|| policy.backoff(attempt));
                sleep_cancellably(wait, cancellation).await?;
            }
            Ok(response) => return Ok(response),
            Err(_) if repeatable && !last => {
                sleep_cancellably(policy.backoff(attempt), cancellation).await?;
            }
            Err(error) => return Err(transport_error(&error)),
        }
    }
}

/// A fixed message: a `reqwest` error embeds the URL.
fn transport_error(error: &reqwest::Error) -> VfsError {
    let message = if error.is_timeout() {
        "request timed out"
    } else if error.is_connect() {
        "could not connect"
    } else {
        "request failed"
    };
    VfsError::Io {
        message: message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_ascii_characters_in_the_api_argument_are_escaped() {
        let arg = api_arg(&serde_json::json!({ "path": "/café/日本/😀.txt" }));
        assert!(arg.is_ascii(), "{arg}");
        let back: serde_json::Value = serde_json::from_str(&arg).expect("still JSON");
        assert_eq!(back["path"], "/café/日本/😀.txt");
    }
}
