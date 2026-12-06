import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import type { NativeMenuItem, NativeMenuSpec } from '../models';
import { AppShell } from './app-shell';

let root: HTMLElement;

/** The most recent spec pushed to the desktop menu bar. */
function lastPushedMenuSpec(client: MockFileManagerClient): NativeMenuSpec | undefined {
  return client.windowHost.lastNativeMenu;
}

function menuItemIds(spec: NativeMenuSpec | undefined, title: string): string[] {
  const menu = spec?.menus.find((candidate) => candidate.title === title);
  return (menu?.items ?? [])
    .filter((item): item is Extract<NativeMenuItem, { kind: 'action' }> => item.kind === 'action')
    .map((item) => item.id);
}

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
  vi.restoreAllMocks();
});

describe('AppShell native menu synchronisation (task 0206)', () => {
  it('offers the client-only Search Knowledge action in the desktop Tools menu', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });

    await vi.waitFor(() => {
      expect(menuItemIds(lastPushedMenuSpec(client), 'Tools')).toContain('client.searchKnowledge');
    });
    // The registry-backed items must still be there alongside it.
    expect(menuItemIds(lastPushedMenuSpec(client), 'Tools')).toContain('core.copyPath');
  });

  it('omits Search Knowledge when no retrieval capability is reported', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getKnowledgeCapabilities').mockResolvedValue({
      fullText: false,
      semantic: false,
      answerGeneration: false,
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });

    await vi.waitFor(() => {
      expect(menuItemIds(lastPushedMenuSpec(client), 'Tools')).toContain('core.copyPath');
    });
    expect(menuItemIds(lastPushedMenuSpec(client), 'Tools')).not.toContain(
      'client.searchKnowledge',
    );
  });

  it('omits Search Knowledge when only answer generation is reported (task 0208)', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'getKnowledgeCapabilities').mockResolvedValue({
      fullText: false,
      semantic: false,
      answerGeneration: true,
    });
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });

    await vi.waitFor(() => {
      expect(menuItemIds(lastPushedMenuSpec(client), 'Tools')).toContain('core.copyPath');
    });
    expect(menuItemIds(lastPushedMenuSpec(client), 'Tools')).not.toContain(
      'client.searchKnowledge',
    );
  });

  it('opens the knowledge search pane when the menu item is activated', async () => {
    const client = new MockFileManagerClient();
    m.mount(root, { view: () => m(AppShell, { runtime: 'tauri', client }) });
    await vi.waitFor(() => {
      expect(menuItemIds(lastPushedMenuSpec(client), 'Tools')).toContain('client.searchKnowledge');
    });

    client.windowHost.activateNativeMenuItem('client.searchKnowledge');

    await vi.waitFor(() => {
      const search = root.querySelector('.fm-knowledge-search');
      expect(search).not.toBeNull();
      expect(
        search
          ?.querySelector<HTMLTextAreaElement>('#fm-knowledge-subjects')
          ?.getAttribute('aria-label'),
      ).toBe('What are you looking for?');
    });
  });
});
