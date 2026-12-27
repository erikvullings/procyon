import { describe, expect, it } from 'vitest';
import { copyHunk, correspondingLine, diffLines } from './line-diff';

const lines = (text: string) => text.split('\n');

/** Copying every hunk (from the last, so earlier positions hold) must reproduce the source. */
function takeAll(left: string, right: string, to: 'left' | 'right'): string {
  let text = to === 'right' ? right : left;
  for (const hunk of [...diffLines(lines(left), lines(right))].reverse()) {
    text = copyHunk(to === 'right' ? left : text, to === 'right' ? text : right, hunk, to);
  }
  return text;
}

describe('diffLines', () => {
  it('reports replaced, deleted and inserted runs', () => {
    expect(diffLines(lines('a\nb\nc\nd'), lines('a\nB\nc\nd\ne'))).toEqual([
      { aStart: 1, aEnd: 2, bStart: 1, bEnd: 2 },
      { aStart: 4, aEnd: 4, bStart: 4, bEnd: 5 },
    ]);
    expect(diffLines(lines('a\nb\nc'), lines('a\nc'))).toEqual([
      { aStart: 1, aEnd: 2, bStart: 1, bEnd: 1 },
    ]);
  });

  it('sees a missing final newline as a difference', () => {
    expect(diffLines(lines('a\n'), lines('a'))).toHaveLength(1);
    expect(diffLines(lines('a\n'), lines('a\n'))).toEqual([]);
  });

  it('honours the ignore options', () => {
    expect(diffLines(['A  b'], ['a b'], { ignoreCase: true, ignoreWhitespace: true })).toEqual([]);
    expect(diffLines(['A  b'], ['a b'])).toHaveLength(1);
  });

  it('keeps the unchanged lines between changes, for random edits', () => {
    let seed = 7;
    const random = (bound: number) => {
      seed = (seed * 48271) % 2147483647;
      return seed % bound;
    };
    for (let round = 0; round < 300; round++) {
      const make = () => Array.from({ length: random(12) }, () => 'abc'[random(3)]).join('\n');
      const left = make();
      const right = make();
      expect(takeAll(left, right, 'right')).toBe(left);
      expect(takeAll(left, right, 'left')).toBe(right);
    }
  });

  it('shows wildly different texts as one change', () => {
    const a = Array.from({ length: 4000 }, (_, index) => `a${index}`);
    const b = Array.from({ length: 4000 }, (_, index) => `b${index}`);
    expect(diffLines(a, b)).toEqual([{ aStart: 0, aEnd: 4000, bStart: 0, bEnd: 4000 }]);
  });
});

describe('correspondingLine', () => {
  const hunks = diffLines(lines('a\nb\nc\nd'), lines('a\nx\ny\nb\nc\nd'));

  it('follows insertions in both directions', () => {
    expect(correspondingLine(hunks, 0, 'left')).toBe(0);
    expect(correspondingLine(hunks, 3, 'left')).toBe(5);
    expect(correspondingLine(hunks, 5, 'right')).toBe(3);
    expect(correspondingLine(hunks, 2, 'right')).toBe(1);
  });
});
