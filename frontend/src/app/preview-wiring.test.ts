import { describe, expect, it, vi } from 'vitest';

import type { EntrySummary, TabProjection } from '../models';
import { createPreviewWiring } from './preview-wiring';
import { tabKey } from './shell-helpers';
import { appStateWithWorkspace } from './test-app-state';

vi.mock('mithril-materialized', () => ({ toast: vi.fn() }));

function image(name: string): EntrySummary {
  const uri = `file:///pics/${name}`;
  return {
    id: uri as EntrySummary['id'],
    location: { providerId: 'local', uri },
    name,
    kind: 'file',
    hidden: false,
    readOnly: false,
    extension: name.split('.').pop() ?? '',
    metadataRevision: 1,
  };
}

describe('gallery listing (task 0311)', () => {
  it('finds the folder tab the viewer tab borrowed and pages through its media', () => {
    const entries = [image('a.jpg'), image('b.jpg'), image('c.jpg')];
    const folder = { providerId: 'local', uri: 'file:///pics' };
    const source = { id: 'tab-1', location: folder } as unknown as TabProjection;
    const viewerTab = { id: 'tab-2', location: folder } as unknown as TabProjection;
    const paneId = 'pane-1';
    const viewerByTab = new Map();
    viewerByTab.set(tabKey(paneId as never, 'tab-2' as never), {
      lightbox: true,
      state: { status: 'loading', entry: entries[1] },
    });
    const shellState = {
      appState: appStateWithWorkspace({
        paneOrder: [paneId],
        panesById: {
          [paneId]: {
            id: paneId,
            activeTabId: 'tab-2',
            tabsById: { 'tab-1': source, 'tab-2': viewerTab },
          },
        },
      }),
      viewerByTab,
      selections: new Map(),
    };
    const wiring = createPreviewWiring(
      shellState as never,
      {
        visibleEntries: () => entries,
      } as never,
    );
    const position = wiring.galleryOf(paneId as never);
    expect(position).toMatchObject({ index: 1, count: 3 });
  });

  it('finds the folder in the other pane when F3 opened the viewer there', () => {
    const entries = [image('a.jpg'), image('b.jpg')];
    const folder = { providerId: 'local', uri: 'file:///pics' };
    const downloads = { id: 'tab-l', location: folder } as unknown as TabProjection;
    const otherFolder = {
      id: 'tab-r1',
      location: { providerId: 'local', uri: 'file:///work' },
    } as unknown as TabProjection;
    // The viewer tab borrowed the right pane's folder, not the one the image came from.
    const viewerTab = { id: 'tab-r2', location: otherFolder.location } as unknown as TabProjection;
    const viewerByTab = new Map();
    viewerByTab.set(tabKey('right' as never, 'tab-r2' as never), {
      lightbox: true,
      state: { status: 'loading', entry: entries[0] },
    });
    const shellState = {
      appState: appStateWithWorkspace({
        activePaneId: 'left',
        paneOrder: ['left', 'right'],
        panesById: {
          left: { id: 'left', activeTabId: 'tab-l', tabsById: { 'tab-l': downloads } },
          right: {
            id: 'right',
            activeTabId: 'tab-r2',
            tabsById: { 'tab-r1': otherFolder, 'tab-r2': viewerTab },
          },
        },
      }),
      viewerByTab,
      selections: new Map(),
    };
    const wiring = createPreviewWiring(
      shellState as never,
      {
        visibleEntries: (_pane: string, tab: TabProjection) => (tab.id === 'tab-l' ? entries : []),
      } as never,
    );
    expect(wiring.galleryOf('right' as never)).toMatchObject({ index: 0, count: 2 });
  });
});
