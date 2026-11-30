import { describe, expect, it } from 'vitest';
import {
  addSidebarEntry,
  addToolbarAction,
  DEFAULT_TOOLBAR_LAYOUT,
  insertSidebarEntry,
  moveSidebarEntry,
  moveToolbarItem,
  overflowSplit,
  readToolbarLayout,
  removeSidebarEntry,
  removeToolbarItem,
  resetToolbarLayout,
  setToolbarLabelMode,
  shownToolbarLists,
  splitToolbarLayout,
  TOOLBAR_LAYOUT_VERSION,
  type ToolbarLayout,
  toolbarLayoutsEqual,
  visibleSidebarEntries,
} from './toolbar-layout.ts';

const sample: ToolbarLayout = {
  version: TOOLBAR_LAYOUT_VERSION,
  items: [
    { kind: 'action', actionId: 'core.parent', labels: 'icon' },
    { kind: 'separator' },
    { kind: 'action', actionId: 'core.palette', labels: 'icon-text' },
  ],
  sidebar: [],
};

describe('default toolbar layout', () => {
  it('matches the toolbar the shell draws at normal width, in order', () => {
    expect(DEFAULT_TOOLBAR_LAYOUT.items.slice(0, 5)).toEqual([
      { kind: 'action', actionId: 'client.back', labels: 'icon' },
      { kind: 'action', actionId: 'client.forward', labels: 'icon' },
      { kind: 'action', actionId: 'core.parent', labels: 'icon' },
      { kind: 'separator' },
      { kind: 'action', actionId: 'core.findFiles', labels: 'icon' },
    ]);
    expect(DEFAULT_TOOLBAR_LAYOUT.items.at(-1)).toEqual({
      kind: 'action',
      actionId: 'core.palette',
      labels: 'icon',
    });
  });

  it('lists each action at most once', () => {
    const ids = DEFAULT_TOOLBAR_LAYOUT.items.flatMap((item) =>
      item.kind === 'action' ? [item.actionId] : [],
    );
    expect(new Set(ids).size).toBe(ids.length);
  });
});

describe('readToolbarLayout', () => {
  it('returns a current, well-formed document unchanged', () => {
    const read = readToolbarLayout(sample);
    expect(read).toEqual({ layout: sample, newerVersion: false });
  });

  it('falls back to the default for missing or malformed input', () => {
    expect(readToolbarLayout(undefined)).toEqual({
      layout: DEFAULT_TOOLBAR_LAYOUT,
      newerVersion: false,
    });
    expect(readToolbarLayout('nonsense').layout).toEqual(DEFAULT_TOOLBAR_LAYOUT);
    expect(readToolbarLayout({ version: 1, items: 'x' }).layout).toEqual(DEFAULT_TOOLBAR_LAYOUT);
  });

  it('drops malformed items and duplicate actions, keeping the first occurrence', () => {
    const read = readToolbarLayout({
      version: 1,
      items: [
        { kind: 'action', actionId: 'core.parent', labels: 'icon' },
        { kind: 'action', actionId: 'core.parent', labels: 'icon-text' },
        { kind: 'action', actionId: '', labels: 'icon' },
        { kind: 'action', actionId: 'core.copy', labels: 'huge' },
        { kind: 'mystery' },
        { kind: 'separator' },
      ],
    });
    expect(read.layout.items).toEqual([
      { kind: 'action', actionId: 'core.parent', labels: 'icon' },
      { kind: 'separator' },
    ]);
  });

  it('flags a document written by a newer version so callers do not overwrite it', () => {
    const read = readToolbarLayout({ version: TOOLBAR_LAYOUT_VERSION + 1, items: [] });
    expect(read.newerVersion).toBe(true);
    expect(read.layout).toEqual(DEFAULT_TOOLBAR_LAYOUT);
  });
});

describe('editing the layout', () => {
  it('adds an action at the end, or at a given index', () => {
    const appended = addToolbarAction(sample, 'core.copy');
    expect(appended.items.at(-1)).toEqual({
      kind: 'action',
      actionId: 'core.copy',
      labels: 'icon',
    });
    const inserted = addToolbarAction(sample, 'core.copy', 0);
    expect(inserted.items[0]).toEqual({ kind: 'action', actionId: 'core.copy', labels: 'icon' });
  });

  it('clamps an out-of-range insertion index instead of splicing from the end', () => {
    const inserted = addToolbarAction(sample, 'core.copy', -1);
    expect(inserted.items[0]).toEqual({ kind: 'action', actionId: 'core.copy', labels: 'icon' });
    expect(addToolbarAction(sample, 'core.copy', 99).items.at(-1)).toEqual({
      kind: 'action',
      actionId: 'core.copy',
      labels: 'icon',
    });
  });

  it('does not add an action that is already placed', () => {
    expect(addToolbarAction(sample, 'core.parent')).toBe(sample);
  });

  it('removes the item at an index', () => {
    expect(removeToolbarItem(sample, 1).items).toEqual([
      { kind: 'action', actionId: 'core.parent', labels: 'icon' },
      { kind: 'action', actionId: 'core.palette', labels: 'icon-text' },
    ]);
  });

  it('moves an item from one index to another', () => {
    expect(moveToolbarItem(sample, 2, 0).items.map((item) => item.kind)).toEqual([
      'action',
      'action',
      'separator',
    ]);
    expect(moveToolbarItem(sample, 0, 0)).toBe(sample);
  });

  it('sets the label mode of an action and ignores separators', () => {
    const iconOnly = setToolbarLabelMode(sample, 2, 'icon');
    expect(iconOnly.items[2]).toEqual({ kind: 'action', actionId: 'core.palette', labels: 'icon' });
    expect(setToolbarLabelMode(sample, 1, 'icon-text')).toBe(sample);
  });

  it('never mutates the layout it was given', () => {
    const snapshot = structuredClone(sample);
    addToolbarAction(sample, 'core.copy');
    removeToolbarItem(sample, 0);
    moveToolbarItem(sample, 0, 2);
    setToolbarLabelMode(sample, 0, 'icon-text');
    expect(sample).toEqual(snapshot);
  });
});

describe('reset and equality', () => {
  it('reset restores the default layout exactly', () => {
    const reset = resetToolbarLayout();
    expect(toolbarLayoutsEqual(reset, DEFAULT_TOOLBAR_LAYOUT)).toBe(true);
    expect(toolbarLayoutsEqual(sample, DEFAULT_TOOLBAR_LAYOUT)).toBe(false);
  });
});

describe('overflow marker and sidebar entries', () => {
  it('keeps only the first overflow marker when reading', () => {
    const read = readToolbarLayout({
      version: 1,
      items: [{ kind: 'overflow' }, { kind: 'overflow' }],
    });
    expect(read.layout.items).toEqual([{ kind: 'overflow' }]);
  });

  it('splits toolbar items at the overflow marker and reports the actions behind it', () => {
    const layout: ToolbarLayout = {
      version: 1,
      items: [
        { kind: 'action', actionId: 'core.parent', labels: 'icon' },
        { kind: 'overflow' },
        { kind: 'action', actionId: 'core.copy', labels: 'icon' },
        { kind: 'separator' },
        { kind: 'action', actionId: 'core.palette', labels: 'icon' },
      ],
      sidebar: [],
    };
    expect(overflowSplit(layout)).toEqual({
      inline: [{ kind: 'action', actionId: 'core.parent', labels: 'icon' }],
      overflow: ['core.copy', 'core.palette'],
    });
  });

  it('reports no overflow when the layout has no marker', () => {
    expect(overflowSplit(DEFAULT_TOOLBAR_LAYOUT).overflow).toEqual([]);
  });

  it('reads sidebar entries of both kinds, dropping malformed and repeated ones', () => {
    const read = readToolbarLayout({
      version: 1,
      items: [],
      sidebar: [
        { kind: 'action', actionId: 'core.copy' },
        { kind: 'action', actionId: 'core.copy' },
        { kind: 'favourite', locationUri: 'file:///home/a' },
        { kind: 'favourite', locationUri: '' },
        { kind: 'action', actionId: '' },
        'core.palette',
        { kind: 'mystery' },
      ],
    });
    expect(read.layout.sidebar).toEqual([
      { kind: 'action', actionId: 'core.copy' },
      { kind: 'favourite', locationUri: 'file:///home/a' },
    ]);
  });

  it('adds, moves and removes sidebar entries without changing toolbar items', () => {
    const copy = { kind: 'action', actionId: 'core.copy' } as const;
    const palette = { kind: 'action', actionId: 'core.palette' } as const;
    const favourite = { kind: 'favourite', locationUri: 'file:///home/a' } as const;
    const base: ToolbarLayout = { ...DEFAULT_TOOLBAR_LAYOUT, sidebar: [copy] };
    const added = addSidebarEntry(base, palette);
    expect(added.sidebar).toEqual([copy, palette]);
    expect(added.items).toEqual(base.items);
    expect(addSidebarEntry(added, copy)).toBe(added);
    expect(addSidebarEntry(added, favourite).sidebar).toEqual([copy, palette, favourite]);
    expect(insertSidebarEntry(added, favourite, 1).sidebar).toEqual([copy, favourite, palette]);
    expect(insertSidebarEntry(added, favourite, 99).sidebar).toEqual([copy, palette, favourite]);
    expect(moveSidebarEntry(added, 1, 0).sidebar).toEqual([palette, copy]);
    expect(removeSidebarEntry(added, 0).sidebar).toEqual([palette]);
  });

  it('keeps every separator of the sidebar while a command or favourite is listed once', () => {
    const read = readToolbarLayout({
      version: 1,
      items: [],
      sidebar: [
        { kind: 'action', actionId: 'core.copy' },
        { kind: 'separator' },
        { kind: 'action', actionId: 'core.copy' },
        { kind: 'separator' },
        { kind: 'action', actionId: 'core.palette' },
      ],
    });
    expect(read.layout.sidebar).toEqual([
      { kind: 'action', actionId: 'core.copy' },
      { kind: 'separator' },
      { kind: 'separator' },
      { kind: 'action', actionId: 'core.palette' },
    ]);
    // Adding a separator is never refused as a repeat.
    const once = insertSidebarEntry(read.layout, { kind: 'separator' }, 1);
    expect(once.sidebar.filter((entry) => entry.kind === 'separator')).toHaveLength(3);
  });

  it('draws a separator only between two commands', () => {
    const a = { kind: 'action', actionId: 'a' } as const;
    const b = { kind: 'action', actionId: 'b' } as const;
    const c = { kind: 'favourite', locationUri: 'file:///x' } as const;
    const rule = { kind: 'separator' } as const;
    expect(visibleSidebarEntries([a, rule, b])).toEqual([a, rule, b]);
    // None at the ends, and a run of them is one.
    expect(visibleSidebarEntries([rule, a, rule, rule, b, rule])).toEqual([a, rule, b]);
    expect(visibleSidebarEntries([a, rule, rule, rule, c])).toEqual([a, rule, c]);
    expect(visibleSidebarEntries([rule, rule])).toEqual([]);
    expect(visibleSidebarEntries([])).toEqual([]);
  });

  it('counts sidebar entries in equality', () => {
    expect(
      toolbarLayoutsEqual(
        { ...DEFAULT_TOOLBAR_LAYOUT, sidebar: [{ kind: 'action', actionId: 'core.copy' }] },
        DEFAULT_TOOLBAR_LAYOUT,
      ),
    ).toBe(false);
  });
});

describe('shown toolbar split', () => {
  const actionIds = (ids: readonly { kind: string; actionId?: string }[]): string[] =>
    ids.flatMap((item) => (item.kind === 'action' && item.actionId ? [item.actionId] : []));

  it('keeps the compact controls on the bar and moves the rest to More actions when nothing is saved', () => {
    const lists = shownToolbarLists({
      layout: DEFAULT_TOOLBAR_LAYOUT,
      saved: false,
      compact: true,
      visibleCount: undefined,
    });
    expect(actionIds(lists.bar)).toEqual([
      'client.back',
      'client.forward',
      'core.parent',
      'core.findFiles',
      'core.palette',
    ]);
    expect(lists.bar.some((item) => item.kind === 'separator')).toBe(false);
    expect(actionIds(lists.more)).toEqual([
      'client.searchKnowledge',
      'client.exploreThemes',
      'client.basketAdd',
      'client.basketToggle',
      'core.compareDirectories',
      'client.syncBrowsing',
    ]);
  });

  it('keeps the full default bar when compact is off and nothing is saved', () => {
    const lists = shownToolbarLists({
      layout: DEFAULT_TOOLBAR_LAYOUT,
      saved: false,
      compact: false,
      visibleCount: undefined,
    });
    expect(lists.bar).toEqual(splitToolbarLayout(DEFAULT_TOOLBAR_LAYOUT).bar);
    expect(lists.more).toEqual([]);
  });

  it('fits a saved layout to the measured width, starting More actions at the first shed action', () => {
    const lists = shownToolbarLists({
      layout: DEFAULT_TOOLBAR_LAYOUT,
      saved: true,
      compact: true,
      visibleCount: 4,
    });
    expect(actionIds(lists.bar)).toEqual([
      'client.back',
      'client.forward',
      'core.parent',
      'core.findFiles',
    ]);
    expect(lists.bar.at(-1)).toEqual({
      kind: 'action',
      actionId: 'core.findFiles',
      labels: 'icon',
    });
    expect(actionIds(lists.more)[0]).toBe('client.searchKnowledge');
    expect(actionIds(lists.more)).toHaveLength(7);
  });

  it('ignores compact mode for a saved layout', () => {
    const lists = shownToolbarLists({
      layout: DEFAULT_TOOLBAR_LAYOUT,
      saved: true,
      compact: true,
      visibleCount: undefined,
    });
    expect(lists.bar).toEqual(splitToolbarLayout(DEFAULT_TOOLBAR_LAYOUT).bar);
    expect(lists.more).toEqual([]);
  });
});
