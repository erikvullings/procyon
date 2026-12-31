import m from 'mithril';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import type { WorkspaceClient } from '../../api/client/workspace-client';
import { t } from '../../i18n';
import type {
  ArchiveCreateOptions,
  Connection,
  ConnectionId,
  EntrySummary,
  InterruptedTransfer,
  Location,
  NetworkConnectionPrefill,
  OperationConflict,
  OperationId,
  PaneId,
  ResolvedRagCitation,
  ResolveRagCitationRequest,
  RuntimeCapabilities,
  SavedSearch,
  Settings,
  SshPromptRequest,
  TabId,
} from '../../models';
import type { CredentialStorage } from '../../models/runtime-capabilities';
import { toast } from '../../utilities/toast';
import { DownloadConfirmDialog } from '../actions/download-confirm-dialog';
import { downloadAndReload } from '../actions/download-now';
import { DownloadProgressDialog } from '../actions/download-progress-dialog';
import { ConnectionsManager } from '../connections/connection-editor';
import {
  acceptSshHostKey as acceptSshHostKeyRequest,
  beginOneDriveAuthorization as beginOneDriveAuthorizationRequest,
  cancelOneDriveAuthorization as cancelOneDriveAuthorizationRequest,
  connectConnection as connectConnectionRequest,
  deleteConnection as deleteConnectionRequest,
  disconnectConnection as disconnectConnectionRequest,
  getOneDriveAuthorizationAttempt as getOneDriveAuthorizationAttemptRequest,
  isBrowsable,
  loadConnections,
  probeSshHostKey as probeSshHostKeyRequest,
  remoteRootLocation,
  saveConnection,
  testConnection as testConnectionRequest,
  upsertConnection,
  withoutConnection,
} from '../connections/connections-model';
import { SshPromptDialog } from '../connections/ssh-prompt-dialog';
import type { DialogUIController } from '../dialogs/dialog-ui-controller';
import type { FinderTagsLoader } from '../directory-table/finder-tags-loader';
import {
  EncryptedFolderDialog,
  type EncryptedFolderTarget,
} from '../encrypted-folders/encrypted-folder-dialog';
import type { EntryFormatSettings } from '../entry-formatting/entry-formatting';
import { ColorTagsDialog } from '../entry-metadata/color-tags-dialog';
import { FinderTagsDialog } from '../entry-metadata/finder-tags-dialog';
import { SpotlightCommentDialog } from '../entry-metadata/spotlight-comment-dialog';
import { ArchiveEditDialog } from '../navigation/archive-edit-dialog';
import { remoteArchiveOf } from '../navigation/archive-location';
import { ArchivePasswordDialog } from '../navigation/archive-password-dialog';
import { parentLocation } from '../navigation/navigation';
import { ApplicationUninstallDialog } from '../operations/application-uninstall-dialog';
import { ArchiveCreateDialog, type ArchiveFormat } from '../operations/archive-create-dialog';
import { ConflictDialog } from '../operations/conflict-dialog';
import { CreateDirectoryDialog } from '../operations/create-directory-dialog';
import { CreateFileDialog } from '../operations/create-file-dialog';
import { CreateLinkDialog } from '../operations/create-link-dialog';
import { MultiRenameDialog } from '../operations/multi-rename-dialog';
import { type BackgroundJob, OperationCentre } from '../operations/operation-centre';
import { OperationConfirmationDialog } from '../operations/operation-confirmation-dialog';
import {
  dismissOperation,
  type OperationCentreState,
  transitionOperationState,
} from '../operations/operation-state';
import type {
  OperationConfirmationDecision,
  OperationConfirmationRequest,
  OperationsController,
} from '../operations/operations-controller';
import { PermanentDeleteDialog } from '../operations/permanent-delete-dialog';
import { suggestedArchiveName, suggestedFolderName } from '../operations/suggested-names';
import { CloseLastTabDialog } from '../panes/close-last-tab-dialog';
import type { TabController } from '../panes/tab-controller';
import type { PhotoClusterController } from '../photos/photo-cluster-controller';
import { PhotoClusterDialog } from '../photos/photo-cluster-dialog';
import { PropertiesDialog } from '../properties/properties-dialog';
import {
  type FindFilesController,
  type SavedSearchOpenTarget,
  searchQueryFromParams,
} from '../search/find-files-controller';
import type { FindFilesSearchParams } from '../search/find-files-dialog';
import { FindFilesDialog } from '../search/find-files-dialog';
import { deleteSavedSearch, saveSearch, toggleSavedSearchPin } from '../search/saved-searches';
import type { SelectionPlatform } from '../selection/keybindings';
import { DocumentSummaryDialog } from '../semantic/document-summary-dialog';
import { appTemplateEntries, expandTemplateBody } from '../templates/file-templates';
import { TransferConfirmDialog } from '../transfer/transfer-confirm-dialog';
import { TrashDialog } from '../trash/trash-dialog';
import { VaultDialog } from '../vault/vault-dialog';
import { pathFromUri } from '../workspace/workspace-layout';
import { NewFromTemplateDialog } from './new-from-template-dialog';
import { TerminalPickerDialog } from './terminal-picker-dialog';

/** The live values the dialog host reads; read through `state()` at the moment of use. */
export interface AppDialogsState {
  /** The home directory, so a folder can be shown as `~/…`; absent in hosts that do not know it. */
  readonly homeDirectory?: string | undefined;
  readonly platform?: SelectionPlatform | undefined;
  readonly operationCentreVisible: boolean;
  readonly operations: OperationCentreState;
  /** Long jobs shown as cards in the operation centre, such as photo annotation. */
  readonly backgroundJobs: readonly BackgroundJob[];
  readonly pendingConflict: OperationConflict | undefined;
  /** SSH login questions waiting for an answer (keyboard-interactive, task 0505). */
  readonly sshPrompt: SshPromptRequest | undefined;
  readonly connections: readonly Connection[];
  readonly connectionsManagerOpen: boolean;
  readonly trashOpen: boolean;
  readonly vaultOpen: boolean;
  readonly encryptedFolderOpen: boolean;
  encryptedFolderTarget(): EncryptedFolderTarget | undefined;
  navigateActivePane(location: Location): void;
  /** A discovered server the next new connection starts from (task 0541). */
  readonly connectionPrefill: NetworkConnectionPrefill | undefined;
  readonly credentialStorage: CredentialStorage;
  readonly savableCredentials: number;
  readonly findFilesOpen: boolean;
  readonly findFilesRoot: Location | undefined;
  readonly findFilesError: string | undefined;
  readonly findFilesSearchPending: boolean;
  readonly closeTabConfirmation: { readonly paneId: PaneId; readonly tabId: TabId } | undefined;
  readonly dialogs: DialogUIController;
  readonly operationConfirmation: OperationConfirmationRequest | undefined;
  readonly permanentDeleteRequest: readonly Location[] | undefined;
  readonly formatSettings: EntryFormatSettings;
  readonly findFilesController: FindFilesController;
  readonly tabController: TabController;
  readonly opsController: OperationsController;
  readonly activeDirectoryLocation: Location | undefined;
  /** The active pane's listed entries, to name an archive after what is being packed. */
  readonly activeEntries: readonly EntrySummary[];
  /** The entry under the active pane's cursor, to pre-fill the new-folder name. */
  readonly cursorEntry: EntrySummary | undefined;
  readonly activePaneId: PaneId | undefined;
  readonly focusPane: ((paneId: PaneId) => void) | undefined;
  readonly settings: Settings | undefined;
  readonly workspaceId: string | undefined;
  readonly finderTagsLoader: FinderTagsLoader | undefined;
  readonly runtimeCapabilities: RuntimeCapabilities | undefined;
  readonly interruptedTransfers: readonly InterruptedTransfer[];
  readonly interruptedTransferBusyId: OperationId | undefined;
  readonly interruptedTransferError: string | undefined;
}

export interface AppDialogsContext {
  state(): AppDialogsState;
  /** The photo organiser job, while one exists. */
  /** The photo cluster map, while it exists. */
  photoCluster(): PhotoClusterController | undefined;
  /** The client that loads photo thumbnails. */
  thumbnailClient(): Pick<WorkspaceClient, 'getThumbnail'>;

  toggleOperationCentre(): void;
  setOperations(next: OperationCentreState): void;
  setPendingConflict(conflict: OperationConflict | undefined): void;
  setSshPrompt(prompt: SshPromptRequest | undefined): void;
  setConnections(conns: readonly Connection[]): void;
  setCredentialStorage(storage: CredentialStorage, savable: number): void;
  setConnectionsManagerOpen(open: boolean): void;
  closeTrash(): void;
  closeVault(): void;
  closeEncryptedFolder(): void;
  setConnectionPrefill(prefill: NetworkConnectionPrefill | undefined): void;
  setCloseTabConfirmation(conf?: { readonly paneId: PaneId; readonly tabId: TabId }): void;
  /** Resolves the pending confirmation: a conflict policy to proceed, `undefined` to cancel. */
  resolveOperationConfirmation(decision: OperationConfirmationDecision): void;
  resolvePermanentDeleteRequest(confirmed: boolean): void;
  /** Applies the user's answer to the pending "save changes to the nested archive" prompt. */
  resolveArchiveEditPrompt(choice: 'save' | 'discard' | 'later'): void;
  openColorTagsDialog(entries: readonly EntrySummary[]): void;
  /** Reloads a pane's listing, e.g. so availability badges follow a download (task 0164). */
  reloadPane(paneId: PaneId): Promise<unknown>;
  toggleColorTag(tagId: string): Promise<void>;
  createColorTag(name: string, color: import('../../models/file-tags').TagColor): Promise<void>;
  updateColorTag(
    tagId: string,
    name: string,
    color: import('../../models/file-tags').TagColor,
  ): Promise<void>;
  deleteColorTag(tagId: string): Promise<void>;
  /** Opens "Change attributes…" for entries chosen in the Properties dialog (task 0258). */
  openChangeAttributes?(entries: readonly EntrySummary[]): void;
  navigateActiveLocation(location: Location, preferredCursorName?: string): Promise<void>;
  updateSettings(update: (settings: Settings) => Settings): Promise<void>;
  includeCurrentSemanticFolder(workspaceId: string, location: Location): void;
  /**
   * Opens the just-created file (Shift+F4) in the active pane's editor. Returns that pane, or
   * `undefined` when there is no active pane.
   */
  openEditorForCreatedFile(location: Location, name: string): PaneId | undefined;
  /** Opens the new file in an editor, then the assistant beside it once that editor exists (task 0312). */
  openAssistantForCreatedFile(location: Location, name: string): void;
  /** Opens the file-assistant chat for the editor in `paneId` (task 0321). */
  openAssistant(paneId: PaneId): void;
  cancelAutoDismiss(operationId: OperationId): void;
  rememberDismissedOperation(operationId: OperationId): void;
  hasDismissedOperations(): boolean;
  showAllOperations(): void;
  restartInterruptedTransfer(operationId: OperationId, resume?: boolean): void;
  discardInterruptedTransfer(operationId: OperationId): void;
  refetchAffectedPanes(): void;
  reloadViewersOf(uri: string): void;
  redraw(): void;
}

/** Opens a newly created, immediately browsable connection in the active pane. */
export async function openCreatedConnection(
  connection: Connection,
  editingId: ConnectionId | undefined,
  ctx: Pick<AppDialogsContext, 'setConnectionsManagerOpen' | 'navigateActiveLocation' | 'redraw'>,
): Promise<void> {
  if (editingId !== undefined || !isBrowsable(connection)) return;
  ctx.setConnectionsManagerOpen(false);
  ctx.redraw();
  await ctx.navigateActiveLocation(remoteRootLocation(connection));
}

export async function navigateToRagCitation(
  workspaceId: string,
  sourceId: string,
  resolveCitation: (request: ResolveRagCitationRequest) => Promise<ResolvedRagCitation>,
  navigate: (location: Location, preferredCursorName?: string) => Promise<void>,
): Promise<boolean> {
  const citation = await resolveCitation({ workspaceId, sourceId });
  if (!citation.available) return false;
  const name = pathFromUri(citation.location.uri).split(/[\\/]/).filter(Boolean).at(-1);
  await navigate(parentLocation(citation.location), name);
  return true;
}

/**
 * Restores keyboard focus to the active pane once the permanent-delete dialog closes (Shift+F8).
 * The dialog's own confirm/cancel buttons hold DOM focus; closing the dialog leaves that focus
 * nowhere useful rather than back in the pane, which broke the app's own Tab-to-other-pane
 * shortcut afterwards (it starts from the pane's `.fm-pane` element carrying focus). Matches the
 * explicit `focusPane` pattern already used after find-files navigation and pane switching.
 *
 * `ModalPanel`'s own generic focus-restore (`restoreFocusToInvoker` in mithril-materialized) also
 * runs on close, one animation frame later, and can silently no-op or refocus the wrong thing: it
 * restores whatever had focus when the dialog *opened* (often the row about to be deleted, whose
 * DOM node is gone by the time the frame fires) rather than the pane container this app's Tab
 * shortcut actually looks for. Deferred two frames so it runs strictly after that restore
 * attempt, rather than racing it - see `restoreFocusToInvoker`'s single-rAF deferral.
 */
function focusActivePaneAfterDeleteDialog(ctx: AppDialogsContext): void {
  const paneId = ctx.state().activePaneId;
  if (paneId === undefined) return;
  requestAnimationFrame(() => {
    requestAnimationFrame(() => ctx.state().focusPane?.(paneId));
  });
}

/** Mirrors `canUseSystemTrash` in the global keydown handler: uninstalling always goes through
 * the Trash-first delete path, so the confirm button is only offered when every location the
 * dialog would trash is on a local provider. */
function canUseSystemTrash(locations: readonly Location[]): boolean {
  return locations.every(
    (location) => location.providerId === 'file' || location.providerId === 'local',
  );
}

export function renderAppDialogs(
  client: FileManagerClient,
  pendingDelete: OperationCentreState['byId'][string],
  ctx: AppDialogsContext,
): m.Children[] {
  const photoCluster = ctx.photoCluster();
  const dialogs = ctx.state().dialogs;
  const ds = dialogs.getState();
  const operationConfirmation = ctx.state().operationConfirmation;

  return [
    m(OperationConfirmationDialog, {
      ...(operationConfirmation === undefined ? {} : { request: operationConfirmation }),
      connections: ctx.state().connections,
      homeDirectory: ctx.state().homeDirectory,
      hostPlatform: ctx.state().platform,
      onConfirm: (conflictPolicy) => ctx.resolveOperationConfirmation(conflictPolicy),
      onCancel: () => ctx.resolveOperationConfirmation(undefined),
    }),
    ctx.state().operationCentreVisible
      ? m(OperationCentre, {
          state: ctx.state().operations,
          backgroundJobs: ctx.state().backgroundJobs,
          formatSettings: ctx.state().formatSettings,
          onClose: () => ctx.toggleOperationCentre(),
          onCancel: (operationId) => {
            ctx.setOperations(
              transitionOperationState(ctx.state().operations, operationId, 'cancelling'),
            );
            void client.cancelOperation(operationId).catch(() => undefined);
          },
          onPause: (operationId) => {
            ctx.setOperations(
              transitionOperationState(ctx.state().operations, operationId, 'paused'),
            );
            void client.pauseOperation(operationId).catch(() => undefined);
          },
          onResume: (operationId) => {
            ctx.setOperations(
              transitionOperationState(ctx.state().operations, operationId, 'running'),
            );
            void client.resumeOperation(operationId).catch(() => undefined);
          },
          onUndo: (operationId) => {
            void client
              .undoOperation(operationId)
              .then((undo) => {
                const operations = ctx.state().operations;
                const byId = { ...operations.byId };
                delete byId[operationId];
                byId[undo.id] = byId[undo.id] ?? undo;
                ctx.setOperations({
                  ...operations,
                  byId,
                });
                ctx.redraw();
              })
              .catch(() => undefined);
          },
          onDismiss: (operationId) => {
            ctx.cancelAutoDismiss(operationId);
            ctx.rememberDismissedOperation(operationId);
            ctx.setOperations(dismissOperation(ctx.state().operations, operationId));
          },
          hasDismissedOperations: ctx.hasDismissedOperations(),
          onShowAll: () => ctx.showAllOperations(),
          interrupted: {
            transfers: ctx.state().interruptedTransfers,
            busyId: ctx.state().interruptedTransferBusyId,
            error: ctx.state().interruptedTransferError,
            onRestart: (operationId, resume) => ctx.restartInterruptedTransfer(operationId, resume),
            onDiscard: (operationId) => ctx.discardInterruptedTransfer(operationId),
          },
        })
      : undefined,
    m(CreateDirectoryDialog, {
      open: ds.createDirectoryOpen,
      suggestedName: suggestedFolderName(ctx.state().cursorEntry),
      onCancel: () => dialogs.cancelCreateDirectory(),
      onConfirm: (name: string, createIntermediateDirectories: boolean) =>
        dialogs.confirmCreateDirectory(
          name,
          ctx.state().activeDirectoryLocation,
          (loc, n, createIntermediates) =>
            ctx
              .state()
              .opsController.createDirectory(loc, n, createIntermediates)
              .then(() => undefined),
          createIntermediateDirectories,
        ),
    }),
    ...(photoCluster === undefined
      ? []
      : [m(PhotoClusterDialog, { controller: photoCluster, client: ctx.thumbnailClient() })]),
    m(CreateFileDialog, {
      open: ds.createFileOpen,
      draft: ds.createFileDraft,
      onCancel: () => dialogs.cancelCreateFile(),
      onConfirm: (name: string) =>
        dialogs.confirmCreateFile(name, ctx.state().activeDirectoryLocation, (loc, n, draft) => {
          const ops = ctx.state().opsController;
          if (draft?.sourceUrl !== undefined) {
            return ops.downloadFile(loc, n, draft.sourceUrl).then(() => undefined);
          }
          if (draft?.content !== undefined) {
            return ops.createTextFile(loc, n, draft.content).then(() => undefined);
          }
          return ops.createFile(loc, n).then(() => {
            ctx.openEditorForCreatedFile(loc, n);
          });
        }),
    }),
    m(NewFromTemplateDialog, {
      open: ds.newFromTemplateOpen,
      preselectId: ds.newFromTemplatePreselect,
      templates:
        ds.newFromTemplateEntries ?? appTemplateEntries(ctx.state().settings?.fileTemplates ?? []),
      onCancel: () => dialogs.cancelNewFromTemplate(),
      onCreate: (template, fileName) => {
        const location = ds.newFromTemplateLocation ?? ctx.state().activeDirectoryLocation;
        dialogs.cancelNewFromTemplate();
        // The ordinary create-file operation: it never overwrites and shows in the operation
        // centre; the editor opens once the file exists.
        dialogs.confirmCreateFile(fileName, location, (loc, n) =>
          ctx
            .state()
            .opsController.createTextFile(loc, n, expandTemplateBody(template.body, n))
            .then(() => {
              // A template may leave its file closed (an empty file, say); it still shows in the pane.
              if (template.openInEditor) ctx.openEditorForCreatedFile(loc, n);
              else ctx.refetchAffectedPanes();
            }),
        );
      },
      onDraft: (fileName) => {
        const location = ds.newFromTemplateLocation ?? ctx.state().activeDirectoryLocation;
        dialogs.cancelNewFromTemplate();
        // An empty file, created the ordinary way; the assistant's draft only reaches it when the
        // person accepts it in the chat.
        dialogs.confirmCreateFile(fileName, location, (loc, n) =>
          ctx
            .state()
            .opsController.createTextFile(loc, n, '')
            .then(() => {
              ctx.openAssistantForCreatedFile(loc, n);
            }),
        );
      },
    }),
    m(CreateLinkDialog, {
      request: ds.createLinkRequest,
      loadOptions: (request) => client.getLinkOptions(request),
      onCancel: () => dialogs.cancelCreateLink(),
      onConfirm: (name, link) => {
        const request = ds.createLinkRequest;
        if (request === undefined) return;
        dialogs.cancelCreateLink();
        void ctx
          .state()
          .opsController.createLink(request.target, request.destination, name, link)
          .then(() => ctx.refetchAffectedPanes())
          .catch(() => undefined);
      },
    }),
    m(ArchiveCreateDialog, {
      open: ds.archiveCreateRequest !== undefined,
      moveSources: ds.archiveCreateRequest?.moveSources ?? false,
      sources: ds.archiveCreateRequest?.sources ?? [],
      suggestedName: suggestedArchiveName(
        ds.archiveCreateRequest?.sources ?? [],
        ctx.state().activeEntries,
        ds.archiveCreateRequest?.destinationDirectory,
      ),
      onCancel: () => dialogs.cancelArchiveCreate(),
      onConfirm: (
        name: string,
        format: ArchiveFormat,
        compressionLevel?: number,
        options?: ArchiveCreateOptions,
      ) => {
        const request = ds.archiveCreateRequest;
        if (request === undefined) return;
        dialogs.cancelArchiveCreate();
        void ctx.state().opsController.pack(
          request.sources,
          {
            ...request.destinationDirectory,
            uri: `${request.destinationDirectory.uri.replace(/\/$/u, '')}/${encodeURIComponent(name)}`,
          },
          request.moveSources,
          format,
          compressionLevel,
          options,
        );
      },
    }),
    m(MultiRenameDialog, {
      open: ds.multiRenameOpen,
      entries: ds.multiRenameEntries,
      existingSiblingNames: ds.multiRenameExistingNames,
      resolveMetadata: async (entryIds, tokens) => {
        const wanted = new Set(entryIds);
        const entries = ds.multiRenameEntries.filter((entry) => wanted.has(entry.id));
        const values = new Map<string, Readonly<Record<string, string>>>();
        let unknownTokens: readonly string[] = [];
        for (let start = 0; start < entries.length; start += 500) {
          const batch = entries.slice(start, start + 500);
          const result = await client.resolveMetadataTokens({
            locations: batch.map((entry) => entry.location),
            tokens,
          });
          unknownTokens = result.unknownTokens;
          batch.forEach((entry, index) => {
            values.set(entry.id, result.entries[index]?.values ?? {});
          });
        }
        return { values, unknownTokens };
      },
      validateNames: async (renamed) => {
        const byId = new Map(ds.multiRenameEntries.map((entry) => [entry.id, entry]));
        const items = renamed.flatMap((item) => {
          const entry = byId.get(item.id);
          return entry === undefined
            ? []
            : [{ id: item.id, location: entry.location, newName: item.newName }];
        });
        const result = await client.validateRenameBatch({
          items: items.map(({ location, newName }) => ({ location, newName })),
        });
        return result.problems.flatMap((problem) => {
          const item = items[problem.index];
          return item === undefined ? [] : [{ id: item.id, kind: problem.kind }];
        });
      },
      presets: ctx.state().settings?.multiRenamePresets ?? [],
      onPresetsChange: (presets) =>
        ctx.updateSettings((settings) => ({ ...settings, multiRenamePresets: presets })),
      onCancel: () => dialogs.cancelMultiRename(),
      onApply: (renamed, options) => {
        const { multiRenameLocation: location, multiRenameEntries: entries } = ds;
        dialogs.cancelMultiRename();
        const entriesById = new Map(entries.map((entry) => [entry.id, entry]));
        const sources: Location[] = [];
        const destinations: Location[] = [];
        for (const { id, newName } of renamed) {
          const entry = entriesById.get(id);
          if (entry === undefined) continue;
          const parent = location ?? parentLocation(entry.location);
          sources.push(entry.location);
          destinations.push({
            ...entry.location,
            uri: `${parent.uri.replace(/\/$/u, '')}/${encodeURIComponent(newName)}`,
          });
        }
        if (sources.length === 0) return;
        void ctx.state().opsController.multiRename(sources, destinations, undefined, options);
      },
    }),
    m(PropertiesDialog, {
      open: ds.propertiesOpen,
      entries: ds.propertiesEntries,
      client,
      editingClient: client,
      runtimeCapabilities: ctx.state().runtimeCapabilities,
      finderTagsLoader: ctx.state().finderTagsLoader,
      formatSettings: ctx.state().formatSettings,
      onCancel: () => dialogs.cancelProperties(),
      onEditColorTags: (entries: readonly EntrySummary[]) => {
        dialogs.cancelProperties();
        ctx.openColorTagsDialog(entries);
      },
      ...(ctx.openChangeAttributes === undefined
        ? {}
        : {
            onChangeAttributes: (entries: readonly EntrySummary[]) => {
              dialogs.cancelProperties();
              ctx.openChangeAttributes?.(entries);
            },
          }),
    }),
    m(ArchivePasswordDialog, {
      open: ds.pendingArchiveCredential !== undefined,
      invalid: ds.pendingArchiveCredential?.invalid ?? false,
      archiveLabel:
        ds.pendingArchiveCredential === undefined
          ? ''
          : pathFromUri(ds.pendingArchiveCredential.location.uri),
      canRemember:
        ds.pendingArchiveCredential === undefined ||
        remoteArchiveOf(ds.pendingArchiveCredential.location.uri) === undefined,
      ...(ds.archiveCredentialError === undefined ? {} : { error: ds.archiveCredentialError }),
      onCancel: () => {
        const pending = ds.pendingArchiveCredential;
        dialogs.clearArchiveCredential();
        pending?.resolve(false);
      },
      onConfirm: (password: string, remember: boolean) => {
        const pending = ds.pendingArchiveCredential;
        if (pending === undefined) return;
        void client
          .cacheArchivePassword({ location: pending.location, password, remember })
          .then(() => {
            if (ds.pendingArchiveCredential === pending) {
              dialogs.clearArchiveCredential();
              pending.resolve(true);
              ctx.redraw();
            }
          })
          .catch((error: unknown) => {
            dialogs.setArchiveCredentialError(
              error instanceof Error ? error.message : t('viewer', 'archivePasswordError'),
            );
            ctx.redraw();
          });
      },
    }),
    m(ArchiveEditDialog, {
      open: ds.pendingArchiveEdit !== undefined,
      archiveName: ds.pendingArchiveEdit?.edit.name ?? '',
      ...(ds.pendingArchiveEdit?.error === undefined ? {} : { error: ds.pendingArchiveEdit.error }),
      onSave: () => ctx.resolveArchiveEditPrompt('save'),
      onDiscard: () => ctx.resolveArchiveEditPrompt('discard'),
      onLater: () => ctx.resolveArchiveEditPrompt('later'),
    }),
    m(EncryptedFolderDialog, {
      open: ctx.state().encryptedFolderOpen,
      client,
      secrets: client,
      target: () => ctx.state().encryptedFolderTarget(),
      navigate: (location) => ctx.state().navigateActivePane(location),
      onClose: () => {
        ctx.closeEncryptedFolder();
        ctx.redraw();
      },
    }),
    m(TrashDialog, {
      open: ctx.state().trashOpen,
      client,
      onClose: () => {
        ctx.closeTrash();
        ctx.redraw();
      },
    }),
    m(VaultDialog, {
      open: ctx.state().vaultOpen,
      client,
      openUrl: (url) => client.openExternalUrl(url),
      onClose: () => {
        ctx.closeVault();
        ctx.redraw();
      },
    }),
    m(ConnectionsManager, {
      open: ctx.state().connectionsManagerOpen,
      prefill: ctx.state().connectionPrefill,
      connections: ctx.state().connections,
      credentialStorage: ctx.state().credentialStorage,
      onRefresh: async () => {
        ctx.setConnections(await loadConnections(client));
        // A keyring that is only reached at first use may have fallen back since startup.
        const runtime = await client.getRuntimeCapabilities().catch(() => undefined);
        if (runtime !== undefined) {
          ctx.setCredentialStorage(runtime.credentialStorage, runtime.savableCredentials ?? 0);
        }
      },
      savableCredentials: ctx.state().savableCredentials,
      onSaveCredentials: async () => {
        const runtime = await client.saveSessionCredentials();
        ctx.setCredentialStorage(runtime.credentialStorage, runtime.savableCredentials ?? 0);
        ctx.redraw();
      },
      onClose: () => {
        ctx.setConnectionPrefill(undefined);
        ctx.setConnectionsManagerOpen(false);
        ctx.redraw();
      },
      onSave: async (draft, editingId) => {
        const result = await saveConnection(client, draft, editingId);
        if (result.ok) {
          ctx.setConnections(upsertConnection(ctx.state().connections, result.connection));
          await openCreatedConnection(result.connection, editingId, ctx);
        }
        return result;
      },
      onDelete: async (id) => {
        await deleteConnectionRequest(client, id);
        ctx.setConnections(withoutConnection(ctx.state().connections, id));
      },
      onConnect: async (id) => {
        const updated = await connectConnectionRequest(client, id);
        ctx.setConnections(upsertConnection(ctx.state().connections, updated));
        return updated;
      },
      onDisconnect: async (id) => {
        const updated = await disconnectConnectionRequest(client, id);
        ctx.setConnections(upsertConnection(ctx.state().connections, updated));
        return updated;
      },
      onTest: async (id) => {
        const updated = await testConnectionRequest(client, id);
        ctx.setConnections(upsertConnection(ctx.state().connections, updated));
        return updated;
      },
      onProbeHostKey: (id) => probeSshHostKeyRequest(client, id),
      onAcceptHostKey: (id, fingerprint) => acceptSshHostKeyRequest(client, id, fingerprint),
      onPreviewSshConfig: () => client.previewSshConfigImport(),
      onImportSshConfig: (aliases) => client.importSshConfig(aliases),
      onListOneDriveDrives: (id) => client.listOneDriveDrives(id),
      onBeginOneDriveAuthorization: (id) => beginOneDriveAuthorizationRequest(client, id),
      onGetOneDriveAuthorizationAttempt: (attemptId) =>
        getOneDriveAuthorizationAttemptRequest(client, attemptId),
      onCancelOneDriveAuthorization: (attemptId) =>
        cancelOneDriveAuthorizationRequest(client, attemptId),
      onOneDriveAuthorized: (connection, openAfterAuthorization) => {
        ctx.setConnections(upsertConnection(ctx.state().connections, connection));
        if (openAfterAuthorization) void openCreatedConnection(connection, undefined, ctx);
        ctx.redraw();
      },
    }),
    m(
      FindFilesDialog,
      (() => {
        const findFilesRoot = ctx.state().findFilesRoot;
        const findFilesError = ctx.state().findFilesError;
        return {
          open: ctx.state().findFilesOpen,
          client,
          ...(ctx.state().workspaceId === undefined
            ? {}
            : { workspaceId: ctx.state().workspaceId }),
          scopeLabel: findFilesRoot === undefined ? '' : pathFromUri(findFilesRoot.uri),
          ...(findFilesError === undefined ? {} : { error: findFilesError }),
          searchPending: ctx.state().findFilesSearchPending,
          savedSearches: ctx.state().settings?.savedSearches ?? [],
          onSearch: (params: FindFilesSearchParams) =>
            ctx.state().findFilesController.startFindFilesSearch(params),
          onSave: (name: string, params: FindFilesSearchParams, id?: string) => {
            const root = ctx.state().findFilesRoot;
            const paneId = ctx.state().activePaneId;
            if (root === undefined || paneId === undefined) return;
            const existing = ctx.state().settings?.savedSearches.find((saved) => saved.id === id);
            const saved = {
              id: id ?? crypto.randomUUID(),
              name: name.trim(),
              pinned: existing?.pinned ?? params.conceptLabel !== undefined,
              query: searchQueryFromParams(
                root,
                params,
                ctx.state().findFilesController.activeShowHidden(paneId),
                existing?.query,
              ),
            };
            void ctx.updateSettings((settings) => ({
              ...settings,
              savedSearches: saveSearch(settings.savedSearches, saved),
            }));
          },
          onDeleteSaved: (id: string) =>
            void ctx.updateSettings((settings) => ({
              ...settings,
              savedSearches: deleteSavedSearch(settings.savedSearches, id),
            })),
          onToggleSavedPin: (id: string) =>
            void ctx.updateSettings((settings) => ({
              ...settings,
              savedSearches: toggleSavedSearchPin(settings.savedSearches, id),
            })),
          onOpenSaved: (saved: SavedSearch, target: SavedSearchOpenTarget) =>
            ctx.state().findFilesController.startSavedSearch(saved, target),
          onCancel: () => ctx.state().findFilesController.closeFindFiles(),
        };
      })(),
    ),
    m(PermanentDeleteDialog, {
      open: pendingDelete !== undefined || ctx.state().permanentDeleteRequest !== undefined,
      ...(pendingDelete === undefined || ctx.state().permanentDeleteRequest !== undefined
        ? {}
        : { operationId: pendingDelete.id }),
      ...(pendingDelete === undefined || ctx.state().permanentDeleteRequest !== undefined
        ? {}
        : {
            itemCount: pendingDelete.progress.totalItems,
            totalBytes: pendingDelete.progress.totalBytes,
          }),
      sources:
        ctx.state().permanentDeleteRequest ??
        pendingDelete?.sources.map((source) => source.location) ??
        [],
      formatSettings: ctx.state().formatSettings,
      onCancel: () => {
        if (ctx.state().permanentDeleteRequest !== undefined) {
          ctx.resolvePermanentDeleteRequest(false);
        } else if (pendingDelete !== undefined) {
          const id = pendingDelete.id;
          ctx.cancelAutoDismiss(id);
          ctx.rememberDismissedOperation(id);
          ctx.setOperations(dismissOperation(ctx.state().operations, id));
          ctx.redraw();
          void client.cancelOperation(id).catch(() => undefined);
        }
        // The dialog closing leaves DOM focus on document.body (or a now-removed row) rather
        // than back in the pane, which broke Tab-to-other-pane afterwards - restore it
        // explicitly instead of relying on the generic modal's focus-restore, which isn't aware
        // of this app's `.fm-pane` keyboard-target requirement.
        focusActivePaneAfterDeleteDialog(ctx);
      },
      onConfirm: () => {
        if (ctx.state().permanentDeleteRequest !== undefined) {
          ctx.resolvePermanentDeleteRequest(true);
          focusActivePaneAfterDeleteDialog(ctx);
          return Promise.resolve();
        }
        if (pendingDelete === undefined) return Promise.resolve();
        const id = pendingDelete.id;
        ctx.setOperations(transitionOperationState(ctx.state().operations, id, 'running'));
        ctx.redraw();
        focusActivePaneAfterDeleteDialog(ctx);
        return client
          .resolveConflict({
            operationId: id,
            resolution: 'confirm',
            applyToAllSimilar: false,
          })
          .then(() => {
            ctx.refetchAffectedPanes();
            ctx.redraw();
          })
          .catch((error: unknown) => {
            ctx.setOperations(
              transitionOperationState(ctx.state().operations, id, 'waitingForConflictResolution'),
            );
            ctx.redraw();
            throw error;
          });
      },
    }),
    m(ConflictDialog, {
      conflict: ctx.state().pendingConflict,
      canRenameExisting: (() => {
        const id = ctx.state().pendingConflict?.operationId;
        const kind = id === undefined ? undefined : ctx.state().operations.byId[id]?.kind;
        return kind === 'copy' || kind === 'move';
      })(),
      canResume: (() => {
        const conflict = ctx.state().pendingConflict;
        const kind =
          conflict === undefined
            ? undefined
            : ctx.state().operations.byId[conflict.operationId]?.kind;
        const { source, destination } = conflict ?? {};
        return (
          kind === 'copy' &&
          source?.kind === 'file' &&
          destination?.kind === 'file' &&
          source.size !== undefined &&
          destination.size !== undefined &&
          destination.size > 0 &&
          destination.size < source.size
        );
      })(),
      onResolve: (resolution, applyToAllSimilar) => {
        const conflict = ctx.state().pendingConflict;
        if (conflict === undefined) return;
        void client
          .resolveConflict({ operationId: conflict.operationId, resolution, applyToAllSimilar })
          .then(() => {
            if (ctx.state().pendingConflict?.conflictId === conflict.conflictId) {
              ctx.setPendingConflict(undefined);
              ctx.refetchAffectedPanes();
              ctx.redraw();
            }
          });
      },
    }),
    m(SshPromptDialog, {
      request: ctx.state().sshPrompt,
      connectionName: ctx
        .state()
        .connections.find((connection) => connection.id === ctx.state().sshPrompt?.connectionId)
        ?.name,
      onAnswer: (answers) => {
        const request = ctx.state().sshPrompt;
        if (request === undefined) return;
        ctx.setSshPrompt(undefined);
        void client.answerSshPrompt(request.promptId, answers).catch(() => undefined);
      },
      onCancel: () => {
        const request = ctx.state().sshPrompt;
        if (request === undefined) return;
        ctx.setSshPrompt(undefined);
        void client.answerSshPrompt(request.promptId, null).catch(() => undefined);
      },
    }),
    m(CloseLastTabDialog, {
      open: ctx.state().closeTabConfirmation !== undefined,
      onConfirm: () => {
        const confirmation = ctx.state().closeTabConfirmation;
        ctx.setCloseTabConfirmation(undefined);
        if (confirmation !== undefined) {
          ctx.state().tabController.performCloseTab(confirmation.paneId, confirmation.tabId);
        }
      },
      onCancel: () => ctx.setCloseTabConfirmation(undefined),
    }),
    m(DocumentSummaryDialog, {
      open: ds.documentSummaryDialog !== undefined,
      workspaceId: ds.documentSummaryDialog?.workspaceId ?? '',
      entry: ds.documentSummaryDialog?.entry,
      client,
      onWritten: (location) => {
        ctx.reloadViewersOf(location.uri);
        ctx.refetchAffectedPanes();
      },
      onClose: () => dialogs.cancelDocumentSummaryDialog(),
    }),
    m(FinderTagsDialog, {
      open: ds.finderTagsDialog !== undefined,
      entryName: ds.finderTagsDialog?.entry.name ?? '',
      initialTags: ds.finderTagsDialog?.tags ?? [],
      onCancel: () => dialogs.cancelFinderTagsDialog(),
      onConfirm: (tags) => {
        const request = ds.finderTagsDialog;
        dialogs.cancelFinderTagsDialog();
        if (request === undefined) return;
        void client
          .setFinderTags(request.entry.location.uri, { tags: [...tags] })
          .then((persisted) => {
            ctx.state().finderTagsLoader?.setCached(request.entry.location.uri, persisted);
          })
          .catch(() => undefined);
      },
    }),
    m(ColorTagsDialog, {
      open: ds.colorTagsDialog !== undefined,
      entryName: ds.colorTagsDialog?.entries[0]?.name ?? '',
      count: ds.colorTagsDialog?.entries.length ?? 0,
      tags: ds.colorTagsDialog?.tags ?? [],
      states: ds.colorTagsDialog?.states ?? {},
      error: ds.colorTagsDialog?.error,
      onToggle: (tagId) => void ctx.toggleColorTag(tagId),
      onCreate: (name, color) => void ctx.createColorTag(name, color),
      onUpdate: (tagId, name, color) => void ctx.updateColorTag(tagId, name, color),
      onDelete: (tagId) => void ctx.deleteColorTag(tagId),
      onClose: () => dialogs.closeColorTagsDialog(),
    }),
    m(TerminalPickerDialog, {
      open: ds.terminalPickerDialog !== undefined,
      apps: ctx.state().settings?.terminalApps ?? [],
      onCancel: () => dialogs.cancelTerminalPickerDialog(),
      onChoose: (app) => {
        const request = ds.terminalPickerDialog;
        dialogs.cancelTerminalPickerDialog();
        if (request === undefined) return;
        void client
          .invokeAction({
            actionId: 'core.openTerminalWith',
            parameters: { uri: request.directoryUri, terminal: app.name },
            context: request.context,
          })
          .catch((error: unknown) =>
            toast({ text: error instanceof Error ? error.message : t('action', 'unableToRun') }),
          );
      },
    }),
    m(TransferConfirmDialog, {
      open: ds.transferConfirmDialog !== undefined,
      message: ds.transferConfirmDialog?.message ?? '',
      onCancel: () => dialogs.answerTransferConfirm(false),
      onConfirm: () => dialogs.answerTransferConfirm(true),
    }),
    m(DownloadConfirmDialog, {
      open: ds.downloadConfirmDialog !== undefined,
      count: ds.downloadConfirmDialog?.placeholders.length ?? 0,
      totalBytes: ds.downloadConfirmDialog?.totalBytes ?? 0,
      onCancel: () => dialogs.cancelDownloadConfirmDialog(),
      onConfirm: () => {
        const request = ds.downloadConfirmDialog;
        dialogs.cancelDownloadConfirmDialog();
        if (request === undefined) return;
        const controller = dialogs.startDownloadProgress(request.placeholders.length);
        downloadAndReload(client, { load: ctx.reloadPane }, request.paneId, request.placeholders, {
          signal: controller.signal,
          onProgress: (completed) => dialogs.reportDownloadProgress(completed),
        })
          .catch((error: unknown) => {
            // A cancelled run is not an error: it stops quietly after the current file.
            if (controller.signal.aborted) return;
            toast({ text: error instanceof Error ? error.message : t('action', 'unableToRun') });
          })
          .finally(() => dialogs.finishDownloadProgress());
      },
    }),
    m(DownloadProgressDialog, {
      open: ds.downloadProgressDialog !== undefined,
      completed: ds.downloadProgressDialog?.completed ?? 0,
      count: ds.downloadProgressDialog?.count ?? 0,
      onCancel: () => ds.downloadProgressDialog?.controller.abort(),
    }),
    m(SpotlightCommentDialog, {
      open: ds.spotlightCommentDialog !== undefined,
      entryName: ds.spotlightCommentDialog?.entry.name ?? '',
      initialComment: ds.spotlightCommentDialog?.comment ?? '',
      onCancel: () => dialogs.cancelSpotlightCommentDialog(),
      onConfirm: (comment) => {
        const request = ds.spotlightCommentDialog;
        dialogs.cancelSpotlightCommentDialog();
        if (request === undefined) return;
        void client
          .setSpotlightComment(request.entry.location.uri, {
            comment: comment.trim().length === 0 ? null : comment,
          })
          .catch(() => undefined);
      },
    }),
    m(ApplicationUninstallDialog, {
      open: ds.applicationUninstallDialog !== undefined,
      productName: ds.applicationUninstallDialog?.productName ?? '',
      relatedFiles: ds.applicationUninstallDialog?.relatedFiles ?? [],
      canTrash: canUseSystemTrash([
        ...(ds.applicationUninstallDialog === undefined
          ? []
          : [ds.applicationUninstallDialog.bundle.location]),
      ]),
      onCancel: () => dialogs.cancelApplicationUninstallDialog(),
      onConfirm: (checkedRelatedFiles) => {
        const request = ds.applicationUninstallDialog;
        dialogs.cancelApplicationUninstallDialog();
        if (request === undefined) return;
        void ctx
          .state()
          .opsController.trash([request.bundle.location, ...checkedRelatedFiles])
          .then(() => ctx.refetchAffectedPanes())
          .catch(() => undefined);
        // Best-effort, fire-and-forget (task 0148 follow-up): a pinned Dock icon left pointing at
        // the now-trashed bundle is cosmetic, not something that should block or delay the actual
        // uninstall above if it fails or a host doesn't support it.
        void client
          .removeApplicationDockIcon({ location: request.bundle.location })
          .catch(() => undefined);
      },
    }),
  ];
}
