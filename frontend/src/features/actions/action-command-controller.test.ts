import { afterEach, describe, expect, it, vi } from 'vitest';
import { createFileManagerClient } from '../../api/client/create-client';
import type { ActionDescriptor, EntryId, EntrySummary, PaneId } from '../../models';
import type { PaneDirectoryView } from '../navigation/navigation';
import { withParentEntry } from '../panes/parent-entry';
import {
  type ActionCommandControllerContext,
  type ActionCommandControllerState,
  createActionCommandController,
} from './action-command-controller';

function uninstallAction(): ActionDescriptor {
  return {
    id: 'core.uninstallApplication',
    title: 'Uninstall Application…',
    category: 'fileOperations',
    defaultShortcuts: [],
    contextRequirements: { featureAvailable: true, requiresSingleSelection: true },
    source: { kind: 'core' },
  };
}

function documentSummaryAction(): ActionDescriptor {
  return {
    id: 'core.documentSummary',
    title: 'Summarize document…',
    category: 'fileOperations',
    defaultShortcuts: [],
    contextRequirements: { featureAvailable: true, requiresSingleSelection: true },
    source: { kind: 'core' },
  };
}

function bundleEntry(): EntrySummary {
  return {
    id: 'widget-app' as EntryId,
    location: { providerId: 'local', uri: 'file:///Applications/Widget.app' },
    name: 'Widget.app',
    kind: 'file',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  };
}

type ContextOverrides = Omit<Partial<ActionCommandControllerContext>, 'state'> & {
  state?: () => Partial<ActionCommandControllerState>;
  /** Supplies the client (and lets a test assert it is never read); throws when absent. */
  getClient?: () => ActionCommandControllerState['client'];
};

/** `base` with `patch` on top; getters (for example one that throws) are carried over lazily. */
function mergeState(
  base: ActionCommandControllerState,
  patch: Partial<ActionCommandControllerState> | undefined,
): ActionCommandControllerState {
  return Object.defineProperties(
    {},
    { ...Object.getOwnPropertyDescriptors(base), ...Object.getOwnPropertyDescriptors(patch ?? {}) },
  ) as ActionCommandControllerState;
}

/** Minimal fake satisfying every context member; only what a given test cares about is configured. */
function fakeContext(overrides: ContextOverrides = {}): ActionCommandControllerContext {
  const baseState: ActionCommandControllerState = {
    commandPaletteOpen: false,
    contextMenu: undefined,
    commandPaletteRecency: new Map(),
    activeDirectory: undefined,
    selections: new Map(),
    directories: new Map(),
    currentSettings: undefined,
    get client() {
      if (overrides.getClient !== undefined) return overrides.getClient();
      throw new Error('not needed for this test');
    },
    registeredActions: [],
    plugins: [],
    workspace: undefined,
    get navigation(): ActionCommandControllerState['navigation'] {
      throw new Error('not needed for this test');
    },
    get opsController(): ActionCommandControllerState['opsController'] {
      throw new Error('not needed for this test');
    },
    getSelectedEntries: () => [],
    clipboard: { locations: [] },
    openTerminalSupported: false,
    browserTransferSupported: false,
  };
  return {
    setCommandPaletteOpen: () => {},
    setContextMenu: () => {},
    getActiveTabKey: (paneId) => paneId,
    dispatchSelectionAction: () => false,
    openPluginPane: () => 'opened',
    replaceClipboard: () => {},
    toast: () => {},
    openCreateDirectory: () => {},
    openNewFromTemplate: () => {},
    setArchiveCreateRequest: () => {},
    openFinderTagsDialog: () => {},
    openColorTagsDialog: () => {},
    openSpotlightCommentDialog: () => {},
    openDownloadConfirmDialog: () => {},
    openTerminalPickerDialog: () => {},
    calculateChecksums: () => {},
    findDuplicates: () => {},
    openDiskUsage: () => {},
    openPropertiesForActivePane: () => {},
    openMultiRenameForActivePane: () => {},
    toggleBranchView: () => {},
    openDocumentHub: () => {},
    toggleSyncBrowsing: () => {},
    openSemanticAssistant: () => {},
    openChat: () => {},
    openKnowledgeSearch: () => {},
    openThemes: () => {},
    uninstallApplication: () => {},
    calculateFolderSize: () => {},
    openLightbox: () => {},
    toggleDirectoryTree: () => {},
    toggleOperationCentre: () => {},
    redraw: () => {},
    ...overrides,
    state: () => mergeState(baseState, overrides.state?.()),
  };
}

describe('SPA panel cursor activation', () => {
  it('opens only the SVG under the cursor even when another file is marked', async () => {
    const paneId = 'pane-1';
    const marked = bundleEntry();
    const svg: EntrySummary = {
      ...marked,
      id: 'drawing' as EntryId,
      name: 'drawing.SVG',
      location: { providerId: 'local', uri: 'file:///drawing.SVG' },
    };
    const openPluginPane = vi.fn().mockReturnValue('opened');
    const toast = vi.fn();
    const context = fakeContext({
      state: () => ({
        activeDirectory: { paneId, location: { providerId: 'local', uri: 'file:///' } },
        selections: new Map([[paneId, { selectedEntryIds: [marked.id], cursorEntryId: svg.id }]]),
        directories: new Map([
          [paneId, { state: { type: 'loaded' }, entries: [marked, svg], hasMore: false }],
        ]),
        plugins: [
          {
            id: 'example.svgo',
            name: 'SVGO',
            version: '1',
            description: '',
            enabled: true,
            spaPanel: { actionId: 'example.svgo.open', extensions: ['svg'] },
          },
        ],
      }),
      openPluginPane,
      toast,
    });
    const controller = createActionCommandController(context);
    const invocation = {
      paneId,
      cursorEntryId: svg.id,
      selectedEntryIds: [marked.id],
    };
    controller.invokeActionById('example.svgo.open', undefined, invocation);
    expect(openPluginPane).toHaveBeenCalledWith(
      paneId,
      expect.objectContaining({ id: 'example.svgo' }),
      'example.svgo.open',
      svg,
    );
    expect(toast).not.toHaveBeenCalled();

    openPluginPane.mockReturnValueOnce('unavailable');
    controller.invokeActionById('example.svgo.open', undefined, invocation);
    expect(toast).toHaveBeenCalledWith({ text: 'Unable to run command.' });
  });

  it('does not open a panel for a non-SVG cursor', () => {
    const entry = bundleEntry();
    const openPluginPane = vi.fn();
    const context = fakeContext({
      state: () => ({
        activeDirectory: {
          paneId: 'pane-1',
          location: { providerId: 'local', uri: 'file:///' },
        },
        selections: new Map([['pane-1', { selectedEntryIds: [], cursorEntryId: entry.id }]]),
        directories: new Map([
          ['pane-1', { state: { type: 'loaded' }, entries: [entry], hasMore: false }],
        ]),
        plugins: [
          {
            id: 'example.svgo',
            name: 'SVGO',
            version: '1',
            description: '',
            enabled: true,
            spaPanel: { actionId: 'example.svgo.open', extensions: ['svg'] },
          },
        ],
      }),
      openPluginPane,
    });
    createActionCommandController(context).invokeActionById('example.svgo.open', undefined, {
      paneId: 'pane-1',
      cursorEntryId: entry.id,
    });
    expect(openPluginPane).not.toHaveBeenCalled();
  });

  it('does not open SVGO for a remote SVG even through direct action invocation', () => {
    const svg = {
      ...bundleEntry(),
      id: 'remote-svg' as EntryId,
      name: 'drawing.svg',
      location: { providerId: 'sftp', uri: 'sftp://host/drawing.svg' },
    };
    const openPluginPane = vi.fn();
    const toast = vi.fn();
    const context = fakeContext({
      state: () => ({
        activeDirectory: {
          paneId: 'pane-1',
          location: { providerId: 'sftp', uri: 'sftp://host/' },
        },
        selections: new Map([['pane-1', { selectedEntryIds: [], cursorEntryId: svg.id }]]),
        directories: new Map([
          ['pane-1', { state: { type: 'loaded' }, entries: [svg], hasMore: false }],
        ]),
        plugins: [
          {
            id: 'procyon.svgo',
            name: 'SVGO',
            version: '1',
            description: '',
            enabled: true,
            spaPanel: { actionId: 'procyon.svgo.open', extensions: ['svg'] },
          },
        ],
      }),
      openPluginPane,
      toast,
    });
    createActionCommandController(context).invokeActionById('procyon.svgo.open', undefined, {
      paneId: 'pane-1',
      cursorEntryId: svg.id,
    });
    expect(openPluginPane).not.toHaveBeenCalled();
    expect(toast).toHaveBeenCalledWith({ text: 'SVGO can edit only local SVG files' });
  });
});

describe('action-command-controller uninstallApplication wiring', () => {
  it('opens the document-summary flow without invoking the synchronous backend action', () => {
    const paneId = 'pane-1' as PaneId;
    const file = bundleEntry();
    const directory: PaneDirectoryView = {
      state: { type: 'loaded' },
      entries: [file],
      hasMore: false,
    };
    const openDocumentSummary = vi.fn();
    const context = fakeContext({
      state: () => ({
        registeredActions: [documentSummaryAction()],
        directories: new Map([[paneId, directory]]),
      }),
      getActiveTabKey: () => paneId,
      openDocumentSummary,
    });

    createActionCommandController(context).invokePaletteAction(documentSummaryAction(), undefined, {
      paneId,
      selectedEntryIds: [file.id],
    });

    expect(openDocumentSummary).toHaveBeenCalledWith(paneId, file);
  });

  it('dispatches client.openSettings from the command palette to the settings dialog', () => {
    const openSettings = vi.fn();
    const getClient = vi.fn();
    const settings = {
      id: 'client.openSettings',
      title: 'Settings',
      category: 'tools',
      defaultShortcuts: [],
      contextRequirements: {},
      source: { kind: 'core' as const },
    };
    const context = fakeContext({
      state: () => ({
        registeredActions: [settings],
      }),
      openSettings,
      getClient,
    });

    createActionCommandController(context).invokePaletteAction(settings, undefined, {});

    expect(openSettings).toHaveBeenCalledOnce();
    expect(getClient).not.toHaveBeenCalled();
  });

  it('dispatches client.searchKnowledge to the knowledge search dialog (task 0206)', () => {
    const openKnowledgeSearch = vi.fn();
    const getClient = vi.fn();
    const searchKnowledge = {
      id: 'client.searchKnowledge',
      title: 'Search Knowledge…',
      category: 'tools',
      defaultShortcuts: [{ key: 'k', ctrl: true, shift: true }],
      contextRequirements: {},
      source: { kind: 'core' as const },
    };
    const context = fakeContext({
      state: () => ({
        registeredActions: [searchKnowledge],
      }),
      openKnowledgeSearch,
      getClient,
    });

    createActionCommandController(context).invokePaletteAction(searchKnowledge, undefined, {});

    expect(openKnowledgeSearch).toHaveBeenCalledOnce();
    expect(getClient).not.toHaveBeenCalled();
  });

  it('dispatches client.exploreThemes to the themes dialog without the backend invoke (task 0284)', () => {
    const openThemes = vi.fn();
    const getClient = vi.fn();
    const exploreThemes = {
      id: 'client.exploreThemes',
      title: 'Explore themes',
      category: 'tools',
      defaultShortcuts: [],
      contextRequirements: {},
      source: { kind: 'core' as const },
    };
    const context = fakeContext({
      state: () => ({
        registeredActions: [exploreThemes],
      }),
      openThemes,
      getClient,
    });

    createActionCommandController(context).invokePaletteAction(exploreThemes, undefined, {});

    expect(openThemes).toHaveBeenCalledOnce();
    expect(getClient).not.toHaveBeenCalled();
  });

  it('routes client.* actions the shell handles (audio queue) without the backend invoke', () => {
    const invokeClientAction = vi.fn().mockReturnValue(true);
    const getClient = vi.fn();
    const play = {
      id: 'client.play',
      title: 'Play',
      category: 'tools',
      defaultShortcuts: [],
      contextRequirements: { requiresSelection: true },
      source: { kind: 'core' as const },
    };
    const context = fakeContext({ invokeClientAction, getClient });

    createActionCommandController(context).invokePaletteAction(play, undefined, {
      selectedEntryIds: ['a' as EntryId],
    });

    expect(invokeClientAction).toHaveBeenCalledWith('client.play', {
      selectedEntryIds: ['a'],
    });
    expect(getClient).not.toHaveBeenCalled();
  });

  it('applies palette selection actions to the pane instead of the backend invoke', () => {
    const dispatchSelectionAction = vi.fn().mockReturnValue(true);
    const getClient = vi.fn();
    const context = fakeContext({ dispatchSelectionAction, getClient });
    const controller = createActionCommandController(context);
    const action = (id: string) => ({
      id,
      title: id,
      category: 'selection',
      defaultShortcuts: [],
      contextRequirements: {},
      source: { kind: 'core' as const },
    });

    controller.invokePaletteAction(action('core.selectAll'), undefined, { paneId: 'pane-1' });
    controller.invokePaletteAction(action('core.invertSelection'), undefined, { paneId: 'pane-1' });
    controller.invokePaletteAction(action('core.clearSelection'), undefined, { paneId: 'pane-1' });

    expect(dispatchSelectionAction.mock.calls).toEqual([
      ['pane-1', { type: 'selectAll' }],
      ['pane-1', { type: 'invert' }],
      ['pane-1', { type: 'clear' }],
    ]);
    expect(getClient).not.toHaveBeenCalled();
  });

  it('toggles the branch view from the command palette', () => {
    const toggleBranchView = vi.fn();
    const context = fakeContext({ toggleBranchView });
    createActionCommandController(context).invokePaletteAction(
      {
        id: 'core.branchView',
        title: 'Branch View',
        category: 'navigation',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      undefined,
      {},
    );
    expect(toggleBranchView).toHaveBeenCalledOnce();
  });

  it('toggles synchronized browsing from the command palette', () => {
    const toggleSyncBrowsing = vi.fn();
    const context = fakeContext({ toggleSyncBrowsing });
    createActionCommandController(context).invokePaletteAction(
      {
        id: 'core.syncBrowsing',
        title: 'Synchronized Browsing',
        category: 'navigation',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      },
      undefined,
      {},
    );
    expect(toggleSyncBrowsing).toHaveBeenCalledOnce();
  });

  it('opens the Multi-Rename Tool from the palette instead of the generic backend invoke', () => {
    const openMultiRenameForActivePane = vi.fn();
    const getClient = vi.fn();
    const multiRename = {
      id: 'core.openMultiRename',
      title: 'Multi-Rename Tool',
      category: 'file',
      defaultShortcuts: [],
      contextRequirements: {},
      source: { kind: 'core' as const },
    };
    const context = fakeContext({ openMultiRenameForActivePane, getClient });

    createActionCommandController(context).invokePaletteAction(multiRename, undefined, {});

    expect(openMultiRenameForActivePane).toHaveBeenCalledOnce();
    expect(getClient).not.toHaveBeenCalled();
  });

  it('invokePaletteAction dispatches the real discovery flow instead of the generic backend invoke', () => {
    const paneId = 'pane-1' as PaneId;
    const bundle = bundleEntry();
    const directory: PaneDirectoryView = {
      state: { type: 'loaded' },
      entries: [bundle],
      hasMore: false,
    };
    const uninstallApplication = vi.fn();
    const context = fakeContext({
      state: () => ({
        registeredActions: [uninstallAction()],
        directories: new Map([[paneId, directory]]),
      }),
      getActiveTabKey: () => paneId,
      uninstallApplication,
    });
    const controller = createActionCommandController(context);

    controller.invokePaletteAction(uninstallAction(), undefined, {
      paneId,
      selectedEntryIds: [bundle.id],
    });

    expect(uninstallApplication).toHaveBeenCalledWith(paneId, bundle);
  });

  it('invokePaletteAction sizes the folder under the cursor instead of the no-op backend invoke', () => {
    const paneId = 'pane-1' as PaneId;
    const folder: EntrySummary = {
      ...bundleEntry(),
      id: 'folder-1' as EntrySummary['id'],
      name: 'beelden',
      kind: 'directory',
    };
    const directory: PaneDirectoryView = {
      state: { type: 'loaded' },
      entries: [folder],
      hasMore: false,
    };
    const calculateFolderSize = vi.fn();
    const action = { ...uninstallAction(), id: 'core.calculateFolderSize' };
    const controller = createActionCommandController(
      fakeContext({
        state: () => ({
          registeredActions: [action],
          directories: new Map([[paneId, directory]]),
        }),
        getActiveTabKey: () => paneId,
        calculateFolderSize,
      }),
    );

    controller.invokePaletteAction(action, undefined, { paneId, cursorEntryId: folder.id });

    expect(calculateFolderSize).toHaveBeenCalledWith(paneId, folder);
  });

  it('invokePaletteAction opens the template picker instead of the backend invoke', () => {
    const openNewFromTemplate = vi.fn();
    const action = { ...uninstallAction(), id: 'core.newFromTemplate' };
    const controller = createActionCommandController(
      fakeContext({
        state: () => ({
          registeredActions: [action],
        }),
        openNewFromTemplate,
      }),
    );

    controller.invokePaletteAction(action, undefined, { paneId: 'pane-1' as PaneId });

    expect(openNewFromTemplate).toHaveBeenCalledOnce();
  });

  it('invokeContextMenuAction dispatches the real discovery flow for the right-click menu', () => {
    const paneId = 'pane-1' as PaneId;
    const bundle = bundleEntry();
    const directory: PaneDirectoryView = {
      state: { type: 'loaded' },
      entries: [bundle],
      hasMore: false,
    };
    const uninstallApplication = vi.fn();
    const context = fakeContext({
      state: () => ({
        registeredActions: [uninstallAction()],
        directories: new Map([[paneId, directory]]),
        contextMenu: { paneId, entries: [bundle], x: 0, y: 0 },
      }),
      getActiveTabKey: () => paneId,
      uninstallApplication,
    });
    const controller = createActionCommandController(context);

    controller.invokeContextMenuAction('core.uninstallApplication');

    expect(uninstallApplication).toHaveBeenCalledWith(paneId, bundle);
  });

  it('downloads a small placeholder selection straight away and reloads the pane (task 0164)', async () => {
    const paneId = 'pane-1' as PaneId;
    const placeholders = [cloudFile('a.pdf', 10), cloudFile('b.pdf', 20)];
    const downloadEntry = vi.fn(async () => ({ status: 'downloaded' as const, bytes: 1 }));
    const load = vi.fn(async () => undefined);
    const openDownloadConfirmDialog = vi.fn();
    const context = fakeContext({
      state: () => ({
        registeredActions: [downloadAction()],
        directories: new Map([
          [paneId, { state: { type: 'loaded' }, entries: placeholders, hasMore: false }],
        ]),
        contextMenu: { paneId, entries: placeholders, x: 0, y: 0 },
        client: { downloadEntry } as unknown as ActionCommandControllerState['client'],
        navigation: { load } as unknown as ActionCommandControllerState['navigation'],
      }),
      getActiveTabKey: () => paneId,
      openDownloadConfirmDialog,
    });

    createActionCommandController(context).invokeContextMenuAction('core.downloadNow');
    await vi.waitFor(() => expect(load).toHaveBeenCalledWith(paneId));

    expect(downloadEntry).toHaveBeenCalledTimes(2);
    expect(openDownloadConfirmDialog).not.toHaveBeenCalled();
  });

  it('frees iCloud local copies from the context menu and reloads the pane (task 0164)', async () => {
    const paneId = 'pane-1' as PaneId;
    const icloud: EntrySummary = { ...cloudFile('kept.pdf', 10), availability: 'localEvictable' };
    const freeLocalSpace = vi.fn(async () => undefined);
    const load = vi.fn(async () => undefined);
    const context = fakeContext({
      state: () => ({
        registeredActions: [freeSpaceAction()],
        directories: new Map([
          [paneId, { state: { type: 'loaded' }, entries: [icloud], hasMore: false }],
        ]),
        contextMenu: { paneId, entries: [icloud], x: 0, y: 0 },
        client: { freeLocalSpace } as unknown as ActionCommandControllerState['client'],
        navigation: { load } as unknown as ActionCommandControllerState['navigation'],
      }),
      getActiveTabKey: () => paneId,
    });

    createActionCommandController(context).invokeContextMenuAction('core.freeLocalSpace');
    await vi.waitFor(() => expect(load).toHaveBeenCalledWith(paneId));

    expect(freeLocalSpace).toHaveBeenCalledWith(icloud.location);
  });

  it('asks before downloading a large placeholder selection (task 0164)', () => {
    const paneId = 'pane-1' as PaneId;
    const placeholders = [cloudFile('big.bin', 500 * 1024 ** 2)];
    const downloadEntry = vi.fn();
    const openDownloadConfirmDialog = vi.fn();
    const context = fakeContext({
      state: () => ({
        registeredActions: [downloadAction()],
        directories: new Map([
          [paneId, { state: { type: 'loaded' }, entries: placeholders, hasMore: false }],
        ]),
        contextMenu: { paneId, entries: placeholders, x: 0, y: 0 },
        client: { downloadEntry } as unknown as ActionCommandControllerState['client'],
      }),
      getActiveTabKey: () => paneId,
      openDownloadConfirmDialog,
    });

    createActionCommandController(context).invokeContextMenuAction('core.downloadNow');

    expect(openDownloadConfirmDialog).toHaveBeenCalledWith({
      paneId,
      placeholders,
      totalBytes: 500 * 1024 ** 2,
    });
    expect(downloadEntry).not.toHaveBeenCalled();
  });

  it('packs both files of a RAW+JPEG tile chosen in the pane', () => {
    const entry = bundleEntry();
    const partner = { providerId: 'local', uri: 'file:///partner.cr3' };
    const setArchiveCreateRequest = vi.fn();
    const context = fakeContext({
      state: () => ({
        contextMenu: { paneId: 'pane-1', entries: [entry], x: 0, y: 0 },
        directories: new Map([
          [
            'pane-1',
            {
              state: { type: 'loaded' },
              location: { providerId: 'local', uri: 'file:///' },
              entries: [entry],
              hasMore: false,
            },
          ],
        ]),
        registeredActions: [
          {
            id: 'core.pack',
            title: 'Pack',
            category: 'file',
            defaultShortcuts: [],
            contextRequirements: {},
            source: { kind: 'core' },
          },
        ],
      }),
      setArchiveCreateRequest,
      withPartners: (_paneId, locations) => [...locations, partner],
    });
    createActionCommandController(context).invokeContextMenuAction('core.pack');
    expect(setArchiveCreateRequest).toHaveBeenCalledWith(
      expect.objectContaining({ sources: [entry.location, partner] }),
    );
  });

  it('invokeContextMenuAction does nothing when the action is unavailable (e.g. multi-selection)', () => {
    const paneId = 'pane-1' as PaneId;
    const bundle = bundleEntry();
    const other: EntrySummary = { ...bundle, id: 'other' as EntryId, name: 'Other.app' };
    const directory: PaneDirectoryView = {
      state: { type: 'loaded' },
      entries: [bundle, other],
      hasMore: false,
    };
    const uninstallApplication = vi.fn();
    const context = fakeContext({
      state: () => ({
        registeredActions: [uninstallAction()],
        directories: new Map([[paneId, directory]]),
        contextMenu: { paneId, entries: [bundle, other], x: 0, y: 0 },
      }),
      getActiveTabKey: () => paneId,
      uninstallApplication,
    });
    const controller = createActionCommandController(context);

    controller.invokeContextMenuAction('core.uninstallApplication');

    expect(uninstallApplication).not.toHaveBeenCalled();
  });
});

function downloadAction(): ActionDescriptor {
  return {
    id: 'core.downloadNow',
    title: 'Download Now',
    category: 'fileOperations',
    defaultShortcuts: [],
    contextRequirements: { requiresSelection: true },
    source: { kind: 'core' },
  };
}

function freeSpaceAction(): ActionDescriptor {
  return { ...downloadAction(), id: 'core.freeLocalSpace', title: 'Free Up Space' };
}

function cloudFile(name: string, size: number): EntrySummary {
  return {
    id: `cloud-${name}` as EntrySummary['id'],
    location: { providerId: 'local', uri: `file:///${name}` },
    name,
    kind: 'file',
    size,
    availability: 'onlineOnly',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  };
}

function fileOperationAction(id: string): ActionDescriptor {
  return {
    id,
    title: id,
    category: 'fileOperations',
    defaultShortcuts: [],
    contextRequirements: {},
    source: { kind: 'core' },
  };
}

function folderEntry(providerId = 'local'): EntrySummary {
  return {
    id: 'semantic' as EntryId,
    location: {
      providerId,
      uri: `${providerId === 'local' ? 'file' : providerId}:///work/semantic`,
    },
    name: 'semantic',
    kind: 'directory',
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  };
}

describe('action-command-controller file operations from the context menu and palette', () => {
  const paneId = 'pane-1' as PaneId;
  const otherPaneId = 'pane-2' as PaneId;
  const destination = { providerId: 'local', uri: 'file:///elsewhere' };

  function setup(actionId: string, entry = folderEntry()) {
    const directory: PaneDirectoryView = {
      state: { type: 'loaded' },
      entries: [entry],
      hasMore: false,
    };
    const otherDirectory: PaneDirectoryView = {
      state: { type: 'loaded' },
      location: destination,
      entries: [],
      hasMore: false,
    };
    const ops = { delete: vi.fn(), trash: vi.fn(), copy: vi.fn(), move: vi.fn() };
    const getClient = vi.fn();
    const context = fakeContext({
      state: () => ({
        registeredActions: [fileOperationAction(actionId)],
        directories: new Map([
          [paneId, directory],
          [otherPaneId, otherDirectory],
        ]),
        workspace: {
          paneOrder: [paneId, otherPaneId],
        } as unknown as ActionCommandControllerState['workspace'],
        contextMenu: { paneId, entries: [entry], x: 0, y: 0 },
        opsController: ops as unknown as ActionCommandControllerState['opsController'],
      }),
      getClient,
    });
    return { controller: createActionCommandController(context), ops, getClient, entry };
  }

  it('deletes a folder through the confirmed operation flow instead of the parameterless backend invoke', () => {
    const { controller, ops, getClient, entry } = setup('core.delete');

    controller.invokeContextMenuAction('core.delete');

    expect(ops.delete).toHaveBeenCalledWith([entry.location], false, false);
    expect(getClient).not.toHaveBeenCalled();
  });

  it('trashes local entries and falls back to a confirmed delete where no system trash exists', () => {
    const local = setup('core.trash');
    local.controller.invokeContextMenuAction('core.trash');
    expect(local.ops.trash).toHaveBeenCalledWith([local.entry.location]);

    const remote = setup('core.trash', folderEntry('sftp'));
    remote.controller.invokeContextMenuAction('core.trash');
    expect(remote.ops.trash).not.toHaveBeenCalled();
    expect(remote.ops.delete).toHaveBeenCalledWith([remote.entry.location], false, false);
  });

  it('copies and moves to the other pane', () => {
    const copy = setup('core.copy');
    copy.controller.invokeContextMenuAction('core.copy');
    expect(copy.ops.copy).toHaveBeenCalledWith([copy.entry.location], destination);

    const move = setup('core.move');
    move.controller.invokeContextMenuAction('core.move');
    expect(move.ops.move).toHaveBeenCalledWith([move.entry.location], destination);
    expect(move.getClient).not.toHaveBeenCalled();
  });

  it('uses the cursor entry when the palette runs delete without a selection', () => {
    const { controller, ops, entry } = setup('core.delete');

    controller.invokePaletteAction(fileOperationAction('core.delete'), undefined, {
      paneId,
      cursorEntryId: entry.id,
    });

    expect(ops.delete).toHaveBeenCalledWith([entry.location], false, false);
  });

  it('asks the pane to start its F2 rename flow instead of invoking the backend', () => {
    const entry = folderEntry();
    const requestRename = vi.fn();
    const getClient = vi.fn();
    const directory: PaneDirectoryView = {
      state: { type: 'loaded' },
      entries: [entry],
      hasMore: false,
    };
    const controller = createActionCommandController(
      fakeContext({
        state: () => ({
          registeredActions: [fileOperationAction('core.rename')],
          directories: new Map([[paneId, directory]]),
          contextMenu: { paneId, entries: [entry], x: 0, y: 0 },
        }),
        requestRename,
        getClient,
      }),
    );

    controller.invokeContextMenuAction('core.rename');

    expect(requestRename).toHaveBeenCalledWith(paneId, [entry.id]);
    expect(getClient).not.toHaveBeenCalled();
  });

  it('opens the pane path editor for Focus location from the palette', () => {
    const requestLocationEdit = vi.fn();
    const getClient = vi.fn();
    const controller = createActionCommandController(
      fakeContext({ requestLocationEdit, getClient }),
    );

    controller.invokePaletteAction(fileOperationAction('core.focusLocation'), undefined, {
      paneId,
    });

    expect(requestLocationEdit).toHaveBeenCalledExactlyOnceWith(paneId);
    expect(getClient).not.toHaveBeenCalled();
  });
});

describe('action-command-controller context-menu copy actions', () => {
  afterEach(() => vi.unstubAllGlobals());

  it.each(['http', 'tauri', 'mock'] as const)(
    'copies the current folder path for the synthetic ".." entry with the %s client',
    async (runtime) => {
      const paneId = 'pane-1' as PaneId;
      const writeText = vi.fn().mockResolvedValue(undefined);
      vi.stubGlobal('navigator', { clipboard: { writeText } });
      const parent = withParentEntry('/Users/me/Downloads', [bundleEntry()])[0];
      if (parent === undefined) throw new Error('expected a parent entry');
      const copyPath = {
        id: 'core.copyPath',
        title: 'Copy Full Path',
        category: 'edit',
        defaultShortcuts: [],
        contextRequirements: {},
        source: { kind: 'core' as const },
      };
      const context = fakeContext({
        state: () => ({
          client: createFileManagerClient(runtime),
          registeredActions: [copyPath],
          contextMenu: { paneId, entries: [parent], x: 0, y: 0 },
          directories: new Map([
            [
              paneId,
              {
                state: { type: 'loaded' },
                location: { providerId: 'local', uri: 'file:///Users/me/Downloads' },
                entries: [bundleEntry()],
                hasMore: false,
              } as PaneDirectoryView,
            ],
          ]),
        }),
      });

      createActionCommandController(context).invokeContextMenuAction('core.copyPath');
      await vi.waitFor(() => expect(writeText).toHaveBeenCalledWith('/Users/me/Downloads'));
    },
  );

  it.each([
    ['file', bundleEntry(), '/Applications/Widget.app'],
    [
      'folder',
      {
        ...bundleEntry(),
        id: 'manuals' as EntryId,
        name: 'Manuals',
        kind: 'directory' as const,
        location: { providerId: 'local', uri: 'file:///Users/me/Downloads/Manuals' },
      },
      '/Users/me/Downloads/Manuals',
    ],
  ] as const)('copies a normal %s entry’s own path', async (_kind, entry, expected) => {
    const paneId = 'pane-1' as PaneId;
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    const context = fakeContext({
      state: () => ({
        registeredActions: [
          {
            id: 'core.copyPath',
            title: 'Copy Full Path',
            category: 'edit',
            defaultShortcuts: [],
            contextRequirements: {},
            source: { kind: 'core' },
          },
        ],
        contextMenu: { paneId, entries: [entry], x: 0, y: 0 },
        directories: new Map([
          [
            paneId,
            {
              state: { type: 'loaded' },
              location: { providerId: 'local', uri: 'file:///Users/me/Downloads' },
              entries: [entry],
              hasMore: false,
            } as PaneDirectoryView,
          ],
        ]),
      }),
    });

    createActionCommandController(context).invokeContextMenuAction('core.copyPath');
    await vi.waitFor(() => expect(writeText).toHaveBeenCalledWith(expected));
  });
});
