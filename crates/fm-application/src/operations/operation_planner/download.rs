//! `createFile` from an address: the download behind a dropped link (task 0528).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fm_domain::{EntryId, Location};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationExecutor,
    OperationPlan, OperationProgressReporter, PauseToken, PlanItem,
};
use fm_vfs::{EntryRef, FileSystemProvider, RemoveOptions, WriteOptions};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use super::errors::copy_stream_error;
use crate::ApplicationError;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest silence between two chunks; a slow but steady download may take any time.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Stops an endless response from filling the volume.
const MAX_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// An address the download may use: `http` or `https`.
pub(super) fn download_url(address: &str) -> Result<reqwest::Url, ApplicationError> {
    reqwest::Url::parse(address)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .ok_or_else(|| {
            ApplicationError::InvalidRequest(
                "only http and https addresses can be downloaded".into(),
            )
        })
}

pub(super) struct DownloadFileExecutor {
    pub(super) provider: Arc<dyn FileSystemProvider>,
    pub(super) parent: Location,
    pub(super) name: String,
    pub(super) url: reqwest::Url,
}

/// Addresses can carry tokens, so no error keeps them.
fn network_error(error: reqwest::Error) -> ExecutionError {
    ExecutionError::Failed(format!("download failed: {}", error.without_url()))
}

impl DownloadFileExecutor {
    async fn request(&self) -> Result<reqwest::Response, ExecutionError> {
        reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .referer(false)
            .user_agent(concat!("Procyon/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(network_error)?
            .get(self.url.clone())
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(network_error)
    }

    async fn stream(
        &self,
        mut response: reqwest::Response,
        destination: &Location,
        progress: &dyn OperationProgressReporter,
        cancellation: &CancellationToken,
    ) -> Result<(), ExecutionError> {
        // Refuses an existing entry before anything is written.
        let mut writer = self
            .provider
            .open_write(destination, WriteOptions::default(), cancellation.clone())
            .await?;
        let written = async {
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
        .await;
        drop(writer);
        if written.is_err() {
            // Only reached after this call created the file.
            let partial = EntryRef {
                id: EntryId::new(),
                location: destination.clone(),
            };
            let _ = self
                .provider
                .remove(&partial, RemoveOptions::default(), CancellationToken::new())
                .await;
        }
        written
    }
}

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
        let destination = self
            .parent
            .join(&self.name)
            .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        let response = tokio::select! {
            () = cancellation.cancelled() => return Err(fm_vfs::VfsError::Cancelled.into()),
            response = self.request() => response?,
        };
        self.stream(response, &destination, progress, cancellation)
            .await?;
        Ok(ExecutionOutcome::Completed)
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }
}
