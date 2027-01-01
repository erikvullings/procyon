import type { ChangeAttributesRequest } from '../features/attributes/change-attributes-dialog';
import type { AudioTagsRequest } from '../features/audio-tags/audio-tags-dialog';
import type { RulesRequest } from '../features/automation-rules/rules-dialog';
import type { BasketState } from '../features/basket/basket';
import type { ChecksumState, DuplicateState } from '../features/checksums/checksum-state';
import { initialChecksumState, initialDuplicateState } from '../features/checksums/checksum-state';
import type { ComicCompressionRequest } from '../features/comic-compression/comic-compression-dialog';
import {
  type ComparisonState,
  initialComparisonState,
} from '../features/comparison/comparison-state';
import type { TreeChildrenState } from '../features/directory-tree/directory-tree-state';
import { createTreeChildrenState } from '../features/directory-tree/directory-tree-state';
import {
  DEFAULT_ENTRY_FORMAT_SETTINGS,
  type EntryFormatSettings,
} from '../features/entry-formatting/entry-formatting';
import type { FaviconController } from '../features/favicon/favicon-controller';
import type { FileDiffRequest } from '../features/file-diff/file-diff-dialog';
import type { ConvertGeoRequest } from '../features/geo/convert-geo-dialog';
import type { MinifyGeoRequest } from '../features/geo/minify-geo-dialog';
import type { GitRequest } from '../features/git/git-actions';
import type { ImageBatchRequest } from '../features/image-batch/image-batch-dialog';
import { type ImageMapState, INITIAL_IMAGE_MAP_STATE } from '../features/image-map/image-map-state';
import type { EditImageMetadataRequest } from '../features/image-metadata/edit-image-metadata-dialog';
import type { LanShareRequest } from '../features/lan-share/lan-share-dialog';
import type { LanTransferRequest } from '../features/lan-transfer/lan-transfer-dialog';
import {
  INITIAL_LINK_DOCTOR_STATE,
  type LinkDoctorState,
} from '../features/link-doctor/link-doctor-state';
import {
  INITIAL_MUSIC_DUPLICATES_STATE,
  type MusicDuplicatesState,
} from '../features/music-duplicates/music-duplicates-state';
import { INITIAL_NOTES_STATE, type NotesState } from '../features/notes/notes-state';
import type { OperationCentreState } from '../features/operations/operation-state';
import { createOperationsState } from '../features/operations/operation-state';
import type { OperationConfirmationRequest } from '../features/operations/operations-controller';
import type { PdfToolsRequest } from '../features/pdf-tools/pdf-tools-dialog';
import {
  INITIAL_PHOTO_ANNOTATION_STATE,
  type PhotoAnnotationState,
} from '../features/photos/photo-annotation-state';
import {
  INITIAL_PHOTO_WRITE_BACK_STATE,
  type PhotoWriteBackState,
} from '../features/photos/photo-write-back-state';
import { createInitialPlayerState, type PlayerState } from '../features/player/player-state';
import type { SavePlaylistRequest } from '../features/playlist/save-playlist-dialog';
import {
  type ImageDecodeSupport,
  NO_IMAGE_DECODE_SUPPORT,
} from '../features/preview/image-decode-support';
import type { PreviousVersionsDialogRequest } from '../features/previous-versions/previous-versions-actions';
import type { RecipesRequest } from '../features/recipes/recipes-dialog';
import type { SelectionPlatform } from '../features/selection/keybindings';
import type { JsonlIndexRequest } from '../features/semantic/jsonl-index-dialog';
import type { SettingsSection } from '../features/settings/settings-editor';
import type { SettingsTransferRequest } from '../features/settings-transfer/transfer-dialog';
import type { ShareMenuRequest } from '../features/share/share-menu-dialog';
import type { ShareLinkDialogRequest } from '../features/share-link/share-link-actions';
import type { SaveSnapshotRequest } from '../features/snapshots/save-snapshot-dialog';
import {
  INITIAL_SNAPSHOT_PANEL_STATE,
  type SnapshotPanelState,
} from '../features/snapshots/snapshot-state';
import type { CombineFilesRequest } from '../features/split/combine-files-dialog';
import type { SplitFileRequest } from '../features/split/split-file-dialog';
import type { WalkthroughId } from '../features/walkthroughs/walkthroughs';
import type { KeybindingRuntime } from '../keybindings/dispatcher';
import type {
  ActionDescriptor,
  AppUpdateInfo,
  BackendNotification,
  ClipboardState,
  Connection,
  ContentMatchSummary,
  EntryId,
  EntrySummary,
  InterruptedTransfer,
  Location,
  NetworkConnectionPrefill,
  NetworkHosts,
  Operation,
  OperationConflict,
  OperationId,
  PaneId,
  PluginDescriptor,
  PluginId,
  RuntimeCapabilities,
  Settings,
  SshPromptRequest,
  SystemLocation,
  TabId,
  TabProjection,
  Volume,
  WorkspaceId,
  WorkspaceProjection,
  WorkspaceSummary,
  WorkspaceViewState,
} from '../models';
import type { TagSummary } from '../models/file-tags';
import type { CredentialStorage } from '../models/runtime-capabilities';
import type { ToolbarLayout } from '../models/toolbar-layout';
import type { ThemeSetting } from '../themes/theme-registry';
import type { RuntimeKind } from '../utilities/runtime';

/** Recursively readonly representation used by application-state snapshots. */
export type DeepReadonly<T> = T extends (...args: never[]) => unknown
  ? T
  : T extends readonly (infer Item)[]
    ? readonly DeepReadonly<Item>[]
    : T extends object
      ? { readonly [Key in keyof T]: DeepReadonly<T[Key]> }
      : T;

/** Runtime selection and capabilities discovered during bootstrap. */
export interface RuntimeState {
  readonly kind: RuntimeKind;
  readonly capabilities?: DeepReadonly<RuntimeCapabilities>;
}

/** A normalized directory snapshot whose entries are keyed by stable identifiers. */
export interface DirectoryState {
  readonly paneId: PaneId;
  readonly sessionId: string;
  readonly requestId: string;
  readonly revision: number;
  readonly writable: boolean;
  readonly entryIds: readonly EntryId[];
  readonly entriesById: Readonly<Partial<Record<EntryId, DeepReadonly<EntrySummary>>>>;
}

/** Authoritative workspace projection and separately cached directory snapshots. */
export interface WorkspaceState {
  readonly current?: DeepReadonly<WorkspaceProjection>;
  readonly directories: Readonly<Partial<Record<string, DirectoryState>>>;
}

/** File operations keyed by stable operation identifier. */
export interface OperationsState {
  readonly byId: Readonly<Partial<Record<OperationId, DeepReadonly<Operation>>>>;
}

/** Discovered plugins keyed by stable plugin identifier. */
export interface PluginsState {
  readonly byId: Readonly<Partial<Record<PluginId, DeepReadonly<PluginDescriptor>>>>;
}

/** Ordered user-visible notifications. */
export interface NotificationsState {
  readonly items: readonly DeepReadonly<BackendNotification>[];
}

/** Backend event-stream lifecycle. */
export interface ConnectionState {
  readonly status: 'connecting' | 'open' | 'reconnecting' | 'closed';
  readonly lastEventId?: number;
  readonly error?: string;
}

/** Uncommitted quick-filter keystroke text per tab key (`${paneId}:${tabId}`). */
export interface QuickFilterDraftsState {
  readonly byTabKey: Readonly<Partial<Record<string, string>>>;
}

/** Most recently closed tab per pane — depth-1 stack for `core.reopenClosedTab`. */
export interface ClosedTabStacksState {
  readonly byPaneId: Readonly<Partial<Record<PaneId, DeepReadonly<TabProjection>>>>;
}

/** Content-match summaries keyed by entry URI, cached from SSE batches for viewer pre-population. */
export interface ContentMatchesState {
  readonly byEntryUri: Readonly<
    Partial<Record<string, readonly DeepReadonly<ContentMatchSummary>[]>>
  >;
}

/**
 * The shell's modal dialogs and floating panels that are plain open/closed switches (ADR 0007
 * amendment, task 0420). Dialogs that carry a request payload stay with their controller.
 */
export type OverlayId =
  | 'about'
  | 'activity'
  | 'checksum'
  | 'commandPalette'
  | 'connectionsManager'
  | 'duplicates'
  | 'shortcutsHelp'
  | 'syncProfiles'
  | 'trash'
  | 'vault'
  | 'encryptedFolder'
  | 'walkthroughs';

export type OverlaysState = Readonly<Record<OverlayId, boolean>>;

/**
 * What this host and backend can do, probed once and read by the menus, the command registry and
 * the drag code (task 0420). The `*Checked` flags tell "not probed yet" from "probed, unavailable".
 */
export interface CapabilitiesState {
  readonly semanticAssistantAvailable: boolean;
  readonly knowledgeSearchAvailable: boolean;
  readonly knowledgeSearchChecked: boolean;
  readonly themesAvailable: boolean;
  readonly themesWorkspaceIndexed: boolean;
  readonly imageGenerationAvailable: boolean;
  readonly imageGenerationChecked: boolean;
  readonly openTerminalSupported: boolean;
  /** Whether this host can show a shell inside the window (task 0515). */
  readonly embeddedTerminalSupported: boolean;
  readonly platformContextMenuSupported: boolean;
  readonly nativeDragOutSupported: boolean;
  /** The runtime is the browser server: upload and download replace native drag (task 0527). */
  readonly browserTransferSupported: boolean;
  /** Where saved credentials are kept, shown in the connections manager (task 0522). */
  readonly credentialStorage: CredentialStorage;
  /** Passwords held for this session only that could be saved now. */
  readonly savableCredentials: number;
  /** Which pictures the web view decodes itself, probed at startup (task 0502). */
  readonly imageDecoding: ImageDecodeSupport;
}

/**
 * Dialog and menu requests: the data a dialog or popup needs while it is open. A key holding a
 * value means that dialog is showing; clearing it closes it. Requests that carry a promise resolver
 * (operation confirmation, permanent delete) stay with their controller, which owns the promise.
 */
export interface RequestsState {
  readonly savePlaylistRequest?: SavePlaylistRequest;
  readonly editImageMetadataRequest?: EditImageMetadataRequest;
  readonly compressComicsRequest?: ComicCompressionRequest;
  readonly changeAttributesRequest?: ChangeAttributesRequest;
  readonly convertGeoRequest?: ConvertGeoRequest;
  readonly imageBatchRequest?: ImageBatchRequest;
  readonly faviconController?: FaviconController;
  readonly pdfToolsRequest?: PdfToolsRequest;
  readonly audioTagsRequest?: AudioTagsRequest;
  readonly settingsTransferRequest?: SettingsTransferRequest;
  readonly lanShareRequest?: LanShareRequest;
  readonly shareMenuRequest?: ShareMenuRequest;
  readonly lanTransferRequest?: LanTransferRequest;
  readonly recipesRequest?: RecipesRequest;
  readonly rulesRequest?: RulesRequest;
  readonly splitFileRequest?: SplitFileRequest;
  readonly fileDiffRequest?: FileDiffRequest;
  readonly gitRequest?: GitRequest;
  readonly previousVersionsRequest?: PreviousVersionsDialogRequest;
  readonly shareLinkRequest?: ShareLinkDialogRequest;
  readonly combineFilesRequest?: CombineFilesRequest;
  readonly minifyGeoRequest?: MinifyGeoRequest;
  readonly saveSnapshotRequest?: SaveSnapshotRequest;
  readonly jsonlIndexRequest?: JsonlIndexRequest;
  readonly semanticEnrolmentRequest?: {
    readonly workspaceId: WorkspaceId;
    readonly location: Location;
  };
  readonly pendingConflict?: OperationConflict;
  /** The SSH login questions waiting for the person (keyboard-interactive, task 0505). */
  readonly sshPrompt?: SshPromptRequest;
  readonly closeTabConfirmation?: { readonly paneId: PaneId; readonly tabId: TabId };
  readonly contextMenu?: {
    readonly paneId: PaneId;
    readonly entries: readonly EntrySummary[];
    readonly x: number;
    readonly y: number;
  };
  readonly clipboardMessage?: string;
  /** The operation awaiting a go-ahead; its resolver stays with the shell. */
  readonly operationConfirmation?: OperationConfirmationRequest;
  /** The sources awaiting a permanent-delete confirmation; its resolver stays with the shell. */
  readonly permanentDelete?: readonly Location[];
}

/**
 * What the host and backend report about the environment: lists the shell loads once and the
 * sidebar, menus and dialogs read (task 0420).
 */
export interface EnvironmentState {
  readonly registeredActions: readonly ActionDescriptor[];
  readonly systemLocations: readonly SystemLocation[];
  readonly systemLocationsError?: string | undefined;
  readonly volumes: readonly Volume[];
  readonly volumesError?: string | undefined;
  /** Servers found on the local network (task 0541); `undefined` until the first answer. */
  readonly networkHosts?: NetworkHosts | undefined;
  /** A discovered server to pre-fill the next new connection with (task 0541). */
  readonly connectionPrefill?: NetworkConnectionPrefill | undefined;
  /** Native home-directory path, for expanding a leading `~` typed into an address bar. */
  readonly homeDirectory?: string | undefined;
  readonly connections: readonly Connection[];
  readonly workspaceSummaries: readonly WorkspaceSummary[];
  readonly workspaceError?: string | undefined;
  readonly workspaceActionError?: string | undefined;
  readonly fileTagSummary: readonly TagSummary[];
  /** `providerId:uri` keys of locations that failed to open, shown greyed until visited again. */
  readonly unavailableLocations: ReadonlySet<string>;
}

/** Live state of the long-running panels: find files, comparison, checksums, scans, notes. */
export interface PanelsState {
  readonly findFilesOpen: boolean;
  readonly findFilesRoot?: Location | undefined;
  readonly findFilesSearchId?: string | undefined;
  readonly findFilesError?: string | undefined;
  readonly comparisonState: ComparisonState;
  readonly checksumState: ChecksumState;
  readonly duplicateState: DuplicateState;
  readonly snapshotState: SnapshotPanelState;
  readonly linkDoctorState: LinkDoctorState;
  readonly photoAnnotationState: PhotoAnnotationState;
  readonly photoWriteBackState: PhotoWriteBackState;
  readonly musicDuplicatesState: MusicDuplicatesState;
  readonly notesState: NotesState;
  readonly imageMapState: ImageMapState;
  /** The operations centre: running and finished operations, failures and dismissals. */
  readonly operations: OperationCentreState;
  /** Finished operations the person dismissed from the centre (persisted by the shell). */
  readonly dismissedOperationIds: ReadonlySet<OperationId>;
  /** Failed operations whose low-space dialog was already answered. */
  readonly answeredSpaceShortfalls: ReadonlySet<OperationId>;
  readonly interruptedTransfers: readonly InterruptedTransfer[];
  readonly interruptedTransferBusyId?: OperationId | undefined;
  readonly interruptedTransferError?: string | undefined;
}

/**
 * Shell chrome and settings-derived values more than one module reads: the theme, the loaded
 * settings, the settings dialog, the toolbar, the directory tree sidebar and the drag session.
 */
export interface ShellUiState {
  /** The loaded workspace projection; `undefined` until the first load. */
  readonly workspace?: WorkspaceProjection | undefined;
  readonly theme: ThemeSetting;
  readonly currentSettings?: Settings | undefined;
  readonly settingsDialogOpen: boolean;
  readonly settingsInitialSection: SettingsSection;
  readonly toolbarOverflowOpen: boolean;
  /** The user's saved toolbar layout; `undefined` while the shipped default applies. */
  readonly toolbarLayout?: ToolbarLayout | undefined;
  /** Inline action count while the custom toolbar fits; `undefined` shows every action. */
  readonly toolbarVisibleCount?: number | undefined;
  readonly semanticInstallation?:
    | { readonly state: 'installing' | 'succeeded' | 'failed'; readonly message: string }
    | undefined;
  readonly availableAppUpdate?: AppUpdateInfo | undefined;
  /** The running build's version as reported by the host; `package.json` is only a fallback. */
  readonly appVersion?: string | undefined;
  readonly walkthroughInvitationVisible: boolean;
  readonly selectedWalkthrough: WalkthroughId;
  readonly semanticEnrolmentReturnToAsk: boolean;
  readonly installedIconThemeId?: string | undefined;
  readonly keybindingRuntime: KeybindingRuntime;
  readonly runtimeKind: RuntimeKind;
  readonly loadedEntryFormatSettings: EntryFormatSettings;
  readonly currentEntryFormatSettings: EntryFormatSettings;
  readonly platform: SelectionPlatform;
  readonly runtimeCapabilities?: RuntimeCapabilities | undefined;
  readonly nativeDropInProgress: boolean;
  readonly draggedLocations: readonly Location[];
  readonly treeSidebarOpen: boolean;
  readonly treeState: TreeChildrenState;
  readonly treeRootLocation?: Location | undefined;
  readonly treeSyncedLocationUri?: string | undefined;
}

/** Complete readonly frontend application snapshot. */
export interface AppState {
  readonly runtime: RuntimeState;
  /** In-application copy/cut references; never the system clipboard contents. */
  readonly clipboard: ClipboardState;
  readonly baskets: Readonly<Record<string, BasketState>>;
  readonly workspace: WorkspaceState;
  readonly workspaceView: DeepReadonly<WorkspaceViewState> | undefined;
  readonly operations: OperationsState;
  readonly plugins: PluginsState;
  readonly notifications: NotificationsState;
  readonly connection: ConnectionState;
  readonly quickFilterDrafts: QuickFilterDraftsState;
  readonly closedTabStacks: ClosedTabStacksState;
  readonly contentMatches: ContentMatchesState;
  /** Which shell overlays are open. */
  readonly overlays: OverlaysState;
  /** Shell chrome and settings-derived values. */
  readonly ui: ShellUiState;
  /** Lists the host and backend report about the environment. */
  readonly environment: EnvironmentState;
  /** Long-running panels' live state. */
  readonly panels: PanelsState;
  /** Open dialogs' request payloads. */
  readonly requests: RequestsState;
  /** Probed host and backend capabilities. */
  readonly capabilities: CapabilitiesState;
  /** Audio queue and transport state (task 0262). */
  readonly player: PlayerState;
}

/** Creates the deterministic state used before backend data is received. */
export function createInitialAppState(kind: RuntimeKind): AppState {
  return {
    runtime: { kind },
    clipboard: { locations: [] },
    baskets: {},
    workspace: { directories: {} },
    workspaceView: undefined,
    operations: { byId: {} },
    plugins: { byId: {} },
    notifications: { items: [] },
    connection: { status: 'closed' },
    quickFilterDrafts: { byTabKey: {} },
    closedTabStacks: { byPaneId: {} },
    contentMatches: { byEntryUri: {} },
    overlays: {
      about: false,
      activity: false,
      checksum: false,
      commandPalette: false,
      trash: false,
      vault: false,
      encryptedFolder: false,
      connectionsManager: false,
      duplicates: false,
      shortcutsHelp: false,
      syncProfiles: false,
      walkthroughs: false,
    },
    environment: {
      registeredActions: [],
      systemLocations: [],
      volumes: [],
      connections: [],
      workspaceSummaries: [],
      fileTagSummary: [],
      unavailableLocations: new Set(),
    },
    panels: {
      findFilesOpen: false,
      comparisonState: initialComparisonState(),
      checksumState: initialChecksumState(),
      duplicateState: initialDuplicateState(),
      snapshotState: INITIAL_SNAPSHOT_PANEL_STATE,
      linkDoctorState: INITIAL_LINK_DOCTOR_STATE,
      photoAnnotationState: INITIAL_PHOTO_ANNOTATION_STATE,
      photoWriteBackState: INITIAL_PHOTO_WRITE_BACK_STATE,
      musicDuplicatesState: INITIAL_MUSIC_DUPLICATES_STATE,
      notesState: INITIAL_NOTES_STATE,
      imageMapState: INITIAL_IMAGE_MAP_STATE,
      operations: createOperationsState(),
      dismissedOperationIds: new Set(),
      answeredSpaceShortfalls: new Set(),
      interruptedTransfers: [],
    },
    ui: {
      theme: 'auto',
      settingsDialogOpen: false,
      settingsInitialSection: 'appearance',
      toolbarOverflowOpen: false,
      walkthroughInvitationVisible: false,
      selectedWalkthrough: 'basics',
      semanticEnrolmentReturnToAsk: false,
      keybindingRuntime: 'browser',
      runtimeKind: kind,
      loadedEntryFormatSettings: DEFAULT_ENTRY_FORMAT_SETTINGS,
      currentEntryFormatSettings: DEFAULT_ENTRY_FORMAT_SETTINGS,
      platform: 'unknown',
      nativeDropInProgress: false,
      draggedLocations: [],
      treeSidebarOpen: false,
      treeState: createTreeChildrenState(),
    },
    requests: {},
    capabilities: {
      semanticAssistantAvailable: false,
      knowledgeSearchAvailable: false,
      knowledgeSearchChecked: false,
      themesAvailable: false,
      themesWorkspaceIndexed: false,
      imageGenerationAvailable: false,
      imageGenerationChecked: false,
      openTerminalSupported: false,
      embeddedTerminalSupported: false,
      platformContextMenuSupported: false,
      nativeDragOutSupported: false,
      browserTransferSupported: false,
      credentialStorage: 'session',
      savableCredentials: 0,
      imageDecoding: NO_IMAGE_DECODE_SUPPORT,
    },
    player: createInitialPlayerState(),
  };
}
