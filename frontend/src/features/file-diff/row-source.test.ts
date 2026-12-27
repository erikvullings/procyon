import { describe, expect, it, vi } from 'vitest';
import type { DiffRow, FileDiffResult } from '../../models';
import { createRowSource, PAGE_ROWS } from './row-source';

const row = (line: number): DiffRow => ({
  kind: 'equal',
  leftLine: line,
  rightLine: line,
  leftText: `${line}`,
  rightText: `${line}`,
  leftSegments: [],
  rightSegments: [],
});

const page = (start: number) => Array.from({ length: PAGE_ROWS }, (_, i) => row(start + i + 1));

const windowed: FileDiffResult = {
  outcome: 'text',
  leftSize: 1,
  rightSize: 1,
  identical: true,
  sizeLimitBytes: 1,
  lineLimit: 1,
  rows: page(0),
  changeStarts: [],
  changeLengths: [],
  totalRows: 1_000_000,
  windowId: 'w1',
};

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('createRowSource', () => {
  it('fetches the pages shown once, and releases the index', async () => {
    const diffRows = vi.fn(async (_id: string, start: number) => page(start));
    const closeDiff = vi.fn().mockResolvedValue(undefined);
    const redraw = vi.fn();
    const source = createRowSource({ diffRows, closeDiff }, windowed, redraw);
    expect(source.row(10)?.leftLine).toBe(11);
    source.ensure(500_000, 500_040);
    source.ensure(500_000, 500_040);
    expect(source.row(500_000)).toBeUndefined();
    await settle();
    expect(diffRows).toHaveBeenCalledTimes(1);
    expect(source.row(500_000)?.leftLine).toBe(500_001);
    expect(redraw).toHaveBeenCalled();
    source.dispose();
    expect(closeDiff).toHaveBeenCalledWith('w1');
  });

  it('reports why rows can no longer be read', async () => {
    const diffRows = vi.fn().mockRejectedValue(new Error('gone'));
    const source = createRowSource({ diffRows, closeDiff: vi.fn() }, windowed, () => {});
    source.ensure(5_000, 5_010);
    await settle();
    expect(source.failure()).toContain('gone');
  });

  it('asks for a new comparison when the backend no longer holds this one', async () => {
    const expired = { details: { reason: 'diffSessionExpired' } };
    const diffRows = vi.fn().mockRejectedValue(expired);
    const onExpired = vi.fn().mockReturnValue(true);
    const source = createRowSource({ diffRows, closeDiff: vi.fn() }, windowed, () => {}, {
      onExpired,
    });
    source.ensure(5_000, 5_410);
    await settle();
    expect(onExpired).toHaveBeenCalledExactlyOnceWith(5_205);
    expect(source.failure()).toBeUndefined();
  });

  it('says so when a new comparison is not to be had', async () => {
    const diffRows = vi.fn().mockRejectedValue({ details: { reason: 'diffSessionExpired' } });
    const source = createRowSource({ diffRows, closeDiff: vi.fn() }, windowed, () => {}, {
      onExpired: () => false,
    });
    source.ensure(5_000, 5_010);
    await settle();
    expect(source.failure()).toBeDefined();
  });
});
