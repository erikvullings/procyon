import { describe, expect, it, vi } from 'vitest';
import { photoEntry } from '../features/culling/culling-test-support';
import type { SelectionState } from '../features/selection/selection';
import type { EntrySummary, PaneId, PhotoCulling, TabId } from '../models';
import { createCullingWiring } from './culling-wiring';
import type { ShellState } from './shell-state';

const pane = 'left' as PaneId;
const key = 'left:tab';
const jpg = photoEntry('a.jpg');
const raw = photoEntry('a.cr3');
const second = photoEntry('b.jpg');
const third = photoEntry('c.jpg');
const listing = [jpg, raw, second, third];

async function setup() {
  const values = new Map<string, PhotoCulling>(
    listing.map((entry) => [
      entry.location.uri,
      { location: entry.location, rating: 3, flag: 'none', label: 'none' },
    ]),
  );
  const selections = new Map<string, SelectionState>();
  const state = {
    client: {
      readPhotoCulling: vi.fn(() => Promise.resolve([...values.values()])),
      startOperation: vi.fn(() => new Promise(() => undefined)),
    },
    selections,
    directories: new Map([[key, { entries: listing }]]),
    appState: {
      ui: {
        workspace: {
          panesById: {
            left: { activeTabId: 'tab', tabsById: { tab: { view: { viewMode: 'photos' } } } },
          },
        },
      },
    },
  } as unknown as ShellState;
  const wiring = createCullingWiring(state, {
    viewedPhoto: () => undefined,
    openGalleryEntry: () => undefined,
    loadAllPages: () => Promise.resolve(),
    updateLightboxSettings: () => undefined,
    visibleEntries: (_paneId: PaneId, _tabId: TabId): readonly EntrySummary[] =>
      wiring.present(key, listing),
  });
  wiring.present(key, listing);
  const culling = wiring.paneCulling(pane, key);
  for (const entry of listing) culling.cullingFor(entry);
  await vi.waitFor(() => expect(culling.cullingFor(third)?.rating).toBe(3));
  return { wiring, culling, selections };
}

describe('culling wiring', () => {
  it('drops rated-away photos from the selection and the cursor', async () => {
    const { culling, selections } = await setup();
    culling.setFilter({ minRating: 3, flag: 'all', label: 'none' });
    selections.set(key, {
      selectedEntryIds: [jpg.id, second.id],
      cursorEntryId: second.id,
    });
    culling.apply([jpg, second], { kind: 'rating', rating: 1 });
    expect(selections.get(key)?.selectedEntryIds).toEqual([]);
    expect(selections.get(key)?.cursorEntryId).toBe(third.id);
  });

  it('moves the cursor off a photo a new filter hides', async () => {
    const { culling, selections } = await setup();
    culling.apply([second], { kind: 'rating', rating: 5 });
    selections.set(key, { selectedEntryIds: [jpg.id], cursorEntryId: jpg.id });
    culling.setFilter({ minRating: 4, flag: 'all', label: 'none' });
    expect(selections.get(key)?.selectedEntryIds).toEqual([]);
    expect(selections.get(key)?.cursorEntryId).toBe(second.id);
  });

  it('adds the RAW partner to what was chosen in the pane', async () => {
    const { wiring } = await setup();
    expect(wiring.withPartners(pane, [jpg.location])).toEqual([jpg.location, raw.location]);
    expect(wiring.withPartnerEntries(pane, [jpg, second])).toEqual([jpg, second, raw]);
  });
});
