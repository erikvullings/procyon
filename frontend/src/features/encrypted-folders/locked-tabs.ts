import type { Location, PaneId, TabId, WorkspaceProjection } from '../../models';

export interface LockedTab {
  readonly paneId: PaneId;
  readonly tabId: TabId;
  readonly active: boolean;
}

/** Every tab, shown or not, that holds content of the vault at `location`. */
export function tabsInside(workspace: WorkspaceProjection, location: Location): LockedTab[] {
  return (
    Object.entries(workspace.panesById) as Array<[PaneId, WorkspaceProjection['panesById'][PaneId]]>
  ).flatMap(([paneId, pane]) =>
    pane.tabOrder
      .filter((tabId) => pane.tabsById[tabId]?.location.uri.startsWith(location.uri))
      .map((tabId) => ({ paneId, tabId, active: tabId === pane.activeTabId })),
  );
}

/** The panes showing `folder` itself, or something in it: the encrypted files of a vault. */
export function panesShowing(workspace: WorkspaceProjection, folder: Location): PaneId[] {
  const top = folder.uri.replace(/\/+$/, '');
  return Object.values(workspace.panesById).flatMap((pane) => {
    const uri = pane.tabsById[pane.activeTabId]?.location.uri.replace(/\/+$/, '');
    return uri === top || uri?.startsWith(`${top}/`) ? [pane.id] : [];
  });
}
