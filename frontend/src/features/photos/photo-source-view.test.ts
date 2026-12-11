import m from 'mithril';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import type { Location, PhotoRecord, PhotoSourceEntry } from '../../models';
import { PhotoRecordView } from './photo-record-view';
import { PhotoSearchPanel } from './photo-search-panel';
import { createPhotoSourceController, toSourceFilter } from './photo-source-controller';
import { evidenceText, visibleRows } from './photo-source-view';

const FOLDER: Location = { providerId: 'local', uri: 'file:///mock/photos' };
const roots: HTMLElement[] = [];
afterEach(() => {
  for (const root of roots) {
    m.mount(root, null);
    root.remove();
  }
  roots.length = 0;
});

function mount(vnode: () => m.Children): HTMLElement {
  const root = document.createElement('div');
  document.body.appendChild(root);
  roots.push(root);
  m.mount(root, { view: vnode });
  m.redraw.sync();
  return root;
}

const flush = async () => {
  for (let i = 0; i < 4; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
};

function setup(onDelete?: (locations: readonly Location[]) => Promise<unknown>) {
  const client = new MockFileManagerClient({ latencyMs: 0 });
  const controller = createPhotoSourceController({
    client,
    folder: FOLDER,
    onDelete,
    redraw: () => m.redraw(),
  });
  return { client, controller };
}

describe('photo source controller', () => {
  it('turns chips, folder and dates into one query and pages with an offset', async () => {
    const { client, controller } = setup();
    const list = vi.spyOn(client, 'listPhotosBySource');
    controller.setDates('2023-05-01', '2023-05-03');
    await controller.search();
    const filter = list.mock.calls[0]?.[0];
    expect(filter).toMatchObject({
      sources: ['messaging', 'screenshot'],
      folder: FOLDER,
      recursive: true,
      includeMine: false,
    });
    expect(filter?.fromMs).toBe(new Date('2023-05-01T00:00:00').getTime());
    expect(filter?.toMs).toBe(new Date('2023-05-04T00:00:00').getTime());
    expect(list.mock.calls[0]?.[1]).toMatchObject({ offset: 0 });

    const total = controller.state().totalCount;
    expect(controller.state().entries.length).toBe(Math.min(total, 100));
    expect(toSourceFilter(controller.state(), ['camera']).sources).toEqual(['camera']);
  });

  it('loads the next page at the current offset and appends', async () => {
    const { client, controller } = setup();
    const list = vi.spyOn(client, 'listPhotosBySource');
    controller.toggleSource('camera');
    controller.toggleSource('unknown');
    controller.toggleSource('editedExported');
    await controller.search();
    const firstCount = controller.state().entries.length;
    // The mock holds 24 photos; ask for a smaller page by pretending more exist.
    list.mockImplementationOnce(async (filter, options) => {
      const page = await client.listPhotosBySource(filter, { ...options, limit: 5 });
      return { ...page, hasMore: true };
    });
    await controller.search();
    expect(controller.state().entries.length).toBe(5);
    await controller.loadMore();
    expect(list.mock.calls.at(-1)?.[1]).toMatchObject({ offset: 5 });
    expect(controller.state().entries.length).toBeGreaterThan(5);
    expect(firstCount).toBeGreaterThan(5);
  });

  it('selects all messaging photos with count and size, and warns when truncated', async () => {
    const { client, controller } = setup();
    await controller.search();
    await controller.selectAllMessaging();
    const state = controller.state();
    expect(state.selected.size).toBe(8);
    expect(state.truncated).toBe(false);

    const select = vi.spyOn(client, 'selectPhotosBySource');
    select.mockResolvedValueOnce({
      locations: [FOLDER],
      totalCount: 9000,
      totalSizeBytes: 5,
      truncated: true,
    });
    await controller.selectAllMessaging();
    expect(select.mock.calls[0]?.[0]).toMatchObject({ sources: ['messaging'], folder: FOLDER });
    expect(controller.state().truncated).toBe(true);
  });

  it('hands the exact selected locations to the delete flow, then refreshes', async () => {
    const onDelete = vi.fn(async (_locations: readonly Location[]) => undefined);
    const { client, controller } = setup(onDelete);
    const list = vi.spyOn(client, 'listPhotosBySource');
    await controller.search();
    await controller.selectAllMessaging();
    const expected = controller.state().entries.filter((e) => e.source === 'messaging');
    await controller.deleteSelected();
    expect(onDelete).toHaveBeenCalledOnce();
    expect(onDelete.mock.calls[0]?.[0].map((l) => l.uri).sort()).toEqual(
      expected.map((e) => e.location.uri).sort(),
    );
    expect(list).toHaveBeenCalledTimes(2);
    expect(controller.state().selected.size).toBe(0);
  });

  it('marks selected photos as mine, hides them, and undoes', async () => {
    const { controller } = setup();
    await controller.search();
    const before = controller.state().totalCount;
    const first = controller.state().entries[0] as PhotoSourceEntry;
    controller.toggle(first);
    await controller.markSelected(true);
    expect(controller.state().totalCount).toBe(before - 1);
    expect(controller.state().entries.some((e) => e.location.uri === first.location.uri)).toBe(
      false,
    );
    await controller.undoMarked();
    expect(controller.state().totalCount).toBe(before);
  });
});

describe('photo source view', () => {
  it('virtualises the grid: only the rows in view are rendered', async () => {
    expect(visibleRows(0, 480, 164, 1000)).toEqual({ start: 0, end: 5 });
    expect(visibleRows(164 * 500, 480, 164, 1000).start).toBe(498);

    const { client, controller } = setup();
    const entries = Array.from({ length: 2000 }, (_, i) => ({
      location: { providerId: 'local', uri: `file:///p/${i}.jpg` },
      source: 'messaging' as const,
      evidence: [{ rule: 'name-whatsapp-android', strong: true }],
      ruleVersion: 1,
      mine: false,
    }));
    vi.spyOn(client, 'listPhotosBySource').mockResolvedValue({
      entries,
      totalCount: 2000,
      totalSizeBytes: 0,
      offset: 0,
      hasMore: false,
    });
    const root = mount(() =>
      m(PhotoSearchPanel, { client, currentFolder: FOLDER, onDeletePhotos: vi.fn() }),
    );
    root.querySelector<HTMLButtonElement>('.fm-photo-search__mode-source')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-photo-source-search')?.click();
    await flush();
    m.redraw.sync();
    const tiles = root.querySelectorAll('.fm-photo-source-tile').length;
    expect(tiles).toBeGreaterThan(0);
    expect(tiles).toBeLessThan(100);
    expect(root.querySelector('.fm-photo-source-summary')?.textContent).toContain('2000');
    controller.dispose();
  });

  it('selects all messaging photos, shows count and size, and offers the delete', async () => {
    const { client } = setup();
    const onDeletePhotos = vi.fn(async () => undefined);
    const root = mount(() =>
      m(PhotoSearchPanel, { client, currentFolder: FOLDER, onDeletePhotos }),
    );
    root.querySelector<HTMLButtonElement>('.fm-photo-search__mode-source')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-photo-source-search')?.click();
    await flush();
    root.querySelector<HTMLButtonElement>('.fm-photo-source-select-messaging')?.click();
    await flush();
    m.redraw.sync();
    expect(root.querySelector('.fm-photo-source-selected')?.textContent).toMatch(/^8 selected/);
    root.querySelector<HTMLButtonElement>('.fm-photo-source-delete')?.click();
    await flush();
    expect(onDeletePhotos).toHaveBeenCalledOnce();
    expect((onDeletePhotos.mock.calls[0] as unknown as [Location[]])[0]).toHaveLength(8);
  });

  it('renders evidence as readable text and keeps unknown rules as their name', () => {
    expect(evidenceText({ rule: 'name-whatsapp-android', strong: true })).toContain('WhatsApp');
    expect(evidenceText({ rule: 'brand-new-rule', strong: false })).toContain('brand-new-rule');
  });

  it('shows the source with its evidence in the photo record', () => {
    const record: PhotoRecord = {
      location: FOLDER,
      faces: [],
      hierarchicalTags: [],
      persons: [],
      tags: [],
      source: {
        location: FOLDER,
        source: 'messaging',
        evidence: [{ rule: 'folder-whatsapp', strong: true }],
        ruleVersion: 1,
        mine: false,
      },
    };
    const root = mount(() => m(PhotoRecordView, { record }));
    const text = root.querySelector('.fm-photo-record__origin')?.textContent ?? '';
    expect(text).toContain('Messaging');
    expect(text).toContain('WhatsApp folder');
  });
});
