//! Conflict naming and resolution helpers, shared with other operation kinds.
//!
//! Owns no locks.

use fm_operations::{ConflictResolution, ExecutionError};
use uuid::Uuid;

pub(crate) fn copy_name(name: &str, suffix: u32) -> String {
    let path = std::path::Path::new(name);
    let stem = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or(name);
    match path.extension().and_then(|value| value.to_str()) {
        Some(extension) => format!("{stem} (copy {suffix}).{extension}"),
        None => format!("{stem} (copy {suffix})"),
    }
}

pub(crate) fn effective_resolution(
    policy: fm_operations::ConflictPolicy,
    resolution: Option<ConflictResolution>,
) -> Option<ConflictResolution> {
    resolution.or(match policy {
        fm_operations::ConflictPolicy::Ask => None,
        fm_operations::ConflictPolicy::Skip => Some(ConflictResolution::Skip),
        fm_operations::ConflictPolicy::Overwrite => Some(ConflictResolution::Overwrite),
        fm_operations::ConflictPolicy::RenameNew => Some(ConflictResolution::RenameNew),
        fm_operations::ConflictPolicy::KeepNewer
        | fm_operations::ConflictPolicy::OverwriteOlder
        | fm_operations::ConflictPolicy::OverwriteIfSizeDiffers => None,
    })
}

/// Modification times within this many seconds are the same time (filesystem granularity).
const SAME_TIME_SECONDS: i64 = 2;

/// The answer a comparing policy gives for a conflict between two files (task 0510): replace when
/// the destination is older than the source (`OverwriteOlder`) or has another size
/// (`OverwriteIfSizeDiffers`), skip otherwise. `None` when the policy does not compare, or the
/// facts it needs are unknown (so the person is asked). An answer the person already gave wins.
pub(crate) fn resolution_by_comparison(
    policy: fm_operations::ConflictPolicy,
    given: Option<ConflictResolution>,
    source: &fm_domain::EntrySummary,
    destination: &fm_domain::EntrySummary,
) -> Option<ConflictResolution> {
    if given.is_some() || source.kind != fm_domain::EntryKind::File {
        return given;
    }
    let replace = match policy {
        fm_operations::ConflictPolicy::OverwriteOlder => {
            let (source_time, destination_time) = (source.modified_at?, destination.modified_at?);
            (source_time - destination_time).num_seconds() >= SAME_TIME_SECONDS
        }
        fm_operations::ConflictPolicy::OverwriteIfSizeDiffers => source.size? != destination.size?,
        _ => return None,
    };
    Some(if replace {
        ConflictResolution::Overwrite
    } else {
        ConflictResolution::Skip
    })
}

pub(crate) fn conflict_error(
    source: &fm_domain::EntrySummary,
    destination: &fm_domain::EntrySummary,
) -> ExecutionError {
    ExecutionError::Conflict(fm_operations::OperationConflict {
        id: Uuid::new_v4().to_string(),
        source: conflict_entry(source),
        destination: conflict_entry(destination),
    })
}

pub(super) fn conflict_entry(entry: &fm_domain::EntrySummary) -> fm_operations::ConflictEntry {
    fm_operations::ConflictEntry {
        name: entry.name.clone(),
        kind: entry.kind,
        size: entry.size,
        modified_at: entry.modified_at,
    }
}
