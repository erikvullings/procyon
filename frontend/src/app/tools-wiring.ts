/** Opens and tracks the Tools tab (task 0567). */
import m from 'mithril';
import type { FileManagerClient } from '../api/client/file-manager-client';
import { createToolsController, type ToolId } from '../features/tools/tools-controller';
import { dispatchWorkspaceCommand } from '../features/workspace/dispatch-workspace-command';
import { t } from '../i18n';
import type { Location, PaneId, WorkspaceProjection } from '../models';
import { toast } from '../utilities/toast';
import { ui } from './panels';
import { tabKey } from './shell-helpers';
import type { ShellState } from './shell-state';

export interface ToolsCore {
  readonly activeDirectory: () =>
    | { readonly paneId: PaneId; readonly location: Location }
    | undefined;
  readonly replaceWorkspace: (next: WorkspaceProjection) => void;
  readonly activatePane: (client: FileManagerClient, paneId: PaneId) => Promise<void>;
}

export function createToolsWiring(shellState: ShellState, core: ToolsCore) {
  let opening = false;

  /** Shows the one Tools tab, on `tool` when given, else opens it in the other pane. */
  async function openTools(tool?: ToolId): Promise<void> {
    const workspace = ui(shellState).workspace;
    if (workspace === undefined || opening) return;
    const existing = [...shellState.toolsByTab.values()].find(
      (entry) => workspace.panesById[entry.paneId] !== undefined,
    );
    if (existing !== undefined) {
      if (tool !== undefined) void existing.controller.select(tool);
      shellState.tabController.activateTab(existing.paneId, existing.tabId);
      await core.activatePane(shellState.client, existing.paneId).catch(() => undefined);
      return;
    }
    const active = core.activeDirectory();
    if (active === undefined) return;
    // Beside the files, so they stay in view; saves go to the folder they show now.
    const paneId = workspace.paneOrder.find((id) => id !== active.paneId) ?? active.paneId;
    opening = true;
    try {
      await dispatchWorkspaceCommand(
        shellState.client,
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
          const controller = createToolsController({
            client: shellState.client,
            folder: active.location,
            redraw: () => m.redraw(),
            ...(tool === undefined ? {} : { initialTool: tool }),
          });
          shellState.toolsByTab.set(key, { key, paneId, tabId, controller });
          if (tool === undefined || tool === 'clipboard') {
            void controller.readClipboard(undefined, { quiet: true });
          } else void controller.select(tool);
          m.redraw();
        },
      );
      await core.activatePane(shellState.client, paneId);
    } catch (error: unknown) {
      toast({ text: error instanceof Error ? error.message : t('tools', 'openFailed') });
    } finally {
      opening = false;
    }
  }

  return { openTools };
}
