import { describe, expect, it, vi } from 'vitest';
import type { EntrySummary } from '../../models';
import { galleryPosition, galleryWindow, isGalleryEntry, swipeDelta } from './gallery';
import { createImagePreloader } from './image-preloader';

function entry(name: string, kind: EntrySummary['kind'] = 'file'): EntrySummary {
  const uri = `file:///pics/${name}`;
  const dot = name.lastIndexOf('.');
  return {
    id: uri as EntrySummary['id'],
    location: { providerId: 'local', uri },
    name,
    kind,
    hidden: false,
    readOnly: false,
    ...(dot > 0 ? { extension: name.slice(dot + 1) } : {}),
    metadataRevision: 1,
  };
}

const listing = [
  entry('notes.txt'),
  entry('b.jpg'),
  entry('sub', 'directory'),
  entry('a.png'),
  entry('clip.mp4'),
  entry('report.pdf'),
  entry('c.webp'),
  entry('song.mp3'),
];

describe('gallery', () => {
  it('only flips through images and video, not audio', () => {
    expect(listing.filter(isGalleryEntry).map((e) => e.name)).toEqual([
      'b.jpg',
      'a.png',
      'clip.mp4',
      'c.webp',
    ]);
  });

  it('follows the displayed order, not the name order', () => {
    const position = galleryPosition(listing, listing[3]?.location ?? { providerId: '', uri: '' });
    expect(position).toMatchObject({ index: 1, count: 4 });
    expect(position?.previous?.name).toBe('b.jpg');
    expect(position?.next?.name).toBe('clip.mp4');
  });

  it('has no neighbour past either end and no position for foreign items', () => {
    const first = galleryPosition(listing, listing[1]?.location ?? { providerId: '', uri: '' });
    expect(first?.previous).toBeUndefined();
    const last = galleryPosition(listing, listing[6]?.location ?? { providerId: '', uri: '' });
    expect(last?.next).toBeUndefined();
    expect(
      galleryPosition(listing, { providerId: 'local', uri: 'file:///other.jpg' }),
    ).toBeUndefined();
  });
});

describe('swipeDelta', () => {
  it('maps a long horizontal drag to a step: left swipe is next, right is previous', () => {
    expect(swipeDelta(-80, 5)).toBe(1);
    expect(swipeDelta(80, -5)).toBe(-1);
  });

  it('ignores short drags and mostly vertical ones', () => {
    expect(swipeDelta(20, 0)).toBeUndefined();
    expect(swipeDelta(60, 90)).toBeUndefined();
  });
});

describe('gallery scope from a multi-selection', () => {
  const at = (i: number) => listing[i]?.location ?? { providerId: '', uri: '' };

  it('pages only through the selected media, in pane order', () => {
    const selected = new Set([listing[1]?.id, listing[4]?.id, listing[6]?.id]);
    const position = galleryPosition(listing, at(4), selected);
    expect(position).toMatchObject({ index: 1, count: 3 });
    expect(position?.previous?.name).toBe('b.jpg');
    expect(position?.next?.name).toBe('c.webp');
  });

  it('ignores a selection of one or one that does not include the viewed item', () => {
    expect(galleryPosition(listing, at(4), new Set([listing[4]?.id]))?.count).toBe(4);
    expect(galleryPosition(listing, at(4), new Set([listing[1]?.id, listing[3]?.id]))?.count).toBe(
      4,
    );
  });

  it('exposes the scoped entries for a thumbnail strip window', () => {
    const position = galleryPosition(listing, at(3));
    expect(position?.entries.map((e) => e.name)).toEqual(['b.jpg', 'a.png', 'clip.mp4', 'c.webp']);
    expect(galleryWindow(position?.entries ?? [], 1, 1).map((e) => e.name)).toEqual([
      'b.jpg',
      'a.png',
      'clip.mp4',
    ]);
    expect(galleryWindow(position?.entries ?? [], 0, 1)).toHaveLength(2);
  });
});

describe('createImagePreloader', () => {
  const imageA = entry('a.png');
  const imageB = entry('b.png');
  const imageC = entry('c.png');

  it('hands a preloaded image to the viewer once, without a second read', async () => {
    const read = vi.fn(async (e: EntrySummary) => `data:${e.name}`);
    const preloader = createImagePreloader(read, 2);
    preloader.preload(imageA);
    preloader.preload(imageA);
    expect(read).toHaveBeenCalledTimes(1);
    await expect(preloader.take(imageA)).resolves.toBe('data:a.png');
    expect(preloader.take(imageA)).toBeUndefined();
  });

  it('aborts a taken read when the viewer that took it is aborted', () => {
    let readSignal: AbortSignal | undefined;
    const preloader = createImagePreloader((_e, signal) => {
      readSignal = signal;
      return new Promise<string>(() => undefined);
    }, 2);
    preloader.preload(imageA);
    const viewer = new AbortController();
    preloader.take(imageA, viewer.signal);
    expect(readSignal?.aborted).toBe(false);
    viewer.abort();
    expect(readSignal?.aborted).toBe(true);
  });

  it('only preloads images and evicts the oldest past capacity, aborting its read', () => {
    const signals: AbortSignal[] = [];
    const read = vi.fn((_e: EntrySummary, signal: AbortSignal) => {
      signals.push(signal);
      return new Promise<string>(() => undefined);
    });
    const preloader = createImagePreloader(read, 2);
    preloader.preload(entry('clip.mp4'));
    expect(read).not.toHaveBeenCalled();
    preloader.preload(imageA);
    preloader.preload(imageB);
    preloader.preload(imageC);
    expect(signals[0]?.aborted).toBe(true);
    expect(preloader.take(imageA)).toBeUndefined();
    expect(preloader.take(imageC)).toBeDefined();
  });

  it('drops failed reads so the viewer falls back to loading itself', async () => {
    const preloader = createImagePreloader(async () => {
      throw new Error('boom');
    }, 2);
    preloader.preload(imageA);
    await Promise.resolve();
    await Promise.resolve();
    expect(preloader.take(imageA)).toBeUndefined();
  });
});
