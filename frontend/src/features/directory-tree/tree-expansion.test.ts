import { describe, expect, it } from 'vitest';

import { MAX_TREE_ROOTS, rememberedUris, withRememberedUris } from './tree-expansion';

describe('remembered tree expansion', () => {
  it('keeps one list per root, newest last, and drops empty ones', () => {
    let remembered = withRememberedUris([], '/', new Set(['/b', '/a']));
    remembered = withRememberedUris(remembered, 'sftp://h/', new Set(['sftp://h/x']));
    remembered = withRememberedUris(remembered, '/', new Set(['/c']));

    expect(remembered.map((entry) => entry.root)).toEqual(['sftp://h/', '/']);
    expect(rememberedUris(remembered, '/')).toEqual(['/c']);
    expect(withRememberedUris(remembered, '/', new Set())).toEqual([
      { root: 'sftp://h/', uris: ['sftp://h/x'] },
    ]);
  });

  it('bounds the number of roots', () => {
    let remembered = withRememberedUris([], 'first', new Set(['a']));
    for (let index = 0; index < MAX_TREE_ROOTS; index += 1) {
      remembered = withRememberedUris(remembered, `root-${index}`, new Set(['a']));
    }

    expect(remembered).toHaveLength(MAX_TREE_ROOTS);
    expect(rememberedUris(remembered, 'first')).toEqual([]);
  });

  it('never remembers what was open in an encrypted folder', () => {
    const remembered = withRememberedUris(
      [{ root: 'vault://abc/', uris: ['vault://abc/'] }],
      'all',
      new Set(['vault://abc/', 'vault://abc/diary', 'archive://vault://abc/a.zip!/', 'mock:///']),
    );

    expect(remembered).toEqual([{ root: 'all', uris: ['mock:///'] }]);
    expect(withRememberedUris([], 'vault://abc/', new Set(['mock:///']))).toEqual([]);
  });
});
