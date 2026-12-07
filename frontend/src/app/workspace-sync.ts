import m from 'mithril';

import type { FileManagerClient } from '../api/client/file-manager-client';
import type { WorkspaceId, WorkspaceProjection } from '../models';
import { setUi, ui } from './panels';
import type { ShellState } from './shell-state';

export function replaceWorkspace(shellState: ShellState, next: WorkspaceProjection): void {
  setUi(shellState, 'workspace', next);
  m.redraw();
}

/**
 * Applies a workspace projection fetched in reaction to a bare revision-bump notification from
 * the event stream (`backend-event-handler.ts`'s `'revision' in payload` branch) - the one path
 * that can carry *another* window's changes, since fm lets the same workspace be open in more
 * than one window at once and every window shares one event stream. `activePaneId` and each
 * pane's `activeTabId` describe which pane/tab has keyboard focus, which is inherently local to
 * a window, not something the other window's focus should override here - so this window's own
 * values are carried forward across the merge (falling back to the fetched ones only if the
 * fetched snapshot no longer has that pane/tab, e.g. the other window closed it).
 */
export function applyRemoteWorkspaceSnapshot(
  shellState: ShellState,
  next: WorkspaceProjection,
): void {
  const currentWorkspace = ui(shellState).workspace;
  if (currentWorkspace === undefined || currentWorkspace.id !== next.id) {
    replaceWorkspace(shellState, next);
    return;
  }
  const localWorkspace = currentWorkspace;
  const activePaneId =
    next.panesById[localWorkspace.activePaneId] !== undefined
      ? localWorkspace.activePaneId
      : next.activePaneId;
  const panesById = Object.fromEntries(
    Object.entries(next.panesById).map(([paneId, pane]) => {
      const localActiveTabId = localWorkspace.panesById[paneId]?.activeTabId;
      const activeTabId =
        localActiveTabId !== undefined && pane.tabsById[localActiveTabId] !== undefined
          ? localActiveTabId
          : pane.activeTabId;
      return [paneId, activeTabId === pane.activeTabId ? pane : { ...pane, activeTabId }];
    }),
  );
  replaceWorkspace(shellState, { ...next, activePaneId, panesById });
}

/** Writes this window's ephemeral workspace back into `targetWorkspaceId` - or, if omitted,
 * the named workspace it was forked from (creating one, on the first resync of a from-scratch
 * default session) - the only way a named workspace's tabs/panes/layout ever change, since
 * ephemeral windows are never kept in sync (ephemeral per-window workspaces spec follow-up).
 * Explicit action only: no autosave, no prompt on close. An explicit `targetWorkspaceId` (the
 * workspace switcher's per-row "Update" button) lets any saved workspace be replaced with this
 * session's current tabs, keeping that workspace's own name - not just the one this window
 * originally forked from. */
export async function resyncWorkspace(
  shellState: ShellState,
  client: FileManagerClient,
  targetWorkspaceId?: WorkspaceId,
): Promise<void> {
  const resyncing = ui(shellState).workspace;
  if (resyncing === undefined) return;
  const target = await client
    .resyncWorkspace?.(resyncing.id, targetWorkspaceId)
    .catch(() => undefined);
  if (target === undefined || ui(shellState).workspace === undefined) return;
  // Any resync - the default source, a from-scratch session's first sync, or an explicit
  // "Update" onto a different saved workspace - relinks this window to whichever named
  // workspace it just synced into, mirroring what the backend already did to the persisted
  // ephemeral record, so a later default resync (or "New Window" from this window) keeps
  // targeting that same workspace.
  const synced = ui(shellState).workspace;
  if (synced !== undefined && synced.forkedFrom !== target.id) {
    setUi(shellState, 'workspace', { ...synced, forkedFrom: target.id });
  }
  shellState.workspaceController.refreshWorkspaceSummaries();
  m.redraw();
}
