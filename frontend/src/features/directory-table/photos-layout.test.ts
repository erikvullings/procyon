import { describe, expect, it } from 'vitest';
import type { EntrySummary } from '../../models';
import {
  aspectRatioOf,
  clampRowHeight,
  DEFAULT_ASPECT_RATIO,
  DEFAULT_ROW_HEIGHT,
  isPhotoEntry,
  justifyRows,
  MAX_ROW_HEIGHT,
  MIN_ROW_HEIGHT,
  type PhotosRowCell,
  photosDisplayOrder,
  photosRowMove,
  scrollTopToReveal,
  visibleRows,
} from './photos-layout';

function entry(name: string, extension: string, kind: EntrySummary['kind'] = 'file'): EntrySummary {
  return {
    id: name,
    location: { providerId: 'file', uri: `file:///tmp/${name}` },
    name,
    kind,
    size: 1,
    hidden: false,
    readOnly: false,
    extension,
    metadataRevision: 1,
  };
}

describe('isPhotoEntry', () => {
  it('accepts images and videos regardless of case', () => {
    expect(isPhotoEntry(entry('a.JPG', 'JPG'))).toBe(true);
    expect(isPhotoEntry(entry('b.mp4', 'mp4'))).toBe(true);
    expect(isPhotoEntry(entry('c.heic', 'heic'))).toBe(true);
  });

  it('rejects documents, audio, folders and files without an extension', () => {
    expect(isPhotoEntry(entry('a.txt', 'txt'))).toBe(false);
    expect(isPhotoEntry(entry('a.mp3', 'mp3'))).toBe(false);
    expect(isPhotoEntry(entry('folder', 'jpg', 'directory'))).toBe(false);
    const { extension: _removed, ...withoutExtension } = entry('noext', 'png');
    expect(isPhotoEntry(withoutExtension)).toBe(false);
  });
});

describe('photosDisplayOrder', () => {
  const entries = [
    { ...entry('..', 'jpg'), id: 'fm:parent:/tmp' },
    entry('a.jpg', 'jpg'),
    entry('notes.txt', 'txt'),
    entry('b.mp4', 'mp4'),
    entry('dir', '', 'directory'),
  ];

  it('lists only the pictures and videos, in entry order', () => {
    expect(photosDisplayOrder(entries, false)).toEqual([1, 3]);
  });

  it('adds the other files, but never the parent row, when they are shown', () => {
    expect(photosDisplayOrder(entries, true)).toEqual([1, 2, 3, 4]);
  });
});

describe('aspectRatioOf and clampRowHeight', () => {
  it('uses the picture size when known and a default otherwise', () => {
    expect(aspectRatioOf(400, 200)).toBe(2);
    expect(aspectRatioOf(undefined, 200)).toBe(DEFAULT_ASPECT_RATIO);
    expect(aspectRatioOf(null, null)).toBe(DEFAULT_ASPECT_RATIO);
    expect(aspectRatioOf(0, 100)).toBe(DEFAULT_ASPECT_RATIO);
  });

  it('clamps extreme shapes', () => {
    expect(aspectRatioOf(10_000, 10)).toBe(5);
    expect(aspectRatioOf(10, 10_000)).toBe(0.25);
  });

  it('keeps row heights inside the supported range', () => {
    expect(clampRowHeight(10)).toBe(MIN_ROW_HEIGHT);
    expect(clampRowHeight(10_000)).toBe(MAX_ROW_HEIGHT);
    expect(clampRowHeight(Number.NaN)).toBe(DEFAULT_ROW_HEIGHT);
    expect(clampRowHeight(212.4)).toBe(212);
  });
});

describe('justifyRows', () => {
  const options = { width: 1000, targetHeight: 200, gap: 4 };

  it('returns an empty layout for no pictures or no width', () => {
    expect(justifyRows([], options)).toEqual({ rows: [], totalHeight: 0, rowOfItem: [] });
    expect(justifyRows([1, 1], { ...options, width: 0 }).rows).toEqual([]);
  });

  it('makes every full row span the width exactly', () => {
    const aspects = Array.from({ length: 40 }, (_, index) => 0.7 + (index % 7) * 0.3);
    const { rows } = justifyRows(aspects, options);
    expect(rows.length).toBeGreaterThan(3);
    for (const row of rows.slice(0, -1)) {
      const last = row.items.at(-1);
      expect((last?.left ?? 0) + (last?.width ?? 0)).toBeCloseTo(1000, 6);
    }
  });

  it('keeps each picture at its own aspect ratio', () => {
    const aspects = [1.5, 0.75, 2, 1, 1.33, 0.6, 1.8, 1.2];
    const { rows } = justifyRows(aspects, options);
    for (const row of rows) {
      for (const item of row.items) {
        expect(item.width / row.height).toBeCloseTo(aspects[item.index] ?? 0, 6);
      }
    }
  });

  it('keeps full rows near the target height', () => {
    const aspects = Array.from({ length: 60 }, () => 1.5);
    const { rows } = justifyRows(aspects, options);
    for (const row of rows.slice(0, -1)) {
      expect(row.height).toBeGreaterThan(200 * 0.7);
      expect(row.height).toBeLessThan(200 * 1.3);
    }
  });

  it('places every picture once, in order, and stacks rows with the gap', () => {
    const aspects = Array.from({ length: 25 }, (_, index) => 0.8 + (index % 4) * 0.4);
    const layout = justifyRows(aspects, options);
    expect(layout.rows.flatMap((row) => row.items.map((item) => item.index))).toEqual(
      aspects.map((_, index) => index),
    );
    layout.rows.forEach((row, rowIndex) => {
      const previous = layout.rows[rowIndex - 1];
      if (previous !== undefined)
        expect(row.top).toBeCloseTo(previous.top + previous.height + 4, 6);
      for (const item of row.items) expect(layout.rowOfItem[item.index]).toBe(rowIndex);
    });
    const last = layout.rows.at(-1);
    expect(layout.totalHeight).toBeCloseTo((last?.top ?? 0) + (last?.height ?? 0), 6);
  });

  it('does not stretch a short last row', () => {
    const { rows } = justifyRows([1.5, 1.5], options);
    expect(rows).toHaveLength(1);
    expect(rows[0]?.height).toBe(200);
    expect(rows[0]?.items.at(-1)?.left).toBeCloseTo(300 + 4, 6);
  });

  it('lets a very wide picture sit alone in a row of lower height', () => {
    const { rows } = justifyRows([5, 1, 1, 1], { width: 600, targetHeight: 200, gap: 0 });
    expect(rows[0]?.items).toHaveLength(1);
    expect(rows[0]?.height).toBeCloseTo(120, 6);
  });

  it('never makes an item wider than the row, even on a lone narrow viewport', () => {
    const { rows } = justifyRows([5], { width: 100, targetHeight: 200, gap: 4 });
    for (const row of rows) {
      for (const item of row.items) expect(item.width).toBeLessThanOrEqual(100);
    }
  });

  it('lays out ten thousand pictures quickly', () => {
    const aspects = Array.from({ length: 10_000 }, (_, index) => 0.6 + (index % 9) * 0.25);
    const started = performance.now();
    const layout = justifyRows(aspects, { width: 1400, targetHeight: 160, gap: 4 });
    expect(performance.now() - started).toBeLessThan(200);
    expect(layout.rows.reduce((count, row) => count + row.items.length, 0)).toBe(10_000);
  });
});

describe('visibleRows', () => {
  const layout = justifyRows(
    Array.from({ length: 200 }, () => 1.5),
    { width: 900, targetHeight: 150, gap: 4 },
  );

  it('windows rows around the viewport with overscan', () => {
    const window = visibleRows(layout, 1_000, 400, 0);
    expect(window.start).toBeGreaterThan(0);
    expect(window.end - window.start).toBeLessThan(layout.rows.length / 4);
    const first = layout.rows[window.start];
    const last = layout.rows[window.end - 1];
    expect((first?.top ?? 0) + (first?.height ?? 0)).toBeGreaterThanOrEqual(1_000);
    expect(last?.top ?? 0).toBeLessThanOrEqual(1_400);
  });

  it('starts at the top and clamps at the end', () => {
    expect(visibleRows(layout, 0, 300, 0).start).toBe(0);
    expect(visibleRows(layout, 1e9, 300, 0)).toEqual({
      start: layout.rows.length,
      end: layout.rows.length,
    });
    expect(visibleRows({ rows: [], totalHeight: 0, rowOfItem: [] }, 0, 300, 100)).toEqual({
      start: 0,
      end: 0,
    });
  });
});

describe('scrollTopToReveal', () => {
  const layout = justifyRows(
    Array.from({ length: 60 }, () => 1.5),
    { width: 900, targetHeight: 150, gap: 4 },
  );

  it('leaves a visible row alone and scrolls to rows above or below', () => {
    const row = layout.rows[5];
    expect(scrollTopToReveal(layout, 5, row?.top ?? 0, 500)).toBeUndefined();
    expect(scrollTopToReveal(layout, 5, (row?.top ?? 0) + 50, 500)).toBe(row?.top);
    expect(scrollTopToReveal(layout, 5, 0, (row?.top ?? 0) / 2)).toBe(
      (row?.top ?? 0) + (row?.height ?? 0) - (row?.top ?? 0) / 2,
    );
    expect(scrollTopToReveal(layout, 999, 0, 500)).toBeUndefined();
  });
});

describe('photosRowMove', () => {
  // Entry indices with the horizontal centre of each picture, three rows of different shapes.
  const rows: PhotosRowCell[][] = [
    [
      { index: 0, center: 50 },
      { index: 1, center: 150 },
      { index: 2, center: 250 },
    ],
    [
      { index: 3, center: 100 },
      { index: 4, center: 300 },
    ],
    [{ index: 5, center: 40 }],
  ];

  it('moves one row up or down to the nearest picture horizontally', () => {
    expect(photosRowMove(rows, 1, { rows: 1 })).toBe(3);
    expect(photosRowMove(rows, 2, { rows: 1 })).toBe(4);
    expect(photosRowMove(rows, 4, { rows: -1 })).toBe(2);
    expect(photosRowMove(rows, 3, { rows: 1 })).toBe(5);
  });

  it('stays put at the first and last row, and for a cursor outside the layout', () => {
    expect(photosRowMove(rows, 0, { rows: -1 })).toBeUndefined();
    expect(photosRowMove(rows, 5, { rows: 1 })).toBeUndefined();
    expect(photosRowMove(rows, 99, { rows: 1 })).toBeUndefined();
  });

  it('pages by several rows and clamps at the ends', () => {
    expect(photosRowMove(rows, 0, { rows: 2 })).toBe(5);
    expect(photosRowMove(rows, 0, { rows: 10 })).toBe(5);
    expect(photosRowMove(rows, 5, { rows: -10 })).toBe(0);
  });
});
