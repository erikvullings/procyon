import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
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

  it('moves the entries behind the overflow marker into the overflow menu', async () => {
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
      expect(root.querySelector('.fm-toolbar-overflow-button')).not.toBeNull(),
    );
    expect(root.querySelector('.fm-workspace-toolbar .fm-command-palette-trigger')).toBeNull();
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
});
