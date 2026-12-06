import type { PaneId, TabId } from '../models';
import { applyAppPatches, deleteQuickFilterDraftPatch, setQuickFilterDraftPatch } from '../state';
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
