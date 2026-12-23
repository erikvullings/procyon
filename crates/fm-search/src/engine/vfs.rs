use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use fm_domain::{EntryKind, EntrySummary, Location};
use fm_events::{
    BackendEventPayload, ContentMatchSummary, EntryRefPayload, EventAudience, EventBus,
    OperationStatePayload, SearchExecutionModePayload,
};
use fm_vfs::{
    ContentMatch, ContentQuery, EntryRef, FileSystemProvider, ListOptions, ProviderCapabilities,
    ProviderRegistry, looks_like_binary, search_content,
};
use tokio::io::{AsyncReadExt, BufReader};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::matcher::{MatchMode, detect_match_mode, matches_name};
use crate::scanner::{extract_text, is_extractable, scan_text};
use crate::store::SearchResultsStore;

use super::context::{CompletionCoordinator, SearchContext, SearchExecutionTracker};
use super::flat::{FLAT_LISTING_PAGE_SIZE, flat_entry_is_reachable};
use super::summary::{excluded_name, flush, matches_summary};
use super::{BATCH_INTERVAL, BATCH_SIZE, SearchOptions};

/// Maximum bytes to scan per file during VFS content search.
const VFS_MAX_SCAN_BYTES: u64 = 10 * 1024 * 1024; // 10 MiB
/// Bytes to read for binary sniff over VFS streams.
const VFS_SNIFF_BYTES: usize = 8192;

/// Recursively traverses VFS roots using provider-neutral API.
///
/// Uses `list()` for directory enumeration and `open_read()` for content
/// scanning. No `.gitignore` awareness (not available over VFS). Symlinks
/// are tracked by URI to prevent cycles.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_search_vfs(
    search_id: Uuid,
    roots: Vec<Location>,
    options: &SearchOptions,
    cancellation: &CancellationToken,
    store: &SearchResultsStore,
    events: &EventBus,
    audience: &EventAudience,
    providers: ProviderRegistry,
    completion: CompletionCoordinator,
    execution: Arc<SearchExecutionTracker>,
    planned_mode: SearchExecutionModePayload,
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
    let mut buffer: Vec<(EntrySummary, Option<Vec<ContentMatchSummary>>)> =
        Vec::with_capacity(BATCH_SIZE);
    let mut warnings_count = 0_u32;
    let mut last_flush = Instant::now();
    let mut matches_found: u64 = 0;
    let mut current_entry: Option<EntryRefPayload> = None;
    let mut visited: HashSet<String> = HashSet::new();

    for root in roots {
        if cancellation.is_cancelled() {
            break;
        }
        let Ok(provider) = providers.resolve(&root) else {
            warnings_count += 1;
            ctx.execution.record_warning();
            continue;
        };
        let Ok(capabilities) = provider.capabilities_for(&root) else {
            warnings_count += 1;
            ctx.execution.record_warning();
            continue;
        };
        // Need LIST to enumerate; need READ if content search is requested.
        if !capabilities.contains(ProviderCapabilities::LIST)
            || (has_content_query && !capabilities.contains(ProviderCapabilities::READ))
        {
            warnings_count += 1;
            ctx.execution.record_warning();
            continue;
        }
        if !visited.insert(root.uri.clone()) {
            continue;
        }
        let mut depth = 0;
        let mut stack = vec![root];
        // A provider with a flat listing (an object store) is searched in pages of one listing
        // instead of folder by folder (task 0523).
        let mut flat_supported = options.recurse;
        // Failing that, a provider's own name search narrows a plain name query (task 0523);
        // glob and content searches still need the walk.
        let mut search_supported = options.recurse
            && has_filename_filter
            && !has_content_query
            && filename_mode == MatchMode::Substring;
        // A plain-text content query can be narrowed by the provider too (`grep -rlF` on a
        // server, task 0506): only the files it names are read here.
        let mut contents_supported = options.recurse
            && matches!(&options.content_query, Some(ContentQuery::Substring { .. }));
        let mut flat_token: Option<String> = None;
        while let Some(location) = stack.pop() {
            if cancellation.is_cancelled() {
                break;
            }
            let mut flat_entries = None;
            if flat_supported {
                match provider
                    .list_flat(
                        &location,
                        ListOptions {
                            page_size: FLAT_LISTING_PAGE_SIZE,
                            continuation_token: flat_token.take(),
                        },
                        cancellation.clone(),
                    )
                    .await
                {
                    Ok(Some(page)) => {
                        if page.has_more {
                            flat_token = page.continuation_token;
                            stack.push(location.clone());
                        }
                        flat_entries = Some(page.entries);
                    }
                    Ok(None) => flat_supported = false,
                    Err(_) => {
                        warnings_count += 1;
                        ctx.execution.record_warning();
                        continue;
                    }
                }
            }
            if flat_entries.is_none()
                && contents_supported
                && let Some(ContentQuery::Substring {
                    needle,
                    case_sensitive,
                    ..
                }) = &options.content_query
            {
                match provider
                    .search_contents(&location, needle, *case_sensitive, cancellation.clone())
                    .await
                {
                    Ok(Some(page)) => flat_entries = Some(page.entries),
                    // Not offered, or it failed: read the files while walking the folders.
                    Ok(None) | Err(_) => contents_supported = false,
                }
            }
            if flat_entries.is_none() && search_supported {
                match provider
                    .search_names(
                        &location,
                        &options.filename_query,
                        ListOptions {
                            page_size: FLAT_LISTING_PAGE_SIZE,
                            continuation_token: flat_token.take(),
                        },
                        cancellation.clone(),
                    )
                    .await
                {
                    Ok(Some(page)) => {
                        if page.has_more {
                            flat_token = page.continuation_token;
                            stack.push(location.clone());
                        }
                        flat_entries = Some(page.entries);
                    }
                    // No server-side search, or it failed: walk the folders instead.
                    Ok(None) | Err(_) => search_supported = false,
                }
            }
            let from_flat_listing = flat_entries.is_some();
            // List the whole directory. This must drain every page: a
            // directory with more entries than one page previously had its
            // remaining entries silently skipped (`page.has_more`/
            // `continuation_token` were never checked), so search results
            // over a large directory were incomplete with no indication of
            // it. A large page size means the common case is one round trip;
            // see the identical fix on `fm-application::directory::list_all`
            // (task 0156) for why a small page size is also a performance
            // problem for `LocalFileSystemProvider` specifically.
            const FULL_LISTING_PAGE_SIZE: usize = 65_536;
            let entries = if let Some(listed) = flat_entries {
                listed
                    .into_iter()
                    .filter(|entry| flat_entry_is_reachable(&location, entry, options))
                    .collect()
            } else {
                let mut entries = Vec::new();
                let mut continuation_token = None;
                let list_failed = loop {
                    if cancellation.is_cancelled() {
                        break false;
                    }
                    let page = match provider
                        .list(
                            &location,
                            ListOptions {
                                page_size: FULL_LISTING_PAGE_SIZE,
                                continuation_token,
                            },
                            cancellation.clone(),
                        )
                        .await
                    {
                        Ok(page) => page,
                        Err(_) => break true,
                    };
                    entries.extend(page.entries);
                    if !page.has_more {
                        break false;
                    }
                    continuation_token = page.continuation_token;
                };
                if list_failed {
                    warnings_count += 1;
                    ctx.execution.record_warning();
                    continue;
                }
                entries
            };

            for entry in entries {
                if !options.show_hidden && entry.hidden {
                    continue;
                }
                if entry.kind == EntryKind::Directory {
                    if excluded_name(&options.excluded_directory_names, Some(&entry.name)) {
                        continue;
                    }
                    // Track visited directories to prevent cycles (no symlinks
                    // following, but providers may return circular refs).
                    if options.recurse
                        && !from_flat_listing
                        && visited.insert(entry.location.uri.clone())
                    {
                        stack.push(entry.location.clone());
                    }
                    if !has_content_query
                        && (options.entry_kinds.is_empty()
                            || options.entry_kinds.contains(&EntryKind::Directory))
                        && (!has_filename_filter
                            || matches_name(
                                &entry.name,
                                &options.filename_query,
                                filename_mode,
                                options.filename_case_sensitive,
                            ))
                        && matches_summary(&entry, options)
                    {
                        matches_found += 1;
                        ctx.execution.record_match();
                        buffer.push((entry.clone(), None));
                    }
                    continue;
                }
                // Check recurse depth.
                if depth == 0 && !options.recurse {
                    // For non-recursive, only the root directory contents.
                    // Directories are already counted above; files at root depth
                    // are processable.
                }

                // Check filename match.
                if has_filename_filter
                    && !matches_name(
                        &entry.name,
                        &options.filename_query,
                        filename_mode,
                        options.filename_case_sensitive,
                    )
                {
                    continue;
                }
                if (!options.entry_kinds.is_empty() && !options.entry_kinds.contains(&entry.kind))
                    || !matches_summary(&entry, options)
                {
                    continue;
                }

                current_entry = Some(EntryRefPayload {
                    id: entry.id,
                    location: entry.location.clone().into(),
                });

                if has_content_query {
                    let content_query = options.content_query.as_ref().expect("safe");
                    let entry_ref = EntryRef {
                        id: entry.id,
                        location: entry.location.clone(),
                    };
                    let matches =
                        match scan_vfs_file(&*provider, &entry_ref, content_query, cancellation)
                            .await
                        {
                            Ok(m) => {
                                if !m.is_empty() {
                                    Some(
                                        m.iter()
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
                            Err(_) => None,
                        };
                    if let Some(cm) = matches {
                        matches_found += 1;
                        ctx.execution.record_match();
                        buffer.push((entry, Some(cm)));
                    }
                } else {
                    matches_found += 1;
                    ctx.execution.record_match();
                    buffer.push((entry, None));
                }
            }

            // Flush periodically.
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

            depth += 1;
        }
    }

    let is_last = completion.is_last();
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

/// VFS content scan errors.
#[derive(Debug)]
pub(crate) enum VfsScanError {
    FileTooLarge,
    Binary,
    Io,
}

/// Scans a single VFS file's content for `query`.
///
/// Reads first chunk for binary sniff, then scans the full content line by
/// line. Bounded by `VFS_MAX_SCAN_BYTES`.
pub(crate) async fn scan_vfs_file(
    provider: &dyn FileSystemProvider,
    entry: &EntryRef,
    query: &ContentQuery,
    cancellation: &CancellationToken,
) -> Result<Vec<ContentMatch>, VfsScanError> {
    let reader = provider
        .open_read(entry, cancellation.clone())
        .await
        .map_err(|_| VfsScanError::Io)?;

    // Binary sniff: read first chunk via collector.
    let mut buf_reader = BufReader::with_capacity(VFS_SNIFF_BYTES, reader);
    let mut sniff_buf = vec![0_u8; VFS_SNIFF_BYTES];
    let sniffed = buf_reader
        .read(&mut sniff_buf)
        .await
        .map_err(|_| VfsScanError::Io)?;
    if sniffed == 0 {
        return Ok(Vec::new());
    }
    let sniff = &sniff_buf[..sniffed];
    if is_extractable(sniff) {
        // Search the text of a PDF or document package, like a local one.
        let reader = provider
            .open_read(entry, cancellation.clone())
            .await
            .map_err(|_| VfsScanError::Io)?;
        let mut bytes = Vec::new();
        reader
            .take(VFS_MAX_SCAN_BYTES + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| VfsScanError::Io)?;
        if bytes.len() as u64 > VFS_MAX_SCAN_BYTES {
            return Err(VfsScanError::FileTooLarge);
        }
        let text = extract_text(bytes, cancellation)
            .await
            .map_err(|_| VfsScanError::Io)?
            .ok_or(VfsScanError::Binary)?;
        return scan_text(&text, query, cancellation)
            .await
            .map(|result| result.matches)
            .map_err(|_| VfsScanError::Io);
    }
    if looks_like_binary(sniff) {
        return Err(VfsScanError::Binary);
    }

    // Size check: try to get known size first.
    // Since we already have a BufReader wrapping the original stream, we
    // need to create a new reader for the content scan.
    let reader2 = provider
        .open_read(entry, cancellation.clone())
        .await
        .map_err(|_| VfsScanError::Io)?;

    // Scan using fm_vfs::search_content (already handles size bounds internally
    // but we need to check file_size if available).
    let size = provider.file_size(entry, cancellation.clone()).await.ok();
    if let Some(s) = size
        && s > VFS_MAX_SCAN_BYTES
    {
        return Err(VfsScanError::FileTooLarge);
    }

    let outcome = search_content(reader2, query, 500, cancellation)
        .await
        .map_err(|_| VfsScanError::Io)?;
    Ok(outcome.matches)
}
