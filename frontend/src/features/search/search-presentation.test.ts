import { describe, expect, it } from 'vitest';

import { type SearchPresentation, withSkippedByIgnoreRules } from './search-presentation';

describe('withSkippedByIgnoreRules', () => {
  const base: SearchPresentation = {
    kind: 'filename',
    term: 'report',
    executionMode: 'liveRecursive',
  };

  it('records a positive count and leaves the rest alone', () => {
    expect(withSkippedByIgnoreRules(base, 3).skippedByIgnoreRules).toBe(3);
    expect(withSkippedByIgnoreRules(base, 0)).toBe(base);
    expect(withSkippedByIgnoreRules(base, undefined)).toBe(base);
  });
});
