import { describe, expect, it } from 'vitest';
import { diffSpans } from './diff-spans';

describe('diffSpans', () => {
  it('splits syntax spans at the change boundaries', () => {
    expect(
      diffSpans(
        [{ text: 'const', token: 'keyword' }, { text: ' abc' }],
        [
          { text: 'con', changed: false },
          { text: 'st a', changed: true },
          { text: 'bc', changed: false },
        ],
      ),
    ).toEqual([
      { text: 'con', token: 'keyword', changed: false },
      { text: 'st', token: 'keyword', changed: true },
      { text: ' a', changed: true },
      { text: 'bc', changed: false },
    ]);
  });

  it('marks nothing when there are no segments', () => {
    expect(diffSpans([{ text: 'a' }], [])).toEqual([{ text: 'a', changed: false }]);
  });
});
