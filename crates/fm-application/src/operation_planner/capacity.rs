//! Disk-space preflight for copies (task 0272).
//!
//! Owns no locks; writes the request's `space_note` when the user skipped the check.

use std::collections::HashMap;

use fm_domain::{EntryId, EntryKind};
use fm_operations::{ExecutionError, Operation, OperationPlan};
use fm_vfs::EntryRef;
use tokio_util::sync::CancellationToken;

use super::copy::{CopyExecutor, PlannedCopyEntry};

/// Compares the bytes a plan writes with the free space of the destination volume (task 0272).
///
/// Skipped silently when the total or the free space is unknown (providers without capacity
/// information, unknown sizes). When the gross total exceeds the free space the requirement is
/// refined before failing: files that will replace an existing file only need the difference
/// when the conflict policy is `Overwrite`, and need nothing when it is `Skip`. If the user chose
/// to proceed anyway, the shortfall is recorded as a warning instead of an error.
pub(super) async fn verify_capacity(
    executors: &[&CopyExecutor],
    operation: &Operation,
    plan: &OperationPlan,
    cancellation: &CancellationToken,
) -> Result<(), ExecutionError> {
    let (Some(first), Some(gross)) = (executors.first(), plan.total_bytes) else {
        return Ok(());
    };
    let Some(available) = first
        .destination_provider
        .available_space(&first.destination_directory, cancellation.clone())
        .await?
    else {
        return Ok(());
    };
    if gross <= available {
        return Ok(());
    }
    let required = net_required_bytes(executors, operation, plan, gross, cancellation).await;
    if required <= available {
        return Ok(());
    }
    if executors.iter().any(|executor| executor.skip_space_check) {
        *first.space_note.lock().unwrap_or_else(|e| e.into_inner()) = Some((required, available));
        return Ok(());
    }
    Err(fm_vfs::VfsError::InsufficientSpace {
        available: Some(available),
        required: Some(required),
    }
    .into())
}

/// The bytes the plan really adds to the destination volume: `gross` minus what replaces or
/// skips existing files, according to the operation's conflict policy.
pub(super) async fn net_required_bytes(
    executors: &[&CopyExecutor],
    operation: &Operation,
    plan: &OperationPlan,
    gross: u64,
    cancellation: &CancellationToken,
) -> u64 {
    let policy = operation.conflict_policy;
    if !matches!(
        policy,
        fm_operations::ConflictPolicy::Overwrite | fm_operations::ConflictPolicy::Skip
    ) {
        return gross;
    }
    let bytes_by_source: HashMap<&str, u64> = plan
        .items
        .iter()
        .map(|item| (item.entry.location.uri.as_str(), item.bytes))
        .collect();
    let mut freed = 0_u64;
    for executor in executors {
        let planned: Vec<PlannedCopyEntry> = executor
            .planned
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|entry| entry.kind == EntryKind::File)
            .cloned()
            .collect();
        for entry in planned {
            let probe = EntryRef {
                id: EntryId::new(),
                location: entry.destination,
            };
            let Ok(existing) = executor
                .destination_provider
                .inspect(&probe, cancellation.clone())
                .await
            else {
                continue;
            };
            if existing.kind != EntryKind::File {
                continue;
            }
            let incoming = bytes_by_source
                .get(entry.source.location.uri.as_str())
                .copied()
                .unwrap_or(0);
            freed = freed.saturating_add(match policy {
                fm_operations::ConflictPolicy::Skip => incoming,
                _ => existing.size.unwrap_or(0).min(incoming),
            });
        }
    }
    gross.saturating_sub(freed)
}
