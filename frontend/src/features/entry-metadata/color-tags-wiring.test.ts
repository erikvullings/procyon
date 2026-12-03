import { describe, expect, it, vi } from 'vitest';

import type { EntrySummary } from '../../models';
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

function setup(tagged: Record<string, ('red' | 'blue')[]> = {}) {
  let shown: ColorTagsDialogRequest | undefined;
  const assignFileTag = vi.fn().mockResolvedValue(undefined);
  const changed = vi.fn();
  const wiring = createColorTagsWiring({
    client: () => ({
      fileTags: (request) =>
        Promise.resolve({
          tags: request.locations.flatMap((location) => {
            const colors = tagged[location.uri.split('/').pop() ?? ''];
            return colors === undefined ? [] : [{ location, colors }];
          }),
        }),
      assignFileTag,
      listFileTags: () => Promise.resolve({ tags: [{ color: 'red', name: 'Urgent', count: 1 }] }),
    }),
    current: () => shown,
    show: (request) => {
      shown = request;
    },
    changed,
    redraw: vi.fn(),
  });
  return { wiring, assignFileTag, changed, shown: () => shown };
}

describe('colour tags wiring', () => {
  it('shows which colours the selection carries, all or only some', async () => {
    const { wiring, shown } = setup({ 'a.txt': ['red', 'blue'], 'b.txt': ['red'] });
    await wiring.open([entry('a.txt'), entry('b.txt')]);
    expect(shown()?.states.red).toBe('all');
    expect(shown()?.states.blue).toBe('some');
    expect(shown()?.states.green).toBe('none');
    expect(shown()?.names.red).toBe('Urgent');
  });

  it('gives a mixed colour to every entry, and takes a full one away from all', async () => {
    const { wiring, assignFileTag, changed, shown } = setup({ 'a.txt': ['blue'] });
    await wiring.open([entry('a.txt'), entry('b.txt')]);

    await wiring.toggle('blue');
    expect(assignFileTag).toHaveBeenLastCalledWith({
      locations: [entry('a.txt').location, entry('b.txt').location],
      color: 'blue',
      assigned: true,
    });
    expect(shown()?.states.blue).toBe('all');

    await wiring.toggle('blue');
    expect(assignFileTag).toHaveBeenLastCalledWith(expect.objectContaining({ assigned: false }));
    expect(shown()?.states.blue).toBe('none');
    expect(changed).toHaveBeenCalledTimes(2);
  });

  it('keeps the old state when the backend refuses the change', async () => {
    const { wiring, assignFileTag, changed, shown } = setup();
    await wiring.open([entry('a.txt')]);
    assignFileTag.mockRejectedValueOnce(new Error('too many'));
    await wiring.toggle('red');
    expect(shown()?.states.red).toBe('none');
    expect(changed).not.toHaveBeenCalled();
  });
});
