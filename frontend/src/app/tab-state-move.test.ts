import { describe, expect, it, vi } from 'vitest';

import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import { createInitialAppState, setQuickFilterDraftPatch } from '../state';
import { applyAppPatches } from '../state/store';
import { createShellState } from './shell-state';
import { moveTabState } from './tab-state-move';

function shell() {
  const state = createShellState(new MockFileManagerClient());
  state.appState = applyAppPatches(
    createInitialAppState('mock'),
    setQuickFilterDraftPatch('left:t1', 'draft'),
  );
  state.navigation = { moveTab: vi.fn() } as unknown as typeof state.navigation;
  return state;
}

describe('moveTabState', () => {
  it('re-keys the tab caches, the quick-filter draft and the terminal flag to the target pane', () => {
    const state = shell();
    state.selections.set('left:t1', { selectedEntryIds: ['a'] });
    state.quickFilterOpen.set('left:t1', true);
    state.openTerminalTabKeys.add('left:t1');
    state.selections.set('left:other', { selectedEntryIds: ['z'] });

    moveTabState(state, 'left', 'right', 't1');

    expect(state.selections.get('right:t1')).toEqual({ selectedEntryIds: ['a'] });
    expect(state.selections.has('left:t1')).toBe(false);
    expect(state.selections.get('left:other')).toEqual({ selectedEntryIds: ['z'] });
    expect(state.quickFilterOpen.get('right:t1')).toBe(true);
    expect(state.openTerminalTabKeys.has('right:t1')).toBe(true);
    expect(state.openTerminalTabKeys.has('left:t1')).toBe(false);
    expect(state.appState?.quickFilterDrafts.byTabKey).toEqual({ 'right:t1': 'draft' });
    expect(state.navigation.moveTab).toHaveBeenCalledWith('left', 'right', 't1');
  });

  it('does nothing when the tab stays in its pane', () => {
    const state = shell();
    state.selections.set('left:t1', { selectedEntryIds: ['a'] });

    moveTabState(state, 'left', 'left', 't1');

    expect(state.selections.get('left:t1')).toEqual({ selectedEntryIds: ['a'] });
    expect(state.navigation.moveTab).not.toHaveBeenCalled();
  });
});
