import { describe, expect, it } from 'vitest';

import { allLocationGroups, archiveRootLocations, TREE_GROUP_PROVIDER } from './tree-roots';

describe('all-locations tree roots', () => {
  it('lists each open archive once, at its top', () => {
    const roots = archiveRootLocations([
      { providerId: 'file', uri: 'mock:///plain' },
      { providerId: 'archive', uri: 'archive://file%3A%2F%2F%2Ftmp%2Fa.zip!/inner' },
      { providerId: 'archive', uri: 'archive://file%3A%2F%2F%2Ftmp%2Fa.zip!/' },
    ]);

    expect(roots).toEqual([
      {
        location: { providerId: 'archive', uri: 'archive://file%3A%2F%2F%2Ftmp%2Fa.zip!/' },
        name: 'a.zip',
      },
    ]);
  });

  it('builds the four groups in order, with their members', () => {
    const groups = allLocationGroups({
      favourites: [{ label: 'Docs', location: { providerId: 'file', uri: 'mock:///Documents' } }],
      volumes: [{ name: 'Disk', location: { providerId: 'file', uri: 'mock:///' } }],
      connections: [],
      openLocations: [],
    });

    expect(groups.map((group) => group.location.providerId)).toEqual(
      Array.from({ length: 4 }, () => TREE_GROUP_PROVIDER),
    );
    expect(groups.map((group) => group.children?.map((child) => child.name))).toEqual([
      ['Docs'],
      ['Disk'],
      [],
      [],
    ]);
  });
});
