import { describe, expect, it } from 'vitest';
import { findConflicts, resolveConflict } from './conflict-markers';
import { mergeThreeWay } from './three-way';

const conflicted = 'a\n<<<<<<< HEAD\nours\n||||||| base\nold\n=======\ntheirs\n>>>>>>> topic\nz\n';

describe('conflict markers', () => {
  it('reads blocks, with the base of the diff3 style', () => {
    expect(findConflicts(conflicted)).toEqual([
      {
        start: 1,
        end: 8,
        ours: ['ours'],
        base: ['old'],
        theirs: ['theirs'],
        oursName: 'HEAD',
        theirsName: 'topic',
      },
    ]);
  });

  it('replaces a block with either side or both, keeping the rest', () => {
    const [conflict] = findConflicts(conflicted);
    if (conflict === undefined) throw new Error('no conflict');
    expect(resolveConflict(conflicted, conflict, 'ours')).toBe('a\nours\nz\n');
    expect(resolveConflict(conflicted, conflict, 'theirs')).toBe('a\ntheirs\nz\n');
    expect(resolveConflict(conflicted, conflict, 'both')).toBe('a\nours\ntheirs\nz\n');
  });

  it('leaves unfinished blocks and look-alikes alone', () => {
    expect(findConflicts('<<<<<<< HEAD\na\n=======\nb\n')).toEqual([]);
    expect(findConflicts('<<<<<<<<<<\n=======\n>>>>>>>\n')).toEqual([]);
  });
});

describe('mergeThreeWay', () => {
  const names = { ours: 'mine', theirs: 'other' };
  const merge = (base: string, ours: string, theirs: string) =>
    mergeThreeWay(base, ours, theirs, names);

  it('takes the changes of either side', () => {
    expect(merge('a\nb\nc\nd\ne\n', 'A\nb\nc\nd\ne\n', 'a\nb\nc\nd\nE\n')).toBe('A\nb\nc\nd\nE\n');
    expect(merge('a\nb\n', 'a\nb\n', 'a\nb\nc\n')).toBe('a\nb\nc\n');
    expect(merge('a\nb\nc\n', 'a\nc\n', 'a\nb\nc\n')).toBe('a\nc\n');
  });

  it('takes a change both made only once', () => {
    expect(merge('a\nb\n', 'a\nB\n', 'a\nB\n')).toBe('a\nB\n');
  });

  it('marks changes that collide', () => {
    expect(merge('a\nb\nc\n', 'a\nB\nc\n', 'a\n2\nc\n')).toBe(
      'a\n<<<<<<< mine\nB\n=======\n2\n>>>>>>> other\nc\n',
    );
    expect(findConflicts(merge('', 'x', 'y'))).toHaveLength(1);
  });
});
