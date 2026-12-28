import { filterEntriesAdvanced } from '../features/quick-filter/advanced-filter';
import { filterEntries, type QuickFilterMatchMode } from '../features/quick-filter/quick-filter';
import { collectRecursiveQuickFilterEntries } from '../features/quick-filter/recursive-quick-filter';
import {
  emptySelection,
  reduceSelection,
  type SelectionState,
} from '../features/selection/selection';
import {
  type SortColumn,
  type SortModel,
  sortEntries,
  sortEntriesResponsive,
} from '../features/sorting/sorting';
import { t } from '../i18n';
import type {
  DirectoryDelta,
  EntrySummary,
  Location,
  SortDescriptor,
  TabProjection,
} from '../models';
import type { ShellState } from './shell-state';

/** Frontend sort columns, by the column id the backend's sort descriptor carries. */
const SORT_COLUMNS: Readonly<Record<string, SortColumn>> = {
  'core.name': 'name',
  'core.extension': 'extension',
  'core.size': 'size',
  'core.modified': 'modified',
  'sample.fileAge': 'modified',
};

/** The frontend sort model for a tab's primary sort descriptor (none when it is not sortable here). */
export function frontendSort(sort: readonly SortDescriptor[]): SortModel {
  const descriptor = sort[0];
  if (descriptor === undefined) return [];
  const column = SORT_COLUMNS[descriptor.columnId];
  return column === undefined ? [] : [{ column, direction: descriptor.direction }];
}

/** Human label for the active sort, as shown in the status bar. */
export function sortLabel(sort: readonly SortDescriptor[]): string {
  const descriptor = sort[0];
  if (descriptor === undefined) return t('shell', 'unsorted');
  const labels: Readonly<Record<string, string>> = {
    'core.name': t('table', 'name'),
    'core.extension': t('pane', 'extension'),
    'core.size': t('table', 'size'),
    'core.modified': t('table', 'modified'),
    'sample.fileAge': t('table', 'age'),
  };
  return `${labels[descriptor.columnId] ?? descriptor.columnId} ${descriptor.direction}`;
}

/** Above this many entries sorting runs in slices, off the UI frame. */
const SYNC_SORT_LIMIT = 10_000;

/** The per-tab derivation caches the view model reads and fills (keyed by `paneId:tabId`). */
export type DirectoryViewCaches = Pick<
  ShellState,
  | 'sortedEntries'
  | 'sortRequests'
  | 'filteredEntries'
  | 'quickFilterRecursive'
  | 'quickFilterOpen'
  | 'advancedFilters'
>;

export interface DirectoryViewDeps {
  readonly caches: DirectoryViewCaches;
  /** The uncommitted quick-filter text for a tab key, if the person is typing. */
  readonly quickFilterDraft: (key: string) => string | undefined;
  /** The app-wide quick-filter match mode (task 0314). */
  readonly matchMode: () => QuickFilterMatchMode;
  readonly showHiddenFiles: () => boolean;
  readonly listChildren: (
    location: Location,
    showHidden: boolean,
    signal: AbortSignal,
  ) => Promise<readonly EntrySummary[]>;
  readonly redraw: () => void;
  /** The last say on what a tab shows, after the filters: RAW+JPEG pairs and culling (task 0518). */
  readonly present?: (key: string, entries: readonly EntrySummary[]) => readonly EntrySummary[];
}

export interface DirectoryViewModel {
  entriesSortedFor(
    key: string,
    entries: readonly EntrySummary[],
    sort: readonly SortDescriptor[],
    foldersFirst: boolean,
    groupByParentPath?: boolean,
    groupByExtension?: boolean,
  ): readonly EntrySummary[];
  entriesFilteredFor(
    key: string,
    entries: readonly EntrySummary[],
    query: string,
  ): readonly EntrySummary[];
  quickFilterQueryFor(key: string, tab: TabProjection | undefined): string;
  quickFilterOpenFor(key: string, tab: TabProjection | undefined): boolean;
  /** Task 0310: is the recursive "this folder + subfolders" quick-filter scope on for this tab? */
  quickFilterRecursiveFor(key: string): boolean;
  setQuickFilterRecursive(key: string, recursive: boolean): void;
  recursiveQuickFilterResultsFor(key: string): readonly EntrySummary[] | undefined;
  /**
   * Task 0310: (re)runs the bounded recursive walk for `key`'s current query over `baseEntries`.
   * A no-op for tabs that have never toggled the recursive scope on.
   */
  runRecursiveQuickFilter(key: string, query: string, baseEntries: readonly EntrySummary[]): void;
  /** Task 0310: flips the recursive scope for a tab and immediately re-searches the current query. */
  toggleQuickFilterScope(key: string): void;
}

/**
 * What a directory pane shows, derived from the entries and the tab's view settings: sorted
 * (cached per input and sort key, big folders in slices), quick- and advanced-filtered (with the
 * recursive scope of task 0310). Holds no state of its own beyond the caches it is given.
 */
export function createDirectoryViewModel(deps: DirectoryViewDeps): DirectoryViewModel {
  const { caches } = deps;

  function entriesSortedFor(
    key: string,
    entries: readonly EntrySummary[],
    sort: readonly SortDescriptor[],
    foldersFirst: boolean,
    groupByParentPath = false,
    groupByExtension = false,
  ): readonly EntrySummary[] {
    const cacheKey = JSON.stringify([sort, foldersFirst, groupByParentPath, groupByExtension]);
    const cached = caches.sortedEntries.get(key);
    if (cached?.input === entries && cached.key === cacheKey) {
      return cached.entries;
    }
    const model = frontendSort(sort);
    if (entries.length < SYNC_SORT_LIMIT) {
      const sorted = sortEntries(entries, model, foldersFirst, {
        groupByParentPath,
        groupByExtension,
      });
      caches.sortedEntries.set(key, { input: entries, key: cacheKey, entries: sorted });
      return sorted;
    }
    const request = {};
    caches.sortRequests.set(key, request);
    void sortEntriesResponsive(entries, model, foldersFirst, {
      groupByParentPath,
      groupByExtension,
    }).then((sorted) => {
      // A newer request for the same tab supersedes this result.
      if (caches.sortRequests.get(key) === request) {
        caches.sortedEntries.set(key, { input: entries, key: cacheKey, entries: sorted });
        caches.sortRequests.delete(key);
        deps.redraw();
      }
    });
    return cached?.entries ?? entries;
  }

  function quickFilterRecursiveFor(key: string): boolean {
    return caches.quickFilterRecursive.get(key)?.recursive === true;
  }

  function setQuickFilterRecursive(key: string, recursive: boolean): void {
    const state = caches.quickFilterRecursive.get(key) ?? {
      recursive: false,
      controller: undefined,
      results: undefined,
      base: [],
    };
    state.recursive = recursive;
    caches.quickFilterRecursive.set(key, state);
  }

  function recursiveQuickFilterResultsFor(key: string): readonly EntrySummary[] | undefined {
    return caches.quickFilterRecursive.get(key)?.results;
  }

  function entriesFilteredFor(
    key: string,
    entries: readonly EntrySummary[],
    query: string,
  ): readonly EntrySummary[] {
    const filtered = entriesMatching(key, entries, query);
    return deps.present?.(key, filtered) ?? filtered;
  }

  function entriesMatching(
    key: string,
    entries: readonly EntrySummary[],
    query: string,
  ): readonly EntrySummary[] {
    const criteria = caches.advancedFilters.criteriaFor(key);
    // Task 0310: when the recursive scope is on and a query is present, filter the walk's
    // collected results instead of just the current folder's entries.
    const source =
      quickFilterRecursiveFor(key) && query.trim() !== ''
        ? (recursiveQuickFilterResultsFor(key) ?? entries)
        : entries;
    const cached = caches.filteredEntries.get(key);
    if (cached?.input === source && cached.query === query && cached.criteria === criteria) {
      return cached.entries;
    }
    const filtered = filterEntriesAdvanced(
      filterEntries(source, query, deps.matchMode()),
      criteria,
    );
    caches.filteredEntries.set(key, { input: source, query, criteria, entries: filtered });
    return filtered;
  }

  function quickFilterQueryFor(key: string, tab: TabProjection | undefined): string {
    return deps.quickFilterDraft(key) ?? tab?.view.quickFilter?.query ?? '';
  }

  function quickFilterOpenFor(key: string, tab: TabProjection | undefined): boolean {
    return (
      caches.quickFilterOpen.get(key) === true ||
      (tab?.view.quickFilter ?? null) !== null ||
      caches.advancedFilters.isActive(key)
    );
  }

  function runRecursiveQuickFilter(
    key: string,
    query: string,
    baseEntries: readonly EntrySummary[],
  ): void {
    const state = caches.quickFilterRecursive.get(key);
    if (state === undefined) return;
    state.base = baseEntries;
    state.controller?.abort();
    if (!state.recursive || query.trim() === '') {
      state.results = undefined;
      deps.redraw();
      return;
    }
    const controller = new AbortController();
    state.controller = controller;
    state.results = undefined;
    const showHidden = deps.showHiddenFiles();
    void collectRecursiveQuickFilterEntries(
      baseEntries,
      query,
      (location, signal) => deps.listChildren(location, showHidden, signal),
      { signal: controller.signal, matchMode: deps.matchMode() },
    )
      .then((results) => {
        if (controller.signal.aborted) return;
        state.results = results;
        deps.redraw();
      })
      .catch(() => undefined);
  }

  function toggleQuickFilterScope(key: string): void {
    const next = !quickFilterRecursiveFor(key);
    setQuickFilterRecursive(key, next);
    const state = caches.quickFilterRecursive.get(key);
    if (next) {
      runRecursiveQuickFilter(key, deps.quickFilterDraft(key) ?? '', state?.base ?? []);
    } else {
      state?.controller?.abort();
      if (state) state.results = undefined;
    }
    deps.redraw();
  }

  return {
    entriesSortedFor,
    entriesFilteredFor,
    quickFilterQueryFor,
    quickFilterOpenFor,
    quickFilterRecursiveFor,
    setQuickFilterRecursive,
    recursiveQuickFilterResultsFor,
    runRecursiveQuickFilter,
    toggleQuickFilterScope,
  };
}

/** The outcome of applying an incremental delta to a folder's loaded entries. */
export interface AppliedEntryDelta {
  readonly entries: readonly EntrySummary[];
  /** The entries a removal delta took out (the editors of removed files close). */
  readonly removed: readonly EntrySummary[];
}

/**
 * Applies an `entriesAdded` / `entriesUpdated` / `entriesRemoved` delta to `current`, keeping the
 * existing order, replacing updated entries in place and appending new ones. `undefined` means
 * the delta was malformed (its payload was not an array), so the caller re-fetches the folder.
 */
export function applyEntryDelta(
  current: readonly EntrySummary[],
  delta: Exclude<DirectoryDelta, { type: 'reset' }>,
): AppliedEntryDelta | undefined {
  const byId = new Map(current.map((entry) => [entry.id, entry]));
  let removed: readonly EntrySummary[] = [];
  if (delta.type === 'entriesRemoved') {
    if (!Array.isArray(delta.entryIds)) return undefined;
    const gone = new Set<string>(delta.entryIds);
    removed = current.filter((entry) => gone.has(entry.id));
    for (const id of delta.entryIds) byId.delete(id);
  } else {
    if (!Array.isArray(delta.entries)) return undefined;
    for (const entry of delta.entries) byId.set(entry.id, entry);
  }
  const ordered = current.flatMap((entry) => {
    const next = byId.get(entry.id);
    if (next === undefined) return [];
    byId.delete(entry.id);
    return [next];
  });
  return { entries: [...ordered, ...byId.values()], removed };
}

/** A cursor to restore once a removed row (or its replacement) reappears. */
export interface PendingCursorRestoration {
  providerId: string;
  uri: string;
  kind: EntrySummary['kind'];
  fallbackCursorId: SelectionState['cursorEntryId'];
  wasSelected: boolean;
  wasAnchor: boolean;
  expiresAt: number;
}

export interface SelectionReconcileContext {
  readonly selections: Map<string, SelectionState>;
  readonly pendingCursorRestorations: Map<string, PendingCursorRestoration>;
  /** A location the person just created (new file/folder) that should get the selection. */
  readonly pendingCreatedLocation: () => string | undefined;
  readonly clearPendingCreatedLocation: () => void;
  /** `entries` of `key`'s tab as the pane shows them (sorted and filtered). */
  readonly visibleEntries: (
    key: string,
    tab: TabProjection | undefined,
    entries: readonly EntrySummary[],
  ) => readonly EntrySummary[];
  readonly now: () => number;
}

/** How long a removed cursor row is waited for before the cursor stays where it fell back to. */
const CURSOR_RESTORATION_MS = 3000;

/**
 * Keeps a tab's selection coherent after its entries changed: a just-created entry becomes the
 * selection, removed entries leave it, and a removed cursor row is restored if it comes back
 * (a rename or atomic replace) within a few seconds.
 */
export function reconcileSelectionAfterEntryChange(
  ctx: SelectionReconcileContext,
  key: string,
  tab: TabProjection | undefined,
  previousEntries: readonly EntrySummary[],
  nextEntries: readonly EntrySummary[],
): void {
  const pendingCreatedLocation = ctx.pendingCreatedLocation();
  const created =
    pendingCreatedLocation === undefined
      ? undefined
      : nextEntries.find((entry) => entry.location.uri === pendingCreatedLocation);
  if (created !== undefined) {
    ctx.pendingCursorRestorations.delete(key);
    ctx.selections.set(
      key,
      reduceSelection(emptySelection, { type: 'selectOnly', entryId: created.id }, [created.id]),
    );
    ctx.clearPendingCreatedLocation();
    return;
  }

  const selection = ctx.selections.get(key);
  if (selection === undefined) return;
  const pending = ctx.pendingCursorRestorations.get(key);
  if (
    pending !== undefined &&
    (ctx.now() > pending.expiresAt || selection.cursorEntryId !== pending.fallbackCursorId)
  ) {
    ctx.pendingCursorRestorations.delete(key);
  }
  const nextIds = new Set(nextEntries.map((entry) => entry.id));
  const removedEntryIds = previousEntries
    .filter((entry) => !nextIds.has(entry.id))
    .map((entry) => entry.id);
  const removedCursor = previousEntries.find(
    (entry) => entry.id === selection.cursorEntryId && removedEntryIds.includes(entry.id),
  );
  const restoration = ctx.pendingCursorRestorations.get(key);
  const candidate =
    removedCursor === undefined && restoration === undefined
      ? undefined
      : nextEntries.find(
          (entry) =>
            entry.location.providerId ===
              (removedCursor?.location.providerId ?? restoration?.providerId) &&
            entry.location.uri === (removedCursor?.location.uri ?? restoration?.uri) &&
            entry.kind === (removedCursor?.kind ?? restoration?.kind),
        );
  if (removedEntryIds.length === 0 && candidate === undefined) return;

  const nextSelection =
    removedEntryIds.length === 0
      ? selection
      : reduceSelection(
          selection,
          { type: 'prune', removedEntryIds },
          ctx.visibleEntries(key, tab, previousEntries).map((entry) => entry.id),
        );
  if (candidate !== undefined) {
    ctx.pendingCursorRestorations.delete(key);
    const wasSelected =
      removedCursor !== undefined
        ? selection.selectedEntryIds.includes(removedCursor.id)
        : restoration?.wasSelected;
    const wasAnchor =
      removedCursor !== undefined
        ? selection.anchorEntryId === removedCursor.id
        : restoration?.wasAnchor;
    ctx.selections.set(key, {
      ...nextSelection,
      cursorEntryId: candidate.id,
      ...(wasSelected
        ? { selectedEntryIds: [...nextSelection.selectedEntryIds, candidate.id] }
        : {}),
      ...(wasAnchor ? { anchorEntryId: candidate.id } : {}),
    });
    return;
  }
  if (removedCursor !== undefined) {
    ctx.pendingCursorRestorations.set(key, {
      providerId: removedCursor.location.providerId,
      uri: removedCursor.location.uri,
      kind: removedCursor.kind,
      fallbackCursorId: nextSelection.cursorEntryId,
      wasSelected: selection.selectedEntryIds.includes(removedCursor.id),
      wasAnchor: selection.anchorEntryId === removedCursor.id,
      expiresAt: ctx.now() + CURSOR_RESTORATION_MS,
    });
  }
  ctx.selections.set(key, nextSelection);
}
