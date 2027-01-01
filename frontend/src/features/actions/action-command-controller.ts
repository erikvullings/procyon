import type { PluginClient } from '../../api/client/plugin-client.ts';
import type { WorkspaceClient } from '../../api/client/workspace-client.ts';
import { t } from '../../i18n';
import type {
  ActionDescriptor,
  ActionInvocationContext,
  EntryId,
  EntrySummary,
  Location,
  PaneId,
  PluginDescriptor,
  Settings,
  WorkspaceProjection,
} from '../../models';
import type { ClipboardState } from '../clipboard/clipboard';
import { clearClipboard } from '../clipboard/clipboard';
import {
  type CopySelectionActionId,
  copySelectionToClipboard,
  isCopySelectionAction,
} from '../clipboard/copy-selection-actions';
import type { CommandAvailabilityContext } from '../commands/availability';
import { evaluateActionAvailability, svgoRequiresLocalFile } from '../commands/availability';
import type { ArchiveCreateRequest } from '../dialogs/dialog-ui-controller';
import {
  LOCK_VAULT_ACTION_ID,
  UNLOCK_VAULT_ACTION_ID,
  vaultMenuTarget,
} from '../encrypted-folders/vault-menu';
import type { GitRepositoryLoader } from '../git/git-repository-loader';
import { archiveRootForEntry } from '../navigation/archive-location';
import type { NavigationController, PaneDirectoryView } from '../navigation/navigation';
import type { OperationsController } from '../operations/operations-controller';
import { canUseSystemTrash } from '../operations/system-trash';
import { isParentEntry } from '../panes/parent-entry';
import type { SelectionAction, SelectionState } from '../selection/selection';
import type { ToolId } from '../tools/tools-controller';
import { downloadAndReload, needsDownloadConfirmation, placeholdersIn } from './download-now';
import { freeableCopiesIn, freeLocalCopiesAndReload } from './free-local-space';
import { keepDownloadedAndReload, oneDriveFilesIn } from './keep-downloaded';

/** Context required by ActionCommandController for state access and dependencies. */
/** Pane selection actions the palette applies locally instead of invoking on the backend. */
const PALETTE_SELECTION_ACTIONS: Readonly<Record<string, SelectionAction>> = {
  'core.selectAll': { type: 'selectAll' },
  'core.invertSelection': { type: 'invert' },
  'core.clearSelection': { type: 'clear' },
};

/** The live values the action command controller reads; read through `state()` at the moment of use. */
export interface ActionCommandControllerState {
  // State getters
  readonly commandPaletteOpen: boolean;
  readonly contextMenu:
    | {
        readonly paneId: PaneId;
        readonly entries: readonly EntrySummary[];
        readonly x: number;
        readonly y: number;
      }
    | undefined;
  readonly commandPaletteRecency: Map<string, number>;
  // Dependencies
  readonly activeDirectory: { paneId: PaneId; location: Location } | undefined;
  readonly selections: Map<string, SelectionState>;
  readonly directories: Map<string, PaneDirectoryView>;
  readonly currentSettings: Settings | undefined;
  readonly client: PluginClient & WorkspaceClient;
  readonly registeredActions: readonly ActionDescriptor[];
  readonly plugins: readonly PluginDescriptor[];
  readonly workspace: WorkspaceProjection | undefined;
  readonly navigation: NavigationController;
  readonly opsController: OperationsController;
  readonly getSelectedEntries: (
    selection: SelectionState | undefined,
    entries: readonly EntrySummary[],
  ) => readonly EntrySummary[];
  readonly clipboard: ClipboardState;
  readonly openTerminalSupported: boolean;
  readonly browserTransferSupported: boolean;
  /** Tells whether the folder shown is in a git working tree (task 0526). */
  readonly gitRepositoryLoader?: GitRepositoryLoader;
}

export interface ActionCommandControllerContext {
  state(): ActionCommandControllerState;

  // State setters
  setCommandPaletteOpen(open: boolean): void;
  setContextMenu(
    menu:
      | {
          readonly paneId: PaneId;
          readonly entries: readonly EntrySummary[];
          readonly x: number;
          readonly y: number;
        }
      | undefined,
  ): void;

  getActiveTabKey(paneId: PaneId): string;
  /** Applies a selection action to a pane through its own reducer path; false when the pane has
   * no rendered content to dispatch to. */
  dispatchSelectionAction(paneId: PaneId, action: SelectionAction): boolean;
  openPluginPane(
    paneId: PaneId,
    plugin: PluginDescriptor,
    actionId: string,
    entry: EntrySummary,
  ): 'opened' | 'blocked' | 'unavailable';
  /** `locations` chosen in a pane plus the RAW files its RAW+JPEG tiles stand for (task 0518). */
  withPartners?(paneId: PaneId, locations: readonly Location[]): readonly Location[];
  prepareFileOperationEntries?(
    paneId: PaneId,
    entries: readonly EntrySummary[],
  ): Promise<readonly EntrySummary[] | undefined>;
  replaceClipboard(next?: ClipboardState): void;
  /** The clipboard a paste uses, including newer file references from the system file manager
   * (task 0247). Defaults to {@link getClipboard}. */
  resolvePasteClipboard?(): Promise<ClipboardState>;
  toast(options: { text: string }): void;
  openCreateDirectory(location?: import('../../models').Location): void;
  openNewFromTemplate(location?: import('../../models').Location): void;
  setArchiveCreateRequest(request: ArchiveCreateRequest): void;
  /** Opens the colour-tag picker for the selection (task 0330). */
  openColorTagsDialog(entries: readonly EntrySummary[]): void;
  openFinderTagsDialog(
    request: import('../dialogs/dialog-ui-controller').FinderTagsDialogRequest,
  ): void;
  openTerminalPickerDialog(
    request: import('../dialogs/dialog-ui-controller').TerminalPickerDialogRequest,
  ): void;
  openSpotlightCommentDialog(
    request: import('../dialogs/dialog-ui-controller').SpotlightCommentDialogRequest,
  ): void;
  openDownloadConfirmDialog(
    request: import('../dialogs/dialog-ui-controller').DownloadConfirmRequest,
  ): void;
  /** Starts a checksum job over the active pane's selection (task 0077). */
  calculateChecksums(): void;
  /** Starts a duplicate scan rooted at the active pane's directory (task 0077). */
  findDuplicates(): void;
  /** Opens a disk-usage treemap tab for the active local directory. */
  openDiskUsage(): void;
  /** Runs a frontend-only `client.*` action registered by the shell (for example the audio
   * player); returns whether the action id was handled. */
  invokeClientAction?(actionId: string, invocation: ActionInvocationContext): boolean;
  /** Opens the Properties dialog for the active pane's selection (task 0140). */
  openPropertiesForActivePane(): void;
  /** Opens the Multi-Rename Tool for the active pane's selection. */
  openMultiRenameForActivePane(): void;
  toggleBranchView(): void;
  openDocumentHub(): void;
  toggleSyncBrowsing(): void;
  /** Opens representative key passages and generation controls for one file. */
  openDocumentSummary?(paneId: PaneId, entry: EntrySummary): void;
  /** Opens Ask or the active folder's semantic enrolment prompt. */
  openSemanticAssistant(): void;
  openChat(): void;
  /** Opens the settings dialog, so the command palette can reach it. */
  openSettings?(): void;
  openVault?(): void;
  /** Opens the Trash view (task 0496). */
  openTrash?(): void;
  openEncryptedFolder?(): void;
  /** Asks to unlock the vault kept in `folder`, then shows it in the pane. */
  unlockVault?(paneId: PaneId, folder: Location): void;
  lockVault?(location: Location): void;
  /** Opens the image generation pane (task 0325). */
  openImage?(): void;
  /** Opens search-only Structured Knowledge Search (task 0206). */
  openKnowledgeSearch(): void;
  openThemes(): void;
  openTools?(tool?: ToolId): void;
  openNotesView?(): void;
  /** Scans `entry`'s well-known related-file locations and opens the review checklist before
   * anything is deleted (task 0148's macOS application uninstaller). */
  uninstallApplication(paneId: PaneId, entry: EntrySummary): void;
  /**
   * Browser-host upload and download (task 0527). Returns whether `actionId` is one of them, so
   * the dispatcher knows the action was handled.
   */
  runWiredAction?(
    actionId: string,
    directory: Location | undefined,
    entries: readonly EntrySummary[],
  ): boolean;
  /** Sums a folder's size recursively and shows it in the folder's Size cell. */
  calculateFolderSize(paneId: PaneId, entry: EntrySummary): void;
  /** Opens the entry in the gallery lightbox (Shift+F3). */
  openLightbox(paneId: PaneId, entry?: EntrySummary): void;
  /** Starts the pane's F2 rename flow (inline, or multi-rename for several entries). */
  requestRename?(paneId: PaneId, entryIds: readonly EntryId[]): void;
  /** Opens the pane's breadcrumb path editor. */
  requestLocationEdit?(paneId: PaneId): void;
  /** Opens the Create link dialog for `target`, creating the link in `destination` (task 0168). */
  openCreateLink?(target: Location, destination: Location): void;
  /** Toggles the directory-tree sidebar (task 0139). */
  toggleDirectoryTree(): void;
  /** Toggles the Operations Centre panel. */
  toggleOperationCentre(): void;
  redraw(): void;
}

/** Controller interface for action and command invocation. */
export interface ActionCommandController {
  /**
   * Gets the current action invocation context based on the active pane and selections.
   */
  actionContext(): ActionInvocationContext;

  /**
   * Gets the command availability context for evaluating which actions are available.
   */
  commandAvailabilityContext(
    selectedEntries?: readonly EntrySummary[],
    paneId?: PaneId,
  ): CommandAvailabilityContext;

  /**
   * Builds platform-specific parameters (e.g., `{ uri }`) for certain core actions.
   */
  platformActionParameters(
    actionId: string,
    selectedEntries: readonly EntrySummary[],
    directoryLocation: Location | undefined,
  ): { uri: string } | undefined;

  /**
   * Invokes an action by ID, updating recency and handling errors.
   */
  invokeActionById(actionId: string, parameters: unknown, context: ActionInvocationContext): void;

  /**
   * Invokes an action from the command palette, with special handling for favorites, copy, etc.
   */
  invokePaletteAction(
    action: ActionDescriptor,
    parameters?: unknown,
    context?: ActionInvocationContext,
  ): void;

  /**
   * Opens the context menu at the given position for the specified entries.
   */
  openContextMenu(paneId: PaneId, entries: readonly EntrySummary[], x: number, y: number): void;

  /**
   * Invokes an action from the context menu, with special handling for paste, refresh, etc.
   */
  invokeContextMenuAction(actionId: string): void;
}

const FILE_OPERATION_ACTION_IDS: ReadonlySet<string> = new Set([
  'core.copy',
  'core.move',
  'core.trash',
  'core.delete',
]);

/**
 * Factory function to create an ActionCommandController.
 */
export function createActionCommandController(
  context: ActionCommandControllerContext,
): ActionCommandController {
  function reportActionError(error: unknown): void {
    const message =
      error instanceof Error
        ? error.message
        : typeof error === 'string'
          ? error
          : t('action', 'unableToRun');
    context.toast({ text: message });
    context.redraw();
  }

  function actionContext(): ActionInvocationContext {
    const active = context.state().activeDirectory;
    const selection =
      active === undefined
        ? undefined
        : context.state().selections.get(context.getActiveTabKey(active.paneId));
    const selectedEntryIds = (selection?.selectedEntryIds ?? []).filter(
      (entryId) => !isParentEntry(entryId),
    );
    return {
      ...(active === undefined ? {} : { paneId: active.paneId }),
      ...(selectedEntryIds.length === 0 ? {} : { selectedEntryIds }),
      ...(selection?.cursorEntryId === undefined ? {} : { cursorEntryId: selection.cursorEntryId }),
    };
  }

  function commandAvailabilityContext(
    selectedEntries?: readonly EntrySummary[],
    paneId?: PaneId,
  ): CommandAvailabilityContext {
    const active = context.state().activeDirectory;
    const effectivePaneId = paneId ?? active?.paneId;
    const effectiveKey =
      effectivePaneId === undefined ? undefined : context.getActiveTabKey(effectivePaneId);
    const effectiveEntries =
      selectedEntries ??
      (effectiveKey === undefined
        ? []
        : context
            .state()
            .getSelectedEntries(
              context.state().selections.get(effectiveKey),
              context.state().directories.get(effectiveKey)?.entries ?? [],
            ));
    const directory =
      effectiveKey === undefined ? undefined : context.state().directories.get(effectiveKey);
    const cursorId =
      effectiveKey === undefined
        ? undefined
        : context.state().selections.get(effectiveKey)?.cursorEntryId;
    const cursorEntry = directory?.entries.find((entry) => entry.id === cursorId);
    return {
      selectedEntries: effectiveEntries,
      ...(cursorEntry === undefined ? {} : { cursorEntry }),
      plugins: context.state().plugins,
      locationWritable: directory?.writable === true,
      clipboardHasEntries: context.state().clipboard.locations.length > 0,
      openTerminalSupported: context.state().openTerminalSupported,
      inGitRepository:
        directory?.location !== undefined &&
        context.state().gitRepositoryLoader?.repository(directory.location) !== undefined,
      browserTransferSupported: context.state().browserTransferSupported,
    };
  }

  function platformActionParameters(
    actionId: string,
    selectedEntries: readonly EntrySummary[],
    directoryLocation: Location | undefined,
  ): { uri: string } | undefined {
    if (
      actionId === 'core.open' ||
      actionId === 'core.view' ||
      actionId === 'core.edit' ||
      actionId === 'core.openWith' ||
      actionId === 'core.quickLook' ||
      actionId === 'core.revealInSystemFileManager'
    ) {
      const entry = selectedEntries[0];
      return entry === undefined ? undefined : { uri: entry.location.uri };
    }
    if (actionId === 'core.openTerminal' || actionId === 'core.openTerminalWith') {
      return directoryLocation === undefined ? undefined : { uri: directoryLocation.uri };
    }
    return undefined;
  }

  function invokeActionById(
    actionId: string,
    parameters: unknown,
    actionContext: ActionInvocationContext,
  ): void {
    const panelPlugin = context
      .state()
      .plugins.find((plugin) => plugin.spaPanel?.actionId === actionId);
    if (panelPlugin?.spaPanel !== undefined) {
      const panel = panelPlugin.spaPanel;
      const paneId = actionContext.paneId;
      const key = paneId === undefined ? undefined : context.getActiveTabKey(paneId);
      const cursorId =
        key === undefined ? undefined : context.state().selections.get(key)?.cursorEntryId;
      const entry =
        key === undefined
          ? undefined
          : context
              .state()
              .directories.get(key)
              ?.entries.find((candidate) => candidate.id === cursorId);
      const extension = entry?.name.split('.').at(-1)?.toLowerCase();
      if (svgoRequiresLocalFile(panelPlugin.id, entry)) {
        context.toast({ text: t('availability', 'svgoLocalFilesOnly') });
        return;
      }
      if (
        paneId === undefined ||
        !panelPlugin.enabled ||
        entry?.kind !== 'file' ||
        isParentEntry(entry.id) ||
        extension === undefined ||
        (panel.extensions.length > 0 && !panel.extensions.includes(extension))
      ) {
        context.toast({ text: t('availability', 'selectFiles') });
        return;
      }
      const placement = context.openPluginPane(paneId, panelPlugin, actionId, entry);
      if (placement === 'unavailable') {
        context.toast({ text: t('action', 'unableToRun') });
      } else if (placement === 'opened') {
        context.state().commandPaletteRecency.set(actionId, Date.now());
        context.redraw();
      }
      return;
    }
    if (actionId === 'core.openTerminalWith') {
      // The terminal is picked per invocation: the dialog invokes the action with a `terminal`.
      const uri = (parameters as { uri?: unknown } | undefined)?.uri;
      if (typeof uri === 'string')
        context.openTerminalPickerDialog({ directoryUri: uri, context: actionContext });
      return;
    }
    void context
      .state()
      .client.invokeAction({
        actionId,
        ...(parameters === undefined ? {} : { parameters }),
        context: actionContext,
      })
      .then(() => {
        context.state().commandPaletteRecency.set(actionId, Date.now());
        context.redraw();
      })
      .catch(reportActionError);
  }

  /**
   * "Download Now" (task 0164, phase 2): downloads the placeholders among `entries`, asking first
   * when they add up to a large download. Errors are reported like other action failures.
   */
  function runDownloadNow(paneId: PaneId | undefined, entries: readonly EntrySummary[]): void {
    const placeholders = placeholdersIn(entries);
    if (placeholders.length === 0) return;
    const totalBytes = placeholders.reduce((sum, entry) => sum + (entry.size ?? 0), 0);
    if (paneId !== undefined && needsDownloadConfirmation(totalBytes)) {
      context.openDownloadConfirmDialog({ paneId, placeholders, totalBytes });
      return;
    }
    const state = context.state();
    downloadAndReload(state.client, state.navigation, paneId, placeholders).catch(
      reportActionError,
    );
  }

  /** "Keep Downloaded" (task 0164, phase 4): keeps the OneDrive files among `entries` and reloads. */
  function runKeepDownloaded(paneId: PaneId | undefined, entries: readonly EntrySummary[]): void {
    const files = oneDriveFilesIn(entries);
    if (files.length === 0) return;
    const state = context.state();
    keepDownloadedAndReload(state.client, state.navigation, paneId, files).catch(reportActionError);
  }

  /** "Free Up Space" (task 0164, phase 3): frees the iCloud copies among `entries` and reloads. */
  function runFreeLocalSpace(paneId: PaneId | undefined, entries: readonly EntrySummary[]): void {
    const freeable = freeableCopiesIn(entries);
    if (freeable.length === 0) return;
    const state = context.state();
    freeLocalCopiesAndReload(state.client, state.navigation, paneId, freeable).catch(
      reportActionError,
    );
  }

  /** Handles `core.editFinderTags`/`core.editSpotlightComment` (task 0136), shared by the context
   * menu and command palette dispatch paths: both fetch the entry's current tags/comment before
   * opening the pre-filled editor dialog, then let the dialog's own Save button perform the write
   * through `setFinderTags`/`setSpotlightComment` - this only opens the dialog. Returns whether it
   * handled `actionId`, so callers fall through to their own dispatch otherwise. */
  function openEntryMetadataDialog(actionId: string, entry: EntrySummary | undefined): boolean {
    if (actionId === 'core.editFinderTags') {
      if (entry === undefined) return true;
      void context
        .state()
        .client.getFinderTags(entry.location.uri)
        .then((current) => {
          context.openFinderTagsDialog({ entry, tags: current?.tags ?? [] });
          context.redraw();
        });
      return true;
    }
    if (actionId === 'core.editSpotlightComment') {
      if (entry === undefined) return true;
      void context
        .state()
        .client.getSpotlightComment(entry.location.uri)
        .then((current) => {
          context.openSpotlightCommentDialog({ entry, comment: current?.comment ?? '' });
          context.redraw();
        });
      return true;
    }
    return false;
  }

  function runFileOperation(
    actionId: string,
    paneId: PaneId,
    locations: readonly Location[],
  ): void {
    const ops = context.state().opsController;
    const skipConfirmation = context.state().currentSettings?.confirmPermanentDelete === false;
    if (actionId === 'core.trash' && canUseSystemTrash(locations)) {
      void ops.trash(locations);
      return;
    }
    if (actionId === 'core.trash' || actionId === 'core.delete') {
      void ops.delete(locations, skipConfirmation, false);
      return;
    }
    const otherPaneId = context
      .state()
      .workspace?.paneOrder.find((candidate) => candidate !== paneId);
    const destination =
      otherPaneId === undefined
        ? undefined
        : context.state().directories.get(context.getActiveTabKey(otherPaneId))?.location;
    if (destination === undefined) return;
    void (actionId === 'core.move'
      ? ops.move(locations, destination)
      : ops.copy(locations, destination));
  }

  function copySelection(
    actionId: CopySelectionActionId,
    entries: readonly EntrySummary[],
    directoryLocation: Location,
  ): void {
    void copySelectionToClipboard(actionId, entries, directoryLocation)
      .then((copied) => {
        if (copied) context.state().commandPaletteRecency.set(actionId, Date.now());
        context.redraw();
      })
      .catch((error: unknown) => {
        context.toast({
          text: error instanceof Error ? error.message : t('clipboard', 'writeFailed'),
        });
        context.redraw();
      });
  }

  function invokePaletteAction(
    action: ActionDescriptor,
    parameters?: unknown,
    contextParam = actionContext(),
  ): void {
    if (action.id === 'core.palette') return;
    if (action.id !== 'core.favourites') {
      context.state().commandPaletteRecency.set(action.id, Date.now());
    }
    // Selection lives in the frontend state tree; the backend's generic action invoke has no
    // selection to change, so these must be applied to the pane directly.
    const selectionAction = PALETTE_SELECTION_ACTIONS[action.id];
    if (selectionAction !== undefined) {
      if (contextParam.paneId !== undefined)
        context.dispatchSelectionAction(contextParam.paneId, selectionAction);
      return;
    }
    if (action.id === 'core.favourites') {
      context.setCommandPaletteOpen(true);
      return;
    }
    if (action.id.startsWith('core.favourite.')) {
      const index = Number(action.id.slice('core.favourite.'.length));
      const favourite = context.state().currentSettings?.favouriteLocations[index];
      if (favourite !== undefined && contextParam.paneId !== undefined) {
        void context.state().navigation.navigate(contextParam.paneId, favourite.location);
      }
      return;
    }
    if (action.id === 'core.createDirectory') {
      context.openCreateDirectory(undefined);
      return;
    }
    if (action.id === 'core.showTrash') {
      context.openTrash?.();
      return;
    }
    if (action.id === 'core.newFromTemplate') {
      context.openNewFromTemplate(undefined);
      return;
    }
    if (action.id === 'core.focusLocation') {
      if (contextParam.paneId !== undefined) context.requestLocationEdit?.(contextParam.paneId);
      return;
    }
    // These three actions carry no default keybinding by design (spec §18/§35, tasks 0077/0140)
    // - the command palette is their only entry point - so unlike keybinding dispatch they must be
    // special-cased here too, rather than falling through to the generic `invokeActionById`, which
    // hits the backend's synchronous action-invoke endpoint and can't drive their streamed job/
    // dialog flows.
    if (action.id === 'core.calculateChecksum') {
      context.calculateChecksums();
      return;
    }
    if (action.id === 'core.findDuplicates') {
      context.findDuplicates();
      return;
    }
    if (action.id === 'core.showProperties') {
      context.openPropertiesForActivePane();
      return;
    }
    if (action.id === 'core.branchView') {
      context.toggleBranchView();
      return;
    }
    if (action.id === 'core.documentHub') {
      context.openDocumentHub();
      return;
    }
    if (action.id === 'core.syncBrowsing') {
      context.toggleSyncBrowsing();
      return;
    }
    if (action.id === 'core.openMultiRename') {
      context.openMultiRenameForActivePane();
      return;
    }
    if (action.id === 'client.toggleDirectoryTree') {
      context.toggleDirectoryTree();
      return;
    }
    if (action.id === 'client.toggleOperationCentre') {
      context.toggleOperationCentre();
      return;
    }
    if (action.id === 'client.diskUsage') {
      context.openDiskUsage();
      return;
    }
    if (action.id === 'client.semanticAssistant') {
      context.openSemanticAssistant();
      return;
    }
    if (action.id === 'client.chat') {
      context.openChat();
      return;
    }
    if (action.id === 'client.openSettings') {
      context.openSettings?.();
      return;
    }
    if (action.id === 'client.openEncryptedFolder') {
      context.openEncryptedFolder?.();
      return;
    }
    if (action.id === 'client.tools') {
      context.openTools?.();
      return;
    }
    if (action.id === 'client.notes') {
      context.openNotesView?.();
      return;
    }
    if (action.id === 'client.generatePassword') {
      context.openTools?.('password');
      return;
    }
    if (action.id === 'client.openVault') {
      context.openVault?.();
      return;
    }
    if (action.id === 'client.imageGeneration') {
      context.openImage?.();
      return;
    }
    if (action.id === 'client.searchKnowledge') {
      context.openKnowledgeSearch();
      return;
    }
    if (action.id === 'client.exploreThemes') {
      context.openThemes();
      return;
    }
    if (
      action.id.startsWith('client.') &&
      context.invokeClientAction?.(action.id, contextParam) === true
    ) {
      return;
    }
    const paneId = contextParam.paneId;
    const directory =
      paneId === undefined
        ? undefined
        : context.state().directories.get(context.getActiveTabKey(paneId));
    const selectedEntries =
      directory === undefined || contextParam.selectedEntryIds === undefined
        ? []
        : directory.entries.filter((entry) => new Set(contextParam.selectedEntryIds).has(entry.id));
    if (action.id === 'core.documentSummary') {
      const entry = selectedEntries[0];
      if (paneId !== undefined && entry !== undefined) context.openDocumentSummary?.(paneId, entry);
      return;
    }
    if (action.id === 'core.editColorTags') {
      context.openColorTagsDialog(selectedEntries);
      return;
    }
    if (context.runWiredAction?.(action.id, directory?.location, selectedEntries) === true) {
      return;
    }
    if (action.id === 'core.downloadNow') {
      runDownloadNow(paneId, selectedEntries);
      return;
    }
    if (action.id === 'core.freeLocalSpace') {
      runFreeLocalSpace(paneId, selectedEntries);
      return;
    }
    if (action.id === 'core.keepDownloaded') {
      runKeepDownloaded(paneId, selectedEntries);
      return;
    }
    if (openEntryMetadataDialog(action.id, selectedEntries[0])) return;
    // Discovery-then-review-dialog flow (task 0148), like calculateChecksum/findDuplicates above:
    // the generic `invokeActionById` fallthrough only hits the backend's synchronous action-invoke
    // endpoint, which can't drive this action's discovery request + checklist dialog.
    if (action.id === 'core.uninstallApplication') {
      const bundle = selectedEntries[0];
      if (paneId !== undefined && bundle !== undefined)
        context.uninstallApplication(paneId, bundle);
      return;
    }
    // Like the keyboard shortcut, this acts on the folder under the cursor (or the single marked
    // one); the generic backend invoke has no effect for it.
    if (action.id === 'core.calculateFolderSize') {
      const folder =
        selectedEntries[0] ??
        directory?.entries.find((entry) => entry.id === contextParam.cursorEntryId);
      if (paneId !== undefined && folder?.kind === 'directory' && !isParentEntry(folder.id))
        context.calculateFolderSize(paneId, folder);
      return;
    }
    if (action.id === 'core.lightbox') {
      const entry =
        selectedEntries[0] ??
        directory?.entries.find((candidate) => candidate.id === contextParam.cursorEntryId);
      if (paneId !== undefined)
        context.openLightbox(paneId, entry?.kind === 'file' ? entry : undefined);
      return;
    }
    const cursorEntry =
      selectedEntries.length > 0 || isParentEntry(contextParam.cursorEntryId)
        ? undefined
        : directory?.entries.find((entry) => entry.id === contextParam.cursorEntryId);
    const targetEntries = cursorEntry === undefined ? selectedEntries : [cursorEntry];
    if (action.id === 'core.rename') {
      if (paneId !== undefined && targetEntries.length > 0)
        context.requestRename?.(
          paneId,
          targetEntries.map((entry) => entry.id),
        );
      return;
    }
    if (action.id === 'core.createLink') {
      const target = targetEntries.length === 1 ? targetEntries[0] : undefined;
      const otherPaneId = context
        .state()
        .workspace?.paneOrder.find((candidate) => candidate !== paneId);
      const destination =
        (otherPaneId === undefined
          ? undefined
          : context.state().directories.get(context.getActiveTabKey(otherPaneId))?.location) ??
        directory?.location;
      if (target !== undefined && destination !== undefined) {
        context.openCreateLink?.(target.location, destination);
        context.redraw();
      }
      return;
    }
    // File operations run as confirmed, cancellable jobs through the operations controller - the
    // same path as their F5/F6/F8 keybindings. The generic `invokeActionById` fallthrough sends no
    // operation parameters, which the backend rejects.
    if (FILE_OPERATION_ACTION_IDS.has(action.id)) {
      if (paneId !== undefined && targetEntries.length > 0) {
        const runPrepared = (entries: readonly EntrySummary[]): void =>
          runFileOperation(
            action.id,
            paneId,
            entries.map((entry) => entry.location),
          );
        const prepare = context.prepareFileOperationEntries;
        if (prepare === undefined) {
          runPrepared(targetEntries);
        } else {
          void prepare(paneId, targetEntries).then((entries) => {
            if (entries !== undefined && entries.length > 0) runPrepared(entries);
          });
        }
      }
      return;
    }
    if (isCopySelectionAction(action.id)) {
      if (directory === undefined || directory.location === undefined) return;
      copySelection(action.id, selectedEntries, directory.location);
      return;
    }
    const effectiveParameters =
      parameters ?? platformActionParameters(action.id, selectedEntries, directory?.location);
    invokeActionById(action.id, effectiveParameters, contextParam);
  }

  function openContextMenu(
    paneId: PaneId,
    entries: readonly EntrySummary[],
    x: number,
    y: number,
  ): void {
    context.setContextMenu({ paneId, entries, x, y });
    context.redraw();
  }

  function invokeContextMenuAction(actionId: string): void {
    const menu = context.state().contextMenu;
    if (menu === undefined) return;
    const action = context.state().registeredActions.find((candidate) => candidate.id === actionId);
    const directory = context.state().directories.get(context.getActiveTabKey(menu.paneId));
    if (actionId === LOCK_VAULT_ACTION_ID || actionId === UNLOCK_VAULT_ACTION_ID) {
      if (directory?.location === undefined) return;
      const target = vaultMenuTarget(menu.entries, directory.location);
      if (target?.type === 'lock') context.lockVault?.(target.location);
      if (target?.type === 'unlock') context.unlockVault?.(menu.paneId, target.folder);
      return;
    }
    if (action === undefined || directory === undefined) return;
    if (
      !evaluateActionAvailability(action, commandAvailabilityContext(menu.entries, menu.paneId))
        .available
    ) {
      return;
    }
    if (action.id === 'core.createDirectory') {
      context.openCreateDirectory(directory.location);
      return;
    }
    if (action.id === 'core.newFromTemplate') {
      context.openNewFromTemplate(directory.location);
      return;
    }
    if (action.id === 'core.refresh') {
      void context.state().navigation.load(menu.paneId);
      return;
    }
    if (action.id === 'core.paste') {
      const destination = directory.location;
      if (destination === undefined) return;
      void (context.resolvePasteClipboard?.() ?? Promise.resolve(context.state().clipboard))
        .then(async (currentClipboard) => {
          const mode = currentClipboard.mode;
          if (mode === undefined || currentClipboard.locations.length === 0) return;
          const operation = await (mode === 'move'
            ? context.state().opsController.move(currentClipboard.locations, destination)
            : context.state().opsController.copy(currentClipboard.locations, destination));
          if (operation === undefined) return;
          if (mode === 'move') context.replaceClipboard(clearClipboard(currentClipboard));
          context.redraw();
        })
        .catch(() => undefined);
      return;
    }
    if (action.id === 'core.pack' || action.id === 'core.moveToArchive') {
      if (menu.entries.length === 0 || directory.location === undefined) return;
      const chosen = menu.entries.map((entry) => entry.location);
      context.setArchiveCreateRequest({
        sources: context.withPartners?.(menu.paneId, chosen) ?? chosen,
        destinationDirectory: directory.location,
        moveSources: action.id === 'core.moveToArchive',
      });
      return;
    }
    if (action.id === 'core.extract') {
      const source = menu.entries[0];
      const archiveRoot = source === undefined ? undefined : archiveRootForEntry(source);
      // Extracts into the folder holding the archive, whatever the other pane shows.
      if (archiveRoot === undefined || directory.location === undefined) return;
      void context.state().opsController.extract(archiveRoot, directory.location);
      return;
    }
    if (action.id === 'core.editColorTags') {
      context.openColorTagsDialog(menu.entries);
      return;
    }
    if (context.runWiredAction?.(action.id, directory.location, menu.entries) === true) {
      return;
    }
    if (action.id === 'core.downloadNow') {
      runDownloadNow(menu.paneId, menu.entries);
      return;
    }
    if (action.id === 'core.freeLocalSpace') {
      runFreeLocalSpace(menu.paneId, menu.entries);
      return;
    }
    if (action.id === 'core.keepDownloaded') {
      runKeepDownloaded(menu.paneId, menu.entries);
      return;
    }
    if (openEntryMetadataDialog(action.id, menu.entries[0])) return;
    if (action.id === 'core.uninstallApplication') {
      const bundle = menu.entries[0];
      if (bundle !== undefined) context.uninstallApplication(menu.paneId, bundle);
      return;
    }
    if (action.id === 'core.calculateFolderSize') {
      const folder = menu.entries[0];
      if (folder?.kind === 'directory' && !isParentEntry(folder.id))
        context.calculateFolderSize(menu.paneId, folder);
      return;
    }
    if (action.id === 'core.lightbox') {
      const entry = menu.entries[0];
      context.openLightbox(menu.paneId, entry?.kind === 'file' ? entry : undefined);
      return;
    }
    // The menu's own entries, not an id lookup: the synthetic ".." entry isn't in the listing.
    if (isCopySelectionAction(action.id)) {
      if (directory.location !== undefined)
        copySelection(action.id, menu.entries, directory.location);
      return;
    }
    invokePaletteAction(action, undefined, {
      paneId: menu.paneId,
      selectedEntryIds: menu.entries.map((entry) => entry.id),
      ...(menu.entries[0] === undefined ? {} : { cursorEntryId: menu.entries[0].id }),
    });
  }

  return {
    actionContext,
    commandAvailabilityContext,
    platformActionParameters,
    invokeActionById,
    invokePaletteAction,
    openContextMenu,
    invokeContextMenuAction,
  };
}
