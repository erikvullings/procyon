import { describe, expect, it, vi } from 'vitest';
import { handleCullingKey } from './culling-keys';
import { NO_CULLING_FILTER } from './culling-model';
import { photoEntry } from './culling-test-support';
import type { PaneCulling } from './pane-culling';

const entries = [photoEntry('a.jpg'), photoEntry('b.jpg'), photoEntry('notes.txt')];

function press(
  key: string,
  options: { advance?: boolean; stays?: boolean; selected?: number[]; cursor?: number } = {},
) {
  const culling: PaneCulling = {
    filter: NO_CULLING_FILTER,
    advance: options.advance ?? false,
    cullingFor: () => undefined,
    partnersOf: () => [],
    staysShown: () => options.stays ?? true,
    apply: vi.fn(),
    setFilter: vi.fn(),
    setAdvance: vi.fn(),
    trashRejects: vi.fn(),
    compare: vi.fn(),
  };
  const cursorIndex = options.cursor ?? 0;
  const moveCursor = vi.fn();
  const handled = handleCullingKey(new KeyboardEvent('keydown', { key }), {
    culling,
    entries,
    cursorIndex,
    selectedEntryIds: new Set((options.selected ?? []).map((index) => entries[index]?.id ?? '')),
    nextEntry: () => entries[cursorIndex + 1],
    previousEntry: () => entries[cursorIndex - 1],
    moveCursor,
  });
  return { handled, culling, moveCursor };
}

describe('culling keys in a pane', () => {
  it('rates the cursor photo and stays put', () => {
    const { handled, culling, moveCursor } = press('3');
    expect(handled).toBe(true);
    expect(culling.apply).toHaveBeenCalledWith([entries[0]], { kind: 'rating', rating: 3 });
    expect(moveCursor).not.toHaveBeenCalled();
  });

  it('moves on when asked to, or when the filter drops the photo', () => {
    expect(press('p', { advance: true }).moveCursor).toHaveBeenCalledWith(entries[1]);
    expect(press('x', { stays: false }).moveCursor).toHaveBeenCalledWith(entries[1]);
  });

  it('acts on the whole selection when the cursor is in it', () => {
    const { culling } = press('6', { selected: [0, 1] });
    expect(culling.apply).toHaveBeenCalledWith([entries[0], entries[1]], {
      kind: 'label',
      label: 'red',
    });
  });

  it('compares two to four selected photos', () => {
    expect(press('c', { selected: [0, 1] }).culling.compare).toHaveBeenCalled();
    expect(press('c', { selected: [0] }).handled).toBe(false);
  });

  it('leaves other files and keys alone', () => {
    expect(press('1', { cursor: 2 }).handled).toBe(false);
    expect(press('a').handled).toBe(false);
  });
});
