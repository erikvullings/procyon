import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { closeAllMenus } from '../../components/menu-coordinator';
import type { KeybindingRuntime } from '../../keybindings/dispatcher';
import type {
  ActionDescriptor,
  Connection,
  EntryId,
  EntrySummary,
  FavouriteLocation,
  LoadingState,
  Location,
  NetworkConnectionPrefill,
  NetworkHosts,
  PaneId,
  SavedSearch,
  SortDescriptor,
  SystemLocation,
  TabId,
  Volume,
  VolumeCapacity,
} from '../../models';
import type { GridIconSize } from '../directory-table/directory-grid';
import type { DirectoryColumnDescriptor } from '../directory-table/directory-table';
import type { NativeIconLoader } from '../directory-table/native-icon-loader';
import type { PhotosViewState } from '../directory-table/photos-layout';
import { ThumbnailLoader } from '../directory-table/thumbnail-loader';
import type { DropEventState, DropModifiers } from '../drag-drop/drag-drop';
import type { EntryFormatSettings } from '../entry-formatting/entry-formatting';
import type { SearchPresentation } from '../search/search-presentation';
import type { SelectionPlatform } from '../selection/keybindings';
import type { SelectionAction } from '../selection/selection';
import {
  breadcrumbSegments,
  Pane,
  type PaneAttrs,
  type PaneTab,
  SELECTION_MASK_STORAGE_KEY,
  searchResultTitle,
} from './pane';

let root: HTMLElement;

/** The pane formats sizes for the host locale, so the decimal separator is not
 * a fixed `.` - assert through the same formatter rather than a literal. */
const decimal = (value: number): string =>
  new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 }).format(value);

const entries: readonly EntrySummary[] = [
  {
    id: 'one' as EntryId,
    location: { providerId: 'file', uri: 'file:///home/erik/one.txt' },
    name: 'one.txt',
    kind: 'file',
    size: 1_024,
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  },
  {
    id: 'two' as EntryId,
    location: { providerId: 'file', uri: 'file:///home/erik/two.txt' },
    name: 'two.txt',
    kind: 'file',
    size: 2_048,
    hidden: false,
    readOnly: false,
    metadataRevision: 1,
  },
];

const keybindingActions = [
  { id: 'core.rename', title: 'Rename', defaultShortcuts: [{ key: 'F2' }] },
  {
    id: 'core.focusLocation',
    title: 'Focus location',
    defaultShortcuts: [{ key: 'L', ctrl: true }],
  },
  { id: 'core.open', title: 'Open', defaultShortcuts: [{ key: 'ENTER' }] },
  {
    id: 'core.parent',
    title: 'Parent directory',
    defaultShortcuts: [{ key: 'BACKSPACE' }, { key: 'PageUp', ctrl: true }],
  },
  { id: 'core.moveCursorDown', title: 'Move down', defaultShortcuts: [{ key: 'ARROWDOWN' }] },
  { id: 'core.moveCursorUp', title: 'Move up', defaultShortcuts: [{ key: 'ARROWUP' }] },
  { id: 'core.moveCursorPageDown', title: 'Page down', defaultShortcuts: [{ key: 'PAGEDOWN' }] },
  { id: 'core.moveCursorPageUp', title: 'Page up', defaultShortcuts: [{ key: 'PAGEUP' }] },
  { id: 'core.moveCursorFirst', title: 'First', defaultShortcuts: [{ key: 'HOME' }] },
  { id: 'core.moveCursorLast', title: 'Last', defaultShortcuts: [{ key: 'END' }] },
  {
    id: 'core.extendSelectionDown',
    title: 'Extend down',
    defaultShortcuts: [{ key: 'ARROWDOWN', shift: true }],
  },
  {
    id: 'core.extendSelectionUp',
    title: 'Extend up',
    defaultShortcuts: [{ key: 'ARROWUP', shift: true }],
  },
  { id: 'core.toggleSelection', title: 'Toggle selection', defaultShortcuts: [] },
  { id: 'core.selectAll', title: 'Select all', defaultShortcuts: [{ key: 'A', ctrl: true }] },
  {
    id: 'core.invertSelection',
    title: 'Invert',
    defaultShortcuts: [{ key: '*' }, { key: '*', shift: true }],
  },
  {
    id: 'core.selectByMask',
    title: 'Select by mask',
    defaultShortcuts: [{ key: '+' }, { key: '+', shift: true }],
  },
  {
    id: 'core.deselectByMask',
    title: 'Deselect by mask',
    defaultShortcuts: [{ key: '-' }, { key: '_', shift: true }],
  },
  {
    id: 'core.toggleSelectionAndAdvance',
    title: 'Toggle selection and advance',
    defaultShortcuts: [{ key: 'INSERT' }, { key: ' ' }],
  },
  {
    id: 'core.restoreSelection',
    title: 'Restore previous selection',
    defaultShortcuts: [{ key: '/' }],
  },
].map(
  (action): ActionDescriptor => ({
    category: 'test',
    contextRequirements: {},
    source: { kind: 'core' },
    ...action,
  }),
);

const defaultTabs: readonly PaneTab[] = [
  { id: 'tab-1' as TabId, title: 'erik', path: '/home/erik' },
];

function sampleConnection(overrides: Partial<Connection> = {}): Connection {
  return {
    id: 'connection-1',
    name: 'Home Server',
    kind: 'ssh',
    configuration: {
      kind: 'ssh',
      host: 'example.test',
      port: 22,
      username: 'erik',
      startPath: null,
      authentication: 'password',
      hostKeyPolicy: 'promptOnFirstUse',
      keepaliveSeconds: null,
    },
    hasCredential: true,
    status: 'disconnected',
    createdAt: '2026-01-01T00:00:00.000Z',
    updatedAt: '2026-01-01T00:00:00.000Z',
    ...overrides,
  };
}

/** Flat input shape accepted by the test factory — mirrors the old flat PaneAttrs API. */
type FlatAttrsInput = Partial<{
  // Location
  path: string;
  locationUri: string;
  tabTitle: string;
  searchPresentation: SearchPresentation;
  onRefreshSearch: () => void;
  // Tabs
  tabs: readonly PaneTab[];
  activeTabId: TabId;
  onSelectTab: (tabId: TabId) => void;
  onCloseTab: (tabId: TabId) => void;
  onNewTab: () => void;
  paneId: PaneId;
  onMoveTab: (
    sourcePaneId: PaneId,
    tabId: TabId,
    targetPaneId: PaneId,
    targetIndex: number,
  ) => void;
  onTabDragOver: (tabId: TabId, event: DropEventState) => boolean;
  onTabDrop: (tabId: TabId, event: DropModifiers) => void;
  // Favourites props (flat for test convenience)
  location: Location;
  currentLocationIsSavedSearch: boolean;
  favouriteLocations: readonly FavouriteLocation[];
  recentLocations: readonly Location[];
  savedSearches: readonly SavedSearch[];
  volumes: readonly Volume[];
  volumesError: string;
  networkHosts: NetworkHosts;
  onOpenDiscoveredService: (prefill: NetworkConnectionPrefill) => void;
  onMountDiscoveredHost: (host: string) => void;
  onRetryVolumes: () => void | Promise<void>;
  systemLocations: readonly SystemLocation[];
  systemLocationsError: string;
  onRetrySystemLocations: () => void | Promise<void>;
  connections: readonly Connection[];
  onManageConnections: () => void;
  onOpenSavedSearch: (saved: SavedSearch) => void;
  onRefreshConnections: () => void | Promise<void>;
  unavailableLocations: ReadonlySet<string>;
  onNavigateLocation: (location: Location) => void | Promise<void>;
  onAddFavourite: (label: string, location: Location) => void | Promise<void>;
  onDeleteFavourite: (location: Location) => void | Promise<void>;
  onReorderFavourites: (from: number, to: number) => void | Promise<void>;
  // Table config props
  sortLabel: string;
  sort: readonly SortDescriptor[];
  formatSettings: EntryFormatSettings;
  pluginColumns: readonly DirectoryColumnDescriptor[];
  nativeIconLoader: NativeIconLoader;
  thumbnailLoader: ThumbnailLoader;
  viewMode: 'table' | 'grid';
  iconSize: GridIconSize;
  onViewModeChange: (viewMode: 'table' | 'grid', iconSize: GridIconSize) => void;
  photos: PhotosViewState;
  onPhotosChange: (next: PhotosViewState | undefined) => void;
  onOpenLightbox: (entry: EntrySummary) => void;
  viewRemembered: boolean;
  onForgetView: () => void;
  // Directory summary props
  hasMore: boolean;
  totalEntryCount: number;
  totalKnownEntries: number;
  totalKnownSize: number;
  totalKnownFileCount: number;
  volumeCapacity: VolumeCapacity;
  hiddenSelectedCount: number;
  // Filter props
  filterOpen: boolean;
  filterQuery: string;
  onFilterQueryChange: (query: string) => void;
  onFilterCommit: () => void;
  onFilterClose: () => void;
  // Navigation props
  onNavigate: (path: string) => void | Promise<void>;
  onBack: () => void | Promise<void>;
  onForward: () => void | Promise<void>;
  onParent: () => void | Promise<void>;
  canNavigateBack: boolean;
  canNavigateForward: boolean;
  // Directory data
  state: LoadingState;
  entries: readonly EntrySummary[];
  selectedEntryIds: ReadonlySet<EntryId>;
  cutEntryIds: ReadonlySet<EntryId>;
  active: boolean;
  cursorIndex: number;
  platform: SelectionPlatform;
  keybindingRuntime: KeybindingRuntime;
  actions: readonly ActionDescriptor[];
  keybindingOverrides: Readonly<Record<string, string>>;
  // Operations
  onOpenEntry: (entry: EntrySummary, evidenceQuery?: string) => void | Promise<void>;
  onSearchKnowledge: () => void;
  onSelectionAction: (action: SelectionAction) => void;
  onRetry: () => void | Promise<void>;
  onLoadNextPage: () => void | Promise<void>;
  onSortChange: (sort: readonly SortDescriptor[]) => void;
  onRename: (entry: EntrySummary, name: string) => void | Promise<void>;
  onMultiRename: (entries: readonly EntrySummary[]) => void;
  onContextMenu: (entries: readonly EntrySummary[], x: number, y: number) => void;
  contextTargetEntryId: EntryId;
  onDragStart: (entries: readonly EntrySummary[], event: DragEvent) => void;
  onDragOver: (entry: EntrySummary | undefined, event: DropEventState) => boolean;
  onDrop: (entry: EntrySummary | undefined, event: DropModifiers) => void;
  viewerContent: m.Children;
}>;

/** Builds a PaneAttrs from a flat legacy-style input, keeping test call sites unchanged. */
function attrs(input: FlatAttrsInput = {}): PaneAttrs {
  return {
    path: input.path ?? '/home/erik',
    ...(input.locationUri === undefined ? {} : { locationUri: input.locationUri }),
    tabTitle: input.tabTitle ?? 'erik',
    ...(input.searchPresentation === undefined
      ? {}
      : { searchPresentation: input.searchPresentation }),
    ...(input.onRefreshSearch === undefined ? {} : { onRefreshSearch: input.onRefreshSearch }),
    tabs: input.tabs ?? defaultTabs,
    paneId: input.paneId ?? ('pane-1' as PaneId),
    activeTabId: input.activeTabId ?? ('tab-1' as TabId),
    onSelectTab: input.onSelectTab ?? vi.fn(),
    onCloseTab: input.onCloseTab ?? vi.fn(),
    onNewTab: input.onNewTab ?? vi.fn(),
    onMoveTab: input.onMoveTab ?? vi.fn(),
    ...(input.onTabDragOver === undefined ? {} : { onTabDragOver: input.onTabDragOver }),
    ...(input.onTabDrop === undefined ? {} : { onTabDrop: input.onTabDrop }),
    favourites: {
      location: input.location,
      currentLocationIsSavedSearch: input.currentLocationIsSavedSearch,
      favouriteLocations: input.favouriteLocations,
      recentLocations: input.recentLocations,
      savedSearches: input.savedSearches,
      volumes: input.volumes,
      volumesError: input.volumesError,
      networkHosts: input.networkHosts,
      onOpenDiscoveredService: input.onOpenDiscoveredService,
      onMountDiscoveredHost: input.onMountDiscoveredHost,
      onRetryVolumes: input.onRetryVolumes,
      systemLocations: input.systemLocations,
      systemLocationsError: input.systemLocationsError,
      onRetrySystemLocations: input.onRetrySystemLocations,
      connections: input.connections,
      onManageConnections: input.onManageConnections,
      onOpenSavedSearch: input.onOpenSavedSearch,
      onRefreshConnections: input.onRefreshConnections,
      unavailableLocations: input.unavailableLocations,
      onNavigateLocation: input.onNavigateLocation,
      onAddFavourite: input.onAddFavourite,
      onDeleteFavourite: input.onDeleteFavourite,
      onReorderFavourites: input.onReorderFavourites,
    },
    tableConfig: {
      sortLabel: input.sortLabel ?? 'Name ascending',
      sort: input.sort ?? [{ columnId: 'core.name', direction: 'ascending' }],
      formatSettings: input.formatSettings,
      pluginColumns: input.pluginColumns,
      nativeIconLoader: input.nativeIconLoader,
      thumbnailLoader: input.thumbnailLoader,
      viewMode: input.viewMode,
      iconSize: input.iconSize,
      onViewModeChange: input.onViewModeChange,
      photos: input.photos,
      onPhotosChange: input.onPhotosChange,
      onOpenLightbox: input.onOpenLightbox,
      viewRemembered: input.viewRemembered,
      onForgetView: input.onForgetView,
    },
    directorySummary: {
      hasMore: input.hasMore,
      totalEntryCount: input.totalEntryCount ?? entries.length,
      totalKnownEntries: input.totalKnownEntries,
      totalKnownSize: input.totalKnownSize,
      totalKnownFileCount: input.totalKnownFileCount,
      volumeCapacity: input.volumeCapacity,
      hiddenSelectedCount: input.hiddenSelectedCount ?? 0,
    },
    filter: {
      filterOpen: input.filterOpen ?? false,
      filterQuery: input.filterQuery ?? '',
      onFilterQueryChange: input.onFilterQueryChange ?? vi.fn(),
      onFilterCommit: input.onFilterCommit ?? vi.fn(),
      onFilterClose: input.onFilterClose ?? vi.fn(),
      matchMode: 'fuzzy',
      onToggleMatchMode: vi.fn(),
    },
    navigation: {
      onNavigate: input.onNavigate ?? vi.fn(),
      onBack: input.onBack ?? vi.fn(),
      onForward: input.onForward ?? vi.fn(),
      onParent: input.onParent ?? vi.fn(),
      canNavigateBack: input.canNavigateBack ?? true,
      canNavigateForward: input.canNavigateForward ?? true,
    },
    state: input.state ?? { type: 'loaded' },
    entries: input.entries ?? entries,
    selectedEntryIds: input.selectedEntryIds ?? new Set<EntryId>(),
    cutEntryIds: input.cutEntryIds ?? new Set<EntryId>(),
    active: input.active ?? true,
    ...(input.cursorIndex === undefined ? {} : { cursorIndex: input.cursorIndex }),
    ...(input.contextTargetEntryId === undefined
      ? {}
      : { contextTargetEntryId: input.contextTargetEntryId }),
    platform: input.platform ?? 'linux',
    keybindingRuntime: input.keybindingRuntime ?? 'desktop',
    actions: input.actions ?? keybindingActions,
    keybindingOverrides: input.keybindingOverrides ?? {},
    onOpenEntry: input.onOpenEntry ?? vi.fn(),
    ...(input.onSearchKnowledge === undefined
      ? {}
      : { onSearchKnowledge: input.onSearchKnowledge }),
    onSelectionAction: input.onSelectionAction ?? vi.fn(),
    onRetry: input.onRetry ?? vi.fn(),
    onLoadNextPage: input.onLoadNextPage ?? vi.fn(),
    onSortChange: input.onSortChange ?? vi.fn(),
    onRename: input.onRename ?? vi.fn(),
    ...(input.onMultiRename === undefined ? {} : { onMultiRename: input.onMultiRename }),
    onContextMenu: input.onContextMenu ?? vi.fn(),
    ...(input.onDragStart === undefined ? {} : { onDragStart: input.onDragStart }),
    ...(input.onDragOver === undefined ? {} : { onDragOver: input.onDragOver }),
    ...(input.onDrop === undefined ? {} : { onDrop: input.onDrop }),
    ...(input.viewerContent === undefined ? {} : { viewerContent: input.viewerContent }),
  };
}

describe('Pane inline rename', () => {
  it('starts with F2, preselects the basename, validates, cancels, and commits with Enter', () => {
    const onRename = vi.fn();
    mount(attrs({ cursorIndex: 0, selectedEntryIds: new Set(['one' as EntryId]), onRename }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true }));
    m.redraw.sync();
    let input = root.querySelector<HTMLInputElement>('.fm-inline-rename-input');
    expect(input?.value).toBe('one.txt');
    expect(input?.selectionStart).toBe(0);
    expect(input?.selectionEnd).toBe(3);
    expect(input?.closest('.fm-directory-row')?.classList).not.toContain('fm-cursor-row');
    expect(input?.closest('.fm-directory-name')?.querySelector('.fm-entry-icon')).not.toBeNull();

    if (input === null) throw new Error('rename input missing');
    input.value = '../bad';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('[role="alert"]')?.textContent).toContain('single');
    expect(onRename).not.toHaveBeenCalled();

    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('.fm-inline-rename-input')).toBeNull();

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true }));
    m.redraw.sync();
    input = root.querySelector<HTMLInputElement>('.fm-inline-rename-input');
    if (input === null) throw new Error('rename input missing');
    input.value = 'renamed.txt';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(onRename).toHaveBeenCalledWith(entries[0], 'renamed.txt');
    expect(document.activeElement).toBe(pane);
  });

  it('starts inline rename on the requested entry when the rename request changes, not on first render', () => {
    const base = attrs({ cursorIndex: 0, selectedEntryIds: new Set(['one' as EntryId]) });
    const rerender = mountUpdating({
      ...base,
      renameRequest: { revision: 3, entryIds: ['one' as EntryId] },
    });
    m.redraw.sync();
    expect(root.querySelector('.fm-inline-rename-input')).toBeNull();

    // The cursor stays on "one", but the context menu targeted the second entry.
    const target = base.entries[1] as EntrySummary;
    rerender({ ...base, renameRequest: { revision: 4, entryIds: [target.id] } });
    m.redraw.sync();
    expect(root.querySelector<HTMLInputElement>('.fm-inline-rename-input')?.value).toBe(
      target.name,
    );
  });

  it('lists subfolders from a breadcrumb separator and navigates into the chosen one', async () => {
    const onNavigate = vi.fn();
    const onListSubfolders = vi.fn(async () => ['alpha', 'beta']);
    const base = attrs({ path: '/home/erik', onNavigate });
    mount({ ...base, navigation: { ...base.navigation, onListSubfolders } });
    const separators = root.querySelectorAll<HTMLButtonElement>('.fm-breadcrumb-separator');
    separators[1]?.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    m.redraw.sync();

    expect(onListSubfolders).toHaveBeenCalledWith('/home');
    const items = [...root.querySelectorAll<HTMLButtonElement>('.fm-subfolder-item')];
    expect(items.map((item) => item.textContent)).toEqual(['alpha', 'beta']);
    items[1]?.click();
    expect(onNavigate).toHaveBeenCalledWith('/home/beta');
  });

  it('blocks folder navigation until inline rename is committed or cancelled', () => {
    const onNavigate = vi.fn();
    const onOpenEntry = vi.fn();
    const onSelectTab = vi.fn();
    mount(
      attrs({
        cursorIndex: 0,
        selectedEntryIds: new Set(['one' as EntryId]),
        tabs: [...defaultTabs, { id: 'tab-2' as TabId, title: 'other', path: '/home/other' }],
        onNavigate,
        onOpenEntry,
        onSelectTab,
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true }));
    m.redraw.sync();

    root.querySelector<HTMLButtonElement>('.fm-breadcrumb-segment')?.click();
    root
      .querySelector<HTMLElement>('.fm-directory-row[data-entry-index="1"]')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    root.querySelector<HTMLElement>('[data-tab-id="tab-2"]')?.click();

    expect(onNavigate).not.toHaveBeenCalled();
    expect(onOpenEntry).not.toHaveBeenCalled();
    expect(onSelectTab).not.toHaveBeenCalled();
    expect(root.querySelector('.fm-inline-rename-input')).not.toBeNull();

    root
      .querySelector<HTMLInputElement>('.fm-inline-rename-input')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-breadcrumb-segment')?.click();
    expect(onNavigate).toHaveBeenCalledWith('/');
  });

  it('discards stale inline rename state after an external navigation', () => {
    const initial = attrs({
      cursorIndex: 0,
      selectedEntryIds: new Set(['one' as EntryId]),
    });
    const rerender = mountUpdating(initial);
    root
      .querySelector<HTMLElement>('.fm-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('.fm-inline-rename-input')).not.toBeNull();

    rerender({ ...initial, path: '/home/other', tabTitle: 'other' });
    rerender(initial);

    expect(root.querySelector('.fm-inline-rename-input')).toBeNull();
  });

  describe('Pane context menu', () => {
    it.each([
      ['directory table', '/home/erik', 'table', '.fm-directory-row'],
      ['directory grid', '/home/erik', 'grid', '.fm-grid-tile'],
      ['search results', 'search://local/synthetic', 'table', '.fm-directory-row'],
    ] as const)(
      'keeps the selection when right-clicking a different file in %s',
      (_label, path, viewMode, rowSelector) => {
        const onContextMenu = vi.fn();
        const onSelectionAction = vi.fn();
        const selected = new Set<EntryId>(['one' as EntryId]);
        const paneAttrs = attrs({
          path,
          viewMode,
          selectedEntryIds: selected,
          onContextMenu,
          onSelectionAction,
        });
        const rerender = mountUpdating(paneAttrs);
        const row = root.querySelector<HTMLElement>(`${rowSelector}[data-entry-index="1"]`);
        row?.dispatchEvent(
          new MouseEvent('contextmenu', { bubbles: true, clientX: 12, clientY: 24 }),
        );
        expect(onSelectionAction).toHaveBeenCalledWith({
          type: 'setCursor',
          entryId: entries[1]?.id,
        });
        expect(selected).toEqual(new Set(['one']));
        expect(onContextMenu).toHaveBeenLastCalledWith([entries[1]], 12, 24);
        expect(root.querySelector(`${rowSelector}[data-entry-index="0"]`)?.className).toContain(
          viewMode === 'grid' ? 'fm-selected-tile' : 'fm-selected-row',
        );
        rerender({
          ...paneAttrs,
          active: false,
          cursorIndex: 1,
          contextTargetEntryId: 'two' as EntryId,
        });
        const target = root.querySelector<HTMLElement>(`${rowSelector}[data-entry-index="1"]`);
        expect(root.querySelector('.fm-pane')?.getAttribute('data-active')).toBe('false');
        expect(target?.classList).toContain(
          viewMode === 'grid' ? 'fm-context-target-tile' : 'fm-context-target-row',
        );
        expect(target?.getAttribute('aria-selected')).toBe('false');
        expect(root.querySelector(`${rowSelector}[data-entry-index="0"]`)?.className).toContain(
          viewMode === 'grid' ? 'fm-selected-tile' : 'fm-selected-row',
        );
        rerender({ ...paneAttrs, active: false, cursorIndex: 1 });
        expect(root.querySelector(`${rowSelector}[data-entry-index="1"]`)?.classList).toContain(
          viewMode === 'grid' ? 'fm-cursor-tile' : 'fm-cursor-row',
        );
        expect(root.querySelector(`${rowSelector}[data-entry-index="1"]`)?.classList).not.toContain(
          viewMode === 'grid' ? 'fm-context-target-tile' : 'fm-context-target-row',
        );

        rerender({
          ...paneAttrs,
          selectedEntryIds: new Set<EntryId>(['one' as EntryId, 'two' as EntryId]),
        });
        onSelectionAction.mockClear();
        root
          .querySelector<HTMLElement>(`${rowSelector}[data-entry-index="1"]`)
          ?.dispatchEvent(
            new MouseEvent('contextmenu', { bubbles: true, clientX: 12, clientY: 24 }),
          );
        expect(onContextMenu).toHaveBeenLastCalledWith(entries, 12, 24);
        expect(onSelectionAction).not.toHaveBeenCalled();
      },
    );

    it('uses the cursor for a keyboard context menu and leaves background selection alone', () => {
      const onContextMenu = vi.fn();
      const onSelectionAction = vi.fn();
      const selected = new Set<EntryId>(['one' as EntryId]);
      mount(
        attrs({
          cursorIndex: 1,
          selectedEntryIds: selected,
          onContextMenu,
          onSelectionAction,
        }),
      );
      const viewport = root.querySelector<HTMLElement>('.fm-directory-viewport');
      viewport?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ContextMenu', bubbles: true }));
      expect(onContextMenu).toHaveBeenLastCalledWith([entries[1]], 12, 12);
      viewport?.dispatchEvent(
        new MouseEvent('contextmenu', { bubbles: true, clientX: 5, clientY: 6 }),
      );
      expect(onContextMenu).toHaveBeenLastCalledWith([], 5, 6);
      expect(selected).toEqual(new Set(['one']));
      expect(onSelectionAction).not.toHaveBeenCalled();
    });

    it('passes the synthetic parent row to its restricted context menu', () => {
      const parent: EntrySummary = {
        id: 'fm:parent:/home/erik' as EntryId,
        location: { providerId: 'file', uri: '/home/erik' },
        name: '..',
        kind: 'directory',
        hidden: false,
        readOnly: true,
        metadataRevision: 0,
      };
      const onContextMenu = vi.fn();
      mount(attrs({ entries: [parent, ...entries], onContextMenu }));

      root
        .querySelector<HTMLElement>('.fm-directory-row')
        ?.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: 12, clientY: 24 }));

      expect(onContextMenu).toHaveBeenCalledWith([parent], 12, 24);
    });
  });

  it('opens the multi-rename dialog instead of inline rename when F2 is pressed with more than one entry selected', () => {
    const onRename = vi.fn();
    const onMultiRename = vi.fn();
    mount(
      attrs({
        cursorIndex: 0,
        selectedEntryIds: new Set(['one' as EntryId, 'two' as EntryId]),
        onRename,
        onMultiRename,
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true }));
    m.redraw.sync();

    expect(onMultiRename).toHaveBeenCalledWith([entries[0], entries[1]]);
    expect(onRename).not.toHaveBeenCalled();
    expect(root.querySelector('.fm-inline-rename-input')).toBeNull();
  });
});

describe('Pane view-mode menu', () => {
  it('opens a menu offering list and three grid sizes, closing on selection', () => {
    const onViewModeChange = vi.fn();
    mount(attrs({ onViewModeChange }));

    expect(root.querySelector('.fm-view-mode-menu')).toBeNull();
    root.querySelector<HTMLButtonElement>('.fm-pane-view-mode')?.click();
    m.redraw.sync();

    const menu = root.querySelector('.fm-view-mode-menu');
    expect(menu).not.toBeNull();
    const items = Array.from(menu?.querySelectorAll('[role="menuitemradio"]') ?? []).map(
      (item) => item.textContent,
    );
    expect(items).toEqual(['List', 'Small icons', 'Medium icons', 'Large icons']);

    root
      .querySelectorAll<HTMLButtonElement>('.fm-view-mode-menu-item')[2]
      // "Medium icons"
      ?.click();
    m.redraw.sync();

    expect(onViewModeChange).toHaveBeenCalledWith('grid', 'medium');
    expect(root.querySelector('.fm-view-mode-menu')).toBeNull();
  });

  it('closes the view menu when favourites or a dialog opens, and on a menu opened elsewhere', async () => {
    mount(attrs({}));
    root.querySelector<HTMLButtonElement>('.fm-pane-view-mode')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-view-mode-menu')).not.toBeNull();

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-view-mode-menu')).toBeNull();
    expect(root.querySelector('.fm-favourites-menu')).not.toBeNull();

    closeAllMenus();
    m.redraw.sync();
    expect(root.querySelector('.fm-favourites-menu')).toBeNull();
  });

  it('marks the active option checked and shows the grid icon once in grid mode', () => {
    mount(attrs({ viewMode: 'grid', iconSize: 'large' }));

    expect(root.querySelector('.fm-icon-list')).toBeNull();
    expect(root.querySelector('.fm-icon-grid-dots')).not.toBeNull();

    root.querySelector<HTMLButtonElement>('.fm-pane-view-mode')?.click();
    m.redraw.sync();

    const items = root.querySelectorAll('.fm-view-mode-menu-item');
    expect(items[0]?.getAttribute('aria-checked')).toBe('false'); // List
    expect(items[3]?.getAttribute('aria-checked')).toBe('true'); // Large icons
  });

  it('flags a remembered view and offers to forget it (task 0270)', () => {
    const onForgetView = vi.fn();
    mount(attrs({ viewRemembered: true, onForgetView }));

    const button = root.querySelector<HTMLButtonElement>('.fm-pane-view-mode');
    expect(button?.classList.contains('fm-pane-view-remembered')).toBe(true);
    button?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-view-forget')?.click();
    m.redraw.sync();

    expect(onForgetView).toHaveBeenCalledOnce();
    expect(root.querySelector('.fm-view-mode-menu')).toBeNull();
  });

  it('shows no forget entry for a folder without a remembered view', () => {
    mount(attrs({}));
    root.querySelector<HTMLButtonElement>('.fm-pane-view-mode')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-view-forget')).toBeNull();
    expect(
      root.querySelector('.fm-pane-view-mode')?.classList.contains('fm-pane-view-remembered'),
    ).toBe(false);
  });

  it('closes the menu when clicking the backdrop without changing the view mode', () => {
    const onViewModeChange = vi.fn();
    mount(attrs({ onViewModeChange }));

    root.querySelector<HTMLButtonElement>('.fm-pane-view-mode')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-view-mode-menu')).not.toBeNull();

    root.querySelector<HTMLElement>('.fm-view-mode-menu-backdrop')?.click();
    m.redraw.sync();

    expect(root.querySelector('.fm-view-mode-menu')).toBeNull();
    expect(onViewModeChange).not.toHaveBeenCalled();
  });

  it('renders a DirectoryGrid instead of the table once viewMode is grid', () => {
    mount(attrs({ viewMode: 'grid' }));

    expect(root.querySelector('.fm-directory-grid')).not.toBeNull();
    expect(root.querySelector('.fm-directory-table')).toBeNull();
  });

  it('hides the grid-only sort and photo-mode controls in table view', () => {
    mount(attrs({ viewMode: 'table' }));

    expect(root.querySelector('.fm-pane-grid-sort')).toBeNull();
    expect(root.querySelector('.fm-pane-photo-mode')).toBeNull();
  });
});

describe('Pane Photos view (task 0450)', () => {
  const picture = (id: string, name: string, extension: string): EntrySummary => ({
    id: id as EntryId,
    location: { providerId: 'file', uri: `file:///home/erik/${name}` },
    name,
    kind: 'file',
    size: 10,
    hidden: false,
    readOnly: false,
    extension,
    metadataRevision: 1,
  });
  const mixed = [
    picture('a', 'a.jpg', 'jpg'),
    picture('doc', 'notes.txt', 'txt'),
    picture('b', 'b.png', 'png'),
  ];

  it('offers Photos in the view menu as one persisted change', () => {
    const onViewModeChange = vi.fn();
    const onPhotosChange = vi.fn();
    mount(attrs({ viewMode: 'table', onViewModeChange, onPhotosChange }));
    root.querySelector<HTMLButtonElement>('.fm-pane-view-mode')?.click();
    m.redraw.sync();

    const items = Array.from(root.querySelectorAll('.fm-view-mode-menu-item'));
    expect(items.at(-1)?.textContent).toBe('Photos (justified)');
    (items.at(-1) as HTMLButtonElement).click();

    expect(onViewModeChange).not.toHaveBeenCalled();
    expect(onPhotosChange).toHaveBeenCalledWith({ rowHeight: 180, showOthers: false });
  });

  it('marks Photos checked, and leaving it just changes the mode', () => {
    const onViewModeChange = vi.fn();
    const onPhotosChange = vi.fn();
    mount(
      attrs({
        viewMode: 'grid',
        photos: { rowHeight: 220, showOthers: false },
        onViewModeChange,
        onPhotosChange,
      }),
    );
    expect(root.querySelector('.fm-photos-bar')).not.toBeNull();
    root.querySelector<HTMLButtonElement>('.fm-pane-view-mode')?.click();
    m.redraw.sync();
    const items = Array.from(root.querySelectorAll<HTMLButtonElement>('.fm-view-mode-menu-item'));
    expect(items.at(-1)?.getAttribute('aria-checked')).toBe('true');
    expect(items[2]?.getAttribute('aria-checked')).toBe('false');

    items[0]?.click(); // List
    expect(onPhotosChange).not.toHaveBeenCalled();
    expect(onViewModeChange).toHaveBeenCalledWith('table', 'medium');
  });

  it('opens the lightbox with Space on a picture, and leaves other files to selection', () => {
    const onOpenLightbox = vi.fn();
    const onSelectionAction = vi.fn();
    const paneAttrs = attrs({
      entries: mixed,
      viewMode: 'grid',
      photos: { rowHeight: 180, showOthers: true },
      onOpenLightbox,
      onSelectionAction,
      cursorIndex: 2,
    });
    mount(paneAttrs);
    const pane = root.querySelector<HTMLElement>('.fm-pane');
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
    expect(onOpenLightbox).toHaveBeenCalledWith(mixed[2]);

    onOpenLightbox.mockClear();
    mount({ ...paneAttrs, cursorIndex: 1 });
    root
      .querySelector<HTMLElement>('.fm-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
    expect(onOpenLightbox).not.toHaveBeenCalled();
  });

  it('does not take Space outside the Photos view', () => {
    const onOpenLightbox = vi.fn();
    mount(
      attrs({
        entries: mixed,
        viewMode: 'grid',
        onOpenLightbox,
        cursorIndex: 0,
      }),
    );
    root
      .querySelector<HTMLElement>('.fm-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
    expect(onOpenLightbox).not.toHaveBeenCalled();
  });

  function pressOn(key: string) {
    root
      .querySelector<HTMLElement>('.fm-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
  }

  function mountPhotos(onSelectionAction: (action: SelectionAction) => void, cursorIndex: number) {
    // The default 300px viewport fits one picture per row, so each picture is a row of its own.
    mount(
      attrs({
        entries: mixed,
        viewMode: 'grid',
        photos: { rowHeight: 180, showOthers: false },
        onSelectionAction,
        cursorIndex,
      }),
    );
  }

  it('Left and Right step one picture on screen, skipping hidden files', () => {
    const onSelectionAction = vi.fn();
    mountPhotos(onSelectionAction, 0);
    pressOn('ArrowRight');
    expect(onSelectionAction).toHaveBeenCalledWith({ type: 'moveCursor', offset: 2 });
    onSelectionAction.mockClear();
    mountPhotos(onSelectionAction, 2);
    pressOn('ArrowLeft');
    expect(onSelectionAction).toHaveBeenCalledWith({ type: 'moveCursor', offset: -2 });
  });

  it('Up and Down move one visual row, landing on the picture in that row', () => {
    const onSelectionAction = vi.fn();
    mountPhotos(onSelectionAction, 0);
    pressOn('ArrowDown');
    expect(onSelectionAction).toHaveBeenCalledWith({ type: 'positionCursor', entryId: 'b' });
    onSelectionAction.mockClear();
    mountPhotos(onSelectionAction, 2);
    pressOn('ArrowUp');
    expect(onSelectionAction).toHaveBeenCalledWith({ type: 'positionCursor', entryId: 'a' });
  });

  it('Page Down jumps a screen of rows, clamped to the last row, and Home/End go to the ends', () => {
    const onSelectionAction = vi.fn();
    mountPhotos(onSelectionAction, 0);
    pressOn('PageDown');
    expect(onSelectionAction).toHaveBeenCalledWith({ type: 'positionCursor', entryId: 'b' });
    onSelectionAction.mockClear();
    mountPhotos(onSelectionAction, 0);
    pressOn('End');
    expect(onSelectionAction).toHaveBeenCalledWith({ type: 'moveCursor', offset: 2 });
  });
});

describe('Pane viewer tabs', () => {
  it('keeps new-tab and favourites actions available beside viewer tabs', () => {
    const onNewTab = vi.fn();
    mount(attrs({ viewerContent: m('.viewer-content'), onNewTab }));

    const newTab = root.querySelector<HTMLButtonElement>('.fm-pane-tab-new');
    expect(newTab).not.toBeNull();
    expect(root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')).not.toBeNull();

    newTab?.click();
    expect(onNewTab).toHaveBeenCalledOnce();
  });
});

describe('Pane grid sort menu', () => {
  it('offers name/date/size/extension ascending and descending, dispatching onSortChange', () => {
    const onSortChange = vi.fn();
    mount(attrs({ viewMode: 'grid', onSortChange }));

    expect(root.querySelector('.fm-grid-sort-menu')).toBeNull();
    root.querySelector<HTMLButtonElement>('.fm-pane-grid-sort')?.click();
    m.redraw.sync();

    const items = Array.from(
      root.querySelectorAll('.fm-grid-sort-menu [role="menuitemradio"]'),
    ).map((item) => item.textContent);
    expect(items).toEqual([
      'Name (A–Z)',
      'Name (Z–A)',
      'Date modified (A–Z)',
      'Date modified (Z–A)',
      'Size (A–Z)',
      'Size (Z–A)',
      'Extension (A–Z)',
      'Extension (Z–A)',
    ]);

    root
      .querySelectorAll<HTMLButtonElement>('.fm-grid-sort-menu .fm-view-mode-menu-item')[2]
      // "Date modified (A–Z)"
      ?.click();
    m.redraw.sync();

    expect(onSortChange).toHaveBeenCalledWith([
      { columnId: 'core.modified', direction: 'ascending' },
    ]);
    expect(root.querySelector('.fm-grid-sort-menu')).toBeNull();
  });

  it('marks the active sort column/direction as checked', () => {
    mount(attrs({ viewMode: 'grid', sort: [{ columnId: 'core.size', direction: 'descending' }] }));

    root.querySelector<HTMLButtonElement>('.fm-pane-grid-sort')?.click();
    m.redraw.sync();

    const items = root.querySelectorAll('.fm-grid-sort-menu .fm-view-mode-menu-item');
    expect(items[5]?.textContent).toBe('Size (Z–A)');
    expect(items[5]?.getAttribute('aria-checked')).toBe('true');
    expect(items[4]?.getAttribute('aria-checked')).toBe('false');
  });

  it('closes on backdrop click without changing sort', () => {
    const onSortChange = vi.fn();
    mount(attrs({ viewMode: 'grid', onSortChange }));

    root.querySelector<HTMLButtonElement>('.fm-pane-grid-sort')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-grid-sort-menu')).not.toBeNull();

    root.querySelector<HTMLElement>('.fm-view-mode-menu-backdrop')?.click();
    m.redraw.sync();

    expect(root.querySelector('.fm-grid-sort-menu')).toBeNull();
    expect(onSortChange).not.toHaveBeenCalled();
  });
});

describe('Pane photo mode toggle', () => {
  it('toggles aria-pressed and forwards photoMode to DirectoryGrid', () => {
    mount(attrs({ viewMode: 'grid' }));

    const button = root.querySelector<HTMLButtonElement>('.fm-pane-photo-mode');
    expect(button?.getAttribute('aria-pressed')).toBe('false');

    button?.click();
    m.redraw.sync();

    expect(root.querySelector('.fm-pane-photo-mode')?.getAttribute('aria-pressed')).toBe('true');
  });
});

describe('Pane photo mode keyboard order (task 0313)', () => {
  // Pane order: a (Aug 3), b (Aug 5), c (Aug 3). Photo mode shows b first, then a, c.
  const dated: readonly EntrySummary[] = ['a', 'b', 'c'].map((name, index) => ({
    ...(entries[0] as EntrySummary),
    id: name as EntryId,
    name: `${name}.png`,
    extension: 'png',
    location: { providerId: 'file', uri: `file:///home/erik/${name}.png` },
    modifiedAt: index === 1 ? '2026-08-05T09:00:00.000Z' : '2026-08-03T09:00:00.000Z',
  }));

  function keys(cursorIndex: number, ...pressed: string[]) {
    const onSelectionAction = vi.fn();
    mount(attrs({ viewMode: 'grid', entries: dated, cursorIndex, onSelectionAction }));
    root.querySelector<HTMLButtonElement>('.fm-pane-photo-mode')?.click();
    m.redraw.sync();
    const pane = root.querySelector<HTMLElement>('.fm-pane');
    for (const key of pressed) {
      pane?.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
    }
    return onSelectionAction.mock.calls.map(([action]) => action);
  }

  it('moves to the next tile on screen, not the next entry in pane order', () => {
    // From b (index 1) the next tile is a (index 0); from a it is c (index 2).
    expect(keys(1, 'ArrowDown')).toEqual([{ type: 'moveCursor', offset: -1 }]);
    expect(keys(0, 'ArrowDown')).toEqual([{ type: 'moveCursor', offset: 2 }]);
  });

  it('Home and End go to the first and last tile on screen', () => {
    expect(keys(0, 'Home', 'End')).toEqual([
      { type: 'moveCursor', offset: 1 },
      { type: 'moveCursor', offset: 2 },
    ]);
  });
});

describe('Pane grid view type-to-select and quick filter', () => {
  // task 0134: type-to-select and the quick filter are handled entirely at the pane level
  // (`onkeydown` on `.fm-pane`, and `attrs.filter` in the breadcrumb row) with no branch on
  // `tableConfig.viewMode` - so they already work unchanged once a pane is showing its grid view.
  it('type-to-select dispatches the same cursor action in grid view as in table view', () => {
    const onSelectionAction = vi.fn();
    mount(attrs({ viewMode: 'grid', cursorIndex: 0, onSelectionAction }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 't', bubbles: true }));

    expect(onSelectionAction).toHaveBeenCalledWith({ type: 'setCursor', entryId: 'one' });
  });

  it('renders the quick filter input in grid view exactly as in table view', () => {
    mount(attrs({ viewMode: 'grid', filterOpen: true, filterQuery: 'txt' }));

    expect(root.querySelector('.fm-quick-filter')).not.toBeNull();
  });
});

function mount(paneAttrs: PaneAttrs): void {
  m.mount(root, { view: () => m(Pane, paneAttrs) });
}

/** Mounts with `rerender(nextAttrs)` support, keeping the same `Pane` instance across updates. */
function mountUpdating(initial: PaneAttrs): (next: PaneAttrs) => void {
  let current = initial;
  m.mount(root, { view: () => m(Pane, current) });
  return (next) => {
    current = next;
    m.redraw.sync();
  };
}

beforeEach(() => {
  root = document.createElement('div');
  document.body.appendChild(root);
  localStorage.removeItem(SELECTION_MASK_STORAGE_KEY);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
  document.getElementById('toast-container')?.remove();
});

describe('breadcrumbSegments', () => {
  it('represents a POSIX root as one clickable segment', () => {
    expect(breadcrumbSegments('/')).toEqual([{ label: '/', path: '/' }]);
  });

  it('builds cumulative paths for POSIX segments', () => {
    expect(breadcrumbSegments('/home/erik/My Files')).toEqual([
      { label: '/', path: '/' },
      { label: 'home', path: '/home' },
      { label: 'erik', path: '/home/erik' },
      { label: 'My Files', path: '/home/erik/My Files' },
    ]);
  });

  it('preserves the UNC server and share root', () => {
    expect(breadcrumbSegments('\\\\server\\share\\Projects')).toEqual([
      { label: '\\\\server\\share', path: '\\\\server\\share' },
      { label: 'Projects', path: '\\\\server\\share\\Projects' },
    ]);
  });

  it('uses home and drive roots as breadcrumb targets', () => {
    expect(breadcrumbSegments('~/My Files')).toEqual([
      { label: '~', path: '~' },
      { label: 'My Files', path: '~/My Files' },
    ]);
    expect(breadcrumbSegments('C:\\Users\\Erik')).toEqual([
      { label: 'C:', path: 'C:\\' },
      { label: 'Users', path: 'C:\\Users' },
      { label: 'Erik', path: 'C:\\Users\\Erik' },
    ]);
  });

  it('roots a Windows drive path from a file URI at the drive, not at /', () => {
    expect(breadcrumbSegments('/C:/dev')).toEqual([
      { label: 'C:', path: '/C:/' },
      { label: 'dev', path: '/C:/dev' },
    ]);
    expect(breadcrumbSegments('/D:/')).toEqual([{ label: 'D:', path: '/D:/' }]);
  });
});

describe('searchResultTitle', () => {
  it('labels the actual result set without an invented filesystem breadcrumb', () => {
    expect(
      searchResultTitle({
        kind: 'filename',
        term: '*.svg',
        executionMode: 'liveRecursive',
      }),
    ).toBe('Search results · *.svg');
  });

  it('does not show the opaque search id when the query is unknown', () => {
    expect(searchResultTitle(undefined)).toBe('Search results');
  });
});

describe('Pane search breadcrumb rendering', () => {
  it('uses the selected Size column and format for a grouped search file with known bytes', () => {
    const first = entries[0];
    if (first === undefined) throw new Error('missing entry fixture');
    const paneAttrs = attrs({
      path: 'search://local/synthetic-size',
      entries: [
        {
          ...first,
          name: 'page_000.png',
          location: { providerId: 'local', uri: 'file:///library/page_000.png' },
          size: 1_029,
        },
      ],
    });
    mount({
      ...paneAttrs,
      tableConfig: {
        ...paneAttrs.tableConfig,
        visibleColumnIds: new Set(['core.size']),
        columnWidths: [{ columnId: 'core.name', width: 310 }],
      },
    });
    expect(
      [...root.querySelectorAll('.fm-directory-header button')].map((column) =>
        column.textContent?.trim(),
      ),
    ).toEqual(['Name', 'Size']);
    expect(root.querySelector('.fm-grouped-entry .fm-directory-size')?.textContent).toBe('1 K');
    expect(
      root.querySelector<HTMLElement>('.fm-grouped-entry')?.style.gridTemplateColumns,
    ).toContain('310px');
  });

  it('omits indexing coverage above virtual results while keeping the normal table header', () => {
    const syntheticResults = entries.map((entry) => ({
      ...entry,
      location: { providerId: 'local', uri: `file:///library/A/${entry.name}` },
    }));
    const searchAttrs = attrs({
      path: 'search://local/synthetic',
      entries: syntheticResults,
      searchPresentation: {
        kind: 'semantic',
        term: 'synthetic',
        executionMode: 'semantic',
        semanticCoverage: {
          eligible: 0,
          indexed: 0,
          excluded: 0,
          failed: 0,
          pending: 0,
          skipped: 0,
          stale: 0,
          unavailable: 0,
          partial: false,
        },
        semanticResults: [],
      },
    });
    const tableConfig = {
      ...searchAttrs.tableConfig,
      visibleColumnIds: new Set(['core.modified']),
      columnWidths: [{ columnId: 'core.name', width: 310 }],
    };
    mount({ ...searchAttrs, tableConfig });
    const searchTable = root.querySelector('.fm-directory-table');
    expect(root.querySelector('.fm-semantic-evidence')).toBeNull();
    expect(searchTable?.previousElementSibling?.classList.contains('fm-breadcrumb-row')).toBe(true);
    expect(
      [...root.querySelectorAll('.fm-directory-header button')].map((column) =>
        column.textContent?.trim(),
      ),
    ).toEqual(['Name', 'Modified']);
    expect(
      root.querySelector<HTMLElement>('.fm-grouped-entry')?.style.gridTemplateColumns,
    ).toContain('310px');

    mount({ ...attrs({ entries: syntheticResults }), tableConfig });
    const normalTable = root.querySelector('.fm-directory-table');
    expect(normalTable?.previousElementSibling?.classList.contains('fm-breadcrumb-row')).toBe(true);
    expect(
      [...root.querySelectorAll('.fm-directory-header button')].map((column) =>
        column.textContent?.trim(),
      ),
    ).toEqual(['Name', 'Modified']);
    expect(searchTable?.className).toBe(normalTable?.className);
  });

  it('retains the no-matches message for an empty concept result without indexing coverage', () => {
    mount(
      attrs({
        path: 'search://local/empty-concept',
        entries: [],
        searchPresentation: {
          kind: 'semantic',
          term: 'Mental stress',
          label: 'Mental stress (UNESCO)',
          conceptSearch: true,
          executionMode: 'semantic',
          semanticCoverage: {
            eligible: 0,
            indexed: 0,
            excluded: 0,
            failed: 0,
            pending: 0,
            skipped: 0,
            stale: 0,
            unavailable: 0,
            partial: false,
          },
          semanticResults: [],
        },
      }),
    );
    expect(root.querySelector('.fm-semantic-evidence')?.textContent).toContain('No matches');
    expect(root.querySelector('.fm-semantic-evidence')?.textContent).not.toContain('eligible');
    expect(root.querySelector('.fm-directory-header')).not.toBeNull();
  });

  it('skips collapsed search folders with arrow keys and expands them with Right', () => {
    const onSelectionAction = vi.fn();
    const resultEntries = ['A/first.png', 'B/second.png', 'B/third.png', 'C/fourth.png'].map(
      (path, index): EntrySummary => ({
        id: `hit-${index}`,
        location: { providerId: 'local', uri: `file:///library/${path}` },
        name: path.split('/').at(-1) ?? path,
        kind: 'file',
        hidden: false,
        readOnly: false,
        metadataRevision: 0,
      }),
    );
    mount(
      attrs({
        path: 'search://local/synthetic',
        entries: resultEntries,
        cursorIndex: 0,
        onSelectionAction,
      }),
    );
    const group = root.querySelector<HTMLButtonElement>(
      '.fm-directory-group-toggle[title="/library/B"]',
    );
    group?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true }));
    m.redraw.sync();
    expect(group?.getAttribute('aria-expanded')).toBe('false');
    expect(root.querySelectorAll('.fm-grouped-entry')).toHaveLength(2);
    root
      .querySelector('.fm-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    expect(onSelectionAction).toHaveBeenLastCalledWith({
      type: 'positionCursor',
      entryId: 'hit-3',
    });
    group?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    m.redraw.sync();
    expect(root.querySelectorAll('.fm-grouped-entry')).toHaveLength(4);
    root
      .querySelector('.fm-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    expect(onSelectionAction).toHaveBeenLastCalledWith({ type: 'moveCursor', offset: 1 });
    root
      .querySelector<HTMLButtonElement>('.fm-directory-group-toggle[title="/library/A"]')
      ?.click();
    m.redraw.sync();
    expect(onSelectionAction).toHaveBeenLastCalledWith({
      type: 'positionCursor',
      entryId: 'hit-1',
    });
  });

  it('renders a non-navigable result title and the query-selected folder scope', () => {
    mount(
      attrs({
        path: 'search://local/abc-123',
        searchPresentation: {
          kind: 'filename',
          term: '*.svg',
          executionMode: 'liveRecursive',
          scope: {
            kind: 'folder',
            location: { providerId: 'local', uri: 'file:///Documents/Work' },
          },
        },
        tabs: [{ id: 'tab-1' as TabId, title: 'search: *.svg', path: 'search://local/abc-123' }],
      }),
    );

    const segments = [...root.querySelectorAll<HTMLElement>('.fm-breadcrumb-segment')];
    expect(segments.map((segment) => segment.tagName)).toEqual(['SPAN']);
    expect(segments.map((segment) => segment.textContent)).toEqual(['Search results · *.svg']);
    expect(root.querySelector('.fm-search-result-scope')?.textContent).toBe(
      'Folder: /Documents/Work',
    );
    expect(root.querySelector('.fm-breadcrumb')?.tagName).toBe('DIV');
    expect(root.querySelector('.fm-breadcrumb')?.getAttribute('role')).toBe('group');
    expect(root.querySelector('.fm-breadcrumb')?.textContent).not.toContain('local');

    segments[0]?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('.fm-path-input')).toBeNull();
  });

  it('shows all enrolled folders from the actual semantic scope and keeps refresh actionable', () => {
    const onRefreshSearch = vi.fn();
    mount(
      attrs({
        path: 'search://local/abc-123',
        searchPresentation: {
          kind: 'filename',
          term: '*.svg',
          executionMode: 'indexed',
          scope: { kind: 'allEnrolled' },
        },
        onRefreshSearch,
      }),
    );

    expect(root.querySelector('.fm-search-result-scope')?.textContent).toBe('All enrolled folders');
    expect(
      root
        .querySelector<HTMLButtonElement>('[aria-label="Refresh search"] svg')
        ?.getAttribute('width'),
    ).toBe('14');
    root.querySelector<HTMLButtonElement>('[aria-label="Refresh search"]')?.click();
    expect(onRefreshSearch).toHaveBeenCalledOnce();
  });

  it('shows bounded semantic evidence and opens the source at its excerpt', () => {
    const onOpenEntry = vi.fn();
    const selectedEntry = entries[0];
    if (selectedEntry === undefined) throw new Error('missing entry fixture');
    mount(
      attrs({
        path: 'search://local/semantic-search',
        entries: [selectedEntry],
        selectedEntryIds: new Set([selectedEntry.id]),
        onOpenEntry,
        searchPresentation: {
          kind: 'semantic',
          term: 'multilingual report',
          executionMode: 'semantic',
          semanticCoverage: {
            eligible: 4,
            indexed: 3,
            excluded: 0,
            failed: 0,
            pending: 1,
            skipped: 0,
            stale: 0,
            unavailable: 0,
            partial: true,
          },
          semanticResults: [
            {
              entryId: selectedEntry.id,
              location: selectedEntry.location,
              score: 0.91,
              bestEvidence: {
                recordId: 'record-1',
                sourceId: 'source-1',
                score: 0.91,
                chunkKind: 'paragraph',
                excerpt: 'Beste bewijs voor het rapport.',
                provenanceJson:
                  '{"kind":"exact","value":{"kind":"textLines","startLine":4,"endLine":6}}',
                indexedContentHash: 'sha256:fixture',
                generation: 2,
                available: true,
                stale: false,
                generated: false,
                sourcePosition: 0,
              },
              additionalEvidence: [],
              additionalSourceIds: [],
            },
          ],
        },
      }),
    );

    expect(root.querySelector('.fm-semantic-evidence')?.textContent).not.toContain(
      '3 of 4 eligible documents indexed',
    );
    expect(root.querySelector('.fm-semantic-evidence')?.textContent).toContain(
      'Beste bewijs voor het rapport.',
    );
    root.querySelector<HTMLButtonElement>('.fm-semantic-evidence-actions button')?.click();
    expect(onOpenEntry).toHaveBeenCalledWith(selectedEntry, 'Beste bewijs voor het rapport.');
  });

  it('discloses the PDF page-image cap alongside the matching file result', () => {
    const source = entries[0];
    if (source === undefined) throw new Error('missing entry fixture');
    const entry: EntrySummary = {
      ...source,
      name: 'scan.pdf',
      extension: 'pdf',
      mimeType: 'application/pdf',
    };
    mount(
      attrs({
        entries: [entry],
        selectedEntryIds: new Set([entry.id]),
        searchPresentation: {
          kind: 'semantic',
          term: 'page image',
          executionMode: 'semantic',
          semanticResults: [
            {
              entryId: entry.id,
              location: entry.location,
              score: 0.91,
              pdfImagesEnabled: true,
              pdfImagePageBudget: 4,
              bestEvidence: {
                recordId: 'record-1',
                sourceId: 'source-1',
                score: 0.91,
                chunkKind: 'pdf_image',
                excerpt: 'PDF page evidence',
                provenanceJson: '{}',
                indexedContentHash: 'sha256:fixture',
                generation: 2,
                pdfImageSkippedPages: 2,
                available: true,
                stale: false,
                generated: false,
                sourcePosition: 0,
              },
              additionalEvidence: [],
              additionalSourceIds: [],
            },
          ],
        },
      }),
    );

    expect(root.querySelector('.fm-semantic-pdf-image-evidence')?.textContent).toContain(
      'first 4 pages per PDF',
    );
    const coverage = root.querySelectorAll('.fm-semantic-pdf-image-evidence');
    expect(coverage).toHaveLength(2);
    expect(coverage[1]?.textContent).toContain('2 PDF page image(s) were skipped');
  });

  it.each([
    ['image/png', 'Image', 'Open image', true],
    ['audio/mpeg', 'Audio', 'Open audio', false],
    ['video/mp4', 'Video', 'Open video', true],
  ])(
    'renders %s evidence and opens the file without searching its excerpt',
    (mimeType, label, action, hasThumbnail) => {
      const onOpenEntry = vi.fn();
      const source = entries[0];
      if (source === undefined) throw new Error('missing entry fixture');
      const entry: EntrySummary = {
        ...source,
        mimeType,
        extension: mimeType === 'image/png' ? 'png' : mimeType === 'audio/mpeg' ? 'mp3' : 'mp4',
        modifiedAt: '2026-04-12T09:30:00.000Z',
      };
      const thumbnailLoader = new ThumbnailLoader(new MockFileManagerClient());
      const rowThumbnail = vi.spyOn(thumbnailLoader, 'thumbnailDataUri').mockReturnValue(undefined);
      const viewport = thumbnailLoader.createViewport();
      const thumbnailDataUri = vi
        .spyOn(viewport, 'thumbnailDataUri')
        .mockReturnValue('data:image/jpeg;base64,/9j/4A==');
      const dispose = vi.spyOn(viewport, 'dispose');
      vi.spyOn(thumbnailLoader, 'createViewport').mockReturnValue(viewport);
      mount(
        attrs({
          entries: [entry],
          selectedEntryIds: new Set([entry.id]),
          onOpenEntry,
          thumbnailLoader,
          searchPresentation: {
            kind: 'semantic',
            term: 'landscape',
            executionMode: 'semantic',
            semanticResults: [
              {
                entryId: entry.id,
                location: entry.location,
                score: 0.91,
                bestEvidence: {
                  recordId: 'media-record',
                  sourceId: 'media-source',
                  score: 0.91,
                  chunkKind: 'chunk',
                  excerpt: '<|image|>',
                  provenanceJson: '{}',
                  indexedContentHash: 'sha256:media',
                  generation: 1,
                  available: true,
                  stale: false,
                  generated: false,
                  sourcePosition: 0,
                },
                additionalEvidence: [],
                additionalSourceIds: [],
              },
            ],
          },
        }),
      );
      expect(root.querySelector('.fm-semantic-media')?.textContent).toContain(label);
      expect(root.querySelector('.fm-semantic-media')?.textContent).toContain('Modified');
      expect(root.querySelector('.fm-semantic-evidence-item')?.textContent).not.toContain(
        '<|image|>',
      );
      expect(root.querySelector('.fm-semantic-evidence-item')?.textContent).toContain(
        'Open the source',
      );
      expect(root.querySelector('.fm-semantic-media-thumbnail') !== null).toBe(hasThumbnail);
      expect(thumbnailDataUri).toHaveBeenCalledTimes(hasThumbnail ? 1 : 0);
      expect(rowThumbnail).toHaveBeenCalledTimes(mimeType === 'video/mp4' ? 0 : 1);
      const open = [
        ...root.querySelectorAll<HTMLButtonElement>('.fm-semantic-evidence-actions button'),
      ].find((button) => button.textContent === action);
      open?.click();
      expect(onOpenEntry).toHaveBeenCalledWith(entry, undefined);
      m.mount(root, null);
      expect(dispose).toHaveBeenCalledTimes(hasThumbnail ? 1 : 0);
    },
  );

  it('does not fetch a thumbnail for stale media or open an unavailable source', () => {
    const source = entries[0];
    if (source === undefined) throw new Error('missing entry fixture');
    const entry: EntrySummary = { ...source, mimeType: 'image/png', extension: 'png' };
    const onOpenEntry = vi.fn();
    const thumbnailLoader = new ThumbnailLoader(new MockFileManagerClient());
    const rowThumbnail = vi.spyOn(thumbnailLoader, 'thumbnailDataUri');
    const createViewport = vi.spyOn(thumbnailLoader, 'createViewport');
    mount(
      attrs({
        entries: [entry],
        selectedEntryIds: new Set([entry.id]),
        onOpenEntry,
        thumbnailLoader,
        searchPresentation: {
          kind: 'semantic',
          term: 'landscape',
          executionMode: 'semantic',
          semanticResults: [
            {
              entryId: entry.id,
              location: entry.location,
              score: 0.7,
              bestEvidence: {
                recordId: 'old-media',
                sourceId: 'old-source',
                score: 0.7,
                chunkKind: 'chunk',
                excerpt: 'Landscape',
                provenanceJson: '{}',
                indexedContentHash: 'sha256:old',
                generation: 1,
                available: false,
                stale: true,
                generated: false,
                sourcePosition: 0,
              },
              additionalEvidence: [],
              additionalSourceIds: [],
            },
          ],
        },
      }),
    );
    expect(createViewport).not.toHaveBeenCalled();
    expect(rowThumbnail).not.toHaveBeenCalled();
    expect(root.querySelector('.fm-semantic-evidence')?.textContent).toContain(
      'Source is unavailable',
    );
    expect(root.querySelector('.fm-semantic-evidence')?.textContent).toContain(
      'Indexed content has changed',
    );
    const open = [
      ...root.querySelectorAll<HTMLButtonElement>('.fm-semantic-evidence-actions button'),
    ].find((button) => button.textContent === 'Open image');
    expect(open?.disabled).toBe(true);
    open?.click();
    expect(onOpenEntry).not.toHaveBeenCalled();
  });

  it.each([
    [
      'embedded image',
      '{"kind":"exact","value":{"kind":"pdfImage","page_number":3,"image_index":1}}',
      'Embedded PDF image · Page 3 · Image 1',
    ],
    [
      'rendered page',
      '{"kind":"exact","value":{"kind":"pdfPageRender","page_number":3}}',
      'Rendered PDF page · Page 3',
    ],
  ])(
    'opens PDF %s evidence at its cited page without searching its English excerpt',
    (_, provenance, label) => {
      const source = entries[0];
      if (source === undefined) throw new Error('missing entry fixture');
      const entry: EntrySummary = {
        ...source,
        name: 'scan.pdf',
        extension: 'pdf',
        mimeType: 'application/pdf',
      };
      const onOpenEntry = vi.fn();
      const thumbnailLoader = new ThumbnailLoader(new MockFileManagerClient());
      const thumbnail = vi.spyOn(thumbnailLoader, 'createViewport');
      mount(
        attrs({
          entries: [entry],
          selectedEntryIds: new Set([entry.id]),
          onOpenEntry,
          thumbnailLoader,
          searchPresentation: {
            kind: 'semantic',
            term: 'illustration',
            executionMode: 'semantic',
            semanticResults: [
              {
                entryId: entry.id,
                location: entry.location,
                score: 0.9,
                bestEvidence: {
                  recordId: 'pdf-image',
                  sourceId: 'pdf-source',
                  score: 0.9,
                  chunkKind: 'pdf_image',
                  excerpt: 'PDF page 3, image 1',
                  provenanceJson: provenance,
                  indexedContentHash: 'sha256:fixture',
                  generation: 1,
                  available: true,
                  stale: false,
                  generated: false,
                  sourcePosition: 3,
                },
                additionalEvidence: [],
                additionalSourceIds: [],
              },
            ],
          },
        }),
      );
      expect(root.querySelector('.fm-semantic-pdf-image-evidence')?.textContent).toBe(label);
      expect(thumbnail).not.toHaveBeenCalled();
      const open = root.querySelector<HTMLButtonElement>('.fm-semantic-evidence-actions button');
      open?.click();
      expect(onOpenEntry).toHaveBeenCalledWith(entry, undefined, 3);
    },
  );

  it('suppresses stale media thumbnails in grid view while keeping available media visible', () => {
    const source = entries[0];
    if (source === undefined) throw new Error('missing entry fixture');
    const image: EntrySummary = { ...source, mimeType: 'image/png', extension: 'png' };
    const current: EntrySummary = {
      ...source,
      id: 'current-image' as EntryId,
      location: { providerId: 'file', uri: 'file:///home/erik/current.png' },
      name: 'current.png',
      mimeType: 'image/png',
      extension: 'png',
    };
    const evidence = (entry: EntrySummary, stale: boolean) => ({
      entryId: entry.id,
      location: entry.location,
      score: 0.8,
      bestEvidence: {
        recordId: entry.id,
        sourceId: entry.id,
        score: 0.8,
        chunkKind: 'chunk',
        excerpt: 'landscape',
        provenanceJson: '{}',
        indexedContentHash: 'hash',
        generation: 1,
        available: true,
        stale,
        generated: false,
        sourcePosition: 0,
      },
      additionalEvidence: [],
      additionalSourceIds: [],
    });
    const thumbnailLoader = new ThumbnailLoader(new MockFileManagerClient());
    const viewport = thumbnailLoader.createViewport();
    const thumbnailDataUri = vi.spyOn(viewport, 'thumbnailDataUri').mockReturnValue(undefined);
    vi.spyOn(thumbnailLoader, 'createViewport').mockReturnValue(viewport);
    mount(
      attrs({
        entries: [image, current],
        viewMode: 'grid',
        thumbnailLoader,
        searchPresentation: {
          kind: 'semantic',
          term: 'landscape',
          executionMode: 'semantic',
          semanticResults: [evidence(image, true), evidence(current, false)],
        },
      }),
    );
    expect(thumbnailDataUri).not.toHaveBeenCalledWith(image, expect.anything());
    expect(thumbnailDataUri).toHaveBeenCalledWith(current, expect.anything());
  });

  it('offers Search Knowledge from the semantic result set when the shell supports it (task 0206)', () => {
    const onSearchKnowledge = vi.fn();
    const selectedEntry = entries[0];
    if (selectedEntry === undefined) throw new Error('missing entry fixture');
    const presentation = {
      kind: 'semantic' as const,
      term: 'multilingual report',
      executionMode: 'semantic' as const,
      semanticResults: [
        {
          entryId: selectedEntry.id,
          location: selectedEntry.location,
          score: 0.91,
          bestEvidence: {
            recordId: 'record-1',
            sourceId: 'source-1',
            score: 0.91,
            chunkKind: 'paragraph',
            excerpt: 'Beste bewijs voor het rapport.',
            provenanceJson:
              '{"kind":"exact","value":{"kind":"textLines","startLine":4,"endLine":6}}',
            indexedContentHash: 'sha256:fixture',
            generation: 2,
            available: true,
            stale: false,
            generated: false,
            sourcePosition: 0,
          },
          additionalEvidence: [],
          additionalSourceIds: [],
        },
      ],
    };
    mount(
      attrs({
        path: 'search://local/semantic-search',
        entries: [selectedEntry],
        selectedEntryIds: new Set([selectedEntry.id]),
        searchPresentation: presentation,
        onSearchKnowledge,
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-semantic-search-knowledge')?.click();

    expect(onSearchKnowledge).toHaveBeenCalledOnce();
  });

  it('omits Search Knowledge from semantic results when the shell provides no handler', () => {
    const selectedEntry = entries[0];
    if (selectedEntry === undefined) throw new Error('missing entry fixture');
    mount(
      attrs({
        path: 'search://local/semantic-search',
        entries: [selectedEntry],
        selectedEntryIds: new Set([selectedEntry.id]),
        searchPresentation: {
          kind: 'semantic',
          term: 'multilingual report',
          executionMode: 'semantic',
          semanticResults: [
            {
              entryId: selectedEntry.id,
              location: selectedEntry.location,
              score: 0.91,
              bestEvidence: {
                recordId: 'record-1',
                sourceId: 'source-1',
                score: 0.91,
                chunkKind: 'paragraph',
                excerpt: 'Beste bewijs voor het rapport.',
                provenanceJson:
                  '{"kind":"exact","value":{"kind":"textLines","startLine":4,"endLine":6}}',
                indexedContentHash: 'sha256:fixture',
                generation: 2,
                available: true,
                stale: false,
                generated: false,
                sourcePosition: 0,
              },
              additionalEvidence: [],
              additionalSourceIds: [],
            },
          ],
        },
      }),
    );

    expect(root.querySelector('.fm-semantic-search-knowledge')).toBeNull();
  });

  it('shows a saved search name instead of its underlying query', () => {
    mount(
      attrs({
        path: 'search://local/abc-123',
        searchPresentation: {
          kind: 'filename',
          term: '*.md, *.pdf',
          label: 'Readable documents',
          executionMode: 'liveRecursive',
        },
      }),
    );

    const segments = [...root.querySelectorAll<HTMLElement>('.fm-breadcrumb-segment')];
    expect(segments.at(-1)?.textContent).toBe('Search results · Readable documents');
  });
});

describe('Pane SFTP breadcrumb rendering', () => {
  it('shows an sftp:// prefix while keeping only remote path segments in the breadcrumb', () => {
    mount(
      attrs({
        path: '/home/erik',
        locationUri: 'sftp://11111111-1111-4111-8111-111111111111/home/erik',
      }),
    );

    expect(root.querySelector('.fm-breadcrumb-scheme')?.textContent).toBe('sftp://');
    expect(
      [...root.querySelectorAll<HTMLElement>('.fm-breadcrumb-segment')].map(
        (segment) => segment.textContent,
      ),
    ).toEqual(['home', 'erik']);
  });

  it('keeps the root segment when the displayed SFTP path is exactly /', () => {
    mount(
      attrs({
        path: '/',
        locationUri: 'sftp://11111111-1111-4111-8111-111111111111/',
      }),
    );

    expect(
      [...root.querySelectorAll<HTMLElement>('.fm-breadcrumb-segment')].map(
        (segment) => segment.textContent,
      ),
    ).toEqual(['/']);
  });
});

describe('Pane connection breadcrumb rendering', () => {
  it.each([
    {
      kind: 'ssh',
      providerId: 'sftp',
      uri: 'sftp://11111111-1111-4111-8111-111111111111/home/erik/Documents',
      path: '/home/erik/Documents',
      rootUri: 'sftp://11111111-1111-4111-8111-111111111111/home/erik',
      breadcrumbUri: 'sftp://11111111-1111-4111-8111-111111111111/',
      configuration: {
        kind: 'ssh',
        host: 'example.test',
        port: 22,
        username: 'erik',
        startPath: '/home/erik',
        authentication: 'password',
        hostKeyPolicy: 'promptOnFirstUse',
      },
    },
    {
      kind: 'oneDrive',
      providerId: 'onedrive',
      uri: 'onedrive://11111111-1111-4111-8111-111111111111/Documents',
      path: '/Documents',
      rootUri: 'onedrive://11111111-1111-4111-8111-111111111111/',
      breadcrumbUri: 'onedrive://11111111-1111-4111-8111-111111111111/',
      configuration: { kind: 'oneDrive', accountHint: null },
    },
    {
      kind: 'webDav',
      providerId: 'webdav',
      uri: 'webdav://11111111-1111-4111-8111-111111111111/team/Documents',
      path: '/team/Documents',
      rootUri: 'webdav://11111111-1111-4111-8111-111111111111/team',
      breadcrumbUri: 'webdav://11111111-1111-4111-8111-111111111111/team',
      configuration: {
        kind: 'webDav',
        baseUrl: 'https://example.test/dav',
        username: 'erik',
        authentication: 'basic',
        pathPrefix: '/team',
      },
    },
    {
      kind: 's3',
      providerId: 's3',
      uri: 's3://11111111-1111-4111-8111-111111111111/archive/Documents',
      path: '/archive/Documents',
      rootUri: 's3://11111111-1111-4111-8111-111111111111/archive',
      breadcrumbUri: 's3://11111111-1111-4111-8111-111111111111/archive',
      configuration: {
        kind: 's3',
        accessKeyId: 'AKIAEXAMPLE',
        bucket: 'documents',
        startPath: '/archive',
      },
    },
  ] as const)(
    'hides the $kind connection id and opens the expected provider root',
    ({ kind, providerId, uri, path, rootUri, breadcrumbUri, configuration }) => {
      const onNavigateLocation = vi.fn();
      const connection: Connection = {
        id: '11111111-1111-4111-8111-111111111111',
        name: `${kind} account`,
        kind,
        configuration,
        hasCredential: true,
        status: 'connected',
        rootLocation: kind === 'oneDrive' ? rootUri : null,
        createdAt: '2026-08-13T00:00:00Z',
        updatedAt: '2026-08-13T00:00:00Z',
      };
      mount(
        attrs({
          path,
          locationUri: uri,
          location: { providerId, uri },
          connections: [connection],
          onNavigateLocation,
        }),
      );

      expect(root.querySelector('.fm-breadcrumb')?.textContent).not.toContain(connection.id);
      const scheme = root.querySelector<HTMLButtonElement>('.fm-breadcrumb-scheme');
      expect(scheme?.textContent).toBe(`${new URL(uri).protocol}//`);
      scheme?.click();
      expect(onNavigateLocation).toHaveBeenCalledExactlyOnceWith({
        providerId,
        uri: breadcrumbUri,
      });
    },
  );
});

describe('Pane breadcrumb editing', () => {
  it('enters edit mode on breadcrumb double-click and cancels with Escape', () => {
    mount(attrs());

    root
      .querySelector<HTMLElement>('.fm-breadcrumb')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector<HTMLInputElement>('.fm-path-input')?.value).toBe('/home/erik');

    root
      .querySelector<HTMLInputElement>('.fm-path-input')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('.fm-path-input')).toBeNull();
    expect(root.querySelectorAll('.fm-breadcrumb-segment')).toHaveLength(3);
  });

  describe('Pane breadcrumb overflow', () => {
    let paneWidth = 140;
    const resizeCallbacks = new Map<Element, () => void>();

    beforeEach(() => {
      paneWidth = 140;
      vi.stubGlobal(
        'ResizeObserver',
        class {
          private readonly notify: () => void;
          private target: Element | undefined;
          constructor(callback: ResizeObserverCallback) {
            this.notify = () => callback([], this);
          }
          observe(target: Element) {
            this.target = target;
            resizeCallbacks.set(target, this.notify);
          }
          unobserve(target: Element) {
            resizeCallbacks.delete(target);
          }
          disconnect() {
            if (this.target !== undefined) resizeCallbacks.delete(this.target);
          }
        },
      );
      vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockImplementation(function (
        this: HTMLElement,
      ) {
        return this.classList.contains('fm-breadcrumb-segments') ? paneWidth : 0;
      });
      vi.spyOn(HTMLElement.prototype, 'scrollWidth', 'get').mockImplementation(function (
        this: HTMLElement,
      ) {
        if (!this.classList.contains('fm-breadcrumb-segments')) return 0;
        return [...this.querySelectorAll('.fm-breadcrumb-segment')].reduce(
          (width, segment) => width + (segment.textContent?.length ?? 0) * 8 + 24,
          0,
        );
      });
    });

    afterEach(() => {
      vi.restoreAllMocks();
      vi.unstubAllGlobals();
      resizeCallbacks.clear();
    });

    function expectEndVisible(): void {
      const trail = root.querySelector<HTMLElement>('.fm-breadcrumb-segments');
      if (trail === null) throw new Error('breadcrumb trail missing');
      expect(trail.scrollLeft).toBe(Math.max(0, trail.scrollWidth - trail.clientWidth));
      expect(trail.scrollWidth - trail.scrollLeft).toBeLessThanOrEqual(trail.clientWidth);
    }

    it('anchors the current segment after path changes and pane resizes, exposing clipped ancestors', () => {
      const onNavigate = vi.fn();
      const initial = attrs({ path: '/home/erik/Documents/Projects', onNavigate });
      const rerender = mountUpdating(initial);
      m.redraw.sync();
      const overflow = root.querySelector<HTMLButtonElement>('.fm-breadcrumb-overflow');
      expect(overflow?.hidden).toBe(false);
      expectEndVisible();

      overflow?.click();
      m.redraw.sync();
      expect(root.querySelector<HTMLElement>('.fm-breadcrumb-segments')?.scrollLeft).toBe(0);
      expect(overflow?.hidden).toBe(true);
      root.querySelector<HTMLButtonElement>('.fm-breadcrumb-segment')?.click();
      expect(onNavigate).toHaveBeenCalledWith('/');

      rerender({ ...initial, path: '/home/erik/Documents/Projects/Final' });
      m.redraw.sync();
      expectEndVisible();
      expect(overflow?.hidden).toBe(false);

      paneWidth = 500;
      const trail = root.querySelector('.fm-breadcrumb-segments');
      if (trail === null) throw new Error('breadcrumb trail missing');
      expect(resizeCallbacks.has(trail)).toBe(true);
      resizeCallbacks.get(trail)?.();
      m.redraw.sync();
      expectEndVisible();
      expect(overflow?.hidden).toBe(true);

      paneWidth = 110;
      resizeCallbacks.get(trail)?.();
      m.redraw.sync();
      expectEndVisible();
      expect(overflow?.hidden).toBe(false);

      rerender({ ...initial, path: '/' });
      m.redraw.sync();
      expectEndVisible();
      expect(overflow?.hidden).toBe(true);
    });

    it.each([
      { path: '/', locationUri: undefined, last: '/' },
      { path: 'C:\\Users\\Erik\\Projects', locationUri: undefined, last: 'Projects' },
      { path: '\\\\server\\share\\Users\\Erik', locationUri: undefined, last: 'Erik' },
      {
        path: '/home/erik/Projects',
        locationUri: 'sftp://11111111-1111-4111-8111-111111111111/home/erik/Projects',
        last: 'Projects',
      },
      {
        path: 'search://local/abc-123',
        locationUri: 'search://local/abc-123',
        last: 'Search results · long-query-for-a-narrow-pane',
      },
    ])('preserves the final $last segment of $path', ({ path, locationUri, last }) => {
      mount(
        attrs({
          path,
          ...(locationUri === undefined ? {} : { locationUri }),
          ...(path.startsWith('search://')
            ? {
                searchPresentation: {
                  kind: 'filename',
                  term: 'long-query-for-a-narrow-pane',
                  executionMode: 'liveRecursive',
                },
              }
            : {}),
        }),
      );
      m.redraw.sync();
      expect([...root.querySelectorAll('.fm-breadcrumb-segment')].at(-1)?.textContent).toBe(last);
      expectEndVisible();
      expect(root.querySelector<HTMLButtonElement>('.fm-breadcrumb-overflow')?.hidden).toBe(
        path === '/',
      );
    });
  });

  it('enters edit mode with Ctrl+L and submits paths containing spaces', async () => {
    const onNavigate = vi.fn();
    mount(attrs({ onNavigate }));

    root
      .querySelector<HTMLElement>('.fm-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'l', ctrlKey: true, bubbles: true }));
    m.redraw.sync();
    const input = root.querySelector<HTMLInputElement>('.fm-path-input');
    expect(input).not.toBeNull();
    if (input === null) return;
    input.value = '~/My Files';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    await vi.waitFor(() => expect(onNavigate).toHaveBeenCalledWith('~/My Files'));
    await vi.waitFor(() => expect(root.querySelector('.fm-path-input')).toBeNull());
  });

  it('opens the path editor when the location-edit request changes, not on first render', () => {
    const base = attrs();
    const rerender = mountUpdating({ ...base, locationEditRequest: 2 });
    m.redraw.sync();
    expect(root.querySelector('.fm-path-input')).toBeNull();

    rerender({ ...base, locationEditRequest: 3 });
    expect(root.querySelector<HTMLInputElement>('.fm-path-input')?.value).toBe('/home/erik');
  });

  it.each([
    ['`~/.copilot/session-state/files/plan.json`', '~/.copilot/session-state/files/plan.json'],
    ['"/Users/erik/My Files"', '/Users/erik/My Files'],
    ["  '/tmp/report.md'  ", '/tmp/report.md'],
    ['\\~/Documents', '~/Documents'],
  ])('strips quoting from pasted path %j before navigating', async (typed, expected) => {
    const onNavigate = vi.fn();
    mount(attrs({ onNavigate }));

    root
      .querySelector<HTMLElement>('.fm-breadcrumb')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const input = root.querySelector<HTMLInputElement>('.fm-path-input');
    if (input === null) throw new Error('path input missing');
    input.value = typed;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    await vi.waitFor(() => expect(onNavigate).toHaveBeenCalledWith(expected));
  });

  it('cancels an edited path when focus leaves the input without navigating', () => {
    const onNavigate = vi.fn();
    mount(attrs({ onNavigate }));

    root
      .querySelector<HTMLElement>('.fm-breadcrumb')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const input = root.querySelector<HTMLInputElement>('.fm-path-input');
    if (input === null) return;
    input.value = '/draft/path';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.blur();
    m.redraw.sync();

    expect(onNavigate).not.toHaveBeenCalled();
    expect(root.querySelector('.fm-path-input')).toBeNull();
    expect(root.querySelector('.fm-breadcrumb')?.textContent).toContain('home');
  });

  it('navigates to a clicked breadcrumb target', async () => {
    const onNavigate = vi.fn();
    mount(attrs({ onNavigate }));

    root.querySelectorAll<HTMLButtonElement>('.fm-breadcrumb-segment')[1]?.click();

    await vi.waitFor(() => expect(onNavigate).toHaveBeenCalledWith('/home'));
  });

  it('shows rejected paths in a localized toast without replacing the current directory', async () => {
    mount(attrs({ onNavigate: () => Promise.reject(new Error('Path does not exist')) }));

    root
      .querySelector<HTMLElement>('.fm-breadcrumb-segments')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    m.redraw.sync();
    const input = root.querySelector<HTMLInputElement>('.fm-path-input');
    if (input === null) return;
    input.value = '/missing path';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    await vi.waitFor(() =>
      expect(document.querySelector('.toast')?.textContent).toBe('Unable to open path'),
    );
    expect(root.querySelector('.fm-path-input')).toBeNull();
    expect(root.querySelector('.fm-path-error')).toBeNull();
    expect(root.querySelector('.fm-entry-name [title="one.txt"]')).not.toBeNull();
  });

  it('places a mithril-materialized Tabler star IconButton beside the new-tab button', () => {
    mount(attrs());

    expect(root.querySelector('.fm-breadcrumb-edit-target')).toBeNull();
    expect(root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.ariaLabel).toBe(
      'Favourites',
    );
    expect(root.querySelector('.fm-pane-tab-favourites')?.classList.contains('btn-icon')).toBe(
      true,
    );
    // New tab -> view-mode toggle (task 0134) -> Favourites, in that order.
    expect(
      root
        .querySelector('.fm-pane-tab-new')
        ?.closest('.fm-tooltip')
        ?.nextElementSibling?.querySelector('.fm-pane-view-mode'),
    ).not.toBeNull();
    expect(
      root
        .querySelector('.fm-pane-view-mode')
        ?.closest('.fm-view-mode-menu-wrapper')
        ?.nextElementSibling?.querySelector('.fm-pane-tab-favourites'),
    ).not.toBeNull();
    expect(root.querySelector('.fm-icon-favourite-star-filled')).not.toBeNull();
  });

  it('uses an outline star when the current folder can be added', () => {
    mount(
      attrs({
        location: { providerId: 'local', uri: 'file:///home/erik/Projects' },
        onAddFavourite: vi.fn(),
      }),
    );

    expect(root.querySelector('.fm-icon-favourite-star-filled')).toBeNull();
    expect(root.querySelector('.fm-icon-favourite-star path')?.getAttribute('d')).toBe(
      'M12 17.75l-6.172 3.245l1.179 -6.873l-5 -4.867l6.9 -1l3.086 -6.253l3.086 6.253l6.9 1l-5 4.867l1.179 6.873l-6.158 -3.245',
    );
    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-favourites-add')).not.toBeNull();
  });

  it('uses a simple star when the current folder is already a favourite', () => {
    const location = { providerId: 'local' as const, uri: 'file:///home/erik/Projects' };
    mount(
      attrs({
        location,
        favouriteLocations: [{ label: 'Projects', location }],
        onAddFavourite: vi.fn(),
      }),
    );

    expect(root.querySelector('.fm-icon-favourite-star-filled')).not.toBeNull();
    expect(root.querySelector('.fm-icon-favourite-star')).toBeNull();
  });

  it('does not offer to add a transient smart-folder result as a favourite', () => {
    const location = {
      providerId: 'search' as const,
      uri: 'search://local/11111111-1111-4111-8111-111111111111',
    };
    mount(
      attrs({
        location,
        currentLocationIsSavedSearch: true,
        onAddFavourite: vi.fn(),
      }),
    );

    expect(root.querySelector('.fm-icon-favourite-star-filled')).not.toBeNull();
    expect(root.querySelector('.fm-icon-favourite-star')).toBeNull();
    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-favourites-add')).toBeNull();
  });

  it('does not offer to add a discovered cloud location', () => {
    const location = { providerId: 'local' as const, uri: 'file:///home/erik/OneDrive' };
    const onAddFavourite = vi.fn();
    mount(
      attrs({
        location,
        onAddFavourite,
        systemLocations: [{ name: 'OneDrive', kind: 'cloud', location }],
      }),
    );

    expect(root.querySelector('.fm-icon-favourite-star-filled')).not.toBeNull();
    expect(root.querySelector('.fm-icon-favourite-star')).toBeNull();
    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-favourites-add')).toBeNull();
    expect(onAddFavourite).not.toHaveBeenCalled();
  });

  it('does not offer to add a OneDrive connection root already listed under Cloud', () => {
    const connectionId = '11111111-1111-4111-8111-111111111111';
    const location = {
      providerId: 'onedrive' as const,
      uri: `onedrive://${connectionId}/`,
    };
    mount(
      attrs({
        location,
        onAddFavourite: vi.fn(),
        connections: [
          sampleConnection({
            id: connectionId,
            kind: 'oneDrive',
            configuration: { kind: 'oneDrive', accountHint: null },
            hasCredential: true,
            status: 'connected',
            rootLocation: location.uri,
          }),
        ],
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-favourites-add')).toBeNull();
  });

  it('does not offer to add an existing favourite again', () => {
    const location = { providerId: 'local' as const, uri: 'file:///home/erik/Projects' };
    mount(
      attrs({
        location,
        onAddFavourite: vi.fn(),
        favouriteLocations: [{ label: 'Projects', location }],
      }),
    );

    expect(root.querySelector('.fm-icon-favourite-star-filled')).not.toBeNull();
    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-favourites-add')).toBeNull();
  });

  it('opens the favourites menu and navigates to a selected favourite', async () => {
    const location = { providerId: 'local' as const, uri: 'file:///home/erik/Projects' };
    const onNavigateLocation = vi.fn();
    mount(
      attrs({
        location,
        favouriteLocations: [{ label: 'Projects', location }],
        onNavigateLocation,
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('[role="menu"]')).not.toBeNull();

    root.querySelector<HTMLButtonElement>('[role="menuitem"]')?.click();
    await vi.waitFor(() => expect(onNavigateLocation).toHaveBeenCalledWith(location));
  });

  it('shows pinned saved searches as favourite smart folders', () => {
    const onOpenSavedSearch = vi.fn();
    const saved: SavedSearch = {
      id: '11111111-1111-4111-8111-111111111111',
      name: 'Readable documents',
      pinned: true,
      query: {
        schemaVersion: 1,
        scope: {
          locations: [{ providerId: 'local', uri: 'file:///home/erik/Documents' }],
          recurse: true,
          showHidden: false,
        },
        name: {
          pattern: '*.md, *.pdf, *.epub, *.docx',
          mode: 'glob',
          caseSensitive: false,
        },
        entryKinds: ['file'],
        mimeTypes: [],
        gitStatuses: [],
        tags: [],
        metadata: {},
      },
    };
    mount(attrs({ savedSearches: [saved], onOpenSavedSearch }));

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    const smartFolder = root.querySelector<HTMLButtonElement>('.fm-saved-search-favourite');
    expect(smartFolder?.textContent).toContain('Readable documents');
    expect(smartFolder?.querySelector('.fm-saved-search-icon')?.getAttribute('width')).toBe('12');

    smartFolder?.click();
    expect(onOpenSavedSearch).toHaveBeenCalledWith(saved);
  });

  it('places Add favourite after favourites and before Smart folders', () => {
    const location = { providerId: 'local' as const, uri: 'file:///home/erik/Documents' };
    const saved: SavedSearch = {
      id: '11111111-1111-4111-8111-111111111111',
      name: 'Readable documents',
      pinned: true,
      query: {
        schemaVersion: 1,
        scope: { locations: [location], recurse: true, showHidden: false },
        name: { pattern: '*.md', mode: 'glob', caseSensitive: false },
        entryKinds: ['file'],
        mimeTypes: [],
        gitStatuses: [],
        tags: [],
        metadata: {},
      },
    };
    mount(
      attrs({
        location,
        favouriteLocations: [
          {
            label: 'Downloads',
            location: { providerId: 'local', uri: 'file:///home/erik/Downloads' },
          },
        ],
        savedSearches: [saved],
        onAddFavourite: vi.fn(),
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    const scroll = root.querySelector('.fm-favourites-menu-scroll');
    const favourites = scroll?.querySelector('.fm-favourites-recents:not(.fm-smart-folders)');
    const add = scroll?.querySelector('.fm-favourites-add');
    const smartFolders = scroll?.querySelector('.fm-smart-folders');
    if (favourites === null || favourites === undefined || add === null || add === undefined) {
      throw new Error('expected favourites and Add favourite sections');
    }
    if (smartFolders === null || smartFolders === undefined) {
      throw new Error('expected Smart folders section');
    }
    expect(favourites.compareDocumentPosition(add) & Node.DOCUMENT_POSITION_FOLLOWING).not.toBe(0);
    expect(add.compareDocumentPosition(smartFolders) & Node.DOCUMENT_POSITION_FOLLOWING).not.toBe(
      0,
    );
  });

  it('keeps Manage connections outside the scrollable list and shows a plug icon', () => {
    mount(
      attrs({
        recentLocations: Array.from({ length: 12 }, (_, index) => ({
          providerId: 'local',
          uri: `file:///recent/${index}`,
        })),
        onManageConnections: vi.fn(),
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    const menu = root.querySelector('.fm-favourites-menu');
    const manage = root.querySelector('.fm-manage-connections');

    expect(menu?.querySelector('.fm-favourites-menu-scroll')).not.toBeNull();
    expect(manage?.parentElement).toBe(menu);
    expect(manage?.querySelector('.fm-icon-plug')).not.toBeNull();
  });

  it('prefills the add-favourite name with the current folder name', () => {
    mount(
      attrs({
        path: '/home/erik/Projects',
        location: { providerId: 'local', uri: 'file:///home/erik/Projects' },
        onAddFavourite: vi.fn(),
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();

    expect(root.querySelector<HTMLInputElement>('[aria-label="Favourite name"]')?.value).toBe(
      'Projects',
    );
  });

  it('adds the current location when the plus IconButton is clicked', () => {
    const location = { providerId: 'local' as const, uri: 'file:///home/erik/Projects' };
    const onAddFavourite = vi.fn();
    mount(attrs({ path: '/home/erik/Projects', location, onAddFavourite }));

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-favourites-add-button')?.click();

    expect(onAddFavourite).toHaveBeenCalledWith('Projects', location);
  });

  it('marks unavailable favourites and allows retrying them', async () => {
    const location = { providerId: 'local' as const, uri: 'file:///gone' };
    const onNavigateLocation = vi.fn();
    mount(
      attrs({
        favouriteLocations: [{ label: 'Gone', location }],
        unavailableLocations: new Set(['local:file:///gone']),
        onNavigateLocation,
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();

    const favourite = root.querySelector<HTMLButtonElement>('[role="menuitem"]');
    expect(favourite?.disabled).toBe(false);
    expect(favourite?.textContent).toContain('unavailable');
    favourite?.click();
    await vi.waitFor(() => expect(onNavigateLocation).toHaveBeenCalledWith(location));
  });

  it('opens with Ctrl+D and closes with Ctrl+D again', () => {
    mount(attrs());
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'd', ctrlKey: true, bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('[role="menu"]')).not.toBeNull();

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'd', ctrlKey: true, bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('[role="menu"]')).toBeNull();
  });

  it('focuses the menu without visually selecting an item, then Down arrow reaches favourites', () => {
    const location = { providerId: 'local' as const, uri: 'file:///home/erik/Projects' };
    mount(
      attrs({
        location,
        favouriteLocations: [{ label: 'Projects', location }],
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();

    const menu = root.querySelector<HTMLElement>('[role="menu"]');
    const menuItems = root.querySelectorAll<HTMLButtonElement>('[role="menuitem"]');
    expect(document.activeElement).toBe(menu);
    expect(document.activeElement).not.toBe(menuItems[0]);

    menu?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    expect(document.activeElement).toBe(menuItems[0]);
  });

  it('closes favourites before navigating to a recent location', () => {
    const recent = { providerId: 'local' as const, uri: 'file:///home/erik/Recent' };
    const onNavigateLocation = vi.fn(
      () =>
        new Promise<void>(() => {
          // Keep navigation pending to verify the menu closes before the pane changes location.
        }),
    );
    mount(attrs({ recentLocations: [recent], onNavigateLocation }));

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-favourites-recents [role="menuitem"]')?.click();
    m.redraw.sync();

    expect(onNavigateLocation).toHaveBeenCalledWith(recent);
    expect(root.querySelector('.fm-favourites-menu')).toBeNull();
  });

  it('shows a saved connection name instead of its opaque id in recent locations', () => {
    const connectionId = '11111111-1111-4111-8111-111111111111';
    const recent = {
      providerId: 'onedrive' as const,
      uri: `onedrive://${connectionId}/`,
    };
    mount(
      attrs({
        recentLocations: [recent],
        connections: [
          sampleConnection({
            id: connectionId,
            name: 'OneDrive Personal',
            kind: 'oneDrive',
            configuration: { kind: 'oneDrive', accountHint: null },
            hasCredential: true,
            status: 'connected',
            rootLocation: recent.uri,
          }),
        ],
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();

    const recentButton = [
      ...root.querySelectorAll<HTMLButtonElement>('.fm-favourites-recents [role="menuitem"]'),
    ].at(-1);
    expect(recentButton?.textContent).toBe('OneDrive Personal');
    expect(recentButton?.title).toBe(recent.uri);
  });

  it('does not render expired session-only locations in recents', () => {
    mount(
      attrs({
        recentLocations: [
          { providerId: 'search', uri: 'search://local/expired-search' },
          { providerId: 'archive', uri: 'archive:///tmp/book.zip!/' },
          { providerId: 'local', uri: 'file:///home/erik/Projects' },
        ],
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();

    const recents = [
      ...root.querySelectorAll<HTMLButtonElement>('.fm-favourites-recents [role="menuitem"]'),
    ];
    expect(recents.map((button) => button.title)).toEqual(['file:///home/erik/Projects']);
  });

  it('can leave a search tab through recents without corrupting the breadcrumb tree', async () => {
    const recent = { providerId: 'local' as const, uri: 'file:///home/erik/Projects' };
    let rerender: (next: PaneAttrs) => void = () => undefined;
    const onNavigateLocation = vi.fn(async () => {
      rerender(
        attrs({
          path: '/home/erik/Projects',
          locationUri: recent.uri,
          location: recent,
          recentLocations: [recent],
          onNavigateLocation,
        }),
      );
    });
    rerender = mountUpdating(
      attrs({
        path: 'search://local/expired-search',
        locationUri: 'search://local/expired-search',
        location: { providerId: 'search', uri: 'search://local/expired-search' },
        searchPresentation: {
          kind: 'filename',
          term: '*.epub',
          executionMode: 'liveRecursive',
        },
        recentLocations: [recent],
        onNavigateLocation,
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-favourites-recents [role="menuitem"]')?.click();

    await vi.waitFor(() => expect(onNavigateLocation).toHaveBeenCalledWith(recent));
    expect(root.querySelector('.fm-favourites-menu')).toBeNull();
    expect(
      [...root.querySelectorAll<HTMLElement>('.fm-breadcrumb-segment')].map(
        (segment) => segment.textContent,
      ),
    ).toEqual(['/', 'home', 'erik', 'Projects']);
  });

  it('closes the favourites menu on Escape and on an outside click', () => {
    mount(attrs({ favouriteLocations: [] }));

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-favourites-menu')).not.toBeNull();

    root
      .querySelector('.fm-favourites-menu')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('.fm-favourites-menu')).toBeNull();

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-favourites-menu')).not.toBeNull();

    root
      .querySelector<HTMLElement>('.fm-favourites-menu-backdrop')
      ?.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('.fm-favourites-menu')).toBeNull();
  });

  it('truncates long recent-location paths from the middle, keeping the scheme and trailing segment', () => {
    const longUri = `file:///Users/erik/dev/${'sub/'.repeat(20)}project`;
    mount(attrs({ recentLocations: [{ providerId: 'local', uri: longUri }] }));

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();

    const recentButton = root.querySelector<HTMLButtonElement>(
      '.fm-favourites-recents [role="menuitem"]',
    );
    expect(recentButton?.textContent).not.toBe(longUri);
    expect(recentButton?.textContent?.startsWith('file://')).toBe(true);
    expect(recentButton?.textContent?.endsWith('project')).toBe(true);
    expect(recentButton?.title).toBe(longUri);
  });
});

describe('Pane status bar', () => {
  it('renders the directory status without a separate cursor-metadata row', () => {
    mount(attrs());

    expect(root.querySelector('.fm-pane-status')).not.toBeNull();
    expect(root.querySelector('.fm-entry-metadata')).toBeNull();
  });

  it('shows entry, selection, selected-size and sort counters', () => {
    mount(attrs({ selectedEntryIds: new Set<EntryId>(['one' as EntryId]) }));

    const status = root.querySelector('.fm-pane-status')?.textContent;
    expect(status).toContain('3 KB in 2 files');
    expect(status).toContain('1 KB in 1 selected');
  });

  it('marks active and inactive panes for selection styling', () => {
    mount(attrs({ active: false, selectedEntryIds: new Set<EntryId>(['one' as EntryId]) }));

    expect(root.querySelector('.fm-pane')?.getAttribute('data-active')).toBe('false');
    expect(root.querySelector('.fm-selected-row')).not.toBeNull();
  });

  it('appends a Marta/Finder-style available-capacity segment when the backend reports one', () => {
    mount(
      attrs({
        volumeCapacity: { totalBytes: 2_053_470_000_000, availableBytes: 616_040_000_000 },
      }),
    );

    const capacity = root.querySelector('.fm-pane-volume-capacity');
    expect(capacity).not.toBeNull();
    expect(capacity?.textContent).toBe(`${decimal(573.7)} GB (30%) available`);
  });

  it('omits the available-capacity segment (not a broken placeholder) when unsupported', () => {
    mount(attrs());

    expect(root.querySelector('.fm-pane-volume-capacity')).toBeNull();
  });
});

describe('Pane quick filter', () => {
  it('renders the inline filter box only when open, focused and controlled', () => {
    mount(attrs({ filterOpen: false }));
    expect(root.querySelector('.fm-quick-filter-input')).toBeNull();

    mount(attrs({ filterOpen: true, filterQuery: 'one' }));
    const input = root.querySelector<HTMLInputElement>('.fm-quick-filter-input');
    expect(input?.value).toBe('one');
    expect(document.activeElement).toBe(input);
  });

  it('puts the clear button first among the filter controls', () => {
    mount(attrs({ filterOpen: true, filterQuery: 'one' }));
    const buttons = Array.from(root.querySelectorAll<HTMLButtonElement>('.fm-quick-filter button'));
    expect(buttons.length).toBeGreaterThan(1);
    expect(buttons[0]?.classList.contains('fm-quick-filter-clear')).toBe(true);
  });

  it('reports typed input, commit and close through the matching callbacks', () => {
    const onFilterQueryChange = vi.fn();
    const onFilterCommit = vi.fn();
    const onFilterClose = vi.fn();
    mount(
      attrs({
        filterOpen: true,
        onFilterQueryChange,
        onFilterCommit,
        onFilterClose,
      }),
    );
    const input = root.querySelector<HTMLInputElement>('.fm-quick-filter-input');
    if (input === null) throw new Error('quick filter input missing');

    input.value = 'on';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    expect(onFilterQueryChange).toHaveBeenCalledWith('on');

    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    expect(onFilterCommit).toHaveBeenCalledOnce();

    input.dispatchEvent(new FocusEvent('blur', { bubbles: true }));
    expect(onFilterCommit).toHaveBeenCalledTimes(2);

    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(onFilterClose).toHaveBeenCalledOnce();
    expect(onFilterCommit).toHaveBeenCalledTimes(2);
  });

  it('clears the filter from the labelled clear button and returns focus to the file list', () => {
    const onFilterCommit = vi.fn();
    const onFilterClose = vi.fn();
    mount(attrs({ filterOpen: true, filterQuery: '*.txt', onFilterCommit, onFilterClose }));
    const clear = root.querySelector<HTMLButtonElement>('button[aria-label="Clear filter"]');
    if (clear === null) throw new Error('clear button missing');
    expect(clear.type).toBe('button');

    clear.focus();
    clear.click();

    expect(onFilterClose).toHaveBeenCalledOnce();
    expect(onFilterCommit).not.toHaveBeenCalled();
    expect(document.activeElement?.closest('.fm-pane')).not.toBeNull();
    expect(document.activeElement?.closest('.fm-quick-filter')).toBeNull();
  });

  it('returns focus to the file list when Escape closes the filter', () => {
    const onFilterClose = vi.fn();
    mount(attrs({ filterOpen: true, filterQuery: 'one', onFilterClose }));
    const input = root.querySelector<HTMLInputElement>('.fm-quick-filter-input');
    input?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    expect(onFilterClose).toHaveBeenCalledOnce();
    expect(document.activeElement?.closest('.fm-pane')).not.toBeNull();
    expect(document.activeElement?.closest('.fm-quick-filter')).toBeNull();
  });

  it('shows "N of M shown", the paging note, and reverts to the plain count when cleared', () => {
    mount(
      attrs({
        filterOpen: true,
        filterQuery: 'one',
        entries: [entries[0] as EntrySummary],
        totalEntryCount: 2,
        hasMore: true,
      }),
    );
    expect(root.querySelector('.fm-pane-status')?.textContent).toContain(
      '1 KB in 1 file (1 of 2 shown, more available)',
    );

    mount(attrs({ filterOpen: false, filterQuery: '' }));
    expect(root.querySelector('.fm-pane-status')?.textContent).toContain('3 KB in 2 files');
  });

  it('never exposes pagination progress in the status bar, even while more pages remain unfiltered', () => {
    mount(attrs({ filterQuery: '', totalKnownEntries: 459 }));
    const status = root.querySelector('.fm-pane-status')?.textContent;
    expect(status).toContain('3 KB in 2 files');
    expect(status).not.toContain('loaded');

    mount(attrs({ filterQuery: '', totalKnownEntries: 2 }));
    expect(root.querySelector('.fm-pane-status')?.textContent).toContain('3 KB in 2 files');
  });

  it('prefers the backend-reported directory totals over the loaded-so-far count when unfiltered', () => {
    // Regression test: only two of a real 468-entry directory's pages have loaded so far, but
    // the backend already knows the true totals from the first response — the status bar must
    // show those, not just an aggregate of the entries paged in so far.
    mount(
      attrs({
        filterQuery: '',
        totalKnownEntries: 468,
        totalKnownSize: 8_160_437_760,
        totalKnownFileCount: 445,
      }),
    );
    const status = root.querySelector('.fm-pane-status')?.textContent;
    expect(status).toContain(`${decimal(7.6)} GB in 445 files, and 23 folders`);
    expect(status).not.toContain('3 KB in 2 files');
  });

  it('falls back to the loaded-so-far aggregate while filtering, even with backend totals known', () => {
    mount(
      attrs({
        filterOpen: true,
        filterQuery: 'one',
        entries: [entries[0] as EntrySummary],
        totalEntryCount: 2,
        totalKnownEntries: 468,
        totalKnownSize: 8_160_437_760,
        totalKnownFileCount: 445,
      }),
    );
    expect(root.querySelector('.fm-pane-status')?.textContent).toContain(
      '1 KB in 1 file (1 of 2 shown)',
    );
  });

  it('reports hidden-but-selected entries alongside the plain selected count', () => {
    mount(
      attrs({
        selectedEntryIds: new Set<EntryId>(['one', 'two'] as EntryId[]),
        hiddenSelectedCount: 1,
      }),
    );
    expect(root.querySelector('.fm-pane-status')?.textContent).toContain(
      '3 KB in 2 selected (1 hidden by filter)',
    );

    mount(attrs({ selectedEntryIds: new Set<EntryId>(['one'] as EntryId[]) }));
    const status = root.querySelector('.fm-pane-status')?.textContent;
    expect(status).toContain('1 KB in 1 selected');
    expect(status).not.toContain('hidden by filter');
  });
});

describe('Pane navigation input', () => {
  it('emits cursor, page and edge movement actions', () => {
    const onSelectionAction = vi.fn();
    mount(attrs({ cursorIndex: 0, onSelectionAction }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'PageDown', bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'PageUp', bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));

    expect(onSelectionAction.mock.calls.map(([action]) => action)).toEqual([
      { type: 'moveCursor', offset: 1 },
      { type: 'moveCursor', offset: -1 },
      { type: 'moveCursor', offset: 10 },
      { type: 'moveCursor', offset: -10 },
      { type: 'moveCursorTo', edge: 'first' },
      { type: 'moveCursorTo', edge: 'last' },
    ]);
  });

  it('emits range, toggle and platform select-all actions', () => {
    const onSelectionAction = vi.fn();
    mount(attrs({ cursorIndex: 0, platform: 'macos', onSelectionAction }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'ArrowDown', shiftKey: true, bubbles: true }),
    );
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', metaKey: true, bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true }));

    expect(onSelectionAction.mock.calls.map(([action]) => action)).toEqual([
      { type: 'extendRange', offset: 1 },
      { type: 'toggleAndAdvance', entryId: 'one', offset: 1 },
      { type: 'selectAll' },
    ]);
  });

  it('dispatches invert for numpad star and its Shift+8 fallback', () => {
    const onSelectionAction = vi.fn();
    mount(attrs({ onSelectionAction }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(
      new KeyboardEvent('keydown', { key: '*', code: 'NumpadMultiply', bubbles: true }),
    );
    pane?.dispatchEvent(
      new KeyboardEvent('keydown', { key: '*', code: 'Digit8', shiftKey: true, bubbles: true }),
    );

    expect(onSelectionAction.mock.calls.map(([action]) => action)).toEqual([
      { type: 'invert' },
      { type: 'invert' },
    ]);
  });

  it('Insert toggles the cursor entry and advances the cursor', () => {
    const onSelectionAction = vi.fn();
    mount(attrs({ cursorIndex: 0, onSelectionAction }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Insert', bubbles: true }));

    expect(onSelectionAction.mock.calls.map(([action]) => action)).toEqual([
      { type: 'toggleAndAdvance', entryId: 'one', offset: 1 },
    ]);
  });

  it('Numpad / restores the selection as it was before the current keystroke', () => {
    const onSelectionAction = vi.fn();
    mount(
      attrs({
        cursorIndex: 0,
        selectedEntryIds: new Set<EntryId>(['one', 'two'] as EntryId[]),
        onSelectionAction,
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: '/', bubbles: true }));

    expect(onSelectionAction).toHaveBeenCalledWith({
      type: 'restore',
      entryIds: ['one', 'two'],
    });
  });

  it('prompts for a mask from Shift+= and dispatches visible matching entry ids', () => {
    const onSelectionAction = vi.fn();
    mount(attrs({ onSelectionAction }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(
      new KeyboardEvent('keydown', {
        key: '+',
        code: 'Equal',
        shiftKey: true,
        bubbles: true,
      }),
    );
    m.redraw.sync();
    const input = root.querySelector<HTMLInputElement>('.fm-selection-mask-modal input');
    expect(input?.value).toBe('*.*');
    if (input === null) throw new Error('selection mask input missing');
    input.value = '*.txt';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    pane?.dispatchEvent(
      new KeyboardEvent('keydown', { key: '-', code: 'NumpadSubtract', bubbles: true }),
    );
    m.redraw.sync();
    input.value = 'two.*';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    expect(onSelectionAction.mock.calls.map(([action]) => action)).toEqual([
      { type: 'selectByMask', matchingEntryIds: ['one', 'two'] },
      { type: 'deselectByMask', matchingEntryIds: ['two'] },
    ]);
  });

  it('opens deselect-by-mask from Shift+- and remembers the last mask', () => {
    const onSelectionAction = vi.fn();
    mount(attrs({ onSelectionAction }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');
    const maskInput = () => root.querySelector<HTMLInputElement>('.fm-selection-mask-modal input');

    pane?.dispatchEvent(
      new KeyboardEvent('keydown', { key: '+', code: 'Equal', shiftKey: true, bubbles: true }),
    );
    m.redraw.sync();
    const input = maskInput();
    if (input === null) throw new Error('selection mask input missing');
    input.value = '*.txt';
    input.dispatchEvent(new InputEvent('input', { bubbles: true }));
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    m.redraw.sync();

    pane?.dispatchEvent(
      new KeyboardEvent('keydown', { key: '_', code: 'Minus', shiftKey: true, bubbles: true }),
    );
    m.redraw.sync();
    expect(maskInput()?.value).toBe('*.txt');
    maskInput()?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));

    expect(onSelectionAction.mock.calls.map(([action]) => action)).toEqual([
      { type: 'selectByMask', matchingEntryIds: ['one', 'two'] },
      { type: 'deselectByMask', matchingEntryIds: ['one', 'two'] },
    ]);

    m.mount(root, null);
    mount(attrs({ onSelectionAction }));
    root
      .querySelector<HTMLElement>('.fm-pane')
      ?.dispatchEvent(
        new KeyboardEvent('keydown', { key: '+', code: 'Equal', shiftKey: true, bubbles: true }),
      );
    m.redraw.sync();
    expect(maskInput()?.value).toBe('*.txt');
  });

  describe('selection-mask keys versus type-to-select', () => {
    function key(init: KeyboardEventInit): KeyboardEvent {
      return new KeyboardEvent('keydown', { bubbles: true, ...init });
    }

    /** The mask prompt is always mounted; it is open only while it carries the `active` class. */
    function maskPromptOpen(): boolean {
      return root.querySelector('.fm-selection-mask-modal.active') !== null;
    }

    function typeahead(): string | undefined {
      return root.querySelector('.fm-typeahead-status')?.textContent ?? undefined;
    }

    it('types a bare main-row "-" into the type-to-select prefix instead of deselecting by mask', () => {
      mount(attrs());
      const pane = root.querySelector<HTMLElement>('.fm-pane');

      for (const letter of ['o', 'n', 'e']) {
        pane?.dispatchEvent(key({ key: letter, code: `Key${letter.toUpperCase()}` }));
      }
      pane?.dispatchEvent(key({ key: '-', code: 'Minus' }));
      m.redraw.sync();

      expect(maskPromptOpen()).toBe(false);
      expect(typeahead()).toBe('one-');
    });

    it('types "+" and "_" while a prefix is active instead of opening the mask prompt', () => {
      mount(attrs());
      const pane = root.querySelector<HTMLElement>('.fm-pane');

      pane?.dispatchEvent(key({ key: 'o', code: 'KeyO' }));
      pane?.dispatchEvent(key({ key: '+', code: 'Equal', shiftKey: true }));
      pane?.dispatchEvent(key({ key: '_', code: 'Minus', shiftKey: true }));
      m.redraw.sync();

      expect(maskPromptOpen()).toBe(false);
      expect(typeahead()).toBe('o+_');
    });

    it('does not treat a lone bare main-row "-" as a mask key either', () => {
      mount(attrs());

      root.querySelector<HTMLElement>('.fm-pane')?.dispatchEvent(key({ key: '-', code: 'Minus' }));
      m.redraw.sync();

      expect(maskPromptOpen()).toBe(false);
    });

    it('still opens the mask prompt from the Numpad keys, even mid-prefix', () => {
      mount(attrs());
      const pane = root.querySelector<HTMLElement>('.fm-pane');

      pane?.dispatchEvent(key({ key: 'o', code: 'KeyO' }));
      pane?.dispatchEvent(key({ key: '+', code: 'NumpadAdd' }));
      m.redraw.sync();

      expect(maskPromptOpen()).toBe(true);
    });

    it('still opens the mask prompt from Shift+- and Shift+= when no prefix is being typed', () => {
      mount(attrs());
      root
        .querySelector<HTMLElement>('.fm-pane')
        ?.dispatchEvent(key({ key: '_', code: 'Minus', shiftKey: true }));
      m.redraw.sync();
      expect(maskPromptOpen()).toBe(true);
    });
  });

  it('selects clicked rows and moves the cursor to the first in-word match', () => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000);
    const onSelectionAction = vi.fn();
    mount(attrs({ cursorIndex: 0, onSelectionAction }));

    root.querySelectorAll<HTMLElement>('.fm-directory-row')[1]?.click();
    root
      .querySelector<HTMLElement>('.fm-pane')
      ?.dispatchEvent(new KeyboardEvent('keydown', { key: 't', bubbles: true }));

    expect(onSelectionAction.mock.calls.map(([action]) => action)).toEqual([
      { type: 'positionCursor', entryId: 'two' },
      { type: 'setCursor', entryId: 'one' },
    ]);
    vi.useRealTimers();
  });

  it('opens a double-clicked row', () => {
    const onOpenEntry = vi.fn();
    mount(attrs({ onOpenEntry }));

    root
      .querySelector<HTMLElement>('.fm-directory-row')
      ?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));

    expect(onOpenEntry).toHaveBeenCalledWith(entries[0]);
  });

  it('extends the selection range on a shift-click and toggles on a ctrl-click', () => {
    const onSelectionAction = vi.fn();
    mount(attrs({ cursorIndex: 0, onSelectionAction }));

    root
      .querySelectorAll<HTMLElement>('.fm-directory-row')[1]
      ?.dispatchEvent(new MouseEvent('click', { bubbles: true, shiftKey: true }));
    root
      .querySelectorAll<HTMLElement>('.fm-directory-row')[0]
      ?.dispatchEvent(new MouseEvent('click', { bubbles: true, ctrlKey: true }));

    expect(onSelectionAction.mock.calls.map(([action]) => action)).toEqual([
      { type: 'extendRangeTo', entryId: 'two' },
      { type: 'toggle', entryId: 'one' },
    ]);
  });

  it('clicking a row moves real DOM focus onto the pane, not just selection state', () => {
    mount(attrs({ cursorIndex: 0 }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');
    expect(document.activeElement).not.toBe(pane);

    root
      .querySelectorAll<HTMLElement>('.fm-directory-row')[0]
      ?.dispatchEvent(new MouseEvent('click', { bubbles: true }));

    expect(document.activeElement).toBe(pane);
  });

  it('keeps and highlights a matching typeahead prefix until explicitly cleared', () => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000);
    mount(
      attrs({
        entries: [
          ...entries,
          {
            ...(entries[0] as EntrySummary),
            id: 'document',
            name: 'document.txt',
          },
        ],
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    for (const typed of 'docu') {
      pane?.dispatchEvent(new KeyboardEvent('keydown', { key: typed, bubbles: true }));
    }
    m.redraw.sync();

    expect(root.querySelector('.fm-typeahead-status')?.textContent).toBe('docu');
    expect(root.querySelector('.fm-typeahead-match')?.textContent).toBe('docu');

    vi.advanceTimersByTime(5_000);
    m.redraw.sync();
    expect(root.querySelector('.fm-typeahead-status')?.textContent).toBe('docu');
    expect(root.querySelector('.fm-typeahead-match')?.textContent).toBe('docu');
    vi.useRealTimers();
  });

  it('constrains Shift+Arrow selection to typeahead matches', () => {
    const onSelectionAction = vi.fn();
    const dmgEntries: readonly EntrySummary[] = [
      { ...(entries[0] as EntrySummary), id: 'first.dmg', name: 'first.dmg' },
      { ...(entries[0] as EntrySummary), id: 'notes.txt', name: 'notes.txt' },
      { ...(entries[0] as EntrySummary), id: 'second.dmg', name: 'second.dmg' },
    ];
    mount(attrs({ entries: dmgEntries, cursorIndex: 0, onSelectionAction }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    for (const typed of 'dmg') {
      pane?.dispatchEvent(new KeyboardEvent('keydown', { key: typed, bubbles: true }));
    }
    onSelectionAction.mockClear();
    pane?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'ArrowDown', shiftKey: true, bubbles: true }),
    );

    expect(onSelectionAction).toHaveBeenCalledWith({
      type: 'extendRangeWithin',
      orderedEntryIds: ['first.dmg', 'second.dmg'],
      offset: 1,
    });
  });

  it('adds Space to an active typeahead prefix instead of toggling selection', () => {
    const onSelectionAction = vi.fn();
    mount(
      attrs({
        entries: [
          { ...(entries[0] as EntrySummary), id: 'disk-image', name: 'disk image.dmg' },
          { ...(entries[0] as EntrySummary), id: 'diskette', name: 'diskette.txt' },
        ],
        cursorIndex: 0,
        onSelectionAction,
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    for (const typed of 'disk') {
      pane?.dispatchEvent(new KeyboardEvent('keydown', { key: typed, bubbles: true }));
    }
    onSelectionAction.mockClear();
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
    m.redraw.sync();

    expect(root.querySelector('.fm-typeahead-status')?.textContent).toBe('disk ');
    expect(onSelectionAction).toHaveBeenCalledWith({
      type: 'setCursor',
      entryId: 'disk-image',
    });
    expect(onSelectionAction).not.toHaveBeenCalledWith({
      type: 'toggleAndAdvance',
      entryId: 'disk-image',
      offset: 1,
    });
  });

  it('briefly marks an unmatched prefix as an error, then keeps it editable', () => {
    vi.useFakeTimers();
    mount(
      attrs({
        entries: [{ ...(entries[0] as EntrySummary), id: 'document', name: 'document.txt' }],
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    // 'doz' is not a subsequence of 'document.txt' (no z), so it's an error — unlike a fuzzy match
    // such as 'dox', which the new subsequence matcher correctly accepts.
    for (const typed of 'doz') {
      pane?.dispatchEvent(new KeyboardEvent('keydown', { key: typed, bubbles: true }));
    }
    m.redraw.sync();

    expect(root.querySelector('.fm-typeahead-status')?.textContent).toBe('doz');
    expect(root.querySelector('.fm-typeahead-status')?.classList).toContain(
      'fm-typeahead-status-error',
    );

    vi.runAllTimers();
    m.redraw.sync();
    expect(root.querySelector('.fm-typeahead-status')?.textContent).toBe('doz');
    expect(root.querySelector('.fm-typeahead-status')?.classList).not.toContain(
      'fm-typeahead-status-error',
    );

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Backspace', bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('.fm-typeahead-status')?.textContent).toBe('do');
    expect(root.querySelector('.fm-typeahead-match')?.textContent).toBe('do');
    vi.useRealTimers();
  });

  it('dispatches typeaheadPending so an unmatched prefix can trigger a background full-directory load', () => {
    const onSelectionAction = vi.fn();
    mount(
      attrs({
        entries: [{ ...(entries[0] as EntrySummary), id: 'document', name: 'document.txt' }],
        hasMore: true,
        onSelectionAction,
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', bubbles: true }));
    m.redraw.sync();

    expect(onSelectionAction).toHaveBeenCalledWith({ type: 'typeaheadPending', prefix: 'z' });
  });

  it('also dispatches typeaheadPending alongside an immediate match when more entries remain unloaded', () => {
    const onSelectionAction = vi.fn();
    mount(
      attrs({
        entries: [{ ...(entries[0] as EntrySummary), id: 'document', name: 'document.txt' }],
        hasMore: true,
        onSelectionAction,
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'd', bubbles: true }));
    m.redraw.sync();

    expect(onSelectionAction).toHaveBeenCalledWith({ type: 'setCursor', entryId: 'document' });
    expect(onSelectionAction).toHaveBeenCalledWith({ type: 'typeaheadPending', prefix: 'd' });
  });

  it('does not dispatch typeaheadPending once the directory is fully loaded', () => {
    const onSelectionAction = vi.fn();
    mount(
      attrs({
        entries: [{ ...(entries[0] as EntrySummary), id: 'document', name: 'document.txt' }],
        hasMore: false,
        onSelectionAction,
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', bubbles: true }));
    m.redraw.sync();

    expect(onSelectionAction).not.toHaveBeenCalledWith({ type: 'typeaheadPending', prefix: 'z' });
  });

  it('uses Backspace to edit typeahead before navigating to the parent', () => {
    const onParent = vi.fn();
    mount(
      attrs({
        onParent,
        entries: [{ ...(entries[0] as EntrySummary), id: 'document', name: 'document.txt' }],
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    for (const typed of 'doc') {
      pane?.dispatchEvent(new KeyboardEvent('keydown', { key: typed, bubbles: true }));
    }
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Backspace', bubbles: true }));
    m.redraw.sync();

    expect(root.querySelector('.fm-typeahead-status')?.textContent).toBe('do');
    expect(onParent).not.toHaveBeenCalled();
  });

  it('resets typeahead once the pane navigates to a different directory', () => {
    const rerender = mountUpdating(
      attrs({
        entries: [{ ...(entries[0] as EntrySummary), id: 'document', name: 'document.txt' }],
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    for (const typed of 'do') {
      pane?.dispatchEvent(new KeyboardEvent('keydown', { key: typed, bubbles: true }));
    }
    m.redraw.sync();
    expect(root.querySelector('.fm-typeahead-status')?.textContent).toBe('do');

    // Entering "document.txt" (or any other navigation: parent, breadcrumb, back/forward, tab
    // switch) changes the displayed path — the stale prefix from the old directory must not
    // survive into the new one.
    rerender(
      attrs({
        path: '/home/erik/document.txt',
        entries: [{ ...(entries[1] as EntrySummary), id: 'nested', name: 'nested.txt' }],
      }),
    );

    expect(root.querySelector('.fm-typeahead-status')).toBeNull();

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'n', bubbles: true }));
    m.redraw.sync();
    expect(root.querySelector('.fm-typeahead-status')?.textContent).toBe('n');
  });

  it('clears typeahead and the file selection with Escape', () => {
    const onSelectionAction = vi.fn();
    mount(
      attrs({
        selectedEntryIds: new Set(['one']),
        onSelectionAction,
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'o', bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    m.redraw.sync();

    expect(root.querySelector('.fm-typeahead-status')).toBeNull();
    expect(onSelectionAction).toHaveBeenLastCalledWith({ type: 'clear' });
  });

  it('limits cursor navigation to entries containing the active text', () => {
    const onSelectionAction = vi.fn();
    mount(
      attrs({
        cursorIndex: 0,
        onSelectionAction,
        entries: [
          { ...(entries[0] as EntrySummary), id: 'document', name: 'document.txt' },
          { ...(entries[0] as EntrySummary), id: 'other', name: 'other.txt' },
          { ...(entries[0] as EntrySummary), id: 'amendment', name: 'amendment.txt' },
        ],
      }),
    );
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    for (const typed of 'men') {
      pane?.dispatchEvent(new KeyboardEvent('keydown', { key: typed, bubbles: true }));
    }
    onSelectionAction.mockClear();
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Home', bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'PageDown', bubbles: true }));

    expect(onSelectionAction.mock.calls.map(([action]) => action)).toEqual([
      { type: 'setCursor', entryId: 'amendment' },
      { type: 'setCursor', entryId: 'amendment' },
      { type: 'setCursor', entryId: 'document' },
      { type: 'setCursor', entryId: 'amendment' },
    ]);
  });

  it('opens with Enter and navigates parent with Backspace or Ctrl+PageUp', () => {
    const onOpenEntry = vi.fn();
    const onParent = vi.fn();
    mount(attrs({ cursorIndex: 0, onOpenEntry, onParent }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    pane?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Backspace', bubbles: true }));
    pane?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'PageUp', ctrlKey: true, bubbles: true }),
    );

    expect(onOpenEntry).toHaveBeenCalledWith(entries[0]);
    expect(onParent).toHaveBeenCalledTimes(2);
  });

  it('supports history keyboard shortcuts and navigation mouse buttons', () => {
    const onBack = vi.fn();
    const onForward = vi.fn();
    mount(attrs({ onBack, onForward }));
    const pane = root.querySelector<HTMLElement>('.fm-pane');

    pane?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'ArrowLeft', altKey: true, bubbles: true }),
    );
    pane?.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'ArrowRight', altKey: true, bubbles: true }),
    );
    pane?.dispatchEvent(new MouseEvent('mouseup', { button: 3, bubbles: true }));
    pane?.dispatchEvent(new MouseEvent('mouseup', { button: 4, bubbles: true }));

    expect(onBack).toHaveBeenCalledTimes(2);
    expect(onForward).toHaveBeenCalledTimes(2);
  });
});

describe('Pane tab strip', () => {
  const tabs: readonly PaneTab[] = [
    { id: 'tab-1' as TabId, title: 'erik', path: '/home/erik' },
    { id: 'tab-2' as TabId, title: 'downloads', path: '/home/erik/downloads' },
  ];

  it('renders every tab, marking only the active one selected', () => {
    mount(attrs({ tabs, activeTabId: 'tab-2' as TabId }));

    const tabElements = root.querySelectorAll<HTMLElement>('[role="tab"]');
    expect(tabElements).toHaveLength(2);
    expect(tabElements[0]?.getAttribute('aria-selected')).toBe('false');
    expect(tabElements[1]?.getAttribute('aria-selected')).toBe('true');
    expect(tabElements[0]?.textContent).toContain('erik');
  });

  it('marks a lone tab so its trailing divider can be dropped', () => {
    mount(attrs({ tabs, activeTabId: 'tab-1' as TabId }));
    expect(root.querySelector('[role="tab"]')?.classList.contains('fm-pane-tab-only')).toBe(false);

    mount(attrs({ tabs: [tabs[0] as PaneTab], activeTabId: 'tab-1' as TabId }));
    expect(root.querySelector('[role="tab"]')?.classList.contains('fm-pane-tab-only')).toBe(true);
  });

  it('selects a tab on click and creates a new tab from the trailing button', () => {
    const onSelectTab = vi.fn();
    const onNewTab = vi.fn();
    mount(attrs({ tabs, activeTabId: 'tab-1' as TabId, onSelectTab, onNewTab }));

    root.querySelectorAll<HTMLElement>('[role="tab"]')[1]?.click();
    expect(onSelectTab).toHaveBeenCalledWith('tab-2');

    root.querySelector<HTMLElement>('.fm-pane-tab-new')?.click();
    expect(onNewTab).toHaveBeenCalledOnce();
  });

  it('closes a tab from its close button without also selecting it', () => {
    const onSelectTab = vi.fn();
    const onCloseTab = vi.fn();
    mount(attrs({ tabs, activeTabId: 'tab-1' as TabId, onSelectTab, onCloseTab }));

    root.querySelectorAll<HTMLElement>('.fm-pane-tab-close')[1]?.click();

    expect(onCloseTab).toHaveBeenCalledWith('tab-2');
    expect(onSelectTab).not.toHaveBeenCalled();
  });

  it('reorders tabs by dragging one onto another', () => {
    const onMoveTab = vi.fn();
    mount(attrs({ tabs, activeTabId: 'tab-1' as TabId, onMoveTab }));

    const tabElements = root.querySelectorAll<HTMLElement>('[role="tab"]');
    const source = tabElements[1];
    const target = tabElements[0];
    if (source === undefined || target === undefined) throw new Error('missing tab elements');
    Object.defineProperty(document, 'elementFromPoint', {
      configurable: true,
      value: () => target,
    });
    source.dispatchEvent(new MouseEvent('pointerdown', { clientX: 0, clientY: 0, bubbles: true }));
    window.dispatchEvent(new MouseEvent('pointermove', { clientX: 20, clientY: 20 }));
    window.dispatchEvent(new MouseEvent('pointerup', { clientX: 20, clientY: 20 }));

    expect(onMoveTab).toHaveBeenCalledWith('pane-1', 'tab-2', 'pane-1', 0);
  });

  it('shows discovered cloud locations and opens them as normal local locations', async () => {
    const onNavigateLocation = vi.fn();
    const location = { providerId: 'local', uri: 'file:///Users/example/Cloud' };
    mount(
      attrs({
        systemLocations: [
          { name: 'Example Drive', kind: 'cloud', location, providerHint: 'example' },
        ],
        onNavigateLocation,
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-cloud-locations strong')?.textContent).toBe('Cloud');
    root.querySelector<HTMLButtonElement>('.fm-cloud-locations [role="menuitem"]')?.click();
    await Promise.resolve();

    expect(onNavigateLocation).toHaveBeenCalledWith(location);
  });

  it('shows each authorized OneDrive account under Cloud instead of Servers', async () => {
    const onNavigateLocation = vi.fn();
    const connectionId = '11111111-1111-4111-8111-111111111111';
    mount(
      attrs({
        connections: [
          sampleConnection({
            id: connectionId,
            name: 'Work OneDrive',
            kind: 'oneDrive',
            configuration: {
              kind: 'oneDrive',
              accountHint: null,
              displayName: 'Erik Vullings',
              email: 'erik@example.test',
              driveType: 'business',
            },
            hasCredential: true,
            status: 'connected',
            rootLocation: `onedrive://${connectionId}/`,
          }),
        ],
        onNavigateLocation,
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();

    expect(root.querySelector('.fm-servers-locations')).toBeNull();
    const item = root.querySelector<HTMLButtonElement>('.fm-cloud-locations .fm-cloud-item');
    if (item === null) throw new Error('OneDrive cloud item missing');
    expect(item.textContent).toContain('Work OneDrive');
    item.click();
    await Promise.resolve();

    expect(onNavigateLocation).toHaveBeenCalledWith({
      providerId: 'onedrive',
      uri: `onedrive://${connectionId}/`,
    });
  });

  it('does not offer an unauthorized OneDrive connection as a Cloud location', () => {
    mount(
      attrs({
        connections: [
          sampleConnection({
            kind: 'oneDrive',
            configuration: { kind: 'oneDrive', accountHint: 'erik@example.test' },
            hasCredential: false,
            status: 'authenticationRequired',
            rootLocation: 'onedrive://11111111-1111-4111-8111-111111111111/',
          }),
        ],
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();

    expect(root.querySelector('.fm-cloud-locations')).toBeNull();
    expect(root.querySelector('.fm-servers-locations')).toBeNull();
  });

  it('does not render a close button over the favourites menu scrollbar', () => {
    mount(
      attrs({
        systemLocations: [
          {
            name: 'Example Drive',
            kind: 'cloud',
            location: { providerId: 'local', uri: 'file:///Users/example/Cloud' },
          },
        ],
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();

    const menu = root.querySelector<HTMLElement>('.fm-favourites-menu');
    expect(menu).not.toBeNull();
    expect(root.querySelector('.fm-favourites-close')).toBeNull();
    expect(root.querySelector('.fm-favourites-menu-header')).toBeNull();
  });

  it.each(['Enter', 'double-click'] as const)(
    'keeps %s on a discovered location inside the favourites menu',
    async (activation) => {
      const location = { providerId: 'local', uri: 'file:///Users/example/OneDrive' } as const;
      const onNavigateLocation = vi.fn();
      const onOpenEntry = vi.fn();
      mount(
        attrs({
          systemLocations: [{ name: 'OneDrive', kind: 'cloud', location }],
          cursorIndex: 0,
          onNavigateLocation,
          onOpenEntry,
        }),
      );
      root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
      m.redraw.sync();
      const item = root.querySelector<HTMLButtonElement>('.fm-cloud-locations [role="menuitem"]');

      if (activation === 'Enter') {
        item?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
        item?.click();
      } else {
        item?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
        item?.click();
      }
      await Promise.resolve();

      expect(onNavigateLocation).toHaveBeenCalledWith(location);
      expect(onOpenEntry).not.toHaveBeenCalled();
    },
  );

  it('shows network volumes separately and keeps disappeared shares recoverable', () => {
    const location = { providerId: 'local', uri: 'file:///Volumes/Team%20Files' };
    mount(
      attrs({
        systemLocations: [
          {
            name: 'Team Files',
            kind: 'network',
            location,
            protocol: 'smb',
            server: 'files.example.test',
            share: 'team',
            readOnly: true,
          },
        ],
        unavailableLocations: new Set(['local:file:///Volumes/Team%20Files']),
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-network-locations strong')?.textContent).toBe('Network');
    const share = root.querySelector<HTMLButtonElement>('.fm-network-locations [role="menuitem"]');
    expect(share?.textContent).toContain('Team Files (unavailable)');
    expect(share?.disabled).toBe(false);
  });

  it('shows discovered volumes above Servers/Cloud/Network and navigates on click', async () => {
    const onNavigateLocation = vi.fn();
    const location = { providerId: 'local', uri: 'file:///' };
    mount(
      attrs({
        volumes: [{ name: 'Macintosh HD', location }],
        onNavigateLocation,
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-volumes-locations strong')?.textContent).toBe('Volumes');
    root.querySelector<HTMLButtonElement>('.fm-volumes-locations [role="menuitem"]')?.click();
    await Promise.resolve();

    expect(onNavigateLocation).toHaveBeenCalledWith(location);
  });

  describe('discovered network hosts (task 0541)', () => {
    const nas = {
      host: 'nas.local',
      name: 'Living room NAS',
      services: [
        {
          instance: 'Living room NAS',
          kind: 'sftp' as const,
          port: 2222,
          txt: {},
          prefill: {
            protocol: 'sftp' as const,
            host: 'nas.local',
            port: 2222,
            path: '/',
            tls: false,
          },
        },
        { instance: 'Living room NAS', kind: 'smb' as const, port: 445, txt: {} },
      ],
    };

    function openFavourites(): void {
      root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
      m.redraw.sync();
    }

    it('lists each service of a host and starts a connection from an SFTP one', () => {
      const onOpenDiscoveredService = vi.fn();
      const onMountDiscoveredHost = vi.fn();
      mount(
        attrs({
          networkHosts: { available: true, enabled: true, hosts: [nas] },
          onOpenDiscoveredService,
          onMountDiscoveredHost,
        }),
      );
      openFavourites();
      const buttons = [...root.querySelectorAll<HTMLButtonElement>('.fm-discovered-hosts button')];
      expect(buttons.map((button) => button.textContent)).toEqual([
        'Living room NAS · SFTP',
        'Living room NAS · SMB',
      ]);
      buttons[0]?.click();
      expect(onOpenDiscoveredService).toHaveBeenCalledWith(nas.services[0]?.prefill);
      buttons[1]?.click();
      expect(onMountDiscoveredHost).toHaveBeenCalledWith('nas.local');
    });

    it('says nothing is found yet while discovery is on, and shows nothing while it is off', () => {
      mount(attrs({ networkHosts: { available: true, enabled: true, hosts: [] } }));
      openFavourites();
      expect(root.querySelector('.fm-discovered-hosts')?.textContent).toContain(
        'No servers found yet.',
      );
      mount(attrs({ networkHosts: { available: true, enabled: false, hosts: [nas] } }));
      openFavourites();
      expect(root.querySelector('.fm-discovered-hosts')).toBeNull();
      mount(attrs({ networkHosts: { available: false, enabled: true, hosts: [] } }));
      openFavourites();
      expect(root.querySelector('.fm-discovered-hosts')).toBeNull();
    });
  });

  it('omits the Volumes section when there are no discovered volumes', () => {
    mount(attrs({ volumes: [] }));
    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-volumes-locations')).toBeNull();
  });

  it('labels an unavailable volume without omitting it', () => {
    const location = { providerId: 'local', uri: 'file:///Volumes/Backup' };
    mount(
      attrs({
        volumes: [{ name: 'Backup Drive', location }],
        unavailableLocations: new Set(['local:file:///Volumes/Backup']),
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    const item = root.querySelector<HTMLButtonElement>('.fm-volumes-locations [role="menuitem"]');
    expect(item?.textContent).toBe('Backup Drive (unavailable)');
  });

  it('shows a recoverable volumes discovery state', () => {
    const onRetryVolumes = vi.fn();
    mount(attrs({ volumesError: 'offline', onRetryVolumes }));
    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-volumes-locations-error button')?.click();
    expect(onRetryVolumes).toHaveBeenCalledOnce();
  });

  it('shows a recoverable cloud discovery state', () => {
    const onRetrySystemLocations = vi.fn();
    mount(attrs({ systemLocationsError: 'offline', onRetrySystemLocations }));
    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-cloud-locations-error button')?.click();
    expect(onRetrySystemLocations).toHaveBeenCalledOnce();
  });

  it('opens an SSH server from the Servers section at the platform-neutral root', async () => {
    const onNavigateLocation = vi.fn();
    mount(
      attrs({
        connections: [sampleConnection({ id: 'server-1', name: 'Spark', status: 'connected' })],
        onNavigateLocation,
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-servers-locations .fm-server-item')?.click();
    await Promise.resolve();

    expect(onNavigateLocation).toHaveBeenCalledWith({
      providerId: 'sftp',
      uri: 'sftp://server-1/',
    });
  });

  it('opens an SSH server at its configured startPath override', async () => {
    const onNavigateLocation = vi.fn();
    mount(
      attrs({
        connections: [
          sampleConnection({
            id: 'server-1',
            name: 'Spark',
            status: 'connected',
            configuration: {
              kind: 'ssh',
              host: 'example.test',
              port: 22,
              username: 'erik',
              startPath: '/srv/spark',
              authentication: 'password',
              hostKeyPolicy: 'promptOnFirstUse',
              keepaliveSeconds: null,
            },
          }),
        ],
        onNavigateLocation,
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-servers-locations .fm-server-item')?.click();
    await Promise.resolve();

    expect(onNavigateLocation).toHaveBeenCalledWith({
      providerId: 'sftp',
      uri: 'sftp://server-1/srv/spark',
    });
  });

  it('shows a connected server indicator when a tab is currently open on that SFTP connection', () => {
    mount(
      attrs({
        tabs: [
          {
            id: 'tab-1' as TabId,
            title: 'Spark',
            path: '/home/tno',
            locationUri: 'sftp://server-1/home/tno',
          },
        ],
        connections: [sampleConnection({ id: 'server-1', name: 'Spark', status: 'disconnected' })],
      }),
    );

    root.querySelector<HTMLButtonElement>('.fm-pane-tab-favourites')?.click();
    m.redraw.sync();

    expect(root.querySelector('.fm-servers-locations .fm-server-status')?.textContent).toBe('●');
  });
});

describe('Pane breadcrumbs as drop targets (task 0528)', () => {
  it('drops onto the location a segment stands for', () => {
    const drop = vi.fn();
    const paneAttrs = {
      ...attrs({ path: '/home/erik' }),
      dropTargets: {
        entrySpring: () => undefined,
        tabSpring: () => undefined,
        locationSpring: () => undefined,
        pathLocation: (path: string) => ({ providerId: 'mock', uri: `mock://${path}` }),
        over: () => true,
        drop,
        tabOver: () => false,
        tabDrop: () => undefined,
      },
    } satisfies PaneAttrs;
    const container = document.body.appendChild(document.createElement('div'));
    m.mount(container, { view: () => m(Pane, paneAttrs) });

    const segment = [...container.querySelectorAll('.fm-breadcrumb-segment')][1] as HTMLElement;
    const event = new Event('drop', { bubbles: true, cancelable: true });
    segment.dispatchEvent(event);

    expect(drop).toHaveBeenCalledWith({ providerId: 'mock', uri: 'mock:///home' }, event);
    m.mount(container, null);
    container.remove();
  });
});
