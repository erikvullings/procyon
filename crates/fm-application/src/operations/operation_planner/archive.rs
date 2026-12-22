//! Archive creation executor and format inference from the destination name.
//!
//! Owns no locks.

use crate::rejection::{Rejection, reason};
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use fm_archive::{
    ArchiveCreateOptions, ArchiveKind, ArchiveProgress, MIN_SPLIT_BYTES, TarCodec, create_archive,
};
use fm_domain::{EntryId, Location};
use fm_operations::{
    ConflictResolution, ExecutionError, ExecutionOutcome, Operation, OperationExecutor,
    OperationPlan, OperationProgressReporter, PauseToken, PlanItem,
};
use fm_transport_dto::{ArchiveCreateOptionsDto, ArchiveFormatDto};
use fm_vfs::EntryRef;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::error::ApplicationError;

/// One atomic archive-creation job.  The codec implementation lives in
/// `fm-archive`; this adapter only gives it normal operation lifecycle and
/// cancellation semantics.
pub(super) struct CreateArchiveExecutor {
    pub(super) destination: PathBuf,
    pub(super) sources: Vec<PathBuf>,
    pub(super) options: ArchiveCreateOptions,
    pub(super) remove_sources: bool,
}

/// What the destination name and the request agree on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ArchiveCreationFormat(pub(super) ArchiveKind);

/// Name endings per format, longest first so `.tar.gz` wins over `.gz`.
const FORMAT_SUFFIXES: [(&str, ArchiveKind); 9] = [
    (".tar.gz", ArchiveKind::Tar(TarCodec::Gzip)),
    (".tar.xz", ArchiveKind::Tar(TarCodec::Xz)),
    (".tar.zst", ArchiveKind::Tar(TarCodec::Zstd)),
    (".tgz", ArchiveKind::Tar(TarCodec::Gzip)),
    (".txz", ArchiveKind::Tar(TarCodec::Xz)),
    (".tzst", ArchiveKind::Tar(TarCodec::Zstd)),
    (".tar", ArchiveKind::Tar(TarCodec::None)),
    (".zip", ArchiveKind::Zip),
    (".7z", ArchiveKind::SevenZip),
];

impl ArchiveCreationFormat {
    pub(super) fn from_request(
        path: &Path,
        requested: Option<ArchiveFormatDto>,
    ) -> Result<Self, ApplicationError> {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let inferred = FORMAT_SUFFIXES
            .iter()
            .find(|(suffix, _)| name.ends_with(suffix))
            .map(|(_, kind)| *kind)
            .ok_or_else(|| {
                ApplicationError::from(Rejection::new(
                    reason::ARCHIVE_DESTINATION_EXTENSION,
                    "archive destination must end in .zip, .7z, .tar, .tar.gz, .tar.xz or .tar.zst",
                ))
            })?;
        let requested = match requested {
            Some(ArchiveFormatDto::Zip) => ArchiveKind::Zip,
            Some(ArchiveFormatDto::SevenZip) => ArchiveKind::SevenZip,
            Some(ArchiveFormatDto::Tar) => ArchiveKind::Tar(TarCodec::None),
            Some(ArchiveFormatDto::TarGz) => ArchiveKind::Tar(TarCodec::Gzip),
            Some(ArchiveFormatDto::TarXz) => ArchiveKind::Tar(TarCodec::Xz),
            Some(ArchiveFormatDto::TarZst) => ArchiveKind::Tar(TarCodec::Zstd),
            None => inferred,
        };
        if requested != inferred {
            return Err(ApplicationError::from(Rejection::new(
                reason::ARCHIVE_FORMAT_MISMATCH,
                "archive format must match the destination extension",
            )));
        }
        Ok(Self(requested))
    }

    /// The codec options for this request: level range, password, volumes and store flag.
    pub(super) fn options(
        self,
        level: Option<i64>,
        extra: Option<&ArchiveCreateOptionsDto>,
    ) -> Result<ArchiveCreateOptions, ApplicationError> {
        if level.is_some_and(|level| !(0..=9).contains(&level)) {
            return Err(ApplicationError::from(Rejection::new(
                reason::ARCHIVE_LEVEL_RANGE,
                "archive compression level must be between 0 and 9",
            )));
        }
        let mut options = ArchiveCreateOptions::new(self.0);
        options.level = level;
        if let Some(extra) = extra {
            options.password = extra
                .password
                .as_ref()
                .filter(|password| !password.is_empty())
                .map(|password| Zeroizing::new(password.clone()));
            options.encrypt_names = extra.encrypt_names;
            options.store_compressed = extra.store_compressed;
            options.split_bytes = extra
                .split_megabytes
                .map(|megabytes| u64::from(megabytes) * 1024 * 1024);
        }
        let invalid = |message: &str| Err(ApplicationError::InvalidRequest(message.to_owned()));
        if options.password.is_some() && matches!(self.0, ArchiveKind::Tar(_)) {
            return invalid("tar archives cannot be encrypted; choose ZIP or 7z");
        }
        if options.encrypt_names && (self.0 != ArchiveKind::SevenZip || options.password.is_none())
        {
            return invalid("file names can only be encrypted in a password-protected 7z");
        }
        if options
            .split_bytes
            .is_some_and(|bytes| bytes < MIN_SPLIT_BYTES)
        {
            return invalid("archive volumes must be at least 1 MiB");
        }
        Ok(options)
    }
}

#[async_trait]
impl OperationExecutor for CreateArchiveExecutor {
    async fn plan(
        &self,
        _operation: &Operation,
        _cancellation: &CancellationToken,
    ) -> Result<OperationPlan, ExecutionError> {
        // The planned size is the bytes to read, so the progress bar is determinate.
        let sources = self.sources.clone();
        let total = tokio::task::spawn_blocking(move || {
            sources.iter().map(|source| tree_size(source)).sum::<u64>()
        })
        .await
        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        Ok(OperationPlan::new(vec![PlanItem::new(
            EntryRef {
                id: EntryId::new(),
                location: Location::from_native_path(&self.destination)
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?,
            },
            total,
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
        let options = self.options.clone();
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
        let task = tokio::task::spawn_blocking(move || {
            create_archive(
                &destination,
                &sources_for_archive,
                &options,
                &bridge,
                &archive_cancellation,
            )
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

/// Bytes of every regular file under `path` (symlinks are not followed; unreadable entries count
/// as nothing, the archive run reports them properly).
fn tree_size(path: &Path) -> u64 {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if metadata.is_file() {
        return metadata.len();
    }
    if !metadata.is_dir() {
        return 0;
    }
    std::fs::read_dir(path)
        .map(|children| {
            children
                .filter_map(Result::ok)
                .map(|child| tree_size(&child.path()))
                .sum()
        })
        .unwrap_or(0)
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
