import type { EntrySummary } from '../../models';
import { isParentEntry } from '../panes/parent-entry';

/** Pictures the Photos view lays out (task 0450). Video is included; audio and documents are not. */
const PHOTO_EXTENSIONS = new Set([
  'jpg',
  'jpeg',
  'png',
  'gif',
  'webp',
  'bmp',
  'tif',
  'tiff',
  'heic',
  'heif',
  'avif',
  'svg',
  'mp4',
  'm4v',
  'mov',
  'webm',
  'mkv',
  'avi',
  // RAW files, so they can be culled; shown as a preview where the backend can render one.
  'dng',
  'cr2',
  'cr3',
  'nef',
  'nrw',
  'arw',
  'sr2',
  'orf',
  'rw2',
  'raf',
  'pef',
  'srw',
]);

/** True for the images and videos the Photos view shows; folders, the parent row and the rest are not. */
export function isPhotoEntry(entry: EntrySummary): boolean {
  return (
    entry.kind === 'file' &&
    !isParentEntry(entry.id) &&
    PHOTO_EXTENSIONS.has((entry.extension ?? '').toLocaleLowerCase())
  );
}

/** Aspect ratio (width over height) assumed until a picture's size is known. */
export const DEFAULT_ASPECT_RATIO = 1.5;
/** Extreme panoramas and tall strips are clamped so one picture cannot swallow a row or the view. */
const MIN_ASPECT_RATIO = 0.25;
const MAX_ASPECT_RATIO = 5;

export const MIN_ROW_HEIGHT = 80;
export const MAX_ROW_HEIGHT = 400;
export const DEFAULT_ROW_HEIGHT = 180;
export const ROW_HEIGHT_STEP = 10;

/** What a tab in the Photos view remembers; a tab without an entry is not in the Photos view. */
export interface PhotosViewState {
  /** Target height of a row of pictures, in pixels. */
  readonly rowHeight: number;
  /** Whether files that are not pictures or videos are shown (at row height) instead of hidden. */
  readonly showOthers: boolean;
}

export const DEFAULT_PHOTOS_VIEW: PhotosViewState = {
  rowHeight: DEFAULT_ROW_HEIGHT,
  showOthers: false,
};

/** Keeps a user-chosen or persisted row height inside the supported range. */
export function clampRowHeight(height: number): number {
  if (!Number.isFinite(height)) return DEFAULT_ROW_HEIGHT;
  return Math.min(MAX_ROW_HEIGHT, Math.max(MIN_ROW_HEIGHT, Math.round(height)));
}

/** Width over height of a picture, or the default while either side is unknown. */
export function aspectRatioOf(
  width: number | null | undefined,
  height: number | null | undefined,
): number {
  if (width === undefined || width === null || height === undefined || height === null) {
    return DEFAULT_ASPECT_RATIO;
  }
  if (!(width > 0) || !(height > 0)) return DEFAULT_ASPECT_RATIO;
  return Math.min(MAX_ASPECT_RATIO, Math.max(MIN_ASPECT_RATIO, width / height));
}

export interface JustifiedItem {
  /** Position of the picture in the input list. */
  readonly index: number;
  readonly left: number;
  readonly width: number;
}

export interface JustifiedRow {
  readonly top: number;
  readonly height: number;
  readonly items: readonly JustifiedItem[];
}

export interface JustifiedLayout {
  readonly rows: readonly JustifiedRow[];
  readonly totalHeight: number;
  /** Row holding each input position, for scrolling the cursor into view. */
  readonly rowOfItem: readonly number[];
}

export interface JustifyOptions {
  /** Width available to one row, in pixels. */
  readonly width: number;
  readonly targetHeight: number;
  /** Space between pictures and between rows. */
  readonly gap: number;
}

/**
 * Packs pictures into rows that fill `width` exactly: each row is as tall as makes its pictures,
 * at their own aspect ratios, span the full width, and is cut where the height lands closest to
 * `targetHeight`. The last row keeps the target height and stays left-aligned instead of being
 * stretched across a few leftovers.
 */
export function justifyRows(
  aspectRatios: readonly number[],
  options: JustifyOptions,
): JustifiedLayout {
  const { width, targetHeight, gap } = options;
  const rows: JustifiedRow[] = [];
  const rowOfItem: number[] = new Array<number>(aspectRatios.length).fill(0);
  if (!(width > 0) || !(targetHeight > 0)) return { rows, totalHeight: 0, rowOfItem };

  const heightFor = (aspectSum: number, count: number): number =>
    (width - gap * (count - 1)) / aspectSum;

  let top = 0;
  let start = 0;
  const closeRow = (end: number, height: number, stretch: boolean): void => {
    const items: JustifiedItem[] = [];
    let left = 0;
    for (let index = start; index < end; index += 1) {
      const ratio = aspectRatios[index] ?? DEFAULT_ASPECT_RATIO;
      const itemWidth = stretch ? ratio * height : Math.min(ratio * height, width);
      items.push({ index, left, width: itemWidth });
      rowOfItem[index] = rows.length;
      left += itemWidth + gap;
    }
    rows.push({ top, height, items });
    top += height + gap;
    start = end;
  };

  let aspectSum = 0;
  for (let index = 0; index < aspectRatios.length; index += 1) {
    const ratio = aspectRatios[index] ?? DEFAULT_ASPECT_RATIO;
    const count = index - start + 1;
    const nextSum = aspectSum + ratio;
    const height = heightFor(nextSum, count);
    if (height > targetHeight) {
      aspectSum = nextSum;
      continue;
    }
    // The row is full: keep this picture or leave it for the next row, whichever lands closer.
    if (count > 1) {
      const without = heightFor(aspectSum, count - 1);
      if (without - targetHeight < targetHeight - height) {
        closeRow(index, without, true);
        aspectSum = 0;
        index -= 1;
        continue;
      }
    }
    closeRow(index + 1, height, true);
    aspectSum = 0;
  }
  if (start < aspectRatios.length) closeRow(aspectRatios.length, targetHeight, false);
  const totalHeight = rows.length === 0 ? 0 : top - gap;
  return { rows, totalHeight, rowOfItem };
}

/**
 * Positions in `entries` that the Photos view shows, in the order it shows them, so the cursor can
 * step through what is on screen: pictures and videos, plus the other files when `showOthers`.
 */
export function photosDisplayOrder(
  entries: readonly EntrySummary[],
  showOthers: boolean,
): number[] {
  const order: number[] = [];
  entries.forEach((entry, index) => {
    if (isParentEntry(entry.id)) return;
    if (showOthers || isPhotoEntry(entry)) order.push(index);
  });
  return order;
}

/** Rows (`start` inclusive, `end` exclusive) intersecting the viewport widened by `overscanPx`. */
export function visibleRows(
  layout: JustifiedLayout,
  scrollTop: number,
  viewportHeight: number,
  overscanPx: number,
): { readonly start: number; readonly end: number } {
  const { rows } = layout;
  if (rows.length === 0) return { start: 0, end: 0 };
  const from = scrollTop - overscanPx;
  const to = scrollTop + viewportHeight + overscanPx;
  let low = 0;
  let high = rows.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    const row = rows[middle];
    if (row !== undefined && row.top + row.height < from) low = middle + 1;
    else high = middle;
  }
  const start = low;
  let end = start;
  while (end < rows.length && (rows[end]?.top ?? Number.POSITIVE_INFINITY) <= to) end += 1;
  return { start, end };
}

/** The scroll position that brings row `rowIndex` fully into view, or `undefined` if it already is. */
export function scrollTopToReveal(
  layout: JustifiedLayout,
  rowIndex: number,
  scrollTop: number,
  viewportHeight: number,
): number | undefined {
  const row = layout.rows[rowIndex];
  if (row === undefined) return undefined;
  if (row.top < scrollTop) return row.top;
  if (row.top + row.height > scrollTop + viewportHeight) {
    return row.top + row.height - viewportHeight;
  }
  return undefined;
}

/** One picture of a laid-out row: its position in the entry list and its horizontal centre. */
export interface PhotosRowCell {
  readonly index: number;
  readonly center: number;
}

/**
 * The entry the cursor lands on after moving `rows` rows (negative: up) from `cursorIndex`, picking
 * the picture whose centre is nearest to the cursor's. Moves past the first or last row clamp to it;
 * `undefined` means the cursor cannot move (already on the edge row, or not in the layout).
 */
export function photosRowMove(
  rows: readonly (readonly PhotosRowCell[])[],
  cursorIndex: number,
  move: { readonly rows: number },
): number | undefined {
  const rowIndex = rows.findIndex((row) => row.some((cell) => cell.index === cursorIndex));
  const current = rows[rowIndex]?.find((cell) => cell.index === cursorIndex);
  if (rowIndex < 0 || current === undefined) return undefined;
  const targetRow = Math.min(rows.length - 1, Math.max(0, rowIndex + move.rows));
  if (targetRow === rowIndex) return undefined;
  let best: PhotosRowCell | undefined;
  for (const cell of rows[targetRow] ?? []) {
    if (
      best === undefined ||
      Math.abs(cell.center - current.center) < Math.abs(best.center - current.center)
    ) {
      best = cell;
    }
  }
  return best?.index;
}

/** Where the Photos view put its pictures, shared with the pane so arrow keys can follow the rows. */
export interface PhotosRowsRef {
  rows: readonly (readonly PhotosRowCell[])[];
  /** Rows that fit the viewport, for Page Up/Down. */
  pageRows: number;
}
