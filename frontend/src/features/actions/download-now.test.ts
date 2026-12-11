import { describe, expect, it, vi } from 'vitest';

import type { EntrySummary, Location } from '../../models';
import {
  DOWNLOAD_CONFIRM_THRESHOLD_BYTES,
  downloadPlaceholders,
  needsDownloadConfirmation,
  placeholdersIn,
} from './download-now';

function entry(name: string, overrides: Partial<EntrySummary> = {}): EntrySummary {
  return {
    id: `id-${name}` as EntrySummary['id'],
    location: { providerId: 'local', uri: `file:///${name}` } as Location,
    name,
    kind: 'file',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
    ...overrides,
  };
}

describe('download now', () => {
  it('keeps only files that report online-only availability', () => {
    const entries = [
      entry('cloud.pdf', { availability: 'onlineOnly' }),
      entry('local.pdf', { availability: 'local' }),
      entry('unknown.pdf'),
      entry('folder', { kind: 'directory', availability: 'onlineOnly' }),
    ];

    expect(placeholdersIn(entries).map((item) => item.name)).toEqual(['cloud.pdf']);
  });

  it('includes a placeholder that is already downloading, since reading it waits for that download', () => {
    const entries = [entry('busy.pdf', { availability: 'downloading' })];

    expect(placeholdersIn(entries).map((item) => item.name)).toEqual(['busy.pdf']);
  });

  it('asks for confirmation only above the threshold', () => {
    expect(needsDownloadConfirmation(DOWNLOAD_CONFIRM_THRESHOLD_BYTES)).toBe(false);
    expect(needsDownloadConfirmation(DOWNLOAD_CONFIRM_THRESHOLD_BYTES + 1)).toBe(true);
  });

  it('downloads placeholders one after another in selection order', async () => {
    const order: string[] = [];
    const downloadEntry = vi.fn(async (location: Location) => {
      order.push(location.uri);
      return { status: 'downloaded' as const, bytes: 1 };
    });

    await downloadPlaceholders({ downloadEntry }, [
      entry('a', { availability: 'onlineOnly' }),
      entry('b', { availability: 'onlineOnly' }),
    ]);

    expect(order).toEqual(['file:///a', 'file:///b']);
  });

  it('stops at the first failure and rethrows it', async () => {
    const downloadEntry = vi
      .fn<(location: Location) => Promise<never>>()
      .mockRejectedValueOnce(new Error('offline'));

    await expect(
      downloadPlaceholders({ downloadEntry }, [
        entry('a', { availability: 'onlineOnly' }),
        entry('b', { availability: 'onlineOnly' }),
      ]),
    ).rejects.toThrow('offline');
    expect(downloadEntry).toHaveBeenCalledTimes(1);
  });

  it('reports progress after each file completes', async () => {
    const progress: number[] = [];

    await downloadPlaceholders(
      { downloadEntry: async () => ({ status: 'downloaded' as const, bytes: 1 }) },
      [entry('a', { availability: 'onlineOnly' }), entry('b', { availability: 'onlineOnly' })],
      { onProgress: (completed) => progress.push(completed) },
    );

    expect(progress).toEqual([1, 2]);
  });

  it('starts no further file once the run is cancelled, and resolves rather than failing', async () => {
    const controller = new AbortController();
    const downloadEntry = vi.fn(async () => {
      controller.abort();
      return { status: 'downloaded' as const, bytes: 1 };
    });

    await downloadPlaceholders(
      { downloadEntry },
      [entry('a', { availability: 'onlineOnly' }), entry('b', { availability: 'onlineOnly' })],
      { signal: controller.signal },
    );

    expect(downloadEntry).toHaveBeenCalledTimes(1);
  });

  it('passes the run signal to each request so an in-flight download can be aborted', async () => {
    const controller = new AbortController();
    const downloadEntry = vi.fn(async () => ({ status: 'downloaded' as const, bytes: 1 }));

    await downloadPlaceholders({ downloadEntry }, [entry('a', { availability: 'onlineOnly' })], {
      signal: controller.signal,
    });

    expect(downloadEntry).toHaveBeenCalledWith(expect.anything(), controller.signal);
  });
});
