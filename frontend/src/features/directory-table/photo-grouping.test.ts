import { describe, expect, it } from 'vitest';
import type { EntrySummary } from '../../models';
import {
  bucketEntriesByDate,
  bucketKeyOfDay,
  displayStepOffset,
  layoutPhotoLines,
  occupiedDays,
  timelineOrder,
} from './photo-grouping';

function entry(name: string, modifiedAt: string, createdAt?: string): EntrySummary {
  return {
    id: name,
    location: { providerId: 'file', uri: `file:///tmp/${name}` },
    name,
    kind: 'file',
    size: 1,
    modifiedAt,
    ...(createdAt === undefined ? {} : { createdAt }),
    hidden: false,
    readOnly: false,
    extension: 'png',
    metadataRevision: 1,
  };
}

describe('bucketEntriesByDate', () => {
  it('groups entries sharing a calendar day, newest first', () => {
    const entries = [
      entry('a.png', '2026-08-03T09:00:00.000Z'),
      entry('b.png', '2026-08-04T10:00:00.000Z'),
      entry('c.png', '2026-08-04T18:00:00.000Z'),
    ];
    const buckets = bucketEntriesByDate(entries, 'day', 'modified');
    expect(buckets.map((b) => [b.key, b.indices])).toEqual([
      ['2026-08-04', [1, 2]],
      ['2026-08-03', [0]],
    ]);
  });

  it('is independent of the order the entries arrive in', () => {
    const entries = [
      entry('b.png', '2026-08-04T10:00:00.000Z'),
      entry('a.png', '2026-08-03T09:00:00.000Z'),
      entry('c.png', '2026-08-04T11:00:00.000Z'),
    ];
    const buckets = bucketEntriesByDate(entries, 'day', 'modified');
    expect(buckets.map((b) => [b.key, b.indices])).toEqual([
      ['2026-08-04', [0, 2]],
      ['2026-08-03', [1]],
    ]);
  });

  it('puts a whole month in one bucket whatever the sort', () => {
    const entries = [
      entry('z.png', '2026-08-30T10:00:00.000Z'),
      entry('a.png', '2026-07-02T10:00:00.000Z'),
      entry('m.png', '2026-08-01T10:00:00.000Z'),
    ];
    const buckets = bucketEntriesByDate(entries, 'month', 'modified');
    expect(buckets.map((b) => [b.key, b.indices])).toEqual([
      ['2026-08', [0, 2]],
      ['2026-07', [1]],
    ]);
  });

  it('groups by year', () => {
    const entries = [
      entry('a.png', '2025-12-31T23:00:00.000Z'),
      entry('b.png', '2026-01-01T00:30:00.000Z'),
    ];
    expect(bucketEntriesByDate(entries, 'year', 'modified').map((b) => b.key)).toEqual([
      '2026',
      '2025',
    ]);
  });

  it('keys a week by its Monday, so a week spanning two months stays whole', () => {
    // 2026-08-03 is a Monday; Sunday 2026-08-09 is the same week, 2026-08-10 the next.
    const entries = [
      entry('mon.png', '2026-08-03T10:00:00.000Z'),
      entry('sun.png', '2026-08-09T22:00:00.000Z'),
      entry('next.png', '2026-08-10T01:00:00.000Z'),
      entry('prev.png', '2026-07-31T10:00:00.000Z'),
    ];
    const buckets = bucketEntriesByDate(entries, 'week', 'modified');
    expect(buckets.map((b) => [b.key, b.indices])).toEqual([
      ['2026-W08-10', [2]],
      ['2026-W08-03', [0, 1]],
      ['2026-W07-27', [3]],
    ]);
  });

  it('can place entries by their creation date instead', () => {
    const entries = [
      entry('a.png', '2026-08-04T10:00:00.000Z', '2025-01-15T10:00:00.000Z'),
      entry('b.png', '2026-08-04T10:00:00.000Z'),
    ];
    const buckets = bucketEntriesByDate(entries, 'year', 'created');
    // The entry with no creation date lands in "unknown", which sorts last.
    expect(buckets.map((b) => [b.key, b.indices])).toEqual([
      ['2025', [0]],
      ['unknown', [1]],
    ]);
  });

  it('buckets missing or invalid dates under "unknown", last', () => {
    const entries = [
      entry('a.png', ''),
      entry('b.png', '2026-08-04T10:00:00.000Z'),
      entry('c.png', 'not-a-date'),
    ];
    const buckets = bucketEntriesByDate(entries, 'day', 'modified');
    expect(buckets.map((b) => [b.key, b.indices])).toEqual([
      ['2026-08-04', [1]],
      ['unknown', [0, 2]],
    ]);
  });

  it('returns an empty array for no entries', () => {
    expect(bucketEntriesByDate([], 'day', 'modified')).toEqual([]);
  });

  it('makes one bucket per occupied period, not per calendar unit', () => {
    const entries = [
      entry('a.png', '2020-01-01T10:00:00.000Z'),
      entry('b.png', '2026-08-04T10:00:00.000Z'),
    ];
    expect(bucketEntriesByDate(entries, 'day', 'modified')).toHaveLength(2);
  });
});

describe('layoutPhotoLines', () => {
  it('emits one header per bucket and wraps tiles into rows of columnsPerRow', () => {
    const entries = [
      entry('a.png', '2026-08-04T10:00:00.000Z'),
      entry('b.png', '2026-08-04T18:00:00.000Z'),
      entry('c.png', '2026-08-04T12:00:00.000Z'),
      entry('d.png', '2026-08-03T09:00:00.000Z'),
    ];
    expect(layoutPhotoLines(entries, 2)).toEqual([
      { kind: 'header', key: '2026-08-04', label: expect.any(String) },
      { kind: 'row', indices: [0, 1] },
      { kind: 'row', indices: [2] },
      { kind: 'header', key: '2026-08-03', label: expect.any(String) },
      { kind: 'row', indices: [3] },
    ]);
  });

  it('keeps the entries of a bucket together when the pane order interleaves them', () => {
    const entries = [
      entry('a.png', '2026-08-04T10:00:00.000Z'),
      entry('b.png', '2026-08-03T09:00:00.000Z'),
      entry('c.png', '2026-08-04T11:00:00.000Z'),
    ];
    expect(layoutPhotoLines(entries, 4)).toEqual([
      { kind: 'header', key: '2026-08-04', label: expect.any(String) },
      { kind: 'row', indices: [0, 2] },
      { kind: 'header', key: '2026-08-03', label: expect.any(String) },
      { kind: 'row', indices: [1] },
    ]);
  });

  it('follows the chosen granularity', () => {
    const entries = [
      entry('a.png', '2026-08-04T10:00:00.000Z'),
      entry('b.png', '2026-08-20T09:00:00.000Z'),
    ];
    const lines = layoutPhotoLines(entries, 4, 'month', 'modified');
    expect(lines).toEqual([
      { kind: 'header', key: '2026-08', label: expect.any(String) },
      { kind: 'row', indices: [0, 1] },
    ]);
  });

  it('handles a single column', () => {
    const entries = [entry('a.png', '2026-08-04T10:00:00.000Z')];
    expect(layoutPhotoLines(entries, 1)).toEqual([
      { kind: 'header', key: '2026-08-04', label: expect.any(String) },
      { kind: 'row', indices: [0] },
    ]);
  });

  it('renders the parent-directory row ungrouped, ahead of every header', () => {
    const parent = { ...entry('..', ''), id: 'fm:parent:up' };
    const lines = layoutPhotoLines([parent, entry('a.png', '2026-08-04T10:00:00.000Z')], 4);
    expect(lines).toEqual([
      { kind: 'row', indices: [0] },
      { kind: 'header', key: '2026-08-04', label: expect.any(String) },
      { kind: 'row', indices: [1] },
    ]);
  });

  it('returns an empty array for no entries', () => {
    expect(layoutPhotoLines([], 4)).toEqual([]);
  });
});

describe('the taken axis (task 0313)', () => {
  const taken: Record<string, string> = {
    'a.png': '2026-07-01T23:30:00',
    'b.png': '2026-07-02T00:10:00',
  };
  const lookup = (e: EntrySummary) => taken[e.name];

  it('places entries by capture time, read as the camera clock', () => {
    const entries = [
      entry('a.png', '2026-08-10T09:00:00.000Z'),
      entry('b.png', '2026-08-10T09:00:00.000Z'),
    ];
    const buckets = bucketEntriesByDate(entries, 'day', 'taken', lookup);
    expect(buckets.map((b) => [b.key, b.indices])).toEqual([
      ['2026-07-02', [1]],
      ['2026-07-01', [0]],
    ]);
  });

  it('falls back to the modification time without a capture time', () => {
    const entries = [entry('c.png', '2026-08-10T09:00:00.000Z')];
    expect(bucketEntriesByDate(entries, 'day', 'taken', lookup).map((b) => b.key)).toEqual([
      '2026-08-10',
    ]);
    expect(bucketEntriesByDate(entries, 'day', 'taken').map((b) => b.key)).toEqual(['2026-08-10']);
  });
});

describe('display order and calendar helpers (task 0313)', () => {
  // Name order puts the days out of sequence: a=Aug 3, b=Aug 5, c=Aug 3, d=Aug 5.
  const entries = [
    entry('a.png', '2026-08-03T09:00:00.000Z'),
    entry('b.png', '2026-08-05T09:00:00.000Z'),
    entry('c.png', '2026-08-03T10:00:00.000Z'),
    entry('d.png', '2026-08-05T10:00:00.000Z'),
  ];

  it('lists positions bucket by bucket, newest bucket first', () => {
    expect(timelineOrder(entries, 'day', 'modified')).toEqual([1, 3, 0, 2]);
  });

  it('keeps parent-directory rows first', () => {
    const withParent = [{ ...entry('..', '2026-01-01T00:00:00Z'), id: 'fm:parent:x' }, ...entries];
    expect(timelineOrder(withParent, 'day', 'modified')).toEqual([0, 2, 4, 1, 3]);
  });

  it('turns display steps into pane-order offsets', () => {
    const order = timelineOrder(entries, 'day', 'modified'); // [1, 3, 0, 2]
    expect(displayStepOffset(order, 1, { steps: 1 })).toBe(2); // b -> d
    expect(displayStepOffset(order, 3, { steps: 1 })).toBe(-3); // d -> a
    expect(displayStepOffset(order, 2, { steps: 1 })).toBe(0); // already last
    expect(displayStepOffset(order, 0, { steps: -10 })).toBe(1); // clamps to b
    expect(displayStepOffset(order, 2, { edge: 'first' })).toBe(-1);
    expect(displayStepOffset(order, 9, { steps: 1 })).toBeUndefined();
  });

  it('lists occupied days and maps a day to its bucket key', () => {
    expect([...occupiedDays(entries, 'modified')].sort()).toEqual(['2026-08-03', '2026-08-05']);
    expect(bucketKeyOfDay('2026-08-05', 'day')).toBe('2026-08-05');
    expect(bucketKeyOfDay('2026-08-05', 'month')).toBe('2026-08');
    expect(bucketKeyOfDay('2026-08-05', 'year')).toBe('2026');
    expect(bucketKeyOfDay('2026-08-05', 'week')).toBe(
      bucketEntriesByDate([entries[1] as EntrySummary], 'week', 'modified')[0]?.key,
    );
  });
});
