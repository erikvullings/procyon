import type { PdfPageEdit } from '../../models';

/** The pages of a PDF as they will be saved, and what is selected (task 0537). Pages are known by
 * their number in the source, which stays when they move. */
export interface PageEdits {
  readonly pages: readonly PdfPageEdit[];
  readonly selected: ReadonlySet<number>;
  /** Index of the page the keyboard is on. */
  readonly cursor: number;
  /** Index where a range selection starts. */
  readonly anchor: number;
}

export function initialEdits(pageCount: number): PageEdits {
  return {
    pages: Array.from({ length: pageCount }, (_, index) => ({ page: index + 1, rotate: 0 })),
    selected: new Set(pageCount > 0 ? [1] : []),
    cursor: 0,
    anchor: 0,
  };
}

const clamp = (value: number, last: number): number => Math.max(0, Math.min(value, last));

function between(pages: readonly PdfPageEdit[], from: number, to: number): Set<number> {
  return new Set(
    pages.slice(Math.min(from, to), Math.max(from, to) + 1).map((entry) => entry.page),
  );
}

export function clickPage(
  edits: PageEdits,
  index: number,
  { toggle = false, range = false }: { toggle?: boolean; range?: boolean } = {},
): PageEdits {
  const entry = edits.pages[index];
  if (entry === undefined) return edits;
  if (range) {
    return { ...edits, cursor: index, selected: between(edits.pages, edits.anchor, index) };
  }
  const selected = new Set(toggle ? edits.selected : []);
  if (toggle && selected.has(entry.page)) selected.delete(entry.page);
  else selected.add(entry.page);
  return { ...edits, cursor: index, anchor: index, selected };
}

export function moveCursor(edits: PageEdits, delta: number, extend: boolean): PageEdits {
  const index = clamp(edits.cursor + delta, edits.pages.length - 1);
  return clickPage(edits, index, { range: extend });
}

export function toggleAtCursor(edits: PageEdits): PageEdits {
  return clickPage(edits, edits.cursor, { toggle: true });
}

export function selectAll(edits: PageEdits): PageEdits {
  return { ...edits, selected: new Set(edits.pages.map((entry) => entry.page)) };
}

/** What an action applies to: the selection, or the page under the cursor when nothing is. */
function targets(edits: PageEdits): ReadonlySet<number> {
  if (edits.selected.size > 0) return edits.selected;
  const entry = edits.pages[edits.cursor];
  return new Set(entry === undefined ? [] : [entry.page]);
}

/** `pages` with the cursor kept on the page it was on. */
function reordered(edits: PageEdits, pages: readonly PdfPageEdit[]): PageEdits {
  const current = edits.pages[edits.cursor]?.page;
  const cursor = Math.max(
    0,
    pages.findIndex((entry) => entry.page === current),
  );
  return { ...edits, pages, cursor, anchor: cursor };
}

/** Moves every selected page one place; pages already against the end stay. */
export function moveSelection(edits: PageEdits, delta: -1 | 1): PageEdits {
  const moving = targets(edits);
  const pages = [...edits.pages];
  for (let step = 0; step < pages.length; step += 1) {
    const index = delta < 0 ? step : pages.length - 1 - step;
    const entry = pages[index];
    const other = pages[index + delta];
    if (entry === undefined || other === undefined) continue;
    if (moving.has(entry.page) && !moving.has(other.page)) {
      pages[index] = other;
      pages[index + delta] = entry;
    }
  }
  return reordered(edits, pages);
}

/** Gathers the selected pages, in their order, before the page now at `target`. */
export function moveSelectionTo(edits: PageEdits, target: number): PageEdits {
  const moving = targets(edits);
  const stays = (entry: PdfPageEdit): boolean => !moving.has(entry.page);
  return reordered(edits, [
    ...edits.pages.slice(0, target).filter(stays),
    ...edits.pages.filter((entry) => !stays(entry)),
    ...edits.pages.slice(target).filter(stays),
  ]);
}

export function rotateSelection(edits: PageEdits, degrees: 90 | 270): PageEdits {
  const turning = targets(edits);
  return {
    ...edits,
    pages: edits.pages.map((entry) =>
      turning.has(entry.page) ? { ...entry, rotate: (entry.rotate + degrees) % 360 } : entry,
    ),
  };
}

/** Removes the selected pages; a PDF keeps at least one, so selecting all removes nothing. */
export function deleteSelection(edits: PageEdits): PageEdits {
  const dropped = targets(edits);
  const pages = edits.pages.filter((entry) => !dropped.has(entry.page));
  if (pages.length === 0 || pages.length === edits.pages.length) return edits;
  const first = edits.pages.findIndex((entry) => dropped.has(entry.page));
  const cursor = clamp(first, pages.length - 1);
  const at = pages[cursor];
  return {
    pages,
    cursor,
    anchor: cursor,
    selected: new Set(at === undefined ? [] : [at.page]),
  };
}

export function arrangementOf(edits: PageEdits): PdfPageEdit[] {
  return edits.pages.map(({ page, rotate }) => ({ page, rotate }));
}

export function isChanged(edits: PageEdits, pageCount: number): boolean {
  return (
    edits.pages.length !== pageCount ||
    edits.pages.some((entry, index) => entry.page !== index + 1 || entry.rotate !== 0)
  );
}

/** The rows to draw (`last` is exclusive): those in view and `spare` on each side. */
export function visibleRange(
  scrollTop: number,
  height: number,
  rowHeight: number,
  count: number,
  spare: number,
): { readonly first: number; readonly last: number } {
  const first = Math.max(0, Math.floor(scrollTop / rowHeight) - spare);
  const last = Math.min(count, Math.ceil((scrollTop + height) / rowHeight) + spare);
  return { first: Math.min(first, last), last };
}

/** The position a page dragged to `y`, measured from the top of the list, would be put at. */
export function dropIndex(y: number, scrollTop: number, rowHeight: number, count: number): number {
  return clamp(Math.round((y + scrollTop) / rowHeight), count);
}
