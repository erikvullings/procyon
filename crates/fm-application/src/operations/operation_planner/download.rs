//! `createFile` from an address: the download behind a dropped link (task 0528).
//!
//! The address comes from whatever was dropped, so every hop is checked before it is connected to.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationExecutor,
    OperationPlan, OperationProgressReporter, PauseToken, PlanItem,
};
use fm_vfs::{EntryRef, FileSystemProvider, ProviderWriteStream};
use reqwest::Url;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;
use url::Host;

use super::errors::copy_stream_error;
use super::new_file::NewFile;
use crate::ApplicationError;
use crate::agent::agent_host::checked_addresses;
use sendril_agent::WebError;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest silence between two chunks; a slow but steady download may take any time.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Stops an endless response from filling the volume.
const MAX_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;

/// An address the download may use: `http` or `https`.
pub(super) fn download_url(address: &str) -> Result<Url, ApplicationError> {
    Url::parse(address).ok().filter(is_web).ok_or_else(|| {
        ApplicationError::InvalidRequest("only http and https addresses can be downloaded".into())
    })
}

fn is_web(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

pub(super) struct DownloadFileExecutor {
    pub(super) provider: Arc<dyn FileSystemProvider>,
    pub(super) parent: Location,
    pub(super) name: String,
    pub(super) url: Url,
    /// Whether this machine and its network may be read: true only where they are the person's
    /// own (the desktop app). Link-local and cloud metadata addresses never are.
    pub(super) local_network: bool,
}

/// Addresses can carry tokens, so no error keeps them.
fn network_error(error: reqwest::Error) -> ExecutionError {
    ExecutionError::Failed(format!("download failed: {}", error.without_url()))
}

fn failed(reason: &str) -> ExecutionError {
    ExecutionError::Failed(format!("download failed: {reason}"))
}

impl DownloadFileExecutor {
    /// Follows redirects by hand, so each address is checked and then connected to as checked.
    async fn request(&self) -> Result<reqwest::Response, ExecutionError> {
        let mut url = self.url.clone();
        for _ in 0..=MAX_REDIRECTS {
            let (addresses, _) = checked_addresses(&url, |_| self.local_network)
                .await
                .map_err(|error| match error {
                    WebError::Unreachable(reason) => failed(&reason),
                    _ => failed(
                        "this address is not allowed: it is on this machine or a private or \
                         link-local network",
                    ),
                })?;
            let mut builder = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                // A proxy would resolve the name itself, past the check.
                .no_proxy()
                .connect_timeout(CONNECT_TIMEOUT)
                .read_timeout(READ_TIMEOUT)
                .user_agent(concat!("Procyon/", env!("CARGO_PKG_VERSION")));
            if let Some(Host::Domain(name)) = url.host() {
                builder = builder.resolve_to_addrs(name, &addresses);
            }
            let response = builder
                .build()
                .map_err(network_error)?
                .get(url.clone())
                .send()
                .await
                .map_err(network_error)?;
            if !response.status().is_redirection() {
                return response.error_for_status().map_err(network_error);
            }
            url = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|location| url.join(location).ok())
                .filter(is_web)
                .ok_or_else(|| failed("the server redirects to an address that cannot be used"))?;
        }
        Err(failed("too many redirects"))
    }

    async fn stream(
        mut response: reqwest::Response,
        mut writer: ProviderWriteStream,
        progress: &dyn OperationProgressReporter,
        cancellation: &CancellationToken,
    ) -> Result<(), ExecutionError> {
        let mut total = 0_u64;
        loop {
            let chunk = tokio::select! {
                () = cancellation.cancelled() => {
                    return Err(fm_vfs::VfsError::Cancelled.into());
                }
                chunk = response.chunk() => chunk.map_err(network_error)?,
            };
            let Some(chunk) = chunk else { break };
            total += chunk.len() as u64;
            if total > MAX_DOWNLOAD_BYTES {
                return Err(ExecutionError::Failed("the download is too large".into()));
            }
            writer.write_all(&chunk).await.map_err(copy_stream_error)?;
            progress.report_bytes(chunk.len() as u64);
        }
        writer.shutdown().await.map_err(copy_stream_error)
    }
}

/// Marks a local file as coming from the internet, so the system checks it before running it.
/// Best effort: some volumes cannot hold the mark. The address is left out, it can carry tokens.
#[cfg(target_os = "macos")]
fn mark_as_downloaded(path: &Path) {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let mark = format!("0081;{seconds:x};Procyon;");
    if let Err(error) = xattr::set(path, "com.apple.quarantine", mark.as_bytes()) {
        tracing::warn!(%error, "a download could not be marked as quarantined");
    }
}

#[cfg(windows)]
fn mark_as_downloaded(path: &Path) {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    if let Err(error) = std::fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n") {
        tracing::warn!(%error, "a download could not be marked as from the internet");
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
fn mark_as_downloaded(_path: &Path) {}

#[async_trait]
impl OperationExecutor for DownloadFileExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        Ok(OperationPlan::new(vec![PlanItem::new(
            EntryRef {
                id: EntryId::new(),
                location: self.parent.clone(),
            },
            0,
        )]))
    }

    async fn execute(
        &self,
        _operation: &Operation,
        _item: &PlanItem,
        _resolution: Option<ConflictResolution>,
        progress: &dyn OperationProgressReporter,
        _pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let response = tokio::select! {
            () = cancellation.cancelled() => return Err(fm_vfs::VfsError::Cancelled.into()),
            response = self.request() => response?,
        };
        let (file, writer) =
            NewFile::open(&self.provider, &self.parent, &self.name, cancellation).await?;
        let written = Self::stream(response, writer, progress, cancellation).await;
        if written.is_ok()
            && file.temporary().provider_id.as_str() == "local"
            && let Ok(path) = file.temporary().to_native_path()
        {
            mark_as_downloaded(&path);
        }
        file.finish(written, cancellation).await?;
        Ok(ExecutionOutcome::Completed)
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The error for `url`; every address here is refused before a connection is made.
    async fn refusal(url: &str, local_network: bool) -> String {
        let executor = DownloadFileExecutor {
            provider: Arc::new(fm_vfs_local::LocalFileSystemProvider::new()),
            parent: Location::from_native_path(&std::env::temp_dir()).expect("location"),
            name: "a".into(),
            url: download_url(url).expect("url"),
            local_network,
        };
        executor.request().await.expect_err(url).to_string()
    }

    #[tokio::test]
    async fn refused_addresses_are_named_as_such() {
        for url in [
            "http://127.0.0.1/?token=secret",
            "http://192.168.1.1/",
            "http://[fd00::1]/",
        ] {
            let error = refusal(url, false).await;
            assert!(error.contains("not allowed"), "{url}: {error}");
            assert!(!error.contains("secret"), "{error}");
        }
        for url in [
            "http://169.254.169.254/",
            "http://100.100.100.200/",
            "http://metadata.google.internal/",
        ] {
            let error = refusal(url, true).await;
            assert!(error.contains("not allowed"), "{url}: {error}");
        }
    }
}
