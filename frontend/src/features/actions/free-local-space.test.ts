import { describe, expect, it, vi } from 'vitest';

import type { EntrySummary, Location, PaneId } from '../../models';
import { freeableCopiesIn, freeLocalCopiesAndReload } from './free-local-space';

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

describe('free local space', () => {
  it('keeps only files whose local copy can be freed', () => {
    const entries = [
      entry('icloud.pdf', { availability: 'localEvictable' }),
      entry('cloud.pdf', { availability: 'onlineOnly' }),
      entry('local.pdf', { availability: 'local' }),
      entry('folder', { kind: 'directory', availability: 'localEvictable' }),
    ];

    expect(freeableCopiesIn(entries).map((item) => item.name)).toEqual(['icloud.pdf']);
  });

  it('frees each copy in order and reloads the pane', async () => {
    const freed: string[] = [];
    const freeLocalSpace = vi.fn(async (location: Location) => {
      freed.push(location.uri);
    });
    const load = vi.fn(async () => undefined);

    await freeLocalCopiesAndReload({ freeLocalSpace }, { load }, PANE, [
      entry('a', { availability: 'localEvictable' }),
      entry('b', { availability: 'localEvictable' }),
    ]);

    expect(freed).toEqual(['file:///a', 'file:///b']);
    expect(load).toHaveBeenCalledWith(PANE);
  });

  it('stops at the first failure but still reloads the pane so badges follow', async () => {
    const freeLocalSpace = vi.fn().mockRejectedValueOnce(new Error('not uploaded yet'));
    const load = vi.fn(async () => undefined);

    await expect(
      freeLocalCopiesAndReload({ freeLocalSpace }, { load }, PANE, [
        entry('a', { availability: 'localEvictable' }),
        entry('b', { availability: 'localEvictable' }),
      ]),
    ).rejects.toThrow('not uploaded yet');
    expect(freeLocalSpace).toHaveBeenCalledTimes(1);
    expect(load).toHaveBeenCalledWith(PANE);
  });
});
