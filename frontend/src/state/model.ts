import type { ChangeAttributesRequest } from '../features/attributes/change-attributes-dialog';
import type { BasketState } from '../features/basket/basket';
import type { ChecksumState, DuplicateState } from '../features/checksums/checksum-state';
import { initialChecksumState, initialDuplicateState } from '../features/checksums/checksum-state';
import {
  type ComparisonState,
  initialComparisonState,
} from '../features/comparison/comparison-state';
import type { FileDiffRequest } from '../features/file-diff/file-diff-dialog';
import type { ConvertGeoRequest } from '../features/geo/convert-geo-dialog';
import type { MinifyGeoRequest } from '../features/geo/minify-geo-dialog';
import type { EditImageMetadataRequest } from '../features/image-metadata/edit-image-metadata-dialog';
import {
  INITIAL_LINK_DOCTOR_STATE,
  type LinkDoctorState,
} from '../features/link-doctor/link-doctor-state';
import {
  INITIAL_MUSIC_DUPLICATES_STATE,
  type MusicDuplicatesState,
} from '../features/music-duplicates/music-duplicates-state';
import { INITIAL_NOTES_STATE, type NotesState } from '../features/notes/notes-state';
import { createInitialPlayerState, type PlayerState } from '../features/player/player-state';
import type { SavePlaylistRequest } from '../features/playlist/save-playlist-dialog';
import type { SaveSnapshotRequest } from '../features/snapshots/save-snapshot-dialog';
import {
  INITIAL_SNAPSHOT_PANEL_STATE,
  type SnapshotPanelState,
} from '../features/snapshots/snapshot-state';
import type { CombineFilesRequest } from '../features/split/combine-files-dialog';
import type { SplitFileRequest } from '../features/split/split-file-dialog';
import type {
  ActionDescriptor,
  BackendNotification,
  ClipboardState,
  Connection,
  ContentMatchSummary,
  EntryId,
  EntrySummary,
  InterruptedTransfer,
  Location,
  Operation,
  OperationConflict,
  OperationId,
  PaneId,
  PluginDescriptor,
  PluginId,
  RuntimeCapabilities,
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
 * amendment, task 0416). Dialogs that carry a request payload stay with their controller.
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
  | 'walkthroughs';

export type OverlaysState = Readonly<Record<OverlayId, boolean>>;

/**
 * What this host and backend can do, probed once and read by the menus, the command registry and
 * the drag code (task 0416). The `*Checked` flags tell "not probed yet" from "probed, unavailable".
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
  readonly platformContextMenuSupported: boolean;
  readonly nativeDragOutSupported: boolean;
}

/**
 * Dialog and menu requests: the data a dialog or popup needs while it is open. A key holding a
 * value means that dialog is showing; clearing it closes it. Requests that carry a promise resolver
 * (operation confirmation, permanent delete) stay with their controller, which owns the promise.
 */
export interface RequestsState {
  readonly savePlaylistRequest?: SavePlaylistRequest;
  readonly editImageMetadataRequest?: EditImageMetadataRequest;
  readonly changeAttributesRequest?: ChangeAttributesRequest;
  readonly convertGeoRequest?: ConvertGeoRequest;
  readonly splitFileRequest?: SplitFileRequest;
  readonly fileDiffRequest?: FileDiffRequest;
  readonly combineFilesRequest?: CombineFilesRequest;
  readonly minifyGeoRequest?: MinifyGeoRequest;
  readonly saveSnapshotRequest?: SaveSnapshotRequest;
  readonly semanticEnrolmentRequest?: {
    readonly workspaceId: WorkspaceId;
    readonly location: Location;
  };
  readonly pendingConflict?: OperationConflict;
  readonly closeTabConfirmation?: { readonly paneId: PaneId; readonly tabId: TabId };
  readonly contextMenu?: {
    readonly paneId: PaneId;
    readonly entries: readonly EntrySummary[];
    readonly x: number;
    readonly y: number;
  };
  readonly clipboardMessage?: string;
}

/**
 * What the host and backend report about the environment: lists the shell loads once and the
 * sidebar, menus and dialogs read (task 0416).
 */
export interface EnvironmentState {
  readonly registeredActions: readonly ActionDescriptor[];
  readonly systemLocations: readonly SystemLocation[];
  readonly systemLocationsError?: string | undefined;
  readonly volumes: readonly Volume[];
  readonly volumesError?: string | undefined;
  /** Native home-directory path, for expanding a leading `~` typed into an address bar. */
  readonly homeDirectory?: string | undefined;
  readonly connections: readonly Connection[];
  readonly workspaceSummaries: readonly WorkspaceSummary[];
  readonly workspaceError?: string | undefined;
  readonly workspaceActionError?: string | undefined;
  readonly fileTagSummary: readonly TagSummary[];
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
  readonly musicDuplicatesState: MusicDuplicatesState;
  readonly notesState: NotesState;
  readonly interruptedTransfers: readonly InterruptedTransfer[];
  readonly interruptedTransferBusyId?: OperationId | undefined;
  readonly interruptedTransferError?: string | undefined;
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
    },
    panels: {
      findFilesOpen: false,
      comparisonState: initialComparisonState(),
      checksumState: initialChecksumState(),
      duplicateState: initialDuplicateState(),
      snapshotState: INITIAL_SNAPSHOT_PANEL_STATE,
      linkDoctorState: INITIAL_LINK_DOCTOR_STATE,
      musicDuplicatesState: INITIAL_MUSIC_DUPLICATES_STATE,
      notesState: INITIAL_NOTES_STATE,
      interruptedTransfers: [],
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
      platformContextMenuSupported: false,
      nativeDragOutSupported: false,
    },
    player: createInitialPlayerState(),
  };
}
