import type { FileManagerClient } from '../../api/client/file-manager-client';
import type { Location, PaneId, TabId, WorkspaceProjection } from '../../models';
import {
  type AppState,
  applyAppPatches,
  deleteClosedTabStackPatch,
  setClosedTabStackPatch,
} from '../../state';
import type { NavigationController } from '../navigation/navigation';
import { dispatchWorkspaceCommand } from '../workspace/dispatch-workspace-command';
import { cycledTabIndex, tabIdForJump } from './tab-navigation';

/** The live values the tab controller reads; read through `state()` at the moment of use. */
export interface TabControllerState {
  readonly workspace: WorkspaceProjection | undefined;
  readonly appState: AppState | undefined;
  readonly navigation: NavigationController;
  readonly closeTabConfirmation: { readonly paneId: PaneId; readonly tabId: TabId } | undefined;
}

export interface TabControllerContext {
  state(): TabControllerState;

  /** Handles a close request for an editor tab (unsaved changes first). False for other tabs. */
  requestCloseEditorTab?(paneId: PaneId, tabId: TabId): boolean;
  setWorkspace(ws: WorkspaceProjection): void;
  setAppState(state: AppState): void;
  redraw(): void;
  applyCurrentShowHiddenSetting(
    client: FileManagerClient,
    workspaceId: string,
    paneId: PaneId,
    tabId: TabId,
    revision: number,
  ): Promise<void>;
  clearTabState(paneId: PaneId, tabId: TabId): void;
  setCloseTabConfirmation(conf?: { readonly paneId: PaneId; readonly tabId: TabId }): void;
  hasCachedSnapshot(paneId: PaneId, tabId: TabId): boolean;
}

export interface TabController {
  openTab(paneId: PaneId): void;
  /** Opens a new tab at an arbitrary location rather than duplicating the active tab. */
  openTabAt(paneId: PaneId, location: Location, historyOrigin?: Location): void;
  /** `keepActivePane` leaves that pane (not `paneId`) the active one, for restoring a hidden tab. */
  activateTab(paneId: PaneId, tabId: TabId, keepActivePane?: PaneId): void;
  /**
   * Closes the tab. `activateAfter` names the tab to show afterwards (e.g. the one a transient
   * viewer tab was opened from) instead of the closed tab's left neighbour, when it still exists.
   */
  performCloseTab(
    paneId: PaneId,
    tabId: TabId,
    activateAfter?: TabId,
    keepActivePane?: PaneId,
  ): void;
  requestCloseTab(paneId: PaneId, tabId: TabId): void;
  /** Closes every tab in `paneId` except the active one (Ctrl+Shift+W). */
  closeAllTabs(paneId: PaneId): void;
  reopenClosedTab(paneId: PaneId): void;
  cycleTab(paneId: PaneId, direction: 1 | -1): void;
  jumpToTab(paneId: PaneId, oneBasedIndex: number): void;
}

export function createTabController(
  client: FileManagerClient,
  context: TabControllerContext,
): TabController {
  function replaceWorkspace(next: WorkspaceProjection): void {
    context.setWorkspace(next);
  }

  return {
    openTab(paneId: PaneId): void {
      const workspace = context.state().workspace;
      if (workspace === undefined) return;
      const pane = workspace.panesById[paneId];
      const activeTab = pane?.tabsById[pane.activeTabId];
      if (activeTab === undefined) return;
      void dispatchWorkspaceCommand(
        client,
        {
          type: 'addTab',
          workspaceId: workspace.id,
          paneId,
          location: activeTab.location,
          expectedRevision: workspace.revision,
        },
        (next) => {
          replaceWorkspace(next);
          const newTabId = next.panesById[paneId]?.activeTabId;
          if (newTabId === undefined) {
            void context.state().navigation.load(paneId);
            return;
          }
          void context
            .applyCurrentShowHiddenSetting(client, next.id, paneId, newTabId, next.revision)
            .then(() => context.state().navigation.load(paneId));
        },
      ).catch(() => undefined);
    },

    openTabAt(paneId: PaneId, location: Location, historyOrigin?: Location): void {
      const workspace = context.state().workspace;
      if (workspace === undefined) return;
      void dispatchWorkspaceCommand(
        client,
        {
          type: 'addTab',
          workspaceId: workspace.id,
          paneId,
          location: historyOrigin ?? location,
          expectedRevision: workspace.revision,
        },
        (next) => {
          replaceWorkspace(next);
          if (historyOrigin !== undefined) {
            void context.state().navigation.navigate(paneId, location);
            return;
          }
          const newTabId = next.panesById[paneId]?.activeTabId;
          if (newTabId === undefined) {
            void context.state().navigation.load(paneId);
            return;
          }
          void context
            .applyCurrentShowHiddenSetting(client, next.id, paneId, newTabId, next.revision)
            .then(() => context.state().navigation.load(paneId));
        },
      ).catch(() => undefined);
    },

    activateTab(paneId: PaneId, tabId: TabId, keepActivePane?: PaneId): void {
      const workspace = context.state().workspace;
      if (workspace === undefined) return;
      const pane = workspace.panesById[paneId];
      if (pane === undefined) return;
      if (pane.activeTabId === tabId) {
        // Re-clicking the tab that's already active isn't a tab switch, so there's no workspace
        // state to change - but the user is deliberately revisiting this listing (e.g. after an
        // external change like a browser download landed while it sat idle), so still refresh it
        // rather than silently no-op-ing and leaving stale entries on screen.
        void context.state().navigation.load(paneId, { background: true });
        return;
      }
      const previousTabId = pane.activeTabId;
      context.setWorkspace({
        ...workspace,
        activePaneId: keepActivePane ?? paneId,
        panesById: {
          ...workspace.panesById,
          [paneId]: { ...pane, activeTabId: tabId },
        },
      });
      // Task 0069's acceptance criteria: "switching tabs is instant: the previous snapshot is
      // reused if still valid, otherwise refetched."
      const hasCachedSnapshot = context.hasCachedSnapshot(paneId, tabId);
      // Hand the backend pane subscription to the activated tab immediately. Waiting for the
      // persisted ActivateTab command first leaves a stale cached listing visible and unwatched
      // while that round-trip is in flight.
      context.state().navigation.abort(paneId, previousTabId);
      void context
        .state()
        .navigation.load(paneId, hasCachedSnapshot ? { background: true } : undefined);
      void dispatchWorkspaceCommand(
        client,
        {
          type: 'activateTab',
          workspaceId: workspace.id,
          paneId,
          tabId,
          expectedRevision: workspace.revision,
        },
        (next) => {
          replaceWorkspace(next);
          if (keepActivePane !== undefined && next.activePaneId !== keepActivePane) {
            void dispatchWorkspaceCommand(
              client,
              {
                type: 'setActivePane',
                workspaceId: next.id,
                paneId: keepActivePane,
                expectedRevision: next.revision,
              },
              replaceWorkspace,
            ).catch(() => undefined);
          }
        },
      ).catch(() => {
        const current = context.state().workspace;
        if (current?.revision === workspace.revision) {
          context.state().navigation.abort(paneId, tabId);
          context.setWorkspace(workspace);
          void context.state().navigation.load(paneId, { background: true });
        }
      });
    },

    performCloseTab(
      paneId: PaneId,
      tabId: TabId,
      activateAfter?: TabId,
      keepActivePane?: PaneId,
    ): void {
      const workspace = context.state().workspace;
      if (workspace === undefined) return;
      const closedTab = workspace.panesById[paneId]?.tabsById[tabId];
      let appState = context.state().appState;
      if (closedTab !== undefined && appState !== undefined) {
        appState = applyAppPatches(appState, setClosedTabStackPatch(paneId, closedTab));
        context.setAppState(appState);
      }
      void dispatchWorkspaceCommand(
        client,
        {
          type: 'closeTab',
          workspaceId: workspace.id,
          paneId,
          tabId,
          expectedRevision: workspace.revision,
        },
        (next) => {
          context.clearTabState(paneId, tabId);
          replaceWorkspace(next);
          const nextPane = next.panesById[paneId];
          if (
            activateAfter !== undefined &&
            nextPane?.tabsById[activateAfter] !== undefined &&
            nextPane.activeTabId !== activateAfter
          ) {
            this.activateTab(paneId, activateAfter, keepActivePane);
            return;
          }
          // The backend made the closed tab's pane the active one; when the tab to show was
          // already chosen (so no activation follows), the pane that keeps the focus is set here.
          if (keepActivePane !== undefined && next.activePaneId !== keepActivePane) {
            void dispatchWorkspaceCommand(
              client,
              {
                type: 'setActivePane',
                workspaceId: next.id,
                paneId: keepActivePane,
                expectedRevision: next.revision,
              },
              replaceWorkspace,
            ).catch(() => undefined);
          }
          void context.state().navigation.load(paneId);
        },
      ).catch(() => undefined);
    },

    requestCloseTab(paneId: PaneId, tabId: TabId): void {
      if (context.requestCloseEditorTab?.(paneId, tabId)) return;
      const workspace = context.state().workspace;
      const pane = workspace?.panesById[paneId];
      if (pane === undefined) return;
      if (pane.tabOrder.length <= 1) {
        context.setCloseTabConfirmation({ paneId, tabId });
        context.redraw();
        return;
      }
      this.performCloseTab(paneId, tabId);
    },

    closeAllTabs(paneId: PaneId): void {
      const workspace = context.state().workspace;
      const pane = workspace?.panesById[paneId];
      if (workspace === undefined || pane === undefined) return;
      const idsToClose = pane.tabOrder.filter((tabId) => tabId !== pane.activeTabId);
      // Closed sequentially (not fired concurrently) so each command's `expectedRevision`
      // matches the workspace revision left by the previous close.
      void idsToClose
        .reduce<Promise<void>>(
          (chain, tabId) =>
            chain.then(async () => {
              const current = context.state().workspace;
              if (current === undefined) return;
              const closedTab = current.panesById[paneId]?.tabsById[tabId];
              let appState = context.state().appState;
              if (closedTab !== undefined && appState !== undefined) {
                appState = applyAppPatches(appState, setClosedTabStackPatch(paneId, closedTab));
                context.setAppState(appState);
              }
              try {
                await dispatchWorkspaceCommand(
                  client,
                  {
                    type: 'closeTab',
                    workspaceId: current.id,
                    paneId,
                    tabId,
                    expectedRevision: current.revision,
                  },
                  replaceWorkspace,
                );
                context.clearTabState(paneId, tabId);
              } catch {
                // A stale revision or already-closed tab shouldn't abort the remaining closes.
              }
            }),
          Promise.resolve(),
        )
        .then(() => context.state().navigation.load(paneId));
    },

    reopenClosedTab(paneId: PaneId): void {
      const workspace = context.state().workspace;
      let appState = context.state().appState;
      const closed = appState?.closedTabStacks.byPaneId[paneId];
      if (workspace === undefined || appState === undefined || closed === undefined) return;
      appState = applyAppPatches(appState, deleteClosedTabStackPatch(paneId));
      context.setAppState(appState);
      void dispatchWorkspaceCommand(
        client,
        {
          type: 'addTab',
          workspaceId: workspace.id,
          paneId,
          location: closed.location,
          expectedRevision: workspace.revision,
        },
        (next) => {
          replaceWorkspace(next);
          const newTabId = next.panesById[paneId]?.activeTabId;
          if (newTabId === undefined) {
            void context.state().navigation.load(paneId);
            return;
          }
          void context
            .applyCurrentShowHiddenSetting(client, next.id, paneId, newTabId, next.revision)
            .then(() => context.state().navigation.load(paneId));
        },
      ).catch(() => undefined);
    },

    cycleTab(paneId: PaneId, direction: 1 | -1): void {
      const workspace = context.state().workspace;
      const pane = workspace?.panesById[paneId];
      if (pane === undefined) return;
      const currentIndex = pane.tabOrder.indexOf(pane.activeTabId);
      const nextTabId =
        pane.tabOrder[cycledTabIndex(currentIndex, pane.tabOrder.length, direction)];
      if (nextTabId !== undefined) this.activateTab(paneId, nextTabId);
    },

    jumpToTab(paneId: PaneId, oneBasedIndex: number): void {
      const workspace = context.state().workspace;
      const pane = workspace?.panesById[paneId];
      if (pane === undefined) return;
      const tabId = tabIdForJump(pane.tabOrder, oneBasedIndex);
      if (tabId !== undefined) this.activateTab(paneId, tabId);
    },
  };
}
