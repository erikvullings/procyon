import { describe, expect, it } from 'vitest';
import {
  arrangementOf,
  clickPage,
  deleteSelection,
  dropIndex,
  initialEdits,
  isChanged,
  moveCursor,
  moveSelection,
  moveSelectionTo,
  type PageEdits,
  rotateSelection,
  selectAll,
  toggleAtCursor,
  visibleRange,
} from './page-edits';

const order = (edits: PageEdits): number[] => edits.pages.map((page) => page.page);
const selected = (edits: PageEdits): number[] => [...edits.selected].sort((a, b) => a - b);

describe('PDF page edits', () => {
  it('starts with every page once, unchanged, and the first under the cursor', () => {
    const edits = initialEdits(3);

    expect(order(edits)).toEqual([1, 2, 3]);
    expect(selected(edits)).toEqual([1]);
    expect(isChanged(edits, 3)).toBe(false);
  });

  it('selects one, toggles and selects ranges as lists do', () => {
    let edits = clickPage(initialEdits(5), 1);
    edits = clickPage(edits, 3, { range: true });
    expect(selected(edits)).toEqual([2, 3, 4]);

    edits = clickPage(edits, 2, { toggle: true });
    expect(selected(edits)).toEqual([2, 4]);

    expect(selected(selectAll(edits))).toEqual([1, 2, 3, 4, 5]);
  });

  it('moves the cursor with the selection, or extends it', () => {
    let edits = moveCursor(initialEdits(4), 1, false);
    expect(selected(edits)).toEqual([2]);
    edits = moveCursor(edits, 1, true);
    expect(selected(edits)).toEqual([2, 3]);
    expect(moveCursor(edits, 99, false).cursor).toBe(3);
    expect(selected(toggleAtCursor(edits))).toEqual([2]);
  });

  it('moves the selected pages one step and stops at the ends', () => {
    let edits = clickPage(initialEdits(4), 2);
    edits = clickPage(edits, 3, { toggle: true });

    expect(order(moveSelection(edits, -1))).toEqual([1, 3, 4, 2]);
    expect(order(moveSelection(edits, 1))).toEqual([1, 2, 3, 4]);
    expect(moveSelection(edits, -1).cursor).toBe(2);
  });

  it('gathers the selected pages at a drop position', () => {
    let edits = clickPage(initialEdits(5), 0);
    edits = clickPage(edits, 3, { toggle: true });

    expect(order(moveSelectionTo(edits, 3))).toEqual([2, 3, 1, 4, 5]);
    expect(order(moveSelectionTo(edits, 5))).toEqual([2, 3, 5, 1, 4]);
  });

  it('turns the selected pages and returns to none after four quarter turns', () => {
    const once = rotateSelection(initialEdits(2), 90);
    expect(arrangementOf(once)).toEqual([
      { page: 1, rotate: 90 },
      { page: 2, rotate: 0 },
    ]);
    expect(isChanged(once, 2)).toBe(true);
    expect(isChanged(rotateSelection(once, 270), 2)).toBe(false);
  });

  it('deletes the selected pages but never all of them', () => {
    const edits = deleteSelection(clickPage(initialEdits(3), 2));
    expect(order(edits)).toEqual([1, 2]);
    expect(selected(edits)).toEqual([2]);
    expect(isChanged(edits, 3)).toBe(true);

    expect(order(deleteSelection(selectAll(edits)))).toEqual([1, 2]);
  });

  it('keeps only the rows in view, with some to spare', () => {
    expect(visibleRange(0, 400, 100, 1000, 2)).toEqual({ first: 0, last: 6 });
    expect(visibleRange(5_000, 400, 100, 1000, 2)).toEqual({ first: 48, last: 56 });
    expect(visibleRange(0, 400, 100, 3, 2)).toEqual({ first: 0, last: 3 });
  });

  it('drops between the rows nearest to the pointer', () => {
    expect(dropIndex(10, 0, 100, 5)).toBe(0);
    expect(dropIndex(160, 0, 100, 5)).toBe(2);
    expect(dropIndex(10, 300, 100, 5)).toBe(3);
    expect(dropIndex(9_000, 0, 100, 5)).toBe(5);
  });
});
