import { describe, expect, it, vi } from 'vitest';

import { AdvancedFilterStore } from '../features/quick-filter/advanced-filter-store';
import type { QuickFilterMatchMode } from '../features/quick-filter/quick-filter';
import type { SelectionState } from '../features/selection/selection';
import type { EntrySummary, SortDescriptor, TabProjection } from '../models';
import {
  applyEntryDelta,
  createDirectoryViewModel,
  type DirectoryViewCaches,
  type DirectoryViewDeps,
  frontendSort,
  type PendingCursorRestoration,
  reconcileSelectionAfterEntryChange,
  type SelectionReconcileContext,
} from './directory-view-model';

function entry(name: string, kind: EntrySummary['kind'] = 'file'): EntrySummary {
  return {
    id: name,
    location: { providerId: 'local', uri: `file:///${name}` },
    name,
    kind,
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  };
}

function caches(): DirectoryViewCaches {
  return {
    sortedEntries: new Map(),
    sortRequests: new Map(),
    filteredEntries: new Map(),
    quickFilterRecursive: new Map(),
    quickFilterOpen: new Map(),
    advancedFilters: new AdvancedFilterStore(),
  };
}

function setup(overrides: Partial<DirectoryViewDeps> = {}) {
  const drafts = new Map<string, string>();
  const deps: DirectoryViewDeps = {
    caches: caches(),
    quickFilterDraft: (key) => drafts.get(key),
    matchMode: () => 'contains' as QuickFilterMatchMode,
    showHiddenFiles: () => false,
    listChildren: async () => [],
    redraw: vi.fn(),
    ...overrides,
  };
  return { deps, drafts, view: createDirectoryViewModel(deps) };
}

const byName: readonly SortDescriptor[] = [{ columnId: 'core.name', direction: 'ascending' }];

describe('frontendSort', () => {
  it('maps the primary descriptor and ignores columns the frontend cannot sort', () => {
    expect(frontendSort(byName)).toEqual([{ column: 'name', direction: 'ascending' }]);
    expect(frontendSort([{ columnId: 'plugin.custom', direction: 'ascending' }])).toEqual([]);
    expect(frontendSort([])).toEqual([]);
  });
});

describe('entriesSortedFor', () => {
  it('sorts with folders first and reuses the cached result for the same input and sort', () => {
    const { view } = setup();
    const entries = [entry('b.txt'), entry('a.txt'), entry('docs', 'directory')];

    const sorted = view.entriesSortedFor('p:t', entries, byName, true);

    expect(sorted.map(({ name }) => name)).toEqual(['docs', 'a.txt', 'b.txt']);
    expect(view.entriesSortedFor('p:t', entries, byName, true)).toBe(sorted);
    expect(view.entriesSortedFor('p:t', entries, byName, false)).not.toBe(sorted);
  });

  it('keeps caches per tab key', () => {
    const { view } = setup();
    const entries = [entry('b'), entry('a')];

    const first = view.entriesSortedFor('p:one', entries, byName, false);
    const second = view.entriesSortedFor('p:two', entries, byName, false);

    expect(first).not.toBe(second);
    expect(first).toEqual(second);
  });
});

describe('quick filter state', () => {
  const tab = (query: string | undefined): TabProjection =>
    ({
      view: { quickFilter: query === undefined ? null : { query } },
    }) as unknown as TabProjection;

  it('prefers the uncommitted draft over the persisted query', () => {
    const { view, drafts } = setup();

    expect(view.quickFilterQueryFor('p:t', tab('saved'))).toBe('saved');
    drafts.set('p:t', 'typing');
    expect(view.quickFilterQueryFor('p:t', tab('saved'))).toBe('typing');
    expect(view.quickFilterQueryFor('p:other', undefined)).toBe('');
  });

  it('is open when a local flag, a persisted filter or an advanced filter is set', () => {
    const { view, deps } = setup();
    expect(view.quickFilterOpenFor('p:t', tab(undefined))).toBe(false);

    deps.caches.quickFilterOpen.set('p:t', true);
    expect(view.quickFilterOpenFor('p:t', tab(undefined))).toBe(true);
    expect(view.quickFilterOpenFor('p:other', tab('x'))).toBe(true);
  });

  it('filters entries by the query and caches the result', () => {
    const { view } = setup();
    const entries = [entry('report.txt'), entry('photo.png')];

    const filtered = view.entriesFilteredFor('p:t', entries, 'rep');

    expect(filtered.map(({ name }) => name)).toEqual(['report.txt']);
    expect(view.entriesFilteredFor('p:t', entries, 'rep')).toBe(filtered);
  });
});

describe('recursive quick filter scope (task 0310)', () => {
  it('searches subfolders when toggled on and filters the walk results, not the folder', async () => {
    const nested = entry('report-final.txt');
    const listChildren = vi.fn(async () => [nested]);
    const { view, deps, drafts } = setup({ listChildren });
    const base = [entry('sub', 'directory')];
    drafts.set('p:t', 'report');

    view.setQuickFilterRecursive('p:t', false);
    view.runRecursiveQuickFilter('p:t', 'report', base);
    view.toggleQuickFilterScope('p:t');

    expect(view.quickFilterRecursiveFor('p:t')).toBe(true);
    await vi.waitFor(() => expect(view.recursiveQuickFilterResultsFor('p:t')).toBeDefined());
    expect(listChildren).toHaveBeenCalled();
    expect(view.entriesFilteredFor('p:t', base, 'report').map(({ name }) => name)).toEqual([
      'report-final.txt',
    ]);
    expect(deps.redraw).toHaveBeenCalled();
  });

  it('drops the results when toggled off', async () => {
    const { view, drafts } = setup({ listChildren: async () => [entry('report.txt')] });
    drafts.set('p:t', 'report');
    view.setQuickFilterRecursive('p:t', false);
    view.runRecursiveQuickFilter('p:t', 'report', [entry('sub', 'directory')]);
    view.toggleQuickFilterScope('p:t');
    await vi.waitFor(() => expect(view.recursiveQuickFilterResultsFor('p:t')).toBeDefined());

    view.toggleQuickFilterScope('p:t');

    expect(view.quickFilterRecursiveFor('p:t')).toBe(false);
    expect(view.recursiveQuickFilterResultsFor('p:t')).toBeUndefined();
  });

  it('does nothing for a tab that never used the recursive scope', () => {
    const listChildren = vi.fn(async () => []);
    const { view } = setup({ listChildren });

    view.runRecursiveQuickFilter('p:t', 'x', [entry('sub', 'directory')]);

    expect(listChildren).not.toHaveBeenCalled();
  });
});

describe('applyEntryDelta', () => {
  const current = [entry('a'), entry('b'), entry('c')];

  it('replaces updated entries in place and appends new ones', () => {
    const renamed = { ...entry('b'), name: 'b2' };

    const result = applyEntryDelta(current, {
      type: 'entriesUpdated',
      revision: 2,
      entries: [renamed, entry('d')],
    });

    expect(result?.entries.map(({ name }) => name)).toEqual(['a', 'b2', 'c', 'd']);
    expect(result?.removed).toEqual([]);
  });

  it('removes entries by id and reports them', () => {
    const result = applyEntryDelta(current, {
      type: 'entriesRemoved',
      revision: 2,
      entryIds: ['b'],
    });

    expect(result?.entries.map(({ name }) => name)).toEqual(['a', 'c']);
    expect(result?.removed.map(({ name }) => name)).toEqual(['b']);
  });

  it('reports a malformed payload so the caller re-fetches', () => {
    expect(
      applyEntryDelta(current, {
        type: 'entriesRemoved',
        revision: 2,
        entryIds: 'b' as unknown as string[],
      }),
    ).toBeUndefined();
    expect(
      applyEntryDelta(current, {
        type: 'entriesAdded',
        revision: 2,
        entries: undefined as unknown as EntrySummary[],
      }),
    ).toBeUndefined();
  });
});

describe('reconcileSelectionAfterEntryChange', () => {
  function context(overrides: Partial<SelectionReconcileContext> = {}) {
    const selections = new Map<string, SelectionState>();
    const pendingCursorRestorations = new Map<string, PendingCursorRestoration>();
    const ctx: SelectionReconcileContext = {
      selections,
      pendingCursorRestorations,
      pendingCreatedLocation: () => undefined,
      clearPendingCreatedLocation: vi.fn(),
      visibleEntries: (_key, _tab, entries) => entries,
      now: () => 1000,
      ...overrides,
    };
    return { ctx, selections, pendingCursorRestorations };
  }

  it('selects an entry the person just created and clears the marker', () => {
    const created = entry('new.txt');
    const clear = vi.fn();
    const { ctx, selections } = context({
      pendingCreatedLocation: () => created.location.uri,
      clearPendingCreatedLocation: clear,
    });

    reconcileSelectionAfterEntryChange(ctx, 'p:t', undefined, [entry('a')], [entry('a'), created]);

    expect(selections.get('p:t')?.selectedEntryIds).toEqual(['new.txt']);
    expect(clear).toHaveBeenCalledOnce();
  });

  it('prunes removed entries from the selection', () => {
    const { ctx, selections } = context();
    selections.set('p:t', {
      selectedEntryIds: ['a', 'b'],
      cursorEntryId: 'a',
      anchorEntryId: 'a',
    });

    reconcileSelectionAfterEntryChange(
      ctx,
      'p:t',
      undefined,
      [entry('a'), entry('b'), entry('c')],
      [entry('a'), entry('c')],
    );

    expect(selections.get('p:t')?.selectedEntryIds).toEqual(['a']);
  });

  it('remembers a removed cursor row and restores it when it reappears', () => {
    const { ctx, selections, pendingCursorRestorations } = context();
    selections.set('p:t', { selectedEntryIds: [], cursorEntryId: 'b' });
    const before = [entry('a'), entry('b'), entry('c')];

    reconcileSelectionAfterEntryChange(ctx, 'p:t', undefined, before, [entry('a'), entry('c')]);
    expect(pendingCursorRestorations.get('p:t')).toMatchObject({
      uri: 'file:///b',
      expiresAt: 4000,
    });

    reconcileSelectionAfterEntryChange(ctx, 'p:t', undefined, [entry('a'), entry('c')], before);
    expect(selections.get('p:t')?.cursorEntryId).toBe('b');
    expect(pendingCursorRestorations.has('p:t')).toBe(false);
  });

  it('leaves a tab without a selection alone', () => {
    const { ctx, selections } = context();

    reconcileSelectionAfterEntryChange(ctx, 'p:t', undefined, [entry('a')], []);

    expect(selections.size).toBe(0);
  });
});
