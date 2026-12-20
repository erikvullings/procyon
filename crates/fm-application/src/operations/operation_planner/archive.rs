//! Archive creation executor and format inference from the destination name.
//!
//! Owns no locks.

use crate::rejection::{Rejection, reason};
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use fm_archive::{ArchiveProgress, create_7z_archive, create_zip_archive};
use fm_domain::{EntryId, Location};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationExecutor,
    OperationPlan, OperationProgressReporter, PauseToken, PlanItem,
};
use fm_transport_dto::ArchiveFormatDto;
use fm_vfs::EntryRef;
use tokio_util::sync::CancellationToken;

use crate::error::ApplicationError;

/// One atomic archive-creation job.  The codec implementation lives in
/// `fm-archive`; this adapter only gives it normal operation lifecycle and
/// cancellation semantics.
pub(super) struct CreateArchiveExecutor {
    pub(super) destination: PathBuf,
    pub(super) sources: Vec<PathBuf>,
    pub(super) format: ArchiveCreationFormat,
    pub(super) compression_level: i64,
    pub(super) remove_sources: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ArchiveCreationFormat {
    Zip,
    SevenZip,
}

impl ArchiveCreationFormat {
    pub(super) fn from_request(
        path: &Path,
        requested: Option<ArchiveFormatDto>,
    ) -> Result<Self, ApplicationError> {
        let inferred = match path.extension().and_then(|extension| extension.to_str()) {
            Some(extension) if extension.eq_ignore_ascii_case("zip") => Ok(Self::Zip),
            Some(extension) if extension.eq_ignore_ascii_case("7z") => Ok(Self::SevenZip),
            _ => Err(ApplicationError::from(Rejection::new(
                reason::ARCHIVE_DESTINATION_EXTENSION,
                "archive destination must end in .zip or .7z",
            ))),
        }?;
        let requested = match requested {
            Some(ArchiveFormatDto::Zip) => Self::Zip,
            Some(ArchiveFormatDto::SevenZip) => Self::SevenZip,
            None => inferred,
        };
        if requested != inferred {
            return Err(ApplicationError::from(Rejection::new(
                reason::ARCHIVE_FORMAT_MISMATCH,
                "archive format must match the destination extension",
            )));
        }
        Ok(requested)
    }
}

#[async_trait]
impl OperationExecutor for CreateArchiveExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        Ok(OperationPlan::new(vec![PlanItem::new(
            EntryRef {
                id: EntryId::new(),
                location: Location::from_native_path(&self.destination)
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?,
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
        pause: &PauseToken,
        cancellation: &CancellationToken,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let destination = self.destination.clone();
        let sources = self.sources.clone();
        let sources_for_archive = sources.clone();
        let format = self.format;
        let compression_level = self.compression_level;
        let remove_sources = self.remove_sources;
        let cancellation = cancellation.clone();
        let archive_cancellation = cancellation.clone();
        // The codec runs on a blocking thread: progress travels back over a channel and the
        // pause gate is awaited from that thread.
        let (updates, mut received) = tokio::sync::mpsc::unbounded_channel();
        let bridge = ProgressBridge {
            updates,
            runtime: tokio::runtime::Handle::current(),
            pause: pause.clone(),
        };
        let task = tokio::task::spawn_blocking(move || match format {
            ArchiveCreationFormat::Zip => create_zip_archive(
                &destination,
                &sources_for_archive,
                Some(compression_level),
                &bridge,
                &archive_cancellation,
            ),
            ArchiveCreationFormat::SevenZip => create_7z_archive(
                &destination,
                &sources_for_archive,
                &bridge,
                &archive_cancellation,
            ),
        });
        // The channel closes when the codec returns and drops its bridge.
        while let Some(update) = received.recv().await {
            match update {
                Update::Bytes(bytes) => progress.report_bytes(bytes),
                Update::Files(files) => progress.report_items(files),
            }
        }
        task.await
            .map_err(|error| ExecutionError::Failed(error.to_string()))??;
        if remove_sources {
            for source in sources {
                if cancellation.is_cancelled() {
                    return Err(fm_vfs::VfsError::Cancelled.into());
                }
                let metadata = std::fs::symlink_metadata(&source)
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                if metadata.is_dir() {
                    std::fs::remove_dir_all(&source)
                } else {
                    std::fs::remove_file(&source)
                }
                .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            }
        }
        Ok(ExecutionOutcome::Completed)
    }

    async fn cleanup_partial(&self, _operation: &Operation) -> Result<(), ExecutionError> {
        Ok(())
    }
}

enum Update {
    Bytes(u64),
    Files(u64),
}

/// Hands an archive codec's progress to the operation and holds it while the job is paused.
struct ProgressBridge {
    updates: tokio::sync::mpsc::UnboundedSender<Update>,
    runtime: tokio::runtime::Handle,
    pause: PauseToken,
}

impl ArchiveProgress for ProgressBridge {
    fn report_bytes(&self, bytes: u64) {
        let _ = self.updates.send(Update::Bytes(bytes));
    }

    fn report_files(&self, files: u64) {
        let _ = self.updates.send(Update::Files(files));
    }

    fn checkpoint(&self) {
        if self.pause.is_paused() {
            self.runtime.block_on(self.pause.checkpoint());
        }
    }
}
