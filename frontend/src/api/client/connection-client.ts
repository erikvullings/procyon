import type {
  AppUpdateCheck,
  AppUpdateCheckOptions,
  AppUpdateProgress,
  BackendEvent,
  DiagnosticsResult,
  FileTemplateEntry,
  FrontendDiagnostic,
  LaunchReveal,
  Location,
  NetworkHosts,
  RuntimeCapabilities,
  Settings,
  ShellIntegration,
  ShellIntegrationStatus,
  SystemLocation,
  TrashItem,
  Unsubscribe,
  Volume,
  WorkspaceId,
  WorkspaceProjection,
} from '../../models';
import type { NameIndex, NameIndexChoice } from '../../models/name-index';
import type { EventStreamStatusObservable } from '../events/event-stream';
import type { NativeDragEvent, NativeFileDrop, OpenWithApplication } from './client-types';

/**
 * Transport, host-lifecycle, platform and event-stream concerns (spec §12).
 */
/** One thing that was on the clipboard, as the host recorded it. */
export type RecordedClipboard = { readonly id: number; readonly capturedAt: number } & (
  | { readonly kind: 'text'; readonly text: string }
  | { readonly kind: 'image'; readonly png: string }
  | { readonly kind: 'files'; readonly names: readonly string[] }
);

export interface ClipboardSnapshot {
  readonly revision: number;
  /** The first entry is what the clipboard holds now. */
  readonly current: boolean;
  readonly entries: readonly RecordedClipboard[];
}

export interface ConnectionClient {
  checkForAppUpdate(signal?: AbortSignal, options?: AppUpdateCheckOptions): Promise<AppUpdateCheck>;

  disconnect(): void;

  /** Version of the running desktop app, or `undefined` outside the desktop host. */
  getAppVersion(signal?: AbortSignal): Promise<string | undefined>;

  /** Diagnostics view for troubleshooting and bug reports (spec §30). */
  getDiagnostics(signal?: AbortSignal): Promise<DiagnosticsResult>;

  /** The current user's home directory as a native path, for expanding a leading `~` typed
   * into an address bar. `undefined` where the host can't determine one (e.g. networked/browser
   * hosting). */
  getHomeDirectory(signal?: AbortSignal): Promise<string | undefined>;

  /** Expands a leading `%NAME%` environment reference (`%TEMP%\work`) typed into an address bar.
   * Text without one, or with an unknown variable, comes back unchanged; hosts without a
   * meaningful environment (networked/browser hosting) always return it unchanged. */
  expandEnvironmentPath(path: string, signal?: AbortSignal): Promise<string>;

  getRuntimeCapabilities(signal?: AbortSignal): Promise<RuntimeCapabilities>;

  /** Saves the passwords held for this session only, once a store can be reached (task 0522). */
  saveSessionCredentials(signal?: AbortSignal): Promise<RuntimeCapabilities>;

  getSettings(signal?: AbortSignal): Promise<Settings>;

  /** Templates for "New file from template" across app, folder and plugin sources (task 0312). */
  listFileTemplates(signal?: AbortSignal): Promise<FileTemplateEntry[]>;

  getSystemLocations(signal?: AbortSignal): Promise<SystemLocation[]>;

  getVolumes(signal?: AbortSignal): Promise<Volume[]>;

  /** Ejects a volume listed as `ejectable` (task 0496). */
  ejectVolume(location: Location, signal?: AbortSignal): Promise<void>;

  /** Procyon's own file name index (task 0564). */
  getNameIndex(signal?: AbortSignal): Promise<NameIndex>;
  /** Chooses what it covers; no folders turns it off and deletes it. */
  configureNameIndex(choice: NameIndexChoice, signal?: AbortSignal): Promise<NameIndex>;

  /** What is in the system trash, newest first; empty where the host cannot browse it. */
  getTrash(signal?: AbortSignal): Promise<TrashItem[]>;

  restoreTrashItems(ids: readonly string[], signal?: AbortSignal): Promise<void>;

  /** Permanently deletes the named trash items. */
  purgeTrashItems(ids: readonly string[], signal?: AbortSignal): Promise<{ removed: number }>;

  /** Servers found on the local network; starts or stops the browse to match the setting (task 0541). */
  getNetworkHosts(signal?: AbortSignal): Promise<NetworkHosts>;

  /** Opens a discovered SMB host in the operating system's file browser (task 0541). */
  mountNetworkHost(host: string, signal?: AbortSignal): Promise<void>;

  /** Downloads, verifies, installs, and restarts into the most recently checked update. */
  installAppUpdate(
    onProgress?: (progress: AppUpdateProgress) => void,
    signal?: AbortSignal,
  ): Promise<void>;

  /** Desktop-only Launch Services applications for a local file's Open With submenu. */
  listOpenWithApplications(location: Location): Promise<OpenWithApplication[]>;

  onResynchronise(listener: () => void): Unsubscribe;

  /** Opens a user-confirmed external URL in the host's default browser. */
  openExternalUrl(url: string): Promise<void>;

  /** Opens the F3 viewer for one file in its own OS window; `payload` is the URL-safe viewer
   * request token. Desktop-only: the browser host opens a popup of the same page instead. */
  openViewerWindow?(payload: string, title: string): Promise<void>;

  openWithAnyApplication(location: Location): Promise<void>;

  openWithApplication(location: Location, applicationPath: string): Promise<void>;

  /** Opens a new OS window on its own private, disposable workspace forked from
   * `sourceWorkspaceId`'s current shape - or the hardcoded default shape if omitted, when there is
   * no named workspace to fork from yet (ephemeral per-window workspaces spec follow-up).
   * Desktop-only, like {@link quit}: the browser/HTTP host has no window concept. */
  openWorkspaceWindow?(sourceWorkspaceId?: WorkspaceId): Promise<void>;

  /** Closes the desktop window (Alt+F4, task 0128). Only implemented on the Tauri host. */
  quit?(): Promise<void>;

  /** Local files referenced on the operating system clipboard (e.g. copied in Finder or
   * Explorer); empty when there are none or the host has no OS file clipboard. */
  readOsClipboardFiles(signal?: AbortSignal): Promise<Location[]>;

  /** The host records what is copied while the app runs (desktop only, in memory). */
  readonly watchesClipboard: boolean;
  /**
   * The recorded entries, newest first, or `null` when `revision` is current. `reread` records
   * what the clipboard holds even if it was cleared from the history.
   */
  readClipboardHistory(
    revision?: number,
    reread?: boolean,
    signal?: AbortSignal,
  ): Promise<ClipboardSnapshot | null>;
  clearClipboardHistory(signal?: AbortSignal): Promise<void>;

  /** Retains a redacted frontend error in the host diagnostics buffer (task 0224). */
  recordFrontendDiagnostic(error: FrontendDiagnostic, signal?: AbortSignal): Promise<void>;

  /** Checks the host's signed update endpoint: stable, or stable plus beta releases. */
  /** Deletes settings, workspaces, semantic index data, logs and caches after the app quits. */
  removeApplicationData(): Promise<void>;

  /** Writes an ephemeral (per-window) workspace's current tabs/panes/layout back into
   * `targetWorkspaceId`, or - if omitted - the named workspace it was forked from, creating one
   * if it was seeded from the hardcoded default and has no source yet (ephemeral per-window
   * workspaces spec follow-up). `targetWorkspaceId` lets the workspace switcher's per-row
   * "Update" button replace any saved workspace's content with the current session's tabs,
   * keeping that workspace's own name. Returns the target named workspace, not the ephemeral
   * one. Desktop-only, like {@link openWorkspaceWindow}. */
  resyncWorkspace?(
    ephemeralWorkspaceId: WorkspaceId,
    targetWorkspaceId?: WorkspaceId,
  ): Promise<WorkspaceProjection>;

  /** Opens the native Services (macOS) or Send To (Windows) submenu for a local selection. */
  showPlatformContextMenu(locations: readonly Location[], signal?: AbortSignal): Promise<void>;

  /** Starts an OS file-reference drag from the desktop host. */
  startNativeDrag(locations: readonly Location[], signal?: AbortSignal): Promise<void>;

  subscribe(listener: (event: BackendEvent) => void): Promise<Unsubscribe>;

  /** Subscribes to Finder/Explorer file drops over the desktop window. */
  subscribeNativeFileDrops(
    listener: (drop: NativeFileDrop) => void,
    /** Hears where the drag is before it drops. */
    onDrag?: (event: NativeDragEvent) => void,
  ): Promise<Unsubscribe>;

  /** Fires when the desktop host opened tabs for a launch (command line, "Open With",
   * `procyon://`). Never fires in a browser. */
  subscribeLaunches(listener: () => void): Promise<Unsubscribe>;

  /** The entries a launch wants the cursor on in `workspaceId`, handed out once. */
  takeLaunchReveals(workspaceId: WorkspaceId): Promise<readonly LaunchReveal[]>;

  /** The operating-system hooks this host can switch on; none in a browser. */
  getShellIntegrations(): Promise<readonly ShellIntegrationStatus[]>;

  /** Switches one on or off and returns the resulting state of all of them. */
  setShellIntegration(
    integration: ShellIntegration,
    enabled: boolean,
  ): Promise<readonly ShellIntegrationStatus[]>;

  updateSettings(settings: Settings, signal?: AbortSignal): Promise<Settings>;

  /** Publishes local files on the operating system clipboard as file references, so they paste
   * in Finder or Explorer. Resolves `false`, leaving the OS clipboard untouched, when the host
   * has no OS file clipboard (`RuntimeCapabilities.osFileClipboard`) or any entry is not a local
   * file. Always a copy on the OS side: cut/move semantics stay inside Procyon. */
  writeOsClipboardFiles(locations: readonly Location[], signal?: AbortSignal): Promise<boolean>;

  readonly connection: EventStreamStatusObservable;

  readonly supportsAppUpdates: boolean;

  readonly supportsAppDataRemoval: boolean;
}
