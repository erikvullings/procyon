//! Cross-provider transfer strategy selection (task 0108).
//!
//! Pure decision from both sides' [`fm_vfs::TransferCapabilities`]; owns no locks.

use std::sync::Arc;

use fm_domain::Location;
use fm_vfs::{FileSystemProvider, StreamTuning, TransferCapabilities};

use crate::error::ApplicationError;

/// How one file's bytes reach the destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransferStrategy {
    /// Both sides are the same backend and it can duplicate the bytes itself,
    /// so nothing is streamed through this process at all.
    ServerSideCopy,
    /// The source's reader is piped straight into the destination's writer.
    ///
    /// This is what makes `SFTP -> FTP` and `FTP -> SFTP` work without a
    /// temporary *local* file: the only staging area is the `.fm-copy-*`
    /// temporary the destination provider itself owns, which
    /// [`FileSystemProvider::commit_copy`] then publishes atomically.
    DirectStream,
}

/// How an entry is relocated for a move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MoveStrategy {
    /// One backend that can rename in place — no bytes are transferred.
    ServerSideMove,
    /// Different backends, or one that cannot rename: transfer the bytes, then
    /// delete the source once the destination is verified.
    CopyThenDelete,
}

/// The transfer decision for one source/destination pair.
///
/// Selection lives here, in the operation planner, and never in the UI or an
/// individual command: it is derived purely from the two sides'
/// [`TransferCapabilities`], so every operation kind that transfers bytes
/// (copy, move, duplicate) reaches the same conclusion from the same inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TransferPlan {
    /// Chosen byte-transfer path.
    pub(crate) strategy: TransferStrategy,
    /// Chosen relocation path, used only by move.
    pub(crate) move_strategy: MoveStrategy,
    /// Whether both sides sit on the same backend. Provider-native metadata
    /// preservation is only meaningful — and only attempted — when they do.
    pub(crate) same_endpoint: bool,
    /// Whether the destination advertised
    /// [`TransferCapabilities::resumable_upload`]. Direct-stream copying
    /// only attempts `source_provider.file_size` (to drive
    /// `open_write_sized`) when this is `true` - a provider that has no use
    /// for a declared size (the overwhelming majority: local, SFTP, FTP,
    /// S3, WebDAV) must never pay for, or be able to fail because of, an
    /// extra size lookup it never asked for.
    pub(crate) destination_resumable_upload: bool,
    /// Chunk size and depth of the pipelined stream copy, from both sides (task 0493).
    pub(crate) tuning: StreamTuning,
}

impl TransferPlan {
    /// Chooses the safest fast path both sides can honour.
    ///
    /// A provider-native path requires *both* sides to advertise it *and* to
    /// name the same [`fm_vfs::TransferEndpoint`]; anything else falls back to
    /// direct streaming, which every provider supports through
    /// `open_read`/`open_write`.
    pub(super) fn select(
        source: &TransferCapabilities,
        destination: &TransferCapabilities,
    ) -> Self {
        let same_endpoint = source.shares_endpoint_with(destination);
        let strategy = if same_endpoint && source.server_side_copy && destination.server_side_copy {
            TransferStrategy::ServerSideCopy
        } else {
            TransferStrategy::DirectStream
        };
        let move_strategy =
            if same_endpoint && source.server_side_move && destination.server_side_move {
                MoveStrategy::ServerSideMove
            } else {
                MoveStrategy::CopyThenDelete
            };
        Self {
            strategy,
            move_strategy,
            same_endpoint,
            destination_resumable_upload: destination.resumable_upload,
            tuning: source.tuning.combine(destination.tuning),
        }
    }

    /// Resolves both sides' capabilities from their providers and selects.
    pub(super) fn resolve(
        source_provider: &Arc<dyn FileSystemProvider>,
        source: &Location,
        destination_provider: &Arc<dyn FileSystemProvider>,
        destination: &Location,
    ) -> Result<Self, ApplicationError> {
        Ok(Self::select(
            &source_provider
                .transfer_capabilities(source)
                .map_err(ApplicationError::from)?,
            &destination_provider
                .transfer_capabilities(destination)
                .map_err(ApplicationError::from)?,
        ))
    }
}
