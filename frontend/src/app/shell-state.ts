/**
 * The application shell's mutable state (task 0290).
 *
 * `AppShell` used to hold every piece of shell state in ~170 closure-level `let`/`const`
 * bindings. A closure binding cannot be shared: the only way to reach it from another module was
 * to hand-write a `getX`/`setX` pair per field, which is exactly why the shell's wiring grew back
 * into one 8 000-line file after every extraction. This module turns that state into one
 * explicitly-typed object created per shell instance, so a wiring module can take `state` (and
 * the handful of collaborators it actually needs) instead of a wall of accessors.
 *
 * Field semantics are unchanged: a field annotated `X | undefined` is the shell's "not set yet",
 * mutations stay local to the feature that owns them, and nothing here touches the network.
 */

import type { FileManagerClient } from '../api/client/file-manager-client';
import type { ActionCommandController } from '../features/actions/action-command-controller';
import type { AssistantTabEntry } from '../features/assistant/assistant-tab-state';
import type { ChatTabEntry } from '../features/chat/chat-tab-state';
import type { ChecksumController } from '../features/checksums/checksum-controller';
import { readChecksumAutoOpen } from '../features/checksums/checksum-state';
import { createOsFileClipboard } from '../features/clipboard/os-file-clipboard';
import { CommandRecency } from '../features/command-palette/recency';
import type { ComparisonController } from '../features/comparison/comparison-controller';
import { createDialogUIController } from '../features/dialogs/dialog-ui-controller';
import type { FileTagsLoader } from '../features/directory-table/file-tags-loader';
import type { FinderTagsLoader } from '../features/directory-table/finder-tags-loader';
import type { ImageSummaryLoader } from '../features/directory-table/image-summary-loader';
import type { NativeIconLoader } from '../features/directory-table/native-icon-loader';
import type { ThumbnailLoader } from '../features/directory-table/thumbnail-loader';
import type { DiskUsageViewState } from '../features/disk-usage/disk-usage-view';
import type {
  FileEditorController,
  FileEditorState,
} from '../features/editor/file-editor-controller';
import type { EntryFormatSettings } from '../features/entry-formatting/entry-formatting';
import type { GitRepositoryLoader } from '../features/git/git-repository-loader';
import type { ImagePaneEntry } from '../features/image-generation/image-pane-state';
import type { ImageMapController } from '../features/image-map/image-map-controller';
import type { LinkDoctorController } from '../features/link-doctor/link-doctor-controller';
import type { MusicDuplicatesController } from '../features/music-duplicates/music-duplicates-controller';
import type { NavigationController, PaneDirectoryView } from '../features/navigation/navigation';
import type { SyncedBrowsingController } from '../features/navigation/synced-browsing';
import type { NotesController } from '../features/notes/notes-controller';
import type { NotesViewController } from '../features/notes/notes-view-controller';
import type {
  OperationConfirmationDecision,
  OperationsController,
} from '../features/operations/operations-controller';
import type { PaneRenameRequest } from '../features/panes/pane';
import type { TabController } from '../features/panes/tab-controller';
import type { PhotoAnnotationController } from '../features/photos/photo-annotation-controller';
import type { PhotoClusterController } from '../features/photos/photo-cluster-controller';
import type { PhotoRecordLoader } from '../features/photos/photo-record-loader';
import type { PhotoWriteBackController } from '../features/photos/photo-write-back-controller';
import type { PlayerController } from '../features/player/player-controller';
import { createInitialPlayerState } from '../features/player/player-state';
import type { PluginPaneState } from '../features/plugins/plugin-panel-host';
import type {
  FileViewerController,
  FileViewerState,
} from '../features/preview/file-viewer-controller';
import type { AdvancedFilterCriteria } from '../features/quick-filter/advanced-filter';
import { AdvancedFilterStore } from '../features/quick-filter/advanced-filter-store';
import type { FindFilesController } from '../features/search/find-files-controller';
import type { FindFilesSearchParams } from '../features/search/find-files-dialog';
import type { SearchPresentation } from '../features/search/search-presentation';
import type { SelectionAction, SelectionState } from '../features/selection/selection';
import type { SettingsController } from '../features/settings/settings-controller';
import type { SnapshotController } from '../features/snapshots/snapshot-controller';
import type { SyncProfileController } from '../features/sync-profiles/sync-profile-controller';
import type { ToolsController } from '../features/tools/tools-controller';
import type { WorkspaceController } from '../features/workspace/workspace-controller';
import type { WorkspacePaneContent } from '../features/workspace/workspace-layout';
import type { FunctionKeyModifiers } from '../keybindings/dispatcher';
import type {
  BackendEvent,
  EntrySummary,
  Location,
  NativeMenuSpec,
  OperationId,
  PaneId,
  PluginDescriptor,
  RagScope,
  ScanDiskUsageResult,
  SearchExecutionMode,
  SearchQuery,
  TabId,
  WorkspaceId,
} from '../models';
import { type AppState, applyAppPatches, createInitialAppState, panelPatch } from '../state';
import { dedupeWindowTitleSink } from '../utilities/window-title-sink';
import { loadDismissedOperationIds } from './shell-helpers';

/** A `Scan Disk Usage` tab session: the scan it owns, its progress and its expansion context. */
export interface DiskUsageTabEntry {
  key: string;
  paneId: PaneId;
  readonly tabId: TabId;
  readonly location: Location;
  abort: AbortController;
  scanId: string;
  progressComplete: boolean;
  expansionLocation: Location | undefined;
  expansionBaseResult: ScanDiskUsageResult | undefined;
  state: DiskUsageViewState;
}

/** A Knowledge Search session tab (task 0205). */
export interface KnowledgeSearchTabEntry {
  key: string;
  paneId: PaneId;
  readonly tabId: TabId;
  readonly workspaceId: WorkspaceId;
  readonly currentFolder: Location | undefined;
  readonly semanticSourceIds: readonly string[];
  readonly initialSubject: string | undefined;
}

/** A Tools tab: its state lives in the controller and goes when the tab closes. */
export interface ToolsTabEntry {
  key: string;
  paneId: PaneId;
  readonly tabId: TabId;
  readonly controller: ToolsController;
}

/** A Notes tab (task 0571). */
export interface NotesTabEntry {
  key: string;
  paneId: PaneId;
  readonly tabId: TabId;
  readonly controller: NotesViewController;
}

/** A Themes tab over the library (and, when shown, one folder). */
export interface ThemesTabEntry {
  key: string;
  paneId: PaneId;
  readonly tabId: TabId;
  readonly scopes: readonly RagScope[];
}

/** The pane content factory the workspace layout renders each pane with. */
export type ShellPaneContentFactory = (
  client: FileManagerClient,
  entryFormatSettings: EntryFormatSettings,
  paneId: PaneId,
) => import('../features/workspace/workspace-layout').WorkspacePaneContent;

/** Every piece of mutable state one `AppShell` instance owns, created once per instance. */
export function createShellState(client: FileManagerClient) {
  return {
    /** The transport-neutral client this shell instance talks to. */
    client,
    /* STATE */
    settingsUpdateQueue: Promise.resolve(),
    settingsDisclosureElement: undefined as unknown as HTMLDetailsElement | undefined,
    /** Whether the compact toolbar's overflow menu is open. */
    /** The user's saved toolbar layout; `undefined` while the shipped default applies. */
    /** Inline action count while the custom toolbar fits; `undefined` shows every action. */
    /** Display names of the enrolled folders and files, by root id, for the activity list. */
    semanticRootNames: new Map<string, string>(),
    semanticJobs: new Map<
      string,
      Extract<BackendEvent['payload'], { type: 'semantic.ingestionProgress' }>
    >(),
    /** The running build's version as reported by the host; `package.json` is only a fallback. */
    workspaceDisclosureElement: undefined as unknown as HTMLDetailsElement | undefined,
    /** Native home-directory path, for expanding a leading `~` typed into an address bar. */
    plugins: [] as readonly PluginDescriptor[],
    /** Themes cluster embeddings, so full-text alone cannot serve them. */
    knowledgeAnswerRevision: 0,
    functionKeyModifiers: {} as FunctionKeyModifiers,
    /** Last non-empty Quick Filter query per tab key, for the Ctrl+Shift+S "reactivate" shortcut. */
    lastQuickFilterQueryByTabKey: new Map<string, string>(),
    /** Serialized form of the last spec pushed to the native menu bar - `syncNativeMenu` diffs
     * against this so an unchanged spec never re-triggers `set_native_menu` (the menu bar is
     * desktop-only chrome, not app state, so a cheap `JSON.stringify` comparison is an acceptable
     * fallback given there is no existing deep-equal utility in this codebase to reuse). */
    lastSentNativeMenuSpecJson: undefined as unknown as string | undefined,
    windowsNativeMenuSpec: { menus: [] } as NativeMenuSpec,
    /** Set once `subscribe_native_menu_actions` has actually resolved. `syncNativeMenu` must not
     * push a spec before this: `set_native_menu` binds whatever channel is *currently* subscribed
     * as the click callback, and installs are memoized by spec content - if the very first push
     * raced ahead of the subscribe call, the backend would bind a no-op callback (nothing
     * subscribed yet) and then never rebuild the menu again to pick up the real one, since nothing
     * about the spec's content changes once subscribed. Every menu click would silently no-op. */
    nativeMenuChannelReady: false,
    /** Pushes the full native menu bar spec to the backend whenever it might have changed. Called
     * from the view rather than threaded through every individual mutation site (registered
     * actions/settings/favourites/workspace tabs are each reassigned from several different
     * closures across this file) - safe and cheap because of the diff above, and it can never miss
     * a state change that affects the menu. */
    /** Re-derives the native window title (the Dock menu entry) from the workspace each render;
     * the sink only fires when the formatted title changes. */
    windowTitleSink: dedupeWindowTitleSink(() => undefined),
    flushPendingLayoutUpdate: undefined as unknown as (() => void) | undefined,
    dialogs: createDialogUIController(),
    findFilesTargetPaneBySearchId: new Map<string, PaneId>(),
    findFilesGeneration: 0,
    findFilesRootsByLocationUri: new Map<string, Location>(),
    /** Friendly kind and term for each search location's tab and breadcrumb labels. */
    findFilesPresentationsByLocationUri: new Map<string, SearchPresentation>(),
    /** Full params are retained separately so F3 can initialize content highlighting. */
    findFilesParamsByLocationUri: new Map<string, FindFilesSearchParams>(),
    findFilesQueriesByLocationUri: new Map<string, SearchQuery>(),
    findFilesExecutionModesBySearchId: new Map<string, SearchExecutionMode>(),
    findFilesSkippedBySearchId: new Map<string, number>(),
    pendingFindFilesStarts: 0,
    deferredSearchResultBatches: new Map<string, BackendEvent[]>(),
    /** Live directory-comparison overlay state (task 0075). Marks differing entries selected in
     * both panes once a comparison completes, Total-Commander-style, rather than surfacing a
     * separate review dialog. */
    /** Live checksum-job and duplicate-scan state (spec §18, task 0077). */
    /** Whether the checksum results modal is showing; a running job continues when it is closed. */
    /** Whether the duplicate-review modal is showing; a running scan continues when it is closed. */
    checksumAutoOpen: readChecksumAutoOpen(),
    /** Registered by `WorkspaceLayoutView` (task 0089): moves DOM focus into a pane so keyboard
     * cursor navigation works immediately, e.g. right after a filename search closes its dialog. */
    focusPane: undefined as unknown as ((paneId: PaneId) => void) | undefined,
    focusTerminal: undefined as unknown as (() => boolean) | undefined,
    /** Types text at the active terminal's prompt; `undefined` when no terminal is mounted (task 0333). */
    insertIntoTerminal: undefined as ((text: string, host: string) => boolean) | undefined,
    /** Saves the active terminal tab's session as a note (task 0337); set by the drawer. */
    saveTerminalNote: undefined as (() => boolean) | undefined,
    /** Registered by `DirectoryTree` (task 0139): moves DOM focus into the tree sidebar. */
    focusDirectoryTree: undefined as unknown as (() => boolean) | undefined,
    /** Composite `paneId:tabId` keys of tabs with an open terminal drawer; a terminal stays bound
     * to the tab that opened it, not the folder it happened to be showing at the time. */
    openTerminalTabKeys: new Set<string>(),
    basketTabIds: new Set<TabId>(),
    basketRefreshTimer: undefined as unknown as ReturnType<typeof setTimeout> | undefined,
    disposeTerminalTab: undefined as unknown as ((tabKey: string) => void) | undefined,
    /** Directory-tree sidebar (task 0139): open/closed, lazily-fetched expansion/children cache,
     * the provider root it is currently rooted at, and the active-pane location it was last
     * synced to (so `syncDirectoryTreeToActiveLocation` only does work when that location
     * actually changes, regardless of which action changed it - navigate, breadcrumb, favourite,
     * history, tab switch, or pane switch). */
    treeLoadGeneration: 0,
    nativeIconLoader: undefined as unknown as NativeIconLoader | undefined,
    nativeIconLoaderSource: undefined as unknown as NativeIconLoader | undefined,
    thumbnailLoader: undefined as unknown as ThumbnailLoader | undefined,
    imageSummaryLoader: undefined as unknown as ImageSummaryLoader | undefined,
    photoRecordLoader: undefined as unknown as PhotoRecordLoader | undefined,
    finderTagsLoader: undefined as unknown as FinderTagsLoader | undefined,
    /** Procyon colour tags of the rows being drawn (task 0330). */
    fileTagsLoader: undefined as unknown as FileTagsLoader | undefined,
    /** Every tag colour with its count and name, for the sidebar (task 0330). */
    /** Git state of the panes' folders, loaded lazily for the status bar (task 0331). */
    gitRepositoryLoader: undefined as unknown as GitRepositoryLoader | undefined,
    /** Runtime capabilities discovered once at bootstrap (task 0145), used to capability-gate
     * affordances like the Properties dialog's Tags/Comment sections. */
    commandPaletteRecency: new CommandRecency(),
    /**
     * Every per-tab runtime cache below is keyed by a composite `${paneId}:${tabId}`
     * string (see {@link tabKey}) rather than by `PaneId` alone, so switching tabs
     * never bleeds one tab's directory/selection/sort/filter state into another's
     * (spec §37).
     */
    directories: new Map<string, PaneDirectoryView>(),
    selections: new Map<string, SelectionState>(),
    /** Each pane's selection dispatcher, so the command palette can apply selection actions. */
    selectionDispatchers: new Map<PaneId, (action: SelectionAction) => void>(),
    pendingCursorRestorations: new Map<
      string,
      {
        providerId: string;
        uri: string;
        kind: EntrySummary['kind'];
        fallbackCursorId: SelectionState['cursorEntryId'];
        wasSelected: boolean;
        wasAnchor: boolean;
        expiresAt: number;
      }
    >(),
    /** The most recently started recursive folder-size walk (task 0071, Ctrl+.) - starting a new
     * one aborts whatever the previous one was still doing, since only one result is ever shown. */
    folderSizeCalculation: undefined as unknown as AbortController | undefined,
    /** Lister sessions are owned by tabs, so switching tabs never closes or obscures them. */
    viewerByTab: new Map<
      string,
      {
        readonly paneId: PaneId;
        readonly tabId: TabId;
        readonly controller: FileViewerController;
        readonly knowledgeSourceId?: string;
        /** The tab the pane showed before this viewer tab opened; closing the viewer returns to it. */
        readonly restoreTabId?: TabId;
        /** Opened as the gallery lightbox (Shift+F3) rather than the plain viewer (F3). */
        readonly lightbox?: boolean;
        state: FileViewerState;
      }
    >(),
    diskUsageByTab: new Map<string, DiskUsageTabEntry>(),
    knowledgeSearchByTab: new Map<string, KnowledgeSearchTabEntry>(),
    themesByTab: new Map<string, ThemesTabEntry>(),
    themesOpening: false,
    toolsByTab: new Map<string, ToolsTabEntry>(),
    notesByTab: new Map<string, NotesTabEntry>(),
    assistantByTab: new Map<string, AssistantTabEntry>(),
    assistantOpening: false,
    chatByTab: new Map<string, ChatTabEntry>(),
    chatOpening: false,
    imageByTab: new Map<string, ImagePaneEntry>(),
    imageOpening: false,
    /** Whether an image model is assigned; without one the pane can only say so (0325). */
    /** Whether that answer has been read from the backend yet. */
    knowledgeSearchOpening: false,
    /** Open file editors, one per editor tab (keyed by `tabKey`). */
    editorByTab: new Map<
      string,
      {
        readonly paneId: PaneId;
        readonly tabId: TabId;
        readonly controller: FileEditorController;
        state: FileEditorState;
      }
    >(),
    pluginByPane: new Map<PaneId, PluginPaneState>(),
    openingPluginPanes: new Set<PaneId>(),
    nextPluginPanelId: 0,
    sortedEntries: new Map<
      string,
      {
        readonly input: readonly EntrySummary[];
        readonly key: string;
        readonly entries: readonly EntrySummary[];
      }
    >(),
    sortRequests: new Map<string, object>(),
    /* Tokens guarding the async "moveCursorTo last" flow (pane-content-builder's onSelectionAction):*/
    /* loading every page before landing the cursor takes real time, and if the user issues another*/
    /* selection action (e.g. presses Up) before it resolves, the stale resolution must not clobber*/
    /* whatever the newer action already set. Cleared/replaced by pane-content-builder itself.*/
    cursorLoadTokens: new Map<string, object>(),
    /** Whether the inline quick-filter box is shown for a pane, independent of a persisted query. */
    quickFilterOpen: new Map<string, boolean>(),
    /** Per-tab recursive quick-filter scope (task 0310): whether "this folder + subfolders" is on,
     * the in-flight walk's AbortController, its latest collected results, and the base entries the
     * walk started from. Keyed by tab key (`paneId:tabId`). */
    quickFilterRecursive: new Map<
      string,
      {
        recursive: boolean;
        controller: AbortController | undefined;
        results: readonly EntrySummary[] | undefined;
        base: readonly EntrySummary[];
      }
    >(),
    /** Structured (advanced) filter criteria and panel state per tab (task 0169). */
    advancedFilters: new AdvancedFilterStore(),
    filteredEntries: new Map<
      string,
      {
        readonly input: readonly EntrySummary[];
        readonly query: string;
        readonly criteria: AdvancedFilterCriteria;
        readonly entries: readonly EntrySummary[];
      }
    >(),
    /** Pending confirmation for closing a pane's only remaining tab (spec §37). */
    nativeDragSourceInternal: false,
    workspaceRequest: undefined as unknown as AbortController | undefined,
    unsubscribeEvents: undefined as unknown as (() => void) | undefined,
    unsubscribeNativeFileDrops: undefined as unknown as (() => void) | undefined,
    unsubscribeConnection: undefined as unknown as (() => void) | undefined,
    unsubscribeResynchronise: undefined as unknown as (() => void) | undefined,
    unsubscribeLaunches: undefined as unknown as (() => void) | undefined,
    /** Names a launch wants the cursor on, by tab key, until that tab is listed. */
    pendingLaunchReveals: new Map<string, string>(),
    /** The state tree; a placeholder until `oninit` re-keys it to the host's runtime. */
    appState: applyAppPatches(
      createInitialAppState('http'),
      panelPatch('dismissedOperationIds', loadDismissedOperationIds()),
    ) as AppState | undefined,
    playerController: undefined as unknown as PlayerController | undefined,
    imageMapController: undefined as unknown as ImageMapController | undefined,
    /** The pane whose folder feeds the open map panel; used to reveal and highlight entries. */
    imageMapPaneId: undefined as unknown as PaneId | undefined,
    /** The tab that hosts the map: a transient tab in the pane opposite the folder being mapped. */
    imageMapTab: undefined as unknown as { paneId: PaneId; tabId: TabId } | undefined,
    musicDuplicatesController: undefined as unknown as MusicDuplicatesController | undefined,
    linkDoctorController: undefined as unknown as LinkDoctorController | undefined,
    photoAnnotationController: undefined as unknown as PhotoAnnotationController | undefined,
    photoClusterController: undefined as unknown as PhotoClusterController | undefined,
    photoWriteBackController: undefined as unknown as PhotoWriteBackController | undefined,
    snapshotController: undefined as unknown as SnapshotController | undefined,
    /** Notes setup and review (task 0337). */
    notesController: undefined as unknown as NotesController | undefined,
    emptyPlayerState: createInitialPlayerState(),
    pendingOperationEvents: [] as BackendEvent[],
    operationFrame: undefined as unknown as number | undefined,
    autoDismissTimers: new Map<OperationId, ReturnType<typeof setTimeout>>(),
    removed: false,
    systemThemeQuery: (typeof window.matchMedia === 'function'
      ? window.matchMedia('(prefers-color-scheme: dark)')
      : undefined) as MediaQueryList | undefined,
    lastFocusRevalidation: Number.NEGATIVE_INFINITY,
    navigation: undefined as unknown as NavigationController,
    syncedBrowsing: undefined as unknown as SyncedBrowsingController | undefined,
    settledRefreshTimers: new Map<PaneId, ReturnType<typeof setTimeout>>(),
    osFileClipboard: createOsFileClipboard(() => client),
    rawOpsController: undefined as unknown as OperationsController,
    opsController: undefined as unknown as OperationsController,
    /** Settles the pending operation confirmation; the request itself is in the tree. */
    settleOperationConfirmation: undefined as
      | ((decision: OperationConfirmationDecision) => void)
      | undefined,
    /** Settles the pending permanent-delete confirmation; the sources are in the tree. */
    settlePermanentDelete: undefined as ((confirmed: boolean) => void) | undefined,
    workspaceController: undefined as unknown as WorkspaceController,
    tabController: undefined as unknown as TabController,
    settingsController: undefined as unknown as SettingsController,
    findFilesController: undefined as unknown as FindFilesController,
    comparisonController: undefined as unknown as ComparisonController,
    syncProfileController: undefined as unknown as SyncProfileController,
    syncScheduleTimer: undefined as unknown as ReturnType<typeof setInterval> | undefined,
    checksumController: undefined as unknown as ChecksumController,
    basketFolderScan: undefined as unknown as AbortController | undefined,
    actionCommandController: undefined as unknown as ActionCommandController,
    renameRequests: new Map<PaneId, PaneRenameRequest>(),
    locationEditRequests: new Map<PaneId, number>(),
    paneContentBuilder: undefined as unknown as (
      client: FileManagerClient,
      entryFormatSettings: EntryFormatSettings,
      paneId: PaneId,
    ) => WorkspacePaneContent,
  };
}

/** The shell's state shape, inferred from {@link createShellState}. */
export type ShellState = ReturnType<typeof createShellState>;
