import m from 'mithril';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import { t } from '../../i18n';
import type { KeybindingRuntime } from '../../keybindings/dispatcher';
import type {
  ActionDescriptor,
  ActionInvocationContext,
  AgentPermissionMode,
  ClipboardState,
  Connection,
  EntryId,
  EntrySummary,
  FileApprovalDecision,
  ImagePrompt,
  KnowledgeEvidence,
  Location,
  NetworkConnectionPrefill,
  NetworkHosts,
  Operation,
  PaneId,
  PhotoCulling,
  PluginDescriptor,
  RagScope,
  SavedSearch,
  SearchQuery,
  Settings,
  SortDescriptor,
  SystemLocation,
  TabId,
  TabProjection,
  ThemePassage,
  ThinkingEffort,
  Volume,
  WorkspaceProjection,
} from '../../models';
import type { TagSummary } from '../../models/file-tags';
import {
  DEFAULT_AGENT_PERMISSIONS,
  type FilterPreset,
  type LightboxSettings,
} from '../../models/settings';
import {
  type AppState,
  applyAppPatches,
  deleteQuickFilterDraftPatch,
  setQuickFilterDraftPatch,
} from '../../state';
import { toast } from '../../utilities/toast';
import { AssistantTab } from '../assistant/assistant-tab';
import type { AssistantTabEntry } from '../assistant/assistant-tab-state';
import { type ChatFolderSelection, ChatTab } from '../chat/chat-tab';
import type { ChatAttachment, ChatTabEntry } from '../chat/chat-tab-state';
import { isCutLocation } from '../clipboard/clipboard';
import { loadConnections } from '../connections/connections-model';
import { cullingBadges } from '../culling/culling-badges';
import type { PaneCulling } from '../culling/pane-culling';
import { SAMPLE_FILE_AGE_COLUMN } from '../directory-table/directory-table';
import type { FileTagsLoader } from '../directory-table/file-tags-loader';
import type { FinderTagsLoader } from '../directory-table/finder-tags-loader';
import type { ImageSummaryLoader } from '../directory-table/image-summary-loader';
import type { NativeIconLoader } from '../directory-table/native-icon-loader';
import { DEFAULT_PHOTOS_VIEW, type PhotosViewState } from '../directory-table/photos-layout';
import { gridPictureInfo } from '../directory-table/picture-info';
import type { ThumbnailLoader } from '../directory-table/thumbnail-loader';
import { DiskUsageView, type DiskUsageViewState } from '../disk-usage/disk-usage-view';
import { dropTargetWritable, operationForDrop, resolveDropTarget } from '../drag-drop/drag-drop';
import type { LocationDrop } from '../drag-drop/location-drop';
import type { EditorPreferences } from '../editor/editor-extensions';
import { FileEditor } from '../editor/file-editor';
import type { FileEditorController, FileEditorState } from '../editor/file-editor-controller';
import type { EditorLinkHandlers } from '../editor/link-actions';
import { isVaultRoot } from '../encrypted-folders/vault-names';
import type { EntryFormatSettings } from '../entry-formatting/entry-formatting';
import { isRestorableFavouriteLocation, reorderFavourites } from '../favourites/favourites';
import { isConvertibleGeoFile } from '../geo/convert-geo-actions';
import type { GitSyncDirection } from '../git/git-branch-control';
import type { GitRepositoryLoader } from '../git/git-repository-loader';
import { ImagePane } from '../image-generation/image-pane';
import type { ImagePaneEntry } from '../image-generation/image-pane-state';
import { archiveRootForEntry } from '../navigation/archive-location';
import {
  type NavigationController,
  type PaneDirectoryView,
  parentLocation,
} from '../navigation/navigation';
import { noteViewExtras } from '../notes/note-view-extras';
import type { NotesController } from '../notes/notes-controller';
import type { ActiveSourceState } from '../operations/operation-state';
import type { OperationsController } from '../operations/operations-controller';
import type { PaneRenameRequest } from '../panes/pane';
import { isParentEntry, withParentEntry } from '../panes/parent-entry';
import type { PhotoRecordLoader } from '../photos/photo-record-loader';
import type { PlaylistViewAttrs } from '../playlist/playlist-view';
import { PluginPanelHost, type PluginPaneState } from '../plugins/plugin-panel-host';
import { FileViewer } from '../preview/file-viewer';
import { fileViewerAttrs } from '../preview/file-viewer-attrs';
import type { FileViewerController, FileViewerState } from '../preview/file-viewer-controller';
import { type GalleryPosition, galleryWindow } from '../preview/gallery';
import type { LabellingJobs } from '../semantic/labelling-jobs';
import type { BrowserTransferController } from '../transfer/browser-transfer-controller';
import { createPaneDropTargets } from './pane-drop-targets';

/** Thumbnails shown either side of the current lightbox item. */
const STRIP_RADIUS = 8;

import { NotesView } from '../notes/notes-view';
import type { NotesViewController } from '../notes/notes-view-controller';
import {
  type AdvancedFilterCriteria,
  advancedFilterNotices,
} from '../quick-filter/advanced-filter';
import type { AdvancedFilterStore } from '../quick-filter/advanced-filter-store';
import type { QuickFilterMatchMode } from '../quick-filter/quick-filter';
import { hiddenSelectedEntryCount } from '../quick-filter/quick-filter';
import { saveSearch } from '../search/saved-searches';
import type { SelectionPlatform } from '../selection/keybindings';
import {
  emptySelection,
  reduceSelection,
  type SelectionAction,
  type SelectionState,
} from '../selection/selection';
import { KnowledgeSearchPane } from '../semantic/knowledge-search-dialog';
import { type ThemesPhotosAttrs, ThemesView } from '../semantic/themes-view';
import { type SortModel, sortEntriesResponsive } from '../sorting/sorting';
import type { ToolsController } from '../tools/tools-controller';
import { ToolsView } from '../tools/tools-view';
import { dispatchWorkspaceCommand } from './dispatch-workspace-command';
import type { WorkspaceController } from './workspace-controller';
import { pathFromUri, type WorkspacePaneContent } from './workspace-layout';

type InitialSearch = {
  readonly query: string;
  readonly regex: boolean;
  readonly caseSensitive: boolean;
  readonly wholeWord: boolean;
};

/** A corpus themes tab: the scopes it may analyse (task 0284). */
export interface ThemesTabState {
  readonly tabId: TabId;
  readonly scopes: readonly RagScope[];
}

export interface KnowledgeSearchTabState {
  readonly tabId: TabId;
  readonly workspaceId: string;
  readonly currentFolder: Location | undefined;
  readonly semanticSourceIds: readonly string[];
  readonly initialSubject: string | undefined;
}

/** The folder themes were opened from, where an export is saved. */
function exportFolderOf(scopes: readonly RagScope[]): Location | undefined {
  return scopes.find((scope) => scope.kind === 'currentFolder')?.folder ?? undefined;
}

/** The editor's settings, once loaded; the editor has its own defaults until then. */
function editorPreferences(settings: Settings | undefined): { preferences?: EditorPreferences } {
  return settings === undefined
    ? {}
    : {
        preferences: {
          autoCloseBrackets: settings.editorAutoCloseBrackets,
          showWhitespace: settings.editorShowWhitespace,
          autocomplete: settings.editorAutocomplete,
        },
      };
}

/** Shown before settings finish loading, mirroring the backend's own default (`core.gitStatus`
 * stays opt-in even then). */
const DEFAULT_VISIBLE_COLUMN_IDS: readonly string[] = [
  'core.name',
  'core.extension',
  'core.size',
  'core.modified',
];

/** The live values the pane content builder reads; read through `state()` at the moment of use. */
export interface PaneContentState {
  /** File-assistant chat tabs (task 0321). */
  readonly assistantByTab: Map<string, AssistantTabEntry>;
  /** Chat tabs (task 0324). */
  readonly chatByTab: Map<string, ChatTabEntry>;
  /** Image generation tabs (task 0325). */
  readonly imageByTab: Map<string, ImagePaneEntry>;
  /** The home directory, so a folder can be shown as `~/…`. */
  readonly homeDirectory: string | undefined;
  // Scalar state getters
  readonly workspace: WorkspaceProjection | undefined;
  readonly currentSettings: Settings | undefined;
  readonly systemLocations: readonly SystemLocation[];
  readonly systemLocationsError: string | undefined;
  readonly networkHosts?: NetworkHosts | undefined;
  readonly volumes: readonly Volume[];
  readonly volumesError: string | undefined;
  readonly connections: readonly Connection[];
  readonly unavailableLocations: ReadonlySet<string>;
  readonly nativeIconLoader: NativeIconLoader | undefined;
  readonly thumbnailLoader: ThumbnailLoader | undefined;
  readonly imageSummaryLoader: ImageSummaryLoader | undefined;
  readonly photoRecordLoader: PhotoRecordLoader | undefined;
  readonly finderTagsLoader: FinderTagsLoader | undefined;
  readonly fileTagsLoader: FileTagsLoader | undefined;
  /** Lazily resolves the git state of a pane's folder (task 0331). */
  readonly gitRepositoryLoader: GitRepositoryLoader | undefined;
  readonly plugins: readonly PluginDescriptor[];
  readonly platform: SelectionPlatform;
  readonly keybindingRuntime: KeybindingRuntime;
  readonly registeredActions: readonly ActionDescriptor[];
  readonly draggedLocations: readonly Location[];
  readonly nativeDragOutSupported: boolean;
  readonly nativeDropInProgress: boolean;
  readonly appState: AppState | undefined;
  readonly operations: readonly Operation[];
  readonly contextMenu:
    | { readonly paneId: PaneId; readonly entries: readonly EntrySummary[] }
    | undefined;
  // Map state (mutable reference — callers may .get()/.set()/.delete() directly)
  readonly directories: Map<string, PaneDirectoryView>;
  readonly selections: Map<string, SelectionState>;
  /** Each pane's current selection dispatcher, refreshed whenever the pane's content is built. */
  readonly selectionDispatchers: Map<PaneId, (action: SelectionAction) => void>;
  readonly sortedEntries: Map<
    string,
    {
      readonly input: readonly EntrySummary[];
      readonly key: string;
      readonly entries: readonly EntrySummary[];
    }
  >;
  readonly sortRequests: Map<string, object>;
  /** Tokens guarding the async "moveCursorTo last" and typeahead-no-match background-load flows
   * — see onSelectionAction below. */
  readonly cursorLoadTokens: Map<string, object>;
  readonly viewerByTab: Map<
    string,
    {
      readonly paneId: PaneId;
      readonly tabId: TabId;
      readonly controller: FileViewerController;
      state: FileViewerState;
    }
  >;
  /** Open editors, keyed by the `tabKey` of the editor tab that holds them. */
  readonly editorByTab: Map<
    string,
    {
      readonly paneId: PaneId;
      readonly tabId: TabId;
      readonly controller: FileEditorController;
      state: FileEditorState;
    }
  >;
  readonly pluginByPane: Map<PaneId, PluginPaneState>;
  readonly diskUsageByTab: Map<string, { state: DiskUsageViewState; scanId?: string | undefined }>;
  readonly knowledgeSearchByTab: Map<string, KnowledgeSearchTabState>;
  readonly themesByTab: Map<string, ThemesTabState>;
  readonly toolsByTab: Map<string, { readonly controller: ToolsController }>;
  readonly notesByTab: Map<string, { readonly controller: NotesViewController }>;
  readonly knowledgeAnswerRevision: number;
  // Controller accessors
  readonly navigation: NavigationController;
  readonly workspaceController: WorkspaceController;
  readonly opsController: OperationsController;
  /** Procyon colour tags with counts, for the sidebar (task 0330). */
  readonly fileTagSummary: readonly TagSummary[];
}

export interface PaneContentContext {
  readonly labellingJobs: LabellingJobs;
  /** The drop rules shared with the directory tree. */
  readonly locationDrop: LocationDrop;
  /** False for a location known to be read-only; breadcrumbs and favourites ask this. */
  readonly dropWritable: (location: Location) => boolean;
  readonly selectTab: (paneId: PaneId, tabId: TabId) => void;
  state(): PaneContentState;
  /** Browser-host uploads: present only when the runtime is the browser server (task 0527). */
  browserTransfer?: BrowserTransferController | undefined;
  /** Saves a change to the lightbox preferences, which apply to every folder. */
  updateLightboxSettings(update: (lightbox: LightboxSettings) => LightboxSettings): void;

  switchGitBranch(paneId: PaneId, location: Location, branch: string): Promise<void>;
  syncGit(paneId: PaneId, location: Location, direction: GitSyncDirection): Promise<void>;
  /** Revision bumped when the context menu or palette asks this pane to start renaming. */
  getRenameRequest?(paneId: PaneId): PaneRenameRequest | undefined;
  /** Revision bumped when Cmd/Ctrl+L or the palette asks this pane to edit its path. */
  getLocationEditRequest?(paneId: PaneId): number | undefined;
  clipboard(): ClipboardState;

  onSelectionAction(key: string): void;
  /** The "Show photos on map" panel when it is open in `paneId`. */
  getImageMapPane?(paneId: PaneId): { tabId: TabId; content: m.Children } | undefined;
  openAssistant?(paneId: PaneId): void;
  assistantActions?: {
    send(key: string, draft: string): void;
    stop(key: string): void;
    insert(key: string, index: number): void;
    setProfile(key: string, profileId: string): void;
  };
  chatFolderAvailable?(key: string): boolean;
  chatFollowedFolder?(key: string): string | undefined;
  /** Opens a new tab in the pane; the chat header offers it beside the new-chat control. */
  openNewTab?(paneId: PaneId): void;
  chatFolderSelection?(key: string): ChatFolderSelection;
  chatActions?: {
    newConversation(key: string): void;
    select(key: string, conversationId: string): void;
    rename(key: string, conversationId: string, title: string): void;
    remove(key: string, conversationId: string): void;
    fork(key: string, keep: number): void;
    rewind(key: string, keep: number): void;
    setThinking(key: string, effort: ThinkingEffort | undefined): void;
    setPermissionMode(key: string, mode: AgentPermissionMode | undefined): void;
    send(key: string, draft: string, skill?: string): void;
    takeBackQueued(key: string): void;
    loadMenu(key: string): void;
    stop(key: string): void;
    retry(key: string): void;
    /** Answers a file change the reply waits for (task 0371). */
    approve(key: string, approvalId: string, decision: FileApprovalDecision): void;
    /** Writes the model's file changes without asking, or asks again (task 0371). */
    toggleAutoApprove(key: string): void;
    /** Returns the listing or selection as text for the draft; the chat inserts it at the caret. */
    attachFolder(key: string): ChatAttachment | undefined;
    attachSelection(key: string): ChatAttachment | undefined;
    attachFileContents(key: string): void;
    detach(key: string, attachmentId: string): void;
    prepareImagePaste(): void;
    /** Adds pasted image files to the next message when the chat endpoint accepts images. */
    pasteImages(key: string, files: Blob[]): void;
    removeImage(key: string, imageId: string): void;
    /** "Remember this": stores a lesson in the person's own words (task 0410). */
    remember(words: string, tool?: string): Promise<void>;
  };
  imageSaveFolder?(key: string): { location: Location; name: string } | undefined;
  /** Every folder a save may go to, best first. */
  imageSaveFolders?(key: string): { location: Location; name: string }[];
  /** Lower-cased names of the files in a folder the app knows, or `undefined` when it does not. */
  imageFileNamesIn?(folder: Location): ReadonlySet<string> | undefined;
  imageActions?: {
    patch(key: string, changes: Partial<ImagePaneEntry>): void;
    generate(key: string): void;
    stop(key: string): void;
    select(key: string, imageId: string): void;
    save(
      key: string,
      input: {
        imageId: string;
        fileName: string;
        folder: Location;
        overwrite: boolean;
      },
    ): void;
    discard(key: string): void;
    regenerate(key: string): void;
    /** Shows one of the generations the crumb bar holds. */
    selectGeneration(key: string, generationId: string): void;
    /** Clears the prompt for a fresh idea. */
    newPrompt(key: string): void;
    /** Puts a remembered prompt, with all its settings, back in the form. */
    applyPrompt(key: string, prompt: ImagePrompt): void;
    /** Forgets a remembered prompt. */
    deletePrompt(promptId: string): void;
    /** Takes the other pane's selected picture as the one this prompt starts from. */
    useSource(key: string): void;
    /** Stops starting from a picture. */
    clearSource(key: string): void;
  };

  // Scalar state setters
  setConnections(conns: readonly Connection[]): void;
  setConnectionsManagerOpen(open: boolean): void;
  /** Opens the connection editor on a new connection pre-filled from a discovered server (task 0541). */
  openConnectionFromDiscovery(prefill: NetworkConnectionPrefill): void;
  /** Opens a discovered SMB host in the operating system's file browser (task 0541). */
  mountNetworkHost(host: string): void;
  setAppState(state: AppState): void;
  setQuickFilterOpen(key: string, open: boolean): void;
  setDraggedLocations(locs: readonly Location[]): void;
  setNativeDragSourceInternal(v: boolean): void;
  setClipboardMessage(msg: string | undefined): void;
  setMultiRenameOpen(open: boolean): void;
  setMultiRenameEntries(entries: readonly EntrySummary[]): void;
  setMultiRenameLocation(location: Location | undefined): void;
  setMultiRenameExistingNames(names: ReadonlySet<string>): void;

  // Helper functions
  tabKey(paneId: PaneId, tabId: TabId): string;
  effectiveSort(sort: readonly SortDescriptor[]): readonly SortDescriptor[];
  frontendSort(sort: readonly SortDescriptor[]): SortModel;
  sortLabel(sort: readonly SortDescriptor[]): string;
  entriesSortedFor(
    key: string,
    entries: readonly EntrySummary[],
    sort: readonly SortDescriptor[],
    foldersFirst: boolean,
    groupByParentPath?: boolean,
    groupByExtension?: boolean,
  ): readonly EntrySummary[];
  entriesFilteredFor(
    key: string,
    entries: readonly EntrySummary[],
    query: string,
  ): readonly EntrySummary[];
  quickFilterQueryFor(key: string, tab: TabProjection | undefined): string;
  /** Per-tab structured-filter state (task 0169). */
  readonly advancedFilters: AdvancedFilterStore;
  quickFilterOpenFor(key: string, tab: TabProjection | undefined): boolean;
  /** Task 0310: is the recursive "this folder + subfolders" quick-filter scope on for this tab? */
  quickFilterRecursiveFor(key: string): boolean;
  /** Task 0310: flip the recursive quick-filter scope for a tab (and re-search the current query). */
  toggleQuickFilterScope(key: string): void;
  /** Task 0310: (re)run the bounded recursive walk for this tab's query over its loaded entries. */
  runRecursiveQuickFilter(key: string, query: string, baseEntries: readonly EntrySummary[]): void;
  /** Task 0314: the app-wide quick-filter match mode (fuzzy | contains). */
  quickFilterMatchMode(): QuickFilterMatchMode;
  /** Task 0314: flip the app-wide quick-filter match mode. */
  toggleQuickFilterMatchMode(): void;
  /** Task 0333: types an entry's path at the terminal prompt (Cmd+click). */
  insertEntryPath(entry: EntrySummary): void;
  contentSearchInitialQuery(locationUri: string, entry: EntrySummary): InitialSearch | undefined;
  searchQueryForLocationUri(locationUri: string): SearchQuery | undefined;
  searchFavouriteNameForLocationUri(locationUri: string): string | undefined;
  workspaceErrorMessage(error: unknown, fallback: string): string;
  locationForPath(current: Location, path: string): Location;
  activeDirectory(): { paneId: PaneId; location: Location } | undefined;

  openSavedSearch(saved: SavedSearch): void;
  /** Opens the virtual folder of every entry carrying `color`. */
  openTagFolder(tagId: string): void;
  /** Whether `locationUri` is the document hub's result list (grouped by extension, task 0357). */
  isDocumentHub(locationUri: string): boolean;

  // Action functions
  openViewer(
    paneId: PaneId,
    entry: EntrySummary,
    initialSearch?: InitialSearch,
    openMetadata?: boolean,
    initialPage?: number,
  ): void;
  closeViewer(paneId: PaneId): void;
  /** Opens an image or video in the gallery lightbox (task 0450: Space in the Photos view). */
  openLightbox?(paneId: PaneId, entry: EntrySummary): void;
  /** Position of the pane's open media viewer among its folder's media (lightbox, task 0311). */
  getGallery(paneId: PaneId): GalleryPosition | undefined;
  /** Opens the file context menu for the entry the lightbox shows. */
  openViewerContextMenu?(paneId: PaneId, entry: EntrySummary, x: number, y: number): void;
  stepGallery(paneId: PaneId, delta: -1 | 1): boolean;
  /** Jumps the lightbox to a specific item (thumbnail strip). */
  openGalleryEntry(paneId: PaneId, entry: EntrySummary): void;
  isDocumentSummaryAvailable?(): boolean;
  /** Hands playlist rows to the audio queue (task 0262). */
  playQueueItems?: PlaylistViewAttrs['onPlay'];
  /** Opens the geographic file conversion dialog for the viewed entry (task 0281). */
  convertGeo?: (entry: EntrySummary) => void;
  /** Opens the geographic file minify dialog for the viewed entry (task 0282). */
  minifyGeo?: (entry: EntrySummary) => void;
  /** Shows an image of the F3 viewer on the map (task 0276). */
  showEntryOnMap?: (paneId: PaneId, entry: EntrySummary) => void;
  openDocumentSummary?(paneId: PaneId, entry: EntrySummary): void;
  /** Opens search-only knowledge search defaulted to the visible result set (task 0206). */
  openKnowledgeSearch?(): void;
  openKnowledgeAnswerSettings?(): void;
  /** Opens Settings at the LLM (AI) section, where the chat role, its endpoints and consent live. */
  openChatSettings?(): void;
  /** Opens Settings at the LLM (AI) section, where the image role and its consent live. */
  openImageSettings?(): void;
  closeKnowledgeSearch(paneId: PaneId, tabId: TabId): void;
  openThemePassage(passage: ThemePassage): Promise<void>;
  searchThemeSources(sourceIds: readonly string[], subject: string): void;
  openKnowledgeSource(paneId: PaneId, evidence: KnowledgeEvidence): Promise<void>;
  openPhoto(paneId: PaneId, location: Location): void;
  /** Culling for the photos of a grid or Photos tab (task 0518). */
  paneCulling?(paneId: PaneId, tabKey: string): PaneCulling;
  /** The culling values of the photo in the pane's lightbox. */
  viewedCulling?(
    paneId: PaneId,
  ): { culling: PhotoCulling | undefined; partners: readonly EntrySummary[] } | undefined;
  /** Moves photos to the recycle bin through the confirmed delete flow (task 0431). */
  trashPhotos(locations: readonly Location[]): Promise<unknown>;
  /** `locations` chosen in a pane plus the RAW files its RAW+JPEG tiles stand for (task 0518). */
  withPartners?(paneId: PaneId, locations: readonly Location[]): readonly Location[];
  isKnowledgeSourceOpen(evidence: KnowledgeEvidence): boolean;
  closeEditorTab(paneId: PaneId, tabId: TabId): void;
  /** Actions for paths and URLs in the file edited in `paneId` (task 0271). */
  getEditorLinkHandlers(paneId: PaneId, base: Location): EditorLinkHandlers;
  /** Daily-use note actions under a note in the editor or viewer (task 0531). */
  notesController?(): NotesController | undefined;
  updateLocationSettings(
    client: FileManagerClient,
    update: (settings: Settings) => Settings,
  ): Promise<void>;
  invokeActionById(actionId: string, params: unknown, ctx: ActionInvocationContext): void;
  openContextMenu(paneId: PaneId, entries: readonly EntrySummary[], x: number, y: number): void;
  refetchAffectedPanes(paneId?: PaneId): void;
  replaceWorkspace(next: WorkspaceProjection): void;
  openDiskUsageFolder(paneId: PaneId, location: Location, preferredCursorName?: string): void;
  expandDiskUsageFolder(key: string, location: Location): void;
  scanDiskUsageFolder(key: string, location: Location): void;
  retryDiskUsage(key: string): void;
  stopDiskUsage(key: string): void;
}

/** The culling marks of the lightbox's photo, when there is one. */
function viewerNoteFooter(
  context: PaneContentContext,
  client: FileManagerClient,
  entry: EntrySummary,
): { footer?: m.Children } {
  const { footer } = noteViewExtras(
    client,
    context.notesController?.(),
    entry,
    `${entry.modifiedAt ?? ''} ${entry.size ?? ''}`,
  );
  return footer === undefined ? {} : { footer };
}

function lightboxMarks(context: PaneContentContext, paneId: PaneId): { marks?: m.Children } {
  const viewed = context.viewedCulling?.(paneId);
  if (viewed === undefined) return {};
  const marks = cullingBadges(viewed.culling, viewed.partners);
  return marks === undefined ? {} : { marks };
}

export function createPaneContentBuilder(
  context: PaneContentContext,
): (
  client: FileManagerClient,
  entryFormatSettings: EntryFormatSettings,
  paneId: PaneId,
) => WorkspacePaneContent {
  function paneContent(
    client: FileManagerClient,
    entryFormatSettings: EntryFormatSettings,
    paneId: PaneId,
  ): WorkspacePaneContent {
    const workspace = context.state().workspace;
    const pane = workspace?.panesById[paneId];
    const tab = pane?.tabsById[pane.activeTabId];
    const key = tab === undefined ? undefined : context.tabKey(paneId, tab.id);
    const pluginPanel = context.state().pluginByPane.get(paneId);
    const directories = context.state().directories;
    const selections = context.state().selections;
    const dropTargets = createPaneDropTargets({
      paneId,
      tab,
      tabLocation: (tabId) => pane?.tabsById[tabId]?.location,
      tabWritable: (tabId) => directories.get(context.tabKey(paneId, tabId))?.writable === true,
      activeTabId: () => context.state().workspace?.panesById[paneId]?.activeTabId,
      selectTab: (tabId) => context.selectTab(paneId, tabId),
      navigate: (location) => context.state().navigation.navigate(paneId, location),
      pathLocation: (path) =>
        tab === undefined ? undefined : context.locationForPath(tab.location, path),
      draggedLocations: () => context.state().draggedLocations,
      writable: context.dropWritable,
      locationDrop: context.locationDrop,
    });
    const directory: PaneDirectoryView = (key === undefined ? undefined : directories.get(key)) ?? {
      state: { type: 'idle' } as const,
      entries: [],
      hasMore: false,
    };
    const selection = (key === undefined ? undefined : selections.get(key)) ?? emptySelection;
    const sorted =
      tab === undefined || key === undefined
        ? directory.entries
        : context.entriesSortedFor(
            key,
            directory.entries,
            context.effectiveSort(tab.view.sort),
            tab.view.foldersFirst,
            tab.location.uri.startsWith('search://') || directory.location?.providerId === 'basket',
            context.isDocumentHub(tab.location.uri),
          );
    const quickFilterQuery = key === undefined ? '' : context.quickFilterQueryFor(key, tab);
    const filtered =
      key === undefined ? sorted : context.entriesFilteredFor(key, sorted, quickFilterQuery);
    // The basket is a virtual folder: its tab only borrows a real location to exist, so it
    // must not get that folder's synthetic ".." row.
    const isBasket = directory.location?.providerId === 'basket';
    const entries =
      tab === undefined || isBasket
        ? filtered
        : withParentEntry(pathFromUri(tab.location.uri), filtered, isVaultRoot(tab.location.uri));
    const entryIds = entries.map((entry) => entry.id);
    // Shared by the "moveCursorTo last" and typeahead-no-match background flows below: both need
    // the fully-loaded, correctly sorted/filtered/parent-prefixed entry list once `loadAllPages`
    // resolves, not just the loaded-so-far prefix `entries` above was computed from.
    async function resolveFreshLoadedEntries(): Promise<readonly EntrySummary[]> {
      // `entriesSortedFor`'s cache is only refreshed by a redraw, and no redraw happens between
      // the background page fetches in `loadAllPages`. For directories at/over its 10k
      // responsive-sort threshold, reading the cache right now would otherwise return a stale
      // sort of a much smaller (pre-`loadAllPages`) prefix. Force a fresh, correctly-ordered sort
      // of the fully-loaded entries first, and seed the cache with it so this call (and the next
      // redraw) see the real order.
      if (key !== undefined && tab !== undefined) {
        const freshDirectory = context.state().directories.get(key);
        if (freshDirectory !== undefined) {
          const sortDescriptors = context.effectiveSort(tab.view.sort);
          const groupByParentPath =
            tab.location.uri.startsWith('search://') ||
            freshDirectory.location?.providerId === 'basket';
          const cacheKey = JSON.stringify([
            sortDescriptors,
            tab.view.foldersFirst,
            groupByParentPath,
            context.isDocumentHub(tab.location.uri),
          ]);
          // Invalidate any in-flight sort of an earlier (smaller) entries snapshot so it can't
          // overwrite the fresh result seeded below once it resolves.
          context.state().sortRequests.set(key, {});
          const sorted = await sortEntriesResponsive(
            freshDirectory.entries,
            context.frontendSort(sortDescriptors),
            tab.view.foldersFirst,
            { groupByParentPath, groupByExtension: context.isDocumentHub(tab.location.uri) },
          );
          context.state().sortedEntries.set(key, {
            input: freshDirectory.entries,
            key: cacheKey,
            entries: sorted,
          });
          context.state().sortRequests.delete(key);
        }
      }
      const sortedFresh =
        tab === undefined || key === undefined
          ? (context.state().directories.get(key ?? '')?.entries ?? [])
          : context.entriesSortedFor(
              key,
              context.state().directories.get(key)?.entries ?? [],
              context.effectiveSort(tab.view.sort),
              tab.view.foldersFirst,
              tab.location.uri.startsWith('search://') ||
                context.state().directories.get(key)?.location?.providerId === 'basket',
              context.isDocumentHub(tab.location.uri),
            );
      const filteredFresh =
        key === undefined
          ? sortedFresh
          : context.entriesFilteredFor(key, sortedFresh, context.quickFilterQueryFor(key, tab));
      return tab === undefined || isBasket
        ? filteredFresh
        : withParentEntry(
            pathFromUri(tab.location.uri),
            filteredFresh,
            isVaultRoot(tab.location.uri),
          );
    }
    /** Esc / clear: drops the text filter, the structured criteria and closes the box. */
    function closeFilter(): void {
      if (key !== undefined) context.advancedFilters.clear(key);
      if (key !== undefined) {
        context.setQuickFilterOpen(key, false);
        const appState = context.state().appState;
        if (appState !== undefined) {
          context.setAppState(applyAppPatches(appState, deleteQuickFilterDraftPatch(key)));
        }
      }
      const liveWorkspace = context.state().workspace;
      if (liveWorkspace !== undefined && tab !== undefined && tab.view.quickFilter != null) {
        void dispatchWorkspaceCommand(
          client,
          {
            type: 'updateView',
            workspaceId: liveWorkspace.id,
            paneId,
            tabId: tab.id,
            patch: { quickFilter: { type: 'clear' } },
            expectedRevision: liveWorkspace.revision,
          },
          context.replaceWorkspace,
        ).catch(() => undefined);
      }
      m.redraw();
    }
    const renameRequest = context.getRenameRequest?.(paneId);
    const locationEditRequest = context.getLocationEditRequest?.(paneId);
    const cursorIndex =
      selection.cursorEntryId === undefined ? undefined : entryIds.indexOf(selection.cursorEntryId);
    const selectedEntryIds = new Set<EntryId>(selection.selectedEntryIds);
    const menu = context.state().contextMenu;
    const menuEntry = menu?.paneId === paneId ? menu.entries[0] : undefined;
    const contextTargetEntryId =
      menu?.entries.length === 1 && menuEntry !== undefined && !selectedEntryIds.has(menuEntry.id)
        ? menuEntry.id
        : undefined;
    // While filtering, the true directory total can't be projected past what's loaded and
    // matched so far; otherwise use the backend's real count (plus the synthetic ".." row)
    // so the scrollbar is sized correctly from the very first page, not just once fully loaded.
    const totalKnownEntries =
      quickFilterQuery.trim() === ''
        ? (directory.totalKnownEntries ?? directory.entries.length) -
          // Hidden by the advanced filters, RAW+JPEG pairing or the culling filter.
          Math.max(0, sorted.length - filtered.length) +
          (entries.length - filtered.length)
        : entries.length;
    const currentSettings = context.state().currentSettings;
    const systemLocationsError = context.state().systemLocationsError;
    const volumesError = context.state().volumesError;
    const nativeIconLoader = context.state().nativeIconLoader;
    const thumbnailLoader = context.state().thumbnailLoader;
    const imageSummaryLoader = context.state().imageSummaryLoader;
    const pictureInfo =
      imageSummaryLoader === undefined || currentSettings === undefined
        ? undefined
        : gridPictureInfo(
            currentSettings.pictureInfo,
            imageSummaryLoader,
            entryFormatSettings,
            context.state().photoRecordLoader,
          );
    const finderTagsLoader = context.state().finderTagsLoader;
    const fileTagsLoader = context.state().fileTagsLoader;
    const gitLocation = tab?.location;
    const gitRepository =
      gitLocation === undefined
        ? undefined
        : context.state().gitRepositoryLoader?.repository(gitLocation);
    const git =
      gitLocation === undefined || gitRepository === undefined
        ? undefined
        : {
            repository: gitRepository,
            onSwitchBranch: (branch: string) => {
              void context.switchGitBranch(paneId, gitLocation, branch);
            },
            onSync: (direction: GitSyncDirection) => {
              void context.syncGit(paneId, gitLocation, direction);
            },
          };
    const imageMapPane = context.getImageMapPane?.(paneId);
    const imageMapContent = imageMapPane?.tabId === tab?.id ? imageMapPane?.content : undefined;
    const knowledgeSearch =
      key === undefined ? undefined : context.state().knowledgeSearchByTab.get(key);
    const themes = key === undefined ? undefined : context.state().themesByTab.get(key);
    const tools = key === undefined ? undefined : context.state().toolsByTab.get(key);
    const notesView = key === undefined ? undefined : context.state().notesByTab.get(key);
    const assistant = key === undefined ? undefined : context.state().assistantByTab.get(key);
    const chat = key === undefined ? undefined : context.state().chatByTab.get(key);
    const image = key === undefined ? undefined : context.state().imageByTab.get(key);
    const viewerTitles = new Map(
      (pane?.tabOrder ?? []).flatMap((tabId) => {
        const viewerOrEditorKey = context.tabKey(paneId, tabId);
        const title =
          context.state().viewerByTab.get(viewerOrEditorKey)?.state.entry.name ??
          context.state().editorByTab.get(viewerOrEditorKey)?.state.entry.name;
        return title === undefined ? [] : [[tabId, title] as const];
      }),
    );
    for (const tabId of pane?.tabOrder ?? []) {
      if (context.state().diskUsageByTab.has(context.tabKey(paneId, tabId))) {
        viewerTitles.set(tabId, t('diskUsage', 'tabTitle'));
      }
      if (context.state().knowledgeSearchByTab.has(context.tabKey(paneId, tabId))) {
        viewerTitles.set(tabId, t('knowledgeSearch', 'tabTitle'));
      }
      if (context.state().themesByTab.has(context.tabKey(paneId, tabId))) {
        viewerTitles.set(tabId, t('themes', 'tabTitle'));
      }
      if (context.state().toolsByTab.has(context.tabKey(paneId, tabId))) {
        viewerTitles.set(tabId, t('tools', 'tabTitle'));
      }
      if (context.state().notesByTab.has(context.tabKey(paneId, tabId))) {
        viewerTitles.set(tabId, t('notes', 'viewTitle'));
      }
      if (context.state().assistantByTab.has(context.tabKey(paneId, tabId))) {
        viewerTitles.set(tabId, t('assistant', 'title'));
      }
      if (context.state().chatByTab.has(context.tabKey(paneId, tabId))) {
        viewerTitles.set(tabId, t('chat', 'title'));
      }
      if (context.state().imageByTab.has(context.tabKey(paneId, tabId))) {
        viewerTitles.set(tabId, t('image', 'title'));
      }
    }
    if (pluginPanel !== undefined) viewerTitles.set(pluginPanel.tabId, pluginPanel.title);
    if (imageMapPane !== undefined) viewerTitles.set(imageMapPane.tabId, t('imageMap', 'title'));
    const defaultFavouriteLabel =
      tab === undefined ? undefined : context.searchFavouriteNameForLocationUri(tab.location.uri);
    const currentSearchQuery =
      tab?.location.uri.startsWith('search://') === true
        ? context.searchQueryForLocationUri(tab.location.uri)
        : undefined;
    const currentLocationIsSavedSearch =
      currentSearchQuery !== undefined &&
      (currentSettings?.savedSearches.some(
        (saved) => JSON.stringify(saved.query) === JSON.stringify(currentSearchQuery),
      ) ??
        false);
    /** What a drag from this pane carries: both files of a RAW+JPEG tile. */
    const dragged = (entries: readonly EntrySummary[]): readonly Location[] => {
      const locations = entries.map((entry) => entry.location);
      return context.withPartners?.(paneId, locations) ?? locations;
    };
    return {
      ...(pluginPanel === undefined
        ? {}
        : {
            pluginPanel: m(PluginPanelHost, {
              ...pluginPanel,
              active: pluginPanel.tabId === tab?.id,
            }),
            pluginTabId: pluginPanel.tabId,
          }),
      ...directory,
      ...(git === undefined ? {} : { git }),
      viewerTitles,
      ...(tab === undefined ? {} : { location: tab.location }),
      ...(defaultFavouriteLabel === undefined ? {} : { defaultFavouriteLabel }),
      currentLocationIsSavedSearch,
      favouriteLocations:
        currentSettings?.favouriteLocations.filter(isRestorableFavouriteLocation) ?? [],
      recentLocations:
        workspace === undefined || currentSettings === undefined
          ? []
          : (currentSettings.recentLocationsByWorkspace[workspace.id] ?? []),
      savedSearches: currentSettings?.savedSearches ?? [],
      systemLocations: context.state().systemLocations,
      ...(systemLocationsError === undefined ? {} : { systemLocationsError }),
      onRetrySystemLocations: () => context.state().workspaceController.loadSystemLocations(),
      volumes: context.state().volumes,
      ...(volumesError === undefined ? {} : { volumesError }),
      onRetryVolumes: () => context.state().workspaceController.loadVolumes(),
      onEjectVolume: (volume) => context.state().workspaceController.ejectVolume(volume),
      ...(context.state().networkHosts === undefined
        ? {}
        : { networkHosts: context.state().networkHosts }),
      onOpenDiscoveredService: (prefill) => context.openConnectionFromDiscovery(prefill),
      onMountDiscoveredHost: (host) => context.mountNetworkHost(host),
      connections: context.state().connections,
      onManageConnections: () => {
        context.setConnectionsManagerOpen(true);
        m.redraw();
      },
      onOpenSavedSearch: (saved) => context.openSavedSearch(saved),
      tagSummary: context.state().fileTagSummary,
      onOpenTag: (tagId) => context.openTagFolder(tagId),
      onRefreshConnections: async () => {
        context.setConnections(await loadConnections(client));
      },
      unavailableLocations: context.state().unavailableLocations,
      entries,
      selectedEntryIds,
      cutEntryIds: new Set<EntryId>(
        directory.entries
          .filter((entry) => isCutLocation(context.clipboard(), entry.location))
          .map((entry) => entry.id),
      ),
      activeSourceStates: new Map<string, ActiveSourceState>(
        context
          .state()
          .operations.filter(
            (operation) =>
              (operation.kind === 'delete' ||
                operation.kind === 'trash' ||
                operation.kind === 'move') &&
              (operation.state === 'running' ||
                operation.state === 'cancelling' ||
                operation.state === 'paused' ||
                operation.state === 'waitingForConflictResolution'),
          )
          .flatMap((operation) =>
            operation.sources.map(
              (source) =>
                [
                  `${source.location.providerId}:${source.location.uri}`,
                  operation.state === 'paused'
                    ? 'paused'
                    : operation.state === 'waitingForConflictResolution'
                      ? 'waiting'
                      : operation.kind === 'move'
                        ? 'move'
                        : 'delete',
                ] as const,
            ),
          ),
      ),
      sortLabel: context.sortLabel(context.effectiveSort(tab?.view.sort ?? [])),
      sort: context.effectiveSort(tab?.view.sort ?? []),
      totalEntryCount: directory.entries.length,
      totalKnownEntries,
      hiddenSelectedCount: hiddenSelectedEntryCount(directory.entries, filtered, selectedEntryIds),
      ...(key === undefined
        ? {}
        : {
            advancedFilter: {
              criteria: context.advancedFilters.criteriaFor(key),
              presets: currentSettings?.filterPresets ?? [],
              panelOpen: context.advancedFilters.panelOpen(key),
              notices: advancedFilterNotices(
                directory.entries,
                context.advancedFilters.criteriaFor(key),
                { hasMore: directory.hasMore },
              ),
              onChange: (criteria: AdvancedFilterCriteria) => {
                context.advancedFilters.setCriteria(key, criteria);
                m.redraw();
              },
              onClear: () => closeFilter(),
              onTogglePanel: () => {
                context.advancedFilters.setPanelOpen(key, !context.advancedFilters.panelOpen(key));
                m.redraw();
              },
              onPresetsChange: (presets: readonly FilterPreset[]) =>
                context.updateLocationSettings(client, (settings) => ({
                  ...settings,
                  filterPresets: presets,
                })),
            },
          }),
      filterOpen: key === undefined ? false : context.quickFilterOpenFor(key, tab),
      filterQuery: quickFilterQuery,
      // Task 0310: recursive "this folder + subfolders" scope toggle, exposed to the filter box.
      ...(key === undefined
        ? {}
        : {
            quickFilterScope: {
              recursive: context.quickFilterRecursiveFor(key),
              onToggle: () => context.toggleQuickFilterScope(key),
            },
          }),
      // Task 0314: global fuzzy/contains match-mode toggle, exposed to the filter box.
      quickFilterMatchMode: context.quickFilterMatchMode(),
      toggleQuickFilterMatchMode: () => context.toggleQuickFilterMatchMode(),
      onInsertEntryPath: (entry: EntrySummary) => context.insertEntryPath(entry),
      formatSettings: entryFormatSettings,
      ...(tab !== undefined && context.isDocumentHub(tab.location.uri)
        ? { groupByExtension: true, homeDirectory: context.state().homeDirectory }
        : {}),
      ...(nativeIconLoader === undefined ? {} : { nativeIconLoader }),
      ...(thumbnailLoader === undefined ? {} : { thumbnailLoader }),
      ...(pictureInfo === undefined ? {} : { pictureInfo }),
      ...(finderTagsLoader === undefined ? {} : { finderTagsLoader }),
      ...(fileTagsLoader === undefined ? {} : { fileTagsLoader }),
      pluginColumns: [
        ...(context
          .state()
          .plugins.some(
            (plugin) =>
              plugin.enabled && plugin.columns?.some((column) => column.id === 'sample.fileAge'),
          ) &&
        tab?.view.columns.some((column) => column.columnId === 'sample.fileAge' && column.visible)
          ? [SAMPLE_FILE_AGE_COLUMN]
          : []),
      ],
      // Column visibility is a single global setting, not persisted per tab (see
      // `columnWidths`/`onColumnWidthChange` below for the same treatment of widths).
      visibleColumnIds: new Set(currentSettings?.defaultColumns ?? DEFAULT_VISIBLE_COLUMN_IDS),
      // Only worth showing once the setting is explicitly on *and* this directory actually
      // reports git status - most users have no git projects, so it stays out of the way by
      // default.
      showGitStatusColumn:
        (currentSettings?.defaultColumns.includes('core.gitStatus') ?? false) &&
        directory.entries.some((entry) => entry.gitStatus !== undefined),
      platform: context.state().platform,
      keybindingRuntime: context.state().keybindingRuntime,
      actions: context.state().registeredActions,
      keybindingOverrides: currentSettings?.keybindings ?? {},
      ...(cursorIndex === undefined || cursorIndex < 0 ? {} : { cursorIndex }),
      ...(contextTargetEntryId === undefined ? {} : { contextTargetEntryId }),
      ...(renameRequest === undefined ? {} : { renameRequest }),
      ...(locationEditRequest === undefined ? {} : { locationEditRequest }),
      onNavigate: async (path) => {
        if (tab !== undefined) {
          const expanded = path.startsWith('%') ? await client.expandEnvironmentPath(path) : path;
          await context
            .state()
            .navigation.navigate(
              paneId,
              context.locationForPath(tab.location, expanded),
              undefined,
              {
                preserveCurrentOnError: true,
              },
            );
        }
      },
      onListSubfolders: async (path) => {
        if (tab === undefined) return [];
        // Same visibility as the pane listing: hidden folders show when the setting is on.
        const children = await client.listDirectoryChildren(
          context.locationForPath(tab.location, path),
          context.state().currentSettings?.showHiddenFiles === true,
        );
        return children
          .filter((entry) => entry.kind === 'directory')
          .map((entry) => entry.name)
          .sort((a, b) => a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' }));
      },
      onNavigateLocation: async (location) => {
        await context.state().navigation.navigate(paneId, location);
      },
      onAddFavourite: (label, location) =>
        context.updateLocationSettings(client, (settings) => ({
          ...settings,
          ...(location.uri.startsWith('search://')
            ? (() => {
                const query = context.searchQueryForLocationUri(location.uri);
                if (query === undefined) return {};
                const existing = settings.savedSearches.find(
                  (saved) => JSON.stringify(saved.query) === JSON.stringify(query),
                );
                return {
                  favouriteLocations: settings.favouriteLocations.filter(
                    isRestorableFavouriteLocation,
                  ),
                  savedSearches: saveSearch(settings.savedSearches, {
                    id: existing?.id ?? crypto.randomUUID(),
                    name: label,
                    pinned: true,
                    query,
                  }),
                };
              })()
            : {
                favouriteLocations: [...settings.favouriteLocations, { label, location }],
              }),
        })),
      onDeleteFavourite: (location) =>
        context.updateLocationSettings(client, (settings) => ({
          ...settings,
          favouriteLocations: settings.favouriteLocations.filter(
            (favourite) =>
              favourite.location.providerId !== location.providerId ||
              favourite.location.uri !== location.uri,
          ),
          recentLocationsByWorkspace: Object.fromEntries(
            Object.entries(settings.recentLocationsByWorkspace).map(([workspaceId, locations]) => [
              workspaceId,
              locations.filter(
                (candidate) =>
                  candidate.providerId !== location.providerId || candidate.uri !== location.uri,
              ),
            ]),
          ),
        })),
      onReorderFavourites: (from, to) =>
        context.updateLocationSettings(client, (settings) => ({
          ...settings,
          favouriteLocations: reorderFavourites(
            settings.favouriteLocations.filter(isRestorableFavouriteLocation),
            from,
            to,
          ),
        })),
      onBack: () => context.state().navigation.back(paneId),
      onForward: () => context.state().navigation.forward(paneId),
      onParent: () =>
        tab?.location.uri.startsWith('search://')
          ? context.state().navigation.back(paneId)
          : context.state().navigation.parent(paneId),
      onOpenEntry: (entry, evidenceQuery, initialPage) => {
        if (isParentEntry(entry.id)) {
          return tab?.location.uri.startsWith('search://')
            ? context.state().navigation.back(paneId)
            : context.state().navigation.parent(paneId);
        }
        if (tab?.location.uri.startsWith('search://')) {
          if (initialPage !== undefined) {
            const otherPaneId = workspace?.paneOrder.find(
              (candidatePaneId) => candidatePaneId !== paneId,
            );
            if (otherPaneId) {
              return context.openViewer(otherPaneId, entry, undefined, undefined, initialPage);
            }
          }
          const initialSearch =
            evidenceQuery === undefined
              ? context.contentSearchInitialQuery(tab.location.uri, entry)
              : {
                  query: evidenceQuery,
                  regex: false,
                  caseSensitive: false,
                  wholeWord: false,
                };
          if (initialSearch !== undefined) {
            const otherPaneId = workspace?.paneOrder.find(
              (candidatePaneId) => candidatePaneId !== paneId,
            );
            if (otherPaneId) {
              return context.openViewer(otherPaneId, entry, initialSearch);
            }
          }
          return context
            .state()
            .navigation.navigate(paneId, parentLocation(entry.location), entry.name);
        }
        const systemLocations = context.state().systemLocations;
        const isSystemLocation = systemLocations.some(
          ({ location }) =>
            location.providerId === entry.location.providerId &&
            location.uri === entry.location.uri,
        );
        if (entry.kind === 'directory' || isSystemLocation) {
          return context.state().navigation.navigate(paneId, entry.location);
        }
        const archiveRoot = archiveRootForEntry(entry);
        // Going back up with `..` puts the cursor on this archive file again.
        if (archiveRoot !== undefined)
          return context.state().navigation.navigate(paneId, archiveRoot, entry.name);
        if (entry.kind === 'symlink') {
          // A link to a folder is browsed in place, like typing its path; anything else (a file
          // link, or one that cannot be resolved) keeps the default open.
          const openByDefault = () =>
            context.invokeActionById(
              'core.open',
              { uri: entry.location.uri },
              { paneId, selectedEntryIds: [entry.id], cursorEntryId: entry.id },
            );
          return client
            .resolveLinkTarget(entry.location)
            .then(
              (resolved) =>
                resolved.kind === 'directory'
                  ? context.state().navigation.navigate(paneId, entry.location)
                  : openByDefault(),
              openByDefault,
            );
        }
        return context.invokeActionById(
          'core.open',
          { uri: entry.location.uri },
          { paneId, selectedEntryIds: [entry.id], cursorEntryId: entry.id },
        );
      },
      ...(context.isDocumentSummaryAvailable?.() === true
        ? {
            onDocumentSummary: (entry: EntrySummary) =>
              context.openDocumentSummary?.(paneId, entry),
          }
        : {}),
      ...(context.openKnowledgeSearch === undefined
        ? {}
        : { onSearchKnowledge: () => context.openKnowledgeSearch?.() }),
      onSelectionAction: (action: SelectionAction) => {
        if (key === undefined) return;
        if (action.type === 'moveCursorTo' && action.edge === 'last' && directory.hasMore) {
          // The loaded prefix doesn't include the real last entry yet: fetch every remaining
          // page (cheap, cache-backed slices on the backend) before landing the cursor, rather
          // than jumping to the last entry loaded so far.
          const loadToken = {};
          context.state().cursorLoadTokens.set(key, loadToken);
          void context
            .state()
            .navigation.loadAllPages(paneId)
            .then(async () => {
              const loadedEntries = await resolveFreshLoadedEntries();
              const loadedEntryIds = loadedEntries.map((entry) => entry.id);
              // Drop this resolution if the user has since taken another selection action (e.g.
              // pressed Up while the pages were still loading) — applying it now would silently
              // snap the cursor back to the last entry and undo their more recent navigation.
              // This must stay scoped to `tab`/`key` as captured when the action was dispatched,
              // never re-derived from `pane.activeTabId` — the user may have switched to a
              // different tab while the pages were still loading in the background, and applying
              // the result to whichever tab is active *now* would write this tab's cursor/entry
              // into the wrong tab's selection state.
              if (context.state().cursorLoadTokens.get(key) !== loadToken) return;
              const next = reduceSelection(
                context.state().selections.get(key) ?? selection,
                action,
                loadedEntryIds,
              );
              context.onSelectionAction(key);
              context.state().selections.set(key, next);
              m.redraw();
            });
          return;
        }
        if (action.type === 'typeaheadPending' && directory.hasMore) {
          // The directory isn't fully loaded yet, so the prefix may have matched only among the
          // entries loaded so far (or not at all) while a better/only match exists further in.
          // Background-load every remaining page (task: type-to-select only searching loaded
          // entries) and, once in, put the cursor on the true first match if one exists.
          const loadToken = {};
          context.state().cursorLoadTokens.set(key, loadToken);
          void context
            .state()
            .navigation.loadAllPages(paneId)
            .then(async () => {
              const loadedEntries = await resolveFreshLoadedEntries();
              if (context.state().cursorLoadTokens.get(key) !== loadToken) return;
              const match = loadedEntries.find((entry) =>
                entry.name.toLocaleLowerCase().includes(action.prefix),
              );
              if (match === undefined) return;
              const next = reduceSelection(
                context.state().selections.get(key) ?? selection,
                { type: 'setCursor', entryId: match.id },
                loadedEntries.map((entry) => entry.id),
              );
              context.onSelectionAction(key);
              context.state().selections.set(key, next);
              m.redraw();
            });
          return;
        }
        context.state().cursorLoadTokens.delete(key);
        // Re-read the latest selection rather than the `selection` closed over when this attrs
        // object was built - other in-flight dispatches (e.g. a background `moveCursorTo`
        // resolution above) may have already updated it since this closure was created, and using
        // the stale value here would silently discard that update once this overwrites the map.
        const next = reduceSelection(
          context.state().selections.get(key) ?? selection,
          action,
          entryIds,
        );
        context.onSelectionAction(key);
        context.state().selections.set(key, next);
        // `m.redraw()` is throttled to the next animation frame, not synchronous. A plain
        // `m.redraw()` here left a window where a keypress arriving before that frame paints
        // (e.g. Space right after a click) still saw the *previous* render's `cursorIndex`/
        // `entries` props in the pane's `onkeydown` handler - toggling/advancing from the old
        // cursor position instead of the one this action just set. `sync()` forces the redraw to
        // land before this handler returns, so the very next keydown always sees fresh state.
        m.redraw.sync();
      },
      onRetry: () => context.state().navigation.retry(paneId),
      onCancelLoading: () => context.state().navigation.cancelLoading(paneId),
      onCancelReading: () => context.state().navigation.cancelReading(paneId),
      onLoadNextPage: () => context.state().navigation.loadNextPage(paneId),
      onSortChange: (sort) => {
        const liveWorkspace = context.state().workspace;
        if (liveWorkspace === undefined || tab === undefined) return;
        void dispatchWorkspaceCommand(
          client,
          {
            type: 'updateView',
            workspaceId: liveWorkspace.id,
            paneId,
            tabId: tab.id,
            patch: { sort: [...sort] },
            expectedRevision: liveWorkspace.revision,
          },
          context.replaceWorkspace,
        )
          .then(() => {
            if (context.state().workspace?.panesById[paneId]?.activeTabId === tab.id) {
              void context.state().navigation.load(paneId, { background: true });
            }
          })
          .catch(() => undefined);
      },
      viewMode: tab?.view.viewMode === 'photos' ? 'grid' : (tab?.view.viewMode ?? 'table'),
      iconSize: tab?.view.iconSize ?? 'medium',
      folderThumbnails: tab?.view.folderThumbnails ?? 'off',
      onFolderThumbnailsChange: (folderThumbnails) => {
        const liveWorkspace = context.state().workspace;
        if (liveWorkspace === undefined || tab === undefined) return;
        void dispatchWorkspaceCommand(
          client,
          {
            type: 'updateView',
            workspaceId: liveWorkspace.id,
            paneId,
            tabId: tab.id,
            patch: { folderThumbnails },
            expectedRevision: liveWorkspace.revision,
          },
          context.replaceWorkspace,
        ).catch(() => undefined);
      },
      viewRemembered: directory.viewRemembered === true,
      onForgetView: () => {
        if (tab === undefined) return;
        void client
          .forgetFolderView(tab.location)
          .then(() => context.state().navigation.load(paneId, { background: true }))
          .catch(() => undefined);
      },
      // The Photos view is a persisted view mode (task 0450); the pane sees it as the grid with
      // photo settings.
      ...(tab?.view.viewMode === 'photos'
        ? {
            photos: {
              rowHeight: tab.view.photos?.rowHeight ?? DEFAULT_PHOTOS_VIEW.rowHeight,
              showOthers: tab.view.photos?.showOthers ?? DEFAULT_PHOTOS_VIEW.showOthers,
            },
          }
        : {}),
      onPhotosChange: (next: PhotosViewState | undefined) => {
        const liveWorkspace = context.state().workspace;
        if (liveWorkspace === undefined || tab === undefined || next === undefined) return;
        void dispatchWorkspaceCommand(
          client,
          {
            type: 'updateView',
            workspaceId: liveWorkspace.id,
            paneId,
            tabId: tab.id,
            patch: {
              viewMode: 'photos',
              photos: { rowHeight: next.rowHeight, showOthers: next.showOthers },
            },
            expectedRevision: liveWorkspace.revision,
          },
          context.replaceWorkspace,
        ).catch(() => undefined);
      },
      onOpenLightbox: (entry) => context.openLightbox?.(paneId, entry),
      ...(key !== undefined &&
      (tab?.view.viewMode === 'grid' || tab?.view.viewMode === 'photos') &&
      context.paneCulling !== undefined
        ? { culling: context.paneCulling(paneId, key) }
        : {}),
      onViewModeChange: (viewMode, iconSize) => {
        const liveWorkspace = context.state().workspace;
        if (liveWorkspace === undefined || tab === undefined) return;
        void dispatchWorkspaceCommand(
          client,
          {
            type: 'updateView',
            workspaceId: liveWorkspace.id,
            paneId,
            tabId: tab.id,
            patch: { viewMode, iconSize },
            expectedRevision: liveWorkspace.revision,
          },
          context.replaceWorkspace,
        ).catch(() => undefined);
      },
      // Column widths are a single global setting (not persisted per tab): resizing a column in
      // one tab is expected to apply to every tab and pane.
      columnWidths: Object.entries(currentSettings?.columnWidths ?? {}).map(
        ([columnId, width]) => ({ columnId, width }),
      ),
      onColumnWidthChange: (columnId, width) => {
        void context.updateLocationSettings(client, (settings) => ({
          ...settings,
          columnWidths: { ...settings.columnWidths, [columnId]: width },
        }));
      },
      onFilterQueryChange: (query) => {
        if (key === undefined) return;
        const appState = context.state().appState;
        if (appState === undefined) return;
        context.setAppState(applyAppPatches(appState, setQuickFilterDraftPatch(key, query)));
        // Task 0310: keep the recursive walk (if this tab has that scope on) in step with the query.
        context.runRecursiveQuickFilter(key, query, directory.entries);
        m.redraw();
      },
      onFilterCommit: () => {
        if (key === undefined) return;
        const draft = context.state().appState?.quickFilterDrafts.byTabKey[key];
        const liveWorkspace = context.state().workspace;
        if (liveWorkspace === undefined || tab === undefined || draft === undefined) return;
        const committed = tab.view.quickFilter?.query ?? '';
        if (draft === committed) return;
        void dispatchWorkspaceCommand(
          client,
          {
            type: 'updateView',
            workspaceId: liveWorkspace.id,
            paneId,
            tabId: tab.id,
            patch: {
              quickFilter:
                draft.trim() === '' ? { type: 'clear' } : { type: 'set', filter: { query: draft } },
            },
            expectedRevision: liveWorkspace.revision,
          },
          context.replaceWorkspace,
        ).catch(() => undefined);
      },
      onFilterClose: closeFilter,
      onRename: (entry, name) => {
        const active = context.activeDirectory();
        if (active === undefined || active.paneId !== paneId) return;
        const parent = parentLocation(entry.location);
        const destinationUri = `${parent.uri.replace(/\/$/u, '')}/${encodeURIComponent(name)}`;
        void context
          .state()
          .opsController.rename(entry.location, { ...entry.location, uri: destinationUri });
      },
      onContextMenu: (entries, x, y) => context.openContextMenu(paneId, entries, x, y),
      onDragStart: (draggedEntries, event) => {
        context.setDraggedLocations(dragged(draggedEntries));
        event.dataTransfer?.setData('application/x-fm-locations', 'internal');
        if (event.dataTransfer != null) event.dataTransfer.effectAllowed = 'copyMove';
      },
      ...(context.state().nativeDragOutSupported
        ? {
            onPointerDragStart: (draggedEntries) => {
              context.setDraggedLocations(dragged(draggedEntries));
            },
            onPointerDragCancel: () => context.setDraggedLocations([]),
            pointerDragEffect: (event) => operationForDrop(context.state().platform, event),
            onPointerDragOut: (draggedEntries) => {
              const locations = dragged(draggedEntries);
              context.setDraggedLocations(locations);
              context.setNativeDragSourceInternal(true);
              return client.startNativeDrag(locations).catch((error: unknown) => {
                context.setClipboardMessage(
                  context.workspaceErrorMessage(error, t('shell', 'nativeDragFailed')),
                );
                m.redraw();
              });
            },
          }
        : {}),
      dropTargets,
      onDragOver: (entry, event) =>
        context.locationDrop.over(
          tab === undefined ? undefined : resolveDropTarget(tab.location, entry),
          dropTargetWritable(directory.writable === true, entry),
          event,
        ),
      onDrop: (entry, event) => {
        if (tab === undefined) return;
        context.locationDrop.drop(
          resolveDropTarget(tab.location, entry),
          dropTargetWritable(directory.writable === true, entry),
          event,
        );
      },
      onTabDragOver: dropTargets.tabOver,
      onTabDrop: dropTargets.tabDrop,
      onMultiRename: (selected) => {
        if (tab === undefined) return;
        context.setMultiRenameOpen(true);
        context.setMultiRenameEntries(selected);
        context.setMultiRenameLocation(
          selected.every(
            (entry) =>
              parentLocation(entry.location).providerId ===
                parentLocation(selected[0]?.location ?? entry.location).providerId &&
              parentLocation(entry.location).uri ===
                parentLocation(selected[0]?.location ?? entry.location).uri,
          )
            ? parentLocation(selected[0]?.location ?? tab.location)
            : undefined,
        );
        const selectedIds = new Set(selected.map((entry) => entry.id));
        context.setMultiRenameExistingNames(
          selected.length > 0 &&
            selected.every(
              (entry) =>
                parentLocation(entry.location).providerId ===
                  parentLocation(selected[0]?.location ?? entry.location).providerId &&
                parentLocation(entry.location).uri ===
                  parentLocation(selected[0]?.location ?? entry.location).uri,
            )
            ? new Set(
                directory.entries
                  .filter((entry) => !selectedIds.has(entry.id))
                  .map((entry) => entry.name),
              )
            : new Set(),
        );
      },
      ...(image !== undefined
        ? {
            viewerOwnsTabActions: true,
            viewerContent: m(ImagePane, {
              entry: image,
              saveFolder: context.imageSaveFolder?.(image.key)?.location,
              saveFolderName: context.imageSaveFolder?.(image.key)?.name,
              saveFolders: context.imageSaveFolders?.(image.key) ?? [],
              fileNamesIn: (folder) => context.imageFileNamesIn?.(folder),
              homeDirectory: context.state().homeDirectory,
              resolveFolder: (current, path) => context.locationForPath(current, path),
              onPatch: (changes) => context.imageActions?.patch(image.key, changes),
              onGenerate: () => context.imageActions?.generate(image.key),
              onStop: () => context.imageActions?.stop(image.key),
              onSelect: (imageId) => context.imageActions?.select(image.key, imageId),
              onSave: (input) => context.imageActions?.save(image.key, input),
              onDiscard: () => context.imageActions?.discard(image.key),
              onRegenerate: () => context.imageActions?.regenerate(image.key),
              onUseSource: () => context.imageActions?.useSource(image.key),
              onClearSource: () => context.imageActions?.clearSource(image.key),
              onSelectGeneration: (generationId) =>
                context.imageActions?.selectGeneration(image.key, generationId),
              onNewPrompt: () => context.imageActions?.newPrompt(image.key),
              onApplyPrompt: (prompt) => context.imageActions?.applyPrompt(image.key, prompt),
              onDeletePrompt: (promptId) => context.imageActions?.deletePrompt(promptId),
              onNewTab: () => context.openNewTab?.(paneId),
              onOpenSettings: () => context.openImageSettings?.(),
            }),
          }
        : chat !== undefined
          ? {
              viewerOwnsTabActions: true,
              viewerContent: m(ChatTab, {
                entry: chat,
                onNewTab: () => context.openNewTab?.(paneId),
                folderAvailable: context.chatFolderAvailable?.(chat.key) ?? false,
                followedFolder: context.chatFollowedFolder?.(chat.key),
                folderSelection: context.chatFolderSelection?.(chat.key) ?? {
                  selected: 0,
                  selectedFiles: 0,
                },
                onNew: () => context.chatActions?.newConversation(chat.key),
                onSelect: (conversationId: string) =>
                  context.chatActions?.select(chat.key, conversationId),
                onRename: (conversationId: string, title: string) =>
                  context.chatActions?.rename(chat.key, conversationId, title),
                onDelete: (conversationId: string) =>
                  context.chatActions?.remove(chat.key, conversationId),
                onFork: (keep: number) => context.chatActions?.fork(chat.key, keep),
                onRewind: (keep: number) => context.chatActions?.rewind(chat.key, keep),
                onSend: (draft: string, skill?: string) =>
                  context.chatActions?.send(chat.key, draft, skill),
                onTakeBackQueued: () => context.chatActions?.takeBackQueued(chat.key),
                onLoadMenu: () => context.chatActions?.loadMenu(chat.key),
                onStop: () => context.chatActions?.stop(chat.key),
                onRetry: () => context.chatActions?.retry(chat.key),
                onApprove: (approvalId: string, decision: FileApprovalDecision) =>
                  context.chatActions?.approve(chat.key, approvalId, decision),
                onToggleAutoApprove: () => context.chatActions?.toggleAutoApprove(chat.key),
                onThinking: (effort: ThinkingEffort | undefined) =>
                  context.chatActions?.setThinking(chat.key, effort),
                defaultPermissionMode:
                  context.state().currentSettings?.agentPermissions.defaultMode ??
                  DEFAULT_AGENT_PERMISSIONS.defaultMode,
                onPermissionMode: (mode: AgentPermissionMode | undefined) =>
                  context.chatActions?.setPermissionMode(chat.key, mode),
                onAttachFolder: () => context.chatActions?.attachFolder(chat.key),
                onAttachSelection: () => context.chatActions?.attachSelection(chat.key),
                onAttachFileContents: () => context.chatActions?.attachFileContents(chat.key),
                onDetach: (attachmentId: string) =>
                  context.chatActions?.detach(chat.key, attachmentId),
                images: chat.images,
                onPrepareImagePaste: () => context.chatActions?.prepareImagePaste(),
                onPasteImages: (files: Blob[]) => context.chatActions?.pasteImages(chat.key, files),
                onRemoveImage: (imageId: string) =>
                  context.chatActions?.removeImage(chat.key, imageId),
                // The chat's own settings are the AI ones: the role that answers, its endpoint, its consent.
                onOpenSettings: () => context.openChatSettings?.(),
                lessonsEnabled: context.state().currentSettings?.agentLessons ?? false,
                onRemember: (words: string, tool?: string) =>
                  context.chatActions?.remember(words, tool) ?? Promise.resolve(),
              }),
            }
          : assistant !== undefined
            ? {
                viewerContent: m(AssistantTab, {
                  entry: assistant,
                  sourceOpen: [...context.state().editorByTab.values()].some(
                    (editor) => editor.paneId === assistant.sourcePaneId,
                  ),
                  onSend: (draft: string) => context.assistantActions?.send(assistant.key, draft),
                  onStop: () => context.assistantActions?.stop(assistant.key),
                  onProfile: (profileId: string) =>
                    context.assistantActions?.setProfile(assistant.key, profileId),
                  onInsert: (index: number) =>
                    context.assistantActions?.insert(assistant.key, index),
                  onOpenSettings: () => context.openKnowledgeAnswerSettings?.(),
                }),
              }
            : pluginPanel?.tabId === tab?.id ||
                (key !== undefined && context.state().editorByTab.has(key))
              ? {
                  // The editor draws its own header with the new-tab button, like the viewers.
                  ...(pluginPanel?.tabId === tab?.id ? {} : { viewerOwnsTabActions: true }),
                  viewerContent: (() => {
                    if (pluginPanel?.tabId === tab?.id) return m('.fm-plugin-panel-placeholder');
                    const editor =
                      key === undefined ? undefined : context.state().editorByTab.get(key);
                    return editor === undefined
                      ? undefined
                      : m(FileEditor, {
                          state: editor.state,
                          controller: editor.controller,
                          paneId,
                          ...editorPreferences(context.state().currentSettings),
                          onClose: () => context.closeEditorTab(paneId, editor.tabId),
                          onNewTab: () => context.openNewTab?.(paneId),
                          mapClient: client,
                          onExportGeo: (name, content) =>
                            context
                              .state()
                              .opsController.createTextFile(
                                parentLocation(editor.state.entry.location),
                                name,
                                content,
                              )
                              .then(() => undefined),
                          links: context.getEditorLinkHandlers(paneId, editor.state.entry.location),
                          ...noteViewExtras(
                            client,
                            context.notesController?.(),
                            editor.state.entry,
                            editor.state.status === 'ready' ? editor.state.revision : '',
                          ),
                          ...(context.openAssistant === undefined
                            ? {}
                            : { onOpenAssistant: () => context.openAssistant?.(paneId) }),
                        });
                  })(),
                }
              : key !== undefined && context.state().diskUsageByTab.has(key)
                ? {
                    viewerContent: (() => {
                      const diskUsage = context.state().diskUsageByTab.get(key);
                      return diskUsage === undefined
                        ? undefined
                        : m(DiskUsageView, {
                            state: diskUsage.state,
                            ...(diskUsage.scanId === undefined
                              ? {}
                              : { history: { client, scanId: diskUsage.scanId } }),
                            onOpenFolder: (location, preferredCursorName) =>
                              context.openDiskUsageFolder(paneId, location, preferredCursorName),
                            onExpandFolder: (location) =>
                              context.expandDiskUsageFolder(key, location),
                            onScanFolder: (location) => context.scanDiskUsageFolder(key, location),
                            onRetry: () => context.retryDiskUsage(key),
                            onStop: () => context.stopDiskUsage(key),
                            onTrashFolder: (location) =>
                              context
                                .state()
                                .opsController.trash([location])
                                .then((operation) => operation !== undefined),
                          });
                    })(),
                  }
                : key !== undefined &&
                    (knowledgeSearch !== undefined ||
                      themes !== undefined ||
                      tools !== undefined ||
                      notesView !== undefined ||
                      context.state().viewerByTab.has(key))
                  ? {
                      // Themes, search and viewers draw their own header with the new-tab button.
                      viewerOwnsTabActions: true,
                      viewerContent: (() => {
                        if (tools !== undefined) {
                          return m(ToolsView, {
                            controller: tools.controller,
                            onNewTab: () => context.openNewTab?.(paneId),
                            notify: (message: string) => void toast({ text: message }),
                          });
                        }
                        if (notesView !== undefined) {
                          return m(NotesView, {
                            controller: notesView.controller,
                            client,
                            onNewTab: () => context.openNewTab?.(paneId),
                            onSetUp: () => {
                              void context.notesController?.()?.openSetup();
                            },
                            onRename: (location, path) => {
                              void context.notesController?.()?.openRename(location, path);
                            },
                            onExternalLink: (url) => void client.openExternalUrl(url),
                            notify: (message: string) => void toast({ text: message }),
                          });
                        }
                        if (themes !== undefined) {
                          const exportFolder = exportFolderOf(themes.scopes);
                          const photos: ThemesPhotosAttrs | undefined =
                            exportFolder === undefined
                              ? undefined
                              : {
                                  client,
                                  thumbnails: client,
                                  folder: exportFolder,
                                  ops: () => ({
                                    createDirectory: (location, name, intermediates) =>
                                      context
                                        .state()
                                        .opsController.createDirectory(
                                          location,
                                          name,
                                          intermediates,
                                        ),
                                    move: (sources, destination) =>
                                      context.state().opsController.move(sources, destination),
                                    listOperations: () => client.listOperations(),
                                  }),
                                };
                          return m(ThemesView, {
                            client,
                            labellingJobs: context.labellingJobs,
                            ...(photos === undefined ? {} : { photos }),
                            scopes: themes.scopes,
                            onNewTab: () => context.openNewTab?.(paneId),
                            onOpenPassage: context.openThemePassage,
                            onSearchSources: context.searchThemeSources,
                            selectedRootIds:
                              context.state().currentSettings?.semanticThemeRootIds ?? [],
                            onSelectRoots: (rootIds) => {
                              void context
                                .updateLocationSettings(client, (settings) => ({
                                  ...settings,
                                  semanticThemeRootIds: [...rootIds],
                                }))
                                .catch(() => undefined);
                            },
                            // Saved next to where the user opened the themes, so the file is easy to find.
                            ...(exportFolder === undefined ? {} : { exportFolder }),
                            onExported: () => context.refetchAffectedPanes(),
                          });
                        }
                        if (knowledgeSearch !== undefined) {
                          return m(KnowledgeSearchPane, {
                            open: true,
                            onNewTab: () => context.openNewTab?.(paneId),
                            client,
                            workspaceId: knowledgeSearch.workspaceId,
                            currentFolder: knowledgeSearch.currentFolder,
                            semanticSourceIds: knowledgeSearch.semanticSourceIds,
                            initialSubject: knowledgeSearch.initialSubject,
                            profileRevision: context.state().knowledgeAnswerRevision,
                            ...(context.openKnowledgeAnswerSettings === undefined
                              ? {}
                              : { onConfigureAnswers: context.openKnowledgeAnswerSettings }),
                            onClose: () =>
                              context.closeKnowledgeSearch(paneId, knowledgeSearch.tabId),
                            onOpenSource: (evidence) =>
                              context.openKnowledgeSource(paneId, evidence),
                            onOpenPhoto: (location) => context.openPhoto(paneId, location),
                            onDeletePhotos: (locations) => context.trashPhotos(locations),
                            isSourceOpen: context.isKnowledgeSourceOpen,
                          });
                        }
                        const viewer = context.state().viewerByTab.get(key);
                        if (viewer === undefined) return undefined;
                        const videoPosterDataUri = context
                          .state()
                          .thumbnailLoader?.thumbnailDataUri(viewer.state.entry, 'large');
                        const quickLookAvailable =
                          viewer.state.entry.kind === 'file' &&
                          viewer.state.entry.location.providerId === 'local' &&
                          viewer.state.entry.location.uri.startsWith('file://') &&
                          context
                            .state()
                            .registeredActions.some(
                              (action) =>
                                action.id === 'core.quickLook' &&
                                action.contextRequirements.featureAvailable !== false,
                            );
                        const gallery = context.getGallery(paneId);
                        return m(
                          FileViewer,
                          fileViewerAttrs(viewer.state, viewer.controller, {
                            openExternalUrl: (url) => void client.openExternalUrl(url),
                            onNewTab: () => context.openNewTab?.(paneId),
                            onContextMenu: (x, y) =>
                              context.openViewerContextMenu?.(paneId, viewer.state.entry, x, y),
                            mapClient: client,
                            photoClient: client,
                            onOpenPhoto: (location) => context.openPhoto(paneId, location),
                            onBrowseAttachments: (root) => {
                              const other = context
                                .state()
                                .workspace?.paneOrder.find((candidate) => candidate !== paneId);
                              if (other !== undefined)
                                void context.state().navigation.navigate(other, root);
                            },
                            ...(currentSettings === undefined
                              ? {}
                              : { lightbox: currentSettings.lightbox }),
                            onLightbox: (update) => context.updateLightboxSettings(update),
                            windowHost: client.windowHost,
                            ...(videoPosterDataUri === undefined ? {} : { videoPosterDataUri }),
                            quickLookAvailable,
                            onQuickLook: () =>
                              context.invokeActionById(
                                'core.quickLook',
                                { uri: viewer.state.entry.location.uri },
                                {
                                  paneId,
                                  selectedEntryIds: [viewer.state.entry.id],
                                  cursorEntryId: viewer.state.entry.id,
                                },
                              ),
                            onOpenExternally: () =>
                              context.invokeActionById(
                                'core.open',
                                { uri: viewer.state.entry.location.uri },
                                {
                                  paneId,
                                  selectedEntryIds: [viewer.state.entry.id],
                                  cursorEntryId: viewer.state.entry.id,
                                },
                              ),
                            ...(context.isDocumentSummaryAvailable?.() === true
                              ? {
                                  onDocumentSummary: () =>
                                    context.openDocumentSummary?.(paneId, viewer.state.entry),
                                }
                              : {}),
                            ...(context.minifyGeo === undefined ||
                            !isConvertibleGeoFile(viewer.state.entry)
                              ? {}
                              : { onMinifyGeo: () => context.minifyGeo?.(viewer.state.entry) }),
                            ...(context.convertGeo === undefined ||
                            !isConvertibleGeoFile(viewer.state.entry)
                              ? {}
                              : { onConvertGeo: () => context.convertGeo?.(viewer.state.entry) }),
                            onEditGeo: () =>
                              context.invokeActionById(
                                'core.edit',
                                { uri: viewer.state.entry.location.uri },
                                {
                                  paneId,
                                  selectedEntryIds: [viewer.state.entry.id],
                                  cursorEntryId: viewer.state.entry.id,
                                },
                              ),
                            ...(context.showEntryOnMap === undefined
                              ? {}
                              : {
                                  onOpenOnMap: () =>
                                    context.showEntryOnMap?.(paneId, viewer.state.entry),
                                }),
                            ...(context.playQueueItems === undefined
                              ? {}
                              : { onPlayTracks: context.playQueueItems }),
                            links: context.getEditorLinkHandlers(
                              paneId,
                              viewer.state.entry.location,
                            ),
                            ...viewerNoteFooter(context, client, viewer.state.entry),
                            onClose: () => context.closeViewer(paneId),
                            ...lightboxMarks(context, paneId),
                            ...(gallery === undefined || gallery.count < 2
                              ? {}
                              : {
                                  gallery: {
                                    index: gallery.index,
                                    count: gallery.count,
                                    onPrevious: () => context.stepGallery(paneId, -1),
                                    onNext: () => context.stepGallery(paneId, 1),
                                    stripBefore: Math.max(0, gallery.index - STRIP_RADIUS),
                                    stripAfter: Math.max(
                                      0,
                                      gallery.count - (gallery.index + STRIP_RADIUS + 1),
                                    ),
                                    strip: galleryWindow(
                                      gallery.entries,
                                      gallery.index,
                                      STRIP_RADIUS,
                                    ).map((item) => {
                                      const thumbnail = context
                                        .state()
                                        .thumbnailLoader?.thumbnailDataUri(item, 'medium');
                                      const current =
                                        item.location.providerId ===
                                          viewer.state.entry.location.providerId &&
                                        item.location.uri === viewer.state.entry.location.uri;
                                      return {
                                        key: item.id,
                                        name: item.name,
                                        current,
                                        ...(thumbnail === undefined ? {} : { thumbnail }),
                                        // Re-opening the open item would toggle the viewer shut.
                                        onSelect: () => {
                                          if (!current) context.openGalleryEntry(paneId, item);
                                        },
                                      };
                                    }),
                                  },
                                }),
                          }),
                        );
                      })(),
                    }
                  : {}),
      // The "Show photos on map" panel takes over the pane it was opened in (the opposite pane of
      // the folder being mapped) until it is closed.
      ...(imageMapContent === undefined ? {} : { viewerContent: imageMapContent }),
    };
  }
  return (client, entryFormatSettings, paneId) => {
    const content = paneContent(client, entryFormatSettings, paneId);
    // Lets actions invoked outside the pane's own key handling (the command palette) apply
    // selection changes through the same reducer path as the keyboard.
    context.state().selectionDispatchers.set(paneId, content.onSelectionAction);
    return content;
  };
}
