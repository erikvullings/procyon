/**
 * Keeps the window in step with launches handled by the desktop host (task 0540): `procyon PATH`,
 * a second launch, "Open With" and `procyon://` links open tabs in the backend's workspace.
 */
import type { FileManagerClient } from '../api/client/file-manager-client';
import type { SelectionState } from '../features/selection/selection';
import type { EntrySummary, Unsubscribe, WorkspaceId, WorkspaceProjection } from '../models';
import { tabKey } from './shell-helpers';

export interface LaunchWiringDeps {
  readonly client: Pick<
    FileManagerClient,
    'subscribeLaunches' | 'takeLaunchReveals' | 'getWorkspace'
  >;
  readonly workspaceId: () => WorkspaceId | undefined;
  /** Shows the reloaded workspace and lists its visible tabs. */
  readonly applyWorkspace: (workspace: WorkspaceProjection) => void;
  /** The listed entries of a tab, if it has been listed. */
  readonly entriesOf: (key: string) => readonly EntrySummary[] | undefined;
  readonly selections: Map<string, SelectionState>;
  /** Names to put the cursor on, by tab key, for tabs not listed yet. */
  readonly pending: Map<string, string>;
  readonly redraw: () => void;
}

/**
 * The name a launch wants the cursor on in tab `key`. It stays pending until a listing that
 * contains it has been seen.
 */
export function consumeReveal(
  pending: Map<string, string>,
  key: string,
  entries: readonly EntrySummary[],
): string | undefined {
  const name = pending.get(key);
  if (name !== undefined && entries.some((entry) => entry.name === name)) pending.delete(key);
  return name;
}

export function createLaunchWiring(deps: LaunchWiringDeps) {
  async function takeReveals(): Promise<void> {
    const workspaceId = deps.workspaceId();
    if (workspaceId === undefined) return;
    for (const { paneId, tabId, name } of await deps.client.takeLaunchReveals(workspaceId)) {
      const key = tabKey(paneId, tabId);
      const found = deps.entriesOf(key)?.find((entry) => entry.name === name);
      if (found === undefined) {
        deps.pending.set(key, name);
        continue;
      }
      deps.selections.set(key, {
        selectedEntryIds: [],
        cursorEntryId: found.id,
        anchorEntryId: found.id,
      });
    }
    deps.redraw();
  }

  async function reload(): Promise<void> {
    const workspaceId = deps.workspaceId();
    if (workspaceId === undefined) return;
    const workspace = await deps.client.getWorkspace(workspaceId);
    // Before the tabs are listed, so their first listing already finds the names.
    await takeReveals();
    deps.applyWorkspace(workspace);
  }

  return {
    takeReveals,
    start(): Promise<Unsubscribe> {
      return deps.client.subscribeLaunches(() => {
        reload().catch((error: unknown) => console.warn('Could not show the launch.', error));
      });
    },
  };
}
