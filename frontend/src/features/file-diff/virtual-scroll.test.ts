import { describe, expect, it } from 'vitest';
import { MAX_SPACER_HEIGHT, rulerMarks, scrollGeometry } from './virtual-scroll';

describe('scrollGeometry', () => {
  it('is one to one for lists that fit in an element', () => {
    const geometry = scrollGeometry(10_000, 500);
    expect(geometry.scaled).toBe(false);
    expect(geometry.spacerHeight).toBe(10_000);
    expect(geometry.toLogical(1_234)).toBe(1_234);
    expect(geometry.toPhysical(1_234)).toBe(1_234);
  });

  it('scales a list taller than an element so the last row stays reachable', () => {
    const total = 200_000_000;
    const geometry = scrollGeometry(total, 500);
    expect(geometry.scaled).toBe(true);
    expect(geometry.spacerHeight).toBe(MAX_SPACER_HEIGHT);
    expect(geometry.toLogical(MAX_SPACER_HEIGHT - 500)).toBeCloseTo(total - 500, 0);
    expect(geometry.toPhysical(total - 500)).toBeCloseTo(MAX_SPACER_HEIGHT - 500, 0);
  });
});

describe('rulerMarks', () => {
  it('places blocks as fractions and merges neighbours', () => {
    const marks = rulerMarks(
      [
        { start: 0, length: 1 },
        { start: 1, length: 1 },
        { start: 50, length: 10 },
      ],
      100,
      100,
    );
    expect(marks).toEqual([
      { top: 0, height: 0.02, row: 0 },
      { top: 0.5, height: 0.1, row: 50 },
    ]);
  });

  it('is empty without rows', () => {
    expect(rulerMarks([{ start: 0, length: 1 }], 0)).toEqual([]);
  });
});
