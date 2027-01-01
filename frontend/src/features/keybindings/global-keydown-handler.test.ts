import { describe, expect, it, vi } from 'vitest';
import type {
  ActionDescriptor,
  EntrySummary,
  Location,
  PaneId,
  WorkspaceProjection,
} from '../../models';
import { DEFAULT_LIGHTBOX_SETTINGS } from '../../models/settings';
import { COMPARE_FILES_SHORTCUT } from '../file-diff/file-diff-actions';
import type { NavigationController, PaneDirectoryView } from '../navigation/navigation';
import type { OperationsController } from '../operations/operations-controller';
import type { TabController } from '../panes/tab-controller';
import type { SelectionState } from '../selection/selection';
import {
  createGlobalKeydownHandler,
  dispatchGlobalKeydown,
  type GlobalKeydownContext,
  type GlobalKeydownState,
} from './global-keydown-handler';

const ACTIONS: readonly ActionDescriptor[] = [
  { id: 'core.rootDirectory', title: 'Root', defaultShortcuts: [{ key: 'Backspace', ctrl: true }] },
  {
    id: 'core.openInNewTab',
    title: 'Open in new tab',
    defaultShortcuts: [{ key: 'ArrowUp', ctrl: true }],
  },
  {
    id: 'core.openInNewTabOtherPane',
    title: 'Open in new tab (other pane)',
    defaultShortcuts: [{ key: 'ArrowUp', ctrl: true, shift: true }],
  },
  {
    id: 'core.duplicateLocationToOtherPane',
    title: 'Duplicate directory',
    defaultShortcuts: [
      { key: 'ArrowLeft', ctrl: true },
      { key: 'ArrowRight', ctrl: true },
    ],
  },
  {
    id: 'core.syncBrowsing',
    title: 'Synchronized browsing',
    defaultShortcuts: [{ key: 's', ctrl: true, alt: true }],
  },
  { id: 'core.swapPanes', title: 'Swap panes', defaultShortcuts: [{ key: 'u', ctrl: true }] },
  {
    id: 'core.compareDirectories',
    title: 'Compare directories',
    defaultShortcuts: [{ key: 'F2', shift: true }],
  },
  {
    id: 'core.calculateChecksum',
    title: 'Calculate checksums',
    defaultShortcuts: [{ key: 'F9', shift: true }],
  },
  {
    id: 'core.findDuplicates',
    title: 'Find duplicate files',
    defaultShortcuts: [{ key: 'F9', ctrl: true }],
  },
  {
    id: 'core.focusLocation',
    title: 'Focus location',
    defaultShortcuts: [{ key: 'l', ctrl: true }],
  },
  {
    id: 'client.diskUsage',
    title: 'Disk usage',
    defaultShortcuts: [{ key: 'l', ctrl: true, shift: true }],
  },
  {
    id: 'client.semanticAssistant',
    title: 'Ask your files',
    defaultShortcuts: [{ key: 'f', ctrl: true, shift: true }],
  },
  {
    id: 'client.compareFiles',
    title: 'Compare files',
    defaultShortcuts: [COMPARE_FILES_SHORTCUT],
  },
  {
    id: 'client.searchKnowledge',
    title: 'Search Knowledge…',
    defaultShortcuts: [{ key: 'k', ctrl: true, shift: true }],
  },
  {
    id: 'core.swapPaneTabs',
    title: 'Swap pane tabs',
    defaultShortcuts: [{ key: 'u', ctrl: true, shift: true }],
  },
  {
    id: 'core.closeAllTabs',
    title: 'Close all tabs',
    defaultShortcuts: [{ key: 'w', ctrl: true, shift: true }],
  },
  {
    id: 'core.newConnection',
    title: 'New connection',
    defaultShortcuts: [{ key: 'n', ctrl: true }],
  },
  {
    id: 'core.reactivateQuickFilter',
    title: 'Reactivate quick filter',
    defaultShortcuts: [{ key: 's', ctrl: true, shift: true }],
  },
  {
    id: 'core.clearQuickFilter',
    title: 'Show all files',
    defaultShortcuts: [{ key: 'F10', ctrl: true }],
  },
  { id: 'core.sortByName', title: 'Sort by name', defaultShortcuts: [{ key: 'F3', ctrl: true }] },
  { id: 'core.createFile', title: 'New file', defaultShortcuts: [{ key: 'F4', shift: true }] },
  { id: 'core.duplicate', title: 'Duplicate', defaultShortcuts: [{ key: 'F5', shift: true }] },
  {
    id: 'core.createLink',
    title: 'Create Link',
    defaultShortcuts: [{ key: 'F5', ctrl: true, shift: true }],
  },
  {
    id: 'core.openMultiRename',
    title: 'Multi-rename',
    defaultShortcuts: [{ key: 'm', ctrl: true }],
  },
  {
    id: 'core.showProperties',
    title: 'Properties',
    defaultShortcuts: [{ key: 'Enter', alt: true }],
  },
  { id: 'core.quit', title: 'Quit', defaultShortcuts: [{ key: 'F4', alt: true }] },
  { id: 'core.showShortcutsHelp', title: 'Shortcuts', defaultShortcuts: [{ key: 'F1' }] },
  {
    id: 'core.calculateFolderSize',
    title: 'Calculate folder size',
    defaultShortcuts: [{ key: '.', ctrl: true }],
  },
  {
    id: 'core.uninstallApplication',
    title: 'Uninstall Application…',
    defaultShortcuts: [{ key: 'u', ctrl: true, alt: true }],
  },
].map(
  (action): ActionDescriptor => ({
    category: 'test',
    contextRequirements: {},
    source: { kind: 'core' },
    ...action,
  }),
);

const PANE_A = 'pane-a' as PaneId;
const PANE_B = 'pane-b' as PaneId;

function workspace(overrides: Partial<WorkspaceProjection> = {}): WorkspaceProjection {
  return {
    id: 'workspace-1',
    name: 'Workspace',
    revision: 1,
    layout: {
      type: 'split',
      axis: 'horizontal',
      ratio: 0.5,
      first: { type: 'pane', paneId: PANE_A },
      second: { type: 'pane', paneId: PANE_B },
    },
    paneOrder: [PANE_A, PANE_B],
    panesById: {
      [PANE_A]: {
        id: PANE_A,
        tabOrder: ['tab-a' as never],
        tabsById: { 'tab-a': { id: 'tab-a' as never } } as never,
        activeTabId: 'tab-a' as never,
      },
      [PANE_B]: {
        id: PANE_B,
        tabOrder: ['tab-b' as never],
        tabsById: { 'tab-b': { id: 'tab-b' as never } } as never,
        activeTabId: 'tab-b' as never,
      },
    },
    activePaneId: PANE_A,
    operationCentre: { visible: false, height: 180 },
    ephemeral: false,
    ...overrides,
  };
}

type ContextOverrides = Partial<Omit<GlobalKeydownContext, 'state'>> & Partial<GlobalKeydownState>;

const STATE_KEYS: readonly (keyof GlobalKeydownState)[] = [
  'commandPaletteOpen',
  'platform',
  'keybindingRuntime',
  'currentSettings',
  'workspace',
  'selections',
  'directories',
  'registeredActions',
  'plugins',
  'findFilesOpen',
  'archiveCreateRequest',
  'createDirectoryOpen',
  'createFileOpen',
  'createLinkOpen',
  'appState',
  'shortcutsHelpOpen',
  'tabController',
  'opsController',
  'navigation',
];

function makeContext(overrides: ContextOverrides = {}): GlobalKeydownContext {
  const state: { -readonly [K in keyof GlobalKeydownState]: GlobalKeydownState[K] } = {
    commandPaletteOpen: false,
    platform: 'linux',
    keybindingRuntime: 'browser',
    embeddedTerminalSupported: false,
    currentSettings: undefined,
    workspace: workspace(),
    selections: new Map<string, SelectionState>(),
    directories: new Map<string, PaneDirectoryView>(),
    registeredActions: ACTIONS,
    plugins: [],
    findFilesOpen: false,
    archiveCreateRequest: undefined,
    createDirectoryOpen: false,
    createFileOpen: false,
    createLinkOpen: false,
    appState: undefined,
    shortcutsHelpOpen: false,
    tabController: {
      openTabAt: vi.fn(),
      closeAllTabs: vi.fn(),
    } as unknown as TabController,
    opsController: {
      duplicate: vi.fn().mockResolvedValue({}),
    } as unknown as OperationsController,
    navigation: {
      navigate: vi.fn().mockResolvedValue(undefined),
    } as unknown as NavigationController,
  };
  const contextOverrides: Partial<GlobalKeydownContext> = {};
  for (const [key, value] of Object.entries(overrides)) {
    if ((STATE_KEYS as readonly string[]).includes(key)) Object.assign(state, { [key]: value });
    else Object.assign(contextOverrides, { [key]: value });
  }
  const base: GlobalKeydownContext = {
    state: () => state,
    clipboard: () => ({ locations: [] }),
    getViewer: () => undefined,
    getLastQuickFilterQuery: () => undefined,
    setOverlay: vi.fn(),
    setClipboardMessage: vi.fn(),
    setArchiveCreateRequest: vi.fn(),
    stepGallery: vi.fn(() => false),
    lightboxSettings: () => DEFAULT_LIGHTBOX_SETTINGS,
    updateLightboxSettings: vi.fn(),
    closeViewer: vi.fn(),
    setCreateDirectoryOpen: vi.fn(),
    setCreateFileOpen: vi.fn(),
    openCreateLink: vi.fn(),
    setAppState: vi.fn(),
    setQuickFilterOpen: vi.fn(),
    setActiveTabQuickFilter: vi.fn(),
    activeDirectory: () => ({
      paneId: PANE_A,
      location: { providerId: 'local', uri: 'file:///a/b/c' },
    }),
    activeTabKey: (paneId) => `${paneId}:tab`,
    actionsWithFavourites: () => ACTIONS,
    openFindFiles: vi.fn(),
    toggleBranchView: vi.fn(),
    toggleSyncBrowsing: vi.fn(),
    replaceClipboard: vi.fn(),
    resolvePasteClipboard: () => Promise.resolve({ locations: [] }),
    selectedLocations: () => [],
    collectIntoBasketIfVisible: () => false,
    removeFromBasketIfActive: () => false,
    invokeActionById: vi.fn(),
    openViewer: vi.fn(),
    openEditor: vi.fn(),
    calculateFolderSize: vi.fn(),
    openLightbox: vi.fn(),
    uninstallApplication: vi.fn(),
    openSettingsDialog: vi.fn(),
    actionContext: () => ({ selectedEntryIds: [] }),
    commandAvailabilityContext: () => ({}) as never,
    contentSearchInitialQuery: () => undefined,
    refetchAffectedPanes: vi.fn(),
    platformActionParameters: () => undefined,
    activatePane: vi.fn(),
    focusPane: vi.fn(),
    focusViewer: vi.fn(),
    focusViewerSearch: vi.fn(),
    scrollViewer: vi.fn(),
    redraw: vi.fn(),
    toggleTerminal: vi.fn(),
    toggleDirectoryTree: vi.fn(),
    toggleOperationCentre: vi.fn(),
    setSort: vi.fn(),
    swapPaneTabSets: vi.fn(),
    openMultiRenameForActivePane: vi.fn(),
    requestLocationEdit: vi.fn(),
    openPropertiesForActivePane: vi.fn(),
    quitApplication: vi.fn(),
    startComparison: vi.fn(),
    calculateChecksums: vi.fn(),
    findDuplicates: vi.fn(),
    openDiskUsage: vi.fn(),
    openSemanticAssistant: vi.fn(),
    openKnowledgeSearch: vi.fn(),
  };
  const context = { ...base, ...contextOverrides };
  if (contextOverrides.resolvePasteClipboard === undefined) {
    context.resolvePasteClipboard = () => Promise.resolve(context.clipboard());
  }
  return context;
}

function defaultCode(key: string): string {
  if (/^[a-zA-Z]$/u.test(key)) return `Key${key.toUpperCase()}`;
  if (/^[0-9]$/u.test(key)) return `Digit${key}`;
  return key;
}

function keydown(key: string, modifiers: Partial<KeyboardEventInit> = {}): KeyboardEvent {
  return new KeyboardEvent('keydown', {
    key,
    code: defaultCode(key),
    bubbles: true,
    cancelable: true,
    ...modifiers,
  });
}

/** Dispatches a keydown as if it originated from inside an open F3 viewer's DOM subtree (see
 * `isWithinViewer`), by actually firing it on a `.fm-pane-viewer` element rather than just
 * constructing it - a plain `keydown()` event's `target` stays `null` until dispatched. `target`
 * lets a test fire from a specific descendant, e.g. the search input or the CodeMirror body,
 * instead of the section itself. */
function viewerKeydown(
  key: string,
  modifiers: Partial<KeyboardEventInit> = {},
  target?: (section: HTMLElement) => HTMLElement,
): KeyboardEvent {
  const section = document.createElement('section');
  section.className = 'fm-pane-viewer';
  document.body.append(section);
  const dispatchTarget = target?.(section) ?? section;
  const event = keydown(key, modifiers);
  dispatchTarget.dispatchEvent(event);
  section.remove();
  return event;
}

describe('dispatchGlobalKeydown precedence', () => {
  it('leaves file keys alone while a page of its own is the active tab', () => {
    const context = { ...makeContext(), activeTabOwnsKeys: () => true };

    for (const event of [
      keydown('v', { metaKey: true }),
      keydown('Delete'),
      keydown('F8'),
      keydown('a'),
    ]) {
      expect(dispatchGlobalKeydown(context, event), event.key).toBe('own-page');
      expect(event.defaultPrevented, event.key).toBe(false);
    }
    expect(dispatchGlobalKeydown(context, keydown('F1'))).not.toBe('own-page');
  });

  it('leaves key handling to an open modal even when focus is outside it', () => {
    const setOverlay = vi.fn();
    const context = makeContext({ setOverlay });
    const modal = document.createElement('div');
    modal.className = 'modal active';
    modal.setAttribute('role', 'dialog');
    document.body.appendChild(modal);

    try {
      const event = keydown('F1');
      const route = dispatchGlobalKeydown(context, event);

      expect(route).toBe('modal-blocker');
      expect(event.defaultPrevented).toBe(false);
      expect(setOverlay).not.toHaveBeenCalled();
    } finally {
      modal.remove();
    }
  });

  it('routes Alt+Z to the operation centre toggle', () => {
    const toggleOperationCentre = vi.fn();
    const context = makeContext({ toggleOperationCentre });

    const event = keydown('z', { altKey: true });
    const route = dispatchGlobalKeydown(context, event);

    expect(route).toBe('operation-centre-toggle');
    expect(event.defaultPrevented).toBe(true);
    expect(toggleOperationCentre).toHaveBeenCalledOnce();
  });

  it('routes Alt+Z by physical key when Option modifies the character on macOS', () => {
    const toggleOperationCentre = vi.fn();
    const context = makeContext({ toggleOperationCentre });

    const event = keydown('Ω', { code: 'KeyZ', altKey: true });
    const route = dispatchGlobalKeydown(context, event);

    expect(route).toBe('operation-centre-toggle');
    expect(event.defaultPrevented).toBe(true);
    expect(toggleOperationCentre).toHaveBeenCalledOnce();
  });

  it('routes Alt+F10 to the directory tree before registered actions', () => {
    const toggleDirectoryTree = vi.fn();
    const setActiveTabQuickFilter = vi.fn();
    const context = makeContext({ toggleDirectoryTree, setActiveTabQuickFilter });

    const route = dispatchGlobalKeydown(context, keydown('F10', { altKey: true }));

    expect(route).toBe('directory-tree-toggle');
    expect(toggleDirectoryTree).toHaveBeenCalledOnce();
    expect(setActiveTabQuickFilter).not.toHaveBeenCalled();
  });

  it('dispatches a packaged SPA shortcut without colliding with Ctrl+F4 sort', () => {
    const panelAction: ActionDescriptor = {
      id: 'procyon.svgo.open',
      title: 'Edit SVG with SVGO',
      category: 'plugin',
      defaultShortcuts: [{ key: 'F4', ctrl: true, shift: true }],
      contextRequirements: { featureAvailable: true, requiresSingleSelection: true },
      source: { kind: 'plugin', pluginId: 'procyon.svgo' },
    };
    const invokeActionById = vi.fn();
    const context = makeContext({
      keybindingRuntime: 'desktop',
      registeredActions: [...ACTIONS, panelAction],
      actionsWithFavourites: () => [...ACTIONS, panelAction],
      plugins: [
        {
          id: 'procyon.svgo',
          name: 'SVGO',
          version: '1',
          description: '',
          enabled: true,
          spaPanel: { actionId: panelAction.id, extensions: ['svg'] },
        },
      ],
      invokeActionById,
    });
    const event = keydown('F4', { ctrlKey: true, shiftKey: true });
    expect(dispatchGlobalKeydown(context, event)).toBe('plugin-panel');
    expect(event.defaultPrevented).toBe(true);
    expect(invokeActionById).toHaveBeenCalledWith(panelAction.id, undefined, expect.any(Object));
  });

  it('routes a terminal shortcut before the open command palette blocker', () => {
    const toggleTerminal = vi.fn();
    const context = makeContext({
      commandPaletteOpen: true,
      keybindingRuntime: 'desktop',
      toggleTerminal,
    });

    const route = dispatchGlobalKeydown(context, keydown('F12'));

    expect(route).toBe('terminal-toggle');
    expect(toggleTerminal).toHaveBeenCalledOnce();
  });
});

describe('createGlobalKeydownHandler - task 0128 shortcuts', () => {
  it.each(['Backspace', 'Delete'])(
    '%s removes the active basket selection without invoking file deletion',
    (key) => {
      const removeFromBasketIfActive = vi.fn(() => true);
      const context = makeContext({ removeFromBasketIfActive });
      const event = keydown(key);

      expect(dispatchGlobalKeydown(context, event)).toBe('basket.remove');

      expect(event.defaultPrevented).toBe(true);
      expect(removeFromBasketIfActive).toHaveBeenCalledOnce();
    },
  );

  it('Ctrl+Backspace navigates to the root of the active location', () => {
    const navigate = vi.fn().mockResolvedValue(undefined);
    const context = makeContext({
      navigation: { navigate } as unknown as NavigationController,
    });

    createGlobalKeydownHandler(context)(keydown('Backspace', { ctrlKey: true }));
    expect(navigate).toHaveBeenCalledWith(PANE_A, { providerId: 'local', uri: 'file:///' });
  });

  it('Ctrl+Up opens the directory under the cursor as a new tab in the same pane', () => {
    const openTabAt = vi.fn();
    const cursorDir: EntrySummary = {
      id: 'dir-1' as never,
      location: { providerId: 'local', uri: 'file:///a/dir' },
      name: 'dir',
      kind: 'directory',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const context = makeContext({
      tabController: { openTabAt, closeAllTabs: vi.fn() } as unknown as TabController,
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'dir-1' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [cursorDir] } as unknown as PaneDirectoryView],
      ]),
    });
    createGlobalKeydownHandler(context)(keydown('ArrowUp', { ctrlKey: true }));
    expect(openTabAt).toHaveBeenCalledWith(PANE_A, cursorDir.location);
  });

  it('Ctrl+Shift+Up opens the directory under the cursor as a new tab in the other pane', () => {
    const openTabAt = vi.fn();
    const cursorDir: EntrySummary = {
      id: 'dir-1' as never,
      location: { providerId: 'local', uri: 'file:///a/dir' },
      name: 'dir',
      kind: 'directory',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const context = makeContext({
      tabController: { openTabAt, closeAllTabs: vi.fn() } as unknown as TabController,
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'dir-1' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [cursorDir] } as unknown as PaneDirectoryView],
      ]),
    });
    createGlobalKeydownHandler(context)(keydown('ArrowUp', { ctrlKey: true, shiftKey: true }));
    expect(openTabAt).toHaveBeenCalledWith(PANE_B, cursorDir.location);
  });

  it('Ctrl+Left duplicates the active location into the other pane', () => {
    const navigate = vi.fn().mockResolvedValue(undefined);
    const context = makeContext({
      navigation: { navigate } as unknown as NavigationController,
    });
    createGlobalKeydownHandler(context)(keydown('ArrowLeft', { ctrlKey: true }));
    expect(navigate).toHaveBeenCalledWith(PANE_B, { providerId: 'local', uri: 'file:///a/b/c' });
  });

  it('Ctrl+U swaps the two panes active locations (desktop runtime - Ctrl+U is browser-reserved)', () => {
    const navigate = vi.fn().mockResolvedValue(undefined);
    const locA: Location = { providerId: 'local', uri: 'file:///left' };
    const locB: Location = { providerId: 'local', uri: 'file:///right' };
    const context = makeContext({
      keybindingRuntime: 'desktop',
      navigation: { navigate } as unknown as NavigationController,
      directories: new Map([
        ['pane-a:tab', { location: locA } as unknown as PaneDirectoryView],
        ['pane-b:tab', { location: locB } as unknown as PaneDirectoryView],
      ]),
    });
    createGlobalKeydownHandler(context)(keydown('u', { ctrlKey: true }));
    expect(navigate).toHaveBeenCalledWith(PANE_A, locB);
    expect(navigate).toHaveBeenCalledWith(PANE_B, locA);
  });

  it('Ctrl+Alt+S toggles synchronized browsing', () => {
    const toggleSyncBrowsing = vi.fn();
    const context = makeContext({ toggleSyncBrowsing });
    createGlobalKeydownHandler(context)(keydown('s', { ctrlKey: true, altKey: true }));
    expect(toggleSyncBrowsing).toHaveBeenCalledOnce();
  });

  it('Ctrl+U does nothing in browser runtime (Chrome reserves it for View Source)', () => {
    const navigate = vi.fn().mockResolvedValue(undefined);
    const context = makeContext({
      keybindingRuntime: 'browser',
      navigation: { navigate } as unknown as NavigationController,
    });
    createGlobalKeydownHandler(context)(keydown('u', { ctrlKey: true }));
    expect(navigate).not.toHaveBeenCalled();
  });

  it('Ctrl+Shift+U swaps the two panes tab sets', () => {
    const swapPaneTabSets = vi.fn();
    const context = makeContext({ swapPaneTabSets });
    createGlobalKeydownHandler(context)(keydown('u', { ctrlKey: true, shiftKey: true }));
    expect(swapPaneTabSets).toHaveBeenCalledWith(PANE_A, PANE_B);
  });

  it('Ctrl+Shift+W closes every tab except the active one', () => {
    const closeAllTabs = vi.fn();
    const context = makeContext({
      tabController: { openTabAt: vi.fn(), closeAllTabs } as unknown as TabController,
    });
    createGlobalKeydownHandler(context)(keydown('w', { ctrlKey: true, shiftKey: true }));
    expect(closeAllTabs).toHaveBeenCalledWith(PANE_A);
  });

  it('Ctrl+N opens the new-connection dialog (desktop runtime - Ctrl+N is browser-reserved)', () => {
    const setOverlay = vi.fn();
    const context = makeContext({
      keybindingRuntime: 'desktop',
      setOverlay,
    });
    createGlobalKeydownHandler(context)(keydown('n', { ctrlKey: true }));
    expect(setOverlay).toHaveBeenCalledWith('connectionsManager', true);
  });

  it('Ctrl+N does nothing in browser runtime (Chrome reserves it for a new window)', () => {
    const setOverlay = vi.fn();
    const context = makeContext({
      keybindingRuntime: 'browser',
      setOverlay,
    });
    createGlobalKeydownHandler(context)(keydown('n', { ctrlKey: true }));
    expect(setOverlay).not.toHaveBeenCalled();
  });

  it('Ctrl+Shift+S reactivates the last non-empty Quick Filter query', () => {
    const setActiveTabQuickFilter = vi.fn();
    const context = makeContext({
      getLastQuickFilterQuery: () => 'report',
      setActiveTabQuickFilter,
    });
    createGlobalKeydownHandler(context)(keydown('s', { ctrlKey: true, shiftKey: true }));
    expect(setActiveTabQuickFilter).toHaveBeenCalledWith(PANE_A, 'report');
  });

  it('Ctrl+Shift+S does nothing when no prior query was cached', () => {
    const setActiveTabQuickFilter = vi.fn();
    const context = makeContext({
      getLastQuickFilterQuery: () => undefined,
      setActiveTabQuickFilter,
    });
    createGlobalKeydownHandler(context)(keydown('s', { ctrlKey: true, shiftKey: true }));
    expect(setActiveTabQuickFilter).not.toHaveBeenCalled();
  });

  it('Ctrl+F10 clears the active Quick Filter', () => {
    const setActiveTabQuickFilter = vi.fn();
    const context = makeContext({ setActiveTabQuickFilter });
    createGlobalKeydownHandler(context)(keydown('F10', { ctrlKey: true }));
    expect(setActiveTabQuickFilter).toHaveBeenCalledWith(PANE_A, undefined);
  });

  it('Alt+F10 toggles the directory-tree sidebar without also clearing the Quick Filter', () => {
    const toggleDirectoryTree = vi.fn();
    const setActiveTabQuickFilter = vi.fn();
    const context = makeContext({ toggleDirectoryTree, setActiveTabQuickFilter });
    createGlobalKeydownHandler(context)(keydown('F10', { altKey: true }));
    expect(toggleDirectoryTree).toHaveBeenCalledTimes(1);
    expect(setActiveTabQuickFilter).not.toHaveBeenCalled();
  });

  it('Ctrl+F3 sorts the active pane by name', () => {
    const setSort = vi.fn();
    const context = makeContext({ setSort });
    createGlobalKeydownHandler(context)(keydown('F3', { ctrlKey: true }));
    expect(setSort).toHaveBeenCalledWith(PANE_A, [
      { columnId: 'core.name', direction: 'ascending' },
    ]);
  });

  it('Shift+F4 opens the create-file dialog', () => {
    const setCreateFileOpen = vi.fn();
    const context = makeContext({ setCreateFileOpen });
    createGlobalKeydownHandler(context)(keydown('F4', { shiftKey: true }));
    expect(setCreateFileOpen).toHaveBeenCalledWith(true);
  });

  it('Shift+F5 duplicates the selected entries', async () => {
    const duplicate = vi.fn().mockResolvedValue({});
    const src: Location = { providerId: 'local', uri: 'file:///a.txt' };
    const context = makeContext({
      selectedLocations: () => [src],
      opsController: { duplicate } as unknown as OperationsController,
    });
    createGlobalKeydownHandler(context)(keydown('F5', { shiftKey: true }));
    await Promise.resolve();
    expect(duplicate).toHaveBeenCalledWith([src]);
  });

  it('Ctrl+Shift+F5 opens Create link for the cursor entry, targeting the other pane', () => {
    const openCreateLink = vi.fn();
    const target: EntrySummary = {
      id: 'file-1' as never,
      location: { providerId: 'local', uri: 'file:///a/file.txt' },
      name: 'file.txt',
      kind: 'file',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const otherLocation: Location = { providerId: 'local', uri: 'file:///b' };
    const context = makeContext({
      openCreateLink,
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'file-1' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [target] } as unknown as PaneDirectoryView],
        ['pane-b:tab', { entries: [], location: otherLocation } as unknown as PaneDirectoryView],
      ]),
    });
    createGlobalKeydownHandler(context)(keydown('F5', { ctrlKey: true, shiftKey: true }));
    expect(openCreateLink).toHaveBeenCalledWith(target.location, otherLocation);
  });

  it('Ctrl+Shift+F5 does nothing when several entries are selected', () => {
    const openCreateLink = vi.fn();
    const entry = (id: string): EntrySummary => ({
      id: id as never,
      location: { providerId: 'local', uri: `file:///a/${id}` },
      name: id,
      kind: 'file',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    });
    const context = makeContext({
      openCreateLink,
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: ['x', 'y'] as never, cursorEntryId: 'x' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [entry('x'), entry('y')] } as unknown as PaneDirectoryView],
      ]),
    });
    createGlobalKeydownHandler(context)(keydown('F5', { ctrlKey: true, shiftKey: true }));
    expect(openCreateLink).not.toHaveBeenCalled();
  });

  it('Ctrl+L opens the active pane path editor when focus is outside the pane', () => {
    const requestLocationEdit = vi.fn();
    const context = makeContext({
      requestLocationEdit,
    });
    const event = keydown('l', { ctrlKey: true });

    expect(dispatchGlobalKeydown(context, event)).toBe('core.focusLocation');
    expect(event.defaultPrevented).toBe(true);
    expect(requestLocationEdit).toHaveBeenCalledExactlyOnceWith(PANE_A);
  });

  it('Ctrl+L leaves an event the focused pane already handled alone', () => {
    const requestLocationEdit = vi.fn();
    const context = makeContext({
      requestLocationEdit,
    });
    const event = keydown('l', { ctrlKey: true });
    event.preventDefault();

    createGlobalKeydownHandler(context)(event);
    expect(requestLocationEdit).not.toHaveBeenCalled();
  });

  it('Ctrl+M opens the Multi-Rename Tool directly', () => {
    const openMultiRenameForActivePane = vi.fn();
    const context = makeContext({ openMultiRenameForActivePane });
    createGlobalKeydownHandler(context)(keydown('m', { ctrlKey: true }));
    expect(openMultiRenameForActivePane).toHaveBeenCalled();
  });

  it('Alt+Enter opens Properties for the active pane', () => {
    const openPropertiesForActivePane = vi.fn();
    const context = makeContext({ openPropertiesForActivePane });
    createGlobalKeydownHandler(context)(keydown('Enter', { altKey: true }));
    expect(openPropertiesForActivePane).toHaveBeenCalled();
  });

  it('Alt+F4 quits in desktop runtime', () => {
    const quitApplication = vi.fn();
    const context = makeContext({ keybindingRuntime: 'desktop', quitApplication });
    createGlobalKeydownHandler(context)(keydown('F4', { altKey: true }));
    expect(quitApplication).toHaveBeenCalled();
  });

  it('Alt+F4 is a no-op in browser runtime', () => {
    const quitApplication = vi.fn();
    const context = makeContext({ keybindingRuntime: 'browser', quitApplication });
    createGlobalKeydownHandler(context)(keydown('F4', { altKey: true }));
    expect(quitApplication).not.toHaveBeenCalled();
  });

  it('Shift+F2 starts a directory comparison', () => {
    const startComparison = vi.fn();
    const context = makeContext({ startComparison });
    createGlobalKeydownHandler(context)(keydown('F2', { shiftKey: true }));
    expect(startComparison).toHaveBeenCalled();
  });

  it('Alt+Shift+F2 runs Compare files, leaving Shift+F2 on Compare directories', () => {
    const startComparison = vi.fn();
    const invokeClientAction = vi.fn(() => true);
    const context = makeContext({ startComparison, invokeClientAction });
    createGlobalKeydownHandler(context)(keydown('F2', { shiftKey: true, altKey: true }));
    expect(invokeClientAction).toHaveBeenCalledWith('client.compareFiles');
    expect(startComparison).not.toHaveBeenCalled();
  });

  it('does not compare directories when the active pane has no directory', () => {
    const startComparison = vi.fn();
    const context = makeContext({ activeDirectory: () => undefined, startComparison });
    createGlobalKeydownHandler(context)(keydown('F2', { shiftKey: true }));
    expect(startComparison).not.toHaveBeenCalled();
  });

  it('dispatches the checksum command to the checksum controller (task 0077)', () => {
    const calculateChecksums = vi.fn();
    const context = makeContext({ calculateChecksums });
    createGlobalKeydownHandler(context)(keydown('F9', { shiftKey: true }));
    expect(calculateChecksums).toHaveBeenCalled();
  });

  it('dispatches the find-duplicates command to the checksum controller (task 0077)', () => {
    const findDuplicates = vi.fn();
    const context = makeContext({ findDuplicates });
    createGlobalKeydownHandler(context)(keydown('F9', { ctrlKey: true }));
    expect(findDuplicates).toHaveBeenCalled();
  });

  it('Ctrl+Shift+L opens disk usage for the active pane in a separate tab', () => {
    const openDiskUsage = vi.fn();
    const context = makeContext({ openDiskUsage });
    createGlobalKeydownHandler(context)(keydown('l', { ctrlKey: true, shiftKey: true }));
    expect(openDiskUsage).toHaveBeenCalled();
  });

  it('Ctrl+Shift+F opens Ask your files', () => {
    const openSemanticAssistant = vi.fn();
    const context = makeContext({ openSemanticAssistant });
    createGlobalKeydownHandler(context)(keydown('f', { ctrlKey: true, shiftKey: true }));
    expect(openSemanticAssistant).toHaveBeenCalledOnce();
  });

  it('Ctrl+Shift+K opens Search Knowledge (task 0206)', () => {
    const openKnowledgeSearch = vi.fn();
    const context = makeContext({ openKnowledgeSearch });
    createGlobalKeydownHandler(context)(keydown('k', { ctrlKey: true, shiftKey: true }));
    expect(openKnowledgeSearch).toHaveBeenCalledOnce();
  });

  it('F1 opens the shortcuts help overlay', () => {
    const setOverlay = vi.fn();
    const context = makeContext({ setOverlay });
    createGlobalKeydownHandler(context)(keydown('F1'));
    expect(setOverlay).toHaveBeenCalledWith('shortcutsHelp', true);
  });

  it('Ctrl+, opens the Settings dialog', () => {
    const openSettingsDialog = vi.fn();
    const context = makeContext({ openSettingsDialog });
    createGlobalKeydownHandler(context)(keydown(',', { ctrlKey: true }));
    expect(openSettingsDialog).toHaveBeenCalled();
  });

  it('Ctrl+. calculates the folder size for a directory under the cursor', () => {
    const calculateFolderSize = vi.fn();
    const cursorDir: EntrySummary = {
      id: 'dir-1' as never,
      location: { providerId: 'local', uri: 'file:///a/dir' },
      name: 'dir',
      kind: 'directory',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const context = makeContext({
      calculateFolderSize,
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'dir-1' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [cursorDir] } as unknown as PaneDirectoryView],
      ]),
    });
    createGlobalKeydownHandler(context)(keydown('.', { ctrlKey: true }));
    expect(calculateFolderSize).toHaveBeenCalledWith(PANE_A, cursorDir);
  });

  it('Alt+Space calculates the folder size for a directory under the cursor', () => {
    const calculateFolderSize = vi.fn();
    const cursorDir: EntrySummary = {
      id: 'dir-1' as never,
      location: { providerId: 'local', uri: 'file:///a/dir' },
      name: 'dir',
      kind: 'directory',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const context = makeContext({
      calculateFolderSize,
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'dir-1' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [cursorDir] } as unknown as PaneDirectoryView],
      ]),
    });
    createGlobalKeydownHandler(context)(keydown(' ', { altKey: true, code: 'Space' }));
    expect(calculateFolderSize).toHaveBeenCalledWith(PANE_A, cursorDir);
  });

  it('Ctrl+. does nothing when the cursor is on a file rather than a directory', () => {
    const calculateFolderSize = vi.fn();
    const cursorFile: EntrySummary = {
      id: 'file-1' as never,
      location: { providerId: 'local', uri: 'file:///a/report.txt' },
      name: 'report.txt',
      kind: 'file',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const context = makeContext({
      calculateFolderSize,
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'file-1' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [cursorFile] } as unknown as PaneDirectoryView],
      ]),
    });
    createGlobalKeydownHandler(context)(keydown('.', { ctrlKey: true }));
    expect(calculateFolderSize).not.toHaveBeenCalled();
  });

  it('dispatches uninstallApplication for a .app-suffixed cursor entry', () => {
    const uninstallApplication = vi.fn();
    const cursorApp: EntrySummary = {
      id: 'app-1' as never,
      location: { providerId: 'local', uri: 'file:///Applications/Widget.app' },
      name: 'Widget.app',
      kind: 'file',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const context = makeContext({
      uninstallApplication,
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'app-1' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [cursorApp] } as unknown as PaneDirectoryView],
      ]),
    });
    createGlobalKeydownHandler(context)(keydown('u', { ctrlKey: true, altKey: true }));
    expect(uninstallApplication).toHaveBeenCalledWith(PANE_A, cursorApp);
  });

  it('does nothing for uninstallApplication when the cursor is not on a .app entry', () => {
    const uninstallApplication = vi.fn();
    const cursorFile: EntrySummary = {
      id: 'file-1' as never,
      location: { providerId: 'local', uri: 'file:///a/report.txt' },
      name: 'report.txt',
      kind: 'file',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const context = makeContext({
      uninstallApplication,
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'file-1' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [cursorFile] } as unknown as PaneDirectoryView],
      ]),
    });
    createGlobalKeydownHandler(context)(keydown('u', { ctrlKey: true, altKey: true }));
    expect(uninstallApplication).not.toHaveBeenCalled();
  });

  describe('lightbox paging (task 0311)', () => {
    function viewerWith(content: unknown): GlobalKeydownContext['getViewer'] {
      return (paneId) =>
        paneId === PANE_A
          ? ({
              controller: {} as never,
              lightbox: true,
              state: { status: 'ready', content } as never,
            } as never)
          : undefined;
    }

    it('pages with K and J for images and video', () => {
      for (const content of [
        { kind: 'image', fitToContainer: false, zoom: 3 },
        { kind: 'video', src: 'x' },
      ]) {
        const stepGallery = vi.fn(() => true);
        const context = makeContext({ getViewer: viewerWith(content), stepGallery });
        createGlobalKeydownHandler(context)(keydown('k'));
        createGlobalKeydownHandler(context)(keydown('J'));
        expect(stepGallery.mock.calls).toEqual([
          [PANE_A, -1],
          [PANE_A, 1],
        ]);
      }
    });

    it('pages with the arrows only while the image is fitted, so zoomed images keep panning', () => {
      const stepGallery = vi.fn(() => true);
      const fitted = makeContext({
        getViewer: viewerWith({ kind: 'image', fitToContainer: true, zoom: 1 }),
        stepGallery,
      });
      createGlobalKeydownHandler(fitted)(keydown('ArrowRight'));
      expect(stepGallery).toHaveBeenCalledWith(PANE_A, 1);

      stepGallery.mockClear();
      const zoomed = makeContext({
        getViewer: viewerWith({ kind: 'image', fitToContainer: false, zoom: 2 }),
        stepGallery,
      });
      createGlobalKeydownHandler(zoomed)(keydown('ArrowRight'));
      expect(stepGallery).not.toHaveBeenCalled();
    });

    it('closes the lightbox with Escape, but not a non-media viewer or an editable target', () => {
      const closeViewer = vi.fn();
      const media = makeContext({
        getViewer: viewerWith({ kind: 'image', fitToContainer: true, zoom: 1 }),
        closeViewer,
      });
      const event = keydown('Escape');
      createGlobalKeydownHandler(media)(event);
      expect(closeViewer).toHaveBeenCalledWith(PANE_A);
      expect(event.defaultPrevented).toBe(true);

      closeViewer.mockClear();
      createGlobalKeydownHandler(
        makeContext({ getViewer: viewerWith({ kind: 'text', text: '' }), closeViewer }),
      )(keydown('Escape'));
      expect(closeViewer).not.toHaveBeenCalled();
    });

    it('keeps Esc and J/K working while focus is inside the lightbox dialog', () => {
      const closeViewer = vi.fn();
      const stepGallery = vi.fn(() => true);
      const context = makeContext({
        getViewer: viewerWith({ kind: 'image', fitToContainer: true, zoom: 1 }),
        closeViewer,
        stepGallery,
      });
      const lightbox = document.createElement('section');
      lightbox.setAttribute('role', 'dialog');
      lightbox.className = 'fm-file-viewer-lightbox';
      document.body.append(lightbox);
      const dispatchFrom = (key: string) => {
        const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
        Object.defineProperty(event, 'target', { value: lightbox });
        createGlobalKeydownHandler(context)(event);
      };
      dispatchFrom('Escape');
      dispatchFrom('j');
      expect(closeViewer).toHaveBeenCalledWith(PANE_A);
      expect(stepGallery).toHaveBeenCalledWith(PANE_A, 1);
      lightbox.remove();
    });

    it('rates and flags the lightbox photo from inside the dialog', () => {
      const cullViewed = vi.fn(() => true);
      const context = makeContext({
        getViewer: viewerWith({ kind: 'image', fitToContainer: true, zoom: 1 }),
        cullViewed,
      });
      const lightbox = document.createElement('section');
      lightbox.setAttribute('role', 'dialog');
      lightbox.className = 'fm-file-viewer-lightbox';
      document.body.append(lightbox);
      for (const key of ['3', 'x']) {
        const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
        Object.defineProperty(event, 'target', { value: lightbox });
        createGlobalKeydownHandler(context)(event);
      }
      expect(cullViewed).toHaveBeenNthCalledWith(1, PANE_A, { kind: 'rating', rating: 3 });
      expect(cullViewed).toHaveBeenNthCalledWith(2, PANE_A, { kind: 'flag', flag: 'reject' });
      lightbox.remove();
    });

    it('leaves audio alone, and pages a video with the arrows', () => {
      const stepGallery = vi.fn(() => true);
      createGlobalKeydownHandler(
        makeContext({ getViewer: viewerWith({ kind: 'audio', src: 'x' }), stepGallery }),
      )(keydown('j'));
      expect(stepGallery).not.toHaveBeenCalled();
      createGlobalKeydownHandler(
        makeContext({ getViewer: viewerWith({ kind: 'video', src: 'x' }), stepGallery }),
      )(keydown('ArrowRight'));
      expect(stepGallery).toHaveBeenCalledWith(PANE_A, 1);
    });

    it('leaves J/K alone for non-media viewers', () => {
      const stepGallery = vi.fn(() => true);
      const context = makeContext({
        getViewer: viewerWith({ kind: 'text', text: '' }),
        stepGallery,
      });
      createGlobalKeydownHandler(context)(keydown('j'));
      expect(stepGallery).not.toHaveBeenCalled();
    });
  });

  it('Alt+Space toggles the metadata panel when a viewer is open in the active pane', () => {
    const toggleMetadataPanel = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_A
          ? ({ controller: { toggleMetadataPanel } as never, state: {} as never } as never)
          : undefined,
    });
    const event = keydown(' ', { altKey: true, code: 'Space' });
    const preventDefault = vi.spyOn(event, 'preventDefault');
    createGlobalKeydownHandler(context)(event);
    expect(toggleMetadataPanel).toHaveBeenCalledTimes(1);
    expect(preventDefault).toHaveBeenCalled();
  });

  it('Alt+Space toggles the metadata panel of a viewer open in the inactive pane (no pane switch needed)', () => {
    const toggleMetadataPanel = vi.fn();
    const context = makeContext({
      // Default active pane is PANE_A; the viewer lives in PANE_B, mirroring F3 opening the
      // viewer in the *opposite* pane from the one the user pressed F3 in.
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({ controller: { toggleMetadataPanel } as never, state: {} as never } as never)
          : undefined,
    });
    const event = keydown(' ', { altKey: true, code: 'Space' });
    createGlobalKeydownHandler(context)(event);
    expect(toggleMetadataPanel).toHaveBeenCalledTimes(1);
  });

  it('ArrowLeft/ArrowRight page a PDF viewer open in the inactive pane (no pane switch needed)', () => {
    const nextPage = vi.fn();
    const previousPage = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: { nextPage, previousPage } as never,
              state: { status: 'ready', content: { kind: 'pdf' } } as never,
            } as never)
          : undefined,
    });

    createGlobalKeydownHandler(context)(keydown('ArrowRight'));
    createGlobalKeydownHandler(context)(keydown('ArrowLeft'));
    expect(nextPage).toHaveBeenCalledTimes(1);
    expect(previousPage).toHaveBeenCalledTimes(1);
  });

  it('ArrowLeft/ArrowRight change EPUB sections unless focus is in the search input', () => {
    const nextPage = vi.fn();
    const previousPage = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: { nextPage, previousPage } as never,
              state: { status: 'ready', content: { kind: 'epub' } } as never,
            } as never)
          : undefined,
    });

    createGlobalKeydownHandler(context)(viewerKeydown('ArrowRight'));
    createGlobalKeydownHandler(context)(viewerKeydown('ArrowLeft'));
    createGlobalKeydownHandler(context)(
      viewerKeydown('ArrowRight', {}, (section) => {
        const input = document.createElement('input');
        input.className = 'fm-file-viewer-search-input';
        section.append(input);
        return input;
      }),
    );

    expect(nextPage).toHaveBeenCalledOnce();
    expect(previousPage).toHaveBeenCalledOnce();
  });

  it('does not intercept ArrowLeft/ArrowRight when no viewer is open (or it is showing non-paged content)', () => {
    const nextPage = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: { nextPage } as never,
              state: { status: 'ready', content: { kind: 'text' } } as never,
            } as never)
          : undefined,
    });
    const event = keydown('ArrowRight');
    const preventDefault = vi.spyOn(event, 'preventDefault');
    createGlobalKeydownHandler(context)(event);
    expect(nextPage).not.toHaveBeenCalled();
    expect(preventDefault).not.toHaveBeenCalled();
  });

  it('ArrowUp/Down and PageUp/Down scroll/page a text viewer once focus is inside it', () => {
    const scrollViewer = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: {} as never,
              state: { status: 'ready', content: { kind: 'text' } } as never,
            } as never)
          : undefined,
      scrollViewer,
    });
    createGlobalKeydownHandler(context)(viewerKeydown('ArrowDown'));
    createGlobalKeydownHandler(context)(viewerKeydown('ArrowUp'));
    createGlobalKeydownHandler(context)(viewerKeydown('PageDown'));
    createGlobalKeydownHandler(context)(viewerKeydown('PageUp'));
    expect(scrollViewer).toHaveBeenNthCalledWith(1, PANE_B, 0, 1, 'line');
    expect(scrollViewer).toHaveBeenNthCalledWith(2, PANE_B, 0, -1, 'line');
    expect(scrollViewer).toHaveBeenNthCalledWith(3, PANE_B, 0, 1, 'page');
    expect(scrollViewer).toHaveBeenNthCalledWith(4, PANE_B, 0, -1, 'page');
  });

  it('PageUp/PageDown scroll a DOCX viewer once focus is inside it', () => {
    const scrollViewer = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: {} as never,
              state: { status: 'ready', content: { kind: 'docx' } } as never,
            } as never)
          : undefined,
      scrollViewer,
    });

    createGlobalKeydownHandler(context)(viewerKeydown('PageDown'));
    createGlobalKeydownHandler(context)(viewerKeydown('PageUp'));

    expect(scrollViewer).toHaveBeenNthCalledWith(1, PANE_B, 0, 1, 'page');
    expect(scrollViewer).toHaveBeenNthCalledWith(2, PANE_B, 0, -1, 'page');
  });

  it('PageUp/PageDown scroll within an EPUB section once focus is inside it', () => {
    const scrollViewer = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: {} as never,
              state: { status: 'ready', content: { kind: 'epub' } } as never,
            } as never)
          : undefined,
      scrollViewer,
    });

    createGlobalKeydownHandler(context)(viewerKeydown('PageDown'));
    createGlobalKeydownHandler(context)(viewerKeydown('PageUp'));

    expect(scrollViewer).toHaveBeenNthCalledWith(1, PANE_B, 0, 1, 'page');
    expect(scrollViewer).toHaveBeenNthCalledWith(2, PANE_B, 0, -1, 'page');
  });

  it('PageUp/PageDown navigate a PDF viewer once focus is inside it', () => {
    const previousPage = vi.fn();
    const nextPage = vi.fn();
    const redraw = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: { previousPage, nextPage } as never,
              state: { status: 'ready', content: { kind: 'pdf' } } as never,
            } as never)
          : undefined,
      redraw,
    });

    createGlobalKeydownHandler(context)(viewerKeydown('PageDown'));
    createGlobalKeydownHandler(context)(viewerKeydown('PageUp'));

    expect(nextPage).toHaveBeenCalledOnce();
    expect(previousPage).toHaveBeenCalledOnce();
    expect(redraw).toHaveBeenCalledTimes(2);
  });

  it('does not scroll a text viewer from Arrow/Page keys outside the viewer (would otherwise fight the directory table cursor)', () => {
    const scrollViewer = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: {} as never,
              state: { status: 'ready', content: { kind: 'text' } } as never,
            } as never)
          : undefined,
      scrollViewer,
    });
    createGlobalKeydownHandler(context)(keydown('ArrowDown'));
    expect(scrollViewer).not.toHaveBeenCalled();
  });

  it('still scrolls a text viewer when focus is in its own search input or read-only CodeMirror body', () => {
    const scrollViewer = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: {} as never,
              state: { status: 'ready', content: { kind: 'text' } } as never,
            } as never)
          : undefined,
      scrollViewer,
    });
    createGlobalKeydownHandler(context)(
      viewerKeydown('ArrowDown', {}, (section) => {
        const input = document.createElement('input');
        input.className = 'fm-file-viewer-search-input';
        section.append(input);
        return input;
      }),
    );
    createGlobalKeydownHandler(context)(
      viewerKeydown('ArrowDown', {}, (section) => {
        const editor = document.createElement('div');
        editor.className = 'cm-editor';
        const content = document.createElement('div');
        content.className = 'cm-content';
        content.contentEditable = 'true';
        editor.append(content);
        section.append(editor);
        return content;
      }),
    );
    expect(scrollViewer).toHaveBeenCalledTimes(2);
  });

  it('does not hijack Arrow keys from an unrelated editable field inside the viewer (e.g. renaming a tab)', () => {
    const scrollViewer = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: {} as never,
              state: { status: 'ready', content: { kind: 'text' } } as never,
            } as never)
          : undefined,
      scrollViewer,
    });
    createGlobalKeydownHandler(context)(
      viewerKeydown('ArrowDown', {}, (section) => {
        const renameInput = document.createElement('input');
        renameInput.className = 'fm-tab-rename-input';
        section.append(renameInput);
        return renameInput;
      }),
    );
    expect(scrollViewer).not.toHaveBeenCalled();
  });

  it('Arrow keys pan an image viewer once focus is inside it', () => {
    const scrollViewer = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: {} as never,
              state: { status: 'ready', content: { kind: 'image' } } as never,
            } as never)
          : undefined,
      scrollViewer,
    });
    createGlobalKeydownHandler(context)(viewerKeydown('ArrowUp'));
    createGlobalKeydownHandler(context)(viewerKeydown('ArrowDown'));
    createGlobalKeydownHandler(context)(viewerKeydown('ArrowLeft'));
    createGlobalKeydownHandler(context)(viewerKeydown('ArrowRight'));
    expect(scrollViewer).toHaveBeenNthCalledWith(1, PANE_B, 0, -1, 'line');
    expect(scrollViewer).toHaveBeenNthCalledWith(2, PANE_B, 0, 1, 'line');
    expect(scrollViewer).toHaveBeenNthCalledWith(3, PANE_B, -1, 0, 'line');
    expect(scrollViewer).toHaveBeenNthCalledWith(4, PANE_B, 1, 0, 'line');
  });

  it('PageUp/PageDown and Mod+/- zoom an image viewer once focus is inside it', () => {
    const zoomIn = vi.fn();
    const zoomOut = vi.fn();
    const context = makeContext({
      platform: 'macos',
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: { zoomIn, zoomOut } as never,
              state: { status: 'ready', content: { kind: 'image' } } as never,
            } as never)
          : undefined,
    });
    createGlobalKeydownHandler(context)(viewerKeydown('PageUp'));
    createGlobalKeydownHandler(context)(viewerKeydown('PageDown'));
    createGlobalKeydownHandler(context)(viewerKeydown('+', { metaKey: true }));
    createGlobalKeydownHandler(context)(viewerKeydown('-', { metaKey: true }));
    createGlobalKeydownHandler(context)(viewerKeydown('+'));
    createGlobalKeydownHandler(context)(viewerKeydown('-'));
    expect(zoomIn).toHaveBeenCalledTimes(3);
    expect(zoomOut).toHaveBeenCalledTimes(3);
  });

  it('Mod+/- zoom EPUB content once focus is inside it', () => {
    const zoomIn = vi.fn();
    const zoomOut = vi.fn();
    const context = makeContext({
      platform: 'macos',
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: { zoomIn, zoomOut } as never,
              state: { status: 'ready', content: { kind: 'epub' } } as never,
            } as never)
          : undefined,
    });

    createGlobalKeydownHandler(context)(viewerKeydown('+', { metaKey: true }));
    createGlobalKeydownHandler(context)(viewerKeydown('-', { metaKey: true }));

    expect(zoomIn).toHaveBeenCalledOnce();
    expect(zoomOut).toHaveBeenCalledOnce();
  });

  it('Mod+F opens search for every searchable viewer kind', () => {
    const focusViewerSearch = vi.fn();
    for (const kind of ['text', 'docx', 'pdf', 'epub'] as const) {
      const context = makeContext({
        platform: 'macos',
        getViewer: (paneId) =>
          paneId === PANE_B
            ? ({
                controller: {} as never,
                state: { status: 'ready', content: { kind } } as never,
              } as never)
            : undefined,
        focusViewerSearch,
      });
      createGlobalKeydownHandler(context)(viewerKeydown('f', { metaKey: true }));
    }

    expect(focusViewerSearch).toHaveBeenCalledTimes(4);
    expect(focusViewerSearch).toHaveBeenCalledWith(PANE_B);
  });

  it('F3/Shift+F3 navigate search matches once focus is inside a text viewer', () => {
    const goToNextMatch = vi.fn();
    const goToPreviousMatch = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: { goToNextMatch, goToPreviousMatch } as never,
              state: { status: 'ready', content: { kind: 'text' } } as never,
            } as never)
          : undefined,
    });
    createGlobalKeydownHandler(context)(viewerKeydown('F3'));
    createGlobalKeydownHandler(context)(viewerKeydown('F3', { shiftKey: true }));
    expect(goToNextMatch).toHaveBeenCalledTimes(1);
    expect(goToPreviousMatch).toHaveBeenCalledTimes(1);
  });

  it('F3/Shift+F3 navigate EPUB search matches once focus is inside the viewer', () => {
    const goToNextEpubMatch = vi.fn();
    const goToPreviousEpubMatch = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: { goToNextEpubMatch, goToPreviousEpubMatch } as never,
              state: { status: 'ready', content: { kind: 'epub' } } as never,
            } as never)
          : undefined,
    });

    createGlobalKeydownHandler(context)(viewerKeydown('F3'));
    createGlobalKeydownHandler(context)(viewerKeydown('F3', { shiftKey: true }));

    expect(goToNextEpubMatch).toHaveBeenCalledOnce();
    expect(goToPreviousEpubMatch).toHaveBeenCalledOnce();
  });

  it('does not intercept F3 for search navigation outside the viewer, or for non-text content', () => {
    const goToNextMatch = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_B
          ? ({
              controller: { goToNextMatch } as never,
              state: { status: 'ready', content: { kind: 'text' } } as never,
            } as never)
          : undefined,
    });
    createGlobalKeydownHandler(context)(keydown('F3'));
    expect(goToNextMatch).not.toHaveBeenCalled();
  });

  it('Alt+Space opens a viewer (with the info panel shown) for the cursor file when none is open yet', () => {
    const openViewer = vi.fn();
    const cursorFile: EntrySummary = {
      id: 'file-1' as never,
      location: { providerId: 'local', uri: 'file:///a/b/report.txt' },
      name: 'report.txt',
      kind: 'file',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const context = makeContext({
      getViewer: () => undefined,
      openViewer,
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'file-1' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [cursorFile] } as unknown as PaneDirectoryView],
      ]),
    });
    const event = keydown(' ', { altKey: true, code: 'Space' });
    const preventDefault = vi.spyOn(event, 'preventDefault');
    createGlobalKeydownHandler(context)(event);
    expect(preventDefault).toHaveBeenCalled();
    expect(openViewer).toHaveBeenCalledWith(PANE_B, cursorFile, undefined, true);
  });

  it('Alt+Space does nothing when no viewer is open', () => {
    const context = makeContext({ getViewer: () => undefined });
    const event = keydown(' ', { altKey: true, code: 'Space' });
    const preventDefault = vi.spyOn(event, 'preventDefault');
    createGlobalKeydownHandler(context)(event);
    expect(preventDefault).not.toHaveBeenCalled();
  });

  it('does not dispatch pane switching when Tab originates in a modal dialog', () => {
    const focusPane = vi.fn();
    const context = makeContext({
      focusPane,
      actionsWithFavourites: () => [
        ...ACTIONS,
        {
          id: 'core.switchPane',
          title: 'Switch pane',
          category: 'navigation',
          defaultShortcuts: [{ key: 'Tab' }],
          contextRequirements: {},
          source: { kind: 'core' },
        },
      ],
    });
    const dialog = document.createElement('div');
    dialog.setAttribute('role', 'dialog');
    const button = document.createElement('button');
    dialog.append(button);
    document.body.append(dialog);
    const event = keydown('Tab');
    const handler = createGlobalKeydownHandler(context);
    document.addEventListener('keydown', handler);
    button.dispatchEvent(event);
    document.removeEventListener('keydown', handler);
    dialog.remove();

    expect(focusPane).not.toHaveBeenCalled();
    expect(event.defaultPrevented).toBe(false);
  });

  it.each(['F8', 'Delete'])(
    'keeps bare %s on Trash and Shift on permanent delete outside the basket',
    (key) => {
      const trash = vi.fn().mockResolvedValue({});
      const deletePermanently = vi.fn().mockResolvedValue({});
      const cursorFile: EntrySummary = {
        id: 'file-1' as never,
        location: { providerId: 'local', uri: 'file:///a/report.txt' },
        name: 'report.txt',
        kind: 'file',
        hidden: false,
        readOnly: false,
        metadataRevision: 0,
      };
      const actions: readonly ActionDescriptor[] = [
        {
          id: 'core.delete',
          title: 'Delete',
          category: 'fileOperations',
          defaultShortcuts: [{ key }],
          contextRequirements: {},
          source: { kind: 'core' },
        },
        {
          id: 'core.trash',
          title: 'Trash',
          category: 'fileOperations',
          defaultShortcuts: [{ key }],
          contextRequirements: {},
          source: { kind: 'core' },
        },
      ];
      const context = makeContext({
        actionsWithFavourites: () => actions,
        registeredActions: actions,
        opsController: { trash, delete: deletePermanently } as unknown as OperationsController,
        selections: new Map([
          ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'file-1' as never }],
        ]),
        directories: new Map([
          ['pane-a:tab', { entries: [cursorFile] } as unknown as PaneDirectoryView],
        ]),
      });
      const handler = createGlobalKeydownHandler(context);
      handler(keydown(key));
      handler(keydown(key, { shiftKey: true }));

      expect(trash).toHaveBeenCalledOnce();
      expect(deletePermanently).toHaveBeenCalledOnce();
    },
  );

  // task 0134: "Selected thumbnails can use F3 to see the full screen version" - F3's viewer
  // resolution (resolveViewTarget/openViewer) reads only the cursor entry from
  // getSelections/getDirectories, which carry no view-mode concept at all, so the same F3 handling
  // already used for the table applies unchanged whether the active pane is showing its listing as
  // a table or as a thumbnail grid - there is nothing grid-specific to wire up.
  it('F3 opens the viewer for the cursor entry regardless of the active pane’s view mode', () => {
    const openViewer = vi.fn();
    const cursorFile: EntrySummary = {
      id: 'photo-1' as never,
      location: { providerId: 'local', uri: 'file:///a/b/photo.png' },
      name: 'photo.png',
      kind: 'file',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const coreViewAction: ActionDescriptor = {
      id: 'core.view',
      title: 'View',
      defaultShortcuts: [{ key: 'F3' }],
      category: 'test',
      contextRequirements: {},
      source: { kind: 'core' },
    };
    const context = makeContext({
      registeredActions: [...ACTIONS, coreViewAction],
      actionsWithFavourites: () => [...ACTIONS, coreViewAction],
      getViewer: () => undefined,
      openViewer,
      // A grid-mode pane's directory/selection state shapes are identical to a table-mode pane's -
      // there is no `viewMode` field here to gate on, which is exactly the point.
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'photo-1' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [cursorFile] } as unknown as PaneDirectoryView],
      ]),
    });
    createGlobalKeydownHandler(context)(keydown('F3'));
    expect(openViewer).toHaveBeenCalledWith(PANE_B, cursorFile, undefined);
  });

  it('F3 hands a symlink under the cursor to the viewer, which resolves its target', () => {
    const openViewer = vi.fn();
    const cursorLink: EntrySummary = {
      id: 'link-1' as never,
      location: { providerId: 'local', uri: 'file:///a/b/data.json' },
      name: 'data.json',
      kind: 'symlink',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const coreViewAction: ActionDescriptor = {
      id: 'core.view',
      title: 'View',
      defaultShortcuts: [{ key: 'F3' }],
      category: 'test',
      contextRequirements: {},
      source: { kind: 'core' },
    };
    const context = makeContext({
      registeredActions: [...ACTIONS, coreViewAction],
      actionsWithFavourites: () => [...ACTIONS, coreViewAction],
      getViewer: () => undefined,
      openViewer,
      selections: new Map([
        ['pane-a:tab', { selectedEntryIds: [], cursorEntryId: 'link-1' as never }],
      ]),
      directories: new Map([
        ['pane-a:tab', { entries: [cursorLink] } as unknown as PaneDirectoryView],
      ]),
    });

    createGlobalKeydownHandler(context)(keydown('F3'));
    expect(openViewer).toHaveBeenCalledWith(PANE_B, cursorLink, undefined);
  });

  it('Shift+F3 opens the lightbox for the cursor entry in the other pane', () => {
    const openLightbox = vi.fn();
    const image: EntrySummary = {
      id: 'img-1' as never,
      location: { providerId: 'local', uri: 'file:///a/b/photo.png' },
      name: 'photo.png',
      kind: 'file',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const lightbox: ActionDescriptor = {
      id: 'core.lightbox',
      title: 'Lightbox',
      defaultShortcuts: [{ key: 'F3', shift: true }],
      category: 'test',
      contextRequirements: {},
      source: { kind: 'core' },
    };
    const context = makeContext({
      registeredActions: [...ACTIONS, lightbox],
      actionsWithFavourites: () => [...ACTIONS, lightbox],
      getViewer: () => undefined,
      openLightbox,
      selections: new Map([['pane-a:tab', { selectedEntryIds: [], cursorEntryId: image.id }]]),
      directories: new Map([['pane-a:tab', { entries: [image] } as unknown as PaneDirectoryView]]),
    });
    const event = keydown('F3', { shiftKey: true });
    expect(dispatchGlobalKeydown(context, event)).toBe('core.lightbox');
    expect(openLightbox).toHaveBeenCalledWith(PANE_B, image, PANE_A);
  });

  it('Shift+F3 with no file under the cursor opens the lightbox on the browsed folder', () => {
    const openLightbox = vi.fn();
    const folder: EntrySummary = {
      id: 'dir-1' as never,
      location: { providerId: 'local', uri: 'file:///a/b/sub' },
      name: 'sub',
      kind: 'directory',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const lightbox: ActionDescriptor = {
      id: 'core.lightbox',
      title: 'Lightbox',
      defaultShortcuts: [{ key: 'F3', shift: true }],
      category: 'test',
      contextRequirements: {},
      source: { kind: 'core' },
    };
    const context = makeContext({
      registeredActions: [...ACTIONS, lightbox],
      actionsWithFavourites: () => [...ACTIONS, lightbox],
      getViewer: () => undefined,
      openLightbox,
      selections: new Map([['pane-a:tab', { selectedEntryIds: [], cursorEntryId: folder.id }]]),
      directories: new Map([['pane-a:tab', { entries: [folder] } as unknown as PaneDirectoryView]]),
    });
    expect(dispatchGlobalKeydown(context, keydown('F3', { shiftKey: true }))).toBe('core.lightbox');
    expect(openLightbox).toHaveBeenCalledWith(PANE_B, undefined, PANE_A);
  });

  it('a plain viewer (F3) ignores J/K and Escape paging', () => {
    const stepGallery = vi.fn(() => true);
    const closeViewer = vi.fn();
    const context = makeContext({
      getViewer: (paneId) =>
        paneId === PANE_A
          ? ({
              controller: {} as never,
              state: { status: 'ready', content: { kind: 'image' } } as never,
            } as never)
          : undefined,
      stepGallery,
      closeViewer,
    });
    createGlobalKeydownHandler(context)(keydown('j'));
    createGlobalKeydownHandler(context)(keydown('Escape'));
    expect(stepGallery).not.toHaveBeenCalled();
    expect(closeViewer).not.toHaveBeenCalled();
  });

  it('F3 on a folder calculates its size instead of opening the OS file manager', () => {
    const invokeActionById = vi.fn();
    const calculateFolderSize = vi.fn();
    const folder: EntrySummary = {
      id: 'folder-1' as never,
      location: { providerId: 'local', uri: 'file:///a/b/photos' },
      name: 'photos',
      kind: 'directory',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const coreViewAction: ActionDescriptor = {
      id: 'core.view',
      title: 'View',
      defaultShortcuts: [{ key: 'F3' }],
      category: 'test',
      contextRequirements: {},
      source: { kind: 'core' },
    };
    const coreOpenAction: ActionDescriptor = {
      ...coreViewAction,
      id: 'core.open',
      defaultShortcuts: [],
    };
    const context = makeContext({
      registeredActions: [...ACTIONS, coreViewAction, coreOpenAction],
      actionsWithFavourites: () => [...ACTIONS, coreViewAction, coreOpenAction],
      getViewer: () => undefined,
      invokeActionById,
      calculateFolderSize,
      platformActionParameters: () => ({ uri: folder.location.uri }),
      // Nothing is selected: only the cursor rests on the folder.
      actionContext: () => ({ paneId: PANE_A }),
      selections: new Map([['pane-a:tab', { selectedEntryIds: [], cursorEntryId: folder.id }]]),
      directories: new Map([['pane-a:tab', { entries: [folder] } as unknown as PaneDirectoryView]]),
    });

    createGlobalKeydownHandler(context)(keydown('F3'));

    expect(calculateFolderSize).toHaveBeenCalledWith(PANE_A, folder);
    expect(invokeActionById).not.toHaveBeenCalled();
  });

  it('F3 opens a selected PDF image result on its exact indexed page', () => {
    const openViewer = vi.fn();
    const pdf: EntrySummary = {
      id: 'pdf-image-result' as never,
      location: { providerId: 'local', uri: 'file:///a/b/scanned.pdf' },
      name: 'scanned.pdf',
      kind: 'file',
      mimeType: 'application/pdf',
      hidden: false,
      readOnly: false,
      metadataRevision: 0,
    };
    const coreViewAction: ActionDescriptor = {
      id: 'core.view',
      title: 'View',
      defaultShortcuts: [{ key: 'F3' }],
      category: 'test',
      contextRequirements: {},
      source: { kind: 'core' },
    };
    const context = makeContext({
      registeredActions: [...ACTIONS, coreViewAction],
      actionsWithFavourites: () => [...ACTIONS, coreViewAction],
      getViewer: () => undefined,
      openViewer,
      pdfImagePageForEntry: () => 3,
      selections: new Map([['pane-a:tab', { selectedEntryIds: [], cursorEntryId: pdf.id }]]),
      directories: new Map([['pane-a:tab', { entries: [pdf] } as unknown as PaneDirectoryView]]),
    });
    createGlobalKeydownHandler(context)(keydown('F3'));
    expect(openViewer).toHaveBeenCalledWith(PANE_B, pdf, undefined, undefined, 3);
  });
});

describe('createGlobalKeydownHandler clipboard paste', () => {
  const source: Location = { providerId: 'local', uri: 'file:///a/report.txt' };
  const destination: Location = { providerId: 'local', uri: 'file:///a' };
  const flushPaste = () => new Promise((resolve) => setTimeout(resolve, 0));

  function pasteContext(activeLocation: Location) {
    const copy = vi.fn().mockResolvedValue({});
    const duplicate = vi.fn().mockResolvedValue({});
    return {
      copy,
      duplicate,
      context: makeContext({
        clipboard: () => ({ mode: 'copy', locations: [source] }),
        activeDirectory: () => ({ paneId: PANE_A, location: activeLocation }),
        directories: new Map([
          [
            'pane-a:tab',
            {
              location: activeLocation,
              state: { type: 'loaded' },
              writable: true,
              entries: [],
            } as unknown as PaneDirectoryView,
          ],
        ]),
        opsController: { copy, duplicate } as unknown as OperationsController,
      }),
    };
  }

  it('duplicates copied cursor entries when Cmd+V pastes into their current folder', async () => {
    const { context, copy, duplicate } = pasteContext(destination);
    const macContext = {
      ...context,
      state: () => ({ ...context.state(), platform: 'macos' as const }),
    };

    createGlobalKeydownHandler(macContext)(keydown('v', { metaKey: true }));
    await flushPaste();

    expect(duplicate).toHaveBeenCalledWith([source]);
    expect(copy).not.toHaveBeenCalled();
  });

  it('pastes files copied in the system file manager through a copy job', async () => {
    const external: Location = { providerId: 'local', uri: 'file:///finder/photo.jpg' };
    const otherFolder: Location = { providerId: 'local', uri: 'file:///b' };
    const { context, copy, duplicate } = pasteContext(otherFolder);
    const event = keydown('v', { ctrlKey: true });

    createGlobalKeydownHandler({
      ...context,
      resolvePasteClipboard: () => Promise.resolve({ mode: 'copy', locations: [external] }),
    })(event);
    await flushPaste();

    expect(event.defaultPrevented).toBe(true);
    expect(copy).toHaveBeenCalledWith([external], otherFolder);
    expect(duplicate).not.toHaveBeenCalled();
  });

  it('keeps original names by using copy when pasted into another folder', async () => {
    const otherFolder: Location = { providerId: 'local', uri: 'file:///b' };
    const { context, copy, duplicate } = pasteContext(otherFolder);

    createGlobalKeydownHandler(context)(keydown('v', { ctrlKey: true }));
    await flushPaste();

    expect(copy).toHaveBeenCalledWith([source], otherFolder);
    expect(duplicate).not.toHaveBeenCalled();
  });

  it.each(['fm-knowledge-subjects', 'fm-knowledge-question', 'find-files-query'])(
    'leaves native clipboard editing untouched in %s',
    (id) => {
      const { context, duplicate } = pasteContext(destination);
      const macContext = {
        ...context,
        state: () => ({ ...context.state(), platform: 'macos' as const }),
      };
      const input = document.createElement(id === 'find-files-query' ? 'input' : 'textarea');
      input.id = id;
      document.body.append(input);
      const handler = createGlobalKeydownHandler(macContext);
      document.addEventListener('keydown', handler);
      try {
        for (const key of ['c', 'x', 'v']) {
          const event = keydown(key, { metaKey: true });
          input.dispatchEvent(event);
          expect(event.defaultPrevented, `${id}: Cmd+${key}`).toBe(false);
        }
        expect(duplicate).not.toHaveBeenCalled();
      } finally {
        document.removeEventListener('keydown', handler);
        input.remove();
      }
    },
  );

  it('preserves editing inside a shadow-root text field without routing paste to files', () => {
    const { context, duplicate } = pasteContext(destination);
    const host = document.createElement('div');
    const shadow = host.attachShadow({ mode: 'open' });
    const input = document.createElement('textarea');
    shadow.append(input);
    document.body.append(host);
    const handler = createGlobalKeydownHandler({
      ...context,
      state: () => ({ ...context.state(), platform: 'macos' as const }),
    });
    document.addEventListener('keydown', handler);
    try {
      const event = keydown('v', { metaKey: true, composed: true });
      input.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(false);
      expect(duplicate).not.toHaveBeenCalled();
    } finally {
      document.removeEventListener('keydown', handler);
      host.remove();
    }
  });
});

describe('Cmd+C with selected page text', () => {
  const selected: Location = { providerId: 'local', uri: 'file:///a/photo.jpg' };

  function copyWithText(selectable: boolean) {
    const replaceClipboard = vi.fn();
    const handler = createGlobalKeydownHandler(
      makeContext({
        platform: 'macos',
        selectedLocations: () => [selected],
        replaceClipboard,
      }),
    );
    const passage = document.createElement('p');
    passage.textContent = 'Selectable passage';
    passage.style.userSelect = selectable ? 'text' : 'none';
    document.body.append(passage);
    window.getSelection()?.selectAllChildren(passage);
    document.addEventListener('keydown', handler);
    try {
      const event = keydown('c', { metaKey: true });
      document.body.dispatchEvent(event);
      return { prevented: event.defaultPrevented, replaceClipboard };
    } finally {
      document.removeEventListener('keydown', handler);
      window.getSelection()?.removeAllRanges();
      passage.remove();
    }
  }

  it('leaves copy to the native clipboard when selectable text is selected', () => {
    const { prevented, replaceClipboard } = copyWithText(true);
    expect(prevented).toBe(false);
    expect(replaceClipboard).not.toHaveBeenCalled();
  });

  it('still copies the selected files when the selection is in non-selectable chrome', () => {
    const { prevented, replaceClipboard } = copyWithText(false);
    expect(prevented).toBe(true);
    expect(replaceClipboard).toHaveBeenCalledOnce();
  });
});

describe('file clipboard shortcuts from the quick-filter input', () => {
  const selected: Location = { providerId: 'local', uri: 'file:///a/photo.jpg' };

  async function mountFilter(query: string) {
    const { default: m } = await import('mithril');
    const { QuickFilterInput } = await import('../quick-filter/quick-filter-input');
    const replaceClipboard = vi.fn();
    const handler = createGlobalKeydownHandler(
      makeContext({
        platform: 'macos',
        selectedLocations: () => [selected],
        replaceClipboard,
      }),
    );
    const root = document.createElement('div');
    document.body.append(root);
    document.addEventListener('keydown', handler);
    m.mount(root, {
      view: () =>
        m(QuickFilterInput, {
          query,
          onQueryChange: () => undefined,
          onCommit: () => undefined,
          onClose: () => undefined,
        }),
    });
    const input = root.querySelector('input') as HTMLInputElement;
    return {
      input,
      replaceClipboard,
      cleanup: () => {
        document.removeEventListener('keydown', handler);
        m.mount(root, null);
        root.remove();
      },
    };
  }

  it.each([
    ['c', 'copy'],
    ['x', 'move'],
  ])('Cmd+%s with no text selected puts the selected files on the clipboard', async (key, mode) => {
    const { input, replaceClipboard, cleanup } = await mountFilter('*.jpg');
    try {
      input.setSelectionRange(input.value.length, input.value.length);
      const event = keydown(key, { metaKey: true });
      input.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(true);
      expect(replaceClipboard).toHaveBeenCalledWith({ mode, locations: [selected] });
    } finally {
      cleanup();
    }
  });

  it('keeps native text copy when the filter text is selected', async () => {
    const { input, replaceClipboard, cleanup } = await mountFilter('*.jpg');
    try {
      input.setSelectionRange(0, input.value.length);
      const event = keydown('c', { metaKey: true });
      input.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(false);
      expect(replaceClipboard).not.toHaveBeenCalled();
    } finally {
      cleanup();
    }
  });

  it('keeps Cmd+V as native text paste into the filter', async () => {
    const { input, replaceClipboard, cleanup } = await mountFilter('');
    try {
      const event = keydown('v', { metaKey: true });
      input.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(false);
      expect(replaceClipboard).not.toHaveBeenCalled();
    } finally {
      cleanup();
    }
  });
});

describe('photo compare view', () => {
  it('ignores keys while it is open, even with the focus on the body', () => {
    const toggleSyncBrowsing = vi.fn();
    const context = makeContext({ toggleSyncBrowsing });
    const press = () =>
      createGlobalKeydownHandler(context)(keydown('s', { ctrlKey: true, altKey: true }));
    const overlay = document.createElement('div');
    overlay.className = 'fm-compare';
    document.body.append(overlay);
    press();
    overlay.remove();
    expect(toggleSyncBrowsing).not.toHaveBeenCalled();
    press();
    expect(toggleSyncBrowsing).toHaveBeenCalledOnce();
  });
});
