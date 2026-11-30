import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import type { Settings } from '../models';
import { DEFAULT_TOOLBAR_LAYOUT, type ToolbarLayout } from '../models/toolbar-layout';
import { AppShell } from './app-shell';

class TestEventSource extends EventTarget {
  close(): void {}
}

let root: HTMLDivElement;

beforeEach(() => {
  vi.stubGlobal('EventSource', TestEventSource);
  // Full toolbar: the compact default would hide the very buttons these tests place.
  const original = MockFileManagerClient.prototype.getSettings;
  vi.spyOn(MockFileManagerClient.prototype, 'getSettings').mockImplementation(async function (
    this: MockFileManagerClient,
    signal?: AbortSignal,
  ) {
    return { ...(await original.call(this, signal)), compactToolbar: false };
  });
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  vi.restoreAllMocks();
  m.mount(root, null);
  root.remove();
});

async function mountWith(layout: ToolbarLayout | undefined): Promise<MockFileManagerClient> {
  const client = new MockFileManagerClient();
  if (layout !== undefined) await client.saveToolbarLayout(layout);
  m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
  await vi.waitFor(() => expect(root.querySelector('.fm-workspace-toolbar')).not.toBeNull());
  return client;
}

describe('toolbar driven by the saved layout', () => {
  it('shipped default keeps the navigation group when nothing is saved', async () => {
    await mountWith(undefined);
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-workspace-toolbar .fm-navigation-controls')).not.toBeNull(),
    );
  });

  it('places only the saved actions, in order, and shows text for icon-and-text buttons', async () => {
    await mountWith({
      version: 1,
      items: [
        { kind: 'action', actionId: 'core.parent', labels: 'icon-text' },
        { kind: 'separator' },
        { kind: 'action', actionId: 'core.palette', labels: 'icon' },
      ],
      sidebar: [],
    });
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-workspace-toolbar .fm-toolbar-label')).not.toBeNull(),
    );
    expect(root.querySelector('.fm-workspace-toolbar .fm-navigation-controls')).toBeNull();
    expect(root.querySelector('.fm-workspace-toolbar .fm-basket-add-button')).toBeNull();
    expect(root.querySelector('.fm-workspace-toolbar .fm-command-palette-trigger')).not.toBeNull();
    expect(
      root.querySelectorAll('.fm-workspace-toolbar .fm-toolbar-separator').length,
    ).toBeGreaterThan(0);
  });

  it('places More actions on the bar when there is room, without a menu', async () => {
    await mountWith({
      version: 1,
      items: [
        { kind: 'action', actionId: 'core.parent', labels: 'icon' },
        { kind: 'overflow' },
        { kind: 'action', actionId: 'core.palette', labels: 'icon' },
      ],
      sidebar: [],
    });
    await vi.waitFor(() =>
      expect(
        root.querySelector('.fm-workspace-toolbar .fm-command-palette-trigger'),
      ).not.toBeNull(),
    );
    // Without measured widths nothing is shed, so the More actions stay on the bar.
    expect(root.querySelector('.fm-toolbar-overflow-button')).toBeNull();
  });

  it('reset returns to the shipped toolbar', async () => {
    const client = await mountWith({
      version: 1,
      items: [{ kind: 'action', actionId: 'core.palette', labels: 'icon' }],
      sidebar: [],
    });
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-workspace-toolbar .fm-navigation-controls')).toBeNull(),
    );
    await client.resetToolbarLayout();
    expect(await client.getToolbarLayout()).toBeUndefined();
    expect(DEFAULT_TOOLBAR_LAYOUT.items.length).toBeGreaterThan(0);
  });

  it('lists a saved favourite in the sidebar, enabled while the favourite exists', async () => {
    const client = new MockFileManagerClient();
    const settings = await client.getSettings();
    const favourite = {
      label: 'Projects',
      location: { providerId: 'local', uri: 'file:///home/a/projects' },
    } as unknown as Settings['favouriteLocations'][number];
    vi.spyOn(client, 'getSettings').mockResolvedValue({
      ...settings,
      favouriteLocations: [favourite],
    });
    await client.saveToolbarLayout({
      version: 1,
      items: [{ kind: 'action', actionId: 'core.palette', labels: 'icon' }],
      sidebar: [{ kind: 'favourite', locationUri: 'file:///home/a/projects' }],
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-command-sidebar-item')?.getAttribute('aria-label')).toBe(
        'Projects',
      ),
    );
    const item = root.querySelector<HTMLButtonElement>('.fm-command-sidebar-item');
    expect(item?.disabled).toBe(false);
  });

  it('draws a separator between two groups of sidebar commands, never at an end or twice in a row', async () => {
    const client = new MockFileManagerClient();
    const entry = (actionId: string) => ({ kind: 'action', actionId }) as const;
    await client.saveToolbarLayout({
      version: 1,
      items: [{ kind: 'action', actionId: 'core.palette', labels: 'icon' }],
      sidebar: [
        { kind: 'separator' },
        entry('core.compareDirectories'),
        entry('client.toggleDirectoryTree'),
        { kind: 'separator' },
        { kind: 'separator' },
        entry('client.chat'),
        { kind: 'separator' },
      ],
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'mock', client }) });
    await vi.waitFor(() =>
      expect(root.querySelectorAll('.fm-command-sidebar-item').length).toBe(3),
    );
    const rail = root.querySelector('.fm-command-sidebar');
    const rules = rail?.querySelectorAll('.fm-command-sidebar-separator') ?? [];
    expect(rules).toHaveLength(1);
    expect(rules[0]?.getAttribute('role')).toBe('separator');
    expect(rules[0]?.getAttribute('aria-orientation')).toBe('horizontal');
    // Two commands before the rule, one after it.
    const order = [
      ...(rail?.querySelectorAll('.fm-command-sidebar-item, .fm-command-sidebar-separator') ?? []),
    ].map((node) => (node.classList.contains('fm-command-sidebar-separator') ? 'rule' : 'item'));
    expect(order).toEqual(['item', 'item', 'rule', 'item']);
  });
});
