use std::collections::HashSet;
use std::path::Path;

use fm_domain::{EntryKind, EntrySummary, Location};
use fm_events::ContentMatchSummary;
use fm_vfs::{ContentQuery, EntryRef, ListOptions, ProviderRegistry};
use tokio_util::sync::CancellationToken;

use super::SearchOptions;
use super::summary::{excluded_name, is_hidden};
use super::vfs::scan_vfs_file;

/// Entries per page of a flat listing.
pub(crate) const FLAT_LISTING_PAGE_SIZE: usize = 1_000;

/// Whether a file from a flat listing sits outside every hidden or excluded folder between the
/// searched `root` and itself, the way a folder-by-folder walk would have pruned them.
pub(crate) fn flat_entry_is_reachable(
    root: &Location,
    entry: &EntrySummary,
    options: &SearchOptions,
) -> bool {
    if !options.show_hidden && entry.hidden {
        return false;
    }
    let Some(relative) = entry
        .location
        .uri
        .strip_prefix(root.uri.trim_end_matches('/'))
    else {
        return true;
    };
    let mut segments: Vec<&str> = relative
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    segments.pop();
    segments.iter().all(|segment| {
        !excluded_name(&options.excluded_directory_names, Some(segment))
            && (options.show_hidden || !is_hidden(segment))
    })
}

/// Most members one archive may have scanned through the provider.
const MAX_PROVIDER_ARCHIVE_MEMBERS: usize = 50_000;

/// Searches the members of an archive the ZIP scanner cannot read (7z, RAR, tar and compressed
/// tar) through the archive provider, so every format the provider reads is covered, nested
/// archives included (task 0523). The provider's own limits bound the expanded size.
pub(crate) async fn scan_archive_through_provider(
    providers: &ProviderRegistry,
    archive_path: &Path,
    query: &ContentQuery,
    accept_name: &dyn Fn(&str) -> bool,
    cancellation: &CancellationToken,
) -> Vec<(EntrySummary, Vec<ContentMatchSummary>)> {
    const PAGE_SIZE: usize = 65_536;
    let Ok(native) = Location::from_native_path(archive_path) else {
        return Vec::new();
    };
    let Some(path_uri) = native.uri.strip_prefix("file://") else {
        return Vec::new();
    };
    let Ok(root) = Location::parse(&format!("archive://{path_uri}!")) else {
        return Vec::new();
    };
    let Ok(provider) = providers.resolve(&root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut visited = HashSet::from([root.uri.clone()]);
    let mut stack = vec![root];
    let mut scanned = 0_usize;
    while let Some(location) = stack.pop() {
        let mut entries = Vec::new();
        let mut continuation_token = None;
        loop {
            if cancellation.is_cancelled() {
                return found;
            }
            let Ok(page) = provider
                .list(
                    &location,
                    ListOptions {
                        page_size: PAGE_SIZE,
                        continuation_token,
                    },
                    cancellation.clone(),
                )
                .await
            else {
                break;
            };
            entries.extend(page.entries);
            if !page.has_more {
                break;
            }
            continuation_token = page.continuation_token;
        }
        for entry in entries {
            if cancellation.is_cancelled() || scanned >= MAX_PROVIDER_ARCHIVE_MEMBERS {
                return found;
            }
            match entry.kind {
                EntryKind::Directory => {
                    if visited.insert(entry.location.uri.clone()) {
                        stack.push(entry.location);
                    }
                }
                EntryKind::File if accept_name(&entry.name) => {
                    scanned += 1;
                    let entry_ref = EntryRef {
                        id: entry.id,
                        location: entry.location.clone(),
                    };
                    if let Ok(matches) =
                        scan_vfs_file(&*provider, &entry_ref, query, cancellation).await
                        && !matches.is_empty()
                    {
                        found.push((
                            entry,
                            matches
                                .iter()
                                .map(|m| ContentMatchSummary {
                                    line_number: m.line_number,
                                    offset: m.match_start,
                                    length: m.match_len,
                                })
                                .collect(),
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    found
}
