//! Drive API v3 plumbing: configuration, JSON shapes, status mapping and a retrying sender.

use std::time::Duration;

use fm_vfs::VfsError;
use serde::Deserialize;
use tokio_util::sync::CancellationToken;

use crate::DriveAccessToken;

/// The scheme and provider id of Drive locations.
pub(crate) const GDRIVE_PROVIDER: &str = "gdrive";

/// The production API host; the provider appends `/drive/v3/...` and `/upload/drive/v3/...`.
pub const PRODUCTION_API_BASE: &str = "https://www.googleapis.com";

/// Fields requested for every file, so a listing never receives more than it uses.
pub(crate) const FILE_FIELDS: &str =
    "id,name,mimeType,size,createdTime,modifiedTime,md5Checksum,parents,driveId";

pub(crate) const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

/// Where the provider talks to, and how it retries.
#[derive(Debug, Clone)]
pub struct DriveConfig {
    /// API origin without a trailing slash (`https://www.googleapis.com`).
    pub base: String,
    /// Retry timings for throttled requests.
    pub retry: RetryPolicy,
}

impl Default for DriveConfig {
    fn default() -> Self {
        Self {
            base: PRODUCTION_API_BASE.to_owned(),
            retry: RetryPolicy::default(),
        }
    }
}

impl DriveConfig {
    /// A configuration for a fixture or proxy at `base`, with fast retries for tests.
    #[must_use]
    pub fn for_tests(base: impl Into<String>) -> Self {
        Self {
            base: base.into().trim_end_matches('/').to_owned(),
            retry: RetryPolicy::for_tests(Duration::from_millis(1)),
        }
    }

    pub(crate) fn files_url(&self) -> String {
        format!("{}/drive/v3/files", self.base)
    }

    pub(crate) fn upload_url(&self) -> String {
        format!("{}/upload/drive/v3/files", self.base)
    }

    pub(crate) fn drives_url(&self) -> String {
        format!("{}/drive/v3/drives", self.base)
    }

    /// Whether `candidate` is on the configured API host, the only place a token may go.
    pub(crate) fn is_api_origin(&self, candidate: &str) -> bool {
        let (Ok(base), Ok(candidate)) = (url::Url::parse(&self.base), url::Url::parse(candidate))
        else {
            return false;
        };
        base.scheme() == candidate.scheme()
            && base.host_str() == candidate.host_str()
            && base.port_or_known_default() == candidate.port_or_known_default()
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

/// One Drive file or folder as the API returns it. Sizes arrive as decimal strings.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DriveFile {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) mime_type: String,
    #[serde(default)]
    pub(crate) size: Option<String>,
    #[serde(default)]
    pub(crate) created_time: Option<String>,
    #[serde(default)]
    pub(crate) modified_time: Option<String>,
    #[serde(default)]
    pub(crate) md5_checksum: Option<String>,
    #[serde(default)]
    pub(crate) parents: Vec<String>,
}

impl DriveFile {
    pub(crate) fn is_folder(&self) -> bool {
        self.mime_type == FOLDER_MIME
    }

    pub(crate) fn byte_size(&self) -> Option<u64> {
        self.size.as_deref().and_then(|size| size.parse().ok())
    }
}

/// One page of `files.list`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileList {
    #[serde(default)]
    pub(crate) files: Vec<DriveFile>,
    #[serde(default)]
    pub(crate) next_page_token: Option<String>,
}

/// A shared drive.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SharedDrive {
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) name: String,
}

/// One page of `drives.list`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DriveList {
    #[serde(default)]
    pub(crate) drives: Vec<SharedDrive>,
    #[serde(default)]
    pub(crate) next_page_token: Option<String>,
}

pub(crate) fn bearer(token: &DriveAccessToken) -> String {
    format!("Bearer {}", token.as_str())
}

/// Maps an unsuccessful status to an error that names the caller-facing location only, never a
/// URL or a response body.
pub(crate) fn map_status(status: reqwest::StatusCode, location: &str) -> VfsError {
    match status {
        reqwest::StatusCode::NOT_FOUND => VfsError::NotFound {
            location: location.to_owned(),
        },
        reqwest::StatusCode::UNAUTHORIZED => VfsError::CredentialRequired,
        reqwest::StatusCode::FORBIDDEN => VfsError::PermissionDenied {
            location: location.to_owned(),
        },
        reqwest::StatusCode::CONFLICT | reqwest::StatusCode::PRECONDITION_FAILED => {
            VfsError::AlreadyExists {
                location: location.to_owned(),
            }
        }
        other => VfsError::Io {
            message: format!("Google Drive request failed with status {other}"),
        },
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

/// A fixed message: a `reqwest` error embeds the URL, which for an upload session is a secret.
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
