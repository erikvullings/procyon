/** Opens and tracks the Notes tab (task 0571). */
import m from 'mithril';
import type { FileManagerClient } from '../api/client/file-manager-client';
import { createNotesViewController } from '../features/notes/notes-view-controller';
import { dispatchWorkspaceCommand } from '../features/workspace/dispatch-workspace-command';
import { t } from '../i18n';
import { toast } from '../utilities/toast';
import { ui } from './panels';
import { tabKey } from './shell-helpers';
import type { ShellState } from './shell-state';
import type { ToolsCore } from './tools-wiring';

export function createNotesViewWiring(shellState: ShellState, core: ToolsCore) {
  let opening = false;

  /** Shows the one Notes tab, else opens it in the other pane. */
  async function openNotesView(): Promise<void> {
    const workspace = ui(shellState).workspace;
    if (workspace === undefined || opening) return;
    const client: FileManagerClient = shellState.client;
    const existing = [...shellState.notesByTab.values()].find(
      (entry) => workspace.panesById[entry.paneId] !== undefined,
    );
    if (existing !== undefined) {
      void existing.controller.refresh();
      shellState.tabController.activateTab(existing.paneId, existing.tabId);
      await core.activatePane(client, existing.paneId).catch(() => undefined);
      return;
    }
    const active = core.activeDirectory();
    if (active === undefined) return;
    const paneId = workspace.paneOrder.find((id) => id !== active.paneId) ?? active.paneId;
    opening = true;
    try {
      await dispatchWorkspaceCommand(
        client,
        {
          type: 'addTransientTab',
          workspaceId: workspace.id,
          paneId,
          location: active.location,
          expectedRevision: workspace.revision,
        },
        (next) => {
          core.replaceWorkspace(next);
          const tabId = next.panesById[paneId]?.activeTabId;
          if (tabId === undefined) return;
          const key = tabKey(paneId, tabId);
          const controller = createNotesViewController({ client, redraw: () => m.redraw() });
          shellState.notesByTab.set(key, { key, paneId, tabId, controller });
          void controller.refresh();
          m.redraw();
        },
      );
      await core.activatePane(client, paneId);
    } catch (error: unknown) {
      toast({ text: error instanceof Error ? error.message : t('notes', 'viewOpenFailed') });
    } finally {
      opening = false;
    }
  }

  return { openNotesView };
}
