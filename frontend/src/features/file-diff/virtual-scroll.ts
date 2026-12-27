/**
 * Scroll arithmetic for fixed-height rows. Browsers cap the height of an element (a few million
 * pixels in WebKit), so a list taller than {@link MAX_SPACER_HEIGHT} gets a shorter scrollbar
 * track and its scroll position is scaled onto the real, "logical" position.
 */
export const MAX_SPACER_HEIGHT = 8_000_000;

export interface ScrollGeometry {
  /** Height of the scrollable element inside the viewport. */
  readonly spacerHeight: number;
  /** Highest logical position. */
  readonly maxLogical: number;
  /** Whether the scrollbar position differs from the logical one. */
  readonly scaled: boolean;
  toLogical(physical: number): number;
  toPhysical(logical: number): number;
}

export function scrollGeometry(totalHeight: number, viewportHeight: number): ScrollGeometry {
  const spacerHeight = Math.min(totalHeight, MAX_SPACER_HEIGHT);
  const maxLogical = Math.max(0, totalHeight - viewportHeight);
  const maxPhysical = Math.max(0, spacerHeight - viewportHeight);
  const scaled = spacerHeight < totalHeight;
  const ratio = scaled && maxPhysical > 0 ? maxLogical / maxPhysical : 1;
  return {
    spacerHeight,
    maxLogical,
    scaled,
    toLogical: (physical) => Math.min(maxLogical, Math.max(0, physical * ratio)),
    toPhysical: (logical) => logical / ratio,
  };
}

/** A run of changed rows, for the overview ruler. */
export interface ChangeBlock {
  readonly start: number;
  readonly length: number;
}

/** Positions of the ruler marks as fractions of the whole list, merged into at most `buckets`. */
export function rulerMarks(
  blocks: readonly ChangeBlock[],
  rowCount: number,
  buckets = 400,
): readonly { readonly top: number; readonly height: number; readonly row: number }[] {
  if (rowCount <= 0) return [];
  const marks: { first: number; last: number; row: number }[] = [];
  for (const block of blocks) {
    const first = Math.min(buckets - 1, Math.floor((block.start / rowCount) * buckets));
    const last = Math.min(
      buckets - 1,
      Math.floor(((block.start + Math.max(1, block.length) - 1) / rowCount) * buckets),
    );
    const previous = marks[marks.length - 1];
    if (previous !== undefined && first <= previous.last + 1) {
      previous.last = Math.max(previous.last, last);
    } else {
      marks.push({ first, last, row: block.start });
    }
  }
  return marks.map((mark) => ({
    top: mark.first / buckets,
    height: (mark.last - mark.first + 1) / buckets,
    row: mark.row,
  }));
}
