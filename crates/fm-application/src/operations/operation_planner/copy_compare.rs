//! Comparing a finished private copy with its source byte for byte (task 0302).
//!
//! Owns no locks.

use fm_operations::{ExecutionError, PauseToken};
use fm_vfs::{EntryRef, FileSystemProvider};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

use super::errors::copy_stream_error;

/// What comparing a finished private copy with its source found (task 0302).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CopyComparison {
    /// Same length, same bytes.
    Identical,
    /// The copy differs; `offset` is the first byte where they part ways.
    Different {
        source_size: u64,
        copy_size: u64,
        offset: u64,
    },
    /// A provider cannot read one side back, so nothing could be compared.
    Unreadable,
    /// The copy's digest differs, but the sides could not be compared to say where.
    DifferentUnlocated,
}

/// Reads until `buffer` is full or the stream ends, returning how many bytes arrived.
pub(super) async fn read_full<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    buffer: &mut [u8],
) -> Result<usize, ExecutionError> {
    let mut filled = 0;
    while filled < buffer.len() {
        let read = reader
            .read(&mut buffer[filled..])
            .await
            .map_err(copy_stream_error)?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}

/// What reading a copy back and hashing it found, against the digest of the bytes that were
/// streamed (task 0495).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DigestCheck {
    /// The copy hashes to what was read from the source.
    Matches,
    /// It does not (or has another length).
    Differs,
    /// The copy cannot be read back, so nothing could be checked.
    Unreadable,
}

/// Reads only the copy back and compares its BLAKE3 digest and length with those of the bytes
/// that were streamed from the source, so verification never reads the source a second time
/// (task 0495). Constant memory, cancellable, honours pause.
pub(super) async fn check_copy_digest(
    copy_provider: &dyn FileSystemProvider,
    copy: &EntryRef,
    expected: &blake3::Hash,
    expected_bytes: u64,
    pause: &PauseToken,
    cancellation: &CancellationToken,
) -> Result<DigestCheck, ExecutionError> {
    // Read the copy back from the storage, not from the cache the write just filled.
    let mut reader = match copy_provider
        .open_read_for_verification(copy, cancellation.clone())
        .await
    {
        Ok(reader) => reader,
        Err(
            fm_vfs::VfsError::UnsupportedCapability { .. }
            | fm_vfs::VfsError::PermissionDenied { .. }
            | fm_vfs::VfsError::NotFound { .. },
        ) => return Ok(DigestCheck::Unreadable),
        Err(error) => return Err(error.into()),
    };
    let mut hasher = blake3::Hasher::new();
    let mut chunk = vec![0_u8; 1024 * 1024];
    let mut total = 0_u64;
    loop {
        pause.checkpoint().await;
        let read = tokio::select! {
            () = cancellation.cancelled() => return Err(fm_vfs::VfsError::Cancelled.into()),
            read = read_full(&mut reader, &mut chunk) => read?,
        };
        if read == 0 {
            break;
        }
        hasher.update(&chunk[..read]);
        total += read as u64;
    }
    Ok(
        if total == expected_bytes && hasher.finalize() == *expected {
            DigestCheck::Matches
        } else {
            DigestCheck::Differs
        },
    )
}

/// Streams both sides in bounded chunks and reports the first difference. Constant memory,
/// cancellable between chunks, and it honours pause like the copy itself.
pub(super) async fn compare_copy(
    source_provider: &dyn FileSystemProvider,
    source: &EntryRef,
    copy_provider: &dyn FileSystemProvider,
    copy: &EntryRef,
    limit: Option<u64>,
    pause: &PauseToken,
    cancellation: &CancellationToken,
) -> Result<CopyComparison, ExecutionError> {
    // A side that cannot be read back (no read capability, or access to the just-written
    // temporary is refused or gone) is reported as not verified, never as a failed copy.
    let unreadable = |error: &fm_vfs::VfsError| {
        matches!(
            error,
            fm_vfs::VfsError::UnsupportedCapability { .. }
                | fm_vfs::VfsError::PermissionDenied { .. }
                | fm_vfs::VfsError::NotFound { .. }
        )
    };
    let mut left = match source_provider
        .open_read(source, cancellation.clone())
        .await
    {
        Ok(reader) => reader,
        Err(error) if unreadable(&error) => return Ok(CopyComparison::Unreadable),
        Err(error) => return Err(error.into()),
    };
    let mut right = match copy_provider
        .open_read_for_verification(copy, cancellation.clone())
        .await
    {
        Ok(reader) => reader,
        Err(error) if unreadable(&error) => return Ok(CopyComparison::Unreadable),
        Err(error) => return Err(error.into()),
    };
    if let Some(limit) = limit {
        // Only the first `limit` bytes of each side take part (proving a partial is a prefix).
        left = Box::pin(left.take(limit));
        right = Box::pin(right.take(limit));
    }
    let mut left_chunk = vec![0_u8; 128 * 1024];
    let mut right_chunk = vec![0_u8; 128 * 1024];
    let mut offset = 0_u64;
    loop {
        pause.checkpoint().await;
        if cancellation.is_cancelled() {
            return Err(fm_vfs::VfsError::Cancelled.into());
        }
        let (left_read, right_read) = tokio::select! {
            () = cancellation.cancelled() => return Err(fm_vfs::VfsError::Cancelled.into()),
            reads = async {
                let left_read = read_full(&mut left, &mut left_chunk).await?;
                let right_read = read_full(&mut right, &mut right_chunk).await?;
                Ok::<_, ExecutionError>((left_read, right_read))
            } => reads?,
        };
        let common = left_read.min(right_read);
        if let Some(index) = left_chunk[..common]
            .iter()
            .zip(&right_chunk[..common])
            .position(|(a, b)| a != b)
        {
            let at = offset + index as u64;
            return Ok(different(at, offset, left_read, right_read, &mut left, &mut right).await);
        }
        if left_read != right_read {
            let at = offset + common as u64;
            return Ok(different(at, offset, left_read, right_read, &mut left, &mut right).await);
        }
        if left_read == 0 {
            return Ok(CopyComparison::Identical);
        }
        offset += left_read as u64;
    }
}

/// Builds the mismatch report, counting the remaining bytes of both streams so the evidence
/// carries the true sizes (best effort: an unreadable remainder just stops the count).
pub(super) async fn different<L, R>(
    at: u64,
    chunk_start: u64,
    left_read: usize,
    right_read: usize,
    left: &mut L,
    right: &mut R,
) -> CopyComparison
where
    L: tokio::io::AsyncRead + Unpin,
    R: tokio::io::AsyncRead + Unpin,
{
    async fn drain<S: tokio::io::AsyncRead + Unpin>(stream: &mut S) -> u64 {
        let mut total = 0_u64;
        let mut chunk = vec![0_u8; 128 * 1024];
        while let Ok(read) = stream.read(&mut chunk).await {
            if read == 0 {
                break;
            }
            total += read as u64;
        }
        total
    }
    CopyComparison::Different {
        source_size: chunk_start + left_read as u64 + drain(left).await,
        copy_size: chunk_start + right_read as u64 + drain(right).await,
        offset: at,
    }
}
