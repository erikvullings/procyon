use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use fm_domain::{EntryKind, EntrySummary};
use fm_events::{
    BackendEventPayload, ContentMatchSummary, EntryRefPayload, EventAudience, EventBus,
    OperationStatePayload, SearchExecutionModePayload,
};
use fm_vfs::ProviderRegistry;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::archive_scan::{is_provider_archive, is_searchable_archive, scan_zip};
use crate::matcher::{detect_match_mode, matches_name};
use crate::scanner::{FileScanError, scan_file};
use crate::store::SearchResultsStore;

use super::context::{CompletionCoordinator, SearchContext, SearchExecutionTracker};
use super::flat::scan_archive_through_provider;
use super::summary::{
    archive_member_summary, build_entry_summary, excluded_name, flush, matches_summary,
};
use super::{BATCH_INTERVAL, BATCH_SIZE, SearchOptions};

/// The walk configuration of one native root: hidden entries follow `show_hidden`, `.git` and the
/// excluded folder names are pruned, and the ignore files count only when `respect_ignore_files`.
fn native_walk_builder(
    root: &Path,
    options: &SearchOptions,
    max_depth: Option<usize>,
    respect_ignore_files: bool,
) -> ignore::WalkBuilder {
    let excluded_directory_names = options.excluded_directory_names.clone();
    let mut builder = ignore::WalkBuilder::new(root);
    builder
        .follow_links(false)
        .max_depth(max_depth)
        .standard_filters(false)
        .hidden(!options.show_hidden)
        .ignore(respect_ignore_files)
        .git_ignore(respect_ignore_files)
        .git_global(respect_ignore_files)
        .git_exclude(respect_ignore_files)
        .parents(respect_ignore_files)
        .filter_entry(move |entry| {
            entry.depth() == 0
                || (entry.file_name().to_str() != Some(".git")
                    && !entry.file_type().is_some_and(|kind| {
                        kind.is_dir()
                            && excluded_name(&excluded_directory_names, entry.file_name().to_str())
                    }))
        });
    builder
}

/// A sequential walk of one native root (used where the order or a cheap count is all that is
/// needed).
pub(crate) fn native_walk(
    root: &Path,
    options: &SearchOptions,
    max_depth: Option<usize>,
    respect_ignore_files: bool,
) -> ignore::Walk {
    native_walk_builder(root, options, max_depth, respect_ignore_files).build()
}

/// How many entries the parallel walker may run ahead of the consumer.
const WALK_QUEUE: usize = 4096;

/// Walks one native root on the `ignore` crate's parallel walker and streams the entries through
/// a bounded channel, so directory reads overlap with the per-entry work of the search. The
/// order is not deterministic; results are sorted for display. Cancelling, or dropping the
/// receiver, stops the walker threads.
pub(crate) fn parallel_walk(
    root: &Path,
    options: &SearchOptions,
    max_depth: Option<usize>,
    cancellation: &CancellationToken,
) -> std::sync::mpsc::Receiver<Result<ignore::DirEntry, ignore::Error>> {
    let (sender, receiver) = std::sync::mpsc::sync_channel(WALK_QUEUE);
    let walker = native_walk_builder(root, options, max_depth, options.respect_ignore_files)
        .build_parallel();
    let cancellation = cancellation.clone();
    std::thread::spawn(move || {
        walker.run(|| {
            let sender = sender.clone();
            let cancellation = cancellation.clone();
            Box::new(move |entry| {
                if cancellation.is_cancelled() || sender.send(entry).is_err() {
                    ignore::WalkState::Quit
                } else {
                    ignore::WalkState::Continue
                }
            })
        });
    });
    receiver
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_search_native(
    search_id: Uuid,
    roots: Vec<PathBuf>,
    options: &SearchOptions,
    cancellation: &CancellationToken,
    store: &SearchResultsStore,
    events: &EventBus,
    audience: &EventAudience,
    completion: CompletionCoordinator,
    execution: Arc<SearchExecutionTracker>,
    planned_mode: SearchExecutionModePayload,
    complete: bool,
    providers: &ProviderRegistry,
) {
    execution.mark_recursive();
    let ctx = SearchContext {
        search_id,
        store,
        cancellation,
        events,
        audience,
        operation_id: options.operation_id,
        execution,
        planned_mode,
    };
    let filename_mode = options
        .filename_mode
        .unwrap_or_else(|| detect_match_mode(&options.filename_query));
    let has_filename_filter = !options.filename_query.is_empty();
    let has_content_query = options.content_query.is_some();
    // Buffer carries (entry, optional content matches).
    let mut buffer: Vec<(EntrySummary, Option<Vec<ContentMatchSummary>>)> =
        Vec::with_capacity(BATCH_SIZE);
    let mut warnings_count = 0_u32;
    let mut last_flush = Instant::now();
    // Files added to the results so far; this is what the operation centre
    // shows as the search's progress count (task 0089 follow-up).
    let mut matches_found: u64 = 0;
    // The most recently examined entry, so progress events can show "currently
    // scanning: <file>" even while a long content scan finds nothing yet.
    let mut current_entry: Option<EntryRefPayload> = None;

    let mut deferred_archives: Vec<PathBuf> = Vec::new();
    let mut matched_paths = (roots.len() > 1).then(HashSet::new);
    let max_depth = if options.recurse { None } else { Some(1) };
    let mut walked_entries = 0_u64;
    let mut walked_roots: Vec<PathBuf> = Vec::new();
    'roots: for root in roots {
        walked_roots.push(root.clone());
        for entry in parallel_walk(&root, options, max_depth, cancellation) {
            if cancellation.is_cancelled() {
                break 'roots;
            }
            match entry {
                Ok(dir_entry) => {
                    let path = dir_entry.path();
                    let Some(file_type) = dir_entry.file_type() else {
                        continue;
                    };
                    if path == root {
                        continue;
                    }
                    walked_entries += 1;
                    let kind = if file_type.is_symlink() {
                        EntryKind::Symlink
                    } else if file_type.is_dir() {
                        EntryKind::Directory
                    } else if file_type.is_file() {
                        EntryKind::File
                    } else {
                        continue;
                    };
                    if !options.entry_kinds.is_empty() && !options.entry_kinds.contains(&kind) {
                        continue;
                    }
                    if has_content_query && kind != EntryKind::File {
                        continue;
                    }

                    // Archives are searched last (decompressing members can take very long): note
                    // them now, apply the filename filter to their members later.
                    if has_content_query
                        && kind == EntryKind::File
                        && (is_searchable_archive(path) || is_provider_archive(path))
                    {
                        if let Some(summary) = build_entry_summary(path)
                            && matches_summary(&summary, options)
                        {
                            deferred_archives.push(path.to_path_buf());
                        }
                        continue;
                    }

                    // Check filename match (if a filter is given).
                    if has_filename_filter {
                        let name = match dir_entry.file_name().to_str() {
                            Some(n) => n,
                            None => continue,
                        };
                        if !matches_name(
                            name,
                            &options.filename_query,
                            filename_mode,
                            options.filename_case_sensitive,
                        ) {
                            continue;
                        }
                    }

                    // Build entry summary first.
                    let Some(summary) = build_entry_summary(path) else {
                        continue;
                    };
                    if !matches_summary(&summary, options) {
                        continue;
                    }

                    if matched_paths
                        .as_mut()
                        .is_some_and(|paths| !paths.insert(path.to_path_buf()))
                    {
                        continue;
                    }

                    current_entry = Some(EntryRefPayload {
                        id: summary.id,
                        location: summary.location.clone().into(),
                    });

                    // Scan content if requested.
                    if has_content_query {
                        let content_query = options
                            .content_query
                            .as_ref()
                            .expect("has_content_query guarantees content_query is Some");
                        let runtime = tokio::runtime::Handle::current();
                        let matches =
                            match runtime.block_on(scan_file(path, content_query, cancellation)) {
                                Ok(result) => {
                                    if !result.matches.is_empty() {
                                        Some(
                                            result
                                                .matches
                                                .iter()
                                                .map(|m| ContentMatchSummary {
                                                    line_number: m.line_number,
                                                    offset: m.match_start,
                                                    length: m.match_len,
                                                })
                                                .collect(),
                                        )
                                    } else {
                                        None
                                    }
                                }
                                Err(FileScanError::Cancelled) => {
                                    cancellation.cancel();
                                    break 'roots;
                                }
                                Err(_) => {
                                    // Binary, too large, or I/O error — skip silently.
                                    None
                                }
                            };

                        // Only emit entry if we found content matches.
                        if let Some(cm) = matches {
                            matches_found += 1;
                            ctx.execution.record_match();
                            buffer.push((summary, Some(cm)));
                        }
                    } else {
                        // Filename-only search.
                        matches_found += 1;
                        ctx.execution.record_match();
                        buffer.push((summary, None));
                    }
                }
                Err(_) => {
                    warnings_count += 1;
                    ctx.execution.record_warning();
                }
            }
            // Flush on a timer regardless of whether the buffer has anything
            // in it, so a long content scan with sparse (or zero) matches
            // still reports live progress instead of appearing stalled.
            if buffer.len() >= BATCH_SIZE || last_flush.elapsed() >= BATCH_INTERVAL {
                flush(
                    &ctx,
                    &mut buffer,
                    warnings_count,
                    false,
                    matches_found,
                    current_entry.clone(),
                );
                last_flush = Instant::now();
            }
        }
    }
    // With ignore rules on, count what they kept out: a second, rule-free walk of the same roots
    // minus what the first one saw. Only when the walk ran to the end.
    if options.respect_ignore_files && !cancellation.is_cancelled() {
        let mut unfiltered = 0_u64;
        for root in &walked_roots {
            for entry in native_walk(root, options, max_depth, false) {
                if cancellation.is_cancelled() {
                    break;
                }
                if entry.is_ok_and(|entry| entry.path() != root.as_path()) {
                    unfiltered += 1;
                }
            }
        }
        if !cancellation.is_cancelled() {
            ctx.execution
                .add_skipped_by_ignore_rules(unfiltered.saturating_sub(walked_entries));
        }
    }
    // Last phase: look inside the archives that were set aside, so plain files are never held up
    // by slow decompression.
    if let Some(content_query) = options.content_query.as_ref() {
        let runtime = tokio::runtime::Handle::current();
        for archive_path in deferred_archives {
            if cancellation.is_cancelled() {
                break;
            }
            if let Some(summary) = build_entry_summary(&archive_path) {
                current_entry = Some(EntryRefPayload {
                    id: summary.id,
                    location: summary.location.clone().into(),
                });
            }
            let accept = |name: &str| {
                !has_filename_filter
                    || matches_name(
                        name,
                        &options.filename_query,
                        filename_mode,
                        options.filename_case_sensitive,
                    )
            };
            if !is_searchable_archive(&archive_path) {
                for (summary, matches) in runtime.block_on(scan_archive_through_provider(
                    providers,
                    &archive_path,
                    content_query,
                    &accept,
                    cancellation,
                )) {
                    matches_found += 1;
                    ctx.execution.record_match();
                    buffer.push((summary, Some(matches)));
                }
                flush(
                    &ctx,
                    &mut buffer,
                    warnings_count,
                    false,
                    matches_found,
                    current_entry.clone(),
                );
                continue;
            }
            for member in scan_zip(
                &archive_path,
                content_query,
                &accept,
                cancellation,
                &runtime,
            ) {
                let Some(summary) = archive_member_summary(&archive_path, &member) else {
                    continue;
                };
                matches_found += 1;
                ctx.execution.record_match();
                buffer.push((
                    summary,
                    Some(
                        member
                            .matches
                            .iter()
                            .map(|m| ContentMatchSummary {
                                line_number: m.line_number,
                                offset: m.match_start,
                                length: m.match_len,
                            })
                            .collect(),
                    ),
                ));
            }
            flush(
                &ctx,
                &mut buffer,
                warnings_count,
                false,
                matches_found,
                current_entry.clone(),
            );
        }
    }
    let is_last = complete && completion.is_last();
    flush(
        &ctx,
        &mut buffer,
        warnings_count,
        is_last,
        matches_found,
        current_entry.clone(),
    );

    if is_last && let Some(op_id) = ctx.operation_id {
        let state = if cancellation.is_cancelled() {
            OperationStatePayload::Cancelled
        } else {
            OperationStatePayload::Completed
        };
        events.publish(
            audience.clone(),
            BackendEventPayload::OperationStateChanged {
                operation_id: op_id,
                state,
            },
        );
    }
}
