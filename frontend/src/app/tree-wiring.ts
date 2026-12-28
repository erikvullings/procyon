import m from 'mithril';
import {
  ancestorChain,
  createTreeChildrenState,
  type FlatTreeNode,
  flattenVisibleTree,
  type TreeNodeInput,
  withChildren,
  withError,
  withExpanded,
  withLoading,
  withRefreshedChildren,
} from '../features/directory-tree/directory-tree-state';
import {
  expansionToSave,
  isBelow,
  isRemoteUri,
  rememberedUris,
  withRememberedUris,
} from '../features/directory-tree/tree-expansion';
import { allLocationGroups, TREE_GROUP_PROVIDER } from '../features/directory-tree/tree-roots';
import type { DropEventState } from '../features/drag-drop/drag-drop';
import { operationForDrop, validateDropTarget } from '../features/drag-drop/drag-drop';
import { parentLocation } from '../features/navigation/navigation';
import { rootLocationFor } from '../features/navigation/root-location';
import { t } from '../i18n';
import type { EntrySummary, Location, WorkspaceId } from '../models';
import type { Settings } from '../models/settings';
import { environment, setUi, ui } from './panels';
import { setRequest } from './requests';
import { treeRootName } from './shell-helpers';
/** Sets up the treeWiring feature wiring and returns its functions. */
import type { ShellState } from './shell-state';

/** How long expansion changes settle before they are saved. */
const PERSIST_DELAY_MS = 500;
/** The remembered-expansion key of the all-locations tree. */
const ALL_LOCATIONS_KEY = 'all';

/** The narrow cross-cutting surface directory-tree wiring needs from the shell. */
export interface TreeCore {
  readonly activeTabKey: (paneId: import('../models').PaneId) => string;
  readonly activeDirectory: () =>
    | {
        readonly paneId: import('../models').PaneId;
        readonly location: import('../models').Location;
      }
    | undefined;
  readonly updateSettings: (update: (settings: Settings) => Settings) => Promise<void>;
}

export function createTreeWiring(shellState: ShellState, core: TreeCore) {
  /** The newest reload of each folder; an older answer arriving late is dropped. */
  const reloads = new Map<string, number>();
  /** What is, or is about to be, remembered per root. */
  const remembered = new Map<string, readonly string[]>();
  const unsaved = new Set<string>();
  /** Remembered folders that are not open, because they could not be or must not be by
   * themselves. They stay remembered until the user opens or closes them. */
  const parked = new Set<string>();
  let restoredKey: string | undefined;
  let persistTimer: ReturnType<typeof setTimeout> | undefined;
  let watched: { readonly workspaceId: WorkspaceId; readonly signature: string } | undefined;
  let watchQueue: Promise<unknown> = Promise.resolve();
  let showingAllLocations = false;
  let connectionLost = false;

  // The server drops the watches of a client it lost, and changes went unheard meanwhile.
  const unsubscribeConnection = shellState.client.connection.subscribe((status) => {
    if (status === 'reconnecting') connectionLost = true;
    if (status !== 'open' || !connectionLost) return;
    connectionLost = false;
    refreshDirectoryTree();
    m.redraw();
  });

  function activeTerminalTabKey(): string | undefined {
    const active = core.activeDirectory();
    return active === undefined ? undefined : core.activeTabKey(active.paneId);
  }

  function allLocations(): boolean {
    return ui(shellState).currentSettings?.directoryTree.allLocations === true;
  }

  /** What the tree shows: the active pane's root, or the all-locations groups. */
  function treeRoots(): TreeNodeInput | readonly TreeNodeInput[] | undefined {
    if (allLocations()) {
      const workspace = ui(shellState).workspace;
      return allLocationGroups({
        favourites: ui(shellState).currentSettings?.favouriteLocations ?? [],
        volumes: environment(shellState).volumes,
        connections: environment(shellState).connections,
        openLocations: Object.values(workspace?.panesById ?? {}).flatMap((pane) =>
          Object.values(pane.tabsById).map((tab) => tab.location),
        ),
      });
    }
    const location = ui(shellState).treeRootLocation;
    return location === undefined ? undefined : { location, name: treeRootName(location) };
  }

  function visibleRows(): readonly FlatTreeNode[] {
    const roots = treeRoots();
    return roots === undefined ? [] : flattenVisibleTree(roots, ui(shellState).treeState);
  }

  function errorText(error: unknown): string {
    return error instanceof Error ? error.message : t('tree', 'unableToLoad');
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
        parked.delete(location.uri);
        setUi(
          shellState,
          'treeState',
          withChildren(ui(shellState).treeState, location.uri, children),
        );
        m.redraw();
      })
      .catch((error: unknown) => {
        if (generation !== shellState.treeLoadGeneration) return;
        parked.add(location.uri);
        setUi(
          shellState,
          'treeState',
          withError(ui(shellState).treeState, location.uri, errorText(error)),
        );
        m.redraw();
      });
  }

  function forgetRemovedChildren(uri: string, children: readonly EntrySummary[]): void {
    const current = new Set(children.map((child) => child.location.uri));
    for (const { location } of ui(shellState).treeState.childrenByUri[uri] ?? []) {
      if (current.has(location.uri)) continue;
      for (const kept of parked) {
        if (kept === location.uri || isBelow(kept, location.uri)) parked.delete(kept);
      }
    }
  }

  /** Lists an already-listed folder again, keeping what is on screen until the answer is in. */
  function reloadTreeNode(location: Location): void {
    const { uri } = location;
    const sequence = (reloads.get(uri) ?? 0) + 1;
    reloads.set(uri, sequence);
    const generation = shellState.treeLoadGeneration;
    const stale = (): boolean =>
      generation !== shellState.treeLoadGeneration || reloads.get(uri) !== sequence;
    shellState.client
      .listDirectoryChildren(location, false)
      .then((children) => {
        if (stale()) return;
        forgetRemovedChildren(uri, children);
        setUi(
          shellState,
          'treeState',
          withRefreshedChildren(ui(shellState).treeState, uri, children),
        );
        m.redraw();
      })
      .catch((error: unknown) => {
        if (stale()) return;
        if (ui(shellState).treeState.expanded.has(uri)) parked.add(uri);
        const failed = withError(ui(shellState).treeState, uri, errorText(error));
        const { [uri]: _gone, ...childrenByUri } = failed.childrenByUri;
        setUi(shellState, 'treeState', { ...failed, childrenByUri });
        m.redraw();
      });
  }

  /** Opens a folder, with whatever stayed remembered below it. */
  function openTreeNode(location: Location): void {
    const { uri } = location;
    const state = ui(shellState).treeState;
    const reopened = !state.expanded.has(uri);
    const returning = [...parked].filter((kept) => isBelow(kept, uri));
    for (const kept of [uri, ...returning]) parked.delete(kept);
    setUi(shellState, 'treeState', {
      ...state,
      expanded: new Set([...state.expanded, uri, ...returning]),
    });
    // A group's members are already known.
    if (location.providerId === TREE_GROUP_PROVIDER) return;
    // A closed folder is not watched, so what was listed before may be out of date.
    if (reopened && uri in state.childrenByUri) reloadTreeNode(location);
    else ensureTreeChildrenLoaded(location);
  }

  /** A watched folder's subfolders changed. */
  function directoryChanged(location: Location): void {
    if (!ui(shellState).treeSidebarOpen) return;
    if (location.uri in ui(shellState).treeState.childrenByUri) reloadTreeNode(location);
  }

  function refreshDirectoryTree(): void {
    if (!ui(shellState).treeSidebarOpen) return;
    // The backend may have restarted, so the watches are sent again.
    if (watched !== undefined) watched = { ...watched, signature: '' };
    const open = new Map(
      visibleRows()
        .filter((row) => row.expanded && !row.group)
        .map((row) => [row.location.uri, row.location]),
    );
    const state = ui(shellState).treeState;
    setUi(shellState, 'treeState', {
      ...state,
      childrenByUri: Object.fromEntries(
        Object.entries(state.childrenByUri).filter(([uri]) => open.has(uri)),
      ),
      errorByUri: {},
    });
    for (const location of open.values()) {
      if (location.uri in state.childrenByUri) reloadTreeNode(location);
      else ensureTreeChildrenLoaded(location);
    }
  }

  function sendWatches(rows: readonly FlatTreeNode[]): void {
    const workspaceId = ui(shellState).workspace?.id;
    if (workspaceId === undefined) return;
    const locations = [
      ...new Map(
        rows
          .filter((row) => row.expanded && !row.group && row.hasChildren !== undefined)
          .map((row) => [row.location.uri, row.location]),
      ).values(),
    ];
    const send = (workspace: WorkspaceId, wanted: readonly Location[]): void => {
      watchQueue = watchQueue
        .then(() =>
          shellState.client.setDirectoryWatches({ workspaceId: workspace, locations: wanted }),
        )
        // Without watches the tree still refreshes after operations.
        .catch(() => undefined);
    };
    if (watched !== undefined && watched.workspaceId !== workspaceId) {
      send(watched.workspaceId, []);
      watched = undefined;
    }
    if (watched === undefined && locations.length === 0) return;
    const signature = JSON.stringify(locations.map((location) => location.uri).sort());
    if (watched?.signature === signature) return;
    watched = locations.length === 0 ? undefined : { workspaceId, signature };
    send(workspaceId, locations);
  }

  function expansionKey(): string | undefined {
    return allLocations() ? ALL_LOCATIONS_KEY : ui(shellState).treeRootLocation?.uri;
  }

  /** Opens what was open the last time this root was shown. */
  function restoreExpansion(): void {
    const settings = ui(shellState).currentSettings;
    const key = expansionKey();
    if (settings === undefined || key === undefined || key === restoredKey) return;
    restoredKey = key;
    const uris = remembered.get(key) ?? rememberedUris(settings.directoryTree.expanded, key);
    remembered.set(key, uris);
    // The all-locations tree shows remote folders nobody asked to connect to yet.
    const open = uris.filter((uri) => key !== ALL_LOCATIONS_KEY || !isRemoteUri(uri));
    for (const uri of uris) {
      if (open.includes(uri)) parked.delete(uri);
      else parked.add(uri);
    }
    const state = ui(shellState).treeState;
    setUi(shellState, 'treeState', { ...state, expanded: new Set([...state.expanded, ...open]) });
  }

  function saveExpansion(): void {
    persistTimer = undefined;
    const changed = [...unsaved];
    unsaved.clear();
    void core
      .updateSettings((settings) => ({
        ...settings,
        directoryTree: {
          ...settings.directoryTree,
          expanded: changed.reduce(
            (list, key) => withRememberedUris(list, key, new Set(remembered.get(key))),
            [...settings.directoryTree.expanded],
          ),
        },
      }))
      .catch(() => undefined);
  }

  function rememberExpansion(): void {
    if (restoredKey === undefined || restoredKey !== expansionKey()) return;
    const kept = (remembered.get(restoredKey) ?? []).filter((uri) => parked.has(uri));
    const uris = expansionToSave(new Set([...ui(shellState).treeState.expanded, ...kept]));
    if (JSON.stringify(uris) === JSON.stringify(remembered.get(restoredKey))) return;
    remembered.set(restoredKey, uris);
    unsaved.add(restoredKey);
    clearTimeout(persistTimer);
    persistTimer = setTimeout(saveExpansion, PERSIST_DELAY_MS);
  }

  function resetTreeState(): void {
    shellState.treeLoadGeneration += 1;
    restoredKey = undefined;
    setUi(shellState, 'treeState', createTreeChildrenState());
  }

  /** Brings the tree up to date with the application state; run on every redraw. */
  function reconcileDirectoryTree(): void {
    if (!ui(shellState).treeSidebarOpen) {
      sendWatches([]);
      return;
    }
    if (allLocations() !== showingAllLocations) {
      showingAllLocations = allLocations();
      resetTreeState();
      setUi(shellState, 'treeSyncedLocationUri', undefined);
      if (showingAllLocations) void shellState.workspaceController?.loadVolumes();
    }
    syncDirectoryTreeToActiveLocation();
    restoreExpansion();
    for (const row of visibleRows()) {
      if (row.expanded && !row.group && row.error === undefined) {
        ensureTreeChildrenLoaded(row.location);
      }
    }
    sendWatches(visibleRows());
    rememberExpansion();
  }

  function toggleAllLocations(): void {
    void core
      .updateSettings((settings) => ({
        ...settings,
        directoryTree: {
          ...settings.directoryTree,
          allLocations: !settings.directoryTree.allLocations,
        },
      }))
      .catch(() => undefined);
  }

  function disposeDirectoryTree(): void {
    unsubscribeConnection();
    if (persistTimer === undefined) return;
    clearTimeout(persistTimer);
    saveExpansion();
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
    if (!ui(shellState).treeState.expanded.has(location.uri)) {
      openTreeNode(location);
      return;
    }
    parked.delete(location.uri);
    setUi(shellState, 'treeState', withExpanded(ui(shellState).treeState, location.uri, false));
  }

  function syncDirectoryTreeToActiveLocation(): void {
    const active = core.activeDirectory();
    if (active === undefined || active.location.uri === ui(shellState).treeSyncedLocationUri)
      return;
    setUi(shellState, 'treeSyncedLocationUri', active.location.uri);
    const root = rootLocationFor(active.location);
    const currentRoot = ui(shellState).treeRootLocation;
    if (currentRoot === undefined || currentRoot.uri !== root.uri) {
      setUi(shellState, 'treeRootLocation', root);
      // The all-locations tree does not depend on the active pane's root.
      if (!allLocations()) resetTreeState();
    }
    if (allLocations()) return;
    // `ancestorChain` excludes `root` itself (a direct child of root yields an empty chain), but
    // the root row still must be expanded for that child to appear at all - so expand+load it
    // explicitly whenever the active location is anywhere below it.
    if (active.location.uri !== root.uri) openTreeNode(root);
    for (const ancestor of ancestorChain(root, active.location)) openTreeNode(ancestor);
  }

  function toggleDirectoryTree(): void {
    setUi(shellState, 'treeSidebarOpen', !ui(shellState).treeSidebarOpen);
    if (ui(shellState).treeSidebarOpen) {
      syncDirectoryTreeToActiveLocation();
      // Nothing was watched while the tree was closed.
      refreshDirectoryTree();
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
    treeRoots,
    directoryChanged,
    refreshDirectoryTree,
    reconcileDirectoryTree,
    toggleAllLocations,
    disposeDirectoryTree,
    treeDropWritable,
    dropOnTree,
    toggleTreeNode,
    syncDirectoryTreeToActiveLocation,
    toggleDirectoryTree,
  };
}
