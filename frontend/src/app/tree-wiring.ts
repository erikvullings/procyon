import m from 'mithril';
import {
  ancestorChain,
  createTreeChildrenState,
  flattenVisibleTree,
  withChildren,
  withError,
  withExpanded,
  withLoading,
} from '../features/directory-tree/directory-tree-state';
import type { DropEventState } from '../features/drag-drop/drag-drop';
import { operationForDrop, validateDropTarget } from '../features/drag-drop/drag-drop';
import { parentLocation } from '../features/navigation/navigation';
import { rootLocationFor } from '../features/navigation/root-location';
import { t } from '../i18n';
import type { Location } from '../models';
import { environment, setUi, ui } from './panels';
import { setRequest } from './requests';
import { treeRootName } from './shell-helpers';
/** Sets up the treeWiring feature wiring and returns its functions. */
import type { ShellState } from './shell-state';

/** The narrow cross-cutting surface directory-tree wiring needs from the shell. */
export interface TreeCore {
  readonly activeTabKey: (paneId: import('../models').PaneId) => string;
  readonly activeDirectory: () =>
    | {
        readonly paneId: import('../models').PaneId;
        readonly location: import('../models').Location;
      }
    | undefined;
}

export function createTreeWiring(shellState: ShellState, core: TreeCore) {
  function activeTerminalTabKey(): string | undefined {
    const active = core.activeDirectory();
    return active === undefined ? undefined : core.activeTabKey(active.paneId);
  }

  function ensureTreeChildrenLoaded(location: Location): void {
    if (
      location.uri in ui(shellState).treeState.childrenByUri ||
      ui(shellState).treeState.loadingUris.has(location.uri)
    )
      return;
    const generation = shellState.treeLoadGeneration;
    setUi(shellState, 'treeState', withLoading(ui(shellState).treeState, location.uri, true));
    shellState.client
      .listDirectoryChildren(location, false)
      .then((children) => {
        if (generation !== shellState.treeLoadGeneration) return;
        setUi(
          shellState,
          'treeState',
          withChildren(ui(shellState).treeState, location.uri, children),
        );
        m.redraw();
      })
      .catch((error: unknown) => {
        if (generation !== shellState.treeLoadGeneration) return;
        setUi(
          shellState,
          'treeState',
          withError(
            ui(shellState).treeState,
            location.uri,
            error instanceof Error ? error.message : t('tree', 'unableToLoad'),
          ),
        );
        m.redraw();
      });
  }

  function refreshDirectoryTree(): void {
    if (!ui(shellState).treeSidebarOpen) {
      setUi(shellState, 'treeNeedsRefresh', true);
      return;
    }
    const rootLocation = ui(shellState).treeRootLocation;
    if (rootLocation === undefined) return;
    setUi(shellState, 'treeNeedsRefresh', false);
    const visible = flattenVisibleTree(
      {
        location: rootLocation,
        name: treeRootName(rootLocation),
      },
      ui(shellState).treeState,
    );
    shellState.treeLoadGeneration += 1;
    setUi(shellState, 'treeState', {
      ...ui(shellState).treeState,
      childrenByUri: {},
      loadingUris: new Set(),
      errorByUri: {},
    });
    for (const row of visible) {
      if (row.expanded) ensureTreeChildrenLoaded(row.location);
    }
  }

  function treeDropWritable(location: Location): boolean {
    if (
      location.providerId === 'archive' ||
      environment(shellState).unavailableLocations.has(`${location.providerId}:${location.uri}`) ||
      environment(shellState).systemLocations.some(
        (system) =>
          system.readOnly === true &&
          system.location.providerId === location.providerId &&
          (location.uri === system.location.uri ||
            location.uri.startsWith(
              system.location.uri.endsWith('/') ? system.location.uri : `${system.location.uri}/`,
            )),
      )
    )
      return false;
    const entry = ui(shellState).treeState.childrenByUri[parentLocation(location).uri]?.find(
      (child) =>
        child.location.uri === location.uri && child.location.providerId === location.providerId,
    );
    if (entry?.readOnly === true) return false;
    const loaded = [...shellState.directories.values()].find(
      (directory) =>
        directory.location?.uri === location.uri &&
        directory.location.providerId === location.providerId,
    );
    return loaded?.writable !== false;
  }

  function dropOnTree(location: Location, modifiers: DropEventState): void {
    const validation = validateDropTarget(
      ui(shellState).draggedLocations,
      location,
      treeDropWritable(location),
    );
    if (!validation.ok) {
      if (!validation.noOp) setRequest(shellState, 'clipboardMessage', validation.message);
      return;
    }
    const sources = ui(shellState).draggedLocations;
    setUi(shellState, 'draggedLocations', []);
    void (ui(shellState).nativeDropInProgress ||
    operationForDrop(ui(shellState).platform, modifiers) === 'copy'
      ? shellState.opsController.copy(sources, location)
      : shellState.opsController.move(sources, location));
  }

  function toggleTreeNode(location: Location): void {
    if (ui(shellState).treeState.expanded.has(location.uri)) {
      setUi(shellState, 'treeState', withExpanded(ui(shellState).treeState, location.uri, false));
      return;
    }
    if (location.uri in ui(shellState).treeState.childrenByUri) {
      setUi(shellState, 'treeState', withExpanded(ui(shellState).treeState, location.uri, true));
      return;
    }
    ensureTreeChildrenLoaded(location);
  }

  function syncDirectoryTreeToActiveLocation(): void {
    const active = core.activeDirectory();
    if (active === undefined || active.location.uri === ui(shellState).treeSyncedLocationUri)
      return;
    setUi(shellState, 'treeSyncedLocationUri', active.location.uri);
    const root = rootLocationFor(active.location);
    const currentRoot = ui(shellState).treeRootLocation;
    if (currentRoot === undefined || currentRoot.uri !== root.uri) {
      shellState.treeLoadGeneration += 1;
      setUi(shellState, 'treeNeedsRefresh', false);
      setUi(shellState, 'treeRootLocation', root);
      setUi(shellState, 'treeState', createTreeChildrenState());
    }
    // `ancestorChain` excludes `root` itself (a direct child of root yields an empty chain), but
    // the root row still must be expanded for that child to appear at all - so expand+load it
    // explicitly whenever the active location is anywhere below it.
    if (active.location.uri !== root.uri) {
      setUi(shellState, 'treeState', withExpanded(ui(shellState).treeState, root.uri, true));
      ensureTreeChildrenLoaded(root);
    }
    for (const ancestor of ancestorChain(root, active.location)) {
      setUi(shellState, 'treeState', withExpanded(ui(shellState).treeState, ancestor.uri, true));
      ensureTreeChildrenLoaded(ancestor);
    }
  }

  function toggleDirectoryTree(): void {
    setUi(shellState, 'treeSidebarOpen', !ui(shellState).treeSidebarOpen);
    if (ui(shellState).treeSidebarOpen) {
      syncDirectoryTreeToActiveLocation();
      if (ui(shellState).treeNeedsRefresh) refreshDirectoryTree();
      requestAnimationFrame(() => shellState.focusDirectoryTree?.());
    } else {
      requestAnimationFrame(() => {
        const activePaneId = ui(shellState).workspace?.activePaneId;
        if (activePaneId !== undefined) shellState.focusPane?.(activePaneId);
      });
    }
  }

  return {
    activeTerminalTabKey,
    ensureTreeChildrenLoaded,
    refreshDirectoryTree,
    treeDropWritable,
    dropOnTree,
    toggleTreeNode,
    syncDirectoryTreeToActiveLocation,
    toggleDirectoryTree,
  };
}
