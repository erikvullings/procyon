import { describe, expect, it, vi } from 'vitest';

import type { EntrySummary, TabProjection } from '../models';
import { createPreviewWiring } from './preview-wiring';
import { tabKey } from './shell-helpers';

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
      state: { status: 'loading', entry: entries[1] },
    });
    const shellState = {
      workspace: {
        paneOrder: [paneId],
        panesById: {
          [paneId]: {
            id: paneId,
            activeTabId: 'tab-2',
            tabsById: { 'tab-1': source, 'tab-2': viewerTab },
          },
        },
      },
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

  it('still finds the folder when the viewer tab no longer shares its location', () => {
    const entries = [image('a.jpg'), image('b.jpg')];
    const source = {
      id: 'tab-1',
      location: { providerId: 'local', uri: 'file:///pics' },
    } as unknown as TabProjection;
    const viewerTab = {
      id: 'tab-2',
      location: { providerId: 'local', uri: 'file:///elsewhere' },
    } as unknown as TabProjection;
    const viewerByTab = new Map();
    viewerByTab.set(tabKey('pane-1' as never, 'tab-2' as never), {
      state: { status: 'loading', entry: entries[0] },
    });
    const shellState = {
      workspace: {
        paneOrder: ['pane-1'],
        panesById: {
          'pane-1': {
            id: 'pane-1',
            activeTabId: 'tab-2',
            tabsById: { 'tab-1': source, 'tab-2': viewerTab },
          },
        },
      },
      viewerByTab,
      selections: new Map(),
    };
    const wiring = createPreviewWiring(
      shellState as never,
      {
        visibleEntries: () => entries,
      } as never,
    );
    expect(wiring.galleryOf('pane-1' as never)).toMatchObject({ index: 0, count: 2 });
  });
});
