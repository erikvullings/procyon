use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fm_domain::EntrySummary;
use fm_events::{
    BackendEventPayload, EntryRefPayload, EventAudience, EventBus, OperationStatePayload,
    SearchExecutionModePayload,
};
use fm_search_acceleration::{
    LocalPathReference, SearchAcceleration, SearchAccelerationRequest, SearchAccelerationResult,
    SearchAccelerationScope,
};
use fm_vfs::ProviderRegistry;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::matcher::{detect_match_mode, matches_name};
use crate::store::SearchResultsStore;

use super::context::{CompletionCoordinator, SearchContext, SearchExecutionTracker};
use super::native::run_search_native;
use super::summary::{build_entry_summary, flush, matches_summary};
use super::{BATCH_SIZE, SearchOptions};

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_search_indexed(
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
    accelerator: Arc<dyn SearchAcceleration>,
    providers: &ProviderRegistry,
) {
    let ctx = SearchContext {
        search_id,
        store,
        cancellation,
        events,
        audience,
        operation_id: options.operation_id,
        execution: Arc::clone(&execution),
        planned_mode,
    };
    let filename_mode = options
        .filename_mode
        .unwrap_or_else(|| detect_match_mode(&options.filename_query));
    let mut buffer = Vec::with_capacity(BATCH_SIZE);
    let mut warnings_count = 0_u32;
    let mut matches_found = 0_u64;
    let mut current_entry = None;
    let mut fallback_roots = Vec::new();

    for root in roots {
        if cancellation.is_cancelled() {
            break;
        }
        let root_reference = match LocalPathReference::new(&root) {
            Ok(reference) => reference,
            Err(_) => {
                fallback_roots.push(root);
                continue;
            }
        };
        let request = SearchAccelerationRequest {
            root: root_reference,
            name: options.filename_query.clone(),
            case_sensitive: options.filename_case_sensitive,
            scope: SearchAccelerationScope::RecursiveDirectory,
        };
        let mut indexed_results = match accelerator.search(&request, cancellation) {
            // Nothing can also mean the index does not cover this folder (excluded from
            // Spotlight, a volume without indexing), so only a walk can say there is no match.
            Ok(results) if results.is_empty() => {
                fallback_roots.push(root);
                continue;
            }
            Ok(results) => results,
            Err(fm_search_acceleration::SearchAccelerationError::Cancelled) => {
                cancellation.cancel();
                break;
            }
            Err(_) => {
                fallback_roots.push(root);
                continue;
            }
        };
        let canonical_root = match std::fs::canonicalize(&root) {
            Ok(root) => root,
            Err(_) => {
                fallback_roots.push(root);
                continue;
            }
        };
        execution.mark_indexed();
        indexed_results.sort_by(|left, right| left.path.as_path().cmp(right.path.as_path()));
        let visible_paths = visible_indexed_paths(&canonical_root, &indexed_results, options);
        for result in indexed_results {
            if cancellation.is_cancelled() {
                break;
            }
            match indexed_entry_summary(
                &canonical_root,
                &visible_paths,
                result,
                options,
                filename_mode,
            ) {
                Ok(Some(summary)) => {
                    matches_found += 1;
                    execution.record_match();
                    current_entry = Some(EntryRefPayload {
                        id: summary.id,
                        location: summary.location.clone().into(),
                    });
                    buffer.push((summary, None));
                    if buffer.len() >= BATCH_SIZE {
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
                Ok(None) => {}
                Err(()) => {
                    warnings_count = warnings_count.saturating_add(1);
                    execution.record_warning();
                }
            }
        }
    }

    if !fallback_roots.is_empty() && !cancellation.is_cancelled() {
        run_search_native(
            search_id,
            fallback_roots,
            options,
            cancellation,
            store,
            events,
            audience,
            completion.clone(),
            Arc::clone(&execution),
            planned_mode,
            false,
            providers,
        );
    }

    let is_last = completion.is_last();
    flush(
        &ctx,
        &mut buffer,
        warnings_count,
        is_last,
        matches_found,
        current_entry,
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

fn indexed_entry_summary(
    canonical_root: &Path,
    visible_paths: &HashSet<PathBuf>,
    result: SearchAccelerationResult,
    options: &SearchOptions,
    filename_mode: crate::matcher::MatchMode,
) -> Result<Option<EntrySummary>, ()> {
    if result.is_alias {
        return Err(());
    }
    let result_metadata = std::fs::symlink_metadata(result.path.as_path()).map_err(|_| ())?;
    if result_metadata.file_type().is_symlink() {
        return Err(());
    }
    let canonical_path = std::fs::canonicalize(result.path.as_path()).map_err(|_| ())?;
    let relative = canonical_path
        .strip_prefix(canonical_root)
        .map_err(|_| ())?;
    if !visible_paths.contains(&canonical_path) {
        return Ok(None);
    }
    if relative.as_os_str().is_empty()
        || relative.components().any(|component| {
            matches!(component, std::path::Component::Normal(name) if name == ".git")
                || (!options.show_hidden
                    && matches!(component, std::path::Component::Normal(name) if name.to_string_lossy().starts_with('.')))
        })
    {
        return Ok(None);
    }
    let metadata = std::fs::symlink_metadata(&canonical_path).map_err(|_| ())?;
    if metadata.file_type().is_symlink() {
        return Err(());
    }
    match if metadata.is_dir() {
        std::fs::read_dir(&canonical_path).map(|_| ())
    } else {
        std::fs::File::open(&canonical_path).map(|_| ())
    } {
        Ok(()) => {}
        Err(_) => return Err(()),
    }
    let Some(summary) = build_entry_summary(&canonical_path) else {
        return Err(());
    };
    if !options.entry_kinds.is_empty() && !options.entry_kinds.contains(&summary.kind) {
        return Ok(None);
    }
    if !matches_name(
        &summary.name,
        &options.filename_query,
        filename_mode,
        options.filename_case_sensitive,
    ) || !matches_summary(&summary, options)
    {
        return Ok(None);
    }
    Ok(Some(summary))
}

fn visible_indexed_paths(
    canonical_root: &Path,
    results: &[SearchAccelerationResult],
    options: &SearchOptions,
) -> HashSet<PathBuf> {
    let candidates = Arc::new(
        results
            .iter()
            .filter_map(|result| std::fs::canonicalize(result.path.as_path()).ok())
            .filter(|path| path.starts_with(canonical_root))
            .collect::<HashSet<_>>(),
    );
    if candidates.is_empty() {
        return HashSet::new();
    }

    let filter_candidates = Arc::clone(&candidates);
    let filter_root = canonical_root.to_path_buf();
    ignore::WalkBuilder::new(canonical_root)
        .follow_links(false)
        .standard_filters(false)
        .hidden(!options.show_hidden)
        .ignore(options.respect_ignore_files)
        .git_ignore(options.respect_ignore_files)
        .git_global(options.respect_ignore_files)
        .git_exclude(options.respect_ignore_files)
        .parents(options.respect_ignore_files)
        .filter_entry(move |entry| {
            entry.path() == filter_root
                || filter_candidates
                    .iter()
                    .any(|candidate| candidate.starts_with(entry.path()))
        })
        .build()
        .filter_map(Result::ok)
        .map(|entry| entry.into_path())
        .filter(|path| candidates.contains(path))
        .collect()
}
