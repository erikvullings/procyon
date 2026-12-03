import { describe, expect, it, vi } from 'vitest';

import type { EntrySummary } from '../../models';
import type { FileTag } from '../../models/file-tags';
import type { ColorTagsDialogRequest } from '../dialogs/dialog-ui-controller';
import { createColorTagsWiring } from './color-tags-wiring';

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

const urgent: FileTag = { id: 'urgent', name: 'Urgent', color: 'red' };
const later: FileTag = { id: 'later', name: 'Later', color: 'blue' };

function setup(tagged: Record<string, string[]> = {}) {
  let shown: ColorTagsDialogRequest | undefined;
  let tags: FileTag[] = [urgent, later];
  const assignFileTag = vi.fn().mockResolvedValue(undefined);
  const createFileTag = vi.fn((request: { name: string; color: FileTag['color'] }) => {
    const tag = { id: request.name.toLowerCase(), ...request };
    tags = [...tags, tag];
    return Promise.resolve(tag);
  });
  const updateFileTag = vi.fn((request: { id: string; name?: string }) => {
    tags = tags.map((tag) =>
      tag.id === request.id ? { ...tag, name: request.name ?? tag.name } : tag,
    );
    return Promise.resolve();
  });
  const deleteFileTag = vi.fn((request: { id: string }) => {
    tags = tags.filter((tag) => tag.id !== request.id);
    return Promise.resolve();
  });
  const changed = vi.fn();
  const wiring = createColorTagsWiring({
    client: () => ({
      fileTags: (request) =>
        Promise.resolve({
          tags: request.locations.flatMap((location) => {
            const tagIds = tagged[location.uri.split('/').pop() ?? ''];
            return tagIds === undefined ? [] : [{ location, tagIds }];
          }),
        }),
      assignFileTag,
      listFileTags: () => Promise.resolve({ tags: tags.map((tag) => ({ tag, count: 0 })) }),
      createFileTag,
      updateFileTag,
      deleteFileTag,
    }),
    current: () => shown,
    show: (request) => {
      shown = request;
    },
    changed,
    redraw: vi.fn(),
  });
  return {
    wiring,
    assignFileTag,
    createFileTag,
    updateFileTag,
    deleteFileTag,
    changed,
    shown: () => shown,
  };
}

describe('named tags wiring', () => {
  it('lists every tag and shows which ones the selection carries, all or only some', async () => {
    const { wiring, shown } = setup({ 'a.txt': ['urgent', 'later'], 'b.txt': ['urgent'] });
    await wiring.open([entry('a.txt'), entry('b.txt')]);
    expect(shown()?.tags.map((tag) => tag.name)).toEqual(['Urgent', 'Later']);
    expect(shown()?.states.urgent).toBe('all');
    expect(shown()?.states.later).toBe('some');
  });

  it('gives a mixed tag to every entry, and takes a full one away from all', async () => {
    const { wiring, assignFileTag, changed, shown } = setup({ 'a.txt': ['later'] });
    await wiring.open([entry('a.txt'), entry('b.txt')]);

    await wiring.toggle('later');
    expect(assignFileTag).toHaveBeenLastCalledWith({
      locations: [entry('a.txt').location, entry('b.txt').location],
      tagId: 'later',
      assigned: true,
    });
    expect(shown()?.states.later).toBe('all');

    await wiring.toggle('later');
    expect(assignFileTag).toHaveBeenLastCalledWith(expect.objectContaining({ assigned: false }));
    expect(shown()?.states.later).toBe('none');
    expect(changed).toHaveBeenCalledTimes(2);
  });

  it('keeps the old state and shows the error when the backend refuses the change', async () => {
    const { wiring, assignFileTag, changed, shown } = setup();
    await wiring.open([entry('a.txt')]);
    assignFileTag.mockRejectedValueOnce(new Error('too many'));
    await wiring.toggle('urgent');
    expect(shown()?.states.urgent).toBe('none');
    expect(shown()?.error).toBe('too many');
    expect(changed).not.toHaveBeenCalled();
  });

  it('creates, renames and deletes tags, reloading the list each time', async () => {
    const { wiring, shown, changed } = setup({ 'a.txt': ['urgent'] });
    await wiring.open([entry('a.txt')]);

    await wiring.create('Review', 'green');
    expect(shown()?.tags.map((tag) => tag.name)).toEqual(['Urgent', 'Later', 'Review']);

    await wiring.update('later', 'Someday', 'blue');
    expect(shown()?.tags.map((tag) => tag.name)).toContain('Someday');

    await wiring.remove('urgent');
    expect(shown()?.tags.map((tag) => tag.id)).not.toContain('urgent');
    expect(shown()?.states.urgent).toBeUndefined();
    expect(changed).toHaveBeenCalledTimes(3);
  });

  it('surfaces a refused create (duplicate name) without losing the list', async () => {
    const { wiring, createFileTag, shown } = setup();
    await wiring.open([entry('a.txt')]);
    createFileTag.mockRejectedValueOnce(new Error('a tag with that name already exists'));
    await wiring.create('Urgent', 'red');
    expect(shown()?.error).toBe('a tag with that name already exists');
    expect(shown()?.tags).toHaveLength(2);
  });
});
