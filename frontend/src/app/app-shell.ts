import m, { type FactoryComponent, type Vnode, type VnodeDOM } from 'mithril';
import { IconButton, ThemeManager } from 'mithril-materialized';
import type { FileManagerClient } from '../api/client/file-manager-client';
import { ApiError } from '../api/fetch-mutator';
import {
  activityIcon,
  arrowLeftIcon,
  arrowRightIcon,
  basketIcon,
  basketOpenIcon,
  closeIcon,
  commandIcon,
  compareIcon,
  contentSearchIcon,
  cornerLeftUpIcon,
  favouriteStarFilledIcon,
  helpIcon,
  layoutGridIcon,
  linkIcon,
  linkOffIcon,
  messageCircleIcon,
  operationsIcon,
  photoIcon,
  plusIcon,
  searchIcon,
  settingsIcon,
  themeMapIcon,
  trashIcon,
} from '../components/tabler-icons';
import { configureTooltipShortcuts, tooltip } from '../components/tooltip';
import {
  type ActionCommandControllerContext,
  createActionCommandController,
} from '../features/actions/action-command-controller';
import { oppositePaneId } from '../features/assistant/assistant-tab-state';
import { formatBytes } from '../features/chat/chat-context';
import {
  type ChecksumControllerContext,
  createChecksumController,
} from '../features/checksums/checksum-controller';
import {
  type ChecksumResultsViewAttrs,
  progressLabel,
} from '../features/checksums/checksum-results-view';
import { type ChecksumState, completesWhileAutoOpen } from '../features/checksums/checksum-state';
import { duplicateProgressLabel } from '../features/checksums/duplicate-review-view';
import { evaluateActionAvailability } from '../features/commands/availability';
import {
  type ComparisonControllerContext,
  createComparisonController,
} from '../features/comparison/comparison-controller';
import type { AppDialogsContext } from '../features/dialogs/app-dialogs';
import { setVaultFolders } from '../features/directory-table/entry-icons';
import { DirectoryTree, type DirectoryTreeAttrs } from '../features/directory-tree/directory-tree';
import { type DropModifiers, operationForDrop } from '../features/drag-drop/drag-drop';
import {
  addUnsavedSource,
  guardUnsavedWork,
  type UnsavedGuard,
} from '../features/editor/unsaved-work';
import { panesShowing } from '../features/encrypted-folders/locked-tabs';
import { setUnlockedVaults, vaultFolderOf } from '../features/encrypted-folders/vault-names';
import type { EntryFormatSettings } from '../features/entry-formatting/entry-formatting';
import {
  type BackendEventContext,
  createBackendEventHandler,
} from '../features/events/backend-event-handler';
import { recordRecentLocation } from '../features/favourites/favourites';
import {
  createGlobalKeydownHandler,
  type GlobalKeydownContext,
} from '../features/keybindings/global-keydown-handler';
import {
  LAN_OFFER_POLL_MS,
  LAN_TRANSFER_ACTION_ID,
  newOffers,
} from '../features/lan-transfer/lan-offers';
import { createLinkDoctorController } from '../features/link-doctor/link-doctor-controller';
import { LinkDoctorView } from '../features/link-doctor/link-doctor-view';
import { createMusicDuplicatesController } from '../features/music-duplicates/music-duplicates-controller';
import { MusicDuplicatesView } from '../features/music-duplicates/music-duplicates-view';
import { replayEditCommand } from '../features/native-menu/edit-command';
import type { NativeMenuDispatchContext } from '../features/native-menu/native-menu-dispatch';
import { buildNativeMenuSpec, type NativeMenuTab } from '../features/native-menu/native-menu-spec';
import {
  createNavigationController,
  type NavigationController,
  parentLocation,
} from '../features/navigation/navigation';
import {
  createLocalStorageSyncStore,
  createSyncedBrowsing,
} from '../features/navigation/synced-browsing';
import { withNoteLinkUpdates } from '../features/notes/note-link-updates';
import { createNotesController } from '../features/notes/notes-controller';
import { NotesDialogs } from '../features/notes/notes-dialogs';
import { isDirty } from '../features/notes/notes-view-controller';
import {
  type BackgroundJob,
  itemProgressSummary,
  operationKindLabel,
} from '../features/operations/operation-centre';
import {
  createOperationsState,
  isActiveOperation,
  shouldAutoDismissOperation,
  summariseActiveOperations,
} from '../features/operations/operation-state';
import {
  type CompanionLookup,
  createOperationsController,
  type OperationConfirmationDecision,
  withActiveSourceGuard,
  withOperationConfirmation,
  withPermanentDeleteConfirmation,
} from '../features/operations/operations-controller';
import { isParentEntry } from '../features/panes/parent-entry';
import { createTabController, type TabControllerContext } from '../features/panes/tab-controller';
import { createPhotoAnnotationController } from '../features/photos/photo-annotation-controller';
import { PhotoAnnotationView } from '../features/photos/photo-annotation-view';
import { PhotoClusterController } from '../features/photos/photo-cluster-controller';
import { ensureFolderIndexed } from '../features/photos/photo-enrolment';
import { photoJobCard } from '../features/photos/photo-job-card';
import { createPhotoWriteBackController } from '../features/photos/photo-write-back-controller';
import { PhotoWriteBackView } from '../features/photos/photo-write-back-view';
import { createMediaAccess, type PrepareMedia } from '../features/player/media-access';
import { MiniPlayer } from '../features/player/mini-player';
import { createPlayerController } from '../features/player/player-controller';
import type { PlayerState } from '../features/player/player-state';
import {
  DEFAULT_QUICK_FILTER_MATCH_MODE,
  type QuickFilterMatchMode,
} from '../features/quick-filter/quick-filter';
import {
  createFindFilesController,
  type FindFilesControllerContext,
} from '../features/search/find-files-controller';
import { getSelectedEntries, getSelectedEntriesOrCursor } from '../features/selection/selection';
import {
  pdfImageProvenance,
  pdfPageRenderProvenance,
} from '../features/semantic/evidence-provenance';
import { createLabellingJobs } from '../features/semantic/labelling-jobs';
import {
  createSettingsController,
  type SettingsControllerContext,
} from '../features/settings/settings-controller';
import { SettingsEditor } from '../features/settings/settings-editor';
import { createSnapshotController } from '../features/snapshots/snapshot-controller';
import { SnapshotView } from '../features/snapshots/snapshot-view';
import { SYNC_SCHEDULE_TICK_MS } from '../features/sync-profiles/sync-profile-actions';
import {
  createSyncProfileController,
  type SyncProfileControllerContext,
} from '../features/sync-profiles/sync-profile-controller';
import { terminalHost } from '../features/terminal/terminal-drawer';
import { absolutePathOf, shellQuote } from '../features/terminal/terminal-paths';
import { focusOpenedTerminal, isTerminalVisible } from '../features/terminal/terminal-state';
import { applyActiveTheme } from '../themes/apply-theme';
import { toast } from '../utilities/toast';
import { createNotesViewWiring } from './notes-view-wiring';
import { createToolsWiring } from './tools-wiring';
import '../features/toolbar/command-sidebar.css';
import { actionIcon } from '../components/action-icons';
import { LiveAnnouncer } from '../components/live-announcer';
import {
  closeAllMenus,
  installModalMenuCloser,
  registerMenus,
} from '../components/menu-coordinator';
import { createColorTagsWiring } from '../features/entry-metadata/color-tags-wiring';
import { GitRepositoryLoader } from '../features/git/git-repository-loader';
import { detectImageDecodeSupport } from '../features/preview/image-decode-support';
import {
  limitInlineActions,
  missingToolbarControl,
  nextVisibleCount,
  overflowItemFor,
  overflowsToolbar,
  renderToolbarItems,
  type ToolbarControl,
  unwatchToolbarResize,
  watchToolbarResize,
} from '../features/toolbar/toolbar-controls';
import { ToolbarOverflow, type ToolbarOverflowItem } from '../features/toolbar/toolbar-overflow.ts';
import { formatWindowTitle } from '../features/window-title/window-title';
import { dispatchWorkspaceCommand } from '../features/workspace/dispatch-workspace-command';
import {
  createPaneContentBuilder,
  type PaneContentContext,
} from '../features/workspace/pane-content-builder';
import {
  createWorkspaceController,
  type WorkspaceControllerContext,
} from '../features/workspace/workspace-controller';
import { WorkspaceLayoutView } from '../features/workspace/workspace-layout';
import { sortWorkspaceSummaries } from '../features/workspace/workspace-manager';
import { WorkspaceSwitcher } from '../features/workspace/workspace-switcher';
import { errorText, t } from '../i18n';
import { footerFunctionKeyBindings, getLiveBindings } from '../keybindings/dispatcher';
import type {
  ActionInvocationContext,
  ArchiveEdit,
  DirectoryDelta,
  EntrySummary,
  Location,
  NativeMenuSpec,
  Operation,
  PaneId,
  PluginId,
  PluginLogEntry,
  SemanticComponentStatus,
  Settings,
  SortDescriptor,
  TabId,
  TabProjection,
  WorkspaceId,
  WorkspaceLayout,
  WorkspaceProjection,
} from '../models';
import { CHECKSUM_ALGORITHMS } from '../models';
import {
  DEFAULT_DOCUMENT_HUB_SETTINGS,
  DEFAULT_LIGHTBOX_SETTINGS,
  type LightboxSettings,
} from '../models/settings';
import { splitToolbarLayout, visibleSidebarEntries } from '../models/toolbar-layout';
import {
  applyAppPatches,
  connectionPatch,
  createInitialAppState,
  deleteQuickFilterDraftPatch,
  playerPatch,
  runtimePatch,
  runtimeState,
} from '../state';
import { perfEndAfterPaint, perfEndAfterRender, perfStart } from '../utilities/perf';
import type { RuntimeKind } from '../utilities/runtime';
import { createWindowTitleSink, dedupeWindowTitleSink } from '../utilities/window-title-sink';
import { acknowledgeFailure } from './acknowledged-failures';
import { openAcknowledgedJobsChannel } from './acknowledged-jobs-channel';
import { createActionsWiring } from './actions-wiring';
import { createAssistantWiring } from './assistant-wiring';
import { createBackendEventContext } from './backend-event-context';
import { createBasketWiring } from './basket-wiring';
import { createBrowserTransferWiring } from './browser-transfer-wiring';
import { capabilities, setCapability, terminalAvailable } from './capabilities';
import { createChatWiring } from './chat-wiring';
import { createCleanupReportWiring } from './cleanup-report-wiring';
import { buildControllers } from './controller-registry';
import { createCullingWiring } from './culling-wiring';
import { createDialogWiring } from './dialogs-wiring';
import {
  applyEntryDelta,
  createDirectoryViewModel,
  frontendSort,
  reconcileSelectionAfterEntryChange,
  type SelectionReconcileContext,
  sortLabel,
} from './directory-view-model';
import { createDropWiring, nativeDrag } from './drop-wiring';
import { createGitFilesWiring } from './git-files-wiring';
import { createGitWiring } from './git-wiring';
import { createImageMapWiring } from './image-map-wiring';
import { createImageWiring } from './image-wiring';
import { createKnowledgeWiring } from './knowledge-wiring';
import { consumeReveal, createLaunchWiring } from './launch-wiring';
import { createMiscWiring } from './misc-wiring';
import { createModalFocusFallback } from './modal-focus-fallback';
import { createOperationsWiring } from './operations-wiring';
import { isOverlayOpen, setOverlay } from './overlays';
import { environment, panels, setEnvironment, setPanel, setUi, ui } from './panels';
import { createPreviewWiring } from './preview-wiring';
import { requests, setRequest } from './requests';
import { createSettingsWiring } from './settings-wiring';
import { renderShellDialogs, requestDialogs } from './shell-chrome';
import { locationForPath, respectSystemLocationReadOnly, sameFileLocation } from './shell-helpers';
import { shellIntro, shellOverlays } from './shell-overlays';
import { createShellState } from './shell-state';
import { moveTabState as moveTabStateImpl, swapPaneTabSets } from './tab-state-move';
import { createTerminalHostBridge } from './terminal-host-bridge';
import { createTreeWiring } from './tree-wiring';
import { createWindowActivity } from './window-activity';
import { createWindowHost } from './window-host';
import {
  applyRemoteWorkspaceSnapshot as applyRemoteWorkspaceSnapshotIn,
  replaceWorkspace as replaceWorkspaceIn,
  resyncWorkspace as resyncWorkspaceIn,
} from './workspace-sync';

/** "Updating semantic index", naming the folder or file once it is known. */
function indexingActivityLabel(name: string | undefined): string {
  return name === undefined
    ? t('shell', 'indexingActivity')
    : t('shell', 'indexingActivityNamed', { name });
}

export { knowledgeEvidencePage } from '../features/semantic/evidence-provenance';
export {
  locationForPath,
  removeDiskUsageNodes,
  respectSystemLocationReadOnly,
} from './shell-helpers';

/** Toggles the operation centre; handled by the global keydown handler, not the action registry. */
const OPERATION_CENTRE_SHORTCUT = 'ALT+Z';

/** Whether the settings backdrop was pressed, so a stray click inside the dialog does not close it. */
let settingsBackdropPressed = false;

/** Attributes of the application shell. */
export interface AppShellAttrs {
  /** Transport this build talks to, resolved from `VITE_RUNTIME`. */
  runtime: RuntimeKind;
  /** Transport-neutral client selected once by the application bootstrap. */
  client: FileManagerClient;
  /** Settings-owned presentation formats; task 0030 supplies these at bootstrap. */
  entryFormatSettings?: EntryFormatSettings;
}

export const AppShell: FactoryComponent<AppShellAttrs> = (vnode) => {
  /** The vault folder a pane tried to enter, for the unlock dialog. */
  let lockedVaultFolder: Location | undefined;
  function askToUnlock(paneId: PaneId, folder: Location): void {
    shellState.focusPane?.(paneId);
    lockedVaultFolder = folder;
    setOverlay(shellState, 'encryptedFolder', true);
    m.redraw();
  }
  let openFirstRunCloudEndpoint = false;
  const shellState = createShellState(vnode.attrs.client);
  const directoryView = createDirectoryViewModel({
    caches: shellState,
    quickFilterDraft: (key) => shellState.appState?.quickFilterDrafts.byTabKey[key],
    matchMode: () => quickFilterMatchMode(),
    showHiddenFiles: () => ui(shellState).currentSettings?.showHiddenFiles === true,
    listChildren: (location, showHidden, signal) =>
      vnode.attrs.client.listDirectoryChildren(location, showHidden, signal),
    redraw: () => m.redraw(),
    present: (key, entries) => cullingWiring?.present(key, entries) ?? entries,
  });
  const {
    entriesSortedFor,
    entriesFilteredFor,
    quickFilterQueryFor,
    quickFilterOpenFor,
    quickFilterRecursiveFor,
    runRecursiveQuickFilter,
    toggleQuickFilterScope,
  } = directoryView;

  // Footer decisions for the checksum dialog: Cancel and the confirming verb last.
  // Records checksum job state; a finished job either opens the dialog (auto-open) or
  // announces itself, so a background job is never silently done.
  const applyChecksumState = (next: ChecksumState): void => {
    const previous = panels(shellState).checksumState;
    const finished = next.isComplete && !previous.isComplete && next.jobId !== undefined;
    if (completesWhileAutoOpen(previous, next, shellState.checksumAutoOpen)) {
      setOverlay(shellState, 'checksum', true);
    } else if (finished && !isOverlayOpen(shellState, 'checksum')) {
      toast({ text: t('checksums', 'readyToast') });
    }
    setPanel(shellState, 'checksumState', next);
  };
  const duplicateDialogButtons = (): { label: string; onclick: () => void }[] => {
    const { scanId, isComplete } = panels(shellState).duplicateState;
    const close = (): void => {
      setOverlay(shellState, 'duplicates', false);
    };
    if (scanId !== undefined && !isComplete)
      return [
        {
          label: t('button', 'cancel'),
          onclick: () => {
            close();
            shellState.checksumController.cancelDuplicateScan();
          },
        },
      ];
    return [
      {
        label: t('button', 'close'),
        onclick: () => {
          close();
          if (scanId !== undefined) shellState.checksumController.closeDuplicates();
        },
      },
    ];
  };
  const checksumDialogButtons = (): { label: string; onclick: () => void }[] => {
    const { jobId, isComplete } = panels(shellState).checksumState;
    const close = (): void => {
      setOverlay(shellState, 'checksum', false);
    };
    // Closing a running job keeps it going (see the activity popover); Cancel stops it.
    if (jobId !== undefined && !isComplete)
      return [
        {
          label: t('button', 'cancel'),
          onclick: () => {
            close();
            shellState.checksumController.cancelChecksums();
          },
        },
      ];
    return [
      {
        label: t('button', 'close'),
        onclick: () => {
          close();
          if (jobId !== undefined) shellState.checksumController.closeChecksums();
        },
      },
    ];
  };
  /** Unlocks encrypted archive entries before they are streamed (task 0269). */
  const prepareMedia: PrepareMedia = (location, signal) =>
    createMediaAccess({ client: shellState.client, requestArchivePassword })(location, signal);
  let acknowledgedJobs: ReturnType<typeof openAcknowledgedJobsChannel>;
  let opsWiring: ReturnType<typeof createOperationsWiring>;
  let basketWiring: ReturnType<typeof createBasketWiring>;
  let imageMapWiring: ReturnType<typeof createImageMapWiring>;
  let dialogWiring: ReturnType<typeof createDialogWiring>;
  let actionsWiring: ReturnType<typeof createActionsWiring>;
  let cullingWiring: ReturnType<typeof createCullingWiring> | undefined;
  let previewWiring: ReturnType<typeof createPreviewWiring>;
  let knowledgeWiring: ReturnType<typeof createKnowledgeWiring>;
  let assistantWiring: ReturnType<typeof createAssistantWiring>;
  let chatWiring: ReturnType<typeof createChatWiring>;
  let imageWiring: ReturnType<typeof createImageWiring>;
  let treeWiring: ReturnType<typeof createTreeWiring>;
  let dropWiring: ReturnType<typeof createDropWiring>;
  let stopDropTracking: (() => void) | undefined;
  let settingsWiring: ReturnType<typeof createSettingsWiring>;
  let miscWiring: ReturnType<typeof createMiscWiring>;
  const labellingJobs = createLabellingJobs(() => shellState.client);
  const browserTransferWiring = createBrowserTransferWiring({
    client: () => shellState.client,
    setStatus: (message) => {
      setRequest(shellState, 'clipboardMessage', message);
      m.redraw();
    },
    toast: (message) => toast({ text: message }),
    confirm: (message) => shellState.dialogs.askTransferConfirm(message),
    redraw: () => m.redraw(),
  });
  const cleanupReportWiring = createCleanupReportWiring({
    client: () => shellState.client,
    activeFolder: () => {
      const active = activeDirectory();
      if (active === undefined) return undefined;
      const key = activeTabKey(active.paneId);
      return {
        location: active.location,
        entries: shellState.directories.get(key)?.entries ?? [],
        partial: shellState.directories.get(key)?.hasMore === true,
      };
    },
    // The same calls as `core.trash` and `core.delete`, so confirmation and audit are theirs.
    trash: (locations) => void shellState.opsController.trash([...locations]),
    deletePermanently: (locations) =>
      void shellState.opsController.delete(
        [...locations],
        ui(shellState).currentSettings?.confirmPermanentDelete === false,
        false,
      ),
  });
  /** A tab's entries in pane order: the folder's sort and the quick filter applied. */
  function visibleEntriesOf(paneId: PaneId, tab: TabProjection): readonly EntrySummary[] {
    const key = tabKey(paneId, tab.id);
    const entries = shellState.directories.get(key)?.entries ?? [];
    return entriesFilteredFor(
      key,
      entriesSortedFor(
        key,
        entries,
        effectiveSort(tab.view.sort),
        tab.view.foldersFirst,
        tab.location.uri.startsWith('search://'),
        shellState.findFilesController.isDocumentHub(tab.location.uri),
      ),
      quickFilterQueryFor(key, tab),
    );
  }
  const core = {
    visibleEntries: visibleEntriesOf,
    activeTabKey,
    entriesSortedFor,
    entriesFilteredFor,
    quickFilterQueryFor,
    activeDirectory,
    selectTab,
    activatePane,
    replaceWorkspace,
    refetchAffectedPanes,
    prepareMedia,
    updateSettings: (update: (settings: Settings) => Settings) =>
      updateLocationSettings(shellState.client, update),
    openViewer: (
      client: FileManagerClient,
      paneId: PaneId,
      entry: EntrySummary,
      initialSearch?: {
        readonly query: string;
        readonly regex: boolean;
        readonly caseSensitive: boolean;
        readonly wholeWord: boolean;
      },
      openMetadata?: boolean,
      initialPage?: number,
      knowledgeSourceId?: string,
    ) =>
      previewWiring.openViewer(
        client,
        paneId,
        entry,
        initialSearch,
        openMetadata,
        initialPage,
        knowledgeSourceId,
      ),
    openEditor: (
      client: FileManagerClient,
      paneId: PaneId,
      entry: EntrySummary,
      initialLine?: number,
    ) => previewWiring.openEditor(client, paneId, entry, initialLine),
    actOnLinkAtCursor: (mode: 'open' | 'reveal') => previewWiring.actOnLinkAtCursor(mode),
    beginShowOnMap: (invocation: ActionInvocationContext | undefined) =>
      imageMapWiring.beginShowOnMap(invocation),
    runGitAction: (actionId: string, invocation: ActionInvocationContext | undefined) =>
      gitFilesWiring.run(actionId, invocation),
    refreshSemanticAssistantAvailability: (currentComponents?: SemanticComponentStatus) =>
      knowledgeWiring.refreshSemanticAssistantAvailability(currentComponents),
    refreshKnowledgeSearchAvailability: () => knowledgeWiring.refreshKnowledgeSearchAvailability(),
    refreshImageRoleAvailability: () => imageWiring.refreshRoles(shellState.client),
  };
  void shellState.client
    .getAppVersion()
    .then((version) => {
      setUi(shellState, 'appVersion', version);
      m.redraw();
    })
    .catch(() => undefined);
  acknowledgedJobs = openAcknowledgedJobsChannel((jobId) => {
    // Acknowledged in another window: only failed warnings are removed, never a running job.
    if (shellState.semanticJobs.get(jobId)?.stage === 'failed') {
      shellState.semanticJobs.delete(jobId);
      m.redraw();
    }
  });
  opsWiring = createOperationsWiring(shellState, core);
  const gitRepositoryLoader = (): GitRepositoryLoader => {
    shellState.gitRepositoryLoader ??= new GitRepositoryLoader(shellState.client);
    return shellState.gitRepositoryLoader;
  };
  const gitWiring = createGitWiring({
    client: () => shellState.client,
    loader: gitRepositoryLoader,
    operations: () =>
      Object.values(panels(shellState).operations.byId).filter(
        (operation): operation is Operation => operation !== undefined,
      ),
    reloadPane: (paneId) => {
      void shellState.navigation.load(paneId, { background: true });
    },
  });
  const gitFilesWiring = createGitFilesWiring({
    client: () => shellState.client,
    activePaneId: () => ui(shellState).workspace?.activePaneId,
    selectedEntries: (paneId, ids) => dialogWiring.selectedEntriesOf(paneId, ids),
    paneFolder: (paneId) => shellState.directories.get(core.activeTabKey(paneId))?.location,
    request: () => requests(shellState).gitRequest,
    setRequest: (request) => setRequest(shellState, 'gitRequest', request),
    compare: (pair) => setRequest(shellState, 'fileDiffRequest', pair),
    refresh: (paneId, location) => {
      gitRepositoryLoader().invalidate(location);
      void shellState.navigation.load(paneId, { background: true });
    },
    commit: gitWiring.commit,
  });
  const refreshTagSummary = async (): Promise<void> => {
    try {
      setEnvironment(shellState, 'fileTagSummary', (await shellState.client.listFileTags()).tags);
    } catch {
      setEnvironment(shellState, 'fileTagSummary', []);
    }
    shellState.fileTagsLoader?.setDefinitions(
      environment(shellState).fileTagSummary.map((row) => row.tag),
    );
    m.redraw();
  };
  const colorTagsWiring = createColorTagsWiring({
    client: () => shellState.client,
    current: () => shellState.dialogs.getState().colorTagsDialog,
    show: (request) =>
      request === undefined
        ? shellState.dialogs.closeColorTagsDialog()
        : shellState.dialogs.openColorTagsDialog(request),
    changed: () => {
      shellState.fileTagsLoader?.invalidate();
      void refreshTagSummary();
    },
    redraw: () => m.redraw(),
  });
  basketWiring = createBasketWiring(shellState, core);
  imageMapWiring = createImageMapWiring(shellState, core);
  dialogWiring = createDialogWiring(shellState, core);
  actionsWiring = createActionsWiring(shellState);
  previewWiring = createPreviewWiring(shellState, core);
  const culling = createCullingWiring(shellState, {
    viewedPhoto: previewWiring.viewedPhoto,
    openGalleryEntry: (paneId, entry) =>
      previewWiring.openGalleryEntry(shellState.client, paneId, entry),
    loadAllPages: (paneId) => shellState.navigation.loadAllPages(paneId),
    visibleEntries: (paneId, tabId) => {
      const tab = ui(shellState).workspace?.panesById[paneId]?.tabsById[tabId];
      return tab === undefined ? [] : visibleEntriesOf(paneId, tab);
    },
    updateLightboxSettings: (update) => updateLightboxSettings(update),
  });
  cullingWiring = culling;
  /** File operations on what a pane shows; a RAW+JPEG tile brings both files (task 0518). */
  const prepareFileOperationEntries = async (
    paneId: PaneId,
    entries: readonly EntrySummary[],
  ): Promise<readonly EntrySummary[] | undefined> => {
    const prepared = await basketWiring.prepareFileOperationEntries(paneId, entries);
    return prepared === undefined ? undefined : culling.withPartnerEntries(paneId, prepared);
  };
  knowledgeWiring = createKnowledgeWiring(shellState, core);
  assistantWiring = createAssistantWiring(shellState, core);
  chatWiring = createChatWiring(shellState, core);
  const toolsWiring = createToolsWiring(shellState, core);
  const notesViewWiring = createNotesViewWiring(shellState, core);
  imageWiring = createImageWiring(shellState, core);
  treeWiring = createTreeWiring(shellState, core);
  dropWiring = createDropWiring(shellState, () =>
    capabilities(shellState).browserTransferSupported
      ? browserTransferWiring.controller
      : undefined,
  );
  settingsWiring = createSettingsWiring(shellState, core);
  miscWiring = createMiscWiring(shellState, core);
  // The shell's own popups: background activity and the workspace switcher.
  registerMenus(shellState, () => {
    setOverlay(shellState, 'activity', false);
    if (shellState.workspaceDisclosureElement !== undefined) {
      shellState.workspaceDisclosureElement.open = false;
    }
  });
  installModalMenuCloser();
  function closeActivityOnOutsidePointer(event: PointerEvent): void {
    if (
      !isOverlayOpen(shellState, 'activity') ||
      (event.target as Element).closest('.fm-activity-anchor')
    )
      return;
    setOverlay(shellState, 'activity', false);
    m.redraw();
  }

  /** Opens the archive password prompt; resolves `false` when the user cancels. */
  function requestArchivePassword(location: Location, invalid: boolean): Promise<boolean> {
    shellState.dialogs.getState().pendingArchiveCredential?.resolve(false);
    shellState.dialogs.clearArchiveCredential();
    const prompt = (): Promise<boolean> =>
      new Promise<boolean>((resolve) => {
        shellState.dialogs.setPendingArchiveCredential({ location, invalid, resolve });
        m.redraw();
      });
    // A password the person asked to remember is tried once before asking; a wrong one
    // (`invalid`) goes straight to the prompt so it cannot loop.
    if (invalid) return prompt();
    return vnode.attrs.client
      .useRememberedArchivePassword({ location })
      .catch(() => false)
      .then((applied) => (applied ? true : prompt()));
  }

  /** Archive roots whose pending changes the user postponed; asked again once they are reopened. */
  const postponedArchiveEdits = new Set<string>();

  function openLocationUris(): string[] {
    const workspace = ui(shellState).workspace;
    if (workspace === undefined) return [];
    return workspace.paneOrder.flatMap((paneId) => {
      const pane = workspace.panesById[paneId];
      return pane === undefined
        ? []
        : pane.tabOrder.flatMap((tabId) => pane.tabsById[tabId]?.location.uri ?? []);
    });
  }

  /**
   * Offers to write back changes made inside an archive that is stored in another archive once
   * no tab shows it any more. Writing replaces the entry in the containing archive and cannot be
   * undone, so the user is always asked.
   */
  async function reviewArchiveEdits(): Promise<void> {
    if (shellState.dialogs.getState().pendingArchiveEdit !== undefined) return;
    let edits: readonly ArchiveEdit[];
    try {
      edits = await shellState.client.listArchiveEdits();
    } catch {
      return;
    }
    const open = openLocationUris();
    const inUse = (root: string): boolean => open.some((uri) => uri.startsWith(root));
    for (const root of [...postponedArchiveEdits]) {
      if (inUse(root)) postponedArchiveEdits.delete(root);
    }
    const next = edits.find(
      (edit) => !inUse(edit.location.uri) && !postponedArchiveEdits.has(edit.location.uri),
    );
    if (next === undefined) return;
    shellState.dialogs.setPendingArchiveEdit({ edit: next });
    m.redraw();
  }

  async function resolveArchiveEditPrompt(choice: 'save' | 'discard' | 'later'): Promise<void> {
    const prompt = shellState.dialogs.getState().pendingArchiveEdit;
    if (prompt === undefined) return;
    if (choice === 'later') {
      postponedArchiveEdits.add(prompt.edit.location.uri);
    } else {
      try {
        await shellState.client.resolveArchiveEdit({
          location: prompt.edit.location,
          commit: choice === 'save',
        });
      } catch (error) {
        shellState.dialogs.setPendingArchiveEdit({
          edit: prompt.edit,
          error: error instanceof Error ? error.message : String(error),
        });
        m.redraw();
        return;
      }
    }
    shellState.dialogs.setPendingArchiveEdit(undefined);
    m.redraw();
    void reviewArchiveEdits();
  }

  /** Every open tab across every pane, flattened for the native Window menu (task 0133). */
  function nativeMenuWindowTabs(): readonly NativeMenuTab[] {
    const currentWorkspace = ui(shellState).workspace;
    if (currentWorkspace === undefined) return [];
    const tabs: NativeMenuTab[] = [];
    for (const paneId of currentWorkspace.paneOrder) {
      const pane = currentWorkspace.panesById[paneId];
      if (pane === undefined) continue;
      for (const tabId of pane.tabOrder) {
        const projection = pane.tabsById[tabId];
        if (projection === undefined) continue;
        tabs.push({
          paneId,
          tabId,
          tabKey: tabKey(paneId, tabId),
          title: projection.title,
          active: pane.activeTabId === tabId,
        });
      }
    }
    return tabs;
  }

  function syncWindowTitle(): void {
    shellState.windowTitleSink(formatWindowTitle({ workspace: ui(shellState).workspace }));
  }

  function syncNativeMenu(): void {
    if (ui(shellState).runtimeKind !== 'tauri') return;
    const spec: NativeMenuSpec = buildNativeMenuSpec({
      // Client-only actions (Search Knowledge, disk usage, ...) have no backend
      // registry entry, so the menu builder can only find them when they are
      // passed alongside the registered ones - exactly as the command palette
      // and the menu dispatch context already do.
      actions: [
        ...actionsWiring.localisedRegisteredActions(),
        ...actionsWiring.clientOnlyActions(),
      ],
      favouriteActions: actionsWiring.favouriteActions(),
      tabs: nativeMenuWindowTabs(),
      canOpenNewWindow: shellState.client.openWorkspaceWindow !== undefined,
      macEditCommands: ui(shellState).platform === 'macos',
      workspaces: sortWorkspaceSummaries(environment(shellState).workspaceSummaries),
      currentWorkspaceId: ui(shellState).workspace?.id,
      volumes: environment(shellState).volumes,
      connections: environment(shellState).connections,
      systemLocations: environment(shellState).systemLocations,
      unavailableLocations: environment(shellState).unavailableLocations,
    });
    windowHost.publishMenu(spec);
  }

  const nativeMenuDispatchContext: NativeMenuDispatchContext = {
    state: () => ({
      volumes: environment(shellState).volumes,
      connections: environment(shellState).connections,
      systemLocations: environment(shellState).systemLocations,
    }),
    findAction: (id) =>
      actionsWiring.actionsWithFavourites().find((candidate) => candidate.id === id),
    openSettingsDialog: () => {
      settingsWiring.openSettingsDialog();
    },
    openDiagnostics: () => {
      settingsWiring.openSettingsDialog('diagnostics');
    },
    openShortcutsHelp: () => {
      setOverlay(shellState, 'shortcutsHelp', true);
      m.redraw();
    },
    openWalkthroughs: () => {
      setOverlay(shellState, 'walkthroughs', true);
      m.redraw();
    },
    activateTabByKey: (key) => {
      const separator = key.indexOf(':');
      if (separator < 0) return;
      const paneId = key.slice(0, separator);
      const tabId = key.slice(separator + 1);
      if (ui(shellState).workspace?.panesById[paneId]?.activeTabId === tabId) {
        // The Window menu lists every open tab per pane, so clicking one that's already its
        // pane's active/displayed tab is a normal, common case: switching keyboard focus to
        // another pane without changing what it shows - there's no equivalent single click for
        // this in the tab bar (you'd click the pane's content area instead). Routing it through
        // tabController.activateTab would hit its "re-click the same tab" branch, which triggers
        // a background reload without ever updating which pane has focus and can disturb that
        // pane's existing selection. activatePane is the lightweight, no-reload "just switch
        // focus" operation this needs instead.
        void activatePane(shellState.client, paneId).catch(() => undefined);
        return;
      }
      shellState.tabController.activateTab(paneId, tabId);
    },
    activePaneId: () => activeDirectory()?.paneId,
    openNewTab: (paneId) => shellState.tabController.openTab(paneId),
    closeActiveTab: (paneId) => {
      // A focused editor closes its own tab, which asks about unsaved changes first.
      const focusedEditorPaneId = (
        document.activeElement?.closest('.fm-file-editor') as HTMLElement | null
      )?.dataset.editorPaneId as PaneId | undefined;
      const targetPaneId = focusedEditorPaneId ?? paneId;
      const activeTabId = ui(shellState).workspace?.panesById[targetPaneId]?.activeTabId;
      if (activeTabId !== undefined)
        shellState.tabController.requestCloseTab(targetPaneId, activeTabId);
    },
    setSort: (paneId, sort) => globalKeydownHandlerContext.setSort(paneId, sort),
    invokeAction: (action) => {
      const actionContext = shellState.actionCommandController.actionContext();
      if (
        (action.id === 'core.copyName' ||
          action.id === 'core.copyPath' ||
          action.id === 'core.copyRelativePath') &&
        actionContext.selectedEntryIds === undefined
      ) {
        const active = activeDirectory();
        const cursorEntryId =
          active === undefined
            ? undefined
            : shellState.selections.get(activeTabKey(active.paneId))?.cursorEntryId;
        if (cursorEntryId !== undefined) {
          shellState.actionCommandController.invokePaletteAction(action, undefined, {
            ...actionContext,
            selectedEntryIds: [cursorEntryId],
          });
          return;
        }
      }
      shellState.actionCommandController.invokePaletteAction(action, undefined, actionContext);
    },
    openNewWorkspaceWindow: () => {
      const currentWorkspace = ui(shellState).workspace;
      if (currentWorkspace === undefined) return;
      // An ephemeral window forks from the named workspace its own session came from - not from
      // `workspace.id` itself, which is this window's own (possibly unsynced) ephemeral copy.
      // `forkedFrom` is `undefined` for a from-scratch default session, meaning the new window
      // seeds from the hardcoded default too, rather than forking a fork of a fork. A
      // non-ephemeral window (the main/dock window, which always loads the last-active named
      // workspace via `start_workspace`) IS itself the named workspace, so it forks from its own
      // id - otherwise "New Window" from the dock always fell back to the hardcoded default.
      void shellState.client.openWorkspaceWindow?.(
        currentWorkspace.ephemeral ? currentWorkspace.forkedFrom : currentWorkspace.id,
      );
    },
    openWorkspaceWindowById: (workspaceId) => {
      void shellState.client.openWorkspaceWindow?.(workspaceId);
    },
    resyncWorkspace: () => {
      void resyncWorkspace(shellState.client);
    },
    navigateToLocation: (location) => {
      const paneId = activeDirectory()?.paneId;
      if (paneId === undefined) return;
      void shellState.navigation.navigate(paneId, location);
    },
    performEditCommand: (command) => {
      replayEditCommand(command, document.activeElement, (unhandled) => {
        void shellState.client.windowHost.performNativeEditCommand(unhandled);
      });
    },
  };
  const windowHost = createWindowHost({
    host: shellState.client.windowHost,
    state: shellState,
    menuContext: () => nativeMenuDispatchContext,
    openAbout: () => setOverlay(shellState, 'about', true),
    redraw: () => m.redraw(),
  });
  const startWindowTitlebarDrag = windowHost.startTitlebarDrag;

  const windowActivity = createWindowActivity({
    shellState,
    refetchAffectedPanes,
    activatePane,
  });

  const DEFAULT_SORT: readonly SortDescriptor[] = [
    { columnId: 'core.name', direction: 'ascending' },
  ];

  function effectiveSort(sort: readonly SortDescriptor[]): readonly SortDescriptor[] {
    return sort.length === 0 ? DEFAULT_SORT : sort;
  }

  /** Composes the per-tab cache key every runtime-state Map above is keyed by. */
  function tabKey(paneId: PaneId, tabId: TabId): string {
    return `${paneId}:${tabId}`;
  }

  /** The composite key for whichever tab is currently active in `paneId`. */
  function activeTabKey(paneId: PaneId): string {
    const pane = ui(shellState).workspace?.panesById[paneId];
    return tabKey(paneId, pane?.activeTabId ?? '');
  }

  /** Task 0314: the app-wide quick-filter match mode (fuzzy | contains), read from persisted
   * settings so it is global and survives restarts. */
  function quickFilterMatchMode(): QuickFilterMatchMode {
    return ui(shellState).currentSettings?.quickFilterMatchMode ?? DEFAULT_QUICK_FILTER_MATCH_MODE;
  }

  /** Task 0314: flip the global match mode and persist it; every open tab re-filters once the
   * settings write resolves (updateLocationSettings redraws on completion). */
  /** Cmd+click on a row: types the entry's shell-quoted absolute path at the terminal prompt. */
  function insertEntryPathIntoTerminal(entry: EntrySummary): void {
    const path = absolutePathOf(entry.location.uri);
    if (path === undefined) return;
    shellState.insertIntoTerminal?.(shellQuote(path), terminalHost(entry.location));
  }

  function toggleQuickFilterMatchMode(): void {
    const next: QuickFilterMatchMode = quickFilterMatchMode() === 'fuzzy' ? 'contains' : 'fuzzy';
    void updateLocationSettings(shellState.client, (settings) => ({
      ...settings,
      quickFilterMatchMode: next,
    }));
  }

  /** If `entry` came from a content-search results tab (`locationUri`) and has content matches,
   * returns the original content-search query so the viewer can pre-populate and highlight it
   * (task 0089 follow-up) - otherwise `undefined`. Shared by both the double-click/Enter open
   * path and the F3 view shortcut, so pressing either while a search result is selected jumps
   * straight to the match instead of opening a blank/unsearched viewer. */
  function contentSearchInitialQuery(
    locationUri: string,
    entry: EntrySummary,
  ):
    | {
        readonly query: string;
        readonly regex: boolean;
        readonly caseSensitive: boolean;
        readonly wholeWord: boolean;
      }
    | undefined {
    const params = shellState.findFilesParamsByLocationUri.get(locationUri);
    if (params?.contentQuery === undefined || params.contentQuery === '') return undefined;
    // A directory listing refetched via REST (`navigation.load()`, e.g. after a subsequent
    // search batch or a plain tab switch) never carries `contentMatches` - only the live
    // `search.resultsBatch` SSE event does (`EntrySummaryDto` has no such field) - so fall back
    // to whatever that event most recently cached for this entry's location.
    const matches =
      entry.contentMatches ?? shellState.appState?.contentMatches.byEntryUri[entry.location.uri];
    if (matches === undefined || matches.length === 0) return undefined;
    return {
      query: params.contentQuery,
      regex: params.contentRegex,
      caseSensitive: false,
      wholeWord: true,
    };
  }

  function pdfImagePageForEntry(locationUri: string, entry: EntrySummary): number | undefined {
    if (!locationUri.startsWith('search://') || entry.mimeType !== 'application/pdf') {
      return undefined;
    }
    const result = shellState.findFilesPresentationsByLocationUri
      .get(locationUri)
      ?.semanticResults?.find((candidate) => candidate.entryId === entry.id);
    const evidence = result?.bestEvidence;
    return evidence?.chunkKind === 'pdf_image' && evidence.available && !evidence.stale
      ? (
          pdfImageProvenance(evidence.provenanceJson) ??
          pdfPageRenderProvenance(evidence.provenanceJson)
        )?.page
      : undefined;
  }

  /** Recursively sums `entry`'s size (task 0071's Total Commander-style folder-size key, Ctrl+.)
   * and patches its row's `size` field locally once the walk completes - no backend event/delta is
   * involved, so a result that arrives after the user has navigated elsewhere (the entry no longer
   * present in `paneId`'s current listing) is silently discarded rather than misapplied. Only the
   * most recently started calculation is kept - starting a new one implicitly abandons any previous
   * still in flight (mirrors the single-viewer-at-a-time convention elsewhere in this file). */
  function calculateFolderSize(
    client: FileManagerClient,
    paneId: PaneId,
    entry: EntrySummary,
  ): void {
    shellState.folderSizeCalculation?.abort();
    const controller = new AbortController();
    shellState.folderSizeCalculation = controller;
    void client
      .calculateFolderSize({ location: entry.location }, controller.signal)
      .then((result) => {
        if (controller.signal.aborted) return;
        const key = activeTabKey(paneId);
        const current = shellState.directories.get(key);
        if (current === undefined) return;
        shellState.directories.set(key, {
          ...current,
          entries: current.entries.map((candidate) =>
            candidate.id === entry.id ? { ...candidate, size: result.totalBytes } : candidate,
          ),
        });
        // A plain local folder shows one size. Cloud placeholders that are not on this device make
        // the total differ from what is stored locally, so both figures are shown then.
        if (result.onDeviceBytes < result.totalBytes) {
          toast({
            text: t('shell', 'folderSizeOnDevice', {
              total: formatBytes(result.totalBytes),
              onDevice: formatBytes(result.onDeviceBytes),
            }),
          });
        }
        m.redraw();
      })
      .catch((error: unknown) => {
        if (controller.signal.aborted) return;
        toast({
          text: t('shell', 'folderSizeError', {
            name: entry.name,
            error: errorText(error),
          }),
        });
      });
  }

  /** Scans `entry`'s well-known related-file locations (task 0148's macOS uninstaller) and opens
   * the review checklist once discovery completes - discovery itself never deletes anything;
   * deletion only happens if the user confirms the dialog. A discovery failure surfaces as a
   * toast, mirroring {@link calculateFolderSize}'s error handling. */
  function uninstallApplication(
    client: FileManagerClient,
    _paneId: PaneId,
    entry: EntrySummary,
  ): void {
    void client
      .discoverApplicationUninstallCandidates({ location: entry.location })
      .then((result) => {
        shellState.dialogs.openApplicationUninstallDialog({
          bundle: entry,
          productName: result.productName,
          relatedFiles: result.relatedFiles,
        });
        m.redraw();
      })
      .catch((error: unknown) => {
        toast({
          text: t('applicationUninstall', 'discoveryError', {
            name: entry.name,
            error: errorText(error),
          }),
        });
      });
  }

  /** Finds the directory `name` directly inside `parent`, matching case-insensitively (task 0255). */
  async function resolveSyncChild(parent: Location, name: string): Promise<Location | undefined> {
    const wanted = name.toLowerCase();
    const children = await shellState.client.listDirectoryChildren(parent, true);
    const exact = children.find((child) => child.name === name);
    return (exact ?? children.find((child) => child.name.toLowerCase() === wanted))?.location;
  }

  /** Mirrors user navigation between the panes while synchronized browsing is on (task 0255). */
  function wrapSyncedBrowsing(inner: NavigationController): NavigationController {
    shellState.syncedBrowsing = createSyncedBrowsing({
      navigation: inner,
      getWorkspace: () => ui(shellState).workspace,
      resolveChild: resolveSyncChild,
      store: createLocalStorageSyncStore(window.localStorage),
      onChange: () => m.redraw(),
    });
    return shellState.syncedBrowsing.navigation;
  }

  /** Clears every per-tab runtime cache for a closed tab, cancelling its in-flight request. */
  function clearTabState(paneId: PaneId, tabId: TabId): void {
    if (shellState.pluginByPane.get(paneId)?.tabId === tabId)
      shellState.pluginByPane.delete(paneId);
    shellState.basketTabIds.delete(tabId);
    const key = tabKey(paneId, tabId);
    shellState.viewerByTab.get(key)?.controller.dispose();
    shellState.viewerByTab.delete(key);
    previewWiring.releasePreloadIfIdle();
    shellState.editorByTab.get(key)?.controller.dispose();
    shellState.editorByTab.delete(key);
    const diskUsage = shellState.diskUsageByTab.get(key);
    if (diskUsage !== undefined && !diskUsage.progressComplete) {
      diskUsage.abort.abort();
      void shellState.client.cancelDiskUsage(diskUsage.scanId).catch((error: unknown) => {
        console.warn('Failed to cancel disk-usage scan while closing its tab', error);
      });
    }
    shellState.diskUsageByTab.delete(key);
    if (shellState.imageMapTab?.paneId === paneId && shellState.imageMapTab.tabId === tabId) {
      shellState.imageMapTab = undefined;
      shellState.imageMapController?.close();
    }
    shellState.knowledgeSearchByTab.delete(key);
    shellState.themesByTab.delete(key);
    shellState.toolsByTab.delete(key);
    void shellState.notesByTab
      .get(key)
      ?.controller.dispose()
      .then(
        (copy) => {
          if (copy !== undefined) toast({ text: t('notes', 'viewKeptCopy', { name: copy }) });
        },
        (error: unknown) => toast({ text: errorText(error) }),
      );
    shellState.notesByTab.delete(key);
    assistantWiring.forget(shellState.client, key);
    chatWiring.forget(shellState.client, key);
    imageWiring.forget(shellState.client, key);
    shellState.navigation.abort(paneId, tabId);
    shellState.directories.delete(key);
    shellState.selections.delete(key);
    shellState.pendingCursorRestorations.delete(key);
    shellState.sortedEntries.delete(key);
    shellState.sortRequests.delete(key);
    if (shellState.appState !== undefined)
      shellState.appState = applyAppPatches(shellState.appState, deleteQuickFilterDraftPatch(key));
    shellState.quickFilterOpen.delete(key);
    shellState.advancedFilters.clear(key);
    shellState.filteredEntries.delete(key);
    if (shellState.openTerminalTabKeys.delete(key)) shellState.disposeTerminalTab?.(key);
  }

  /** Preserves tab-owned UI state when the authoritative tab moves to another pane. */
  function moveTabState(sourcePaneId: PaneId, targetPaneId: PaneId, tabId: TabId): void {
    moveTabStateImpl(shellState, sourcePaneId, targetPaneId, tabId);
  }

  /** Releases every per-tab cache belonging to a workspace being switched away from. */
  function releaseWorkspaceTabState(outgoing: WorkspaceProjection): void {
    for (const paneId of outgoing.paneOrder) {
      for (const tabId of outgoing.panesById[paneId]?.tabOrder ?? []) {
        clearTabState(paneId, tabId);
      }
    }
  }

  /** Loads every pane's active tab, the currently active pane first (task 0084). */
  let launchWiring: ReturnType<typeof createLaunchWiring> | undefined;

  function loadPanesActiveFirst(loaded: WorkspaceProjection): void {
    void shellState.navigation.load(loaded.activePaneId);
    for (const paneId of loaded.paneOrder) {
      if (paneId !== loaded.activePaneId) void shellState.navigation.load(paneId);
    }
  }

  function workspaceErrorMessage(error: unknown, fallback: string): string {
    if (error instanceof Error) return error.message;
    if (typeof error === 'object' && error !== null) {
      const message = (error as { readonly message?: unknown }).message;
      if (typeof message === 'string' && message.length > 0) return message;
    }
    return fallback;
  }

  /** Flushes any pending layout edit and swaps in an already-fetched workspace projection. */

  /**
   * Switches the active workspace (task 0084): flushes any pending debounced
   * layout edit, releases the outgoing workspace's per-tab caches, restores
   * the target workspace's persisted layout, and loads its active pane's
   * tabs first. Never touches `operations` — running file operations must
   * survive a switch untouched.
   */
  async function switchWorkspace(workspaceId: WorkspaceId): Promise<void> {
    await shellState.workspaceController.switchWorkspace(workspaceId);
  }

  /** Reads open viewers of `uri` again, so a file changed from outside the viewer shows at once. */
  function reloadViewersOf(uri: string): void {
    for (const viewer of shellState.viewerByTab.values()) {
      if (viewer.state.entry.location.uri === uri) viewer.controller.reload();
    }
  }

  function refetchAffectedPanes(
    paneId?: PaneId,
    options?: {
      readonly background?: boolean;
      readonly settleMs?: number;
      readonly force?: boolean;
    },
  ): void {
    treeWiring.refreshDirectoryTree();
    basketWiring.scheduleBasketRefresh();
    const currentWorkspace = ui(shellState).workspace;
    if (currentWorkspace === undefined) return;
    const background = options?.background ?? true;
    for (const candidate of currentWorkspace.paneOrder) {
      const activeTab =
        currentWorkspace.panesById[candidate]?.tabsById[
          currentWorkspace.panesById[candidate]?.activeTabId ?? ''
        ];
      if (shellState.basketTabIds.has(currentWorkspace.panesById[candidate]?.activeTabId ?? ''))
        continue;
      if (activeTab?.location.uri.startsWith('search://')) continue;
      if (paneId !== undefined && candidate !== paneId) continue;
      // Background refreshes are used for opportunistic reloads (e.g. deltas/watch events),
      // while some callers (operation completion) request a foreground reload to guarantee
      // authoritative source/destination listings after mutating actions.
      if (options?.settleMs !== undefined) {
        scheduleSettledRefresh(candidate, options.settleMs, background, options.force === true);
        continue;
      }
      void shellState.navigation.load(candidate, background ? { background: true } : undefined);
    }
  }

  /**
   * Safety-net reload for a pane after a mutating operation. The backend already re-lists the
   * affected panes itself and pushes the result as a directory delta, so reloading immediately
   * made every operation cost two or three full relists of the same folder. This waits `settleMs`
   * and only reloads when no delta or reload reached the pane in the meantime, unless `force`.
   */
  function scheduleSettledRefresh(
    paneId: PaneId,
    settleMs: number,
    background: boolean,
    force: boolean,
  ): void {
    const startingRevision = shellState.directories.get(activeTabKey(paneId))?.revision;
    const pending = shellState.settledRefreshTimers.get(paneId);
    if (pending !== undefined) clearTimeout(pending);
    shellState.settledRefreshTimers.set(
      paneId,
      setTimeout(() => {
        shellState.settledRefreshTimers.delete(paneId);
        if (
          !force &&
          shellState.directories.get(activeTabKey(paneId))?.revision !== startingRevision
        )
          return;
        void shellState.navigation.load(paneId, background ? { background: true } : undefined);
      }, settleMs),
    );
  }

  /**
   * Closes the editors of files that just left their folder (deleted, or moved away). A dirty
   * editor asks first, as any editor close does.
   */
  function closeEditorsOfRemovedFiles(removed: readonly EntrySummary[]): void {
    if (removed.length === 0) return;
    for (const editor of [...shellState.editorByTab.values()]) {
      const file = editor.state.entry.location;
      if (removed.some((entry) => sameFileLocation(entry.location, file))) {
        previewWiring.requestCloseEditorTab(editor.paneId, editor.tabId);
      }
    }
  }

  function applyDelta(paneId: PaneId, delta: DirectoryDelta): void {
    const started = perfStart();
    try {
      applyDeltaUntimed(paneId, delta);
    } finally {
      perfEndAfterPaint('apply-delta-to-paint', started, { type: delta.type });
    }
  }

  function applyDeltaUntimed(paneId: PaneId, delta: DirectoryDelta): void {
    const key = activeTabKey(paneId);
    const current = shellState.directories.get(key);
    basketWiring.scheduleBasketRefresh();
    const revision = delta.type === 'reset' ? delta.snapshot.revision : delta.revision;
    if (current === undefined || current.revision === undefined) {
      refetchAffectedPanes(paneId);
      return;
    }
    if (revision <= current.revision) return;
    if (revision !== current.revision + 1 && delta.type !== 'reset') {
      refetchAffectedPanes(paneId);
      return;
    }
    if (delta.type !== 'reset' && current.hasMore) {
      refetchAffectedPanes(paneId);
      return;
    }
    if (delta.type === 'reset') {
      // Large directories are reset with only their first page. Applying that verbatim would
      // drop every later page the user already loaded and prune the cursor onto page one, so
      // re-fetch instead: background reloads re-hydrate all previously loaded pages.
      if (delta.snapshot.hasMore && delta.snapshot.entries.length < current.entries.length) {
        // The backend already holds the fresh sorted listing, so only the later pages are
        // re-fetched from its cache - a plain reload would make it re-list and re-sort the folder.
        void shellState.navigation.load(paneId, {
          background: true,
          firstSnapshot: delta.snapshot,
        });
        return;
      }
      shellState.navigation.applySnapshot(paneId, delta.snapshot);
      m.redraw();
      return;
    }
    const applied = applyEntryDelta(current.entries, delta);
    if (applied === undefined) {
      refetchAffectedPanes(paneId);
      return;
    }
    closeEditorsOfRemovedFiles(applied.removed);
    shellState.directories.set(key, { ...current, revision, entries: [...applied.entries] });
    const tabId = ui(shellState).workspace?.panesById[paneId]?.activeTabId;
    if (tabId !== undefined) {
      reconcileTabSelection(paneId, tabId, current.entries, applied.entries);
    }
    m.redraw();
  }

  /** What `reconcileSelectionAfterEntryChange` needs from the shell: its selection caches and the
   * pane's visible-entry derivation. */
  const selectionReconcileContext: SelectionReconcileContext = {
    selections: shellState.selections,
    pendingCursorRestorations: shellState.pendingCursorRestorations,
    pendingCreatedLocation: () => shellState.dialogs.getState().pendingCreatedLocation,
    clearPendingCreatedLocation: () => shellState.dialogs.setPendingCreatedLocation(undefined),
    visibleEntries: (key, tab, entries) =>
      entriesFilteredFor(
        key,
        entriesSortedFor(
          key,
          entries,
          effectiveSort(tab?.view.sort ?? []),
          tab?.view.foldersFirst ?? false,
          tab?.location.uri.startsWith('search://') === true,
          shellState.findFilesController.isDocumentHub(tab?.location.uri ?? ''),
        ),
        quickFilterQueryFor(key, tab),
      ),
    now: () => Date.now(),
  };

  function reconcileTabSelection(
    paneId: PaneId,
    tabId: TabId,
    previousEntries: readonly EntrySummary[],
    nextEntries: readonly EntrySummary[],
  ): void {
    reconcileSelectionAfterEntryChange(
      selectionReconcileContext,
      tabKey(paneId, tabId),
      ui(shellState).workspace?.panesById[paneId]?.tabsById[tabId],
      previousEntries,
      nextEntries,
    );
  }

  function activeDirectory(): { paneId: PaneId; location: Location } | undefined {
    const paneId = ui(shellState).workspace?.activePaneId;
    const location =
      paneId === undefined ? undefined : shellState.directories.get(activeTabKey(paneId))?.location;
    return paneId === undefined || location === undefined ? undefined : { paneId, location };
  }

  const terminalHostBridge = createTerminalHostBridge({
    shellState,
    activeDirectory,
    activeTabKey,
  });
  const {
    followFolder: followTerminalFolder,
    folderNames: terminalFolderNames,
    models: terminalModels,
    paneContext: terminalPaneContext,
    permissions: terminalPermissions,
    remember: terminalRemember,
  } = terminalHostBridge;

  const backendEventContext: BackendEventContext = createBackendEventContext({
    shellState,
    // The job starts just after the event: give it a moment before reading.
    indexingFinished: () => {
      // The second read catches a job the host had not started by the first.
      for (const delay of [1_000, 5_000]) setTimeout(() => void labellingJobs.refresh(), delay);
    },
    opsWiring,
    settingsWiring,
    applyChecksumState,
    applyRemoteWorkspaceSnapshot,
    applyDelta,
    refetchAffectedPanes,
    directoryChanged: (location) => treeWiring.directoryChanged(location),
    activeDirectory,
    activeTabKey,
    operationSettled: (operation) => {
      culling.operationSettled(operation);
      dialogWiring.pdfOperationSettled(operation);
    },
  });
  const handleBackendEvent = createBackendEventHandler(backendEventContext);

  /** `dispose()` of the `buildControllers` registry set up in `oninit` (controller-registry.ts). */
  let disposeShellControllers: (() => void) | undefined;
  // Closing the window must not silently drop text typed into an editor.
  let unsavedGuard: UnsavedGuard | undefined;
  const returnLostFocus = createModalFocusFallback(() => {
    const paneId = ui(shellState).workspace?.activePaneId;
    if (paneId !== undefined) shellState.focusPane?.(paneId);
  });
  let removeUnsavedEditors: (() => void) | undefined;
  let lanOfferTimer: ReturnType<typeof setInterval> | undefined;

  const workspaceControllerContext: WorkspaceControllerContext = {
    state: () => ({
      workspace: ui(shellState).workspace,
      workspaceError: environment(shellState).workspaceError,
      workspaceSummaries: environment(shellState).workspaceSummaries,
      workspaceActionError: environment(shellState).workspaceActionError,
      workspaceRequest: shellState.workspaceRequest,
      platform: ui(shellState).platform,
      nativeDragOutSupported: capabilities(shellState).nativeDragOutSupported,
      unsubscribeNativeFileDrops: shellState.unsubscribeNativeFileDrops,
      draggedLocations: ui(shellState).draggedLocations,
      nativeDragSourceInternal: shellState.nativeDragSourceInternal,
      runtimeCapabilities: ui(shellState).runtimeCapabilities,
      systemLocations: environment(shellState).systemLocations,
      volumes: environment(shellState).volumes,
      connections: environment(shellState).connections,
      nativeDropInProgress: ui(shellState).nativeDropInProgress,
      navigation: shellState.navigation,
      flushPendingLayoutUpdate: shellState.flushPendingLayoutUpdate,
    }),
    onInitialWorkspaceReady: (freshInstall) => {
      void launchWiring?.takeReveals();
      if (!freshInstall) return;
      try {
        const key = 'procyon.walkthroughInvitationShown';
        if (localStorage.getItem(key) !== null) return;
        localStorage.setItem(key, '1');
        setUi(shellState, 'walkthroughInvitationVisible', true);
      } catch (error: unknown) {
        console.warn('Could not persist the walkthrough invitation; it will not be shown.', error);
      }
    },
    setWorkspace: (ws) => {
      setUi(shellState, 'workspace', ws);
    },
    setWorkspaceError: (msg) => {
      setEnvironment(shellState, 'workspaceError', msg);
    },
    setWorkspaceSummaries: (summaries) => {
      setEnvironment(shellState, 'workspaceSummaries', summaries);
    },
    setWorkspaceActionError: (msg) => {
      setEnvironment(shellState, 'workspaceActionError', msg);
    },
    setWorkspaceRequest: (ac) => {
      shellState.workspaceRequest = ac;
    },
    setPlatform: (p) => {
      setUi(shellState, 'platform', p);
    },
    setNativeDragOutSupported: (v) => {
      setCapability(shellState, 'nativeDragOutSupported', v);
    },
    setUnsubscribeNativeFileDrops: (fn) => {
      shellState.unsubscribeNativeFileDrops = fn;
    },
    subscribeNativeFileDrops: (callback) =>
      shellState.client.subscribeNativeFileDrops((drop) => {
        callback(drop);
        nativeDrag({ type: 'settled' });
      }, nativeDrag),
    setNativeDragSourceInternal: (v) => {
      shellState.nativeDragSourceInternal = v;
    },
    setOpenTerminalSupported: (v) => {
      setCapability(shellState, 'openTerminalSupported', v);
    },
    setEmbeddedTerminalSupported: (v) => {
      setCapability(shellState, 'embeddedTerminalSupported', v);
    },
    setBrowserTransferSupported: (v) => {
      setCapability(shellState, 'browserTransferSupported', v);
    },
    setCredentialStorage: (v, savable) => {
      setCapability(shellState, 'credentialStorage', v);
      setCapability(shellState, 'savableCredentials', savable);
    },
    setPlatformContextMenuSupported: (v) => {
      setCapability(shellState, 'platformContextMenuSupported', v);
    },
    setNativeIconLoader: (loader) => {
      shellState.nativeIconLoaderSource = loader;
      shellState.nativeIconLoader =
        ui(shellState).currentSettings?.iconTheme === 'native' ? loader : undefined;
    },
    setThumbnailLoader: (loader) => {
      shellState.thumbnailLoader = loader;
    },
    setImageSummaryLoader: (loader) => {
      shellState.imageSummaryLoader = loader;
    },
    setPhotoRecordLoader: (loader) => {
      shellState.photoRecordLoader = loader;
    },
    setFinderTagsLoader: (loader) => {
      shellState.finderTagsLoader = loader;
    },
    setFileTagsLoader: (loader) => {
      shellState.fileTagsLoader = loader;
      // The loader is (re)created when a host connects: the sidebar's tag list loads then too.
      if (loader !== undefined) {
        loader.setDefinitions(environment(shellState).fileTagSummary.map((row) => row.tag));
        void refreshTagSummary();
      }
    },
    setRuntimeCapabilities: (capabilities) => {
      setUi(shellState, 'runtimeCapabilities', capabilities);
    },
    setSystemLocations: (locs) => {
      setEnvironment(shellState, 'systemLocations', locs);
    },
    setSystemLocationsError: (msg) => {
      setEnvironment(shellState, 'systemLocationsError', msg);
    },
    setVolumes: (vols) => {
      setEnvironment(shellState, 'volumes', vols);
    },
    setNetworkHosts: (hosts) => {
      setEnvironment(shellState, 'networkHosts', hosts);
    },
    setVolumesError: (msg) => {
      setEnvironment(shellState, 'volumesError', msg);
    },
    setHomeDirectory: (path) => {
      setEnvironment(shellState, 'homeDirectory', path);
    },
    setConnections: (conns) => {
      setEnvironment(shellState, 'connections', conns);
    },
    setDraggedLocations: (locs) => {
      setUi(shellState, 'draggedLocations', locs);
    },
    setNativeDropInProgress: (v) => {
      setUi(shellState, 'nativeDropInProgress', v);
    },
    setClipboardMessage: (msg) => {
      setRequest(shellState, 'clipboardMessage', msg);
    },
    redraw: () => m.redraw(),
    releaseWorkspaceTabState: (outgoing) => releaseWorkspaceTabState(outgoing),
    loadPanesActiveFirst: (ws) => loadPanesActiveFirst(ws),
    syncWorkspaceViewSettings: () => {
      const settings = ui(shellState).currentSettings;
      if (settings !== undefined) {
        void shellState.settingsController.applyShowHiddenFilesToAllTabs(
          shellState.client,
          settings.showHiddenFiles,
        );
      }
    },
  };

  const tabControllerContext: TabControllerContext = {
    state: () => ({
      workspace: ui(shellState).workspace,
      appState: shellState.appState,
      navigation: shellState.navigation,
      closeTabConfirmation: requests(shellState).closeTabConfirmation,
    }),
    requestCloseEditorTab: (paneId, tabId) => previewWiring.requestCloseEditorTab(paneId, tabId),
    setWorkspace: (ws) => {
      setUi(shellState, 'workspace', ws);
    },
    setAppState: (state) => {
      shellState.appState = state;
    },
    redraw: () => m.redraw(),
    applyCurrentShowHiddenSetting: (client, workspaceId, paneId, tabId, rev) =>
      shellState.settingsController.applyCurrentShowHiddenSetting(
        client,
        workspaceId,
        paneId,
        tabId,
        rev,
      ),
    clearTabState,
    setCloseTabConfirmation: (conf) => {
      setRequest(shellState, 'closeTabConfirmation', conf);
    },
    hasCachedSnapshot: (paneId, tabId) =>
      shellState.directories.get(tabKey(paneId, tabId))?.state.type === 'loaded',
  };

  const settingsControllerContext: SettingsControllerContext = {
    state: () => ({
      settingsDialogOpen: ui(shellState).settingsDialogOpen,
      settingsDisclosureElement: shellState.settingsDisclosureElement,
      currentSettings: ui(shellState).currentSettings,
      plugins: shellState.plugins,
      installedIconThemeId: ui(shellState).installedIconThemeId,
      runtimeKind: ui(shellState).runtimeKind,
      workspace: ui(shellState).workspace,
      directories: shellState.directories,
      navigation: shellState.navigation,
      client: shellState.client,
    }),
    setTheme: (t) => {
      setUi(shellState, 'theme', t);
    },
    setLoadedEntryFormatSettings: (s) => {
      setUi(shellState, 'loadedEntryFormatSettings', s);
    },
    setSettingsDialogOpen: (open) => {
      setUi(shellState, 'settingsDialogOpen', open);
    },
    setCurrentSettings: (s) => {
      setUi(shellState, 'currentSettings', s);
    },
    setInstalledIconThemeId: (id) => {
      setUi(shellState, 'installedIconThemeId', id);
    },
    setNativeIconLoaderEnabled: (enabled) => {
      shellState.nativeIconLoader = enabled ? shellState.nativeIconLoaderSource : undefined;
    },
    setWorkspace: (ws) => {
      setUi(shellState, 'workspace', ws);
    },
    redraw: () => m.redraw(),
  };

  const globalKeydownHandlerContext: GlobalKeydownContext = {
    state: () => ({
      commandPaletteOpen: isOverlayOpen(shellState, 'commandPalette'),
      platform: ui(shellState).platform,
      keybindingRuntime: ui(shellState).keybindingRuntime,
      embeddedTerminalSupported: capabilities(shellState).embeddedTerminalSupported,
      currentSettings: ui(shellState).currentSettings,
      workspace: ui(shellState).workspace,
      selections: shellState.selections,
      directories: shellState.directories,
      get registeredActions() {
        return actionsWiring.keybindingActions();
      },
      plugins: shellState.plugins,
      findFilesOpen: panels(shellState).findFilesOpen,
      archiveCreateRequest: shellState.dialogs.getState().archiveCreateRequest,
      createDirectoryOpen: shellState.dialogs.getState().createDirectoryOpen,
      createFileOpen: shellState.dialogs.getState().createFileOpen,
      createLinkOpen: shellState.dialogs.getState().createLinkRequest !== undefined,
      appState: shellState.appState,
      shortcutsHelpOpen: isOverlayOpen(shellState, 'shortcutsHelp'),
      tabController: shellState.tabController,
      opsController: shellState.opsController,
      navigation: shellState.navigation,
    }),
    collectIntoBasketIfVisible: () => {
      const currentWorkspace = ui(shellState).workspace;
      if (!basketWiring.basketVisible()) return false;
      if (
        currentWorkspace !== undefined &&
        shellState.basketTabIds.has(
          currentWorkspace.panesById[currentWorkspace.activePaneId]?.activeTabId ?? '',
        )
      ) {
        return false;
      }
      basketWiring.collectSelection();
      return true;
    },
    removeFromBasketIfActive: () => {
      const currentWorkspace = ui(shellState).workspace;
      if (currentWorkspace === undefined) return false;
      return basketWiring.removeSelectedBasketItems(currentWorkspace.activePaneId);
    },
    prepareFileOperationEntries,
    clipboard: miscWiring.clipboard,
    getViewer: (paneId) => {
      const tabId = ui(shellState).workspace?.panesById[paneId]?.activeTabId;
      return tabId === undefined ? undefined : shellState.viewerByTab.get(tabKey(paneId, tabId));
    },
    stepGallery: (paneId, delta) => previewWiring.stepGallery(shellState.client, paneId, delta),
    lightboxSettings: () => ui(shellState).currentSettings?.lightbox ?? DEFAULT_LIGHTBOX_SETTINGS,
    updateLightboxSettings: updateLightboxSettings,
    closeViewer: (paneId) => previewWiring.closeViewer(paneId),
    getLastQuickFilterQuery: (paneId) =>
      shellState.lastQuickFilterQueryByTabKey.get(activeTabKey(paneId)),
    setOverlay: (id, open) => {
      setOverlay(shellState, id, open);
    },
    setClipboardMessage: (msg) => {
      setRequest(shellState, 'clipboardMessage', msg);
    },
    setArchiveCreateRequest: (req) => {
      if (req !== undefined) shellState.dialogs.openArchiveCreate(req);
    },
    setCreateDirectoryOpen: (open) => {
      if (open) shellState.dialogs.openCreateDirectory();
      else shellState.dialogs.cancelCreateDirectory();
    },
    setCreateFileOpen: (open) => {
      if (open) shellState.dialogs.openCreateFile();
      else shellState.dialogs.cancelCreateFile();
    },
    openCreateLink: (target, destination) =>
      shellState.dialogs.openCreateLink({ target, destination }),
    setAppState: (state) => {
      shellState.appState = state;
    },
    setQuickFilterOpen: (key, open) => {
      shellState.quickFilterOpen.set(key, open);
    },
    setActiveTabQuickFilter: (paneId, query) => {
      const liveWorkspace = ui(shellState).workspace;
      const pane = liveWorkspace?.panesById[paneId];
      const tab = pane === undefined ? undefined : pane.tabsById[pane.activeTabId];
      if (liveWorkspace === undefined || tab === undefined) return;
      const key = activeTabKey(paneId);
      const previous = tab.view.quickFilter?.query ?? '';
      if (query === undefined) {
        if (previous.length > 0) shellState.lastQuickFilterQueryByTabKey.set(key, previous);
        shellState.quickFilterOpen.set(key, false);
      } else {
        shellState.quickFilterOpen.set(key, true);
      }
      if (shellState.appState !== undefined)
        shellState.appState = applyAppPatches(
          shellState.appState,
          deleteQuickFilterDraftPatch(key),
        );
      void dispatchWorkspaceCommand(
        shellState.client,
        {
          type: 'updateView',
          workspaceId: liveWorkspace.id,
          paneId,
          tabId: tab.id,
          patch: {
            quickFilter:
              query === undefined ? { type: 'clear' } : { type: 'set', filter: { query } },
          },
          expectedRevision: liveWorkspace.revision,
        },
        (next) => {
          setUi(shellState, 'workspace', next);
        },
      ).catch(() => undefined);
    },
    activeDirectory,
    activeTabKey,
    activeTabOwnsKeys: () => {
      const paneId = ui(shellState).workspace?.activePaneId;
      if (paneId === undefined) return false;
      const key = activeTabKey(paneId);
      return shellState.toolsByTab.has(key) || shellState.notesByTab.has(key);
    },
    actionsWithFavourites: actionsWiring.actionsWithFavourites,
    openFindFiles: () => shellState.findFilesController.openFindFiles(),
    toggleBranchView: () => shellState.findFilesController.toggleBranchView(),
    toggleSyncBrowsing: () => shellState.syncedBrowsing?.toggle(),
    replaceClipboard: miscWiring.replaceClipboard,
    resolvePasteClipboard: miscWiring.resolvePasteClipboard,
    selectedLocations: () => {
      const locations = miscWiring.selectedLocations();
      const active = activeDirectory();
      return active === undefined ? locations : culling.withPartners(active.paneId, locations);
    },
    cullViewed: culling.cullViewed,
    withPartners: culling.withPartners,
    invokeActionById: (actionId, parameters, context) =>
      shellState.actionCommandController.invokeActionById(actionId, parameters, context),
    openViewer: (paneId, entry, initialSearch, openMetadata) =>
      previewWiring.openViewer(shellState.client, paneId, entry, initialSearch, openMetadata),
    openLightbox: (paneId, entry, sourcePaneId) =>
      previewWiring.openLightbox(shellState.client, paneId, entry, sourcePaneId),
    openEditor: (paneId, entry) => previewWiring.openEditor(shellState.client, paneId, entry),
    uninstallApplication: (paneId, entry) => uninstallApplication(shellState.client, paneId, entry),
    calculateFolderSize: (paneId, entry) => calculateFolderSize(shellState.client, paneId, entry),
    actionContext: () => shellState.actionCommandController.actionContext(),
    commandAvailabilityContext: (selectedEntries, paneId) =>
      shellState.actionCommandController.commandAvailabilityContext(selectedEntries, paneId),
    contentSearchInitialQuery,
    pdfImagePageForEntry,
    refetchAffectedPanes,
    platformActionParameters: (actionId, selectedEntries, directoryLocation) =>
      shellState.actionCommandController.platformActionParameters(
        actionId,
        selectedEntries,
        directoryLocation,
      ),
    activatePane: (paneId) => activatePane(shellState.client, paneId),
    focusPane: (paneId) => {
      if (shellState.focusPane !== undefined) shellState.focusPane(paneId);
      else void activatePane(shellState.client, paneId);
    },
    focusViewer: miscWiring.focusViewer,
    focusViewerSearch: miscWiring.focusViewerSearch,
    scrollViewer: miscWiring.scrollViewer,
    toggleTerminal: () => {
      if (!terminalAvailable(shellState)) return;
      const key = treeWiring.activeTerminalTabKey();
      if (key === undefined) return;
      if (shellState.openTerminalTabKeys.has(key)) {
        shellState.openTerminalTabKeys.delete(key);
      } else {
        shellState.openTerminalTabKeys.add(key);
        focusOpenedTerminal(
          () => m.redraw.sync(),
          () => shellState.focusTerminal?.() ?? false,
        );
      }
    },
    toggleDirectoryTree: treeWiring.toggleDirectoryTree,
    toggleOperationCentre: opsWiring.toggleOperationCentre,
    redraw: () => m.redraw(),
    setSort: (paneId, sort) => {
      const liveWorkspace = ui(shellState).workspace;
      const pane = liveWorkspace?.panesById[paneId];
      const tab = pane === undefined ? undefined : pane.tabsById[pane.activeTabId];
      if (liveWorkspace === undefined || tab === undefined) return;
      void dispatchWorkspaceCommand(
        shellState.client,
        {
          type: 'updateView',
          workspaceId: liveWorkspace.id,
          paneId,
          tabId: tab.id,
          patch: { sort: [...sort] },
          expectedRevision: liveWorkspace.revision,
        },
        (next) => {
          setUi(shellState, 'workspace', next);
        },
      )
        .then(() => {
          if (ui(shellState).workspace?.panesById[paneId]?.activeTabId === tab.id) {
            void shellState.navigation.load(paneId, { background: true });
          }
        })
        .catch(() => undefined);
    },
    swapPaneTabSets: (paneAId, paneBId) => {
      swapPaneTabSets(shellState, paneAId, paneBId);
    },
    requestLocationEdit: (paneId) => requestLocationEdit(paneId),
    openMultiRenameForActivePane: () => {
      const active = activeDirectory();
      if (active === undefined) return;
      const key = activeTabKey(active.paneId);
      const directory = shellState.directories.get(key);
      if (directory === undefined) return;
      const selection = shellState.selections.get(key);
      const selected = getSelectedEntries(selection, directory.entries).filter(
        (entry) => !isParentEntry(entry.id),
      );
      // Total Commander's Multi Rename Tool defaults to every entry in the directory when
      // nothing is selected, rather than requiring a selection first.
      const entriesToRename =
        selected.length > 0
          ? selected
          : directory.entries.filter((entry) => !isParentEntry(entry.id));
      const firstEntry = entriesToRename[0];
      if (firstEntry === undefined) return;
      const firstParent = parentLocation(firstEntry.location);
      const singleParent = entriesToRename.every((entry) => {
        const parent = parentLocation(entry.location);
        return parent.providerId === firstParent.providerId && parent.uri === firstParent.uri;
      });
      const selectedIds = new Set(entriesToRename.map((entry) => entry.id));
      shellState.dialogs.openMultiRename(
        entriesToRename,
        singleParent ? firstParent : undefined,
        new Set(
          singleParent
            ? directory.entries
                .filter((entry) => !selectedIds.has(entry.id))
                .map((entry) => entry.name)
            : [],
        ),
      );
      m.redraw();
    },
    openPropertiesForActivePane: () => {
      const active = activeDirectory();
      if (active === undefined) return;
      const key = activeTabKey(active.paneId);
      const directory = shellState.directories.get(key);
      if (directory === undefined) return;
      const selection = shellState.selections.get(key);
      const entries = getSelectedEntriesOrCursor(selection, directory.entries).filter(
        (entry) => !isParentEntry(entry.id),
      );
      if (entries.length === 0) return;
      shellState.dialogs.openProperties(entries);
      m.redraw();
    },
    quitApplication: () => {
      if (ui(shellState).keybindingRuntime !== 'desktop') return;
      void shellState.client.quit?.();
    },
    startComparison: () => shellState.comparisonController.startComparison('sizeAndTimestamp'),
    calculateChecksums: () => {
      setOverlay(shellState, 'checksum', true);
      shellState.checksumController.calculateChecksums(CHECKSUM_ALGORITHMS);
    },
    findDuplicates: () => {
      setOverlay(shellState, 'duplicates', true);
      shellState.checksumController.findDuplicates();
    },
    openDiskUsage: opsWiring.openDiskUsage,
    invokeClientAction: dialogWiring.invokeClientAction,
    openSemanticAssistant: knowledgeWiring.openSemanticAssistant,
    openKnowledgeSearch: knowledgeWiring.openKnowledgeSearch,
    openSettingsDialog: settingsWiring.openSettingsDialog,
  };

  const findFilesControllerContext: FindFilesControllerContext = {
    state: () => ({
      findFilesOpen: panels(shellState).findFilesOpen,
      findFilesRoot: panels(shellState).findFilesRoot,
      findFilesSearchId: panels(shellState).findFilesSearchId,
      findFilesError: panels(shellState).findFilesError,
      findFilesGeneration: shellState.findFilesGeneration,
      findFilesRootsByLocationUri: shellState.findFilesRootsByLocationUri,
      findFilesPresentationsByLocationUri: shellState.findFilesPresentationsByLocationUri,
      findFilesParamsByLocationUri: shellState.findFilesParamsByLocationUri,
      findFilesQueriesByLocationUri: shellState.findFilesQueriesByLocationUri,
      activeDirectory: activeDirectory(),
      workspace: ui(shellState).workspace,
      client: shellState.client,
      documentHubSettings:
        ui(shellState).currentSettings?.documentHub ?? DEFAULT_DOCUMENT_HUB_SETTINGS,
    }),
    setFindFilesOpen: (open) => {
      setPanel(shellState, 'findFilesOpen', open);
    },
    setFindFilesRoot: (root) => {
      setPanel(shellState, 'findFilesRoot', root);
    },
    setFindFilesSearchId: (searchId) => {
      setPanel(shellState, 'findFilesSearchId', searchId);
      if (searchId !== undefined) {
        for (const event of shellState.deferredSearchResultBatches.get(searchId) ?? []) {
          handleBackendEvent(event);
        }
        shellState.deferredSearchResultBatches.delete(searchId);
      }
    },
    setFindFilesTargetPane: (searchId, paneId) => {
      shellState.findFilesTargetPaneBySearchId.set(searchId, paneId);
      for (const event of shellState.deferredSearchResultBatches.get(searchId) ?? []) {
        handleBackendEvent(event);
      }
      shellState.deferredSearchResultBatches.delete(searchId);
    },
    clearFindFilesTargetPane: (searchId) => {
      shellState.findFilesTargetPaneBySearchId.delete(searchId);
    },
    setFindFilesSearchStartPending: (pending) => {
      shellState.pendingFindFilesStarts = Math.max(
        0,
        shellState.pendingFindFilesStarts + (pending ? 1 : -1),
      );
      if (shellState.pendingFindFilesStarts === 0) shellState.deferredSearchResultBatches.clear();
      m.redraw();
    },
    setFindFilesError: (error) => {
      setPanel(shellState, 'findFilesError', error);
    },
    setFindFilesGeneration: (generation) => {
      shellState.findFilesGeneration = generation;
    },
    getSearchExecutionMode: (searchId) =>
      shellState.findFilesExecutionModesBySearchId.get(searchId),
    getSearchSkippedByIgnoreRules: (searchId) =>
      shellState.findFilesSkippedBySearchId.get(searchId),
    getPaneLocationUri: (paneId) => {
      const pane = ui(shellState).workspace?.panesById[paneId];
      return pane?.tabsById[pane.activeTabId]?.location.uri;
    },
    openTabAt: (paneId, location, historyOrigin) =>
      shellState.tabController.openTabAt(paneId, location, historyOrigin),
    navigateTo: async (paneId, location) => {
      await shellState.navigation.navigate(paneId, location);
      const pane = ui(shellState).workspace?.panesById[paneId];
      if (
        pane?.tabsById[pane.activeTabId]?.location.uri === location.uri &&
        shellState.findFilesController.isDocumentHub(location.uri)
      ) {
        await shellState.navigation.load(paneId, { background: true, allPages: true });
      }
    },
    reportLimitations: (message) => toast({ text: t('search', 'filterLimitations', { message }) }),
    notify: (message) => {
      toast({ text: message });
    },
    resolveHubRoot: (path) => {
      const active = activeDirectory()?.location;
      // Resolve against the active folder when it is on the local file system (or the mock one),
      // whatever the provider calls itself; otherwise against the local root.
      const base =
        active !== undefined && /^(file|mock):/u.test(active.uri)
          ? active
          : { providerId: 'local', uri: 'file:///' };
      if (path.startsWith('~') && environment(shellState).homeDirectory === undefined)
        return undefined;
      return locationForPath(base, path, environment(shellState).homeDirectory);
    },
    redraw: () => m.redraw(),
  };

  const comparisonControllerContext: ComparisonControllerContext = {
    state: () => ({
      comparison: panels(shellState).comparisonState,
      workspace: ui(shellState).workspace,
      client: shellState.client,
    }),
    setState: (next) => {
      setPanel(shellState, 'comparisonState', next);
    },
    redraw: () => m.redraw(),
  };

  const syncProfileControllerContext: SyncProfileControllerContext = {
    state: () => ({
      client: shellState.client,
      settings: ui(shellState).currentSettings,
      get runTarget() {
        const current = ui(shellState).workspace;
        return current === undefined
          ? undefined
          : { workspaceId: current.id, paneId: current.activePaneId };
      },
    }),
    updateSettings: (update) => updateLocationSettings(shellState.client, update),
    notify: (message) => toast({ text: message }),
    redraw: () => m.redraw(),
    newId: () => crypto.randomUUID(),
    now: () => new Date(),
    sleep: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
  };

  /** Folders shown by the selected tabs in the first two panes. */
  function paneFolderLocations(): { left?: Location; right?: Location } {
    const current = ui(shellState).workspace;
    if (current === undefined) return {};
    const locationOf = (index: number): Location | undefined => {
      const pane = current.panesById[current.paneOrder[index] ?? ''];
      return pane?.tabsById[pane.activeTabId]?.location;
    };
    const left = locationOf(0);
    const right = locationOf(1);
    return {
      ...(left === undefined ? {} : { left }),
      ...(right === undefined ? {} : { right }),
    };
  }

  const checksumControllerContext: ChecksumControllerContext = {
    state: () => ({
      checksum: panels(shellState).checksumState,
      duplicate: panels(shellState).duplicateState,
      workspace: ui(shellState).workspace,
      client: shellState.client,
      get selectedEntries() {
        const active = activeDirectory();
        if (active === undefined) return [];
        const key = activeTabKey(active.paneId);
        return getSelectedEntriesOrCursor(
          shellState.selections.get(key),
          shellState.directories.get(key)?.entries ?? [],
        );
      },
      activeLocation: activeDirectory()?.location,
    }),
    setChecksumState: applyChecksumState,
    setDuplicateState: (next) => {
      setPanel(shellState, 'duplicateState', next);
    },
    // Reuses the same operation call `core.delete` makes, so duplicate
    // deletion inherits its confirmation, conflict handling and audit trail
    // instead of introducing a second delete path (spec §35, task 0077).
    requestDelete: (locations) => {
      if (locations.length === 0) return;
      void shellState.opsController.delete(
        [...locations],
        ui(shellState).currentSettings?.confirmPermanentDelete === false,
        false,
      );
    },
    redraw: () => m.redraw(),
  };

  const requestLocationEdit = (paneId: PaneId): void => {
    shellState.locationEditRequests.set(
      paneId,
      (shellState.locationEditRequests.get(paneId) ?? 0) + 1,
    );
    m.redraw();
  };
  /** Opens the template picker, optionally with one template selected, and loads the catalogue (task 0312). */
  const openNewFromTemplate = (location: Location | undefined, templateId?: string): void => {
    shellState.dialogs.openNewFromTemplate(location, templateId);
    // The picker lists app, folder and plugin templates; the backend answers with all three.
    // On failure the picker keeps offering the app templates from settings, and says so.
    void shellState.client.listFileTemplates().then(
      (entries) => {
        shellState.dialogs.setNewFromTemplateEntries(entries);
        m.redraw();
      },
      (error: unknown) => {
        console.warn('Loading file templates failed', error);
        toast({ text: t('newFromTemplate', 'loadFailed') });
      },
    );
  };
  const actionCommandControllerContext: ActionCommandControllerContext = {
    state: () => ({
      commandPaletteOpen: isOverlayOpen(shellState, 'commandPalette'),
      contextMenu: requests(shellState).contextMenu,
      commandPaletteRecency: shellState.commandPaletteRecency,
      activeDirectory: activeDirectory(),
      selections: shellState.selections,
      directories: shellState.directories,
      currentSettings: ui(shellState).currentSettings,
      client: shellState.client,
      registeredActions: [
        ...environment(shellState).registeredActions,
        ...actionsWiring.mediaQueueActions(),
      ],
      plugins: shellState.plugins,
      workspace: ui(shellState).workspace,
      navigation: shellState.navigation,
      opsController: shellState.opsController,
      getSelectedEntries: getSelectedEntriesOrCursor,
      clipboard: miscWiring.clipboard(),
      openTerminalSupported: capabilities(shellState).openTerminalSupported,
      browserTransferSupported: capabilities(shellState).browserTransferSupported,
      gitRepositoryLoader: gitRepositoryLoader(),
    }),
    setCommandPaletteOpen: (open) => {
      setOverlay(shellState, 'commandPalette', open);
    },
    setContextMenu: (menu) => {
      setRequest(shellState, 'contextMenu', menu);
    },
    getActiveTabKey: (paneId) => activeTabKey(paneId),
    dispatchSelectionAction: (paneId, action) => {
      const dispatch = shellState.selectionDispatchers.get(paneId);
      if (dispatch === undefined) return false;
      dispatch(action);
      return true;
    },
    openPluginPane: previewWiring.openPluginPane,
    prepareFileOperationEntries,
    replaceClipboard: (next) => miscWiring.replaceClipboard(next),
    resolvePasteClipboard: miscWiring.resolvePasteClipboard,
    toast: (options) => toast(options),
    openCreateDirectory: (location) => shellState.dialogs.openCreateDirectory(location),
    openNewFromTemplate: (location) => openNewFromTemplate(location),
    openFinderTagsDialog: (request) => shellState.dialogs.openFinderTagsDialog(request),
    openColorTagsDialog: (entries) => void colorTagsWiring.open(entries),
    openSpotlightCommentDialog: (request) => shellState.dialogs.openSpotlightCommentDialog(request),
    openDownloadConfirmDialog: (request) => shellState.dialogs.openDownloadConfirmDialog(request),
    runWiredAction: (actionId, directory, entries) => {
      const file = entries[0];
      if (actionId === 'core.findSimilar' && file !== undefined) {
        shellState.findFilesController.findSimilar(file);
        return true;
      }
      return (
        cleanupReportWiring.runAction(actionId) ||
        browserTransferWiring.runAction(actionId, directory, entries)
      );
    },
    openTerminalPickerDialog: (request) => shellState.dialogs.openTerminalPickerDialog(request),
    setArchiveCreateRequest: (request) => shellState.dialogs.openArchiveCreate(request),
    withPartners: culling.withPartners,
    calculateChecksums: () => {
      setOverlay(shellState, 'checksum', true);
      shellState.checksumController.calculateChecksums(CHECKSUM_ALGORITHMS);
    },
    findDuplicates: () => {
      setOverlay(shellState, 'duplicates', true);
      shellState.checksumController.findDuplicates();
    },
    openDiskUsage: opsWiring.openDiskUsage,
    invokeClientAction: dialogWiring.invokeClientAction,
    openPropertiesForActivePane: () => globalKeydownHandlerContext.openPropertiesForActivePane(),
    openMultiRenameForActivePane: () => globalKeydownHandlerContext.openMultiRenameForActivePane(),
    toggleBranchView: () => shellState.findFilesController.toggleBranchView(),
    openDocumentHub: () => shellState.findFilesController.openDocumentHub(),
    toggleSyncBrowsing: () => shellState.syncedBrowsing?.toggle(),
    openDocumentSummary: (_paneId, entry) => {
      const currentWorkspace = ui(shellState).workspace;
      if (!capabilities(shellState).semanticAssistantAvailable) return;
      if (currentWorkspace === undefined) return;
      shellState.dialogs.openDocumentSummaryDialog({ workspaceId: currentWorkspace.id, entry });
      m.redraw();
    },
    openSemanticAssistant: knowledgeWiring.openSemanticAssistant,
    openChat: () => void chatWiring.openChat(),
    openSettings: () => settingsWiring.openSettingsDialog(),
    openVault: () => setOverlay(shellState, 'vault', true),
    openTrash: () => setOverlay(shellState, 'trash', true),
    openEncryptedFolder: () => setOverlay(shellState, 'encryptedFolder', true),
    unlockVault: askToUnlock,
    lockVault: (location) => {
      void shellState.client.lockEncryptedFolder(location).catch((error: unknown) => {
        toast({ text: errorText(error) });
      });
    },
    openImage: () => void imageWiring.openImage(),
    openKnowledgeSearch: knowledgeWiring.openKnowledgeSearch,
    openThemes: knowledgeWiring.openThemes,
    openTools: (tool) => void toolsWiring.openTools(tool),
    openNotesView: () => void notesViewWiring.openNotesView(),
    uninstallApplication: (paneId, entry) =>
      globalKeydownHandlerContext.uninstallApplication(paneId, entry),
    calculateFolderSize: (paneId, entry) =>
      globalKeydownHandlerContext.calculateFolderSize(paneId, entry),
    openLightbox: (paneId, entry) => globalKeydownHandlerContext.openLightbox(paneId, entry),
    requestRename: (paneId, entryIds) => {
      const revision = (shellState.renameRequests.get(paneId)?.revision ?? 0) + 1;
      shellState.renameRequests.set(paneId, { revision, entryIds });
      m.redraw();
    },
    requestLocationEdit,
    openCreateLink: (target, destination) =>
      shellState.dialogs.openCreateLink({ target, destination }),
    toggleDirectoryTree: treeWiring.toggleDirectoryTree,
    toggleOperationCentre: opsWiring.toggleOperationCentre,
    redraw: () => m.redraw(),
  };

  const paneContentBuilderContext: PaneContentContext = {
    labellingJobs,
    state: () => ({
      assistantByTab: shellState.assistantByTab,
      chatByTab: shellState.chatByTab,
      imageByTab: shellState.imageByTab,
      homeDirectory: environment(shellState).homeDirectory,
      workspace: ui(shellState).workspace,
      currentSettings: ui(shellState).currentSettings,
      systemLocations: environment(shellState).systemLocations,
      systemLocationsError: environment(shellState).systemLocationsError,
      volumes: environment(shellState).volumes,
      volumesError: environment(shellState).volumesError,
      networkHosts: environment(shellState).networkHosts,
      connections: environment(shellState).connections,
      unavailableLocations: environment(shellState).unavailableLocations,
      nativeIconLoader: shellState.nativeIconLoader,
      thumbnailLoader: shellState.thumbnailLoader,
      imageSummaryLoader: shellState.imageSummaryLoader,
      photoRecordLoader: shellState.photoRecordLoader,
      finderTagsLoader: shellState.finderTagsLoader,
      fileTagsLoader: shellState.fileTagsLoader,
      get gitRepositoryLoader() {
        return gitRepositoryLoader();
      },
      plugins: shellState.plugins,
      platform: ui(shellState).platform,
      keybindingRuntime: ui(shellState).keybindingRuntime,
      registeredActions: environment(shellState).registeredActions,
      draggedLocations: ui(shellState).draggedLocations,
      nativeDragOutSupported: capabilities(shellState).nativeDragOutSupported,
      nativeDropInProgress: ui(shellState).nativeDropInProgress,
      appState: shellState.appState,
      operations: Object.values(panels(shellState).operations.byId).filter(
        (operation): operation is Operation => operation !== undefined,
      ),
      contextMenu: requests(shellState).contextMenu,
      directories: shellState.directories,
      selections: shellState.selections,
      selectionDispatchers: shellState.selectionDispatchers,
      sortedEntries: shellState.sortedEntries,
      sortRequests: shellState.sortRequests,
      cursorLoadTokens: shellState.cursorLoadTokens,
      viewerByTab: shellState.viewerByTab,
      editorByTab: shellState.editorByTab,
      pluginByPane: shellState.pluginByPane,
      diskUsageByTab: shellState.diskUsageByTab,
      knowledgeSearchByTab: shellState.knowledgeSearchByTab,
      themesByTab: shellState.themesByTab,
      toolsByTab: shellState.toolsByTab,
      notesByTab: shellState.notesByTab,
      knowledgeAnswerRevision: shellState.knowledgeAnswerRevision,
      navigation: shellState.navigation,
      workspaceController: shellState.workspaceController,
      opsController: shellState.opsController,
      fileTagSummary: environment(shellState).fileTagSummary,
    }),
    switchGitBranch: gitWiring.switchBranch,
    updateLightboxSettings: updateLightboxSettings,
    syncGit: gitWiring.sync,
    getRenameRequest: (paneId) => shellState.renameRequests.get(paneId),
    getLocationEditRequest: (paneId) => shellState.locationEditRequests.get(paneId),
    clipboard: miscWiring.clipboard,
    // A getter: the capability is only known once the runtime capabilities have loaded.
    get browserTransfer() {
      return capabilities(shellState).browserTransferSupported
        ? browserTransferWiring.controller
        : undefined;
    },
    locationDrop: {
      over: (...args) => dropWiring.locationDrop.over(...args),
      drop: (...args) => dropWiring.locationDrop.drop(...args),
    },
    dropWritable: (location) => treeWiring.treeDropWritable(location),
    selectTab: (paneId, tabId) => selectTab(shellState.client, paneId, tabId),
    onSelectionAction: (key) => shellState.pendingCursorRestorations.delete(key),
    getEditorLinkHandlers: previewWiring.editorLinkHandlers,
    notesController: () => shellState.notesController,
    getImageMapPane: imageMapWiring.imageMapPane,
    openAssistant: (paneId) => void assistantWiring.openAssistant(paneId),
    imageActions: {
      patch: (key, changes) => imageWiring.patch(key, changes),
      generate: (key) => imageWiring.generate(shellState.client, key),
      stop: (key) => imageWiring.stop(shellState.client, key),
      select: (key, imageId) => imageWiring.select(shellState.client, key, imageId),
      save: (key, input) => imageWiring.save(shellState.client, key, input),
      discard: (key) => imageWiring.discard(shellState.client, key),
      regenerate: (key) => imageWiring.regenerate(shellState.client, key),
      selectGeneration: (key, generationId) =>
        imageWiring.selectGeneration(shellState.client, key, generationId),
      newPrompt: (key) => imageWiring.newPrompt(shellState.client, key),
      applyPrompt: (key, prompt) => imageWiring.applyPrompt(key, prompt),
      deletePrompt: (promptId) => imageWiring.deletePrompt(shellState.client, promptId),
      useSource: (key) => imageWiring.useSource(key),
      clearSource: (key) => imageWiring.clearSource(key),
    },
    imageSaveFolder: (key) => imageWiring.saveFolder(key),
    imageSaveFolders: (key) => imageWiring.saveFolders(key),
    imageFileNamesIn: (folder) => imageWiring.fileNamesIn(folder),
    // The chat pane's settings icon goes to the endpoints and roles, not to the semantic section.
    openChatSettings: () => settingsWiring.openSettingsDialog('llm'),
    // The image pane's settings icon goes to the endpoints and roles, not to the semantic section.
    openImageSettings: () => settingsWiring.openSettingsDialog('llm'),
    chatFolderAvailable: (key) => chatWiring.folderAvailable(key),
    chatFollowedFolder: (key) => chatWiring.followedFolder(key),
    chatFolderSelection: (key) => chatWiring.folderSelection(key),
    openNewTab: (paneId) => shellState.tabController.openTab(paneId),
    chatActions: {
      newConversation: (key) => chatWiring.newConversation(shellState.client, key),
      select: (key, id) => chatWiring.select(shellState.client, key, id),
      rename: (key, id, title) => chatWiring.rename(shellState.client, key, id, title),
      remove: (key, id) => chatWiring.remove(shellState.client, key, id),
      fork: (key, keep) => chatWiring.fork(shellState.client, key, keep),
      rewind: (key, keep) => chatWiring.rewind(shellState.client, key, keep),
      setThinking: (key, effort) => chatWiring.setThinking(key, effort),
      setPermissionMode: (key, mode) => chatWiring.setPermissionMode(key, mode),
      send: (key, draft, skill) => chatWiring.send(shellState.client, key, draft, skill),
      takeBackQueued: (key) => chatWiring.takeBackQueued(key),
      loadMenu: (key) => void chatWiring.loadMenu(shellState.client, key),
      retry: (key) => chatWiring.retry(shellState.client, key),
      stop: (key) => chatWiring.stop(shellState.client, key),
      approve: (key, id, decision) => chatWiring.approve(shellState.client, key, id, decision),
      toggleAutoApprove: (key) => chatWiring.toggleAutoApprove(key),
      attachFolder: (key) => chatWiring.attachFolder(key),
      attachSelection: (key) => chatWiring.attachSelection(key),
      attachFileContents: (key) => chatWiring.attachFileContents(shellState.client, key),
      detach: (key, id) => chatWiring.detach(key, id),
      prepareImagePaste: () => chatWiring.prepareImagePaste(shellState.client),
      pasteImages: (key, files) => void chatWiring.pasteImages(shellState.client, key, files),
      removeImage: (key, id) => chatWiring.removeImage(key, id),
      remember: async (words, tool) => {
        await shellState.client.rememberAgentLesson({ words, ...(tool ? { tool } : {}) });
        toast({ text: t('agentLessons', 'remembered') });
      },
    },
    assistantActions: {
      send: (key, draft) => void assistantWiring.send(shellState.client, key, draft),
      stop: (key) => assistantWiring.stop(shellState.client, key),
      insert: (key, index) => assistantWiring.insert(key, index),
      setProfile: (key, profileId) => assistantWiring.setProfile(key, profileId),
    },
    setConnections: (conns) => {
      setEnvironment(shellState, 'connections', conns);
    },
    setConnectionsManagerOpen: (open) => {
      setOverlay(shellState, 'connectionsManager', open);
    },
    openConnectionFromDiscovery: (prefill) => {
      setEnvironment(shellState, 'connectionPrefill', prefill);
      setOverlay(shellState, 'connectionsManager', true);
    },
    mountNetworkHost: (host) => {
      void shellState.client.mountNetworkHost(host).catch(() => {
        setRequest(shellState, 'clipboardMessage', t('pane', 'networkMountFailed', { host }));
      });
    },
    setAppState: (state) => {
      shellState.appState = state;
    },
    setQuickFilterOpen: (key, open) => {
      shellState.quickFilterOpen.set(key, open);
    },
    setDraggedLocations: (locs) => {
      setUi(shellState, 'draggedLocations', locs);
    },
    setNativeDragSourceInternal: (v) => {
      shellState.nativeDragSourceInternal = v;
    },
    setClipboardMessage: (msg) => {
      setRequest(shellState, 'clipboardMessage', msg);
    },
    setMultiRenameOpen: (open) => {
      if (!open) shellState.dialogs.cancelMultiRename();
    },
    setMultiRenameEntries: (entries) => {
      shellState.dialogs.getState().multiRenameEntries = entries;
    },
    setMultiRenameLocation: (location) => {
      shellState.dialogs.getState().multiRenameLocation = location;
    },
    setMultiRenameExistingNames: (names) => {
      shellState.dialogs.getState().multiRenameExistingNames = names;
    },
    tabKey,
    effectiveSort,
    frontendSort,
    sortLabel,
    entriesSortedFor,
    entriesFilteredFor,
    quickFilterQueryFor,
    quickFilterOpenFor,
    quickFilterRecursiveFor,
    toggleQuickFilterScope,
    runRecursiveQuickFilter,
    quickFilterMatchMode,
    toggleQuickFilterMatchMode,
    insertEntryPath: insertEntryPathIntoTerminal,
    advancedFilters: shellState.advancedFilters,
    contentSearchInitialQuery,
    searchQueryForLocationUri: (locationUri) =>
      shellState.findFilesQueriesByLocationUri.get(locationUri),
    searchFavouriteNameForLocationUri: (locationUri) => {
      const presentation = shellState.findFilesPresentationsByLocationUri.get(locationUri);
      return presentation?.label ?? presentation?.term;
    },
    workspaceErrorMessage,
    locationForPath: (current, path) =>
      locationForPath(current, path, environment(shellState).homeDirectory),
    activeDirectory,
    openTagFolder: (tagId) => {
      const name =
        environment(shellState).fileTagSummary.find((row) => row.tag.id === tagId)?.tag.name ?? '';
      shellState.findFilesController.openTagFolder(tagId, t('fileTags', 'folderLabel', { name }));
    },
    openSavedSearch: (saved) =>
      shellState.findFilesController.startSavedSearch(saved, 'currentPane'),
    isDocumentHub: (locationUri) => shellState.findFilesController.isDocumentHub(locationUri),
    openViewer: (paneId, entry, initialSearch, openMetadata, initialPage) =>
      previewWiring.openViewer(
        shellState.client,
        paneId,
        entry,
        initialSearch,
        openMetadata,
        initialPage,
      ),
    closeViewer: previewWiring.closeViewer,
    openLightbox: (paneId, entry) => previewWiring.openLightbox(shellState.client, paneId, entry),
    getGallery: previewWiring.galleryOf,
    openViewerContextMenu: (paneId, entry, x, y) =>
      shellState.actionCommandController.openContextMenu(
        previewWiring.contextMenuPaneOf(paneId),
        [entry],
        x,
        y,
      ),
    openGalleryEntry: (paneId, entry) =>
      previewWiring.openGalleryEntry(shellState.client, paneId, entry),
    stepGallery: (paneId, delta) => previewWiring.stepGallery(shellState.client, paneId, delta),
    isDocumentSummaryAvailable: () => capabilities(shellState).semanticAssistantAvailable,
    showEntryOnMap: imageMapWiring.showEntryOnMap,
    minifyGeo: (entry) => {
      setRequest(shellState, 'minifyGeoRequest', {
        files: [{ location: entry.location, name: entry.name }],
      });
      m.redraw();
    },
    convertGeo: (entry) => {
      setRequest(shellState, 'convertGeoRequest', {
        files: [{ location: entry.location, name: entry.name }],
      });
      m.redraw();
    },
    playQueueItems: (items, startId, mode, skipped) => {
      const player = shellState.playerController;
      if (player === undefined) return;
      if (items.length === 0) {
        toast({ text: t('player', 'noPlayableTracks') });
        return;
      }
      if (mode === 'play') player.playItems(items, startId);
      else if (mode === 'next') player.enqueueNext(items);
      else player.enqueue(items);
      if (mode !== 'play') toast({ text: t('player', 'queued', items.length) });
      if (skipped.remote > 0) toast({ text: t('player', 'playlistNetworkSkipped') });
      m.redraw();
    },
    openDocumentSummary: (_paneId, entry) => {
      const currentWorkspace = ui(shellState).workspace;
      if (!capabilities(shellState).semanticAssistantAvailable) return;
      if (currentWorkspace === undefined) return;
      shellState.dialogs.openDocumentSummaryDialog({ workspaceId: currentWorkspace.id, entry });
      m.redraw();
    },
    openKnowledgeSearch: knowledgeWiring.openKnowledgeSearch,
    openKnowledgeAnswerSettings: () => settingsWiring.openSettingsDialog('semantic'),
    closeKnowledgeSearch: (paneId, tabId) =>
      shellState.tabController.performCloseTab(paneId, tabId),
    openThemePassage: knowledgeWiring.openThemePassage,
    searchThemeSources: (sourceIds, subject) =>
      knowledgeWiring.openKnowledgeSearchTab({
        semanticSourceIds: sourceIds,
        initialSubject: subject,
      }),
    openKnowledgeSource: knowledgeWiring.openKnowledgeSource,
    openPhoto: knowledgeWiring.openPhoto,
    trashPhotos: (locations) => shellState.opsController.trash(locations),
    paneCulling: culling.paneCulling,
    withPartners: culling.withPartners,
    viewedCulling: culling.viewedCulling,
    isKnowledgeSourceOpen: (evidence) =>
      [...shellState.viewerByTab.values()].some(
        (viewer) =>
          viewer.knowledgeSourceId === evidence.sourceId &&
          ui(shellState).workspace?.panesById[viewer.paneId]?.activeTabId === viewer.tabId,
      ),
    closeEditorTab: previewWiring.closeEditorTab,
    updateLocationSettings,
    invokeActionById: (actionId, parameters, context) =>
      shellState.actionCommandController.invokeActionById(actionId, parameters, context),
    openContextMenu: (paneId, entries, x, y) =>
      shellState.actionCommandController.openContextMenu(paneId, entries, x, y),
    refetchAffectedPanes,
    replaceWorkspace,
    openDiskUsageFolder: opsWiring.openDiskUsageFolder,
    expandDiskUsageFolder: opsWiring.expandDiskUsageFolder,
    scanDiskUsageFolder: opsWiring.scanDiskUsageFolder,
    retryDiskUsage: (key) => {
      const entry = shellState.diskUsageByTab.get(key);
      if (entry !== undefined)
        opsWiring.startDiskUsageScan(entry.paneId, entry.tabId, entry.location);
    },
    stopDiskUsage: opsWiring.stopDiskUsage,
  };

  function replaceWorkspace(next: WorkspaceProjection): void {
    replaceWorkspaceIn(shellState, next);
  }
  function applyRemoteWorkspaceSnapshot(next: WorkspaceProjection): void {
    applyRemoteWorkspaceSnapshotIn(shellState, next);
  }
  function resyncWorkspace(
    client: FileManagerClient,
    targetWorkspaceId?: WorkspaceId,
  ): Promise<void> {
    return resyncWorkspaceIn(shellState, client, targetWorkspaceId);
  }

  /** Saves a lightbox preference change; the settings queue keeps concurrent changes in order. */
  function updateLightboxSettings(update: (lightbox: LightboxSettings) => LightboxSettings): void {
    void updateLocationSettings(shellState.client, (settings) => ({
      ...settings,
      lightbox: update(settings.lightbox),
    })).catch(() => undefined);
  }

  async function updateLocationSettings(
    client: FileManagerClient,
    update: (settings: Settings) => Settings,
  ): Promise<void> {
    const pending = shellState.settingsUpdateQueue.then(async () => {
      const current = ui(shellState).currentSettings;
      if (current === undefined) {
        throw new ApiError(0, {
          code: 'settingsNotLoaded',
          message: 'Cannot update settings: settings have not loaded yet.',
        });
      }
      setUi(shellState, 'currentSettings', await client.updateSettings(update(current)));
    });
    shellState.settingsUpdateQueue = pending.catch(() => undefined);
    return pending
      .catch((error: unknown) => {
        console.error('Failed to persist a settings update.', error);
        throw error;
      })
      .finally(() => m.redraw());
  }

  async function activatePane(client: FileManagerClient, paneId: PaneId): Promise<void> {
    const currentWorkspace = ui(shellState).workspace;
    if (currentWorkspace === undefined || currentWorkspace.activePaneId === paneId) {
      return;
    }
    const previousWorkspace = currentWorkspace;
    replaceWorkspace({ ...previousWorkspace, activePaneId: paneId });
    try {
      await dispatchWorkspaceCommand(
        client,
        {
          type: 'setActivePane',
          workspaceId: previousWorkspace.id,
          paneId,
          expectedRevision: previousWorkspace.revision,
        },
        replaceWorkspace,
      );
    } catch (error) {
      if (ui(shellState).workspace?.revision === previousWorkspace.revision)
        replaceWorkspace(previousWorkspace);
      throw error;
    }
  }

  function selectTab(client: FileManagerClient, paneId: PaneId, tabId: TabId): void {
    if (ui(shellState).workspace?.panesById[paneId]?.activeTabId === tabId) {
      // Already the active tab - no tab switch, but still worth refreshing: the user is
      // deliberately revisiting this listing (e.g. clicking back onto it after an external change
      // like a browser download landed while it sat idle), so `activateTab` refreshes it too.
      void activatePane(client, paneId).catch(() => undefined);
      shellState.tabController.activateTab(paneId, tabId);
      return;
    }
    shellState.tabController.activateTab(paneId, tabId);
  }

  function updateLayout(client: FileManagerClient, layout: WorkspaceLayout): void {
    const currentWorkspace = ui(shellState).workspace;
    if (currentWorkspace === undefined) {
      return;
    }
    void dispatchWorkspaceCommand(
      client,
      {
        type: 'updateLayout',
        workspaceId: currentWorkspace.id,
        layout,
        expectedRevision: currentWorkspace.revision,
      },
      replaceWorkspace,
    ).catch(() => undefined);
  }

  function moveTab(
    client: FileManagerClient,
    sourcePaneId: PaneId,
    tabId: TabId,
    targetPaneId: PaneId,
    targetIndex: number,
  ): void {
    if (shellState.pluginByPane.get(sourcePaneId)?.tabId === tabId) return;
    const current = ui(shellState).workspace;
    if (current === undefined) return;
    void dispatchWorkspaceCommand(
      client,
      {
        type: 'moveTab',
        workspaceId: current.id,
        sourcePaneId,
        tabId,
        targetPaneId,
        targetIndex,
        expectedRevision: current.revision,
      },
      (next) => {
        if (
          sourcePaneId !== targetPaneId &&
          next.panesById[sourcePaneId]?.tabsById[tabId] === undefined &&
          next.panesById[targetPaneId]?.tabsById[tabId] !== undefined
        ) {
          moveTabState(sourcePaneId, targetPaneId, tabId);
        }
        replaceWorkspace(next);
      },
    ).catch((error: unknown) => {
      toast({ text: workspaceErrorMessage(error, t('pane', 'moveTabFailed')) });
    });
  }

  /**
   * Opens the new file in an editor in the pane opposite the active one, so the folder stays in
   * view; returns the editor's pane (task 0312).
   */
  function openEditorForCreatedFileInPane(location: Location, name: string): PaneId | undefined {
    const active = activeDirectory();
    if (active === undefined) return undefined;
    const paneOrder = ui(shellState).workspace?.paneOrder ?? [];
    const target = oppositePaneId(paneOrder, active.paneId) ?? active.paneId;
    refetchAffectedPanes(active.paneId);
    // The editor loads `entry.location`, so it must be the new file's own
    // location (the directory under the cursor joined with its name), not the
    // directory location the create flow passes in - otherwise the load
    // inspects the folder and fails with "Unable to load file".
    const fileLocation: Location = {
      providerId: location.providerId,
      uri: `${location.uri.replace(/\/$/u, '')}/${encodeURIComponent(name)}`,
    };
    previewWiring.openEditor(shellState.client, target, {
      id: crypto.randomUUID(),
      location: fileLocation,
      name,
      kind: 'file',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    });
    return target;
  }

  /** The photo annotation job as an operation centre card, which reopens or dismisses it (task 0425). */
  const photoJobCards = (): readonly BackgroundJob[] => {
    const card = photoJobCard(panels(shellState).photoAnnotationState, {
      onOpen: () => shellState.photoAnnotationController?.show(),
      onCancel: () => void shellState.photoAnnotationController?.cancel(),
      onDismiss: () => shellState.photoAnnotationController?.dismiss(),
    });
    return card === undefined ? [] : [card];
  };
  const appDialogsContext: AppDialogsContext = {
    reloadPane: (paneId) => shellState.navigation.load(paneId),
    photoCluster: () => shellState.photoClusterController,
    thumbnailClient: () => shellState.client,
    state: () => ({
      homeDirectory: environment(shellState).homeDirectory,
      platform: ui(shellState).platform,
      operationCentreVisible: ui(shellState).workspace?.operationCentre.visible === true,
      operations: panels(shellState).operations,
      backgroundJobs: [
        ...browserTransferWiring.jobs(),
        ...photoJobCards(),
        ...labellingJobs.cards(),
      ],
      pendingConflict: requests(shellState).pendingConflict,
      sshPrompt: requests(shellState).sshPrompt,
      connections: environment(shellState).connections,
      connectionsManagerOpen: isOverlayOpen(shellState, 'connectionsManager'),
      trashOpen: isOverlayOpen(shellState, 'trash'),
      vaultOpen: isOverlayOpen(shellState, 'vault'),
      encryptedFolderOpen: isOverlayOpen(shellState, 'encryptedFolder'),
      encryptedFolderTarget: () => {
        if (lockedVaultFolder !== undefined) return { location: lockedVaultFolder };
        const active = activeDirectory();
        if (active === undefined) return undefined;
        const key = activeTabKey(active.paneId);
        const cursorId = shellState.selections.get(key)?.cursorEntryId;
        const cursor = shellState.directories
          .get(key)
          ?.entries.find((entry) => entry.id === cursorId && !isParentEntry(entry.id));
        return {
          location: active.location,
          ...(cursor?.kind === 'directory' ? { cursorFolder: cursor.location } : {}),
        };
      },
      navigateActivePane: (location: Location) => {
        const paneId = activeDirectory()?.paneId;
        if (paneId === undefined) return;
        void shellState.navigation.navigate(paneId, location);
        // A vault just opened: the other pane must not go on showing its encrypted files.
        const folder = vaultFolderOf(location.uri);
        const workspace = ui(shellState).workspace;
        if (folder === undefined || workspace === undefined) return;
        for (const other of panesShowing(workspace, folder)) {
          if (other !== paneId) void shellState.navigation.navigate(other, location);
        }
      },
      connectionPrefill: environment(shellState).connectionPrefill,
      credentialStorage: capabilities(shellState).credentialStorage,
      savableCredentials: capabilities(shellState).savableCredentials,
      findFilesOpen: panels(shellState).findFilesOpen,
      findFilesRoot: panels(shellState).findFilesRoot,
      findFilesError: panels(shellState).findFilesError,
      findFilesSearchPending: shellState.pendingFindFilesStarts > 0,
      closeTabConfirmation: requests(shellState).closeTabConfirmation,
      dialogs: shellState.dialogs,
      operationConfirmation: requests(shellState).operationConfirmation,
      permanentDeleteRequest: requests(shellState).permanentDelete,
      formatSettings: ui(shellState).currentEntryFormatSettings,
      findFilesController: shellState.findFilesController,
      tabController: shellState.tabController,
      opsController: shellState.rawOpsController,
      activeDirectoryLocation: activeDirectory()?.location,
      get activeEntries() {
        const active = activeDirectory();
        return active === undefined
          ? []
          : (shellState.directories.get(activeTabKey(active.paneId))?.entries ?? []);
      },
      get cursorEntry() {
        const active = activeDirectory();
        if (active === undefined) return undefined;
        const key = activeTabKey(active.paneId);
        const cursorId = shellState.selections.get(key)?.cursorEntryId;
        return shellState.directories.get(key)?.entries.find((entry) => entry.id === cursorId);
      },
      activePaneId: activeDirectory()?.paneId,
      focusPane: shellState.focusPane,
      settings: ui(shellState).currentSettings,
      workspaceId: ui(shellState).workspace?.id,
      finderTagsLoader: shellState.finderTagsLoader,
      runtimeCapabilities: ui(shellState).runtimeCapabilities,
      interruptedTransfers: panels(shellState).interruptedTransfers,
      interruptedTransferBusyId: panels(shellState).interruptedTransferBusyId,
      interruptedTransferError: panels(shellState).interruptedTransferError,
    }),
    reloadViewersOf,
    resolveArchiveEditPrompt: (choice) => void resolveArchiveEditPrompt(choice),
    toggleOperationCentre: opsWiring.toggleOperationCentre,
    setOperations: (next) => {
      setPanel(shellState, 'operations', next);
    },
    setPendingConflict: (conflict) => {
      setRequest(shellState, 'pendingConflict', conflict);
    },
    setSshPrompt: (prompt) => {
      setRequest(shellState, 'sshPrompt', prompt);
    },
    setConnections: (conns) => {
      setEnvironment(shellState, 'connections', conns);
    },
    setCredentialStorage: (storage, savable) => {
      setCapability(shellState, 'credentialStorage', storage);
      setCapability(shellState, 'savableCredentials', savable);
    },
    closeTrash: () => setOverlay(shellState, 'trash', false),
    closeVault: () => {
      setOverlay(shellState, 'vault', false);
    },
    closeEncryptedFolder: () => {
      lockedVaultFolder = undefined;
      setOverlay(shellState, 'encryptedFolder', false);
    },
    setConnectionsManagerOpen: (open) => {
      setOverlay(shellState, 'connectionsManager', open);
    },
    setConnectionPrefill: (prefill) => {
      setEnvironment(shellState, 'connectionPrefill', prefill);
    },
    setCloseTabConfirmation: (conf) => {
      setRequest(shellState, 'closeTabConfirmation', conf);
    },
    resolveOperationConfirmation: (decision) => {
      const settle = shellState.settleOperationConfirmation;
      shellState.settleOperationConfirmation = undefined;
      setRequest(shellState, 'operationConfirmation', undefined);
      settle?.(decision);
      m.redraw();
    },
    resolvePermanentDeleteRequest: (confirmed) => {
      const settle = shellState.settlePermanentDelete;
      shellState.settlePermanentDelete = undefined;
      setRequest(shellState, 'permanentDelete', undefined);
      settle?.(confirmed);
      m.redraw();
    },
    openChangeAttributes: dialogWiring.openChangeAttributes,
    navigateActiveLocation: async (location, preferredCursorName) => {
      const paneId = activeDirectory()?.paneId;
      if (paneId !== undefined)
        await shellState.navigation.navigate(paneId, location, preferredCursorName);
    },
    updateSettings: (update) => updateLocationSettings(shellState.client, update),
    includeCurrentSemanticFolder: (workspaceId, location) => {
      setRequest(shellState, 'semanticEnrolmentRequest', { workspaceId, location });
      setUi(shellState, 'semanticEnrolmentReturnToAsk', true);
      m.redraw();
    },
    openEditorForCreatedFile: (location, name) => openEditorForCreatedFileInPane(location, name),
    openAssistantForCreatedFile: (location, name) => {
      const paneId = openEditorForCreatedFileInPane(location, name);
      if (paneId === undefined) return;
      // The editor tab is registered once the workspace update lands, after `openEditor` returns; the
      // assistant needs that tab as its source, so wait for it (up to 5 s) before asking.
      void (async () => {
        for (let attempt = 0; attempt < 100; attempt += 1) {
          if ([...shellState.editorByTab.values()].some((editor) => editor.paneId === paneId)) {
            assistantWiring.openAssistant(paneId);
            return;
          }
          await new Promise((resolve) => setTimeout(resolve, 50));
        }
      })();
    },
    openAssistant: (paneId) => void assistantWiring.openAssistant(paneId),
    openColorTagsDialog: (entries) => void colorTagsWiring.open(entries),
    toggleColorTag: (tagId) => colorTagsWiring.toggle(tagId),
    createColorTag: (name, color) => colorTagsWiring.create(name, color),
    updateColorTag: (tagId, name, color) => colorTagsWiring.update(tagId, name, color),
    deleteColorTag: (tagId) => colorTagsWiring.remove(tagId),
    cancelAutoDismiss: opsWiring.cancelAutoDismiss,
    rememberDismissedOperation: opsWiring.rememberDismissedOperation,
    hasDismissedOperations: () => panels(shellState).dismissedOperationIds.size > 0,
    showAllOperations: opsWiring.showAllOperations,
    restartInterruptedTransfer: opsWiring.restartInterruptedTransfer,
    discardInterruptedTransfer: opsWiring.discardInterruptedTransfer,
    refetchAffectedPanes,
    redraw: () => m.redraw(),
  };

  return {
    oninit: ({ attrs }) => {
      document.addEventListener('pointerdown', closeActivityOnOutsidePointer);
      shellState.client = attrs.client;
      knowledgeWiring.refreshAvailabilityAtStartup();
      // The image pane is offered only where an image model is assigned (0325), so the roles are read
      // alongside the other features whose availability the shell advertises.
      void imageWiring.refreshRoles(shellState.client);
      // Composition seam (task 0153, controller-registry.ts): every shell-lifetime controller is
      // constructed and torn down through this one registry instead of by-hand `let` +
      // `create*Controller(...)` + a matching teardown call hand-placed in `onremove`.
      const shellControllers = buildControllers({
        ops: {
          create: () => {
            shellState.rawOpsController = createOperationsController(
              attrs.client,
              async (root, signal) => {
                const workspaceId = ui(shellState).workspace?.id;
                if (workspaceId === undefined) return [];
                const locations: Location[] = [];
                // A UUID pane id keeps this off every real pane's listing session.
                const paneId = crypto.randomUUID();
                let continuationToken: string | undefined;
                do {
                  const snapshot = await shellState.client.listDirectory(
                    {
                      workspaceId,
                      paneId,
                      requestId: crypto.randomUUID(),
                      location: root,
                      showHidden: true,
                      ...(continuationToken === undefined ? {} : { continuationToken }),
                    },
                    signal,
                  );
                  locations.push(...snapshot.entries.map((entry) => entry.location));
                  continuationToken = snapshot.hasMore ? snapshot.continuationToken : undefined;
                } while (continuationToken !== undefined);
                return locations;
              },
            );
            // Only asked while the setting keeps sidecars with their photos; the answer is
            // empty otherwise, and a failed lookup just leaves the sidecars out of the text.
            const lookUpCompanions: CompanionLookup = (kind, sources, signal) =>
              ui(shellState).currentSettings?.keepSidecarsWithPhotos === false
                ? Promise.resolve(undefined)
                : attrs.client.getOperationCompanions(kind, sources, signal).catch(() => undefined);
            return withActiveSourceGuard(
              withPermanentDeleteConfirmation(
                withOperationConfirmation(
                  withNoteLinkUpdates(
                    shellState.rawOpsController,
                    async (from, to) =>
                      (await shellState.notesController?.offerLinkUpdate(from, to)) ?? {
                        kind: 'plain',
                      },
                  ),
                  () => ui(shellState).currentSettings?.confirmFileOperations !== false,
                  (request) => {
                    shellState.settleOperationConfirmation?.(undefined);
                    return new Promise<OperationConfirmationDecision>((resolve) => {
                      shellState.settleOperationConfirmation = resolve;
                      setRequest(shellState, 'operationConfirmation', request);
                      m.redraw();
                    });
                  },
                  (sources, destination, signal) =>
                    attrs.client.findTransferConflicts(sources, destination, signal),
                  lookUpCompanions,
                ),
                (sources) => {
                  shellState.settlePermanentDelete?.(false);
                  return new Promise<boolean>((resolve) => {
                    shellState.settlePermanentDelete = resolve;
                    setRequest(shellState, 'permanentDelete', sources);
                    m.redraw();
                  });
                },
                lookUpCompanions,
              ),
              () =>
                Object.values(panels(shellState).operations.byId).filter(
                  (operation) => operation !== undefined,
                ),
            );
          },
        },
        workspace: {
          create: () => createWorkspaceController(attrs.client, workspaceControllerContext),
        },
        tab: { create: () => createTabController(attrs.client, tabControllerContext) },
        settings: { create: () => createSettingsController(settingsControllerContext) },
        globalKeydown: {
          create: () => {
            const handler = createGlobalKeydownHandler(globalKeydownHandlerContext);
            document.addEventListener('keydown', handler);
            return handler;
          },
          dispose: (handler) => document.removeEventListener('keydown', handler),
        },
        findFiles: { create: () => createFindFilesController(findFilesControllerContext) },
        comparison: { create: () => createComparisonController(comparisonControllerContext) },
        syncProfiles: {
          create: () => {
            const controller = createSyncProfileController(syncProfileControllerContext);
            // Scheduled profiles only run while this window is open; each due profile prepares an
            // inspectable plan and honours its confirmation policy (task 0161).
            shellState.syncScheduleTimer = setInterval(() => {
              void controller.tick();
            }, SYNC_SCHEDULE_TICK_MS);
            return controller;
          },
          dispose: () => {
            if (shellState.syncScheduleTimer !== undefined)
              clearInterval(shellState.syncScheduleTimer);
            shellState.syncScheduleTimer = undefined;
          },
        },
        checksum: { create: () => createChecksumController(checksumControllerContext) },
        actionCommand: {
          create: () => createActionCommandController(actionCommandControllerContext),
        },
        paneContent: { create: () => createPaneContentBuilder(paneContentBuilderContext) },
        snapshots: {
          create: () =>
            createSnapshotController({
              state: () => ({
                client: attrs.client,
                snapshot: panels(shellState).snapshotState,
              }),
              setState: (state) => {
                setPanel(shellState, 'snapshotState', state);
              },
              toast: (message) => {
                toast({ text: message });
              },
              redraw: () => m.redraw(),
              refreshPanes: () => {
                for (const paneId of ui(shellState).workspace?.paneOrder ?? [])
                  refetchAffectedPanes(paneId);
              },
            }),
          dispose: (controller) => controller.dispose(),
        },
        photoAnnotation: {
          create: () =>
            createPhotoAnnotationController({
              client: () => attrs.client,
              state: () => panels(shellState).photoAnnotationState,
              setState: (state) => {
                setPanel(shellState, 'photoAnnotationState', state);
              },
              deleteSidecars: (locations) =>
                shellState.opsController?.delete(locations, false, false) ?? Promise.resolve(),
              ensureIndexed: async (folder) => {
                const workspaceId = ui(shellState).workspace?.id;
                if (workspaceId === undefined) throw new Error(t('photoAnnotation', 'noWorkspace'));
                await ensureFolderIndexed(attrs.client, workspaceId, folder);
              },
              redraw: () => m.redraw(),
            }),
          dispose: (controller) => controller.dispose(),
        },
        photoWriteBack: {
          create: () =>
            createPhotoWriteBackController({
              client: () => attrs.client,
              state: () => panels(shellState).photoWriteBackState,
              setState: (state) => {
                setPanel(shellState, 'photoWriteBackState', state);
              },
              redraw: () => m.redraw(),
            }),
          dispose: (controller) => controller.dispose(),
        },
        linkDoctor: {
          create: () =>
            createLinkDoctorController({
              state: () => ({
                client: attrs.client,
                opsController: shellState.opsController,
                linkDoctor: panels(shellState).linkDoctorState,
              }),
              setState: (state) => {
                setPanel(shellState, 'linkDoctorState', state);
              },
              toast: (message) => {
                toast({ text: message });
              },
              redraw: () => m.redraw(),
              openInEditor: (location) => {
                const paneId = ui(shellState).workspace?.activePaneId;
                if (paneId === undefined) return;
                const name = decodeURIComponent(location.uri.split('/').pop() ?? location.uri);
                previewWiring.openEditor(attrs.client, paneId, {
                  id: crypto.randomUUID(),
                  location,
                  name,
                  kind: 'file',
                  hidden: false,
                  readOnly: false,
                  metadataRevision: 0,
                });
              },
              refreshPanes: () => {
                for (const paneId of ui(shellState).workspace?.paneOrder ?? [])
                  refetchAffectedPanes(paneId);
              },
            }),
          dispose: (controller) => controller.dispose(),
        },
        musicDuplicates: {
          create: () =>
            createMusicDuplicatesController({
              state: () => ({
                client: attrs.client,
                opsController: shellState.opsController,
                musicDuplicates: panels(shellState).musicDuplicatesState,
              }),
              setState: (state) => {
                setPanel(shellState, 'musicDuplicatesState', state);
              },
              toast: (message) => {
                toast({ text: message });
              },
              redraw: () => m.redraw(),
              refreshPanes: () => {
                for (const paneId of ui(shellState).workspace?.paneOrder ?? [])
                  refetchAffectedPanes(paneId);
              },
            }),
          dispose: (controller) => controller.dispose(),
        },
        notes: {
          create: () =>
            createNotesController({
              state: () => ({
                client: attrs.client,
                ops: shellState.opsController,
                notes: panels(shellState).notesState,
                workspaceId: ui(shellState).workspace?.id,
              }),
              setState: (state) => {
                const dialogClosed =
                  state.phase === 'closed' && panels(shellState).notesState.phase !== 'closed';
                setPanel(shellState, 'notesState', state);
                // Setup, capture and drafts change what an open Notes tab should list.
                if (dialogClosed) {
                  for (const { controller } of shellState.notesByTab.values()) {
                    void controller.refresh();
                  }
                }
              },
              toast: (message) => {
                toast({ text: message });
              },
              redraw: () => m.redraw(),
              openNote: async (location) => {
                const paneId = ui(shellState).workspace?.activePaneId;
                if (paneId === undefined) return;
                const entry = await attrs.client.resolveLinkTarget(location);
                previewWiring.openEditor(attrs.client, paneId, entry);
              },
              renamed: (from, to) => {
                for (const { controller } of shellState.notesByTab.values()) {
                  void controller.followRename(from, to);
                }
              },
            }),
          dispose: () => undefined,
        },
        player: {
          create: () =>
            createPlayerController({
              client: attrs.client,
              prepareMedia: (location) => prepareMedia(location),
              getState: () => shellState.appState?.player ?? shellState.emptyPlayerState,
              update: (next: PlayerState) => {
                if (shellState.appState !== undefined)
                  shellState.appState = applyAppPatches(shellState.appState, playerPatch(next));
                m.redraw();
              },
            }),
          dispose: (controller) => controller.dispose(),
        },
        navigation: {
          create: () =>
            wrapSyncedBrowsing(
              createNavigationController({
                client: attrs.client,
                getWorkspace: () => ui(shellState).workspace,
                replaceWorkspace: (next) => replaceWorkspace(next),
                onLockedVault: askToUnlock,
                onLocationVisited: (workspaceId, location) => {
                  void reviewArchiveEdits();
                  const visited = new Set(environment(shellState).unavailableLocations);
                  if (visited.delete(`${location.providerId}:${location.uri}`)) {
                    setEnvironment(shellState, 'unavailableLocations', visited);
                  }
                  void updateLocationSettings(attrs.client, (settings) => ({
                    ...settings,
                    recentLocationsByWorkspace: {
                      ...settings.recentLocationsByWorkspace,
                      [workspaceId]: recordRecentLocation(
                        settings.recentLocationsByWorkspace[workspaceId] ?? [],
                        location,
                      ),
                    },
                  }));
                },
                onLocationUnavailable: (_workspaceId, location) => {
                  setEnvironment(
                    shellState,
                    'unavailableLocations',
                    new Set(environment(shellState).unavailableLocations).add(
                      `${location.providerId}:${location.uri}`,
                    ),
                  );
                  m.redraw();
                },
                requestArchivePassword,
                getHiddenVisibility: (location) =>
                  shellState.findFilesController?.isDocumentHub(location.uri)
                    ? shellState.findFilesQueriesByLocationUri.get(location.uri)?.scope.showHidden
                    : undefined,
                // Mirrors the same "on and the directory actually reports git status" gate
                // `pane-content-builder.ts` uses to decide whether to render the column - here it
                // decides whether to *ask the backend to compute* git status at all, so a hidden
                // column costs nothing server-side either. Read fresh on every request rather than
                // snapshotted, since `currentSettings` can change between navigations.
                getShowGitStatusColumn: () =>
                  ui(shellState).currentSettings?.defaultColumns.includes('core.gitStatus') ??
                  false,
                updatePane: (paneId, tabId, view, preferredCursorName) => {
                  if (shellState.basketTabIds.has(tabId)) return;
                  const key = tabKey(paneId, tabId);
                  const previous = shellState.directories.get(key);
                  if (
                    previous !== undefined &&
                    (previous.location?.uri !== view.location?.uri ||
                      previous.location?.providerId !== view.location?.providerId)
                  ) {
                    shellState.pendingCursorRestorations.delete(key);
                  }
                  const revealName = consumeReveal(
                    shellState.pendingLaunchReveals,
                    key,
                    view.entries,
                  );
                  const cursorName = revealName ?? preferredCursorName;
                  shellState.directories.set(
                    key,
                    respectSystemLocationReadOnly(view, environment(shellState).systemLocations),
                  );
                  if (previous !== undefined && previous.location?.uri === view.location?.uri) {
                    reconcileTabSelection(paneId, tabId, previous.entries, view.entries);
                  }
                  if (view.entries.length === 0) {
                    // Keep the synthetic ".." navigation row out of cursor/selection state. This
                    // also avoids a transient empty first page leaving ".." focused after the real
                    // entries arrive during workspace restoration.
                    shellState.selections.set(key, { selectedEntryIds: [] });
                    const pending = shellState.pendingCursorRestorations.get(key);
                    if (pending !== undefined) {
                      shellState.pendingCursorRestorations.set(key, {
                        ...pending,
                        fallbackCursorId: undefined,
                      });
                    }
                  } else if (
                    cursorName !== undefined ||
                    shellState.selections.get(key)?.cursorEntryId === undefined ||
                    previous?.location?.uri !== view.location?.uri
                  ) {
                    // After `..` navigation, land the cursor back on the child directory
                    // just navigated away from instead of always the listing's first entry.
                    // Landing here (a fresh tab, a `..` navigation, switching back to a tab that
                    // was never given a cursor) only positions the keyboard cursor - it must never
                    // also select the entry. Selecting is a deliberate user action (click, keyboard
                    // select), not a side effect of simply looking at a directory or switching to
                    // it. `view.entries` is the raw, unsorted backend listing - the order the user
                    // actually sees (and arrow-keys through) comes from sorting/filtering it the
                    // same way `pane-content-builder.ts` does. The synthetic ".." row is
                    // deliberately excluded here: the cursor should land on the first real file
                    // below it, not on ".." itself (the empty-directory branch above already
                    // handles landing on ".." when there's nothing else to select).
                    const tab = ui(shellState).workspace?.panesById[paneId]?.tabsById[tabId];
                    const sorted = entriesSortedFor(
                      key,
                      view.entries,
                      effectiveSort(tab?.view.sort ?? []),
                      tab?.view.foldersFirst ?? false,
                      tab?.location.uri.startsWith('search://') === true,
                      shellState.findFilesController.isDocumentHub(tab?.location.uri ?? ''),
                    );
                    const filtered = entriesFilteredFor(key, sorted, quickFilterQueryFor(key, tab));
                    const preferredEntry = filtered.find((entry) => entry.name === cursorName);
                    const firstEntry = preferredEntry ?? filtered[0];
                    shellState.selections.set(key, {
                      selectedEntryIds: [],
                      ...(firstEntry === undefined
                        ? {}
                        : { cursorEntryId: firstEntry.id, anchorEntryId: firstEntry.id }),
                    });
                  }
                  m.redraw();
                },
              }),
            ),
          dispose: (controller) => controller.dispose(),
        },
      });
      shellState.opsController = shellControllers.instances.ops;
      shellState.workspaceController = shellControllers.instances.workspace;
      shellState.tabController = shellControllers.instances.tab;
      shellState.settingsController = shellControllers.instances.settings;
      shellState.findFilesController = shellControllers.instances.findFiles;
      shellState.comparisonController = shellControllers.instances.comparison;
      shellState.syncProfileController = shellControllers.instances.syncProfiles;
      shellState.checksumController = shellControllers.instances.checksum;
      shellState.actionCommandController = shellControllers.instances.actionCommand;
      shellState.paneContentBuilder = shellControllers.instances.paneContent;
      shellState.playerController = shellControllers.instances.player;
      shellState.musicDuplicatesController = shellControllers.instances.musicDuplicates;
      shellState.notesController = shellControllers.instances.notes;
      shellState.linkDoctorController = shellControllers.instances.linkDoctor;
      shellState.photoAnnotationController = shellControllers.instances.photoAnnotation;
      shellState.photoClusterController = new PhotoClusterController({
        client: shellState.client,
        ops: () => ({
          createDirectory: (location, name, intermediates) =>
            shellState.opsController.createDirectory(location, name, intermediates),
          move: (sources, destination) => shellState.opsController.move(sources, destination),
          listOperations: () => shellState.client.listOperations(),
        }),
        notify: () => m.redraw(),
      });
      shellState.photoWriteBackController = shellControllers.instances.photoWriteBack;
      shellState.snapshotController = shellControllers.instances.snapshots;
      shellState.navigation = shellControllers.instances.navigation;
      disposeShellControllers = shellControllers.dispose;
      setUi(shellState, 'keybindingRuntime', attrs.runtime === 'http' ? 'browser' : 'desktop');
      setUi(shellState, 'runtimeKind', attrs.runtime);
      shellState.windowTitleSink = dedupeWindowTitleSink(
        createWindowTitleSink(attrs.client.windowHost),
      );
      shellState.systemThemeQuery?.addEventListener(
        'change',
        settingsWiring.handleSystemThemeChange,
      );
      windowActivity.start();
      removeUnsavedEditors = addUnsavedSource(
        () =>
          [...shellState.editorByTab.values()].some(
            (editor) => editor.state.status === 'ready' && editor.state.dirty,
          ) ||
          [...shellState.notesByTab.values()].some(({ controller }) =>
            isDirty(controller.state.selected),
          ),
      );
      unsavedGuard = guardUnsavedWork((dirty) => {
        void attrs.client.windowHost.setUnsavedChanges(dirty);
      });
      unsavedGuard.sync();
      document.addEventListener('keydown', miscWiring.updateFunctionKeyModifiers);
      document.addEventListener('keyup', miscWiring.updateFunctionKeyModifiers);
      window.addEventListener('blur', miscWiring.resetFunctionKeyModifiers);
      // Keep what the shell already recorded (runtime kind, keybinding runtime) and re-key the
      // placeholder tree to this host's runtime.
      shellState.appState = applyAppPatches(
        shellState.appState ?? createInitialAppState(attrs.runtime),
        runtimePatch(runtimeState(attrs.runtime)),
        connectionPatch({ status: attrs.client.connection.get() }),
      );
      // Which pictures this web view shows itself; the backend draws the others (task 0502).
      void detectImageDecodeSupport().then((support) => {
        setCapability(shellState, 'imageDecoding', support);
      });
      // Specification §26 keeps settings on the backend rather than in browser
      // storage, so the theme manager's own localStorage persistence stays off;
      // task 0030 restores the theme from the settings service instead.
      ThemeManager.setUseLocalStorage(false);
      applyActiveTheme(ui(shellState).theme);
      void settingsWiring.loadSettings(attrs.client);
      // A layout that cannot be read leaves the shipped toolbar in place rather than an empty bar.
      void attrs.client
        .getToolbarLayout()
        .then((layout) => {
          setUi(shellState, 'toolbarLayout', layout);
          m.redraw();
        })
        .catch(() => undefined);
      void attrs.client
        .listActions()
        .then((actions) => {
          setEnvironment(shellState, 'registeredActions', actions);
          m.redraw();
        })
        .catch(() => undefined);
      if (attrs.runtime === 'tauri') {
        void windowHost.initialize();
        // A paired computer's offer opens the transfer dialog, wherever the person is.
        const seen = new Set<string>();
        lanOfferTimer = setInterval(() => {
          void attrs.client
            .lanStatus()
            .then(({ offers }) => {
              if (newOffers(seen, offers).length > 0) {
                dialogWiring.invokeClientAction(LAN_TRANSFER_ACTION_ID);
              }
            })
            .catch(() => undefined);
        }, LAN_OFFER_POLL_MS);
      }
      void attrs.client
        .getEncryptedFolders()
        .then((folders) => {
          setVaultFolders(folders.known);
          setUnlockedVaults(folders.unlocked);
          m.redraw();
        })
        .catch(() => undefined);
      void attrs.client
        .listPlugins()
        .then((listed) => {
          shellState.plugins = listed;
          const loaded = ui(shellState).currentSettings;
          if (loaded !== undefined) settingsWiring.applyIconTheme(loaded.iconTheme);
          m.redraw();
        })
        .catch(() => undefined);
      void shellState.workspaceController.loadWorkspace();
      opsWiring.loadInterruptedTransfers();
      void Promise.resolve()
        .then(() => attrs.client.listOperations())
        .then((listed) => {
          if (!shellState.removed) {
            // History is loaded from a PAST session - the user never watched these
            // run, so an auto-dismissible one (completed/cancelled/interrupted) would
            // only flash and vanish a few seconds later for no reason. Only surface
            // ones that still need attention (failed) or are still genuinely active.
            const relevant = listed.filter(
              (operation) =>
                !shouldAutoDismissOperation(operation) &&
                !panels(shellState).dismissedOperationIds.has(operation.id),
            );
            setPanel(shellState, 'operations', createOperationsState(relevant));
            m.redraw();
          }
        })
        .catch(() => undefined);
      shellState.unsubscribeConnection = attrs.client.connection.subscribe((status) => {
        if (shellState.appState !== undefined) {
          shellState.appState = applyAppPatches(shellState.appState, connectionPatch({ status }));
        }
        m.redraw();
      });
      launchWiring = createLaunchWiring({
        client: attrs.client,
        workspaceId: () => ui(shellState).workspace?.id,
        applyWorkspace: (workspace) => {
          setUi(shellState, 'workspace', workspace);
          loadPanesActiveFirst(workspace);
        },
        entriesOf: (key) => shellState.directories.get(key)?.entries,
        selections: shellState.selections,
        pending: shellState.pendingLaunchReveals,
        redraw: () => m.redraw(),
      });
      void launchWiring.start().then((unsubscribe) => {
        if (shellState.removed) unsubscribe();
        else shellState.unsubscribeLaunches = unsubscribe;
      });
      shellState.unsubscribeResynchronise = attrs.client.onResynchronise(() =>
        refetchAffectedPanes(),
      );
      stopDropTracking = dropWiring.start();
      void attrs.client.subscribe(handleBackendEvent).then((unsubscribe) => {
        if (shellState.removed) unsubscribe();
        else shellState.unsubscribeEvents = unsubscribe;
      });
      // A job may already be running: show it after a reload.
      void labellingJobs.refresh();
    },

    onupdate: () => {
      unsavedGuard?.sync();
      returnLostFocus();
    },

    onremove: () => {
      clearInterval(lanOfferTimer);
      removeUnsavedEditors?.();
      unsavedGuard?.dispose();
      document.removeEventListener('pointerdown', closeActivityOnOutsidePointer);
      shellState.removed = true;
      shellState.settleOperationConfirmation?.(undefined);
      shellState.settleOperationConfirmation = undefined;
      shellState.settlePermanentDelete?.(false);
      shellState.settlePermanentDelete = undefined;
      shellState.dialogs.getState().pendingArchiveCredential?.resolve(false);
      shellState.dialogs.clearArchiveCredential();
      shellState.systemThemeQuery?.removeEventListener(
        'change',
        settingsWiring.handleSystemThemeChange,
      );
      windowActivity.stop();
      document.removeEventListener('keydown', miscWiring.updateFunctionKeyModifiers);
      document.removeEventListener('keyup', miscWiring.updateFunctionKeyModifiers);
      window.removeEventListener('blur', miscWiring.resetFunctionKeyModifiers);
      if (shellState.operationFrame !== undefined) cancelAnimationFrame(shellState.operationFrame);
      for (const timer of shellState.autoDismissTimers.values()) clearTimeout(timer);
      shellState.autoDismissTimers.clear();
      shellState.workspaceRequest?.abort();
      shellState.unsubscribeEvents?.();
      shellState.unsubscribeNativeFileDrops?.();
      shellState.unsubscribeConnection?.();
      shellState.unsubscribeResynchronise?.();
      shellState.unsubscribeLaunches?.();
      shellState.client.disconnect();
      disposeShellControllers?.();
      treeWiring.disposeDirectoryTree();
      stopDropTracking?.();
      document.documentElement.style.removeProperty('--fm-font-size');
      document.documentElement.style.removeProperty('--fm-row-height');
    },

    view: ({ attrs }) => {
      const currentWorkspace = ui(shellState).workspace;
      syncNativeMenu();
      const { contextMenu, semanticEnrolmentRequest } = requests(shellState);
      const { currentSettings, semanticInstallation, availableAppUpdate } = ui(shellState);
      syncWindowTitle();
      knowledgeWiring.refreshThemesForWorkspaceChange();
      treeWiring.reconcileDirectoryTree();
      setUi(
        shellState,
        'currentEntryFormatSettings',
        attrs.entryFormatSettings ?? ui(shellState).loadedEntryFormatSettings,
      );
      const pendingDelete = Object.values(panels(shellState).operations.byId).find(
        (operation) =>
          operation?.kind === 'delete' && operation.state === 'waitingForConflictResolution',
      );
      // A checksum job is shown once, as its own activity item (see checksumInBackground).
      const activeOperations = Object.values(panels(shellState).operations.byId).filter(
        (operation): operation is Operation =>
          operation !== undefined &&
          isActiveOperation(operation) &&
          // The backend reports checksum jobs as operations too; they are not in this list.
          (operation.kind as string) !== 'checksum',
      );
      const failedSemanticJobs = [...shellState.semanticJobs.values()].filter(
        (job) => job.stage === 'failed',
      );
      const duplicateInBackground =
        panels(shellState).duplicateState.scanId !== undefined &&
        !isOverlayOpen(shellState, 'duplicates');
      const checksumInBackground =
        panels(shellState).checksumState.jobId !== undefined &&
        !isOverlayOpen(shellState, 'checksum');
      const checksumRunning = checksumInBackground && !panels(shellState).checksumState.isComplete;
      // The photo annotation job (task 0425), while it runs or waits to be dismissed.
      const photoJob = photoJobCards()[0];
      const activityCount =
        activeOperations.length +
        shellState.semanticJobs.size +
        (checksumInBackground ? 1 : 0) +
        (duplicateInBackground ? 1 : 0) +
        (photoJob === undefined ? 0 : 1) +
        browserTransferWiring.jobs().filter((job) => !job.finished).length;
      const activityLabel =
        activityCount === 1
          ? t('shell', 'activitySingle')
          : t('shell', 'activityCount', { count: activityCount });
      const runningSemanticJobs = shellState.semanticJobs.size - failedSemanticJobs.length;
      const duplicatesRunning =
        duplicateInBackground && !panels(shellState).duplicateState.isComplete;
      const activityBusy =
        activeOperations.length > 0 ||
        runningSemanticJobs > 0 ||
        checksumRunning ||
        duplicatesRunning ||
        (photoJob !== undefined && !photoJob.finished);
      const activityKinds = [
        ...new Set([
          ...activeOperations.map((operation) => operationKindLabel(operation.kind)),
          ...(runningSemanticJobs > 0 ? [t('shell', 'indexingActivity')] : []),
          ...(checksumInBackground ? [t('checksums', 'activity')] : []),
          ...(duplicateInBackground ? [t('checksums', 'duplicatesActivity')] : []),
          ...(photoJob === undefined ? [] : [t('photoAnnotation', 'title')]),
          ...(failedSemanticJobs.length > 0 ? [t('shell', 'indexingFailed')] : []),
        ]),
      ];
      const activityStatusLabel =
        activityKinds.length === 0
          ? activityLabel
          : `${activityLabel}: ${activityKinds.join(', ')}`;
      // The macOS overlay keeps native traffic lights while the toolbar draws the title.
      // The browser tab already provides a title; Windows has its own menu/title row.
      const isMacOverlay =
        ui(shellState).runtimeKind === 'tauri' && ui(shellState).platform === 'macos';
      const localisedActions = actionsWiring.keybindingActions();
      const keybindingContext = {
        scope: 'table' as const,
        platform: ui(shellState).platform,
        runtime: attrs.runtime === 'http' ? ('browser' as const) : ('desktop' as const),
      };
      // The terminal gets the room of the function-key bar while it is open (a setting).
      const hideFunctionKeys =
        terminalAvailable(shellState) &&
        (currentSettings?.terminalHideFunctionKeys ?? true) &&
        isTerminalVisible(shellState.openTerminalTabKeys, treeWiring.activeTerminalTabKey());
      const footerBindings = footerFunctionKeyBindings(
        localisedActions,
        currentSettings?.keybindings ?? {},
        keybindingContext,
        (action) =>
          evaluateActionAvailability(
            action.id === 'core.edit' || action.id === 'core.view'
              ? {
                  ...action,
                  contextRequirements: {
                    ...action.contextRequirements,
                    featureAvailable: true,
                  },
                }
              : action,
            shellState.actionCommandController.commandAvailabilityContext(),
          ).available,
        shellState.functionKeyModifiers,
      );
      const liveShortcuts = getLiveBindings(
        localisedActions,
        currentSettings?.keybindings ?? {},
        keybindingContext,
      );
      const shortcutFor = (actionId: string): string | undefined =>
        liveShortcuts.find((binding) => binding.actionId === actionId)?.shortcut;
      configureTooltipShortcuts({
        bindingFor: shortcutFor,
        platform: () => ui(shellState).platform,
      });
      const basketFocused =
        currentWorkspace !== undefined &&
        shellState.basketTabIds.has(
          currentWorkspace.panesById[currentWorkspace.activePaneId]?.activeTabId ?? '',
        );
      const basketF5 =
        basketWiring.basketVisible() && !basketFocused && shortcutFor('core.copy') === 'F5';
      const menuShortcut = (shortcut: string | undefined): string | undefined =>
        shortcut === undefined ? undefined : miscWiring.displayShortcut(shortcut);
      const compactToolbar = currentSettings?.compactToolbar === true;
      const toggleSettingsFromToolbar = (): void => {
        if (shellState.settingsDisclosureElement === undefined) return;
        const openStarted = perfStart();
        setUi(shellState, 'settingsInitialSection', 'appearance');
        shellState.settingsDisclosureElement.open = !shellState.settingsDisclosureElement.open;
        setUi(shellState, 'settingsDialogOpen', shellState.settingsDisclosureElement.open);
        if (ui(shellState).settingsDialogOpen) {
          perfEndAfterRender('settings-open', openStarted, { via: 'button' });
        }
        if (!ui(shellState).settingsDialogOpen && currentSettings !== undefined) {
          settingsWiring.applyAppearance(currentSettings);
          settingsWiring.settingsClosed();
        }
        m.redraw();
      };
      const commandPaletteButton = tooltip(
        miscWiring.labelWithShortcut(
          t('shell', 'commandPalette'),
          shortcutFor('core.palette') ?? 'CTRL+P',
        ),
        m(
          IconButton,
          {
            className: 'fm-command-palette-trigger',
            disabled: environment(shellState).registeredActions.length === 0,
            'aria-label': t('shell', 'commandPalette'),
            onclick: () => {
              setOverlay(shellState, 'commandPalette', true);
            },
          },
          commandIcon(),
        ),
      );
      // Browser host only: the picker upload, beside the command palette (task 0527).
      const uploadButton = capabilities(shellState).browserTransferSupported
        ? tooltip(
            t('action', 'uploadFiles'),
            m(
              IconButton,
              {
                className: 'fm-toolbar-upload',
                disabled: activeDirectory() === undefined,
                'aria-label': t('action', 'uploadFiles'),
                onclick: () => {
                  const active = activeDirectory();
                  if (active !== undefined)
                    browserTransferWiring.runAction('core.uploadFiles', active.location, []);
                },
              },
              actionIcon('core.uploadFiles'),
            ),
          )
        : undefined;
      const syncBrowsingState = shellState.syncedBrowsing?.state() ?? 'off';
      const syncBrowsingLabel = t(
        'pane',
        syncBrowsingState === 'synced'
          ? 'syncBrowsingOn'
          : syncBrowsingState === 'desynced'
            ? 'syncBrowsingApart'
            : 'syncBrowsingOff',
      );
      const syncBrowsingDisabled =
        shellState.syncedBrowsing === undefined || (currentWorkspace?.paneOrder.length ?? 0) < 2;
      // The saved layout replaces the middle of the bar; `undefined` keeps the shipped toolbar.
      const customLayout = ui(shellState).toolbarLayout;
      const toolbarControlFor = (actionId: string): ToolbarControl | undefined => {
        const paneId = currentWorkspace?.activePaneId ?? '';
        const activePane = currentWorkspace?.panesById[paneId];
        const activeTab = activePane?.tabsById[activePane.activeTabId ?? ''];
        const noDirectory = activeDirectory() === undefined;
        switch (actionId) {
          case 'client.back':
            return {
              label: t('shell', 'back'),
              tooltip: t('shell', 'back'),
              icon: arrowLeftIcon(),
              disabled: noDirectory || activeTab?.canNavigateBack !== true,
              onclick: () => void shellState.navigation.back(paneId),
            };
          case 'client.forward':
            return {
              label: t('shell', 'forward'),
              tooltip: t('shell', 'forward'),
              icon: arrowRightIcon(),
              disabled: noDirectory || activeTab?.canNavigateForward !== true,
              onclick: () => void shellState.navigation.forward(paneId),
            };
          case 'core.parent':
            return {
              label: t('shell', 'parentDirectory'),
              tooltip: miscWiring.labelWithShortcut(
                t('shell', 'parentDirectory'),
                shortcutFor('core.parent'),
              ),
              icon: cornerLeftUpIcon(),
              disabled: noDirectory,
              onclick: () => void shellState.navigation.parent(paneId),
            };
          case 'core.findFiles':
            return {
              label: t('shell', 'findFiles'),
              tooltip: miscWiring.labelWithShortcut(
                t('shell', 'findFiles'),
                shortcutFor('core.findFiles'),
              ),
              icon: searchIcon(),
              disabled: noDirectory,
              onclick: () => shellState.findFilesController.openFindFiles(),
            };
          case 'client.searchKnowledge':
            return {
              label: !capabilities(shellState).knowledgeSearchChecked
                ? t('knowledgeSearch', 'checkingAvailability')
                : t(
                    'knowledgeSearch',
                    capabilities(shellState).semanticAssistantAvailable
                      ? 'openWithAskTitle'
                      : 'openTitle',
                  ),
              tooltip: miscWiring.labelWithShortcut(
                !capabilities(shellState).knowledgeSearchChecked
                  ? t('knowledgeSearch', 'checkingAvailability')
                  : t(
                      'knowledgeSearch',
                      capabilities(shellState).semanticAssistantAvailable
                        ? 'openWithAskTitle'
                        : 'openTitle',
                    ),
                shortcutFor('client.searchKnowledge'),
              ),
              icon: contentSearchIcon(),
              className: 'fm-knowledge-search-trigger',
              disabled: !capabilities(shellState).knowledgeSearchAvailable,
              onclick: knowledgeWiring.openKnowledgeSearch,
            };
          case 'client.exploreThemes':
            return {
              label: t('themes', 'openTitle'),
              tooltip: miscWiring.labelWithShortcut(
                t('themes', 'openTitle'),
                shortcutFor('client.exploreThemes'),
              ),
              icon: themeMapIcon(),
              className: 'fm-themes-trigger',
              onclick: knowledgeWiring.openThemes,
            };
          case 'client.basketAdd':
            return {
              label: t('basket', 'add'),
              tooltip: t('basket', 'add'),
              icon: plusIcon(),
              className: 'fm-basket-add-button',
              disabled: basketWiring.basketSourcePaneId() === undefined,
              onclick: basketWiring.collectSelection,
            };
          case 'client.basketToggle': {
            const open = basketWiring.basketTabLocation() !== undefined;
            return {
              label: t('basket', open ? 'close' : 'open'),
              tooltip: t('basket', open ? 'close' : 'open'),
              icon: open ? basketOpenIcon() : basketIcon(),
              className: 'fm-basket-open-button',
              disabled: currentWorkspace === undefined,
              pressed: open,
              onclick: basketWiring.toggleBasket,
            };
          }
          case 'core.compareDirectories':
            return {
              label: t('shell', 'comparePanes'),
              tooltip: miscWiring.labelWithShortcut(
                t('shell', 'comparePanes'),
                shortcutFor('core.compareDirectories'),
              ),
              icon: compareIcon(),
              disabled: noDirectory || (currentWorkspace?.paneOrder.length ?? 0) < 2,
              onclick: () => shellState.comparisonController.startComparison('sizeAndTimestamp'),
            };
          case 'client.syncBrowsing':
            return {
              label: syncBrowsingLabel,
              tooltip: miscWiring.labelWithShortcut(
                syncBrowsingLabel,
                menuShortcut(shortcutFor('core.syncBrowsing')),
              ),
              icon: syncBrowsingState === 'off' ? linkOffIcon() : linkIcon(),
              className: `fm-toolbar-sync-browsing fm-toolbar-sync-${syncBrowsingState}`,
              disabled: syncBrowsingDisabled,
              pressed: syncBrowsingState !== 'off',
              onclick: () => shellState.syncedBrowsing?.toggle(),
            };
          case 'core.palette':
            return {
              label: t('shell', 'commandPalette'),
              tooltip: miscWiring.labelWithShortcut(
                t('shell', 'commandPalette'),
                shortcutFor('core.palette') ?? 'CTRL+P',
              ),
              icon: commandIcon(),
              className: 'fm-command-palette-trigger',
              disabled: environment(shellState).registeredActions.length === 0,
              onclick: () => {
                setOverlay(shellState, 'commandPalette', true);
              },
            };
          default:
            break;
        }
        // Any other registered action: disabled, not hidden, when its context is not met.
        const action = actionsWiring.placeableCommands().find((entry) => entry.id === actionId);
        if (action === undefined) return undefined;
        const available = evaluateActionAvailability(
          action,
          shellState.actionCommandController.commandAvailabilityContext(),
        ).available;
        return {
          label: action.title,
          tooltip: miscWiring.labelWithShortcut(action.title, menuShortcut(shortcutFor(action.id))),
          icon: actionIcon(action.id),
          disabled: !available,
          onclick: () =>
            shellState.actionCommandController.invokePaletteAction(
              action,
              undefined,
              shellState.actionCommandController.actionContext(),
            ),
        };
      };
      const customSplit = customLayout === undefined ? undefined : splitToolbarLayout(customLayout);
      // The bar entries come first, then the More actions, which fill any room left on the bar. The
      // group measures itself after each render and sheds one action per pass from the end, so More
      // actions leave the bar before bar entries do. Whatever is shed goes into the overflow menu.
      const customCandidates =
        customSplit === undefined ? [] : [...customSplit.bar, ...customSplit.more];
      const customFit =
        customSplit === undefined
          ? undefined
          : limitInlineActions(customCandidates, ui(shellState).toolbarVisibleCount);
      const customOverflowIds = customFit?.overflowed ?? [];
      const customHasOverflow = customOverflowIds.length > 0;
      const customToolbarEntries: Vnode[] =
        customSplit === undefined || customFit === undefined
          ? []
          : [
              m(
                '.fm-toolbar-custom-group',
                {
                  oncreate: ({ dom }: VnodeDOM) =>
                    watchToolbarResize(dom as HTMLElement, () => {
                      // Every resize re-renders the bar, which re-measures it from the full set.
                      setUi(shellState, 'toolbarVisibleCount', undefined);
                      m.redraw();
                    }),
                  onremove: ({ dom }: VnodeDOM) => unwatchToolbarResize(dom as HTMLElement),
                  onupdate: ({ dom }: VnodeDOM) => {
                    const group = dom as HTMLElement;
                    const next = nextVisibleCount(
                      ui(shellState).toolbarVisibleCount,
                      customCandidates.filter((item) => item.kind === 'action').length,
                      overflowsToolbar(group),
                    );
                    if (next === ui(shellState).toolbarVisibleCount) return;
                    setUi(shellState, 'toolbarVisibleCount', next);
                    m.redraw();
                  },
                },
                [
                  ...renderToolbarItems(customFit.inline, toolbarControlFor),
                  customHasOverflow
                    ? tooltip(
                        t('shell', 'moreActions'),
                        m(ToolbarOverflow, {
                          label: t('shell', 'moreActions'),
                          open: ui(shellState).toolbarOverflowOpen,
                          items: customOverflowIds.map((id) =>
                            overflowItemFor(id, toolbarControlFor(id) ?? missingToolbarControl(id)),
                          ),
                          onToggle: (open: boolean) => {
                            setUi(shellState, 'toolbarOverflowOpen', open);
                          },
                        }),
                      )
                    : undefined,
                ],
              ),
            ];
      const overflowItems: ToolbarOverflowItem[] = [];
      if (
        capabilities(shellState).knowledgeSearchAvailable ||
        !capabilities(shellState).knowledgeSearchChecked
      ) {
        overflowItems.push({
          id: 'knowledge-search',
          label: !capabilities(shellState).knowledgeSearchChecked
            ? t('knowledgeSearch', 'checkingAvailability')
            : t(
                'knowledgeSearch',
                capabilities(shellState).semanticAssistantAvailable
                  ? 'openWithAskTitle'
                  : 'openTitle',
              ),
          icon: contentSearchIcon(),
          disabled: !capabilities(shellState).knowledgeSearchAvailable,
          onclick: knowledgeWiring.openKnowledgeSearch,
        });
      }
      if (
        capabilities(shellState).themesAvailable &&
        capabilities(shellState).themesWorkspaceIndexed
      ) {
        overflowItems.push({
          id: 'themes',
          label: t('themes', 'openTitle'),
          icon: themeMapIcon(),
          onclick: knowledgeWiring.openThemes,
        });
      }
      overflowItems.push(
        {
          id: 'chat',
          label: t('chat', 'title'),
          icon: messageCircleIcon(),
          onclick: () => void chatWiring.openChat(),
        },
        {
          // Reachable the way the chat pane is: the pane's own overflow menu.
          id: 'image',
          // Without a model of its own the pane can only say so, so the entry waits for one (0325).
          label: !capabilities(shellState).imageGenerationChecked
            ? t('image', 'checkingAvailability')
            : t('image', 'actionTitle'),
          icon: photoIcon(),
          disabled: !capabilities(shellState).imageGenerationAvailable,
          onclick: () => void imageWiring.openImage(),
        },
        {
          id: 'basket-add',
          label: t('basket', 'add'),
          icon: plusIcon(),
          disabled: basketWiring.basketSourcePaneId() === undefined,
          onclick: basketWiring.collectSelection,
        },
        {
          id: 'basket-toggle',
          label:
            basketWiring.basketTabLocation() === undefined
              ? t('basket', 'open')
              : t('basket', 'close'),
          icon: basketWiring.basketTabLocation() === undefined ? basketIcon() : basketOpenIcon(),
          disabled: currentWorkspace === undefined,
          pressed: basketWiring.basketTabLocation() !== undefined,
          onclick: basketWiring.toggleBasket,
        },
        {
          id: 'compare',
          label: t('shell', 'comparePanes'),
          shortcut: menuShortcut(shortcutFor('core.compareDirectories')),
          icon: compareIcon(),
          disabled:
            activeDirectory() === undefined || (currentWorkspace?.paneOrder.length ?? 0) < 2,
          onclick: () => shellState.comparisonController.startComparison('sizeAndTimestamp'),
        },
        {
          id: 'sync-browsing',
          label: syncBrowsingLabel,
          shortcut: menuShortcut(shortcutFor('core.syncBrowsing')),
          icon: syncBrowsingState === 'off' ? linkOffIcon() : linkIcon(),
          disabled: syncBrowsingDisabled,
          pressed: syncBrowsingState !== 'off',
          onclick: () => shellState.syncedBrowsing?.toggle(),
        },
        {
          id: 'operations',
          label: t('shell', 'operationCentre'),
          shortcut: menuShortcut(OPERATION_CENTRE_SHORTCUT),
          icon: operationsIcon(),
          disabled: currentWorkspace === undefined,
          pressed: currentWorkspace?.operationCentre.visible === true,
          onclick: () => {
            setOverlay(shellState, 'activity', false);
            opsWiring.toggleOperationCentre();
          },
        },
        {
          id: 'settings',
          label: t('shell', 'settings'),
          icon: settingsIcon(),
          onclick: toggleSettingsFromToolbar,
        },
        {
          id: 'help',
          label: t('menu', 'help'),
          icon: helpIcon(),
          onclick: () => {
            setOverlay(shellState, 'walkthroughs', true);
          },
        },
      );
      return m(
        '.fm-app-shell',
        {
          'data-mac-titlebar-overlay': isMacOverlay ? 'true' : undefined,
          'data-function-keys': currentSettings?.showFunctionKeys === false ? 'hidden' : undefined,
          'data-mm-preset': 'compact-minimal',
        },
        [
          m(LiveAnnouncer),
          windowHost.windowsTitlebar(),
          m('.fm-workspace-toolbar', { 'data-tauri-drag-region': isMacOverlay ? '' : undefined }, [
            isMacOverlay
              ? m('.fm-mac-toolbar-brand', { onmousedown: startWindowTitlebarDrag }, [
                  m('img.fm-mac-toolbar-icon', {
                    src: '/favicon-96x96.png',
                    alt: '',
                    'aria-hidden': 'true',
                  }),
                  m('span', t('shell', 'title')),
                ])
              : undefined,
            ...(customLayout === undefined
              ? [
                  m(
                    '.fm-navigation-controls',
                    { 'aria-label': t('shell', 'activePaneNavigation') },
                    [
                      tooltip(
                        t('shell', 'back'),
                        m(
                          IconButton,
                          {
                            disabled:
                              activeDirectory() === undefined ||
                              currentWorkspace?.panesById[currentWorkspace.activePaneId]?.tabsById[
                                currentWorkspace.panesById[currentWorkspace.activePaneId]
                                  ?.activeTabId ?? ''
                              ]?.canNavigateBack !== true,
                            'aria-label': t('shell', 'back'),
                            onclick: () =>
                              void shellState.navigation.back(currentWorkspace?.activePaneId ?? ''),
                          },
                          arrowLeftIcon(),
                        ),
                      ),
                      tooltip(
                        t('shell', 'forward'),
                        m(
                          IconButton,
                          {
                            disabled:
                              activeDirectory() === undefined ||
                              currentWorkspace?.panesById[currentWorkspace.activePaneId]?.tabsById[
                                currentWorkspace.panesById[currentWorkspace.activePaneId]
                                  ?.activeTabId ?? ''
                              ]?.canNavigateForward !== true,
                            'aria-label': t('shell', 'forward'),
                            onclick: () =>
                              void shellState.navigation.forward(
                                currentWorkspace?.activePaneId ?? '',
                              ),
                          },
                          arrowRightIcon(),
                        ),
                      ),
                      tooltip(
                        miscWiring.labelWithShortcut(
                          t('shell', 'parentDirectory'),
                          shortcutFor('core.parent'),
                        ),
                        m(
                          IconButton,
                          {
                            disabled: activeDirectory() === undefined,
                            'aria-label': t('shell', 'parentDirectory'),
                            onclick: () =>
                              void shellState.navigation.parent(
                                currentWorkspace?.activePaneId ?? '',
                              ),
                          },
                          cornerLeftUpIcon(),
                        ),
                      ),
                    ],
                  ),
                  m('.fm-toolbar-separator', {
                    role: 'separator',
                    'aria-orientation': 'vertical',
                  }),
                  m('.fm-search-controls', [
                    tooltip(
                      miscWiring.labelWithShortcut(
                        t('shell', 'findFiles'),
                        shortcutFor('core.findFiles'),
                      ),
                      m(
                        IconButton,
                        {
                          disabled: activeDirectory() === undefined,
                          'aria-label': t('shell', 'findFiles'),
                          onclick: () => {
                            shellState.findFilesController.openFindFiles();
                          },
                        },
                        searchIcon(),
                      ),
                    ),
                    !compactToolbar &&
                    (capabilities(shellState).knowledgeSearchAvailable ||
                      !capabilities(shellState).knowledgeSearchChecked)
                      ? tooltip(
                          miscWiring.labelWithShortcut(
                            !capabilities(shellState).knowledgeSearchChecked
                              ? t('knowledgeSearch', 'checkingAvailability')
                              : t(
                                  'knowledgeSearch',
                                  capabilities(shellState).semanticAssistantAvailable
                                    ? 'openWithAskTitle'
                                    : 'openTitle',
                                ),
                            shortcutFor('client.searchKnowledge'),
                          ),
                          m(
                            IconButton,
                            {
                              className: 'fm-knowledge-search-trigger',
                              disabled: !capabilities(shellState).knowledgeSearchAvailable,
                              'aria-label': !capabilities(shellState).knowledgeSearchChecked
                                ? t('knowledgeSearch', 'checkingAvailability')
                                : t(
                                    'knowledgeSearch',
                                    capabilities(shellState).semanticAssistantAvailable
                                      ? 'openWithAskTitle'
                                      : 'openTitle',
                                  ),
                              onclick: knowledgeWiring.openKnowledgeSearch,
                            },
                            contentSearchIcon(),
                          ),
                        )
                      : undefined,
                    !compactToolbar &&
                    capabilities(shellState).themesAvailable &&
                    capabilities(shellState).themesWorkspaceIndexed
                      ? tooltip(
                          miscWiring.labelWithShortcut(
                            t('themes', 'openTitle'),
                            shortcutFor('client.exploreThemes'),
                          ),
                          m(
                            IconButton,
                            {
                              className: 'fm-themes-trigger',
                              'aria-label': t('themes', 'openTitle'),
                              onclick: knowledgeWiring.openThemes,
                            },
                            themeMapIcon(),
                          ),
                        )
                      : undefined,
                    compactToolbar
                      ? tooltip(
                          t('shell', 'moreActions'),
                          m(ToolbarOverflow, {
                            label: t('shell', 'moreActions'),
                            open: ui(shellState).toolbarOverflowOpen,
                            items: overflowItems,
                            onToggle: (open) => {
                              setUi(shellState, 'toolbarOverflowOpen', open);
                            },
                          }),
                        )
                      : undefined,
                  ]),
                  ...(compactToolbar
                    ? []
                    : [
                        m('.fm-toolbar-separator', {
                          role: 'separator',
                          'aria-orientation': 'vertical',
                        }),
                        tooltip(
                          t('basket', 'add'),
                          m(
                            IconButton,
                            {
                              className: 'fm-basket-add-button',
                              disabled: basketWiring.basketSourcePaneId() === undefined,
                              'aria-label': t('basket', 'add'),
                              onclick: basketWiring.collectSelection,
                            },
                            plusIcon(),
                          ),
                        ),
                        tooltip(
                          basketWiring.basketTabLocation() === undefined
                            ? t('basket', 'open')
                            : t('basket', 'close'),
                          m(
                            IconButton,
                            {
                              className: 'fm-basket-open-button',
                              disabled: currentWorkspace === undefined,
                              'aria-label':
                                basketWiring.basketTabLocation() === undefined
                                  ? t('basket', 'open')
                                  : t('basket', 'close'),
                              'aria-pressed': String(
                                basketWiring.basketTabLocation() !== undefined,
                              ),
                              onclick: basketWiring.toggleBasket,
                            },
                            basketWiring.basketTabLocation() === undefined
                              ? basketIcon()
                              : basketOpenIcon(),
                          ),
                        ),
                        m('.fm-toolbar-separator', {
                          role: 'separator',
                          'aria-orientation': 'vertical',
                        }),
                        tooltip(
                          miscWiring.labelWithShortcut(
                            t('shell', 'comparePanes'),
                            shortcutFor('core.compareDirectories'),
                          ),
                          m(
                            IconButton,
                            {
                              disabled:
                                activeDirectory() === undefined ||
                                (currentWorkspace?.paneOrder.length ?? 0) < 2,
                              'aria-label': t('shell', 'comparePanes'),
                              onclick: () =>
                                shellState.comparisonController.startComparison('sizeAndTimestamp'),
                            },
                            compareIcon(),
                          ),
                        ),
                        tooltip(
                          miscWiring.labelWithShortcut(
                            syncBrowsingLabel,
                            shortcutFor('core.syncBrowsing'),
                          ),
                          m(
                            IconButton,
                            {
                              className: `fm-toolbar-sync-browsing fm-toolbar-sync-${syncBrowsingState}`,
                              disabled: syncBrowsingDisabled,
                              'aria-label': syncBrowsingLabel,
                              'aria-pressed': String(syncBrowsingState !== 'off'),
                              onclick: () => shellState.syncedBrowsing?.toggle(),
                            },
                            syncBrowsingState === 'off' ? linkOffIcon() : linkIcon(),
                          ),
                        ),
                      ]),
                  uploadButton,
                  compactToolbar ? undefined : commandPaletteButton,
                ]
              : customToolbarEntries),
            m('.fm-toolbar-spacer', {
              'aria-hidden': 'true',
              'data-tauri-drag-region': isMacOverlay ? '' : undefined,
            }),
            m(
              '.fm-activity-anchor',
              {
                onkeydown: (event: KeyboardEvent) => {
                  if (event.key !== 'Escape' || !isOverlayOpen(shellState, 'activity')) return;
                  event.preventDefault();
                  setOverlay(shellState, 'activity', false);
                  document.querySelector<HTMLButtonElement>('.fm-activity-count')?.focus();
                },
              },
              [
                compactToolbar
                  ? undefined
                  : tooltip(
                      miscWiring.labelWithShortcut(
                        t('shell', 'operationCentre'),
                        OPERATION_CENTRE_SHORTCUT,
                      ),
                      m(
                        IconButton,
                        {
                          className: 'fm-operation-centre-button',
                          disabled: currentWorkspace === undefined,
                          'aria-label': t('shell', 'operationCentre'),
                          'aria-pressed': String(
                            currentWorkspace?.operationCentre.visible === true,
                          ),
                          onclick: () => {
                            setOverlay(shellState, 'activity', false);
                            opsWiring.toggleOperationCentre();
                          },
                        },
                        operationsIcon(),
                      ),
                    ),
                activityCount > 0
                  ? m(
                      'button.fm-activity-count',
                      {
                        type: 'button',
                        className: [
                          failedSemanticJobs.length > 0 ? 'fm-activity-failed' : '',
                          activityBusy ? 'fm-activity-busy' : '',
                        ]
                          .filter(Boolean)
                          .join(' '),
                        'aria-label': activityStatusLabel,
                        'aria-expanded': String(isOverlayOpen(shellState, 'activity')),
                        'aria-controls': 'fm-activity-popover',
                        title: activityStatusLabel,
                        onclick: () => {
                          const opening = !isOverlayOpen(shellState, 'activity');
                          if (opening) closeAllMenus();
                          setOverlay(shellState, 'activity', opening);
                        },
                      },
                      [
                        m('span.fm-activity-icon', activityIcon({ size: 16 })),
                        m('span.fm-activity-number', activityCount),
                      ],
                    )
                  : undefined,
                isOverlayOpen(shellState, 'activity') && activityCount > 0
                  ? m(
                      '.fm-activity-popover#fm-activity-popover',
                      {
                        role: 'region',
                        'aria-label': t('shell', 'showActivity'),
                      },
                      [
                        m('strong', { key: 'heading' }, activityLabel),
                        ...activeOperations.map((operation) =>
                          m(
                            'button.fm-activity-item',
                            {
                              type: 'button',
                              key: operation.id,
                              onclick: () => {
                                setOverlay(shellState, 'activity', false);
                                opsWiring.setOperationCentreVisible(true);
                                requestAnimationFrame(() => {
                                  document
                                    .querySelector<HTMLElement>(
                                      `.fm-operation[data-operation-id="${operation.id}"]`,
                                    )
                                    ?.focus();
                                });
                              },
                            },
                            [
                              m('span', operationKindLabel(operation.kind)),
                              m('span', itemProgressSummary(operation)),
                              m('span.fm-activity-target', t('shell', 'openOperation')),
                            ],
                          ),
                        ),
                        ...(photoJob === undefined
                          ? []
                          : [
                              m('.fm-activity-row', { key: 'photo-annotation' }, [
                                m(
                                  'button.fm-activity-item',
                                  {
                                    type: 'button',
                                    title: photoJob.title,
                                    onclick: () => {
                                      setOverlay(shellState, 'activity', false);
                                      photoJob.onOpen?.();
                                    },
                                  },
                                  [
                                    m('span', photoJob.title),
                                    m('span', photoJob.detail),
                                    m('span.fm-activity-target', t('photoAnnotation', 'openModal')),
                                  ],
                                ),
                                photoJob.finished && photoJob.onDismiss !== undefined
                                  ? m(
                                      'button.fm-activity-dismiss',
                                      {
                                        type: 'button',
                                        title: t('photoAnnotation', 'dismissJob'),
                                        'aria-label': t('photoAnnotation', 'dismissJob'),
                                        onclick: () => photoJob.onDismiss?.(),
                                      },
                                      trashIcon({ size: 16 }),
                                    )
                                  : undefined,
                              ]),
                            ]),
                        ...(duplicateInBackground
                          ? [
                              m(
                                'button.fm-activity-item',
                                {
                                  type: 'button',
                                  key: 'duplicates',
                                  onclick: () => {
                                    setOverlay(shellState, 'activity', false);
                                    setOverlay(shellState, 'duplicates', true);
                                  },
                                },
                                [
                                  m('span', t('checksums', 'duplicatesActivity')),
                                  m(
                                    'span',
                                    panels(shellState).duplicateState.isComplete
                                      ? t('checksums', 'duplicatesReady')
                                      : duplicateProgressLabel(
                                          panels(shellState).duplicateState.progress,
                                        ),
                                  ),
                                  m('span.fm-activity-target', t('checksums', 'openResults')),
                                ],
                              ),
                            ]
                          : []),
                        ...(checksumInBackground
                          ? [
                              m(
                                'button.fm-activity-item',
                                {
                                  type: 'button',
                                  key: 'checksums',
                                  onclick: () => {
                                    setOverlay(shellState, 'activity', false);
                                    setOverlay(shellState, 'checksum', true);
                                  },
                                },
                                [
                                  m('span', t('checksums', 'activity')),
                                  m(
                                    'span',
                                    progressLabel({
                                      algorithms: panels(shellState).checksumState.algorithms,
                                      entries: panels(shellState).checksumState.entries,
                                      totalEntries: panels(shellState).checksumState.totalEntries,
                                      isComplete: panels(shellState).checksumState.isComplete,
                                      isCancelled: panels(shellState).checksumState.isCancelled,
                                    } as ChecksumResultsViewAttrs),
                                  ),
                                  m('span.fm-activity-target', t('checksums', 'openResults')),
                                ],
                              ),
                            ]
                          : []),
                        ...[...shellState.semanticJobs.values()].map((job) => {
                          const failed = job.stage === 'failed';
                          const item = m(
                            'button.fm-activity-item',
                            {
                              type: 'button',
                              onclick: () => {
                                setOverlay(shellState, 'activity', false);
                                if (failed) {
                                  shellState.semanticJobs.delete(job.jobId);
                                  acknowledgedJobs.acknowledge(job.jobId);
                                  acknowledgeFailure(localStorage, job.jobId, job.errors);
                                }
                                settingsWiring.openSettingsDialog('semantic');
                              },
                            },
                            [
                              m(
                                'span',
                                failed
                                  ? job.errors > 0
                                    ? t('shell', 'indexingFailures', job.errors)
                                    : t('shell', 'indexingFailed')
                                  : indexingActivityLabel(
                                      shellState.semanticRootNames.get(
                                        job.jobId.replace(/^root:/, ''),
                                      ),
                                    ),
                              ),
                              failed
                                ? undefined
                                : m(
                                    'span',
                                    job.total > 0
                                      ? t('shell', 'indexingParts', {
                                          done: job.completed,
                                          total: job.total,
                                          percent: Math.floor((job.completed / job.total) * 100),
                                        })
                                      : job.completed === 1
                                        ? t('shell', 'indexingScannedOne')
                                        : t('shell', 'indexingScanned', { count: job.completed }),
                                  ),
                              m('span.fm-activity-target', t('shell', 'openSemanticStatus')),
                            ],
                          );
                          // A finished-with-errors warning can be cleared right here, without
                          // opening Semantic settings.
                          return m('.fm-activity-row', { key: job.jobId }, [
                            item,
                            m(
                              'button.fm-activity-dismiss',
                              {
                                type: 'button',
                                title: t('shell', 'dismissIndexingWarning'),
                                'aria-label': t('shell', 'dismissIndexingWarning'),
                                onclick: () => {
                                  shellState.semanticJobs.delete(job.jobId);
                                  acknowledgedJobs.acknowledge(job.jobId);
                                  if (job.stage === 'failed') {
                                    acknowledgeFailure(localStorage, job.jobId, job.errors);
                                  }
                                  if (
                                    shellState.semanticJobs.size === 0 &&
                                    summariseActiveOperations(panels(shellState).operations) ===
                                      undefined
                                  ) {
                                    setOverlay(shellState, 'activity', false);
                                  }
                                },
                              },
                              trashIcon({ size: 16 }),
                            ),
                          ]);
                        }),
                      ],
                    )
                  : undefined,
              ],
            ),
            compactToolbar
              ? undefined
              : m('.fm-toolbar-separator', {
                  role: 'separator',
                  'aria-orientation': 'vertical',
                }),
            tooltip(
              t('shell', 'workspaceSwitcherLabel', {
                name: currentWorkspace?.name ?? t('shell', 'none'),
              }),
              m(
                IconButton,
                {
                  className: 'fm-workspace-switcher-button',
                  'aria-label': t('shell', 'workspaceSwitcherLabel', {
                    name: currentWorkspace?.name ?? t('shell', 'none'),
                  }),
                  onclick: () => {
                    if (shellState.workspaceDisclosureElement !== undefined) {
                      const opening = !shellState.workspaceDisclosureElement.open;
                      if (opening) closeAllMenus();
                      shellState.workspaceDisclosureElement.open = opening;
                    }
                  },
                },
                layoutGridIcon(),
              ),
            ),
            customLayout === undefined && compactToolbar ? uploadButton : undefined,
            customLayout === undefined && compactToolbar ? commandPaletteButton : undefined,
            m(
              'details.fm-workspace-disclosure',
              {
                oncreate: ({ dom }) => {
                  shellState.workspaceDisclosureElement = dom as HTMLDetailsElement;
                },
                onremove: () => {
                  shellState.workspaceDisclosureElement = undefined;
                },
              },
              [
                m('summary.fm-disclosure-summary-hidden'),
                m('.fm-workspace-switcher-backdrop', {
                  onclick: (event: MouseEvent) => {
                    const disclosure = (event.currentTarget as HTMLElement).closest('details');
                    if (disclosure instanceof HTMLDetailsElement) disclosure.open = false;
                  },
                }),
                m(
                  '.fm-workspace-switcher-panel',
                  { role: 'dialog', 'aria-label': t('shell', 'workspaceSwitcher') },
                  [
                    m('.fm-workspace-switcher-heading', [
                      m('strong', t('shell', 'workspaceSwitcher')),
                      m(
                        'button',
                        {
                          type: 'button',
                          'aria-label': t('shell', 'closeWorkspaces'),
                          onclick: (event: MouseEvent) => {
                            const disclosure = (event.currentTarget as HTMLElement).closest(
                              'details',
                            );
                            if (disclosure instanceof HTMLDetailsElement) {
                              disclosure.open = false;
                              disclosure.querySelector('summary')?.focus();
                            }
                          },
                        },
                        closeIcon(),
                      ),
                    ]),
                    m(WorkspaceSwitcher, {
                      summaries: sortWorkspaceSummaries(environment(shellState).workspaceSummaries),
                      // An ephemeral window's own id is never listed here (ephemeral workspaces
                      // are excluded from the switcher) - the row that should read as "current"
                      // is the named workspace it was forked from, if any. A non-ephemeral
                      // window (the main/dock window) already is that named workspace.
                      activeWorkspaceId:
                        currentWorkspace === undefined
                          ? undefined
                          : currentWorkspace.ephemeral
                            ? currentWorkspace.forkedFrom
                            : currentWorkspace.id,
                      error: environment(shellState).workspaceActionError,
                      onSwitch: (workspaceId) => {
                        void switchWorkspace(workspaceId);
                      },
                      onCreate: () => shellState.workspaceController.createWorkspaceAction(),
                      onRename: (workspaceId, name) =>
                        shellState.workspaceController.renameWorkspaceAction(workspaceId, name),
                      onDelete: (workspaceId) =>
                        shellState.workspaceController.deleteWorkspaceAction(workspaceId),
                      ...(shellState.client.openWorkspaceWindow === undefined
                        ? {}
                        : {
                            onOpenInNewWindow: (workspaceId: WorkspaceId) => {
                              void shellState.client.openWorkspaceWindow?.(workspaceId);
                              if (shellState.workspaceDisclosureElement !== undefined) {
                                shellState.workspaceDisclosureElement.open = false;
                              }
                            },
                          }),
                      ...(shellState.client.resyncWorkspace === undefined ||
                      currentWorkspace === undefined
                        ? {}
                        : {
                            onUpdate: (workspaceId: WorkspaceId) => {
                              void resyncWorkspace(shellState.client, workspaceId);
                            },
                          }),
                    }),
                  ],
                ),
              ],
            ),
            semanticInstallation === undefined
              ? undefined
              : m(
                  'button.fm-semantic-install-status',
                  {
                    type: 'button',
                    className: `fm-semantic-install-${semanticInstallation.state}`,
                    title: semanticInstallation.message,
                    'aria-label': semanticInstallation.message,
                    onclick: () => settingsWiring.openSettingsDialog('semantic'),
                  },
                  activityIcon({ size: 16 }),
                ),
            ...(compactToolbar
              ? []
              : [
                  m('.fm-toolbar-separator', {
                    role: 'separator',
                    'aria-orientation': 'vertical',
                  }),
                  tooltip(
                    miscWiring.labelWithShortcut(
                      t('shell', 'openSettings'),
                      `${ui(shellState).platform === 'macos' ? 'Cmd' : 'Ctrl'}+,`,
                    ),
                    m(
                      IconButton,
                      {
                        className: 'fm-settings-button',
                        'aria-label': t('shell', 'settings'),
                        onclick: toggleSettingsFromToolbar,
                      },
                      settingsIcon(),
                    ),
                  ),
                  tooltip(
                    t('menu', 'help'),
                    m(
                      IconButton,
                      {
                        className: 'fm-settings-button fm-help-trigger',
                        'aria-label': t('walkthroughs', 'title'),
                        onclick: () => {
                          setOverlay(shellState, 'walkthroughs', true);
                        },
                      },
                      helpIcon(),
                    ),
                  ),
                ]),
            m(
              'details.fm-settings-disclosure',
              {
                oncreate: ({ dom }) => {
                  shellState.settingsDisclosureElement = dom as HTMLDetailsElement;
                },
                onremove: () => {
                  shellState.settingsDisclosureElement = undefined;
                },
                ontoggle: (event: Event) => {
                  const open = (event.currentTarget as HTMLDetailsElement).open;
                  if (ui(shellState).settingsDialogOpen === open) return;
                  setUi(shellState, 'settingsDialogOpen', open);
                  if (!open && currentSettings !== undefined) {
                    settingsWiring.applyAppearance(currentSettings);
                    settingsWiring.settingsClosed();
                  }
                  m.redraw();
                },
              },
              [
                m('summary.fm-disclosure-summary-hidden'),
                m(
                  '.fm-settings-editor',
                  {
                    role: 'dialog',
                    'aria-label': t('shell', 'settings'),
                    // Close only when the press and the release both land on the backdrop: a click
                    // whose target a redraw removed would otherwise dismiss the dialog.
                    onmousedown: (event: MouseEvent) => {
                      settingsBackdropPressed = event.target === event.currentTarget;
                    },
                    onclick: (event: MouseEvent) => {
                      const pressedOnBackdrop = settingsBackdropPressed;
                      settingsBackdropPressed = false;
                      if (pressedOnBackdrop && event.target === event.currentTarget) {
                        settingsWiring.closeSettingsDialog();
                      }
                    },
                  },
                  [
                    m('.fm-settings-editor-panel.fm-settings-editor-panel--fixed-footer', [
                      m('.fm-settings-editor-heading', [
                        m('strong', t('shell', 'settings')),
                        m(
                          'button',
                          {
                            type: 'button',
                            'aria-label': t('shell', 'closeSettings'),
                            onclick: () => settingsWiring.closeSettingsDialog(),
                          },
                          closeIcon(),
                        ),
                      ]),
                      currentSettings === undefined
                        ? m('p', t('shell', 'loading'))
                        : ui(shellState).settingsDialogOpen
                          ? m(SettingsEditor, {
                              onVocabularyAttached: () => void labellingJobs.refresh(),
                              client: attrs.client,
                              settings: currentSettings,
                              initialSection: ui(shellState).settingsInitialSection,
                              openCloudEndpoint: () => {
                                const requested = openFirstRunCloudEndpoint;
                                openFirstRunCloudEndpoint = false;
                                return requested;
                              },
                              ...(currentWorkspace === undefined
                                ? {}
                                : { activeWorkspaceId: currentWorkspace.id }),
                              ...(activeDirectory()?.location === undefined
                                ? {}
                                : { activeLocation: activeDirectory()?.location }),
                              paneFolderLocations: paneFolderLocations(),
                              actions: actionsWiring.localisedRegisteredActions(),
                              platform: ui(shellState).platform,
                              runtime: ui(shellState).keybindingRuntime,
                              plugins: shellState.plugins,
                              onOpenNotesSetup: () => {
                                settingsWiring.closeSettingsDialog();
                                void shellState.notesController?.openSetup();
                              },
                              onToolbarLayoutChange: (layout) => {
                                setUi(shellState, 'toolbarLayout', layout);
                                m.redraw();
                              },
                              toolbarVisibleCount: ui(shellState).toolbarVisibleCount,
                              toolbarActions: actionsWiring.placeableCommands(),
                              ...(currentWorkspace === undefined
                                ? {}
                                : {
                                    onIndexNotes: (root: Location) => {
                                      const workspaceId = currentWorkspace?.id;
                                      if (workspaceId === undefined) return;
                                      settingsWiring.closeSettingsDialog();
                                      setRequest(shellState, 'semanticEnrolmentRequest', {
                                        workspaceId,
                                        location: root,
                                      });
                                      m.redraw();
                                    },
                                  }),
                              onOpenNote: (path: string) => {
                                const paneId = ui(shellState).workspace?.activePaneId;
                                if (paneId === undefined) return;
                                shellState.client.readNote(path).then(
                                  (note) => {
                                    settingsWiring.closeSettingsDialog();
                                    previewWiring.openEditor(shellState.client, paneId, {
                                      id: crypto.randomUUID(),
                                      location: note.location,
                                      name: decodeURIComponent(
                                        note.location.uri.split('/').pop() ?? path,
                                      ),
                                      kind: 'file',
                                      hidden: false,
                                      readOnly: false,
                                      metadataRevision: 0,
                                    });
                                    m.redraw();
                                  },
                                  (failure: unknown) => toast({ text: errorText(failure) }),
                                );
                              },
                              onOpenLocation: (location: Location) => {
                                const paneId = activeDirectory()?.paneId;
                                settingsWiring.closeSettingsDialog();
                                if (paneId !== undefined)
                                  void shellState.navigation.navigate(paneId, location);
                              },
                              onPreview: (draft: Settings) => {
                                settingsWiring.applyAppearance(draft);
                                m.redraw();
                              },
                              onSave: async (draft: Settings) => {
                                const showHiddenChanged =
                                  currentSettings !== undefined &&
                                  currentSettings.showHiddenFiles !== draft.showHiddenFiles;
                                await updateLocationSettings(attrs.client, (latest) => ({
                                  ...draft,
                                  multiRenamePresets: latest.multiRenamePresets,
                                  filterPresets: latest.filterPresets,
                                  syncProfiles: latest.syncProfiles,
                                }));
                                settingsWiring.applyAppearance(draft);
                                settingsWiring.closeSettingsDialog();
                                if (showHiddenChanged) {
                                  void settingsWiring.applyShowHiddenFilesToAllTabs(
                                    attrs.client,
                                    draft.showHiddenFiles,
                                  );
                                }
                              },
                              onCancel: () => {
                                if (currentSettings !== undefined)
                                  settingsWiring.applyAppearance(currentSettings);
                                settingsWiring.closeSettingsDialog();
                              },
                              onTogglePlugin: (pluginId: PluginId, enabled: boolean) =>
                                attrs.client.setPluginEnabled(pluginId, enabled),
                              onRequestPluginLogs: (
                                pluginId: PluginId,
                              ): Promise<readonly PluginLogEntry[]> =>
                                attrs.client.getPluginLogs(pluginId),
                              onSemanticStatusChange: (status) => {
                                void knowledgeWiring.refreshSemanticAssistantAvailability(status);
                                void knowledgeWiring.refreshKnowledgeSearchAvailability();
                              },
                              semanticInstallInProgress:
                                semanticInstallation?.state === 'installing',
                              onSemanticInstallationChange: (state, message) => {
                                setUi(shellState, 'semanticInstallation', { state, message });
                                if (state !== 'installing') {
                                  toast({
                                    text: message,
                                    className: `fm-semantic-install-${state}`,
                                  });
                                }
                                m.redraw();
                              },
                            })
                          : undefined,
                    ]),
                  ],
                ),
              ],
            ),
          ]),
          ...renderShellDialogs(
            shellIntro({
              shellState,
              client: attrs.client,
              knowledgeWiring,
              settingsWiring,
              onConnectFirstRunCloud: () => {
                openFirstRunCloudEndpoint = true;
              },
            }),
          ),
          m('main.fm-workspace', [
            (() => {
              const entries = visibleSidebarEntries(ui(shellState).toolbarLayout?.sidebar ?? []);
              if (entries.length === 0) return undefined;
              const favourites = currentSettings?.favouriteLocations ?? [];
              return m(
                'nav.fm-command-sidebar',
                { 'aria-label': t('settings', 'toolbarEditorSidebarTitle') },
                entries.map((entry) => {
                  // Ends one group of commands and starts the next.
                  if (entry.kind === 'separator') {
                    return m('.fm-command-sidebar-separator', {
                      role: 'separator',
                      'aria-orientation': 'horizontal',
                    });
                  }
                  // A narrow icon rail: the name is a delayed tooltip, not visible text.
                  if (entry.kind === 'favourite') {
                    const favourite = favourites.find(
                      (listed) => listed.location.uri === entry.locationUri,
                    );
                    const name = favourite?.label ?? entry.locationUri;
                    return tooltip(
                      name,
                      m(
                        'button.fm-command-sidebar-item',
                        {
                          type: 'button',
                          'aria-label': name,
                          disabled: favourite === undefined,
                          onclick: () => {
                            const paneId = currentWorkspace?.activePaneId;
                            if (favourite === undefined || paneId === undefined) return;
                            void shellState.navigation.navigate(paneId, favourite.location);
                          },
                        },
                        favouriteStarFilledIcon(),
                      ),
                    );
                  }
                  const control =
                    toolbarControlFor(entry.actionId) ?? missingToolbarControl(entry.actionId);
                  return tooltip(
                    control.tooltip,
                    m(
                      'button.fm-command-sidebar-item',
                      {
                        type: 'button',
                        'aria-label': control.label,
                        disabled: control.disabled === true,
                        onclick: control.onclick,
                      },
                      control.icon,
                    ),
                  );
                }),
              );
            })(),
            (() => {
              const treeRoots = ui(shellState).treeSidebarOpen ? treeWiring.treeRoots() : undefined;
              if (treeRoots === undefined) return undefined;
              const activeLocationUri = activeDirectory()?.location.uri;
              return m.fragment({}, [
                m('button.fm-directory-tree-backdrop', {
                  type: 'button',
                  tabindex: -1,
                  'aria-hidden': 'true',
                  onclick: treeWiring.toggleDirectoryTree,
                }),
                m('.fm-directory-tree-sidebar', [
                  m('.fm-directory-tree-header', [
                    m('span', t('tree', 'directoryTree')),
                    m(
                      'button.fm-directory-tree-all',
                      {
                        type: 'button',
                        'aria-pressed':
                          currentSettings?.directoryTree.allLocations === true ? 'true' : 'false',
                        disabled: currentSettings === undefined,
                        onclick: treeWiring.toggleAllLocations,
                      },
                      t('tree', 'allLocations'),
                    ),
                    m(
                      'button.fm-directory-tree-close',
                      {
                        type: 'button',
                        'aria-label': t('tree', 'toggleSidebar'),
                        onclick: treeWiring.toggleDirectoryTree,
                      },
                      closeIcon({ size: 13 }),
                    ),
                  ]),
                  m(DirectoryTree, {
                    root: treeRoots,
                    state: ui(shellState).treeState,
                    ...(activeLocationUri === undefined ? {} : { activeLocationUri }),
                    onToggleExpand: (location: Location) => {
                      treeWiring.toggleTreeNode(location);
                      m.redraw();
                    },
                    onActivate: (location: Location) => {
                      const active = activeDirectory();
                      if (active === undefined) return;
                      void shellState.navigation?.navigate(active.paneId, location);
                    },
                    onDragStart: (location, event) => {
                      setUi(shellState, 'draggedLocations', [location]);
                      event.dataTransfer?.setData('application/x-fm-locations', 'internal');
                      if (event.dataTransfer != null) event.dataTransfer.effectAllowed = 'copyMove';
                    },
                    onDragEnd: () => {
                      setUi(shellState, 'draggedLocations', []);
                    },
                    ...(capabilities(shellState).nativeDragOutSupported
                      ? {
                          onPointerDragStart: (location: Location) => {
                            setUi(shellState, 'draggedLocations', [location]);
                          },
                          onPointerDragCancel: () => {
                            setUi(shellState, 'draggedLocations', []);
                          },
                          pointerDragEffect: (event: DropModifiers) =>
                            operationForDrop(ui(shellState).platform, event),
                          onPointerDragOut: (location: Location) => {
                            setUi(shellState, 'draggedLocations', [location]);
                            shellState.nativeDragSourceInternal = true;
                            return shellState.client
                              .startNativeDrag([location])
                              .catch((error: unknown) => {
                                setUi(shellState, 'draggedLocations', []);
                                shellState.nativeDragSourceInternal = false;
                                setRequest(
                                  shellState,
                                  'clipboardMessage',
                                  workspaceErrorMessage(error, t('shell', 'nativeDragFailed')),
                                );
                                m.redraw();
                              });
                          },
                        }
                      : {}),
                    onDragOver: (location, event) =>
                      dropWiring.locationDrop.over(
                        location,
                        treeWiring.treeDropWritable(location),
                        event,
                      ),
                    onDrop: (location, event) =>
                      dropWiring.locationDrop.drop(
                        location,
                        treeWiring.treeDropWritable(location),
                        event,
                      ),
                    onTabOut: (direction) => {
                      const paneOrder = currentWorkspace?.paneOrder;
                      if (paneOrder === undefined || paneOrder.length === 0) return;
                      const targetPaneId =
                        direction === 1 ? paneOrder[0] : paneOrder[paneOrder.length - 1];
                      if (targetPaneId !== undefined)
                        globalKeydownHandlerContext.focusPane(targetPaneId);
                    },
                    registerFocus: (focus) => {
                      shellState.focusDirectoryTree = focus;
                    },
                  } satisfies DirectoryTreeAttrs),
                ]),
              ]);
            })(),
            currentWorkspace === undefined
              ? m(
                  '.fm-workspace-loading',
                  environment(shellState).workspaceError ?? t('shell', 'loading'),
                )
              : m(WorkspaceLayoutView, {
                  workspace: currentWorkspace,
                  paneContent: (paneId) => {
                    const tabId = currentWorkspace?.panesById[paneId]?.activeTabId;
                    if (
                      currentWorkspace !== undefined &&
                      tabId !== undefined &&
                      shellState.basketTabIds.has(tabId)
                    ) {
                      basketWiring.syncBasketVirtualDirectory(paneId, tabId, currentWorkspace.id);
                    }
                    const content = shellState.paneContentBuilder(
                      attrs.client,
                      attrs.entryFormatSettings ?? ui(shellState).loadedEntryFormatSettings,
                      paneId,
                    );
                    const basketTabs = currentWorkspace?.panesById[paneId]?.tabOrder.filter((id) =>
                      shellState.basketTabIds.has(id),
                    );
                    const isActiveBasketTab =
                      currentWorkspace !== undefined &&
                      tabId !== undefined &&
                      shellState.basketTabIds.has(tabId);
                    const titledContent =
                      basketTabs === undefined || basketTabs.length === 0
                        ? content
                        : {
                            ...content,
                            groupByParent: basketTabs.some((id) => id === tabId),
                            ...(isActiveBasketTab
                              ? {
                                  location: basketWiring.basketVirtualLocation(currentWorkspace.id),
                                  breadcrumbLabel: t('basket', 'title'),
                                }
                              : {}),
                            viewerTitles: new Map([
                              ...(content.viewerTitles ?? []),
                              ...basketTabs.map((id): [TabId, string] => [
                                id,
                                t('basket', 'title'),
                              ]),
                            ]),
                          };
                    return titledContent;
                  },
                  onActivatePane: (paneId) =>
                    void activatePane(attrs.client, paneId).catch(() => undefined),
                  onUpdateLayout: (layout) => updateLayout(attrs.client, layout),
                  onSelectTab: (paneId, tabId) => selectTab(attrs.client, paneId, tabId),
                  onCloseTab: (paneId, tabId) =>
                    shellState.tabController.requestCloseTab(paneId, tabId),
                  onNewTab: (paneId) => shellState.tabController.openTab(paneId),
                  onMoveTab: (sourcePaneId, tabId, targetPaneId, targetIndex) =>
                    moveTab(attrs.client, sourcePaneId, tabId, targetPaneId, targetIndex),
                  onFocusTerminal: () => shellState.focusTerminal?.() ?? false,
                  onFocusViewer: () => {
                    const paneId = miscWiring.openViewerPaneId();
                    if (paneId !== undefined) {
                      miscWiring.focusViewer(paneId);
                      m.redraw();
                      return true;
                    }
                    const editorPaneId = miscWiring.openEditorPaneId();
                    if (editorPaneId === undefined) return false;
                    miscWiring.focusEditor(editorPaneId);
                    return true;
                  },
                  onPaneCycleBoundary: () => {
                    if (!ui(shellState).treeSidebarOpen) return false;
                    shellState.focusDirectoryTree?.();
                    return true;
                  },
                  registerFlush: (flush) => {
                    shellState.flushPendingLayoutUpdate = flush;
                  },
                  registerFocusPane: (focus) => {
                    shellState.focusPane = focus;
                  },
                  searchPresentationForLocationUri: (uri) =>
                    shellState.findFilesPresentationsByLocationUri.get(uri),
                  onRefreshSearch: (uri, paneId) =>
                    shellState.findFilesController.refreshSearch(uri, paneId),
                }),
            panels(shellState).snapshotState.jobId !== undefined &&
              shellState.snapshotController !== undefined &&
              m(SnapshotView, {
                state: panels(shellState).snapshotState,
                onCancel: () => void shellState.snapshotController?.cancel(),
                onClose: () => shellState.snapshotController?.close(),
              }),
            panels(shellState).linkDoctorState.scanId !== undefined &&
              shellState.linkDoctorController !== undefined &&
              m(LinkDoctorView, {
                state: panels(shellState).linkDoctorState,
                onFindReplacement: (problem) =>
                  void shellState.linkDoctorController?.findReplacement(problem),
                onRepoint: (problem, candidate) =>
                  void shellState.linkDoctorController?.repointSymlink(problem, candidate),
                onOpenSource: (problem) => shellState.linkDoctorController?.openSource(problem),
                onCancel: () => void shellState.linkDoctorController?.cancel(),
                onClose: () => shellState.linkDoctorController?.close(),
              }),
            panels(shellState).photoAnnotationState.phase !== 'closed' &&
              shellState.photoAnnotationController !== undefined &&
              m(PhotoAnnotationView, {
                state: panels(shellState).photoAnnotationState,
                onConfirm: () => void shellState.photoAnnotationController?.confirm(),
                onToggleCaptions: (captions: boolean) =>
                  void shellState.photoAnnotationController?.setCaptions(captions),
                onCancel: () => void shellState.photoAnnotationController?.cancel(),
                onClose: () => shellState.photoAnnotationController?.close(),
                onDeleteOrphans: () => void shellState.photoAnnotationController?.deleteOrphans(),
              }),
            panels(shellState).photoWriteBackState.phase !== 'closed' &&
              shellState.photoWriteBackController !== undefined &&
              m(PhotoWriteBackView, {
                state: panels(shellState).photoWriteBackState,
                descriptionSupported: panels(shellState).photoWriteBackState.photos.some((photo) =>
                  photo.providerId.includes('onedrive'),
                ),
                onOptions: (change) => shellState.photoWriteBackController?.setOptions(change),
                onStart: () => void shellState.photoWriteBackController?.start(),
                onClose: () => shellState.photoWriteBackController?.close(),
              }),
            shellState.notesController !== undefined &&
              m(NotesDialogs, {
                state: panels(shellState).notesState,
                controller: shellState.notesController,
                client: attrs.client,
                workspaceId: currentWorkspace?.id,
              }),
            panels(shellState).musicDuplicatesState.scanId !== undefined &&
              shellState.musicDuplicatesController !== undefined &&
              m(MusicDuplicatesView, {
                state: panels(shellState).musicDuplicatesState,
                isLastCopy: (uri) => shellState.musicDuplicatesController?.isLastCopy(uri) ?? false,
                onToggle: (uri) => shellState.musicDuplicatesController?.toggle(uri),
                onSelectSuggested: () =>
                  shellState.musicDuplicatesController?.selectSuggestedRemovals(),
                onClearSelection: () => shellState.musicDuplicatesController?.clearSelection(),
                onRemoveSelected: () => void shellState.musicDuplicatesController?.removeSelected(),
                onCancel: () => void shellState.musicDuplicatesController?.cancel(),
                onClose: () => shellState.musicDuplicatesController?.close(),
              }),
          ]),
          cleanupReportWiring.view(),
          ...renderShellDialogs([
            {
              id: 'CullingCompare',
              when: culling.isComparing,
              render: culling.compareView,
            },
            ...shellOverlays({
              shellState,
              client: attrs.client,
              pendingDelete,
              appDialogsContext,
              contextMenu,
              semanticEnrolmentRequest,
              currentSettings,
              currentWorkspace,
              availableAppUpdate,
              actionsWiring,
              knowledgeWiring,
              treeWiring,
              terminal: {
                paneContext: terminalPaneContext,
                folderNames: terminalFolderNames,
                models: terminalModels,
                followFolder: followTerminalFolder,
                permissions: terminalPermissions,
                remember: terminalRemember,
                toggle: globalKeydownHandlerContext.toggleTerminal,
              },
              activeDirectory,
              activeTabKey,
              updateLocationSettings,
              openNewFromTemplate,
              checksumDialogButtons,
              duplicateDialogButtons,
            }),
            ...requestDialogs({
              shellState,
              client: attrs.client,
              dialogWiring,
              gitFiles: gitFilesWiring,
              paneFolderLocations,
              openViewer: (paneId, entry) =>
                previewWiring.openViewer(shellState.client, paneId, entry),
              updateSettings: (update) => updateLocationSettings(attrs.client, update),
            }),
          ]),
          shellState.appState !== undefined && shellState.playerController !== undefined
            ? m(MiniPlayer, {
                state: shellState.appState.player,
                controller: shellState.playerController,
              })
            : undefined,
          hideFunctionKeys || currentSettings?.showFunctionKeys === false
            ? undefined
            : m(
                '.fm-function-key-bar',
                m(
                  '.fm-function-key-list',
                  footerBindings.map((binding) => {
                    const collect =
                      basketF5 && binding.actionId === 'core.copy' && binding.shortcut === 'F5';
                    const available = collect
                      ? basketWiring.basketSourcePaneId() !== undefined
                      : binding.actionAvailable;
                    return m(
                      'button.fm-function-key',
                      {
                        key: binding.actionId,
                        type: 'button',
                        disabled: !available,
                        onclick: available
                          ? () => miscWiring.invokeFunctionKeyShortcut(binding.shortcut)
                          : undefined,
                      },
                      `${binding.key} ${collect ? t('basket', 'addShort') : miscWiring.functionKeyTitle(binding)}`,
                    );
                  }),
                ),
              ),
        ],
      );
    },
  };
};
