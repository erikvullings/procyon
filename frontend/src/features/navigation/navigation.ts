import type { FileManagerClient } from '../../api/client/file-manager-client.ts';
import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import { errorText, t } from '../../i18n';
import type {
  ArchiveScan,
  DirectorySnapshot,
  EntrySummary,
  ListDirectoryRequest,
  LoadingState,
  Location,
  PaneId,
  TabId,
  TabProjection,
  VolumeCapacity,
  WorkspaceCommand,
  WorkspaceProjection,
} from '../../models';
import type { OperationId } from '../../models/ids';
import { perfEnd, perfEndAfterPaint, perfMarkOnce, perfStart } from '../../utilities/perf';
import {
  isVaultListing,
  isVaultRoot,
  unlockedLocationOf,
  vaultFolderOf,
} from '../encrypted-folders/vault-names';
import { dispatchWorkspaceCommand } from '../workspace/dispatch-workspace-command';
import { remoteArchiveOf } from './archive-location';

/** Client surface required by directory navigation. */
export type NavigationClient = Pick<
  WorkspaceClient,
  'dispatchWorkspaceCommand' | 'getWorkspace' | 'listDirectory' | 'navigatePane'
> &
  Partial<Pick<FileManagerClient, 'cancelOperation'>>;

/** Renderable directory state for one pane, including paging information. */
export interface PaneDirectoryView {
  readonly state: LoadingState;
  /** Passes now reading a file of the shown archive. */
  readonly readingArchive?: readonly ArchiveScan[] | undefined;
  readonly entries: readonly EntrySummary[];
  readonly location?: Location;
  readonly writable?: boolean;
  readonly requestId?: string;
  readonly revision?: number;
  readonly hasMore: boolean;
  readonly continuationToken?: string;
  /** Total entries in the directory, known from the first page's response even before all pages load. */
  readonly totalKnownEntries?: number;
  /** Combined byte size of every file/symlink entry, known from the first page's response. */
  readonly totalKnownSize?: number;
  /** Number of file/symlink entries (directories excluded), known from the first page's response. */
  readonly totalKnownFileCount?: number;
  /** Backing volume's total/available capacity, when known (task 0096). */
  readonly volumeCapacity?: VolumeCapacity;
  /** The folder's view was restored from the user's remembered choice (task 0270). */
  readonly viewRemembered?: boolean;
}

/** Integration callbacks kept outside the navigation module. */
export interface NavigationControllerOptions {
  getHiddenVisibility?(location: Location): boolean | undefined;
  readonly client: NavigationClient;
  readonly getWorkspace: () => WorkspaceProjection | undefined;
  readonly replaceWorkspace: (workspace: WorkspaceProjection) => void;
  /** Called after a location has been successfully opened through navigation history. */
  readonly onLocationVisited?: (workspaceId: string, location: Location) => void;
  /** A locked vault's folder was entered: the pane stays put and the person is asked to unlock. */
  readonly onLockedVault?: (paneId: PaneId, folder: Location) => void;
  /** Called when a requested location cannot be opened. */
  readonly onLocationUnavailable?: (workspaceId: string, location: Location) => void;
  /** Prompts for a session-only archive password; resolves false when cancelled. */
  readonly requestArchivePassword?: (location: Location, invalid: boolean) => Promise<boolean>;
  /**
   * Whether the git-status column is currently visible. The backend never computes git
   * working-tree status (a `git2` walk that can be expensive on a large repository) when this
   * is `false`, so most listings pay nothing for it at all. Omit to always send `false`
   * (the column's own default).
   */
  readonly getShowGitStatusColumn?: () => boolean;
  /**
   * `preferredCursorName`, when set, is the entry name the pane's cursor
   * should land on instead of the listing's first entry (e.g. the child
   * directory just navigated away from via `parent()`).
   */
  readonly updatePane: (
    paneId: PaneId,
    tabId: TabId,
    view: PaneDirectoryView,
    preferredCursorName?: string,
  ) => void;
}

/** Public navigation operations consumed by pane and workspace input handlers. */
export interface NavigationController {
  /**
   * Reloads the pane's active tab. `background: true` marks the call as an opportunistic
   * refresh (e.g. triggered by a filesystem-watch delta) rather than a user-requested reload:
   * it's skipped entirely while an explicit `navigate()`/`parent()`/`back()`/`forward()` is
   * still in flight for the same tab, so it can never silently discard that navigation's own
   * snapshot fetch (see fm-search results not appearing after navigating to `search://`).
   */
  load(
    paneId: PaneId,
    options?: {
      readonly background?: boolean;
      /**
       * An authoritative first page already delivered by the backend (a `reset` delta). Skips the
       * initial list call - which would make the backend re-list and re-sort the whole directory -
       * and only re-hydrates the later pages from the backend's cached listing.
       */
      readonly firstSnapshot?: DirectorySnapshot;
      /** Finish loading a completed virtual listing without waiting for scrolling. */
      readonly allPages?: boolean;
    },
  ): Promise<void>;
  navigate(
    paneId: PaneId,
    location: Location,
    preferredCursorName?: string,
    options?: { readonly preserveCurrentOnError?: boolean },
  ): Promise<void>;
  parent(paneId: PaneId): Promise<void>;
  back(paneId: PaneId): Promise<void>;
  forward(paneId: PaneId): Promise<void>;
  retry(paneId: PaneId): Promise<void>;
  loadNextPage(paneId: PaneId): Promise<void>;
  /** Loads every remaining page for the pane's current directory (e.g. before jumping to the last entry). */
  loadAllPages(paneId: PaneId): Promise<void>;
  /**
   * Replaces the active tab's cached view with an authoritative externally delivered snapshot.
   * Returns false when the snapshot no longer belongs to that tab or an explicit navigation is
   * already replacing it.
   */
  applySnapshot(paneId: PaneId, snapshot: DirectorySnapshot): boolean;
  /** Cancels a specific tab's in-flight request, e.g. because it just became hidden. */
  abort(paneId: PaneId, tabId: TabId): void;
  /**
   * Shows how far a pass through a remote archive has come: on the pane waiting for that
   * listing, or else on a pane showing the archive one of whose files is being read.
   */
  applyArchiveScan(location: Location, scan: ArchiveScan, done: boolean): void;
  /** Gives up on the listing the pane's active tab is waiting for. */
  cancelLoading(paneId: PaneId): Promise<void>;
  /** Stops reading files of the archive the pane's active tab shows. */
  cancelReading(paneId: PaneId): Promise<void>;
  /** Re-keys a tab's cached directory view after it moves between panes. */
  moveTab(sourcePaneId: PaneId, targetPaneId: PaneId, tabId: TabId): void;
  dispose(): void;
}

/** Distinguishes an explicit navigation (push/back/forward/parent) from a plain reload/refresh. */
type RequestKind = 'navigate' | 'load' | 'hydrate';

interface ActiveRequest {
  readonly id: string;
  readonly controller: AbortController;
  readonly kind: RequestKind;
  /** The location being listed, which the tab may not have arrived at yet. */
  destination?: Location | undefined;
}

/** Tauri's `invoke` rejects with the serialized `ApplicationErrorDto` rather than an `Error`,
 * so a plain object carrying a `message` must not collapse into the generic fallback. */
function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === 'object' && error !== null) {
    const { message } = error as { readonly message?: unknown };
    if (typeof message === 'string' && message.length > 0) return errorText(error);
  }
  return t('tree', 'unableToLoad');
}

export function applicationErrorCode(error: unknown): string | undefined {
  if (typeof error !== 'object' || error === null) return undefined;
  const code = (error as { readonly code?: unknown }).code;
  return typeof code === 'string' ? code : undefined;
}

/** Whether a view change alters what the backend returns for a listing (not mere presentation). */
export function listingOptionsChanged(
  before: TabProjection['view'],
  after: TabProjection['view'],
): boolean {
  return (
    JSON.stringify(before.sort) !== JSON.stringify(after.sort) ||
    before.showHidden !== after.showHidden ||
    before.foldersFirst !== after.foldersFirst
  );
}

function isRetryableNavigationError(error: unknown): boolean {
  const code = applicationErrorCode(error);
  return (
    code === 'platformOperationFailed' || code === 'providerUnavailable' || code === 'internal'
  );
}

/**
 * Consecutive background-refresh failures a tab absorbs silently (e.g. an SSH connection
 * dropping over VPN while the pane is idle) before the error is actually shown to the user.
 * Each attempt is retried with `BACKGROUND_RETRY_BACKOFF_MS` backoff; a success at any point
 * resets the count without disturbing the currently-published view.
 */
const BACKGROUND_RETRY_THRESHOLD = 3;
const BACKGROUND_RETRY_BACKOFF_MS = [500, 1500, 3000];

function activeTab(workspace: WorkspaceProjection, paneId: PaneId) {
  const pane = workspace.panesById[paneId];
  return pane?.tabsById[pane.activeTabId];
}

/** Returns a provider-preserving lexical parent; roots map to themselves. */
/** What the parent listing shows for `location`: a vault is listed as its folder. */
function childOfParent(location: Location): Location {
  return (isVaultRoot(location.uri) ? vaultFolderOf(location.uri) : undefined) ?? location;
}

export function parentLocation(location: Location): Location {
  const vaultFolder = isVaultRoot(location.uri) ? vaultFolderOf(location.uri) : undefined;
  if (vaultFolder !== undefined) return parentLocation(vaultFolder);
  try {
    if (location.providerId === 'archive' && location.uri.startsWith('archive://')) {
      const [outer = '', ...layers] = location.uri.slice('archive://'.length).split('!');
      const last = layers.length - 1;
      if (last >= 0) {
        const inner = (layers[last] ?? '').replace(/^\/+|\/+$/g, '');
        if (inner.length > 0) {
          const finalSeparator = inner.lastIndexOf('/');
          const parentInner = finalSeparator < 0 ? '' : inner.slice(0, finalSeparator);
          const prefix = [outer, ...layers.slice(0, last)].join('!');
          return { providerId: 'archive', uri: `archive://${prefix}!/${parentInner}` };
        }
        if (last === 0) {
          return parentLocation(
            remoteArchiveOf(location.uri)?.file ?? { providerId: 'local', uri: `file://${outer}` },
          );
        }
        // The root of a nested archive: step out to the folder holding the archive entry.
        const container = (layers[last - 1] ?? '').replace(/^\/+|\/+$/g, '');
        const containerSeparator = container.lastIndexOf('/');
        const containerParent =
          containerSeparator < 0 ? '' : container.slice(0, containerSeparator);
        const prefix = [outer, ...layers.slice(0, last - 1)].join('!');
        return { providerId: 'archive', uri: `archive://${prefix}!/${containerParent}` };
      }
    }
    const url = new URL(location.uri);
    const path = url.pathname;
    if (path === '/' || path.length === 0) {
      return location;
    }
    const trimmed = path.replace(/\/+$/, '');
    const finalSeparator = trimmed.lastIndexOf('/');
    url.pathname = finalSeparator <= 0 ? '/' : trimmed.slice(0, finalSeparator);
    return { ...location, uri: url.toString() };
  } catch {
    return location;
  }
}

/** Returns the final path segment (decoded) of a location, e.g. for cursor restoration after `..`. */
export function lastPathSegment(location: Location): string | undefined {
  try {
    if (location.providerId === 'archive' && location.uri.startsWith('archive://')) {
      const [outer = '', ...layers] = location.uri.slice('archive://'.length).split('!');
      for (const layer of [...layers].reverse()) {
        const inner = layer.replace(/^\/+|\/+$/g, '');
        if (inner.length > 0) return decodeURIComponent(inner.slice(inner.lastIndexOf('/') + 1));
      }
      const file = remoteArchiveOf(location.uri)?.file;
      if (file !== undefined) return lastPathSegment(file);
      return decodeURIComponent(outer.slice(outer.lastIndexOf('/') + 1));
    }
    const path = new URL(location.uri).pathname.replace(/\/+$/, '');
    const finalSeparator = path.lastIndexOf('/');
    const segment = finalSeparator < 0 ? path : path.slice(finalSeparator + 1);
    return segment.length === 0 ? undefined : decodeURIComponent(segment);
  } catch {
    return undefined;
  }
}

/** Isolates cancellable requests and cached views per tab, not merely per pane. */
function tabKey(paneId: PaneId, tabId: TabId): string {
  return `${paneId}:${tabId}`;
}

/** The pane and tab a {@link tabKey} was made of. */
function tabOfKey(key: string): readonly [PaneId, TabId] {
  return key.split(':') as [PaneId, TabId];
}

/** Coordinates workspace history and cancellable directory requests per (pane, tab). */
export function createNavigationController(
  options: NavigationControllerOptions,
): NavigationController {
  const activeRequests = new Map<string, ActiveRequest>();
  const paneViews = new Map<string, PaneDirectoryView>();
  // Dedupes concurrent `loadNextPage` calls for the same tab (e.g. repeated `onEndReached`
  // firing while scrolling) so a later call reuses the in-flight fetch instead of aborting it
  // via `begin()` and restarting from scratch — otherwise a fast scroll can cancel-and-restart
  // the fetch forever, so it never completes.
  const pendingNextPage = new Map<string, Promise<void>>();
  // Tabs whose background refresh (or pushed snapshot) was dropped because a navigation was in
  // flight. The backend already folded that change into its own state and will not announce it
  // again, so the navigation's possibly older snapshot must be revalidated once it has landed.
  const deferredReloads = new Set<string>();
  // Consecutive background-load failures per tab, and any pending silent-retry timer for it.
  // Cleared on success or on `dispose()`; see `BACKGROUND_RETRY_THRESHOLD`.
  const backgroundFailureCounts = new Map<string, number>();
  const backgroundRetryTimers = new Map<string, ReturnType<typeof setTimeout>>();
  // macOS may present one privacy prompt per concurrent access to a protected folder. Keep only
  // identical locations sequential; unrelated local and remote panes still load in parallel.
  const locationAccessTails = new Map<
    string,
    { readonly paneId: PaneId; readonly completion: Promise<void> }
  >();

  async function withSerializedLocationAccess<T>(
    location: Location,
    paneId: PaneId,
    access: () => Promise<T>,
  ): Promise<T> {
    const key = `${location.providerId}:${location.uri}`;
    const previous = locationAccessTails.get(key);
    let release = (): void => undefined;
    const current = new Promise<void>((resolve) => {
      release = resolve;
    });
    const currentAccess = { paneId, completion: current };
    locationAccessTails.set(key, currentAccess);
    if (previous !== undefined && previous.paneId !== paneId) await previous.completion;
    try {
      return await access();
    } finally {
      release();
      if (locationAccessTails.get(key) === currentAccess) locationAccessTails.delete(key);
    }
  }

  function listDirectory(
    request: ListDirectoryRequest,
    signal: AbortSignal,
  ): Promise<DirectorySnapshot> {
    const started = perfStart();
    return withSerializedLocationAccess(request.location, request.paneId, () =>
      options.client.listDirectory(request, signal),
    ).then((snapshot) => {
      perfEnd('list-ipc', started, {
        paged: request.continuationToken !== undefined,
        entries: snapshot.entries.length,
        total: snapshot.totalKnownEntries,
      });
      return snapshot;
    });
  }

  function clearBackgroundRetry(key: string): void {
    const timer = backgroundRetryTimers.get(key);
    if (timer !== undefined) {
      clearTimeout(timer);
      backgroundRetryTimers.delete(key);
    }
  }

  async function withArchiveCredential<T>(
    location: Location,
    operation: () => Promise<T>,
  ): Promise<T> {
    for (;;) {
      try {
        return await operation();
      } catch (error: unknown) {
        const code = applicationErrorCode(error);
        if (
          location.providerId !== 'archive' ||
          options.requestArchivePassword === undefined ||
          (code !== 'credentialRequired' && code !== 'invalidCredential') ||
          !(await options.requestArchivePassword(location, code === 'invalidCredential'))
        ) {
          throw error;
        }
      }
    }
  }

  function begin(
    paneId: PaneId,
    tabId: TabId,
    kind: RequestKind,
    destination?: Location,
  ): ActiveRequest {
    const key = tabKey(paneId, tabId);
    activeRequests.get(key)?.controller.abort();
    clearBackgroundRetry(key);
    const request = {
      id: crypto.randomUUID(),
      controller: new AbortController(),
      kind,
      destination,
    };
    activeRequests.set(key, request);
    return request;
  }

  function isCurrent(paneId: PaneId, tabId: TabId, request: ActiveRequest): boolean {
    const key = tabKey(paneId, tabId);
    return activeRequests.get(key)?.id === request.id && !request.controller.signal.aborted;
  }

  function finish(paneId: PaneId, tabId: TabId, request: ActiveRequest): void {
    const key = tabKey(paneId, tabId);
    if (activeRequests.get(key)?.id === request.id) activeRequests.delete(key);
  }

  function publish(
    paneId: PaneId,
    tabId: TabId,
    view: PaneDirectoryView,
    preferredCursorName?: string,
  ): void {
    paneViews.set(tabKey(paneId, tabId), view);
    options.updatePane(paneId, tabId, view, preferredCursorName);
  }

  function applySnapshot(paneId: PaneId, snapshot: DirectorySnapshot): boolean {
    const workspace = options.getWorkspace();
    const tab = workspace === undefined ? undefined : activeTab(workspace, paneId);
    if (
      tab === undefined ||
      snapshot.paneId !== paneId ||
      snapshot.location.providerId !== tab.location.providerId ||
      snapshot.location.uri !== tab.location.uri
    ) {
      return false;
    }
    const key = tabKey(paneId, tab.id);
    const current = paneViews.get(key);
    if (
      (current?.location !== undefined &&
        (current.location.providerId !== snapshot.location.providerId ||
          current.location.uri !== snapshot.location.uri)) ||
      (current?.revision !== undefined && snapshot.revision <= current.revision)
    ) {
      return false;
    }
    const inFlight = activeRequests.get(key);
    if (inFlight?.kind === 'navigate') {
      deferredReloads.add(key);
      return false;
    }
    inFlight?.controller.abort();
    activeRequests.delete(key);
    pendingNextPage.delete(key);
    backgroundFailureCounts.delete(key);
    clearBackgroundRetry(key);
    publish(paneId, tab.id, viewFromSnapshot(snapshot, snapshot.entries, current));
    return true;
  }

  function loadingView(
    paneId: PaneId,
    tabId: TabId,
    request: ActiveRequest,
    fallbackLocation: Location,
  ): PaneDirectoryView {
    const current = paneViews.get(tabKey(paneId, tabId));
    return {
      state: { type: 'loading' },
      entries: current?.entries ?? [],
      location: current?.location ?? fallbackLocation,
      requestId: request.id,
      hasMore: false,
    };
  }

  function requestFor(
    workspace: WorkspaceProjection,
    paneId: PaneId,
    requestId: string,
    location: Location,
    tab: TabProjection | undefined,
    continuationToken?: string,
  ): ListDirectoryRequest {
    return {
      workspaceId: workspace.id,
      paneId,
      requestId,
      location,
      ...(continuationToken === undefined ? {} : { continuationToken }),
      ...viewOptionsFor(location, tab),
    };
  }

  /**
   * The subset of a tab's view (`sort`/`showHidden`/`foldersFirst`/`showGitStatus`) that should
   * be carried over into a fresh listing/navigation request, so pushing a new location - e.g.
   * via a favourite, breadcrumb, or opening a subfolder - doesn't silently reset the tab back to
   * backend default view settings.
   */
  function viewOptionsFor(
    location: Location,
    tab: TabProjection | undefined,
  ): Pick<ListDirectoryRequest, 'sort' | 'showHidden' | 'foldersFirst' | 'showGitStatus'> {
    const showHidden = options.getHiddenVisibility?.(location) ?? tab?.view.showHidden;
    return {
      ...(showHidden === undefined ? {} : { showHidden }),
      ...(tab?.view.sort === undefined ? {} : { sort: tab.view.sort }),
      ...(tab === undefined ? {} : { foldersFirst: tab.view.foldersFirst }),
      showGitStatus: options.getShowGitStatusColumn?.() ?? false,
    };
  }

  function viewFromSnapshot(
    snapshot: DirectorySnapshot,
    entries: readonly EntrySummary[] = snapshot.entries,
    previous?: PaneDirectoryView,
  ): PaneDirectoryView {
    // Watcher-pushed snapshots (directory.delta "reset") are not enriched with the volume's
    // capacity; keep the last known value for the same location instead of dropping it.
    const volumeCapacity =
      snapshot.volumeCapacity ??
      (previous?.location?.providerId === snapshot.location.providerId &&
      previous.location.uri === snapshot.location.uri
        ? previous.volumeCapacity
        : undefined);
    return {
      state: snapshot.loadingState,
      entries,
      location: snapshot.location,
      writable: snapshot.writable,
      requestId: snapshot.requestId,
      revision: snapshot.revision,
      hasMore: snapshot.hasMore,
      ...(snapshot.continuationToken === undefined
        ? {}
        : { continuationToken: snapshot.continuationToken }),
      ...(snapshot.totalKnownEntries === undefined
        ? {}
        : { totalKnownEntries: snapshot.totalKnownEntries }),
      ...(snapshot.totalKnownSize === undefined ? {} : { totalKnownSize: snapshot.totalKnownSize }),
      ...(snapshot.totalKnownFileCount === undefined
        ? {}
        : { totalKnownFileCount: snapshot.totalKnownFileCount }),
      ...(volumeCapacity === undefined ? {} : { volumeCapacity }),
      ...(snapshot.viewRemembered === true ? { viewRemembered: true } : {}),
    };
  }

  async function hydrateBackgroundSnapshot(
    workspace: WorkspaceProjection,
    paneId: PaneId,
    tab: TabProjection,
    request: ActiveRequest,
    firstSnapshot: DirectorySnapshot,
    minEntries: number,
  ): Promise<DirectorySnapshot> {
    const mergedEntries = [...firstSnapshot.entries];
    let hydratedSnapshot = firstSnapshot;
    let continuationToken = firstSnapshot.continuationToken;
    while (
      isCurrent(paneId, tab.id, request) &&
      hydratedSnapshot.hasMore &&
      continuationToken !== undefined &&
      mergedEntries.length < minEntries
    ) {
      const nextSnapshot = await listDirectory(
        requestFor(
          workspace,
          paneId,
          request.id,
          hydratedSnapshot.location,
          tab,
          continuationToken,
        ),
        request.controller.signal,
      );
      for (const entry of nextSnapshot.entries) mergedEntries.push(entry);
      hydratedSnapshot = nextSnapshot;
      continuationToken = nextSnapshot.continuationToken;
    }
    if (mergedEntries.length === firstSnapshot.entries.length) {
      return firstSnapshot;
    }
    return { ...hydratedSnapshot, entries: mergedEntries };
  }

  async function load(
    paneId: PaneId,
    loadOptions?: {
      readonly background?: boolean;
      readonly allPages?: boolean;
      readonly firstSnapshot?: DirectorySnapshot;
    },
  ): Promise<void> {
    const workspace = options.getWorkspace();
    const tab = workspace === undefined ? undefined : activeTab(workspace, paneId);
    if (workspace === undefined || tab === undefined) {
      return;
    }
    const current = paneViews.get(tabKey(paneId, tab.id));
    if (loadOptions?.background) {
      const inFlight = activeRequests.get(tabKey(paneId, tab.id));
      // A background refresh (filesystem-watch delta) must never preempt an explicit navigation
      // that's already in flight for this tab: `begin()` aborts unconditionally, and doing so here
      // would silently discard the navigation's own snapshot fetch with no error and no retry -
      // e.g. a `directory.delta` for the pane's old location racing a search-results `navigate()`.
      if (
        inFlight !== undefined &&
        inFlight.kind === 'navigate' &&
        !inFlight.controller.signal.aborted
      ) {
        deferredReloads.add(tabKey(paneId, tab.id));
        return;
      }
    }
    const request = begin(paneId, tab.id, loadOptions?.allPages ? 'hydrate' : 'load', tab.location);
    const loadStarted = perfStart();
    if (!loadOptions?.background) {
      publish(paneId, tab.id, loadingView(paneId, tab.id, request, tab.location));
    }
    try {
      let snapshot =
        loadOptions?.firstSnapshot !== undefined
          ? { ...loadOptions.firstSnapshot, requestId: request.id }
          : await withArchiveCredential(tab.location, () =>
              listDirectory(
                requestFor(workspace, paneId, request.id, tab.location, tab),
                request.controller.signal,
              ),
            );
      // Re-fetch every page that was already loaded, so a refresh of a large paged directory
      // doesn't drop later entries - which would prune the cursor/selection onto page one.
      const sameLocation =
        current?.location?.uri === tab.location.uri &&
        current.location.providerId === tab.location.providerId;
      const minEntries = loadOptions?.allPages
        ? Number.POSITIVE_INFINITY
        : sameLocation
          ? current.entries.length
          : 0;
      if (snapshot.hasMore && minEntries > snapshot.entries.length) {
        snapshot = await hydrateBackgroundSnapshot(
          workspace,
          paneId,
          tab,
          request,
          snapshot,
          minEntries,
        );
      }
      if (isCurrent(paneId, tab.id, request) && snapshot.requestId === request.id) {
        publish(paneId, tab.id, viewFromSnapshot(snapshot, snapshot.entries, current));
        perfMarkOnce('first-listing-published', { entries: snapshot.entries.length });
        perfEndAfterPaint('load-to-paint', loadStarted, {
          background: loadOptions?.background === true,
          reusedSnapshot: loadOptions?.firstSnapshot !== undefined,
          entries: snapshot.entries.length,
        });
      }
      const key = tabKey(paneId, tab.id);
      backgroundFailureCounts.delete(key);
      clearBackgroundRetry(key);
    } catch (error: unknown) {
      if (!isCurrent(paneId, tab.id, request)) {
        return;
      }
      if (loadOptions?.background) {
        const key = tabKey(paneId, tab.id);
        const failures = (backgroundFailureCounts.get(key) ?? 0) + 1;
        backgroundFailureCounts.set(key, failures);
        // A connection drop while the pane is merely idle (no user activity) shouldn't be
        // obvious: retry silently in the background a few times with backoff, and only fall
        // through to the visible error state once it's genuinely failed repeatedly in a row.
        if (failures <= BACKGROUND_RETRY_THRESHOLD) {
          clearBackgroundRetry(key);
          const delay =
            BACKGROUND_RETRY_BACKOFF_MS[
              Math.min(failures - 1, BACKGROUND_RETRY_BACKOFF_MS.length - 1)
            ];
          const timer = setTimeout(() => {
            backgroundRetryTimers.delete(key);
            const activeWorkspace = options.getWorkspace();
            const active =
              activeWorkspace === undefined ? undefined : activeTab(activeWorkspace, paneId);
            if (
              activeWorkspace?.id === workspace.id &&
              active?.id === tab.id &&
              active.location.uri === tab.location.uri
            ) {
              void load(paneId, {
                background: true,
                ...(loadOptions.allPages ? { allPages: true } : {}),
              });
            }
          }, delay);
          backgroundRetryTimers.set(key, timer);
          return;
        }
      }
      publish(paneId, tab.id, {
        state: { type: 'error', message: errorMessage(error) },
        entries: [],
        location: tab.location,
        requestId: request.id,
        hasMore: false,
      });
    } finally {
      finish(paneId, tab.id, request);
    }
  }

  /**
   * Pushes a folder that could not be opened into the tab's history, so its tab title and
   * breadcrumb name the failed target, retry reloads it, and back returns to the folder the user
   * came from. Returns undefined (leaving history untouched) when the command itself fails.
   */
  async function recordFailedLocation(
    workspace: WorkspaceProjection,
    paneId: PaneId,
    tab: TabProjection,
    request: ActiveRequest,
    location: Location,
  ): Promise<Location | undefined> {
    try {
      const updated = await dispatchWorkspaceCommand(
        options.client,
        {
          type: 'navigateTab',
          workspaceId: workspace.id,
          paneId,
          tabId: tab.id,
          navigationMode: 'push',
          expectedRevision: options.getWorkspace()?.revision ?? workspace.revision,
          location,
        },
        options.replaceWorkspace,
        request.controller.signal,
      );
      return activeTab(updated, paneId)?.location;
    } catch {
      return undefined;
    }
  }

  async function navigateHistory(
    paneId: PaneId,
    navigationMode: 'push' | 'back' | 'forward',
    location?: Location,
    preferredCursorName?: string,
    navigationOptions?: { readonly preserveCurrentOnError?: boolean },
  ): Promise<void> {
    const workspace = options.getWorkspace();
    const pane = workspace?.panesById[paneId];
    const tab = pane?.tabsById[pane.activeTabId];
    if (
      workspace === undefined ||
      pane === undefined ||
      tab === undefined ||
      (navigationMode === 'back' && !tab.canNavigateBack) ||
      (navigationMode === 'forward' && !tab.canNavigateForward)
    ) {
      return;
    }
    const previousView = paneViews.get(tabKey(paneId, tab.id));
    const request = begin(paneId, tab.id, 'navigate', location);
    publish(paneId, tab.id, loadingView(paneId, tab.id, request, location ?? tab.location));
    const navigatePane = async (
      currentWorkspaceId: string,
      currentPaneId: PaneId,
      currentRequestId: string,
      currentLocation: Location,
      currentTab: TabProjection,
      currentSignal: AbortSignal,
    ): Promise<DirectorySnapshot> => {
      const payload = {
        workspaceId: currentWorkspaceId,
        paneId: currentPaneId,
        requestId: currentRequestId,
        location: currentLocation,
        ...viewOptionsFor(currentLocation, currentTab),
      };
      return withSerializedLocationAccess(currentLocation, currentPaneId, async () => {
        try {
          return await options.client.navigatePane(payload, currentSignal);
        } catch (error: unknown) {
          if (currentSignal.aborted || !isRetryableNavigationError(error)) {
            throw error;
          }
          return options.client.navigatePane(payload, currentSignal);
        }
      });
    };
    let validated = location === undefined;
    try {
      // Explicit destinations are validated before mutating workspace history. A failed archive
      // open (for example an unsupported RAR-backed CBR) leaves the tab's last usable location in
      // place; a failed folder is recorded afterwards (see `recordFailedLocation`).
      const pendingSnapshot =
        location === undefined
          ? undefined
          : await withArchiveCredential(location, () =>
              navigatePane(
                workspace.id,
                paneId,
                request.id,
                location,
                tab,
                request.controller.signal,
              ),
            );
      validated = true;
      if (!isCurrent(paneId, tab.id, request)) {
        return;
      }
      // Entering a vault's folder means entering the vault, never its encrypted files.
      if (
        location !== undefined &&
        navigationMode === 'push' &&
        pendingSnapshot !== undefined &&
        isVaultListing(pendingSnapshot.entries)
      ) {
        const cleartext = unlockedLocationOf(location);
        if (cleartext !== undefined) {
          return navigateHistory(paneId, 'push', cleartext);
        }
        if (options.onLockedVault !== undefined) {
          if (previousView !== undefined) publish(paneId, tab.id, previousView);
          options.onLockedVault(paneId, location);
          return;
        }
      }
      const resolvedLocation = pendingSnapshot?.location ?? location;
      const command: WorkspaceCommand = {
        type: 'navigateTab',
        workspaceId: workspace.id,
        paneId,
        tabId: tab.id,
        navigationMode,
        expectedRevision: workspace.revision,
        ...(resolvedLocation === undefined ? {} : { location: resolvedLocation }),
      };
      // Goes through the resilient wrapper (not the raw client call) so a revision conflict
      // still resyncs the local workspace projection via `options.replaceWorkspace` even though
      // push/back/forward navigation isn't safe to silently retry — otherwise the local revision
      // is left permanently stale and every subsequent navigation command in the workspace (any
      // pane) keeps failing with the same conflict until something else happens to resync it.
      const updated = await dispatchWorkspaceCommand(
        options.client,
        command,
        options.replaceWorkspace,
        request.controller.signal,
      );
      if (!isCurrent(paneId, tab.id, request)) {
        return;
      }
      const updatedTab = activeTab(updated, paneId);
      if (updatedTab === undefined) {
        return;
      }
      request.destination = updatedTab.location;
      const snapshot =
        pendingSnapshot ??
        (await withArchiveCredential(updatedTab.location, () =>
          navigatePane(
            updated.id,
            paneId,
            request.id,
            updatedTab.location,
            updatedTab,
            request.controller.signal,
          ),
        ));
      if (isCurrent(paneId, tab.id, request) && snapshot.requestId === request.id) {
        publish(paneId, tab.id, viewFromSnapshot(snapshot), preferredCursorName);
        options.onLocationVisited?.(updated.id, updatedTab.location);
        // The backend restores a folder's remembered view when the tab arrives (task 0270),
        // but this listing was requested with the previous folder's sort and filters.
        if (listingOptionsChanged(tab.view, updatedTab.view)) {
          void load(paneId, { background: true });
        }
      }
    } catch (error: unknown) {
      if (location !== undefined) {
        options.onLocationUnavailable?.(workspace.id, location);
      }
      if (isCurrent(paneId, tab.id, request)) {
        if (navigationOptions?.preserveCurrentOnError === true) {
          if (previousView !== undefined) publish(paneId, tab.id, previousView);
          throw error;
        }
        const failedLocation =
          location !== undefined && !validated && location.providerId !== 'archive'
            ? await recordFailedLocation(workspace, paneId, tab, request, location)
            : undefined;
        if (!isCurrent(paneId, tab.id, request)) return;
        const currentTab = options.getWorkspace();
        publish(paneId, tab.id, {
          state: { type: 'error', message: errorMessage(error) },
          entries: [],
          location:
            failedLocation ??
            (currentTab === undefined ? undefined : activeTab(currentTab, paneId)?.location) ??
            tab.location,
          requestId: request.id,
          hasMore: false,
        });
      }
    } finally {
      const landed = isCurrent(paneId, tab.id, request);
      finish(paneId, tab.id, request);
      if (landed && deferredReloads.delete(tabKey(paneId, tab.id))) {
        void load(paneId, { background: true });
      }
    }
  }

  // `loadNextPageImpl`/`loadNextPage`/`loadAllPages` all take an explicit `tabId` pinned by
  // their caller (defaulting to the pane's active tab at the moment of the call) rather than
  // re-resolving `pane.activeTabId` on every invocation. Otherwise, if the user switches tabs
  // while `loadAllPages`'s loop is still awaiting a page, the next iteration would silently
  // start fetching pages for whichever tab is now active instead of stopping for the original
  // (now-hidden) tab, corrupting both tabs' entries.
  async function loadNextPageImpl(paneId: PaneId, tabId: TabId): Promise<void> {
    const workspace = options.getWorkspace();
    const tab = workspace?.panesById[paneId]?.tabsById[tabId];
    const current = paneViews.get(tabKey(paneId, tabId));
    if (
      workspace === undefined ||
      tab === undefined ||
      current?.location === undefined ||
      !current.hasMore ||
      current.continuationToken === undefined
    ) {
      return;
    }
    const request = begin(paneId, tabId, 'load');
    try {
      const snapshot = await listDirectory(
        requestFor(workspace, paneId, request.id, current.location, tab, current.continuationToken),
        request.controller.signal,
      );
      if (isCurrent(paneId, tabId, request) && snapshot.requestId === request.id) {
        publish(
          paneId,
          tabId,
          viewFromSnapshot(snapshot, [...current.entries, ...snapshot.entries], current),
        );
      }
    } catch (error: unknown) {
      if (isCurrent(paneId, tabId, request)) {
        publish(paneId, tabId, {
          ...current,
          state: { type: 'error', message: errorMessage(error) },
          requestId: request.id,
        });
      }
    } finally {
      finish(paneId, tabId, request);
    }
  }

  function loadNextPage(paneId: PaneId, tabId?: TabId): Promise<void> {
    const workspace = options.getWorkspace();
    const resolvedTabId =
      tabId ?? (workspace === undefined ? undefined : activeTab(workspace, paneId)?.id);
    if (resolvedTabId === undefined) {
      return Promise.resolve();
    }
    const key = tabKey(paneId, resolvedTabId);
    if (activeRequests.get(key)?.kind === 'hydrate') return Promise.resolve();
    const pending = pendingNextPage.get(key);
    if (pending !== undefined) {
      return pending;
    }
    const promise = loadNextPageImpl(paneId, resolvedTabId).finally(() => {
      if (pendingNextPage.get(key) === promise) pendingNextPage.delete(key);
    });
    pendingNextPage.set(key, promise);
    return promise;
  }

  async function loadAllPages(paneId: PaneId): Promise<void> {
    const workspace = options.getWorkspace();
    const tabId = workspace === undefined ? undefined : activeTab(workspace, paneId)?.id;
    if (tabId === undefined) {
      return;
    }
    for (;;) {
      // Stop (without switching targets) once the tab this was started for is no longer
      // active, e.g. the user switched tabs while pages were still loading in the background.
      const stillActive = options.getWorkspace();
      if (stillActive === undefined || activeTab(stillActive, paneId)?.id !== tabId) {
        return;
      }
      const key = tabKey(paneId, tabId);
      const current = paneViews.get(key);
      if (
        activeRequests.get(key)?.kind === 'hydrate' ||
        current === undefined ||
        !current.hasMore ||
        current.state.type === 'error'
      ) {
        return;
      }
      await loadNextPage(paneId, tabId);
    }
  }

  function applyArchiveScan(location: Location, scan: ArchiveScan, done: boolean): void {
    let listed = false;
    for (const [key, request] of activeRequests) {
      const destination = request.destination;
      const view = paneViews.get(key);
      if (
        view?.state.type !== 'loading' ||
        destination?.providerId !== location.providerId ||
        destination.uri !== location.uri
      ) {
        continue;
      }
      listed = true;
      if (done) continue;
      const [paneId, tabId] = tabOfKey(key);
      publish(paneId, tabId, { ...view, state: { type: 'loading', scan } });
    }
    if (listed || location.providerId !== 'archive') return;
    const archive = location.uri.slice(0, location.uri.indexOf('!/') + 2);
    for (const [key, view] of paneViews) {
      if (view.location?.providerId !== 'archive' || !view.location.uri.startsWith(archive)) {
        continue;
      }
      const [paneId, tabId] = tabOfKey(key);
      const others = (view.readingArchive ?? []).filter((known) => known.scanId !== scan.scanId);
      const reading = done ? others : [...others, scan];
      publish(paneId, tabId, { ...view, readingArchive: reading.length > 0 ? reading : undefined });
    }
  }

  async function cancelReading(paneId: PaneId): Promise<void> {
    const workspace = options.getWorkspace();
    const tab = workspace === undefined ? undefined : activeTab(workspace, paneId);
    if (tab === undefined) return;
    const reading = paneViews.get(tabKey(paneId, tab.id))?.readingArchive ?? [];
    // A pass that ended meanwhile is no longer known to the backend, which is fine.
    await Promise.allSettled(
      reading.map((scan) => options.client.cancelOperation?.(scan.scanId as OperationId)),
    );
  }

  async function cancelLoading(paneId: PaneId): Promise<void> {
    const workspace = options.getWorkspace();
    const tab = workspace === undefined ? undefined : activeTab(workspace, paneId);
    if (tab === undefined) return;
    const request = activeRequests.get(tabKey(paneId, tab.id));
    const destination = request?.destination ?? tab.location;
    request?.controller.abort();
    activeRequests.delete(tabKey(paneId, tab.id));
    // Listing anything else for this pane is what stops the backend's read. When the tab already
    // points at the cancelled folder, that has to be another folder: its parent.
    if (
      destination.uri === tab.location.uri &&
      destination.providerId === tab.location.providerId
    ) {
      const parent = parentLocation(tab.location);
      await navigateHistory(paneId, 'push', parent, lastPathSegment(childOfParent(tab.location)));
      return;
    }
    await load(paneId);
  }

  return {
    applyArchiveScan,
    cancelLoading,
    cancelReading,
    load,
    navigate: (paneId, location, preferredCursorName, navigationOptions) =>
      navigateHistory(paneId, 'push', location, preferredCursorName, navigationOptions),
    parent: async (paneId) => {
      const workspace = options.getWorkspace();
      const tab = workspace === undefined ? undefined : activeTab(workspace, paneId);
      if (tab === undefined) {
        return;
      }
      const parent = parentLocation(tab.location);
      if (parent.uri !== tab.location.uri) {
        await navigateHistory(paneId, 'push', parent, lastPathSegment(childOfParent(tab.location)));
      }
    },
    back: (paneId) => navigateHistory(paneId, 'back'),
    forward: (paneId) => navigateHistory(paneId, 'forward'),
    retry: load,
    loadNextPage,
    loadAllPages,
    applySnapshot,
    abort: (paneId, tabId) => {
      const key = tabKey(paneId, tabId);
      activeRequests.get(key)?.controller.abort();
      clearBackgroundRetry(key);
    },
    moveTab: (sourcePaneId, targetPaneId, tabId) => {
      if (sourcePaneId === targetPaneId) return;
      const sourceKey = tabKey(sourcePaneId, tabId);
      const targetKey = tabKey(targetPaneId, tabId);
      activeRequests.get(sourceKey)?.controller.abort();
      activeRequests.delete(sourceKey);
      clearBackgroundRetry(sourceKey);
      pendingNextPage.delete(sourceKey);
      const backgroundFailures = backgroundFailureCounts.get(sourceKey);
      if (backgroundFailures !== undefined) {
        backgroundFailureCounts.delete(sourceKey);
        backgroundFailureCounts.set(targetKey, backgroundFailures);
      }
      const view = paneViews.get(sourceKey);
      if (view !== undefined) {
        paneViews.delete(sourceKey);
        paneViews.set(targetKey, view);
      }
    },
    dispose: () => {
      for (const request of activeRequests.values()) {
        request.controller.abort();
      }
      activeRequests.clear();
      for (const timer of backgroundRetryTimers.values()) {
        clearTimeout(timer);
      }
      backgroundRetryTimers.clear();
      backgroundFailureCounts.clear();
      deferredReloads.clear();
    },
  };
}
