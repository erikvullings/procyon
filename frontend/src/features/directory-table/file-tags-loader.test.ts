import { describe, expect, it, vi } from 'vitest';

import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import type { EntrySummary } from '../../models';
import type { FileTag } from '../../models/file-tags';
import { FileTagsLoader } from './file-tags-loader';

function entry(name: string): EntrySummary {
  return {
    id: name,
    location: { providerId: 'local', uri: `file:///tmp/${name}` },
    name,
    kind: 'file',
    size: 1,
    modifiedAt: '2026-08-17T00:00:00.000Z',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  };
}

const red: FileTag = { id: 't-red', name: 'Urgent', color: 'red' };
const blue: FileTag = { id: 't-blue', name: 'Later', color: 'blue' };
const green: FileTag = { id: 't-green', name: 'Done', color: 'green' };

const flush = async () => {
  for (let index = 0; index < 5; index += 1) await Promise.resolve();
};

describe('FileTagsLoader', () => {
  it('fetches the visible entries in one batch and caches the answer', async () => {
    const fileTags = vi.fn<WorkspaceClient['fileTags']>().mockResolvedValue({
      tags: [{ location: entry('a.txt').location, tagIds: [red.id, blue.id] }],
    });
    const redraw = vi.fn();
    const loader = new FileTagsLoader({ fileTags }, redraw);
    loader.setDefinitions([red, blue, green]);

    expect(loader.tags(entry('a.txt'))).toEqual([]);
    expect(loader.tags(entry('b.txt'))).toEqual([]);
    expect(loader.tags(entry('a.txt'))).toEqual([]);
    await flush();

    expect(fileTags).toHaveBeenCalledTimes(1);
    expect(fileTags.mock.calls[0]?.[0].locations).toHaveLength(2);
    expect(loader.tags(entry('a.txt'))).toEqual([red, blue]);
    expect(loader.tags(entry('b.txt'))).toEqual([]);
    expect(fileTags).toHaveBeenCalledTimes(1);
    expect(redraw).toHaveBeenCalled();
  });

  it('skips ids whose tag was deleted meanwhile', async () => {
    const fileTags = vi.fn<WorkspaceClient['fileTags']>().mockResolvedValue({
      tags: [{ location: entry('a.txt').location, tagIds: [red.id, 'gone'] }],
    });
    const loader = new FileTagsLoader({ fileTags }, vi.fn());
    loader.setDefinitions([red]);
    loader.tags(entry('a.txt'));
    await flush();
    expect(loader.tags(entry('a.txt'))).toEqual([red]);
  });

  it('treats a failed lookup as untagged and does not retry in a loop', async () => {
    const fileTags = vi.fn<WorkspaceClient['fileTags']>().mockRejectedValue(new Error('boom'));
    const loader = new FileTagsLoader({ fileTags }, vi.fn());
    loader.tags(entry('a.txt'));
    await flush();
    expect(loader.tags(entry('a.txt'))).toEqual([]);
    await flush();
    expect(fileTags).toHaveBeenCalledTimes(1);
  });

  it('forgets everything on invalidate so edited tags are fetched again', async () => {
    const fileTags = vi
      .fn<WorkspaceClient['fileTags']>()
      .mockResolvedValueOnce({ tags: [] })
      .mockResolvedValueOnce({ tags: [{ location: entry('a.txt').location, tagIds: [green.id] }] });
    const loader = new FileTagsLoader({ fileTags }, vi.fn());
    loader.setDefinitions([green]);
    loader.tags(entry('a.txt'));
    await flush();
    loader.invalidate();
    loader.tags(entry('a.txt'));
    await flush();
    expect(loader.tags(entry('a.txt'))).toEqual([green]);
  });
});
