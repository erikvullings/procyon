import { describe, expect, it } from 'vitest';
import type { EntrySummary, PhotoCulling } from '../../models';
import {
  applyCulling,
  changeFor,
  cullingCommandForKey,
  groupRawJpegPairs,
  matchesFilter,
  NO_CULLING_FILTER,
} from './culling-model';
import { photoEntry } from './culling-test-support';

const culling = (values: Partial<PhotoCulling> = {}): PhotoCulling => ({
  location: photoEntry('a.jpg').location,
  rating: 0,
  flag: 'none',
  label: 'none',
  ...values,
});
const names = (entries: readonly EntrySummary[]) => entries.map((entry) => entry.name);

describe('culling keys', () => {
  it('maps digits and letters to commands', () => {
    expect(cullingCommandForKey('3')).toEqual({ kind: 'rating', rating: 3 });
    expect(cullingCommandForKey('X')).toEqual({ kind: 'flag', flag: 'reject' });
    expect(cullingCommandForKey('u')).toEqual({ kind: 'flag', flag: 'none' });
    expect(cullingCommandForKey('9')).toEqual({ kind: 'label', label: 'blue' });
    expect(cullingCommandForKey('a')).toBeUndefined();
  });

  it('removes a label every photo already has', () => {
    const red = { kind: 'label', label: 'red' } as const;
    expect(changeFor(red, [culling({ label: 'red' })])).toEqual({ label: 'none' });
    expect(changeFor(red, [culling({ label: 'red' }), culling()])).toEqual({ label: 'red' });
  });

  it('keeps rating and rejection consistent', () => {
    expect(applyCulling(culling({ rating: 4 }), { flag: 'reject' })).toMatchObject({
      rating: 0,
      flag: 'reject',
    });
    expect(applyCulling(culling({ flag: 'reject' }), { rating: 2 })).toMatchObject({
      rating: 2,
      flag: 'none',
    });
  });
});

describe('RAW+JPEG pairs', () => {
  it('hides the RAW behind the JPEG of the same name in the same folder', () => {
    const entries = [
      photoEntry('IMG_1.CR3'),
      photoEntry('img_1.jpg'),
      photoEntry('IMG_1.heic'),
      photoEntry('IMG_2.nef'),
      photoEntry('IMG_3.arw', 'other'),
      photoEntry('IMG_3.jpg'),
    ];
    const grouping = groupRawJpegPairs(entries);
    expect(names(grouping.entries)).toEqual([
      'img_1.jpg',
      'IMG_1.heic',
      'IMG_2.nef',
      'IMG_3.arw',
      'IMG_3.jpg',
    ]);
    expect(names(grouping.partners.get(photoEntry('img_1.jpg').location.uri) ?? [])).toEqual([
      'IMG_1.CR3',
    ]);
  });
});

describe('culling filter', () => {
  it('needs every part to match and excludes unknown values', () => {
    const filter = { minRating: 3, flag: 'picks', label: 'green' } as const;
    expect(matchesFilter(culling({ rating: 4, flag: 'pick', label: 'green' }), filter)).toBe(true);
    expect(matchesFilter(culling({ rating: 2, flag: 'pick', label: 'green' }), filter)).toBe(false);
    expect(matchesFilter(culling({ rating: 4, label: 'green' }), filter)).toBe(false);
    expect(matchesFilter(undefined, filter)).toBe(false);
    expect(matchesFilter(undefined, NO_CULLING_FILTER)).toBe(true);
  });
});
