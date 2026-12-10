import { describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import { createInitialAppState, setPhotosViewPatch, setQuickFilterDraftPatch } from '../state';
import { applyAppPatches } from '../state/store';
import { createShellState } from './shell-state';
import { moveTabState, swapPaneTabSets } from './tab-state-move';
import { appStateWithWorkspace } from './test-app-state';

function shell() {
  const state = createShellState(new MockFileManagerClient());
  state.appState = applyAppPatches(
    createInitialAppState('mock'),
    setQuickFilterDraftPatch('left:t1', 'draft'),
    setPhotosViewPatch('left:t1', { rowHeight: 240, showOthers: true }),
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
    expect(state.appState?.photosViews.byTabKey).toEqual({
      'right:t1': { rowHeight: 240, showOthers: true },
    });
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

describe('swapPaneTabSets', () => {
  function twoPanes() {
    const state = shell();
    const pane = (id: string, tabId: string) => ({
      id,
      tabOrder: [tabId],
      tabsById: { [tabId]: { id: tabId } },
      activeTabId: tabId,
    });
    state.appState = appStateWithWorkspace(
      {
        id: 'ws',
        activePaneId: 'left',
        panesById: { left: pane('left', 't1'), right: pane('right', 't2') },
      },
      state.appState,
    );
    const load = vi.fn().mockResolvedValue(undefined);
    state.navigation = { load } as unknown as typeof state.navigation;
    return { state, load };
  }

  it('swaps the tab sets, re-keys the session entries and reloads both panes', () => {
    const { state, load } = twoPanes();
    state.chatByTab.set('left:t1', { key: 'left:t1', paneId: 'left' } as never);
    state.diskUsageByTab.set('right:t2', { key: 'right:t2', paneId: 'right' } as never);

    swapPaneTabSets(state, 'left', 'right');

    const workspace = state.appState?.ui.workspace;
    expect(workspace?.panesById.left?.tabOrder).toEqual(['t2']);
    expect(workspace?.panesById.right?.activeTabId).toBe('t1');
    expect(state.chatByTab.get('right:t1')).toMatchObject({ key: 'right:t1', paneId: 'right' });
    expect(state.chatByTab.has('left:t1')).toBe(false);
    expect(state.diskUsageByTab.get('left:t2')).toMatchObject({ key: 'left:t2', paneId: 'left' });
    expect(load).toHaveBeenCalledWith('left');
    expect(load).toHaveBeenCalledWith('right');
  });

  it('does nothing when a pane is unknown', () => {
    const { state, load } = twoPanes();

    swapPaneTabSets(state, 'left', 'missing');

    expect(load).not.toHaveBeenCalled();
    expect(state.appState?.ui.workspace?.panesById.left?.tabOrder).toEqual(['t1']);
  });
});
