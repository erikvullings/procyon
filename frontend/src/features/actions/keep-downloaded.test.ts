import { describe, expect, it, vi } from 'vitest';

import type { EntrySummary, Location, PaneId } from '../../models';
import { keepDownloadedAndReload, oneDriveFilesIn } from './keep-downloaded';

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

const PANE = 'pane-1' as PaneId;

describe('keep downloaded', () => {
  it('keeps only OneDrive files', () => {
    const entries = [
      entry('onedrive.jpg', { cloudProvider: 'oneDrive' }),
      entry('icloud.pdf', { cloudProvider: 'iCloud' }),
      entry('plain.txt'),
      entry('folder', { kind: 'directory', cloudProvider: 'oneDrive' }),
    ];

    expect(oneDriveFilesIn(entries).map((item) => item.name)).toEqual(['onedrive.jpg']);
  });

  it('keeps each file in order and reloads the pane, even after a failure', async () => {
    const keepDownloaded = vi
      .fn()
      .mockResolvedValueOnce(undefined)
      .mockRejectedValueOnce(new Error('sync paused'));
    const load = vi.fn(async () => undefined);

    await expect(
      keepDownloadedAndReload({ keepDownloaded }, { load }, PANE, [
        entry('a', { cloudProvider: 'oneDrive' }),
        entry('b', { cloudProvider: 'oneDrive' }),
        entry('c', { cloudProvider: 'oneDrive' }),
      ]),
    ).rejects.toThrow('sync paused');
    expect(keepDownloaded).toHaveBeenCalledTimes(2);
    expect(load).toHaveBeenCalledWith(PANE);
  });
});
