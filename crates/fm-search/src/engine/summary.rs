use std::collections::HashSet;
use std::path::Path;

use fm_domain::{EntryId, EntryKind, EntrySummary, Location};
use fm_events::{
    BackendEventPayload, ContentMatchSummary, EntryRefPayload, EntrySummaryPayload,
    OperationProgressDetails, OperationProgressPayload,
};
use uuid::Uuid;

use crate::matcher::glob_match;

use super::SearchOptions;
use super::context::SearchContext;

///
/// A final (`is_complete: true`) flush is always sent, even with an empty
/// buffer, so listeners can reliably detect that no further batches follow.
/// Progress is published independently of the results batch whenever an
/// `operation_id` is tracked, even if this particular flush found no new
/// matches — otherwise a sparse or unmatched content search would appear
/// to make no progress at all.
pub(crate) fn flush(
    ctx: &SearchContext<'_>,
    buffer: &mut Vec<(EntrySummary, Option<Vec<ContentMatchSummary>>)>,
    _warnings_count: u32,
    is_complete: bool,
    _matches_found: u64,
    current_entry: Option<EntryRefPayload>,
) {
    let (matches_found, warnings_count) = ctx.execution.totals();
    if !buffer.is_empty() || is_complete {
        let batch = std::mem::take(buffer);
        let payload_entries: Vec<EntrySummaryPayload> = batch
            .iter()
            .map(|(entry, matches_list)| match matches_list {
                Some(list) => EntrySummaryPayload::with_matches(entry, list.clone()),
                None => entry.clone().into(),
            })
            .collect();
        let summary_batch: Vec<EntrySummary> = batch.into_iter().map(|(e, _)| e).collect();
        ctx.store
            .append(ctx.search_id, summary_batch, warnings_count);

        ctx.events.publish(
            ctx.audience.clone(),
            BackendEventPayload::SearchResultsBatch {
                search_id: ctx.search_id,
                entries: payload_entries,
                is_complete,
                is_cancelled: is_complete && ctx.cancellation.is_cancelled(),
                warnings_count,
                skipped_by_ignore_rules: ctx.execution.skipped_by_ignore_rules(),
                execution_mode: ctx.execution.mode_or(ctx.planned_mode),
            },
        );
    }

    // Emit operation progress if the operation centre is tracking this search,
    // regardless of whether this flush produced any new matches — a sparse or
    // zero-match content search must still show it's making progress.
    if let Some(op_id) = ctx.operation_id {
        ctx.events.publish(
            ctx.audience.clone(),
            BackendEventPayload::OperationProgress {
                progress: OperationProgressPayload {
                    operation_id: op_id,
                    progress: OperationProgressDetails {
                        completed_items: matches_found,
                        total_items: None,
                        completed_bytes: 0,
                        total_bytes: None,
                        current_entry,
                        bytes_per_second: None,
                    },
                },
            },
        );
    }
}

/// Builds an [`EntrySummary`] for a matched path, or `None` if its metadata
/// can no longer be read (for example, removed mid-traversal).
///
/// The entry's `location` is the real `file://` location of the matched
/// file, not a synthetic search-space location: this is what lets "open
/// this result" resolve to its containing directory for free via
/// [`Location::parent`], with no dedicated result-resolution endpoint.
/// Result entry for a member found inside a local ZIP archive.
pub(crate) fn archive_member_summary(
    archive_path: &Path,
    member: &crate::archive_scan::MemberMatches,
) -> Option<EntrySummary> {
    let archive = Location::from_native_path(archive_path).ok()?;
    let mut location = Location::parse(&format!(
        "archive://{}!",
        archive.uri.strip_prefix("file://")?
    ))
    .ok()?;
    for segment in member.inner_path.split('/').filter(|part| !part.is_empty()) {
        location = location.join(segment).ok()?;
    }
    let name = member.inner_path.rsplit('/').next()?.to_owned();
    let extension = Path::new(&name)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_owned);
    Some(EntrySummary {
        id: EntryId::from(Uuid::new_v5(
            &Uuid::NAMESPACE_URL,
            format!("entry:{}", location.uri).as_bytes(),
        )),
        location,
        hidden: is_hidden(&name),
        name,
        kind: EntryKind::File,
        size: Some(member.size),
        modified_at: None,
        created_at: None,
        read_only: true,
        extension,
        mime_type: None,
        icon_key: None,
        metadata_revision: 0,
        git_status: None,
        availability: None,
        cloud_provider: None,
    })
}

pub(crate) fn build_entry_summary(path: &Path) -> Option<EntrySummary> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    let location = Location::from_native_path(path).ok()?;
    let name = location.name().ok()?;
    let kind = if metadata.file_type().is_symlink() {
        EntryKind::Symlink
    } else if metadata.is_dir() {
        EntryKind::Directory
    } else {
        EntryKind::File
    };
    let id = EntryId::from(Uuid::new_v5(
        &Uuid::NAMESPACE_URL,
        format!("entry:{}", location.uri).as_bytes(),
    ));
    let extension = Path::new(&name)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_owned);
    let hidden = is_hidden(&name);

    Some(EntrySummary {
        id,
        location,
        name,
        kind,
        size: (kind == EntryKind::File).then_some(metadata.len()),
        modified_at: metadata
            .modified()
            .ok()
            .map(chrono::DateTime::<chrono::Utc>::from),
        created_at: metadata
            .created()
            .ok()
            .map(chrono::DateTime::<chrono::Utc>::from),
        hidden,
        read_only: metadata.permissions().readonly(),
        extension,
        mime_type: None,
        icon_key: None,
        metadata_revision: 0,
        git_status: None,
        availability: None,
        cloud_provider: None,
    })
}

pub(crate) fn excluded_name(names: &HashSet<String>, name: Option<&str>) -> bool {
    !names.is_empty()
        && name.is_some_and(|name| {
            let name = name.to_lowercase();
            names.contains(&name)
                || names
                    .iter()
                    .any(|pattern| pattern.contains(['*', '?']) && glob_match(&name, pattern))
        })
}

pub(crate) fn matches_summary(entry: &EntrySummary, options: &SearchOptions) -> bool {
    if entry.kind == EntryKind::File
        && excluded_name(&options.excluded_file_names, Some(&entry.name))
    {
        return false;
    }
    if options
        .min_size_bytes
        .is_some_and(|minimum| entry.size.is_none_or(|size| size < minimum))
        || options
            .max_size_bytes
            .is_some_and(|maximum| entry.size.is_none_or(|size| size > maximum))
        || options
            .modified_after
            .is_some_and(|after| entry.modified_at.is_none_or(|value| value < after))
        || options
            .modified_before
            .is_some_and(|before| entry.modified_at.is_none_or(|value| value > before))
        || (!options.git_statuses.is_empty()
            && entry
                .git_status
                .is_none_or(|status| !options.git_statuses.contains(&status)))
    {
        return false;
    }
    options.mime_types.is_empty()
        || entry
            .mime_type
            .as_deref()
            .or_else(|| inferred_mime(entry.extension.as_deref()))
            .is_some_and(|mime| {
                options.mime_types.iter().any(|expected| {
                    expected
                        .strip_suffix("/*")
                        .map_or(mime == expected, |prefix| {
                            mime.starts_with(&format!("{prefix}/"))
                        })
                })
            })
}

fn inferred_mime(extension: Option<&str>) -> Option<&'static str> {
    match extension?.to_ascii_lowercase().as_str() {
        "txt" | "md" | "rs" | "ts" | "js" | "json" | "toml" => Some("text/plain"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "gif" => Some("image/gif"),
        "mp4" | "m4v" => Some("video/mp4"),
        "mov" => Some("video/quicktime"),
        "mp3" => Some("audio/mpeg"),
        "pdf" => Some("application/pdf"),
        _ => None,
    }
}

#[cfg(not(windows))]
pub(crate) fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}

#[cfg(windows)]
pub(crate) fn is_hidden(name: &str) -> bool {
    name.starts_with('.')
}
