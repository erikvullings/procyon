import m from 'mithril';
import packageJson from '../../package.json' with { type: 'json' };
import type { FileManagerClient } from '../api/client/file-manager-client';
import { LazyModalPanel } from '../components/lazy-modal-panel';
import { ChecksumResultsView } from '../features/checksums/checksum-results-view';
import {
  totalReclaimableBytes,
  wouldDeleteEveryCopy,
  writeChecksumAutoOpen,
} from '../features/checksums/checksum-state';
import { DuplicateReviewView } from '../features/checksums/duplicate-review-view';
import { CommandPalette } from '../features/command-palette/command-palette';
import { menuActionsForContext } from '../features/commands/availability';
import { ContextMenu as DirectoryContextMenu } from '../features/commands/context-menu';
import { type AppDialogsContext, renderAppDialogs } from '../features/dialogs/app-dialogs';
import { vaultMenuActions } from '../features/encrypted-folders/vault-menu';
import { ShortcutsHelpDialog } from '../features/keybindings/shortcuts-help-dialog';
import {
  requestSkippingSpaceCheck,
  spaceShortfallOf,
} from '../features/operations/insufficient-space';
import { InsufficientSpaceDialog } from '../features/operations/insufficient-space-dialog';
import { dismissOperation } from '../features/operations/operation-state';
import { AppUpdateDialog } from '../features/settings/app-update-dialog';
import { LlmDiscovery } from '../features/settings/llm-discovery';
import { SemanticFolderEnrolmentPrompt } from '../features/settings/semantic-library-management';
import type { TerminalPermissions } from '../features/terminal/permissions-command';
import type { TerminalRemember } from '../features/terminal/remember-command';
import {
  TerminalDrawer,
  type TerminalModels,
  type TerminalPaneContext,
} from '../features/terminal/terminal-drawer';
import { isTerminalVisible } from '../features/terminal/terminal-state';
import { WalkthroughPanel } from '../features/walkthroughs/walkthrough-panel';
import { errorText, t } from '../i18n';
import type { DraftNoteRequest, Location, Operation, PaneId, Settings } from '../models';
import { CHECKSUM_ALGORITHMS, checksumAlgorithmLabel } from '../models';
import { toast } from '../utilities/toast';
import type { createActionsWiring } from './actions-wiring';
import { capabilities, terminalAvailable } from './capabilities';
import type { createKnowledgeWiring } from './knowledge-wiring';
import { isOverlayOpen, setOverlay } from './overlays';
import { panels, setPanel, setUi, ui } from './panels';
import { requests, setRequest } from './requests';
import type { createSettingsWiring } from './settings-wiring';
import type { ShellDialog } from './shell-chrome';
import type { ShellState } from './shell-state';
import type { createTreeWiring } from './tree-wiring';

/** What the overlay dialogs draw from: the shell state, this render's values and shell helpers. */
export interface ShellOverlaysContext {
  readonly shellState: ShellState;
  readonly client: FileManagerClient;
  readonly pendingDelete: Operation | undefined;
  readonly appDialogsContext: AppDialogsContext;
  readonly contextMenu: ReturnType<typeof requests>['contextMenu'];
  readonly semanticEnrolmentRequest: ReturnType<typeof requests>['semanticEnrolmentRequest'];
  readonly currentSettings: ReturnType<typeof ui>['currentSettings'];
  readonly currentWorkspace: ReturnType<typeof ui>['workspace'];
  readonly availableAppUpdate: ReturnType<typeof ui>['availableAppUpdate'];
  readonly actionsWiring: ReturnType<typeof createActionsWiring>;
  readonly knowledgeWiring: ReturnType<typeof createKnowledgeWiring>;
  readonly treeWiring: ReturnType<typeof createTreeWiring>;
  readonly terminal: {
    readonly paneContext: () => TerminalPaneContext;
    readonly folderNames: (location: Location) => Promise<readonly string[]>;
    readonly models: TerminalModels;
    readonly followFolder: (host: string, path: string) => void;
    readonly permissions: TerminalPermissions;
    readonly remember: TerminalRemember;
    readonly toggle: () => void;
  };
  readonly activeDirectory: () => { paneId: PaneId; location: Location } | undefined;
  readonly activeTabKey: (paneId: PaneId) => string;
  readonly updateLocationSettings: (
    client: FileManagerClient,
    update: (settings: Settings) => Settings,
  ) => Promise<void>;
  readonly openNewFromTemplate: (location: Location | undefined, templateId?: string) => void;
  readonly checksumDialogButtons: () => { label: string; onclick: () => void }[];
  readonly duplicateDialogButtons: () => { label: string; onclick: () => void }[];
}

/**
 * The shell's overlay dialogs and panels drawn after the workspace: terminal drawer, command
 * palette, context menu, help, about, update, space and the checksum/duplicate results.
 */
export function shellOverlays(ctx: ShellOverlaysContext): readonly ShellDialog[] {
  const {
    shellState,
    client,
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
    terminal,
    activeDirectory,
    activeTabKey,
    updateLocationSettings,
    openNewFromTemplate,
    checksumDialogButtons,
    duplicateDialogButtons,
  } = ctx;
  return [
    {
      id: 'TerminalDrawer',
      when: () => terminalAvailable(shellState),
      render: () =>
        m(TerminalDrawer, {
          open: isTerminalVisible(
            shellState.openTerminalTabKeys,
            treeWiring.activeTerminalTabKey(),
          ),
          tabKey: treeWiring.activeTerminalTabKey(),
          location: activeDirectory()?.location,
          client: shellState.client.terminal,
          agentFiles: shellState.client,
          shellIntegration: currentSettings?.terminalShellIntegration ?? 'unset',
          paneContext: terminal.paneContext,
          listFolder: terminal.folderNames,
          models: terminal.models,
          permissions: terminal.permissions,
          remember: terminal.remember,
          followPane: currentSettings?.terminalFollowPane ?? true,
          scrollback: currentSettings?.terminalScrollback,
          onOpenUrl: (url: string) => void shellState.client.openExternalUrl(url),
          autoRunReadOnly: currentSettings?.terminalAutoRunReadOnly ?? true,
          allowFileWrites: currentSettings?.terminalAllowFileWrites ?? true,
          allowWeb: currentSettings?.assistantWebAccess ?? true,
          onFollowFolder: terminal.followFolder,
          assistantEnabled:
            shellState.client.terminal.hasAssistant !== false &&
            (currentSettings?.terminalAssistant ?? true),
          registerInsert: (insert) => {
            shellState.insertIntoTerminal = insert;
          },
          workspaceId: currentWorkspace?.id,
          registerSaveAsNote: (save) => {
            shellState.saveTerminalNote = save;
          },
          // Drafting a note needs the assistant, which only the desktop terminal has.
          ...(shellState.client.terminal.hasAssistant === false
            ? {}
            : {
                onSaveAsNote: (request: DraftNoteRequest) =>
                  void shellState.notesController?.saveTerminalSession(request),
              }),
          onNoteProposal: (proposal) => void shellState.notesController?.showProposal(proposal),
          onShellIntegrationChoice: async (choice) => {
            await updateLocationSettings(shellState.client, (settings) => ({
              ...settings,
              terminalShellIntegration: choice,
            }));
            // A host built before this setting existed drops the field and answers
            // `unset`; say so instead of asking again silently.
            if (currentSettings?.terminalShellIntegration !== choice) {
              throw new Error('The desktop host did not store the terminal setting.');
            }
          },
          onToggle: terminal.toggle,
          onSwitchPane: () => {
            if (currentWorkspace === undefined) return;
            const index = currentWorkspace.paneOrder.indexOf(currentWorkspace.activePaneId);
            const nextPaneId =
              currentWorkspace.paneOrder[(index + 1) % currentWorkspace.paneOrder.length];
            if (nextPaneId !== undefined) shellState.focusPane?.(nextPaneId);
          },
          onCycleTab: (direction) => {
            if (currentWorkspace === undefined) return;
            const paneId = currentWorkspace.activePaneId;
            shellState.tabController.cycleTab(paneId, direction);
            shellState.focusPane?.(paneId);
          },
          onFocusFolder: () => {
            if (currentWorkspace !== undefined)
              shellState.focusPane?.(currentWorkspace.activePaneId);
          },
          registerFocus: (focus) => {
            shellState.focusTerminal = focus;
          },
          registerDisposeTab: (dispose) => {
            shellState.disposeTerminalTab = dispose;
          },
        }),
    },
    {
      id: 'ClipboardMessage',
      when: () => requests(shellState).clipboardMessage !== undefined,
      render: () =>
        m('.fm-clipboard-message', { role: 'alert' }, [
          m('span.fm-clipboard-message-text', requests(shellState).clipboardMessage),
          m(
            'button.fm-clipboard-dismiss.btn-flat',
            {
              type: 'button',
              'aria-label': t('button', 'dismiss'),
              title: t('button', 'dismiss'),
              onclick: () => {
                setRequest(shellState, 'clipboardMessage', undefined);
              },
            },
            m('i.material-icons', { 'aria-hidden': 'true' }, 'close'),
          ),
        ]),
    },
    {
      id: 'CommandPalette',
      render: () =>
        m(CommandPalette, {
          open: isOverlayOpen(shellState, 'commandPalette'),
          actions: actionsWiring.actionsWithFavourites(),
          recency: shellState.commandPaletteRecency,
          context: shellState.actionCommandController.actionContext(),
          availabilityContext: shellState.actionCommandController.commandAvailabilityContext(),
          platform: ui(shellState).platform,
          onClose: () => {
            setOverlay(shellState, 'commandPalette', false);
          },
          onInvoke: shellState.actionCommandController.invokePaletteAction,
          calculate: (expression) => shellState.client.calculate(expression),
          onCopyResult: (value) => {
            const failed = () => toast({ text: t('tools', 'copyFailed') });
            if (navigator.clipboard === undefined) failed();
            else
              void navigator.clipboard
                .writeText(value)
                .then(() => toast({ text: t('calculator', 'copied') }), failed);
          },
        }),
    },
    {
      id: 'SemanticEnrolmentModal',
      render: () =>
        m(LazyModalPanel, {
          title: t('ragAsk', 'includeFolderTitle'),
          className: 'fm-dense-modal fm-semantic-enrolment-modal',
          isOpen: semanticEnrolmentRequest !== undefined,
          closeOnEsc: true,
          onToggle: (open: boolean) => {
            if (!open) {
              const returnToAsk = ui(shellState).semanticEnrolmentReturnToAsk;
              setRequest(shellState, 'semanticEnrolmentRequest', undefined);
              setUi(shellState, 'semanticEnrolmentReturnToAsk', false);
              if (returnToAsk) knowledgeWiring.openRagAsk();
            }
          },
          ...(semanticEnrolmentRequest === undefined
            ? {}
            : {
                description: m(
                  '.fm-semantic-enrolment-content',
                  m(SemanticFolderEnrolmentPrompt, {
                    client: client,
                    workspaceId: semanticEnrolmentRequest.workspaceId,
                    location: semanticEnrolmentRequest.location,
                    onEnrolled: () => {
                      setRequest(shellState, 'semanticEnrolmentRequest', undefined);
                      setUi(shellState, 'semanticEnrolmentReturnToAsk', false);
                      knowledgeWiring.openRagAsk();
                    },
                    onCancel: () => {
                      setRequest(shellState, 'semanticEnrolmentRequest', undefined);
                    },
                  }),
                ),
              }),
        }),
    },
    {
      id: 'DirectoryContextMenu',
      render: () =>
        m(DirectoryContextMenu, {
          open: contextMenu !== undefined,
          x: contextMenu?.x ?? 0,
          y: contextMenu?.y ?? 0,
          actions:
            contextMenu === undefined
              ? []
              : [
                  ...menuActionsForContext(
                    [
                      ...actionsWiring.localisedRegisteredActions(),
                      ...actionsWiring.mediaQueueActions(),
                    ],
                    shellState.actionCommandController.commandAvailabilityContext(
                      contextMenu.entries,
                      contextMenu.paneId,
                    ),
                  ),
                  ...vaultMenuActions(
                    contextMenu.entries,
                    shellState.directories.get(activeTabKey(contextMenu.paneId))?.location,
                  ),
                ],
          onClose: () => {
            setRequest(shellState, 'contextMenu', undefined);
          },
          ...(contextMenu !== undefined &&
          [...shellState.pluginByPane].some(
            ([paneId, panel]) =>
              paneId !== contextMenu?.paneId &&
              currentWorkspace?.panesById[paneId]?.activeTabId === panel.tabId,
          )
            ? {
                placementBounds: () =>
                  document
                    .querySelector<HTMLElement>(`[data-pane-id="${contextMenu?.paneId}"]`)
                    ?.getBoundingClientRect(),
              }
            : {}),
          onInvoke: shellState.actionCommandController.invokeContextMenuAction,
          platform: ui(shellState).platform,
          ...(contextMenu !== undefined
            ? {
                newSubmenu: {
                  title: t('contextMenu', 'newSubmenu'),
                  load: () =>
                    shellState.client.listFileTemplates().then((entries) =>
                      entries.map((entry) => ({
                        id: entry.id,
                        label: entry.label,
                        ...(entry.source === 'app'
                          ? {}
                          : {
                              detail:
                                entry.source === 'folder'
                                  ? `${t('newFromTemplate', 'folderSource')}: ${entry.sourceName ?? ''}`
                                  : `${t('newFromTemplate', 'pluginSource')}: ${entry.sourceName ?? ''}`,
                            }),
                      })),
                    ),
                  // The folder of the pane whose menu it is, not the active pane's (the menu can be
                  // opened on the inactive pane).
                  onChoose: (id: string) => {
                    const paneId = contextMenu?.paneId;
                    const location =
                      paneId === undefined
                        ? undefined
                        : shellState.directories.get(activeTabKey(paneId))?.location;
                    openNewFromTemplate(location, id);
                  },
                },
              }
            : {}),
          ...(ui(shellState).platform === 'macos' &&
          ui(shellState).runtimeKind === 'tauri' &&
          contextMenu?.entries.length === 1 &&
          contextMenu.entries[0]?.location.providerId === 'local' &&
          contextMenu.entries[0]?.kind === 'file'
            ? {
                openWithSubmenu: {
                  load: () => {
                    const location = contextMenu?.entries[0]?.location;
                    if (location === undefined) {
                      return Promise.reject(
                        new Error('Open With selection is no longer available'),
                      );
                    }
                    return shellState.client.listOpenWithApplications(location);
                  },
                  iconFor: (path: string) => {
                    const url = new URL('file:///');
                    url.pathname = path;
                    return shellState.client.getFileIcon(url.href);
                  },
                  onChoose: (applicationPath: string) => {
                    const location = contextMenu?.entries[0]?.location;
                    if (location === undefined) {
                      toast({ text: t('contextMenu', 'openWithFailed') });
                      return;
                    }
                    void shellState.client
                      .openWithApplication(location, applicationPath)
                      .catch((error: unknown) => {
                        console.error('Failed to open with selected application', error);
                        toast({ text: t('contextMenu', 'openWithFailed') });
                      });
                  },
                  onOther: () => {
                    const location = contextMenu?.entries[0]?.location;
                    if (location === undefined) {
                      toast({ text: t('contextMenu', 'openWithFailed') });
                      return;
                    }
                    void shellState.client
                      .openWithAnyApplication(location)
                      .catch((error: unknown) => {
                        console.error('Failed to open application picker', error);
                        toast({ text: t('contextMenu', 'openWithFailed') });
                      });
                  },
                },
              }
            : {}),
          ...(capabilities(shellState).platformContextMenuSupported &&
          contextMenu !== undefined &&
          contextMenu.entries.length > 0 &&
          contextMenu.entries.every((entry) => entry.location.providerId === 'local') &&
          (ui(shellState).platform === 'macos' || ui(shellState).platform === 'windows')
            ? {
                platformSubmenu: {
                  title:
                    ui(shellState).platform === 'macos'
                      ? t('contextMenu', 'services')
                      : t('contextMenu', 'sendTo'),
                  onOpen: () => {
                    const locations = contextMenu?.entries.map((entry) => entry.location) ?? [];
                    void shellState.client.showPlatformContextMenu(locations).catch(() => {
                      toast({ text: t('contextMenu', 'platformMenuFailed') });
                    });
                  },
                },
              }
            : {}),
        }),
    },
    {
      id: 'ShortcutsHelpDialog',
      render: () =>
        m(ShortcutsHelpDialog, {
          open: isOverlayOpen(shellState, 'shortcutsHelp'),
          actions: actionsWiring.localisedRegisteredActions(),
          keybindings: currentSettings?.keybindings ?? {},
          platform: ui(shellState).platform,
          runtime: ui(shellState).keybindingRuntime,
          onClose: () => {
            setOverlay(shellState, 'shortcutsHelp', false);
          },
        }),
    },
    {
      id: 'AboutModal',
      render: () =>
        m(LazyModalPanel, {
          title: t('menu', 'about'),
          description: m('.fm-about-dialog', [
            m('img.fm-about-icon', { src: '/favicon-96x96.png', alt: '' }),
            m('p', t('shell', 'title')),
            m(
              'p.fm-about-version',
              t('shell', 'aboutVersion', {
                version: ui(shellState).appVersion ?? packageJson.version,
              }),
            ),
            m('p.fm-about-developer', t('shell', 'aboutDeveloper', { developer: 'Erik Vullings' })),
            m(
              'p.fm-about-repository',
              m(
                'a',
                {
                  href: 'https://github.com/erikvullings/procyon',
                  target: '_blank',
                  rel: 'noopener noreferrer',
                },
                t('shell', 'aboutRepository'),
              ),
            ),
          ]),
          isOpen: isOverlayOpen(shellState, 'about'),
          closeOnEsc: true,
          onToggle: (open: boolean) => {
            if (!open) setOverlay(shellState, 'about', false);
          },
        }),
    },
    {
      id: 'AppUpdateDialog',
      render: () =>
        m(AppUpdateDialog, {
          client: client,
          ...(availableAppUpdate === undefined ? {} : { update: availableAppUpdate }),
          onLater: () => {
            setUi(shellState, 'availableAppUpdate', undefined);
          },
        }),
    },
    {
      id: 'InsufficientSpaceDialog',
      render: () =>
        m(InsufficientSpaceDialog, {
          shortfall: Object.values(panels(shellState).operations.byId)
            .filter((operation): operation is Operation => operation !== undefined)
            .filter((operation) => !panels(shellState).answeredSpaceShortfalls.has(operation.id))
            .map((operation) =>
              spaceShortfallOf(operation, panels(shellState).operations.failuresById[operation.id]),
            )
            .find((shortfall) => shortfall !== undefined),
          onCancel: (shortfall) => {
            setPanel(
              shellState,
              'answeredSpaceShortfalls',
              new Set(panels(shellState).answeredSpaceShortfalls).add(shortfall.operation.id),
            );
          },
          onProceed: (shortfall) => {
            setPanel(
              shellState,
              'answeredSpaceShortfalls',
              new Set(panels(shellState).answeredSpaceShortfalls).add(shortfall.operation.id),
            );
            void client
              .startOperation(requestSkippingSpaceCheck(shortfall.operation))
              .then(() => {
                setPanel(
                  shellState,
                  'operations',
                  dismissOperation(panels(shellState).operations, shortfall.operation.id),
                );
                m.redraw();
              })
              .catch((error: unknown) => {
                toast({ text: errorText(error) });
              });
          },
        }),
    },
    {
      id: 'AppDialogs',
      render: () => renderAppDialogs(client, pendingDelete, appDialogsContext),
    },
    {
      id: 'ChecksumModal',
      render: () =>
        m(LazyModalPanel, {
          title: t('checksums', 'title'),
          className: 'fm-results-modal fm-checksum-modal',
          isOpen: isOverlayOpen(shellState, 'checksum'),
          closeOnEsc: true,
          // Closing keeps a running job alive; it stays reachable from the activity popover.
          onToggle: (open: boolean) => {
            if (!open) setOverlay(shellState, 'checksum', false);
          },
          description: m(ChecksumResultsView, {
            algorithms:
              panels(shellState).checksumState.algorithms.length > 0
                ? panels(shellState).checksumState.algorithms
                : CHECKSUM_ALGORITHMS,
            entries: panels(shellState).checksumState.entries,
            totalEntries: panels(shellState).checksumState.totalEntries,
            isComplete: panels(shellState).checksumState.isComplete,
            isCancelled: panels(shellState).checksumState.isCancelled,
            ...(panels(shellState).checksumState.verification === undefined
              ? {}
              : { verification: panels(shellState).checksumState.verification }),
            ...(panels(shellState).checksumState.error === undefined
              ? {}
              : { error: panels(shellState).checksumState.error }),
            onCopy: (algorithm) => {
              void shellState.checksumController.copyChecksums(algorithm).then(async (content) => {
                if (content === undefined) return;
                await navigator.clipboard?.writeText(content);
                toast({
                  text: t('checksums', 'copiedToast', {
                    algorithm: checksumAlgorithmLabel(algorithm),
                  }),
                });
              });
            },
            ...(panels(shellState).checksumState.savedTo === undefined
              ? {}
              : { savedTo: panels(shellState).checksumState.savedTo }),
            suggestedFileName: (algorithm) =>
              shellState.checksumController.suggestedFileName(algorithm),
            onSave: (algorithm, fileName) => {
              void shellState.checksumController.saveChecksumFile(algorithm, fileName);
            },
            onVerify: (content) => shellState.checksumController.verifyAgainst(content),
            onCancel: () => {
              setOverlay(shellState, 'checksum', false);
              shellState.checksumController.cancelChecksums();
            },
            hasJob: panels(shellState).checksumState.jobId !== undefined,
            autoOpen: shellState.checksumAutoOpen,
            onAutoOpenChange: (value) => {
              shellState.checksumAutoOpen = value;
              writeChecksumAutoOpen(value);
            },
          }),
          buttons: checksumDialogButtons(),
        }),
    },
    {
      id: 'DuplicateModal',
      render: () =>
        m(LazyModalPanel, {
          title: t('checksums', 'duplicateFiles'),
          className: 'fm-results-modal fm-duplicate-modal',
          isOpen: isOverlayOpen(shellState, 'duplicates'),
          closeOnEsc: true,
          // Closing keeps a running scan alive; it stays reachable from the activity popover.
          onToggle: (open: boolean) => {
            if (!open) setOverlay(shellState, 'duplicates', false);
          },
          description: m(DuplicateReviewView, {
            groups: panels(shellState).duplicateState.groups,
            isComplete: panels(shellState).duplicateState.isComplete,
            isCancelled: panels(shellState).duplicateState.isCancelled,
            warningsCount: panels(shellState).duplicateState.warningsCount,
            selectedUris: panels(shellState).duplicateState.selectedUris,
            totalReclaimableBytes: totalReclaimableBytes(panels(shellState).duplicateState),
            ...(panels(shellState).duplicateState.progress === undefined
              ? {}
              : { progress: panels(shellState).duplicateState.progress }),
            ...(panels(shellState).duplicateState.error === undefined
              ? {}
              : { error: panels(shellState).duplicateState.error }),
            isLastCopy: (uri) => wouldDeleteEveryCopy(panels(shellState).duplicateState, uri),
            onToggle: (uri) => shellState.checksumController.toggleDuplicateSelection(uri),
            onDeleteSelected: () => shellState.checksumController.deleteSelectedDuplicates(),
            onSelectKeeping: (rule) => shellState.checksumController.selectDuplicatesKeeping(rule),
            onClearSelection: () => shellState.checksumController.clearDuplicateSelection(),
            formatSettings: ui(shellState).currentEntryFormatSettings,
          }),
          buttons: duplicateDialogButtons(),
        }),
    },
  ];
}

/** What the first-run and walkthrough dialogs need. */
export interface ShellIntroContext {
  readonly shellState: ShellState;
  readonly client: FileManagerClient;
  readonly knowledgeWiring: ReturnType<typeof createKnowledgeWiring>;
  readonly settingsWiring: ReturnType<typeof createSettingsWiring>;
  /** Remembers that the first-run assistant asked for a cloud endpoint before opening Settings. */
  readonly onConnectFirstRunCloud: () => void;
}

/** The dialogs drawn before the workspace: model discovery, walkthrough panel and invitation. */
export function shellIntro(ctx: ShellIntroContext): readonly ShellDialog[] {
  const { shellState, client, knowledgeWiring, settingsWiring, onConnectFirstRunCloud } = ctx;
  return [
    {
      id: 'LlmDiscovery',
      render: () =>
        m(LlmDiscovery, {
          client: client,
          firstRun: true,
          settingsOpen: ui(shellState).settingsDialogOpen,
          onConnectCloud: () => {
            onConnectFirstRunCloud();
            settingsWiring.openSettingsDialog('llm');
          },
          onConfigured: () => {
            void knowledgeWiring.refreshSemanticAssistantAvailability();
          },
        }),
    },
    {
      id: 'WalkthroughPanel',
      when: () => isOverlayOpen(shellState, 'walkthroughs'),
      render: () =>
        m(WalkthroughPanel, {
          selected: ui(shellState).selectedWalkthrough,
          onSelect: (id) => {
            setUi(shellState, 'selectedWalkthrough', id);
          },
          onClose: () => {
            setOverlay(shellState, 'walkthroughs', false);
            document.querySelector<HTMLButtonElement>('.fm-help-trigger')?.focus();
          },
        }),
    },
    {
      id: 'WalkthroughInvitation',
      when: () => ui(shellState).walkthroughInvitationVisible,
      render: () =>
        m('aside.fm-walkthrough-invitation', { 'aria-label': t('walkthroughs', 'invitation') }, [
          m('span.fm-walkthrough-invitation-copy', t('walkthroughs', 'invitation')),
          m(
            'button.fm-walkthrough-invitation-action',
            {
              type: 'button',
              onclick: () => {
                setUi(shellState, 'walkthroughInvitationVisible', false);
                setUi(shellState, 'selectedWalkthrough', 'basics');
                setOverlay(shellState, 'walkthroughs', true);
              },
            },
            t('walkthroughs', 'watch'),
          ),
          m(
            'button.fm-walkthrough-invitation-dismiss',
            {
              type: 'button',
              'aria-label': t('walkthroughs', 'dismiss'),
              onclick: () => {
                setUi(shellState, 'walkthroughInvitationVisible', false);
              },
            },
            m(
              'svg',
              {
                viewBox: '0 0 16 16',
                width: 16,
                height: 16,
                fill: 'none',
                stroke: 'currentColor',
                'stroke-width': 2,
                'aria-hidden': 'true',
              },
              m('path', { d: 'M4 4l8 8M12 4l-8 8' }),
            ),
          ),
        ]),
    },
  ];
}
