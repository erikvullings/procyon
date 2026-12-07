import { describe, expect, it, vi } from 'vitest';

import { MockFileManagerClient } from '../api/client/mock-file-manager-client';
import type { WorkspaceId, WorkspaceProjection } from '../models';
import { createShellState } from './shell-state';
import { appStateWithWorkspace } from './test-app-state';
import { applyRemoteWorkspaceSnapshot, replaceWorkspace, resyncWorkspace } from './workspace-sync';

function pane(id: string, activeTabId: string, tabIds: readonly string[]) {
  return {
    id,
    tabOrder: tabIds,
    tabsById: Object.fromEntries(tabIds.map((tabId) => [tabId, { id: tabId }])),
    activeTabId,
  };
}

function projection(overrides: Record<string, unknown> = {}): WorkspaceProjection {
  return {
    id: 'ws-1',
    revision: 1,
    activePaneId: 'left',
    paneOrder: ['left', 'right'],
    panesById: { left: pane('left', 't1', ['t1', 't2']), right: pane('right', 'r1', ['r1']) },
    ...overrides,
  } as unknown as WorkspaceProjection;
}

function shellWith(workspace?: WorkspaceProjection) {
  const shellState = createShellState(new MockFileManagerClient());
  if (workspace !== undefined) shellState.appState = appStateWithWorkspace(workspace);
  return shellState;
}

describe('replaceWorkspace', () => {
  it('stores the projection in the state tree', () => {
    const shellState = shellWith();
    const next = projection({ revision: 5 });

    replaceWorkspace(shellState, next);

    expect(shellState.appState?.ui.workspace).toBe(next);
  });
});

describe('applyRemoteWorkspaceSnapshot', () => {
  it('replaces the workspace when none is loaded or another one arrives', () => {
    const shellState = shellWith();
    const incoming = projection({ revision: 9 });

    applyRemoteWorkspaceSnapshot(shellState, incoming);
    expect(shellState.appState?.ui.workspace).toBe(incoming);

    const other = projection({ id: 'ws-2' });
    applyRemoteWorkspaceSnapshot(shellState, other);
    expect(shellState.appState?.ui.workspace).toBe(other);
  });

  it('keeps this window active pane and tabs when another window changed the workspace', () => {
    const local = projection({
      activePaneId: 'right',
      panesById: { left: pane('left', 't2', ['t1', 't2']), right: pane('right', 'r1', ['r1']) },
    });
    const shellState = shellWith(local);
    const remote = projection({ revision: 2 });

    applyRemoteWorkspaceSnapshot(shellState, remote);

    const merged = shellState.appState?.ui.workspace;
    expect(merged?.revision).toBe(2);
    expect(merged?.activePaneId).toBe('right');
    expect(merged?.panesById.left?.activeTabId).toBe('t2');
  });

  it('falls back to the remote tab when the local active tab was closed elsewhere', () => {
    const local = projection({
      panesById: { left: pane('left', 't9', ['t9']), right: pane('right', 'r1', ['r1']) },
    });
    const shellState = shellWith(local);

    applyRemoteWorkspaceSnapshot(shellState, projection());

    expect(shellState.appState?.ui.workspace?.panesById.left?.activeTabId).toBe('t1');
  });
});

describe('resyncWorkspace', () => {
  it('relinks the window to the workspace it synced into and refreshes the summaries', async () => {
    const shellState = shellWith(projection());
    const refreshWorkspaceSummaries = vi.fn();
    shellState.workspaceController = {
      refreshWorkspaceSummaries,
    } as unknown as typeof shellState.workspaceController;
    const client = {
      resyncWorkspace: vi.fn().mockResolvedValue({ id: 'saved-1' }),
    } as unknown as MockFileManagerClient;

    await resyncWorkspace(shellState, client, 'saved-1' as WorkspaceId);

    expect(client.resyncWorkspace).toHaveBeenCalledWith('ws-1', 'saved-1');
    expect(shellState.appState?.ui.workspace?.forkedFrom).toBe('saved-1');
    expect(refreshWorkspaceSummaries).toHaveBeenCalled();
  });

  it('does nothing when the host cannot resync or no workspace is loaded', async () => {
    const withoutWorkspace = shellWith();
    await resyncWorkspace(withoutWorkspace, new MockFileManagerClient());
    expect(withoutWorkspace.appState?.ui.workspace).toBeUndefined();

    const shellState = shellWith(projection());
    const client = {} as unknown as MockFileManagerClient;
    await resyncWorkspace(shellState, client);
    expect(shellState.appState?.ui.workspace?.forkedFrom).toBeUndefined();
  });
});
