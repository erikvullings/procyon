import type { EntrySummary, Location } from '../../models';
import { isParentEntry } from '../panes/parent-entry';
import { resolvePreviewKind } from './content-preview';

/** Where the viewed item sits among the pane's media, in the order the pane displays them. */
export interface GalleryPosition {
  /** Zero-based position of the viewed item. */
  readonly index: number;
  readonly count: number;
  /** The media being paged through, in display order (the selection when one is in scope). */
  readonly entries: readonly EntrySummary[];
  readonly previous?: EntrySummary;
  readonly next?: EntrySummary;
}

/** Images and video take part in the lightbox flip-through; audio has no picture to show. */
export function isGalleryEntry(entry: EntrySummary): boolean {
  if (isParentEntry(entry.id)) return false;
  const kind = resolvePreviewKind(entry);
  return kind === 'image' || kind === 'video';
}

/**
 * Locates `current` among the media of `visibleEntries` (already sorted and filtered like the pane)
 * and returns its neighbours. Undefined when the item is not part of that list. When `selectedIds`
 * holds two or more media including `current`, paging is limited to that selection (a lightbox
 * opened from a multi-selection).
 */
export function galleryPosition(
  visibleEntries: readonly EntrySummary[],
  current: Location,
  selectedIds?: ReadonlySet<EntrySummary['id'] | undefined>,
): GalleryPosition | undefined {
  const all = visibleEntries.filter(isGalleryEntry);
  const isCurrent = (entry: EntrySummary) =>
    entry.location.providerId === current.providerId && entry.location.uri === current.uri;
  const picked = selectedIds === undefined ? [] : all.filter((entry) => selectedIds.has(entry.id));
  const media = picked.length >= 2 && picked.some(isCurrent) ? picked : all;
  const index = media.findIndex(isCurrent);
  if (index < 0) return undefined;
  const previous = media[index - 1];
  const next = media[index + 1];
  return {
    index,
    count: media.length,
    entries: media,
    ...(previous === undefined ? {} : { previous }),
    ...(next === undefined ? {} : { next }),
  };
}

/** Minimum horizontal travel (px) for a touch drag to count as a swipe. */
const SWIPE_MIN_DISTANCE = 50;

/**
 * Maps a touch drag to a gallery step: swiping left shows the next item, right the previous.
 * Undefined for short drags and for drags that are mostly vertical (scrolling).
 */
export function swipeDelta(dx: number, dy: number): -1 | 1 | undefined {
  if (Math.abs(dx) < SWIPE_MIN_DISTANCE || Math.abs(dx) < Math.abs(dy) * 1.5) return undefined;
  return dx < 0 ? 1 : -1;
}

/** The entries within `radius` of `index`, for a thumbnail strip around the current item. */
export function galleryWindow(
  entries: readonly EntrySummary[],
  index: number,
  radius: number,
): readonly EntrySummary[] {
  return entries.slice(Math.max(0, index - radius), index + radius + 1);
}
