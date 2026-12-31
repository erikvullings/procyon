//! Entry fingerprints used to prove an entry is unchanged before undo.
//!
//! Owns no locks.

use std::sync::Arc;

use fm_domain::{EntryId, EntryKind, EntrySummary, Location};
use fm_operations::{EntryFingerprint, ExecutionError};
use fm_vfs::{EntryRef, FileSystemProvider};
use tokio_util::sync::CancellationToken;

pub(crate) async fn fingerprint(
    provider: &Arc<dyn FileSystemProvider>,
    location: &Location,
    cancellation: &CancellationToken,
) -> Result<EntryFingerprint, ExecutionError> {
    let summary = inspect(provider, location, cancellation).await?;
    let content_hash = content_hash(provider, &summary, cancellation).await?;
    Ok(evidence(summary, content_hash))
}

/// [`fingerprint`] of a file just copied from `source` by the same local provider.
///
/// While the source still has the copy's size and time, the source is hashed in its place: a
/// virus scanner inspects a new file the first time it is opened, which for many small files
/// cost as much as copying them (task 0563). Undo then removes only what still equals that.
pub(super) async fn fingerprint_of_copy(
    provider: &Arc<dyn FileSystemProvider>,
    location: &Location,
    source: &Location,
    cancellation: &CancellationToken,
) -> Result<EntryFingerprint, ExecutionError> {
    let summary = inspect(provider, location, cancellation).await?;
    let read_from = match inspect(provider, source, cancellation).await {
        Ok(original)
            if original.kind == EntryKind::File
                && original.size == summary.size
                && original.modified_at == summary.modified_at =>
        {
            original
        }
        _ => summary.clone(),
    };
    // The source may have gone since; the copy is complete whatever happens to it.
    let content_hash = match content_hash(provider, &read_from, cancellation).await {
        Ok(hash) => hash,
        Err(_) if read_from.location != summary.location => {
            content_hash(provider, &summary, cancellation).await?
        }
        Err(error) => return Err(error),
    };
    Ok(evidence(summary, content_hash))
}

async fn inspect(
    provider: &Arc<dyn FileSystemProvider>,
    location: &Location,
    cancellation: &CancellationToken,
) -> Result<EntrySummary, fm_vfs::VfsError> {
    provider
        .inspect(
            &EntryRef {
                id: EntryId::new(),
                location: location.clone(),
            },
            cancellation.clone(),
        )
        .await
}

fn evidence(summary: EntrySummary, content_hash: Option<String>) -> EntryFingerprint {
    EntryFingerprint {
        entry: EntryRef {
            id: summary.id,
            location: summary.location,
        },
        stable_id: false,
        kind: summary.kind,
        size: summary.size,
        modified_at: summary.modified_at,
        content_hash,
    }
}

async fn content_hash(
    provider: &Arc<dyn FileSystemProvider>,
    summary: &EntrySummary,
    cancellation: &CancellationToken,
) -> Result<Option<String>, ExecutionError> {
    Ok(if summary.kind == EntryKind::File {
        let algorithms = [fm_checksum::ChecksumAlgorithm::Blake3];
        let hashes = if provider.id().as_str() == "local" {
            // Keep each local file's open and reads on the same blocking worker. This
            // avoids dispatching a separate Tokio filesystem job for every read and EOF.
            let path = summary
                .location
                .to_native_path()
                .map_err(|error| ExecutionError::Failed(error.to_string()))?;
            let cancellation = cancellation.clone();
            tokio::task::spawn_blocking(move || {
                if cancellation.is_cancelled() {
                    return Err(fm_vfs::VfsError::Cancelled.into());
                }
                let reader = std::fs::File::open(&path)
                    .map_err(|error| ExecutionError::Failed(error.to_string()))?;
                fm_checksum::hash_blocking(reader, &algorithms, &cancellation)
                    .map_err(|error| ExecutionError::Failed(error.to_string()))
            })
            .await
            .map_err(|error| ExecutionError::Failed(error.to_string()))??
        } else {
            let reader = provider
                .open_read(
                    &EntryRef {
                        id: summary.id,
                        location: summary.location.clone(),
                    },
                    cancellation.clone(),
                )
                .await?;
            fm_checksum::hash_stream(reader, &algorithms, cancellation)
                .await
                .map_err(|error| ExecutionError::Failed(error.to_string()))?
        };
        hashes
            .get(fm_checksum::ChecksumAlgorithm::Blake3)
            .map(str::to_owned)
    } else {
        None
    })
}

pub(super) fn fingerprint_matches(expected: &EntryFingerprint, actual: &EntrySummary) -> bool {
    (!expected.stable_id || expected.entry.id == actual.id)
        && expected.kind == actual.kind
        && expected.size == actual.size
        && expected.modified_at == actual.modified_at
}
