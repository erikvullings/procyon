import { afterEach, describe, expect, it, vi } from 'vitest';

import { prefersReducedMotion } from './reduced-motion';

afterEach(() => vi.unstubAllGlobals());

describe('reduced motion (task 0530)', () => {
  it('follows the system setting', () => {
    for (const reduced of [true, false]) {
      vi.stubGlobal('matchMedia', (query: string) => ({
        matches: reduced && query === '(prefers-reduced-motion: reduce)',
      }));
      expect(prefersReducedMotion()).toBe(reduced);
    }
  });

  it('is off where the question cannot be asked', () => {
    vi.stubGlobal('matchMedia', undefined);
    expect(prefersReducedMotion()).toBe(false);
  });
});
