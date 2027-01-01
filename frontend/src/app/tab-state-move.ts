import type { PaneId, TabId } from '../models';
import { applyAppPatches, deleteQuickFilterDraftPatch, setQuickFilterDraftPatch } from '../state';
import { setUi, ui } from './panels';
import { tabKey } from './shell-helpers';
import type { ShellState } from './shell-state';

/**
 * Re-keys every per-tab runtime cache and controller entry when a tab moves between panes (the
 * caches are keyed by `paneId:tabId`), so the moved tab keeps its directory, selection, sort and
 * filter state, viewer/editor/panel session and quick-filter draft.
 */
export function moveTabState(
  shellState: ShellState,
  sourcePaneId: PaneId,
  targetPaneId: PaneId,
  tabId: TabId,
): void {
  if (sourcePaneId === targetPaneId) return;
  if (shellState.pluginByPane.get(sourcePaneId)?.tabId === tabId)
    shellState.pluginByPane.delete(sourcePaneId);
  const sourceKey = tabKey(sourcePaneId, tabId);
  const targetKey = tabKey(targetPaneId, tabId);
  const rekey = <T>(values: Map<string, T>): void => {
    const value = values.get(sourceKey);
    if (value === undefined) return;
    values.delete(sourceKey);
    values.set(targetKey, value);
  };
  rekey(shellState.directories);
  rekey(shellState.selections);
  rekey(shellState.pendingCursorRestorations);
  rekey(shellState.sortedEntries);
  rekey(shellState.sortRequests);
  rekey(shellState.cursorLoadTokens);
  rekey(shellState.quickFilterOpen);
  shellState.advancedFilters.rekey(sourceKey, targetKey);
  rekey(shellState.filteredEntries);
  const viewer = shellState.viewerByTab.get(sourceKey);
  if (viewer !== undefined) {
    shellState.viewerByTab.delete(sourceKey);
    shellState.viewerByTab.set(targetKey, { ...viewer, paneId: targetPaneId });
  }
  const editor = shellState.editorByTab.get(sourceKey);
  if (editor !== undefined) {
    shellState.editorByTab.delete(sourceKey);
    shellState.editorByTab.set(targetKey, { ...editor, paneId: targetPaneId });
  }
  const diskUsage = shellState.diskUsageByTab.get(sourceKey);
  if (diskUsage !== undefined) {
    shellState.diskUsageByTab.delete(sourceKey);
    diskUsage.key = targetKey;
    diskUsage.paneId = targetPaneId;
    shellState.diskUsageByTab.set(targetKey, diskUsage);
  }
  if (shellState.imageMapTab?.paneId === sourcePaneId && shellState.imageMapTab.tabId === tabId) {
    shellState.imageMapTab = { paneId: targetPaneId, tabId };
  }
  const knowledgeSearch = shellState.knowledgeSearchByTab.get(sourceKey);
  if (knowledgeSearch !== undefined) {
    shellState.knowledgeSearchByTab.delete(sourceKey);
    knowledgeSearch.key = targetKey;
    knowledgeSearch.paneId = targetPaneId;
    shellState.knowledgeSearchByTab.set(targetKey, knowledgeSearch);
  }
  const themesTab = shellState.themesByTab.get(sourceKey);
  if (themesTab !== undefined) {
    shellState.themesByTab.delete(sourceKey);
    themesTab.key = targetKey;
    themesTab.paneId = targetPaneId;
    shellState.themesByTab.set(targetKey, themesTab);
  }
  const toolsTab = shellState.toolsByTab.get(sourceKey);
  if (toolsTab !== undefined) {
    shellState.toolsByTab.delete(sourceKey);
    toolsTab.key = targetKey;
    toolsTab.paneId = targetPaneId;
    shellState.toolsByTab.set(targetKey, toolsTab);
  }
  const notesTab = shellState.notesByTab.get(sourceKey);
  if (notesTab !== undefined) {
    shellState.notesByTab.delete(sourceKey);
    notesTab.key = targetKey;
    notesTab.paneId = targetPaneId;
    shellState.notesByTab.set(targetKey, notesTab);
  }
  const assistantTab = shellState.assistantByTab.get(sourceKey);
  if (assistantTab !== undefined) {
    shellState.assistantByTab.delete(sourceKey);
    assistantTab.key = targetKey;
    assistantTab.paneId = targetPaneId;
    shellState.assistantByTab.set(targetKey, assistantTab);
  }
  const chatTab = shellState.chatByTab.get(sourceKey);
  if (chatTab !== undefined) {
    shellState.chatByTab.delete(sourceKey);
    chatTab.key = targetKey;
    chatTab.paneId = targetPaneId;
    shellState.chatByTab.set(targetKey, chatTab);
  }
  const imageTab = shellState.imageByTab.get(sourceKey);
  if (imageTab !== undefined) {
    shellState.imageByTab.delete(sourceKey);
    imageTab.key = targetKey;
    imageTab.paneId = targetPaneId;
    shellState.imageByTab.set(targetKey, imageTab);
  }
  shellState.navigation.moveTab(sourcePaneId, targetPaneId, tabId);
  const quickFilterDraft = shellState.appState?.quickFilterDrafts.byTabKey[sourceKey];
  if (shellState.appState !== undefined && quickFilterDraft !== undefined) {
    shellState.appState = applyAppPatches(
      shellState.appState,
      deleteQuickFilterDraftPatch(sourceKey),
      setQuickFilterDraftPatch(targetKey, quickFilterDraft),
    );
  }
  if (shellState.openTerminalTabKeys.delete(sourceKey))
    shellState.openTerminalTabKeys.add(targetKey);
}

/** A per-tab session entry that records the tab it belongs to. */
interface KeyedTabEntry {
  key: string;
  paneId: PaneId;
}

/** Moves every entry of `tabsA`'s tabs to pane B and of `tabsB`'s tabs to pane A, in `entries`. */
function swapKeyedEntries<T extends KeyedTabEntry>(
  entries: Map<string, T>,
  paneAId: PaneId,
  paneBId: PaneId,
  tabsA: readonly TabId[],
  tabsB: readonly TabId[],
): void {
  const moved: T[] = [];
  for (const [paneId, otherPaneId, tabs] of [
    [paneAId, paneBId, tabsA],
    [paneBId, paneAId, tabsB],
  ] as const) {
    for (const tabId of tabs) {
      const entry = entries.get(tabKey(paneId, tabId));
      if (entry === undefined) continue;
      entries.delete(entry.key);
      entry.key = tabKey(otherPaneId, tabId);
      entry.paneId = otherPaneId;
      moved.push(entry);
    }
  }
  for (const entry of moved) entries.set(entry.key, entry);
}

/**
 * Swaps the whole tab sets of two panes (Ctrl+Shift+U): the workspace projection is updated
 * optimistically, the per-tab session entries follow their tabs, and both panes reload.
 * No backend command swaps a tab set atomically (task 0128 Agent Notes), so this mutates the local
 * projection directly, the same optimistic-update pattern `activateTab` uses.
 */
export function swapPaneTabSets(shellState: ShellState, paneAId: PaneId, paneBId: PaneId): void {
  const liveWorkspace = ui(shellState).workspace;
  if (liveWorkspace === undefined) return;
  const paneA = liveWorkspace.panesById[paneAId];
  const paneB = liveWorkspace.panesById[paneBId];
  if (paneA === undefined || paneB === undefined) return;
  if (shellState.imageMapTab?.paneId === paneAId)
    shellState.imageMapTab = { ...shellState.imageMapTab, paneId: paneBId };
  else if (shellState.imageMapTab?.paneId === paneBId)
    shellState.imageMapTab = { ...shellState.imageMapTab, paneId: paneAId };
  for (const entries of [
    shellState.diskUsageByTab,
    shellState.knowledgeSearchByTab,
    shellState.themesByTab,
    shellState.toolsByTab,
    shellState.notesByTab,
    shellState.assistantByTab,
    shellState.chatByTab,
    shellState.imageByTab,
  ] as readonly Map<string, KeyedTabEntry>[]) {
    swapKeyedEntries(entries, paneAId, paneBId, paneA.tabOrder, paneB.tabOrder);
  }
  setUi(shellState, 'workspace', {
    ...liveWorkspace,
    panesById: {
      ...liveWorkspace.panesById,
      [paneAId]: {
        ...paneA,
        tabOrder: paneB.tabOrder,
        tabsById: paneB.tabsById,
        activeTabId: paneB.activeTabId,
      },
      [paneBId]: {
        ...paneB,
        tabOrder: paneA.tabOrder,
        tabsById: paneA.tabsById,
        activeTabId: paneA.activeTabId,
      },
    },
  });
  void shellState.navigation.load(paneAId);
  void shellState.navigation.load(paneBId);
}
