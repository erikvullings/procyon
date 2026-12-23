use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};

use fm_domain::{EntryKind, OperationId};
use fm_events::{EventAudience, EventBus, SearchExecutionModePayload};
use fm_search_acceleration::{
    SearchAcceleration, SearchAccelerationPredicate, SearchAccelerationScope,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::store::SearchResultsStore;

use super::SearchOptions;

/// Walks every root depth-first, streaming matches in batches.
///
/// When a content query is provided, files that pass the filename filter
/// (or all files if the filename query is empty) are scanned for content
/// matches. Binary files and oversized files are skipped.
///
/// Symlinks are never followed (`follow_links(false)`), which both keeps
/// traversal cycle-free without a visited-inode set and matches the
/// "no symlink-following by default" requirement. Unreadable directories
/// increment a warning counter instead of aborting the whole search.
///
/// Traversal uses the `ignore` crate (the same traversal engine ripgrep is
/// built on) rather than a plain recursive walk: it respects `.gitignore`/
/// `.ignore`/global git-ignore rules, so build output and dependency
/// directories (`target/`, `node_modules/`, `dist/`, ...) are pruned
/// entirely instead of being descended into on every search — this was the
/// dominant cost of a repository-rooted search, far more than raw syscall
/// overhead. `.git` is pruned explicitly (`filter_entry`) as a belt-and-
/// braces measure regardless of hidden-file settings, since its object
/// database is never useful search content. When `show_hidden` is `false`,
/// dotfiles/dot-directories are pruned too (`hidden(true)`); when `true`,
/// only ignored/`.git` content is skipped.
/// Immutable context shared by every [`flush`](super::summary::flush) call within a single search run.
pub(crate) struct SearchContext<'a> {
    pub(crate) search_id: Uuid,
    pub(crate) store: &'a SearchResultsStore,
    pub(crate) cancellation: &'a CancellationToken,
    pub(crate) events: &'a EventBus,
    pub(crate) audience: &'a EventAudience,
    pub(crate) operation_id: Option<OperationId>,
    pub(crate) execution: Arc<SearchExecutionTracker>,
    pub(crate) planned_mode: SearchExecutionModePayload,
}

/// Runtime execution paths that have contributed to a search result set.
#[derive(Default)]
pub(crate) struct SearchExecutionTracker {
    paths: AtomicU8,
    matches_found: AtomicU64,
    warnings_count: AtomicU32,
    skipped_by_ignore_rules: AtomicU64,
}

impl SearchExecutionTracker {
    const INDEXED: u8 = 0b01;
    const RECURSIVE: u8 = 0b10;

    pub(crate) fn mark_indexed(&self) {
        self.paths.fetch_or(Self::INDEXED, Ordering::Relaxed);
    }

    pub(crate) fn mark_recursive(&self) {
        self.paths.fetch_or(Self::RECURSIVE, Ordering::Relaxed);
    }

    pub(crate) fn record_match(&self) {
        self.matches_found.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn record_warning(&self) {
        self.warnings_count.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn add_skipped_by_ignore_rules(&self, count: u64) {
        self.skipped_by_ignore_rules
            .fetch_add(count, Ordering::Relaxed);
    }

    pub(crate) fn skipped_by_ignore_rules(&self) -> u64 {
        self.skipped_by_ignore_rules.load(Ordering::Relaxed)
    }

    pub(crate) fn totals(&self) -> (u64, u32) {
        (
            self.matches_found.load(Ordering::Relaxed),
            self.warnings_count.load(Ordering::Relaxed),
        )
    }

    pub(crate) fn mode_or(
        &self,
        fallback: SearchExecutionModePayload,
    ) -> SearchExecutionModePayload {
        match self.paths.load(Ordering::Relaxed) {
            Self::INDEXED => SearchExecutionModePayload::Indexed,
            Self::RECURSIVE => SearchExecutionModePayload::LiveRecursive,
            0b11 => SearchExecutionModePayload::Mixed,
            _ => fallback,
        }
    }
}

pub(crate) fn execution_mode(has_indexed: bool, has_recursive: bool) -> SearchExecutionModePayload {
    match (has_indexed, has_recursive) {
        (true, false) => SearchExecutionModePayload::Indexed,
        (false, true) => SearchExecutionModePayload::LiveRecursive,
        (true, true) => SearchExecutionModePayload::Mixed,
        (false, false) => SearchExecutionModePayload::LiveRecursive,
    }
}

pub(crate) fn can_accelerate(
    options: &SearchOptions,
    filename_mode: crate::matcher::MatchMode,
    accelerator: &dyn SearchAcceleration,
) -> bool {
    if options.filename_query.is_empty()
        || filename_mode != crate::matcher::MatchMode::Substring
        || !options.recurse
        || options.content_query.is_some()
        || !options.git_statuses.is_empty()
        || !options.excluded_directory_names.is_empty()
        || options.entry_kinds.contains(&EntryKind::Symlink)
    {
        return false;
    }
    let predicate = if options.filename_case_sensitive {
        SearchAccelerationPredicate::CaseSensitiveNameSubstring
    } else {
        SearchAccelerationPredicate::NameSubstring
    };
    accelerator
        .capabilities()
        .supports(predicate, SearchAccelerationScope::RecursiveDirectory)
}

/// Shared completion state for coordinated multi-path searches.
///
/// When both native and VFS paths are active, each owns a handle. Completion
/// is only emitted when the last handle finishes.
#[derive(Clone)]
pub(crate) struct CompletionCoordinator {
    pub(crate) total_paths: usize,
    /// Atomic tracking is needed since native runs on blocking thread,
    /// VFS runs on async thread.
    pub(crate) finished_paths: Arc<std::sync::atomic::AtomicUsize>,
}

impl CompletionCoordinator {
    fn finished_when_current_ends(&self) -> usize {
        self.finished_paths
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1
    }

    #[allow(clippy::wrong_self_convention)]
    pub(crate) fn is_last(self) -> bool {
        self.finished_when_current_ends() == self.total_paths
    }
}
