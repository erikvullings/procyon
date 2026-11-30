// @vitest-environment jsdom
import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { ActionDescriptor } from '../../models';
import { DEFAULT_TOOLBAR_LAYOUT, type ToolbarLayout } from '../../models/toolbar-layout';
import {
  type ToolbarLayoutDraft,
  ToolbarLayoutEditor,
  toolbarActionLabel,
} from './toolbar-layout-editor';

const copyAction = {
  id: 'core.copy',
  title: 'Copy',
  category: 'fileOperations',
  source: { kind: 'core' },
  defaultShortcuts: [],
  contextRequirements: {},
} as unknown as ActionDescriptor;

const favouriteProjects = {
  label: 'Projects',
  location: { providerId: 'local', uri: 'file:///home/a/projects' },
} as const;

let root: HTMLDivElement;

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
  vi.restoreAllMocks();
});

function mountEditor(
  client: MockFileManagerClient,
  onDraft = vi.fn(),
  shown: { compact?: boolean; visibleCount?: number } = {},
): { onDraft: typeof onDraft } {
  m.mount(root, {
    view: () =>
      m(ToolbarLayoutEditor, {
        client,
        actions: [copyAction],
        favourites: [favouriteProjects],
        compact: shown.compact ?? false,
        visibleCount: shown.visibleCount,
        onDraftChange: onDraft,
      }),
  });
  return { onDraft };
}

/** The lists in order: bar, More actions, toolbar available, sidebar current, sidebar available. */
const lists = (): HTMLElement[] => [
  ...root.querySelectorAll<HTMLElement>('.toolbar-transfer-list'),
];
/** The last staged toolbar edit, which the settings Save button would persist. */
const draftOf = (onDraft: {
  readonly mock: { readonly lastCall: readonly unknown[] | undefined };
}): ToolbarLayoutDraft | undefined => onDraft.mock.lastCall?.[0] as ToolbarLayoutDraft | undefined;
const itemsOf = (list: number): HTMLButtonElement[] => [
  ...(lists()[list]?.querySelectorAll<HTMLButtonElement>('.toolbar-transfer-item') ?? []),
];
const itemNamed = (list: number, name: string): HTMLButtonElement | undefined =>
  itemsOf(list).find((item) => item.textContent?.trim() === name);
const button = (selector: string): HTMLButtonElement | null =>
  root.querySelector<HTMLButtonElement>(selector);

describe('ToolbarLayoutEditor', () => {
  it('lists the shipped toolbar on the left and what can be added on the right', async () => {
    mountEditor(new MockFileManagerClient());
    await vi.waitFor(() => expect(itemsOf(0).length).toBe(DEFAULT_TOOLBAR_LAYOUT.items.length));
    expect(itemNamed(2, 'Separator')).toBeDefined();
    expect(itemNamed(2, 'Copy')).toBeDefined();
    expect(itemNamed(0, 'Copy')).toBeUndefined();
  });

  it('removing the selected entry from the left stages the layout until settings Save', async () => {
    const client = new MockFileManagerClient();
    const { onDraft } = mountEditor(client);
    await vi.waitFor(() => expect(itemsOf(0).length).toBeGreaterThan(0));
    itemsOf(0)[0]?.click();
    await vi.waitFor(() => expect(button('.toolbar-transfer-remove')?.disabled).toBe(false));
    button('.toolbar-transfer-remove')?.click();
    await vi.waitFor(() =>
      expect(draftOf(onDraft)?.layout.items).toEqual(DEFAULT_TOOLBAR_LAYOUT.items.slice(1)),
    );
    expect(draftOf(onDraft)?.reset).toBe(false);
    // Nothing is persisted until the settings Save button runs.
    expect(await client.getToolbarLayout()).toBeUndefined();
  });

  it('moves the selected entry down with the down arrow', async () => {
    const client = new MockFileManagerClient();
    const { onDraft } = mountEditor(client);
    await vi.waitFor(() => expect(itemsOf(0).length).toBeGreaterThan(1));
    itemsOf(0)[0]?.click();
    await vi.waitFor(() => expect(button('.toolbar-transfer-down')?.disabled).toBe(false));
    button('.toolbar-transfer-down')?.click();
    await vi.waitFor(() =>
      expect(draftOf(onDraft)?.layout.items[0]).toEqual(DEFAULT_TOOLBAR_LAYOUT.items[1]),
    );
  });

  it('adds a separator from the right any number of times', async () => {
    const client = new MockFileManagerClient();
    const { onDraft } = mountEditor(client);
    await vi.waitFor(() => expect(itemsOf(2).length).toBeGreaterThan(0));
    itemNamed(2, 'Separator')?.click();
    await vi.waitFor(() => expect(button('.toolbar-transfer-add')?.disabled).toBe(false));
    button('.toolbar-transfer-add')?.click();
    await vi.waitFor(() =>
      expect(draftOf(onDraft)?.layout.items.at(-1)).toEqual({ kind: 'separator' }),
    );
    await vi.waitFor(() =>
      expect(draftOf(onDraft)?.layout.items.length).toBe(DEFAULT_TOOLBAR_LAYOUT.items.length + 1),
    );
    // Let the redraw after the first save land before the second click.
    await new Promise((resolve) => setTimeout(resolve, 50));
    button('.toolbar-transfer-add')?.click();
    await vi.waitFor(() =>
      expect(draftOf(onDraft)?.layout.items.slice(-2)).toEqual([
        { kind: 'separator' },
        { kind: 'separator' },
      ]),
    );
  });

  it('moves a bar entry to More actions, which keeps the marker and the order', async () => {
    const client = new MockFileManagerClient();
    const { onDraft } = mountEditor(client);
    await vi.waitFor(() => expect(itemsOf(0).length).toBeGreaterThan(0));
    itemsOf(0)[0]?.click();
    await vi.waitFor(() => expect(button('.toolbar-transfer-to-more')?.disabled).toBe(false));
    button('.toolbar-transfer-to-more')?.click();
    await vi.waitFor(() =>
      expect(draftOf(onDraft)?.layout.items.at(-2)).toEqual({ kind: 'overflow' }),
    );
    expect(draftOf(onDraft)?.layout.items.at(-1)).toEqual({
      kind: 'action',
      actionId: 'client.back',
      labels: 'icon',
    });
  });

  it('inserts below the selected entry, or at the bottom when none is selected', async () => {
    const client = new MockFileManagerClient();
    const { onDraft } = mountEditor(client);
    await vi.waitFor(() => expect(itemsOf(0).length).toBeGreaterThan(2));
    itemNamed(2, 'Separator')?.click();
    await vi.waitFor(() => expect(button('.toolbar-transfer-add')?.disabled).toBe(false));
    itemsOf(0)[1]?.click();
    await vi.waitFor(() => expect(button('.toolbar-transfer-add')?.disabled).toBe(false));
    button('.toolbar-transfer-add')?.click();
    await vi.waitFor(() =>
      expect(draftOf(onDraft)?.layout.items[2]).toEqual({ kind: 'separator' }),
    );
    expect(draftOf(onDraft)?.layout.items.length).toBe(DEFAULT_TOOLBAR_LAYOUT.items.length + 1);
  });

  it('adds a registered action to the sidebar and saves it', async () => {
    const client = new MockFileManagerClient();
    const { onDraft } = mountEditor(client);
    await vi.waitFor(() => expect(itemNamed(4, 'Copy')).toBeDefined());
    itemNamed(4, 'Copy')?.click();
    await vi.waitFor(() => expect(button('.toolbar-transfer-add:not(:disabled)')).not.toBeNull());
    expect(lists().length).toBe(5);
    const addSidebar = root.querySelectorAll<HTMLButtonElement>('.toolbar-transfer-add')[1];
    addSidebar?.click();
    await vi.waitFor(() =>
      expect(draftOf(onDraft)?.layout.sidebar).toEqual([{ kind: 'action', actionId: 'core.copy' }]),
    );
  });

  it('adds separators to the sidebar, as many as wanted', async () => {
    const client = new MockFileManagerClient();
    const { onDraft } = mountEditor(client);
    await vi.waitFor(() => expect(itemNamed(4, 'Separator')).toBeDefined());
    itemNamed(4, 'Separator')?.click();
    const addSidebar = (): HTMLButtonElement | undefined =>
      root.querySelectorAll<HTMLButtonElement>('.toolbar-transfer-add')[1];
    await vi.waitFor(() => expect(addSidebar()?.disabled).toBe(false));
    addSidebar()?.click();
    await vi.waitFor(() =>
      expect(draftOf(onDraft)?.layout.sidebar).toEqual([{ kind: 'separator' }]),
    );
    // It stays chosen on the right, so a second one can follow at once.
    await vi.waitFor(() => expect(addSidebar()?.disabled).toBe(false));
    addSidebar()?.click();
    await vi.waitFor(() =>
      expect(draftOf(onDraft)?.layout.sidebar).toEqual([
        { kind: 'separator' },
        { kind: 'separator' },
      ]),
    );
    // The current sidebar list names them.
    await vi.waitFor(() =>
      expect(itemsOf(3).map((item) => item.textContent?.trim())).toEqual([
        'Separator',
        'Separator',
      ]),
    );
  });

  it('adds a saved favourite location to the sidebar', async () => {
    const client = new MockFileManagerClient();
    const { onDraft } = mountEditor(client);
    await vi.waitFor(() => expect(itemNamed(4, 'Projects')).toBeDefined());
    itemNamed(4, 'Projects')?.click();
    await vi.waitFor(() => expect(root.querySelectorAll('.toolbar-transfer-add')[1]).toBeDefined());
    await vi.waitFor(() =>
      expect(root.querySelectorAll<HTMLButtonElement>('.toolbar-transfer-add')[1]?.disabled).toBe(
        false,
      ),
    );
    root.querySelectorAll<HTMLButtonElement>('.toolbar-transfer-add')[1]?.click();
    await vi.waitFor(() =>
      expect(draftOf(onDraft)?.layout.sidebar).toEqual([
        { kind: 'favourite', locationUri: 'file:///home/a/projects' },
      ]),
    );
  });

  it('reset stages the default layout until settings Save', async () => {
    const client = new MockFileManagerClient();
    await client.saveToolbarLayout({ version: 1, items: [], sidebar: [] } as ToolbarLayout);
    const { onDraft } = mountEditor(client);
    const findReset = (): HTMLButtonElement | undefined =>
      [...root.querySelectorAll<HTMLButtonElement>('button')].find(
        (candidate) => candidate.textContent === 'Reset to default' && !candidate.disabled,
      );
    await vi.waitFor(() => expect(findReset()).toBeDefined());
    findReset()?.click();
    await vi.waitFor(() => expect(draftOf(onDraft)?.reset).toBe(true));
    // The saved layout is still there until the settings Save button runs.
    expect(await client.getToolbarLayout()).toBeDefined();
  });

  it('shows the compact bar and moves the rest to More actions while nothing is saved', async () => {
    mountEditor(new MockFileManagerClient(), vi.fn(), { compact: true });
    await vi.waitFor(() => expect(itemsOf(0).length).toBe(5));
    expect(itemsOf(1).length).toBe(6);
  });

  it('shows a saved layout as it fits the measured width, with the shed actions in More actions', async () => {
    const client = new MockFileManagerClient();
    await client.saveToolbarLayout(DEFAULT_TOOLBAR_LAYOUT);
    mountEditor(client, vi.fn(), { visibleCount: 2 });
    await vi.waitFor(() => expect(itemsOf(0).length).toBe(2));
    expect(itemsOf(1).length).toBe(9);
  });

  it('narrows both Available lists to the commands whose names match the filter', async () => {
    mountEditor(new MockFileManagerClient());
    await vi.waitFor(() => expect(itemsOf(2).length).toBeGreaterThan(1));
    const filter = root.querySelector<HTMLInputElement>('.toolbar-editor-filter');
    if (filter === null) throw new Error('no filter box');
    filter.value = 'COP';
    filter.dispatchEvent(new Event('input'));
    m.redraw.sync();
    expect(itemsOf(2).map((item) => item.textContent?.trim())).toEqual(['Copy']);
    expect(itemsOf(4).map((item) => item.textContent?.trim())).toEqual(['Copy']);
    filter.value = '';
    filter.dispatchEvent(new Event('input'));
    m.redraw.sync();
    expect(itemsOf(2).length).toBeGreaterThan(1);
  });

  it('names built-in controls and registered actions, and falls back to the id', () => {
    expect(toolbarActionLabel('core.copy', [copyAction])).toBe('Copy');
    expect(toolbarActionLabel('core.palette', [])).toBe('Command palette');
    expect(toolbarActionLabel('plugin.gone', [])).toBe('plugin.gone');
  });
});
