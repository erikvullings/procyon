// @vitest-environment jsdom
import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { ActionDescriptor } from '../../models';
import { DEFAULT_TOOLBAR_LAYOUT, type ToolbarLayout } from '../../models/toolbar-layout';
import { ToolbarLayoutEditor, toolbarActionLabel } from './toolbar-layout-editor';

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
  onChanged = vi.fn(),
): { onChanged: typeof onChanged } {
  m.mount(root, {
    view: () =>
      m(ToolbarLayoutEditor, {
        client,
        actions: [copyAction],
        favourites: [favouriteProjects],
        onChanged,
      }),
  });
  return { onChanged };
}

const rows = (): HTMLElement[] => [...root.querySelectorAll<HTMLElement>('.toolbar-editor-row')];

describe('ToolbarLayoutEditor', () => {
  it('lists the shipped toolbar when nothing is saved', async () => {
    mountEditor(new MockFileManagerClient());
    await vi.waitFor(() => expect(rows().length).toBe(DEFAULT_TOOLBAR_LAYOUT.items.length));
  });

  it('removing an entry saves the layout and tells the shell', async () => {
    const client = new MockFileManagerClient();
    const { onChanged } = mountEditor(client);
    await vi.waitFor(() => expect(rows().length).toBeGreaterThan(0));
    const removeFirst = rows()[0]?.querySelectorAll('button')[2];
    removeFirst?.click();
    await vi.waitFor(() => expect(onChanged).toHaveBeenCalledOnce());
    const saved = await client.getToolbarLayout();
    expect(saved?.items).toEqual(DEFAULT_TOOLBAR_LAYOUT.items.slice(1));
  });

  it('moving an entry down swaps it with its neighbour', async () => {
    const client = new MockFileManagerClient();
    mountEditor(client);
    await vi.waitFor(() => expect(rows().length).toBeGreaterThan(1));
    rows()[0]?.querySelectorAll('button')[1]?.click();
    await vi.waitFor(async () =>
      expect((await client.getToolbarLayout())?.items[0]).toEqual(DEFAULT_TOOLBAR_LAYOUT.items[1]),
    );
  });

  it('adds a registered action to the sidebar and saves it', async () => {
    const client = new MockFileManagerClient();
    mountEditor(client);
    await vi.waitFor(() => expect(rows().length).toBeGreaterThan(0));
    const sidebarSelect = root.querySelector<HTMLSelectElement>(
      'select[aria-label="Add a command to the sidebar"]',
    );
    expect(sidebarSelect).not.toBeNull();
    if (sidebarSelect === null) return;
    sidebarSelect.value = 'action:core.copy';
    sidebarSelect.dispatchEvent(new Event('change'));
    await vi.waitFor(async () =>
      expect((await client.getToolbarLayout())?.sidebar).toEqual([
        { kind: 'action', actionId: 'core.copy' },
      ]),
    );
  });

  it('reset clears the saved layout and tells the shell the default applies again', async () => {
    const client = new MockFileManagerClient();
    await client.saveToolbarLayout({ version: 1, items: [], sidebar: [] } as ToolbarLayout);
    const { onChanged } = mountEditor(client);
    const findReset = (): HTMLButtonElement | undefined =>
      [...root.querySelectorAll<HTMLButtonElement>('button')].find(
        (button) => button.textContent === 'Reset to default' && !button.disabled,
      );
    await vi.waitFor(() => expect(findReset()).toBeDefined());
    const reset = findReset();
    reset?.click();
    await vi.waitFor(() => expect(onChanged).toHaveBeenCalledWith(undefined));
    expect(await client.getToolbarLayout()).toBeUndefined();
  });

  it('adds a saved favourite location to the sidebar', async () => {
    const client = new MockFileManagerClient();
    mountEditor(client);
    await vi.waitFor(() => expect(rows().length).toBeGreaterThan(0));
    const sidebarSelect = root.querySelector<HTMLSelectElement>(
      'select[aria-label="Add a command to the sidebar"]',
    );
    expect([...(sidebarSelect?.options ?? [])].map((option) => option.textContent)).toContain(
      'Projects',
    );
    if (sidebarSelect === null) return;
    sidebarSelect.value = 'favourite:file:///home/a/projects';
    sidebarSelect.dispatchEvent(new Event('change'));
    await vi.waitFor(async () =>
      expect((await client.getToolbarLayout())?.sidebar).toEqual([
        { kind: 'favourite', locationUri: 'file:///home/a/projects' },
      ]),
    );
  });

  it('names built-in controls and registered actions, and falls back to the id', () => {
    expect(toolbarActionLabel('core.copy', [copyAction])).toBe('Copy');
    expect(toolbarActionLabel('core.palette', [])).toBe('Command palette');
    expect(toolbarActionLabel('plugin.gone', [])).toBe('plugin.gone');
  });
});
