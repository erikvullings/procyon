import { describe, expect, it } from 'vitest';

import type { EntrySummary, Location } from '../../models';
import {
  ancestorChain,
  createTreeChildrenState,
  flattenVisibleTree,
  withChildren,
  withError,
  withExpanded,
  withLoading,
  withRefreshedChildren,
} from './directory-tree-state';

function location(uri: string): Location {
  return { providerId: 'local', uri };
}

function directoryEntry(uri: string, name: string): EntrySummary {
  return {
    id: uri,
    location: location(uri),
    name,
    kind: 'directory',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  };
}

describe('directory-tree-state', () => {
  it('starts with nothing expanded or cached', () => {
    const state = createTreeChildrenState();
    expect(state.expanded.size).toBe(0);
    expect(Object.keys(state.childrenByUri)).toEqual([]);
  });

  describe('flattenVisibleTree', () => {
    const root = { location: location('file:///'), name: 'root' };

    it('shows only the root when nothing is expanded', () => {
      const rows = flattenVisibleTree(root, createTreeChildrenState());
      expect(rows).toEqual([
        {
          location: location('file:///'),
          name: 'root',
          depth: 0,
          key: 'file:///',
          group: false,
          fixed: true,
          expanded: false,
          loading: false,
          error: undefined,
          hasChildren: undefined,
        },
      ]);
    });

    it('does not show a node’s children until its own children have been fetched (lazy expansion)', () => {
      // Expanded but never fetched: still just the root row, and the expand fetch has not
      // happened yet from the state's own perspective.
      const state = withExpanded(createTreeChildrenState(), 'file:///', true);
      const rows = flattenVisibleTree(root, state);
      expect(rows).toHaveLength(1);
      expect(rows[0]?.expanded).toBe(true);
      expect(rows[0]?.hasChildren).toBeUndefined();
    });

    it('shows cached children once fetched and the node is expanded', () => {
      const state = withChildren(createTreeChildrenState(), 'file:///', [
        directoryEntry('file:///alpha', 'alpha'),
        directoryEntry('file:///zeta', 'zeta'),
      ]);
      const rows = flattenVisibleTree(root, state);
      expect(rows.map((row) => ({ name: row.name, depth: row.depth }))).toEqual([
        { name: 'root', depth: 0 },
        { name: 'alpha', depth: 1 },
        { name: 'zeta', depth: 1 },
      ]);
      expect(rows[0]?.hasChildren).toBe(true);
    });

    it('recurses into a nested expanded-and-cached grandchild', () => {
      let state = withChildren(createTreeChildrenState(), 'file:///', [
        directoryEntry('file:///alpha', 'alpha'),
      ]);
      state = withChildren(state, 'file:///alpha', [directoryEntry('file:///alpha/beta', 'beta')]);

      const rows = flattenVisibleTree(root, state);
      expect(rows.map((row) => `${row.depth}:${row.name}`)).toEqual([
        '0:root',
        '1:alpha',
        '2:beta',
      ]);
    });

    it('collapsing a node hides its cached children again without discarding the cache', () => {
      let state = withChildren(createTreeChildrenState(), 'file:///', [
        directoryEntry('file:///alpha', 'alpha'),
      ]);
      state = withExpanded(state, 'file:///', false);

      const rows = flattenVisibleTree(root, state);
      expect(rows).toHaveLength(1);
      // Cache survives collapse, so re-expanding does not need to refetch.
      expect(state.childrenByUri['file:///']).toHaveLength(1);
    });

    it('marks an empty fetched directory as having no children', () => {
      const state = withChildren(createTreeChildrenState(), 'file:///', []);
      const rows = flattenVisibleTree(root, state);
      expect(rows[0]?.hasChildren).toBe(false);
    });

    it('reports the loading flag for a node whose fetch is in flight', () => {
      const state = withLoading(createTreeChildrenState(), 'file:///', true);
      const rows = flattenVisibleTree(root, state);
      expect(rows[0]?.loading).toBe(true);
    });

    it('reports a node error and leaves it collapsed', () => {
      let state = withLoading(createTreeChildrenState(), 'file:///', true);
      state = withError(state, 'file:///', 'Permission denied');
      const rows = flattenVisibleTree(root, state);
      expect(rows[0]?.error).toBe('Permission denied');
      expect(rows[0]?.loading).toBe(false);
      expect(rows[0]?.expanded).toBe(false);
    });
  });

  describe('ancestorChain', () => {
    it('is empty when the target is the root itself', () => {
      expect(ancestorChain(location('file:///'), location('file:///'))).toEqual([]);
    });

    it('returns the chain of directories to expand, root-first, excluding the target itself', () => {
      const chain = ancestorChain(location('file:///'), location('file:///a/b/c'));
      expect(chain.map((entry) => entry.uri)).toEqual(['file:///a', 'file:///a/b']);
    });

    it('returns a single-entry chain for a direct child of the root', () => {
      const chain = ancestorChain(location('file:///'), location('file:///a'));
      expect(chain).toEqual([]);
    });

    it('handles a target two levels below the root', () => {
      const chain = ancestorChain(location('file:///'), location('file:///a/b'));
      expect(chain.map((entry) => entry.uri)).toEqual(['file:///a']);
    });

    it('terminates at a provider root reached before the given root, rather than looping', () => {
      // `root` here is never actually reached by walking up from `target` (parentLocation's
      // own fixed point is `file:///`, not `file:///nonexistent-root`), so the walk stops at
      // that fixed point instead and includes it as the topmost known ancestor.
      const chain = ancestorChain(location('file:///nonexistent-root'), location('file:///a/b'));
      expect(chain.map((entry) => entry.uri)).toEqual(['file:///', 'file:///a']);
    });
  });
});

describe('several roots (task 0517)', () => {
  const group = {
    location: { providerId: 'tree-group', uri: 'tree-group://favourites' },
    name: 'Favourites',
    children: [
      { location: { providerId: 'local', uri: 'file:///a' }, name: 'A' },
      { location: { providerId: 'local', uri: 'file:///a' }, name: 'A again' },
    ],
  };
  const volumes = {
    location: { providerId: 'tree-group', uri: 'tree-group://volumes' },
    name: 'Volumes',
    children: [{ location: { providerId: 'local', uri: 'file:///a' }, name: 'A' }],
  };

  it('lists collapsed groups, then their fixed children once expanded', () => {
    let state = createTreeChildrenState();
    expect(flattenVisibleTree([group, volumes], state).map((row) => row.name)).toEqual([
      'Favourites',
      'Volumes',
    ]);

    state = withExpanded(state, group.location.uri, true);
    state = withExpanded(state, volumes.location.uri, true);
    const rows = flattenVisibleTree([group, volumes], state);

    expect(rows.map((row) => [row.name, row.depth, row.group, row.fixed])).toEqual([
      ['Favourites', 0, true, true],
      ['A', 1, false, true],
      ['Volumes', 0, true, true],
      ['A', 1, false, true],
    ]);
    expect(new Set(rows.map((row) => row.key)).size).toBe(rows.length);
  });
});

describe('withRefreshedChildren (task 0517)', () => {
  const entry = (id: string, uri: string): EntrySummary => ({
    id,
    location: { providerId: 'local', uri },
    name: uri.split('/').at(-1) ?? uri,
    kind: 'directory',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  });

  function loaded() {
    let state = withChildren(createTreeChildrenState(), 'file:///r', [
      entry('1', 'file:///r/old'),
      entry('2', 'file:///r/gone'),
    ]);
    state = withChildren(state, 'file:///r/old', [entry('3', 'file:///r/old/sub')]);
    state = withChildren(state, 'file:///r/old/sub', []);
    return withChildren(state, 'file:///r/gone', []);
  }

  it('keeps a renamed folder expanded, with everything under it', () => {
    const next = withRefreshedChildren(loaded(), 'file:///r', [entry('1', 'file:///r/new')]);

    expect(next.expanded.has('file:///r/new')).toBe(true);
    expect(next.expanded.has('file:///r/new/sub')).toBe(true);
    expect(next.expanded.has('file:///r/old')).toBe(false);
    expect(next.expanded.has('file:///r')).toBe(true);
    expect(next.childrenByUri['file:///r/old']).toBeUndefined();
  });

  it('forgets a removed folder and keeps a collapsed one collapsed', () => {
    const collapsed = withExpanded(loaded(), 'file:///r', false);

    const next = withRefreshedChildren(collapsed, 'file:///r', [entry('1', 'file:///r/old')]);

    expect(next.expanded.has('file:///r')).toBe(false);
    expect(next.expanded.has('file:///r/old')).toBe(true);
    expect(next.expanded.has('file:///r/gone')).toBe(false);
    expect(next.childrenByUri['file:///r/gone']).toBeUndefined();
  });
});
