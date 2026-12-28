import { announce } from '../../components/live-announcer';
import { apiErrorMessage, operationEntryErrorText, operationFailureText, t } from '../../i18n';
import type {
  ArchiveScan,
  BackendEvent,
  Connection,
  ConnectionId,
  ContentMatchSummary,
  DirectoryDelta,
  Location,
  Operation,
  OperationConflict,
  OperationFailure,
  OperationId,
  PaneId,
  PluginDescriptor,
  ScanDiskUsageResult,
  SearchExecutionMode,
  SshPromptRequest,
  WorkspaceId,
  WorkspaceProjection,
  WorkspaceSummary,
} from '../../models';
import { decodeDiskUsageTree } from '../../models';
import { perfMark } from '../../utilities/perf';
import {
  type ChecksumState,
  type DuplicateState,
  withDuplicateResults,
} from '../checksums/checksum-state';
import { type ComparisonState, withComparisonBatch } from '../comparison/comparison-state';
import { upsertConnection, withoutConnection } from '../connections/connections-model';
import { createOperationAnnouncer } from '../operations/operation-announcer';
import {
  dismissOperation,
  type OperationCentreState,
  reduceOperationEvents,
  shouldAutoDismissOperation,
} from '../operations/operation-state';

const FAST_OPERATION_DISMISS_THRESHOLD_MS = 500;
const AUTO_DISMISS_DELAY_MS = 5_000;
/** The backend pushes a directory delta for affected panes right after an operation; a fallback
 * reload only runs when none arrived within this window. */
const OPERATION_REFRESH_SETTLE_MS = 400;

/** Toast text for an operation that failed or finished with entry-level errors, else undefined. */
function operationProblemMessage(
  operation: Operation,
  failure: OperationFailure | undefined,
): string | undefined {
  if (operation.state === 'failed') {
    return failure === undefined ? undefined : operationFailureText(failure);
  }
  if (operation.state !== 'completedWithWarnings') return undefined;
  const [first, ...rest] = operation.errors ?? [];
  if (first === undefined) return undefined;
  const name = decodeURIComponent(
    first.entry.location.uri.replace(/\/+$/, '').split('/').pop() ?? '',
  );
  const text = `${name}: ${operationEntryErrorText(first)}`;
  return rest.length === 0 ? text : `${text} (+${rest.length})`;
}

function shouldRefreshOnTerminalOperation(operation: Operation): boolean {
  if (operation.kind === 'search' || operation.kind === 'compare') return false;
  return (
    operation.state === 'completed' ||
    operation.state === 'completedWithWarnings' ||
    operation.state === 'failed' ||
    operation.state === 'cancelled' ||
    operation.state === 'interrupted'
  );
}

/**
 * All state and callbacks the backend event handler needs, provided by AppShell at
 * registry creation time. Keeping this interface narrow lets each handler be tested
 * with a plain mock object — no DOM, no Mithril, no real client required.
 */
/** The live values the backend event handler reads; read through `state()` at the moment of use. */
export interface BackendEventState {
  // Workspace
  readonly workspaceId: WorkspaceId | undefined;
  readonly workspaceRevision: number | undefined;
  // Operations
  readonly pendingOperationEvents: BackendEvent[];
  readonly operationFrame: number | undefined;
  readonly operations: OperationCentreState;
  readonly dismissedOperationIds: ReadonlySet<OperationId>;
  // Plugins
  readonly plugins: readonly PluginDescriptor[];
  /** Returns `currentSettings?.iconTheme`, used to re-apply the theme after a plugin update. */
  readonly currentIconThemeSetting: string | undefined;
  // Connections
  readonly connections: readonly Connection[];
  // Comparison
  readonly comparisonState: ComparisonState;
  // Checksums and duplicate detection (task 0077)
  readonly checksumState: ChecksumState;
  readonly duplicateState: DuplicateState;
  // Search
  readonly findFilesSearchId: string | undefined;
}

export interface BackendEventContext {
  state(): BackendEventState;

  replaceWorkspace(next: WorkspaceProjection): void;
  refreshWorkspaceSummaries(): void;
  setWorkspaceSummaries(summaries: readonly WorkspaceSummary[]): void;
  setWorkspaceActionError(message: string): void;
  recoverActiveWorkspace(summaries: readonly WorkspaceSummary[]): Promise<void>;
  listWorkspaces(): Promise<readonly WorkspaceSummary[]>;
  getWorkspace(id: WorkspaceId): Promise<WorkspaceProjection>;

  // Conflict
  setPendingConflict(conflict: OperationConflict): void;

  // SSH login questions (keyboard-interactive, task 0505)
  setSshPrompt(prompt: SshPromptRequest): void;
  /** Closes the dialog showing `promptId`, if it is the one open. */
  closeSshPrompt(promptId: string): void;

  pushPendingOperationEvent(event: BackendEvent): void;
  /** Returns and atomically empties the pending event queue. */
  clearPendingOperationEvents(): BackendEvent[];
  setOperationFrame(frame: number | undefined): void;
  setOperations(next: OperationCentreState): void;
  onSemanticIngestionProgress?(
    progress: Extract<BackendEvent['payload'], { type: 'semantic.ingestionProgress' }>,
  ): void;
  clearDismissedOperation(id: OperationId): void;
  scheduleAutoDismiss(id: OperationId, delayMs: number): void;
  clearOperationSourceSelections(operation: Operation): void;
  removeOperationSourcesFromSearchResults(operation: Operation): void;
  removeOperationSourcesFromDiskUsage(operation: Operation): void;
  /** An operation reached a final state; culling reads back what it wrote (task 0518). */
  operationSettled?(operation: Operation): void;
  /** Shows a transient message (toast) when an operation fails or finishes with warnings. */
  notifyOperationProblem?(message: string): void;

  // Directory
  /** Returns the current revision for the active tab in `paneId`, or `undefined` if unknown. */
  getActiveDirectoryRevision(paneId: PaneId): number | undefined;
  applyDelta(paneId: PaneId, delta: DirectoryDelta): void;
  /** A folder the directory tree watches changed. */
  directoryChanged?(location: Location): void;
  refetchAffectedPanes(
    paneId?: PaneId,
    options?: {
      readonly background?: boolean;
      readonly settleMs?: number;
      readonly force?: boolean;
    },
  ): void;

  setPlugins(plugins: readonly PluginDescriptor[]): void;
  listPlugins(): Promise<readonly PluginDescriptor[]>;
  applyIconTheme(themeId: string): void;

  setConnections(next: readonly Connection[]): void;
  getConnection(id: ConnectionId): Promise<Connection>;

  setComparisonState(next: ComparisonState): void;
  /** Selects, in both compared panes, every currently loaded entry whose comparison outcome
   * isn't `identical` (Total-Commander-style "Compare directories"). Called once a comparison
   * finishes streaming. */
  markComparisonDifferences(state: ComparisonState): void;

  setChecksumState(next: ChecksumState): void;
  setDuplicateState(next: DuplicateState): void;

  /** Returns the pane reserved for a started search before its first result is visible. */
  getFindFilesTargetPane?(searchId: string): PaneId | undefined;
  clearFindFilesTargetPane?(searchId: string): void;
  hasPendingFindFilesStart?(): boolean;
  deferSearchResultBatch?(event: BackendEvent): void;
  cacheContentMatches(uri: string, matches: readonly ContentMatchSummary[]): void;
  /** Returns IDs of panes whose active tab is showing `uri`. */
  findPanesWithUri(uri: string): readonly PaneId[];
  /** Opens the search location in its intended pane after the first result arrives. */
  revealSearchResults(searchId: string): Promise<readonly PaneId[]>;
  loadPane(paneId: PaneId, options?: { background?: boolean; allPages?: boolean }): Promise<void>;
  isDocumentHub?(locationUri: string): boolean;
  acceptDocumentHubBatch?(searchId: string, complete: boolean, cancelled: boolean): boolean;
  /**
   * Called once a search with results has finished and `paneId` has applied its final reload.
   */
  reportSearchCompletion(paneId: PaneId, searchId: string): void;
  /** Reports a completed search that never produced a result, without opening a results pane. */
  reportSearchWithoutResults(searchId: string): void;
  /** Updates a visible search tab if native indexing falls back at runtime. */
  setSearchExecutionMode?(
    searchLocationUri: string,
    mode: SearchExecutionMode,
    skippedByIgnoreRules?: number,
  ): void;

  /** Moves every pane inside a locked vault back to the vault's folder (task 0535). */
  leaveLockedFolder(location: Location, folder: Location): void;

  // Remote archive listings (task 0499)
  applyArchiveScan(location: Location, scan: ArchiveScan, done: boolean): void;

  // Disk usage
  applyDiskUsageProgress(scanId: string, result: ScanDiskUsageResult, isComplete: boolean): void;
  applyDiskUsageFinalizing(scanId: string, scannedEntries: number): void;
  applyDiskUsageFailure(scanId: string, message: string): void;

  // Redraw
  redraw(): void;
}

/**
 * Creates the backend event handler for AppShell. All handler logic that previously
 * lived in AppShell's `handleBackendEvent` closure now lives here, testable in
 * isolation via a mock {@link BackendEventContext}.
 */
function operationIdOf({ payload }: BackendEvent): readonly OperationId[] {
  if ('operationId' in payload && payload.type.startsWith('operation.')) {
    return [payload.operationId as OperationId];
  }
  return 'operation' in payload ? [payload.operation.id] : [];
}

export function createBackendEventHandler(ctx: BackendEventContext): (event: BackendEvent) => void {
  const searchesWithResults = new Set<string>();
  const revealPromises = new Map<string, Promise<readonly PaneId[]>>();
  const reloads = new Map<string, { dirty: boolean; complete: boolean }>();
  const operationAnnouncer = createOperationAnnouncer(announce);

  function revealSearch(searchId: string): Promise<readonly PaneId[]> {
    const searchUri = `search://local/${searchId}`;
    const visible = ctx.findPanesWithUri(searchUri);
    if (visible.length > 0) return Promise.resolve(visible);
    const pending = revealPromises.get(searchId);
    if (pending !== undefined) return pending;
    const reveal = ctx.revealSearchResults(searchId).finally(() => {
      revealPromises.delete(searchId);
    });
    revealPromises.set(searchId, reveal);
    return reveal;
  }

  function queueSearchReload(paneId: PaneId, searchId: string, complete: boolean): void {
    const key = `${searchId}:${paneId}`;
    const current = reloads.get(key);
    if (current !== undefined) {
      current.dirty = true;
      current.complete ||= complete;
      return;
    }
    const state = { dirty: true, complete };
    reloads.set(key, state);
    void (async () => {
      try {
        while (state.dirty) {
          state.dirty = false;
          const allPages = state.complete && ctx.isDocumentHub?.(`search://local/${searchId}`);
          if (allPages && !ctx.findPanesWithUri(`search://local/${searchId}`).includes(paneId))
            break;
          await ctx.loadPane(paneId, {
            background: !state.complete || allPages === true,
            ...(allPages ? { allPages } : {}),
          });
        }
        if (state.complete) ctx.reportSearchCompletion(paneId, searchId);
      } finally {
        reloads.delete(key);
      }
    })();
  }

  return function handleBackendEvent(event: BackendEvent): void {
    const payload = event.payload;
    if (payload.type === 'semantic.ingestionProgress') {
      ctx.onSemanticIngestionProgress?.(payload);
      ctx.redraw();
      return;
    }

    // Workspace lifecycle events refresh the switcher summary list regardless of
    // which workspace they pertain to (task 0084).
    if (
      payload.type === 'workspace.created' ||
      payload.type === 'workspace.renamed' ||
      payload.type === 'workspace.deleted'
    ) {
      ctx.refreshWorkspaceSummaries();
      if (payload.type === 'workspace.deleted' && event.workspaceId === ctx.state().workspaceId) {
        void ctx
          .listWorkspaces()
          .then((summaries) => {
            ctx.setWorkspaceSummaries(summaries);
            return ctx.recoverActiveWorkspace(summaries);
          })
          .catch((error: unknown) => {
            ctx.setWorkspaceActionError(
              error instanceof Error ? error.message : t('shell', 'unableToRecoverWorkspace'),
            );
          })
          .finally(() => ctx.redraw());
        return;
      }
    }

    if (event.workspaceId !== undefined && event.workspaceId !== ctx.state().workspaceId) return;

    if (payload.type === 'operation.conflict') {
      ctx.setPendingConflict(payload);
      ctx.redraw();
    }

    if (payload.type.startsWith('operation.')) {
      ctx.pushPendingOperationEvent(event);
      if (ctx.state().operationFrame === undefined) {
        ctx.setOperationFrame(
          requestAnimationFrame(() => {
            ctx.setOperationFrame(undefined);
            const events = ctx.clearPendingOperationEvents();
            const previous = ctx.state().operations;
            let next = reduceOperationEvents(previous, events);
            operationAnnouncer.observe(events.flatMap(operationIdOf), previous, next);
            let panesNeedRefresh = false;
            let forceRefresh = false;
            for (const [id, current] of Object.entries(next.byId) as Array<
              [OperationId, Operation | undefined]
            >) {
              if (current === undefined) continue;
              const previousState = previous.byId[id]?.state;
              if (previousState === current.state) continue;
              ctx.clearDismissedOperation(id);
              const problem = operationProblemMessage(current, next.failuresById[id]);
              if (problem !== undefined) ctx.notifyOperationProblem?.(problem);
              perfMark('op-state', { kind: current.kind, state: current.state });
              if (current.kind === 'copy') {
                ctx.clearOperationSourceSelections(current);
              }
              if (shouldRefreshOnTerminalOperation(current)) {
                ctx.operationSettled?.(current);
                panesNeedRefresh = true;
                // A rename changes only a name, which a watch delta may not have delivered (or
                // delivered too early); the settled reload must not be skipped because some
                // delta arrived in the meantime.
                if (current.kind === 'rename') forceRefresh = true;
              }
              if (
                current.state === 'completed' &&
                (current.kind === 'trash' ||
                  current.kind === 'delete' ||
                  current.kind === 'move' ||
                  current.kind === 'rename')
              ) {
                ctx.removeOperationSourcesFromSearchResults(current);
                ctx.removeOperationSourcesFromDiskUsage(current);
              } else if (
                shouldRefreshOnTerminalOperation(current) &&
                (current.kind === 'trash' || current.kind === 'delete' || current.kind === 'move')
              ) {
                // A partly failed removal leaves an unknown remainder; the scan must be redone.
                ctx.removeOperationSourcesFromDiskUsage(current);
              }
              if (!shouldAutoDismissOperation(current)) continue;
              if (
                Date.now() - Date.parse(current.createdAt) <
                FAST_OPERATION_DISMISS_THRESHOLD_MS
              ) {
                next = dismissOperation(next, id);
              } else {
                ctx.scheduleAutoDismiss(id, AUTO_DISMISS_DELAY_MS);
              }
            }
            for (const dismissedId of ctx.state().dismissedOperationIds) {
              if (next.byId[dismissedId] !== undefined) {
                next = dismissOperation(next, dismissedId);
              }
            }
            ctx.setOperations(next);
            // Operation completion must force an authoritative refresh so both source and
            // destination panes reflect move/copy/rename/delete outcomes immediately.
            if (panesNeedRefresh) {
              ctx.refetchAffectedPanes(undefined, {
                background: false,
                settleMs: OPERATION_REFRESH_SETTLE_MS,
                ...(forceRefresh ? { force: true } : {}),
              });
            }
            ctx.redraw();
          }),
        );
      }
      return;
    }

    if (payload.type === 'directory.snapshot') {
      const currentRevision = ctx.getActiveDirectoryRevision(payload.snapshot.paneId);
      if (currentRevision !== undefined && payload.snapshot.revision <= currentRevision) return;
      ctx.applyDelta(payload.snapshot.paneId, { type: 'reset', snapshot: payload.snapshot });
      return;
    }

    if (payload.type === 'directory.changed') {
      ctx.directoryChanged?.(payload.location);
      return;
    }

    if (payload.type === 'directory.delta') {
      try {
        ctx.applyDelta(payload.paneId, payload.delta);
      } catch {
        ctx.refetchAffectedPanes(payload.paneId);
      }
      return;
    }

    if (payload.type === 'plugin.changed') {
      const changed = payload.plugin;
      const current = ctx.state().plugins;
      ctx.setPlugins(
        current.some((plugin) => plugin.id === changed.id)
          ? current.map((plugin) => (plugin.id === changed.id ? { ...plugin, ...changed } : plugin))
          : current,
      );
      ctx.redraw();
      void ctx
        .listPlugins()
        .then((listed) => {
          ctx.setPlugins(listed);
          const themeId = ctx.state().currentIconThemeSetting;
          if (themeId !== undefined) ctx.applyIconTheme(themeId);
          ctx.redraw();
        })
        .catch(() => undefined);
      return;
    }

    if (payload.type === 'connection.sshPrompt') {
      ctx.setSshPrompt({
        promptId: payload.promptId,
        connectionId: payload.connectionId,
        name: payload.name,
        instructions: payload.instructions,
        prompts: payload.prompts,
      });
      ctx.redraw();
      return;
    }

    if (payload.type === 'connection.sshPromptClosed') {
      ctx.closeSshPrompt(payload.promptId);
      ctx.redraw();
      return;
    }

    if (
      payload.type === 'connection.created' ||
      payload.type === 'connection.updated' ||
      payload.type === 'connection.statusChanged' ||
      payload.type === 'connection.deleted'
    ) {
      if (payload.type === 'connection.deleted') {
        ctx.setConnections(withoutConnection(ctx.state().connections, payload.connectionId));
        ctx.redraw();
        return;
      }
      void ctx
        .getConnection(payload.connectionId)
        .then((updated) => {
          ctx.setConnections(upsertConnection(ctx.state().connections, updated));
          ctx.redraw();
        })
        .catch(() => undefined);
      return;
    }

    if (payload.type === 'search.resultsBatch') {
      const searchUri = `search://local/${payload.searchId}`;
      ctx.setSearchExecutionMode?.(searchUri, payload.executionMode, payload.skippedByIgnoreRules);
      if (
        payload.searchId !== ctx.state().findFilesSearchId &&
        ctx.getFindFilesTargetPane?.(payload.searchId) === undefined
      ) {
        if (ctx.hasPendingFindFilesStart?.()) ctx.deferSearchResultBatch?.(event);
        return;
      }
      const hub = ctx.isDocumentHub?.(searchUri) === true;
      if (
        hub &&
        ctx.acceptDocumentHubBatch?.(
          payload.searchId,
          payload.isComplete,
          payload.isCancelled === true,
        ) === false
      )
        return;
      if (payload.entries.length > 0) searchesWithResults.add(payload.searchId);
      for (const entry of payload.entries) {
        if (entry.contentMatches !== undefined && entry.contentMatches.length > 0) {
          ctx.cacheContentMatches(entry.location.uri, entry.contentMatches);
        }
      }
      const visiblePanes = ctx.findPanesWithUri(searchUri);
      const hasResults = searchesWithResults.has(payload.searchId);
      if (payload.isComplete) searchesWithResults.delete(payload.searchId);
      if (payload.isComplete && !hasResults && !hub) {
        ctx.clearFindFilesTargetPane?.(payload.searchId);
        ctx.reportSearchWithoutResults(payload.searchId);
      } else if (hasResults || visiblePanes.length > 0 || (hub && payload.isComplete)) {
        void revealSearch(payload.searchId).then((paneIds) => {
          for (const paneId of paneIds) {
            queueSearchReload(paneId, payload.searchId, payload.isComplete);
          }
          if (payload.isComplete) ctx.clearFindFilesTargetPane?.(payload.searchId);
        });
      }
      ctx.redraw();
      return;
    }

    if (payload.type === 'comparison.resultsBatch') {
      const next = withComparisonBatch(
        ctx.state().comparisonState,
        payload.comparisonId,
        payload.entries,
        payload.isComplete,
        payload.warningsCount,
      );
      ctx.setComparisonState(next);
      // Guard on `next.isComplete`, not `payload.isComplete`: a stale/no-longer-tracked batch
      // (comparisonId mismatch) leaves `next` as the untouched current state, whose own
      // completion flag reflects reality even though this particular payload was discarded.
      if (next.isComplete) ctx.markComparisonDifferences(next);
      ctx.redraw();
      return;
    }

    if (payload.type === 'duplicates.resultsReady') {
      ctx.setDuplicateState(
        withDuplicateResults(
          ctx.state().duplicateState,
          payload.scanId,
          payload.groups,
          payload.isCancelled,
          payload.warningsCount,
        ),
      );
      ctx.redraw();
      return;
    }

    if (payload.type === 'encryptedFolder.locked') {
      ctx.leaveLockedFolder(payload.location, payload.folder);
      ctx.redraw();
      return;
    }

    if (payload.type === 'archive.scanProgress') {
      ctx.applyArchiveScan(
        payload.location,
        {
          scanId: payload.scanId,
          bytesRead: payload.bytesRead,
          totalBytes: payload.totalBytes,
        },
        payload.done,
      );
      ctx.redraw();
      return;
    }

    if (payload.type === 'diskUsage.progress') {
      const root = decodeDiskUsageTree(payload.tree);
      if (root === undefined) {
        console.warn('Ignoring disk-usage progress with an inconsistent tree', payload.scanId);
        return;
      }
      ctx.applyDiskUsageProgress(
        payload.scanId,
        {
          root,
          unreadableEntries: payload.unreadableEntries,
          unreadable: payload.unreadable,
          scannedEntries: payload.scannedEntries,
          cleanupCandidates: payload.cleanupCandidates ?? [],
          ...(payload.sharedExtentsMeasured === true ? { sharedExtentsMeasured: true } : {}),
        },
        payload.isComplete,
      );
      ctx.redraw();
      return;
    }

    if (payload.type === 'diskUsage.finalizing') {
      ctx.applyDiskUsageFinalizing(payload.scanId, payload.scannedEntries);
      ctx.redraw();
      return;
    }

    if (payload.type === 'diskUsage.failed') {
      ctx.applyDiskUsageFailure(
        payload.scanId,
        apiErrorMessage(payload.code, payload.details, payload.message) ?? payload.message,
      );
      ctx.redraw();
      return;
    }

    if ('revision' in payload) {
      const workspaceId = ctx.state().workspaceId;
      const currentRevision = ctx.state().workspaceRevision;
      if (workspaceId === undefined || currentRevision === undefined) return;
      if (payload.revision <= currentRevision) return;
      void ctx.getWorkspace(workspaceId).then((next) => ctx.replaceWorkspace(next));
    }
  };
}
