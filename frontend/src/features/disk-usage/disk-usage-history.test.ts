import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DiskUsageComparison, DiskUsageNode, SavedDiskUsageScan } from '../../models';
import { indexComparison } from './disk-usage-compare';
import { DiskUsageHistory, type DiskUsageHistoryClient } from './disk-usage-history';

const location = (uri: string) => ({ providerId: 'local', uri });

const node = (name: string, uri: string, physicalBytes: number): DiskUsageNode => ({
  name,
  location: location(uri),
  kind: 'directory',
  logicalBytes: physicalBytes,
  physicalBytes,
  collapsed: false,
  children: [],
});

const saved: SavedDiskUsageScan = {
  id: 'saved-1',
  createdAt: '2026-11-01T10:00:00Z',
  location: location('file:///tmp/data'),
  logicalBytes: 10,
  physicalBytes: 10,
};

const comparison: DiskUsageComparison = {
  saved,
  changes: [
    {
      location: location('file:///tmp/data/grew'),
      name: 'grew',
      kind: 'directory',
      previousBytes: 10,
      currentBytes: 40,
    },
    {
      location: location('file:///tmp/data/gone'),
      name: 'gone',
      kind: 'directory',
      previousBytes: 7,
      currentBytes: 0,
    },
  ],
};

describe('indexComparison', () => {
  const index = indexComparison(comparison);

  it('reports the change of an entry and nothing for an unchanged one', () => {
    expect(index.delta(node('grew', 'file:///tmp/data/grew', 40))).toBe(30);
    expect(index.delta(node('same', 'file:///tmp/data/same', 40))).toBe(0);
  });

  it('brings back removed entries under their folder', () => {
    const removed = index.removedFrom(node('data', 'file:///tmp/data/', 40));
    expect(removed.map((entry) => [entry.name, entry.physicalBytes])).toEqual([['gone', 0]]);
  });

  it('does not give the small-files sum its folder change', () => {
    expect(index.delta(node('Small files (3)', 'file:///tmp/data/grew', 5))).toBe(0);
  });
});

describe('DiskUsageHistory', () => {
  let root: HTMLElement;
  let scans: SavedDiskUsageScan[];
  let client: DiskUsageHistoryClient;
  const onComparison = vi.fn();

  beforeEach(() => {
    root = document.createElement('div');
    document.body.appendChild(root);
    scans = [];
    onComparison.mockReset();
    client = {
      saveDiskUsageScan: vi.fn(async () => {
        scans = [saved];
        return saved;
      }),
      listSavedDiskUsageScans: vi.fn(async () => ({ scans })),
      deleteSavedDiskUsageScan: vi.fn(async () => {
        scans = [];
      }),
      compareDiskUsageScan: vi.fn(async () => comparison),
    };
    m.mount(root, {
      view: () =>
        m(DiskUsageHistory, {
          client,
          scanId: 'scan-1',
          location: saved.location,
          onComparison,
        }),
    });
  });

  afterEach(() => {
    m.mount(root, null);
    root.remove();
  });

  async function settle(): Promise<void> {
    await new Promise((resolve) => setTimeout(resolve, 0));
    m.redraw.sync();
  }

  it('saves the scan, compares with it and deletes it again', async () => {
    await settle();
    expect(root.querySelector('select')).toBeNull();

    root.querySelector<HTMLButtonElement>('.fm-disk-usage-save')?.click();
    await settle();
    expect(client.saveDiskUsageScan).toHaveBeenCalledWith({ scanId: 'scan-1' });

    const select = root.querySelector('select');
    if (select === null) throw new Error('no saved scans listed');
    select.value = saved.id;
    select.dispatchEvent(new Event('change'));
    await settle();
    expect(client.compareDiskUsageScan).toHaveBeenCalledWith({
      scanId: 'scan-1',
      savedId: saved.id,
    });
    expect(onComparison).toHaveBeenLastCalledWith(comparison);

    root.querySelector<HTMLButtonElement>('.fm-disk-usage-forget')?.click();
    await settle();
    expect(client.deleteSavedDiskUsageScan).toHaveBeenCalledWith({ id: saved.id });
    expect(onComparison).toHaveBeenLastCalledWith(undefined);
    expect(root.querySelector('select')).toBeNull();
  });

  it('says so when a request fails', async () => {
    await settle();
    vi.mocked(client.saveDiskUsageScan).mockRejectedValueOnce(new Error('no'));
    vi.spyOn(console, 'warn').mockImplementation(() => undefined);

    root.querySelector<HTMLButtonElement>('.fm-disk-usage-save')?.click();
    await settle();

    expect(root.querySelector('[role="alert"]')).not.toBeNull();
  });
});
