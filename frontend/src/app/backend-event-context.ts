import m from 'mithril';
import type { ChecksumState } from '../features/checksums/checksum-state';
import { differingEntryIds } from '../features/comparison/comparison-state';
import { tabsInside } from '../features/encrypted-folders/locked-tabs';
import { forgetUnlockedVault } from '../features/encrypted-folders/vault-names';
import type { BackendEventContext } from '../features/events/backend-event-handler';
import { parentLocation } from '../features/navigation/navigation';
import { summariseActiveOperations } from '../features/operations/operation-state';
import { emptySelection, reduceSelection } from '../features/selection/selection';
import { t } from '../i18n';
import type { DirectoryDelta, Location, Operation, PaneId, WorkspaceProjection } from '../models';
import { applyAppPatches, cacheContentMatchesPatch } from '../state';
import { toast } from '../utilities/toast';
import { isFailureAcknowledged } from './acknowledged-failures';
import type { createOperationsWiring } from './operations-wiring';
import { setOverlay } from './overlays';
import { environment, panels, setEnvironment, setPanel, ui } from './panels';
import { requests, setRequest } from './requests';
import type { createSettingsWiring } from './settings-wiring';
import type { ShellState } from './shell-state';

/** What the backend-event context needs from the shell: its state, wirings and helpers. */
export interface BackendEventContextDeps {
  readonly shellState: ShellState;
  readonly opsWiring: ReturnType<typeof createOperationsWiring>;
  readonly settingsWiring: ReturnType<typeof createSettingsWiring>;
  readonly applyChecksumState: (next: ChecksumState) => void;
  readonly applyRemoteWorkspaceSnapshot: (next: WorkspaceProjection) => void;
  readonly applyDelta: (paneId: PaneId, delta: DirectoryDelta) => void;
  readonly refetchAffectedPanes: (paneId?: PaneId) => void;
  readonly directoryChanged?: (location: Location) => void;
  readonly activeDirectory: () => { paneId: PaneId; location: Location } | undefined;
  readonly activeTabKey: (paneId: PaneId) => string;
  readonly operationSettled?: (operation: Operation) => void;
  /** An index run completed, so the host may have started labelling the new text. */
  readonly indexingFinished?: () => void;
}

/** The context `createBackendEventHandler` runs against: shell state plus the actions it takes. */
export function createBackendEventContext(deps: BackendEventContextDeps): BackendEventContext {
  const {
    shellState,
    opsWiring,
    settingsWiring,
    applyChecksumState,
    applyRemoteWorkspaceSnapshot,
    applyDelta,
    refetchAffectedPanes,
    directoryChanged,
    activeDirectory,
    activeTabKey,
    operationSettled,
  } = deps;
  return {
    ...(directoryChanged === undefined ? {} : { directoryChanged }),
    state: () => ({
      workspaceId: ui(shellState).workspace?.id,
      workspaceRevision: ui(shellState).workspace?.revision,
      pendingOperationEvents: shellState.pendingOperationEvents,
      operationFrame: shellState.operationFrame,
      operations: panels(shellState).operations,
      dismissedOperationIds: panels(shellState).dismissedOperationIds,
      plugins: shellState.plugins,
      currentIconThemeSetting: ui(shellState).currentSettings?.iconTheme,
      connections: environment(shellState).connections,
      comparisonState: panels(shellState).comparisonState,
      checksumState: panels(shellState).checksumState,
      duplicateState: panels(shellState).duplicateState,
      findFilesSearchId: panels(shellState).findFilesSearchId,
    }),
    replaceWorkspace: applyRemoteWorkspaceSnapshot,
    refreshWorkspaceSummaries: () => shellState.workspaceController.refreshWorkspaceSummaries(),
    setWorkspaceSummaries: (summaries) => {
      setEnvironment(shellState, 'workspaceSummaries', summaries);
    },
    setWorkspaceActionError: (message) => {
      setEnvironment(shellState, 'workspaceActionError', message);
    },
    recoverActiveWorkspace: (summaries) =>
      shellState.workspaceController.recoverActiveWorkspace(summaries),
    listWorkspaces: () => shellState.client.listWorkspaces(),
    getWorkspace: (id) => shellState.client.getWorkspace(id),
    setPendingConflict: (conflict) => {
      setRequest(shellState, 'pendingConflict', conflict);
    },
    setSshPrompt: (prompt) => {
      setRequest(shellState, 'sshPrompt', prompt);
    },
    closeSshPrompt: (promptId) => {
      if (requests(shellState).sshPrompt?.promptId === promptId) {
        setRequest(shellState, 'sshPrompt', undefined);
      }
    },
    pushPendingOperationEvent: (event) => {
      shellState.pendingOperationEvents.push(event);
    },
    clearPendingOperationEvents: () => {
      const events = shellState.pendingOperationEvents;
      shellState.pendingOperationEvents = [];
      return events;
    },
    setOperationFrame: (frame) => {
      shellState.operationFrame = frame;
    },
    setOperations: (next) => {
      setPanel(shellState, 'operations', next);
      if (summariseActiveOperations(next) === undefined && shellState.semanticJobs.size === 0) {
        setOverlay(shellState, 'activity', false);
      }
    },
    onSemanticIngestionProgress: (progress) => {
      if (progress.stage === 'complete') deps.indexingFinished?.();
      if (['complete', 'cancelled', 'skipped'].includes(progress.stage)) {
        shellState.semanticJobs.delete(progress.jobId);
        if (
          shellState.semanticJobs.size === 0 &&
          summariseActiveOperations(panels(shellState).operations) === undefined
        ) {
          setOverlay(shellState, 'activity', false);
        }
      } else if (
        progress.stage === 'failed' &&
        isFailureAcknowledged(localStorage, progress.jobId, progress.errors)
      ) {
        // Already seen: Semantic settings still lists it, the activity list stays quiet.
        shellState.semanticJobs.delete(progress.jobId);
      } else {
        shellState.semanticJobs.set(progress.jobId, progress);
        void learnSemanticRootNames(shellState, progress.jobId);
      }
    },
    ...(operationSettled === undefined ? {} : { operationSettled }),
    clearDismissedOperation: opsWiring.clearDismissedOperation,
    scheduleAutoDismiss: opsWiring.scheduleAutoDismiss,
    clearOperationSourceSelections: opsWiring.clearOperationSourceSelections,
    removeOperationSourcesFromSearchResults: opsWiring.removeOperationSourcesFromSearchResults,
    removeOperationSourcesFromDiskUsage: opsWiring.removeOperationSourcesFromDiskUsage,
    notifyOperationProblem: (message) => {
      toast({ text: message });
    },
    getActiveDirectoryRevision: (paneId) =>
      shellState.directories.get(activeTabKey(paneId))?.revision,
    applyDelta,
    refetchAffectedPanes,
    setPlugins: (next) => {
      shellState.plugins = next;
      for (const [paneId, panel] of shellState.pluginByPane) {
        if (!next.some((plugin) => plugin.id === panel.pluginId && plugin.enabled)) {
          shellState.tabController.performCloseTab(paneId, panel.tabId);
        }
      }
      void shellState.client
        .listActions()
        .then((actions) => {
          setEnvironment(shellState, 'registeredActions', actions);
          m.redraw();
        })
        .catch(() => {
          toast({ text: t('action', 'unableToRun') });
        });
    },
    listPlugins: () => shellState.client.listPlugins(),
    applyIconTheme: settingsWiring.applyIconTheme,
    setConnections: (next) => {
      setEnvironment(shellState, 'connections', next);
    },
    getConnection: (id) => shellState.client.getConnection(id),
    setComparisonState: (next) => {
      setPanel(shellState, 'comparisonState', next);
    },
    setChecksumState: applyChecksumState,
    setDuplicateState: (next) => {
      setPanel(shellState, 'duplicateState', next);
    },
    markComparisonDifferences: (state) => {
      for (const paneId of [state.leftPaneId, state.rightPaneId]) {
        if (paneId === undefined) continue;
        const key = activeTabKey(paneId);
        const directory = shellState.directories.get(key);
        if (directory === undefined) continue;
        const matchingIds = differingEntryIds(state, paneId, directory.entries);
        if (matchingIds.length === 0) continue;
        const orderedEntryIds = directory.entries.map((entry) => entry.id);
        shellState.selections.set(
          key,
          reduceSelection(
            shellState.selections.get(key) ?? emptySelection,
            { type: 'restore', entryIds: matchingIds },
            orderedEntryIds,
          ),
        );
      }
    },
    getFindFilesTargetPane: (searchId) => shellState.findFilesTargetPaneBySearchId.get(searchId),
    clearFindFilesTargetPane: (searchId) => {
      shellState.findFilesTargetPaneBySearchId.delete(searchId);
    },
    hasPendingFindFilesStart: () => shellState.pendingFindFilesStarts > 0,
    deferSearchResultBatch: (event) => {
      if (event.payload.type !== 'search.resultsBatch') return;
      const pending = shellState.deferredSearchResultBatches.get(event.payload.searchId) ?? [];
      pending.push(event);
      shellState.deferredSearchResultBatches.set(event.payload.searchId, pending);
    },
    setSearchExecutionMode: (uri, executionMode, skippedByIgnoreRules) => {
      const searchId = uri.slice('search://local/'.length);
      shellState.findFilesExecutionModesBySearchId.set(searchId, executionMode);
      if (skippedByIgnoreRules !== undefined && skippedByIgnoreRules > 0) {
        shellState.findFilesSkippedBySearchId.set(searchId, skippedByIgnoreRules);
      }
      const presentation = shellState.findFilesPresentationsByLocationUri.get(uri);
      if (presentation !== undefined) {
        shellState.findFilesPresentationsByLocationUri.set(uri, {
          ...presentation,
          executionMode,
          ...(skippedByIgnoreRules === undefined || skippedByIgnoreRules === 0
            ? {}
            : { skippedByIgnoreRules }),
        });
      }
    },
    cacheContentMatches: (uri, matches) => {
      if (shellState.appState !== undefined)
        shellState.appState = applyAppPatches(
          shellState.appState,
          cacheContentMatchesPatch(uri, matches),
        );
    },
    findPanesWithUri: (uri) => {
      const current = ui(shellState).workspace;
      return current === undefined
        ? []
        : (
            Object.entries(current.panesById) as Array<
              [PaneId, WorkspaceProjection['panesById'][PaneId]]
            >
          )
            .filter(([, pane]) => pane.tabsById[pane.activeTabId]?.location.uri === uri)
            .map(([paneId]) => paneId);
    },
    leaveLockedFolder: (location, folder) => {
      forgetUnlockedVault(location);
      const current = ui(shellState).workspace;
      if (current === undefined) return;
      for (const { paneId, tabId, active } of tabsInside(current, location)) {
        // A hidden tab still holds its listing, so it goes; a shown one moves out.
        // Not to the vault's own folder: entering that asks for the passphrase again.
        if (active) void shellState.navigation.navigate(paneId, parentLocation(folder));
        else shellState.tabController.performCloseTab(paneId, tabId);
      }
    },
    revealSearchResults: async (searchId) => {
      const searchUri = `search://local/${searchId}`;
      const paneId = shellState.findFilesTargetPaneBySearchId.get(searchId);
      if (paneId === undefined) return [];
      await shellState.navigation.navigate(paneId, { providerId: 'search', uri: searchUri });
      shellState.focusPane?.(paneId);
      m.redraw();
      return [paneId];
    },
    loadPane: (paneId, options) => shellState.navigation.load(paneId, options),
    isDocumentHub: (uri) => shellState.findFilesController.isDocumentHub(uri),
    acceptDocumentHubBatch: (id, complete, cancelled) =>
      shellState.findFilesController.acceptDocumentHubBatch(id, complete, cancelled),
    reportSearchCompletion: (paneId, searchId) => {
      const searchUri = `search://local/${searchId}`;
      const active = activeDirectory();
      // Only react while the pane is still showing this exact search: the user may have already
      // navigated elsewhere, or started a newer search, by the time results finish streaming in.
      if (active === undefined || active.paneId !== paneId || active.location.uri !== searchUri) {
        return;
      }
      const entries = shellState.directories.get(activeTabKey(paneId))?.entries ?? [];
      if (entries.length > 0 || shellState.findFilesController.isDocumentHub(searchUri)) return;
      if (shellState.findFilesPresentationsByLocationUri.get(searchUri)?.conceptSearch) return;
      toast({ text: t('search', 'noResultsToast') });
      const root = shellState.findFilesRootsByLocationUri.get(searchUri);
      if (root !== undefined) void shellState.navigation.navigate(paneId, root);
    },
    reportSearchWithoutResults: (searchId) => {
      if (
        shellState.findFilesPresentationsByLocationUri.get(`search://local/${searchId}`)
          ?.conceptSearch
      ) {
        return;
      }
      toast({ text: t('search', 'noResultsToast') });
    },
    applyArchiveScan: (location, scan, done) =>
      shellState.navigation?.applyArchiveScan(location, scan, done),
    applyDiskUsageProgress: opsWiring.applyDiskUsageProgress,
    applyDiskUsageFinalizing: opsWiring.applyDiskUsageFinalizing,
    applyDiskUsageFailure: opsWiring.applyDiskUsageFailure,
    redraw: () => m.redraw(),
  };
}

const ROOT_JOB_PREFIX = 'root:';

/** The last path segment of a location URI: the folder or file a root is named after. */
function rootDisplayName(uri: string): string {
  const segment = uri.replace(/\/+$/, '').split('/').at(-1) ?? uri;
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
}

/** Looks up what a running root job is indexing, once, so the activity list can name it. */
async function learnSemanticRootNames(shellState: ShellState, jobId: string): Promise<void> {
  if (!jobId.startsWith(ROOT_JOB_PREFIX)) return;
  if (shellState.semanticRootNames.has(jobId.slice(ROOT_JOB_PREFIX.length))) return;
  try {
    const status = await shellState.client.getSemanticLibraryStatus();
    for (const root of status.roots) {
      shellState.semanticRootNames.set(root.id, rootDisplayName(root.location.uri));
    }
    m.redraw();
  } catch {
    // The activity then simply stays unnamed.
  }
}
