//! Entry fingerprints used to prove an entry is unchanged before undo.
//!
//! Owns no locks.

use std::sync::Arc;

use fm_domain::{EntryId, EntryKind, Location};
use fm_operations::{EntryFingerprint, ExecutionError};
use fm_vfs::{EntryRef, FileSystemProvider};
use tokio_util::sync::CancellationToken;

pub(crate) async fn fingerprint(
    provider: &Arc<dyn FileSystemProvider>,
    location: &Location,
    cancellation: &CancellationToken,
) -> Result<EntryFingerprint, ExecutionError> {
    let summary = provider
        .inspect(
            &EntryRef {
                id: EntryId::new(),
                location: location.clone(),
            },
            cancellation.clone(),
        )
        .await?;
    let content_hash = if summary.kind == EntryKind::File {
        let reader = provider
            .open_read(
                &EntryRef {
                    id: summary.id,
                    location: summary.location.clone(),
                },
                cancellation.clone(),
            )
            .await?;
        let hashes = fm_checksum::hash_stream(
            reader,
            &[fm_checksum::ChecksumAlgorithm::Blake3],
            cancellation,
        )
        .await
        .map_err(|error| ExecutionError::Failed(error.to_string()))?;
        hashes
            .get(fm_checksum::ChecksumAlgorithm::Blake3)
            .map(str::to_owned)
    } else {
        None
    };
    Ok(EntryFingerprint {
        entry: EntryRef {
            id: summary.id,
            location: summary.location,
        },
        stable_id: false,
        kind: summary.kind,
        size: summary.size,
        modified_at: summary.modified_at,
        content_hash,
    })
}

pub(super) fn fingerprint_matches(
    expected: &EntryFingerprint,
    actual: &fm_domain::EntrySummary,
) -> bool {
    (!expected.stable_id || expected.entry.id == actual.id)
        && expected.kind == actual.kind
        && expected.size == actual.size
        && expected.modified_at == actual.modified_at
}
