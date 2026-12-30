import m, { type FactoryComponent, type Vnode, type VnodeDOM } from 'mithril';
import { IconButton } from 'mithril-materialized';
import { technicalTextInputAttrs } from '../../a11y/technical-text-input';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { closeAllMenus, registerMenus } from '../../components/menu-coordinator';
import {
  arrowsSortIcon,
  favouriteStarFilledIcon,
  favouriteStarIcon,
  gridDotsIcon,
  listIcon,
  photoIcon,
  plugIcon,
  plusIcon,
  refreshIcon,
  searchIcon,
} from '../../components/tabler-icons';
import { actionTooltip, tooltip } from '../../components/tooltip';
import { t } from '../../i18n';
import type { TagSummary } from '../../models/file-tags';
import { toast } from '../../utilities/toast';
import { finderTagColorSwatch } from '../directory-table/finder-tag-colors';
import { vaultFolderOf, vaultNameOf } from '../encrypted-folders/vault-names';
import {
  remoteArchiveOf,
  remoteLocationFromUri,
  remoteSchemeOf,
} from '../navigation/archive-location';
import type { ActiveSourceState } from '../operations/operation-state';
import { documentSummaryActionKey } from '../preview/document-summary-support';
import { pdfImageProvenance, pdfPageRenderProvenance } from '../semantic/evidence-provenance';
import type { PaneDropTargets } from '../workspace/pane-drop-targets';
import { createPaneDropZones } from './pane-drop-zones';

/** Renders an icon-only toggle button matching `IconButton`'s `.btn-flat.btn-icon` styling, but
 * without mithril-materialized's `waves-effect` ripple, which isn't needed for a plain toggle
 * trigger. */
function toggleIconButton(
  attrs: {
    className: string;
    'aria-label': string;
    'aria-haspopup'?: string;
    'aria-expanded'?: string;
    'aria-pressed'?: string;
    onclick: () => void;
  },
  icon: m.Children,
): m.Vnode {
  return m(
    `button.btn-flat.btn-icon.${attrs.className}`,
    {
      type: 'button',
      'aria-label': attrs['aria-label'],
      'aria-haspopup': attrs['aria-haspopup'],
      'aria-expanded': attrs['aria-expanded'],
      'aria-pressed': attrs['aria-pressed'],
      onclick: attrs.onclick,
    },
    icon,
  );
}

import {
  dispatchKeybinding,
  hasPrimaryModifier,
  type KeybindingRuntime,
} from '../../keybindings/dispatcher';
import type {
  ActionDescriptor,
  ArchiveScan,
  Connection,
  EntryId,
  EntrySummary,
  FavouriteLocation,
  LoadingState,
  Location,
  NetworkConnectionPrefill,
  NetworkHosts,
  NetworkServiceKind,
  PaneId,
  SavedSearch,
  SortDescriptor,
  SystemLocation,
  TabId,
  Volume,
  VolumeCapacity,
} from '../../models';
import {
  connectionForLocation,
  connectionStatusGlyph,
  connectionStatusLabel,
  isBrowsable,
  remoteRootLocation,
} from '../connections/connections-model';
import { cullingBadges } from '../culling/culling-badges';
import { type CullingKeyContext, handleCullingKey, selectedPhotos } from '../culling/culling-keys';
import { cullingToolbar } from '../culling/culling-toolbar';
import type { PaneCulling } from '../culling/pane-culling';
import {
  DirectoryGrid,
  type FolderThumbnailStyle,
  type GridIconSize,
} from '../directory-table/directory-grid';
import {
  type ColumnWidthEntry,
  type CursorClickModifiers,
  type DirectoryColumnDescriptor,
  DirectoryTable,
  entryArraySource,
} from '../directory-table/directory-table';
import type { FileTagsLoader } from '../directory-table/file-tags-loader';
import type { FinderTagsLoader } from '../directory-table/finder-tags-loader';
import type { NativeIconLoader } from '../directory-table/native-icon-loader';
import {
  displayStepOffset,
  type TimelineAxis,
  type TimelineGranularity,
  timelineOrder,
} from '../directory-table/photo-grouping';
import {
  DEFAULT_PHOTOS_VIEW,
  isPhotoEntry,
  type PhotosRowsRef,
  type PhotosViewState,
  photosDisplayOrder,
  photosRowMove,
} from '../directory-table/photos-layout';
import type { GridPictureInfo } from '../directory-table/picture-info';
import { pictureTooltip } from '../directory-table/picture-tooltip';
import type { ThumbnailLoader, ThumbnailViewport } from '../directory-table/thumbnail-loader';
import type { DropEventState, DropModifiers } from '../drag-drop/drag-drop';
import { type EntryFormatSettings, formatEntrySize } from '../entry-formatting/entry-formatting';
import { isRestorableRecentLocation, truncateLocationForDisplay } from '../favourites/favourites';
import { GitBranchControl, type GitBranchControlAttrs } from '../git/git-branch-control';
import { parentLocation } from '../navigation/navigation';
import { activeCriteriaIds } from '../quick-filter/advanced-filter';
import { type AdvancedFilterAttrs, AdvancedFilterBar } from '../quick-filter/advanced-filter-bar';
import { matchesGlobMask, type QuickFilterMatchMode } from '../quick-filter/quick-filter';
import { QuickFilterInput } from '../quick-filter/quick-filter-input';
import type { SearchPresentation } from '../search/search-presentation';
import { exportSemanticEvaluationCases, recordSemanticFeedback } from '../search/semantic-feedback';
import type { SelectionPlatform } from '../selection/keybindings';
import type { SelectionAction } from '../selection/selection';
import {
  mediaDescription,
  mediaKind,
  mediaLabel,
  mediaModifiedLabel,
} from '../semantic/media-evidence';
import {
  type BreadcrumbSegment,
  BreadcrumbTrail,
  breadcrumbSegments,
  childPath,
  searchResultTitle,
} from './breadcrumb-view';
import { formatListingSummary, sizeLabel } from './pane-status-summary';
import { isParentEntry } from './parent-entry';
import { normalizeTypedPath } from './path-input';
import { createRenameEditingController, findRenameCollision } from './rename-edit-controller';
import type { PaneTab } from './tab-strip';
import { TabStrip } from './tab-strip';
import { createTypeaheadController } from './typeahead-controller';
import './pane.css';
import { formatNumber } from '../../i18n/format';

export type { BreadcrumbSegment } from './breadcrumb-view';
export { breadcrumbSegments, searchResultTitle } from './breadcrumb-view';
export type { PaneTab } from './tab-strip';

// ── Sub-object interfaces ──────────────────────────────────────────────────────

/** Favourites-menu data — all fields optional since menus may be fully or partially unavailable. */
export interface FavouritesAttrs {
  readonly location?: Location | undefined;
  readonly defaultLabel?: string | undefined;
  readonly currentLocationIsSavedSearch?: boolean | undefined;
  readonly favouriteLocations?: readonly FavouriteLocation[] | undefined;
  readonly recentLocations?: readonly Location[] | undefined;
  readonly savedSearches?: readonly SavedSearch[] | undefined;
  readonly volumes?: readonly Volume[] | undefined;
  readonly volumesError?: string | undefined;
  readonly onRetryVolumes?: (() => void | Promise<void>) | undefined;
  readonly onEjectVolume?: ((volume: Volume) => void | Promise<void>) | undefined;
  readonly systemLocations?: readonly SystemLocation[] | undefined;
  readonly systemLocationsError?: string | undefined;
  readonly onRetrySystemLocations?: (() => void | Promise<void>) | undefined;
  readonly networkHosts?: NetworkHosts | undefined;
  readonly onOpenDiscoveredService?: ((prefill: NetworkConnectionPrefill) => void) | undefined;
  readonly onMountDiscoveredHost?: ((host: string) => void) | undefined;
  readonly connections?: readonly Connection[] | undefined;
  readonly onManageConnections?: (() => void) | undefined;
  readonly onOpenSavedSearch?: ((saved: SavedSearch) => void) | undefined;
  /** Procyon colour tags with their counts, listed as virtual folders (task 0330). */
  readonly tagSummary?: readonly TagSummary[] | undefined;
  readonly onOpenTag?: ((tagId: string) => void) | undefined;
  readonly onRefreshConnections?: (() => void | Promise<void>) | undefined;
  readonly unavailableLocations?: ReadonlySet<string> | undefined;
  readonly onNavigateLocation?: ((location: Location) => void | Promise<void>) | undefined;
  readonly onAddFavourite?:
    | ((label: string, location: Location) => void | Promise<void>)
    | undefined;
  readonly onDeleteFavourite?: ((location: Location) => void | Promise<void>) | undefined;
  readonly onReorderFavourites?: ((from: number, to: number) => void | Promise<void>) | undefined;
}

/** Quick-filter bar state and callbacks. */
export interface FilterAttrs {
  /** Structured filter state (task 0169); absent where the host offers no advanced mode. */
  readonly advanced?: AdvancedFilterAttrs;
  readonly filterOpen: boolean;
  readonly filterQuery: string;
  readonly onFilterQueryChange: (query: string) => void;
  readonly onFilterCommit: () => void;
  readonly onFilterClose: () => void;
  /** Recursive "this folder + subfolders" scope toggle (task 0310); absent where unavailable. */
  readonly scope?: {
    readonly recursive: boolean;
    readonly onToggle: () => void;
  };
  /** App-wide fuzzy/contains match mode (task 0314). */
  readonly matchMode: QuickFilterMatchMode;
  /** Task 0314: flips the global match mode. */
  readonly onToggleMatchMode: () => void;
}

/** Backend-reported directory totals used by the status bar. */
export interface DirectorySummaryAttrs {
  readonly hasMore?: boolean | undefined;
  readonly totalEntryCount: number;
  readonly totalKnownEntries?: number | undefined;
  readonly totalKnownSize?: number | undefined;
  readonly totalKnownFileCount?: number | undefined;
  /** Backing volume's total/available capacity, when known (task 0096). */
  readonly volumeCapacity?: VolumeCapacity | undefined;
  readonly hiddenSelectedCount: number;
  /** The folder's git branch control; absent outside a git working tree (task 0331). */
  readonly git?: GitBranchControlAttrs | undefined;
}

/** Sort, format and column configuration passed through to the directory table. */
export interface TableConfigAttrs {
  readonly sortLabel: string;
  readonly sort: readonly SortDescriptor[];
  readonly formatSettings?: EntryFormatSettings | undefined;
  readonly pluginColumns?: readonly DirectoryColumnDescriptor[] | undefined;
  /** Restricts non-mandatory columns to this set; see `DirectoryTableAttrs.visibleColumnIds`. */
  readonly visibleColumnIds?: ReadonlySet<string> | undefined;
  /** Shows the Git-status column; hidden unless enabled and the directory is inside a git repo. */
  readonly showGitStatusColumn?: boolean | undefined;
  /** Shows non-selectable parent-folder group rows in the table. */
  readonly groupByParent?: boolean | undefined;
  /** Shows collapsible extension group rows instead (the document hub, task 0357). */
  readonly groupByExtension?: boolean | undefined;
  readonly homeDirectory?: string | undefined;
  readonly nativeIconLoader?: NativeIconLoader | undefined;
  readonly thumbnailLoader?: ThumbnailLoader | undefined;
  readonly pictureInfo?: GridPictureInfo | undefined;
  readonly finderTagsLoader?: FinderTagsLoader | undefined;
  readonly fileTagsLoader?: FileTagsLoader | undefined;
  /** Table vs. thumbnail grid (task 0134). Defaults to `'table'`. */
  readonly viewMode?: 'table' | 'grid' | undefined;
  /** Grid tile size; only meaningful while `viewMode` is `'grid'`. Defaults to `'medium'`. */
  readonly iconSize?: GridIconSize | undefined;
  readonly onViewModeChange?:
    | ((viewMode: 'table' | 'grid', iconSize: GridIconSize) => void)
    | undefined;
  /** The justified Photos view of this tab (task 0450); `undefined` while it is not showing. Only
   * applies while `viewMode` is `'grid'`. */
  readonly photos?: PhotosViewState | undefined;
  readonly onPhotosChange?: ((next: PhotosViewState | undefined) => void) | undefined;
  /** Opens an image or video in the gallery lightbox (Space in the Photos view). */
  readonly onOpenLightbox?: ((entry: EntrySummary) => void) | undefined;
  /** Culling of the tab's photos (task 0518); only in the grid and Photos view. */
  readonly culling?: PaneCulling | undefined;
  /** How folders with cover art are drawn in the grid (task 0346). Defaults to `'off'`. */
  readonly folderThumbnails?: FolderThumbnailStyle | undefined;
  readonly onFolderThumbnailsChange?: ((style: FolderThumbnailStyle) => void) | undefined;
  /** This folder's view was restored from a remembered choice (task 0270). */
  readonly viewRemembered?: boolean | undefined;
  /** Drops the remembered view of this folder. */
  readonly onForgetView?: (() => void) | undefined;
  readonly columnWidths?: readonly ColumnWidthEntry[] | undefined;
  readonly onColumnWidthChange?: ((columnId: string, width: number) => void) | undefined;
}

/** Path navigation callbacks and history state. */
export interface PaneNavigationAttrs {
  readonly onNavigate: (path: string) => void | Promise<void>;
  /** Names of the directories directly inside `path`; enables the breadcrumb separator menu. */
  readonly onListSubfolders?: (path: string) => Promise<readonly string[]>;
  readonly onBack: () => void | Promise<void>;
  readonly onForward: () => void | Promise<void>;
  readonly onParent: () => void | Promise<void>;
  readonly canNavigateBack: boolean;
  readonly canNavigateForward: boolean;
}

/** Inputs for the presentation-only pane surface (39 properties, < 40). */
export interface PaneRenameRequest {
  readonly revision: number;
  readonly entryIds: readonly EntryId[];
}

const SERVICE_LABELS: Readonly<Record<NetworkServiceKind, string>> = {
  smb: 'SMB',
  sftp: 'SFTP',
  ssh: 'SSH',
  webDav: 'WebDAV',
  webDavTls: 'WebDAV (TLS)',
  afp: 'AFP',
  nfs: 'NFS',
};

/** The servers found on the local network (task 0541): SFTP and WebDAV start a new connection,
 * SMB opens through the operating system; AFP, NFS and plain SSH are listed for information. */
function renderDiscoveredHosts(favourites: FavouritesAttrs): Vnode | undefined {
  const discovered = favourites.networkHosts;
  if (discovered === undefined || !discovered.available || !discovered.enabled) return undefined;
  return m('.fm-favourites-recents.fm-discovered-hosts', [
    m('strong', t('pane', 'network')),
    discovered.hosts.length === 0
      ? m('.fm-field-help', t('pane', 'networkNoServers'))
      : discovered.hosts.map((host) =>
          m(
            '.fm-discovered-host',
            { key: host.host },
            host.services.map((service) =>
              m(
                'button',
                {
                  type: 'button',
                  role: 'menuitem',
                  title: `${host.host}${service.port === undefined ? '' : `:${service.port}`}`,
                  disabled: service.prefill === undefined && service.kind !== 'smb',
                  onclick: () => {
                    if (service.prefill !== undefined) {
                      favourites.onOpenDiscoveredService?.(service.prefill);
                    } else if (service.kind === 'smb') {
                      favourites.onMountDiscoveredHost?.(host.host);
                    }
                  },
                },
                `${host.name} · ${SERVICE_LABELS[service.kind]}`,
              ),
            ),
          ),
        ),
  ]);
}

export interface PaneAttrs {
  /** Cmd+click on a row: types the entry's path into the terminal (task 0333). */
  readonly onInsertEntryPath?: ((entry: EntrySummary) => void) | undefined;
  // Location display (4)
  readonly path: string;
  readonly locationUri?: string;
  /** Replaces the navigable path segments, e.g. "Collection basket" for the virtual basket. */
  readonly breadcrumbLabel?: string;
  readonly tabTitle: string;
  readonly searchPresentation?: SearchPresentation;
  /** Re-runs the saved request for this search result tab. */
  readonly onRefreshSearch?: () => void;
  // Tab strip kept flat — primary identity controls (8)
  readonly paneId: PaneId;
  readonly tabs: readonly PaneTab[];
  readonly activeTabId: TabId;
  readonly onSelectTab: (tabId: TabId) => void;
  readonly onCloseTab: (tabId: TabId) => void;
  readonly onNewTab: () => void;
  readonly onMoveTab: (
    sourcePaneId: PaneId,
    tabId: TabId,
    targetPaneId: PaneId,
    targetIndex: number,
  ) => void;
  readonly onTabDragOver?: ((tabId: TabId, event: DropEventState) => boolean) | undefined;
  readonly onTabDrop?: ((tabId: TabId, event: DropEventState) => void) | undefined;
  readonly dropTargets?: PaneDropTargets | undefined;
  // Sub-objects (5)
  readonly favourites: FavouritesAttrs;
  readonly tableConfig: TableConfigAttrs;
  readonly directorySummary: DirectorySummaryAttrs;
  readonly filter: FilterAttrs;
  readonly navigation: PaneNavigationAttrs;
  // Directory data (6)
  readonly state: LoadingState;
  /** A file of the shown remote archive is being read through to. */
  readonly readingArchive?: readonly ArchiveScan[] | undefined;
  readonly onCancelReading?: (() => void | Promise<void>) | undefined;
  readonly entries: readonly EntrySummary[];
  readonly selectedEntryIds: ReadonlySet<EntryId>;
  readonly cutEntryIds: ReadonlySet<EntryId>;
  readonly activeSourceStates?: ReadonlyMap<string, ActiveSourceState>;
  readonly active: boolean;
  readonly cursorIndex?: number;
  readonly contextTargetEntryId?: EntryId;
  // Keyboard / action dispatch (4)
  readonly platform: SelectionPlatform;
  readonly keybindingRuntime?: KeybindingRuntime;
  readonly actions?: readonly ActionDescriptor[];
  readonly keybindingOverrides?: Readonly<Record<string, string>>;
  // Entry operations (8)
  readonly onOpenEntry: (
    entry: EntrySummary,
    evidenceQuery?: string,
    initialPage?: number,
  ) => void | Promise<void>;
  readonly onDocumentSummary?: (entry: EntrySummary) => void;
  /** Opens search-only knowledge search scoped to this semantic result set (task 0206). */
  readonly onSearchKnowledge?: () => void;
  readonly onSelectionAction: (action: SelectionAction) => void;
  readonly onRetry: () => void | Promise<void>;
  /** Gives up on a listing that is reading a whole remote archive. */
  readonly onCancelLoading?: (() => void | Promise<void>) | undefined;
  readonly onLoadNextPage: () => void | Promise<void>;
  readonly onSortChange: (sort: readonly SortDescriptor[]) => void;
  readonly onRename: (entry: EntrySummary, name: string) => void | Promise<void>;
  readonly onMultiRename?: (entries: readonly EntrySummary[]) => void;
  /** A new revision starts the F2 rename flow from outside the pane (context menu, palette). */
  readonly renameRequest?: PaneRenameRequest;
  /** A new revision opens the breadcrumb path editor from outside the pane (Cmd/Ctrl+L, palette). */
  readonly locationEditRequest?: number;
  readonly onContextMenu: (entries: readonly EntrySummary[], x: number, y: number) => void;
  // Drag/drop into the directory table (3)
  readonly onDragStart?: (entries: readonly EntrySummary[], event: DragEvent) => void;
  readonly onDragOver?: (entry: EntrySummary | undefined, event: DropEventState) => boolean;
  readonly onDrop?: (entry: EntrySummary | undefined, event: DropEventState) => void;
  readonly onPointerDragStart?: (entries: readonly EntrySummary[], event: DropModifiers) => void;
  readonly onPointerDragOut?: (entries: readonly EntrySummary[]) => void | Promise<void>;
  readonly onPointerDragCancel?: () => void;
  readonly pointerDragEffect?: (event: DropModifiers) => 'copy' | 'move';
  /** When set, replaces the entire directory-listing surface (task 0088). */
  readonly viewerContent?: m.Children;
  /** The viewer renders the new-tab and favourites buttons in its own header, not the tab strip. */
  readonly viewerOwnsTabActions?: boolean;
}

// ── Helpers ────────────────────────────────────────────────────────────────────

function defaultFavouriteLabel(path: string): string {
  const segments = path
    .replace(/[\\/]+$/, '')
    .split(/[\\/]/)
    .filter(Boolean);
  return segments.at(-1) ?? path;
}

function isEditableTarget(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLSelectElement ||
    (target instanceof HTMLElement && target.isContentEditable)
  );
}

function isAcceptedPath(path: string): boolean {
  return (
    path === '~' ||
    path.startsWith('~/') ||
    path.startsWith('/') ||
    path.startsWith('\\\\') ||
    /^[A-Za-z]:[\\/]/.test(path) ||
    remoteLocationFromUri(path) !== undefined ||
    // `%TEMP%\x`: the host expands the variable before the path is resolved.
    /^%[^%\\/=]+%/.test(path)
  );
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : t('pane', 'unableToOpenPath');
}

function selectedSize(
  entries: readonly EntrySummary[],
  selectedEntryIds: ReadonlySet<EntryId>,
): number {
  return entries.reduce(
    (total, entry) => total + (selectedEntryIds.has(entry.id) ? (entry.size ?? 0) : 0),
    0,
  );
}

function volumeCapacityLabel(capacity: VolumeCapacity): string | undefined {
  if (capacity.totalBytes <= 0) return undefined;
  const percentAvailable = Math.round((capacity.availableBytes / capacity.totalBytes) * 100);
  return t('pane', 'availableCapacity', {
    size: sizeLabel(capacity.availableBytes),
    percent: percentAvailable,
  });
}

function listingSummary(entries: readonly EntrySummary[]): string {
  let fileCount = 0;
  let folderCount = 0;
  let totalSize = 0;
  for (const entry of entries) {
    if (entry.kind === 'directory') {
      folderCount += 1;
    } else {
      fileCount += 1;
      totalSize += entry.size ?? 0;
    }
  }
  return formatListingSummary(fileCount, folderCount, totalSize);
}

function locationKey(location: Location): string {
  return `${location.providerId}:${location.uri}`;
}

/** The bare filesystem root ("/") clutters the volumes list without being a useful navigation
 * target - unlike a named boot volume (e.g. "Macintosh HD") that happens to also mount at "/". */
function isRootVolume(volume: Volume): boolean {
  return volume.name === '/';
}

function canAddCurrentFavourite(favourites: FavouritesAttrs): boolean {
  if (favourites.location === undefined || favourites.onAddFavourite === undefined) return false;
  if (favourites.location.uri.startsWith('archive://')) return false;
  if (
    favourites.location.uri.startsWith('search://') &&
    favourites.currentLocationIsSavedSearch === true
  ) {
    return false;
  }
  const currentKey = locationKey(favourites.location);
  const alreadyFavourite = favourites.favouriteLocations?.some(
    ({ location }) => locationKey(location) === currentKey,
  );
  const permanentCloudLocation = favourites.systemLocations?.some(
    ({ kind, location }) => kind === 'cloud' && locationKey(location) === currentKey,
  );
  const permanentConnectionLocation = favourites.connections?.some(
    (connection) =>
      isBrowsable(connection) && locationKey(remoteRootLocation(connection)) === currentKey,
  );
  return (
    alreadyFavourite !== true &&
    permanentCloudLocation !== true &&
    permanentConnectionLocation !== true
  );
}

function recentLocationDisplayName(
  location: Location,
  connections: readonly Connection[] | undefined,
): string {
  const connection = connectionForLocation(location, connections);
  if (
    connection !== undefined &&
    isBrowsable(connection) &&
    locationKey(remoteRootLocation(connection)) === locationKey(location)
  ) {
    return connection.name;
  }
  return truncateLocationForDisplay(location.uri);
}

function searchScopeLabel(presentation: SearchPresentation | undefined): string | undefined {
  const scope = presentation?.scope;
  if (scope === undefined) return undefined;
  if (scope.kind === 'allEnrolled') return t('search', 'allEnrolledFolders');
  const uri = scope.location.uri;
  const path = uri.startsWith('file://')
    ? decodeURIComponent(new URL(uri).pathname)
    : decodeURIComponent(uri);
  return t('search', 'folderScope', { path });
}

const SemanticMediaPreview: FactoryComponent<{
  entry: EntrySummary;
  loader: ThumbnailLoader;
}> = () => {
  let loader: ThumbnailLoader | undefined;
  let viewport: ThumbnailViewport | undefined;
  return {
    onremove: () => viewport?.dispose(),
    view: ({ attrs }) => {
      if (loader !== attrs.loader) {
        viewport?.dispose();
        loader = attrs.loader;
        viewport = loader.createViewport();
      }
      viewport?.beginFrame();
      const src = viewport?.thumbnailDataUri(attrs.entry, 'medium');
      viewport?.endFrame();
      return m(
        'span.fm-semantic-media-preview',
        src === undefined
          ? undefined
          : m('img.fm-semantic-media-thumbnail', { src, alt: '', 'aria-hidden': 'true' }),
      );
    },
  };
};

function archiveScanBanner(attrs: PaneAttrs): m.Children {
  const listing = attrs.state.type === 'loading' ? attrs.state.scan : undefined;
  const scans = listing === undefined ? (attrs.readingArchive ?? []) : [listing];
  if (scans.length === 0) return undefined;
  const size = (bytes: number) =>
    formatEntrySize({ size: bytes, kind: 'file' }, attrs.tableConfig.formatSettings);
  const sum = (pick: (scan: ArchiveScan) => number) =>
    size(scans.reduce((total, scan) => total + pick(scan), 0));
  const sizes = { read: sum((scan) => scan.bytesRead), total: sum((scan) => scan.totalBytes) };
  const cancel = listing === undefined ? attrs.onCancelReading : attrs.onCancelLoading;
  return m('.fm-archive-scan', { role: 'status' }, [
    m(
      'span',
      listing === undefined
        ? t('table', 'readingArchive', sizes)
        : t('table', 'downloadingArchive', sizes),
    ),
    cancel === undefined
      ? undefined
      : m('button', { type: 'button', onclick: () => void cancel() }, t('button', 'cancel')),
  ]);
}

function semanticEvidencePanel(attrs: PaneAttrs): m.Children {
  const presentation = attrs.searchPresentation;
  const results = presentation?.semanticResults;
  if (results === undefined) return undefined;

  const query = presentation?.term ?? '';
  const selected = results.find((result) =>
    attrs.entries.some(
      (entry) => attrs.selectedEntryIds.has(entry.id) && entry.id === result.entryId,
    ),
  );
  const coverage = (attrs.locationUri ?? attrs.path).startsWith('search://')
    ? undefined
    : presentation?.semanticCoverage;
  const coverageLabel =
    coverage === undefined
      ? undefined
      : t('search', 'semanticCoverage', {
          indexed: coverage.indexed,
          eligible: coverage.eligible,
        });
  if (
    presentation?.conceptSearch &&
    attrs.state.type === 'loaded' &&
    attrs.entries.every((entry) => isParentEntry(entry.id))
  ) {
    return m('.fm-semantic-evidence', { role: 'status' }, [
      m('strong', presentation.label ?? query),
      m('div', t('search', 'noMatches')),
      coverageLabel === undefined ? undefined : m('div', coverageLabel),
    ]);
  }
  if (selected === undefined) {
    return coverageLabel === undefined
      ? undefined
      : m('.fm-semantic-evidence', { role: 'status' }, coverageLabel);
  }

  const entry = attrs.entries.find((candidate) => candidate.id === selected.entryId);
  const evidence = [selected.bestEvidence, ...selected.additionalEvidence];
  const kind = mediaKind(entry?.mimeType);
  const pdfImage =
    entry?.mimeType === 'application/pdf' && selected.bestEvidence.chunkKind === 'pdf_image'
      ? pdfImageProvenance(selected.bestEvidence.provenanceJson)
      : undefined;
  const renderedPage =
    entry?.mimeType === 'application/pdf' && selected.bestEvidence.chunkKind === 'pdf_image'
      ? pdfPageRenderProvenance(selected.bestEvidence.provenanceJson)
      : undefined;
  const mediaAvailable = selected.bestEvidence.available && !selected.bestEvidence.stale;
  const modifiedLabel = mediaModifiedLabel(entry?.modifiedAt);
  return m('.fm-semantic-evidence', [
    coverageLabel === undefined ? undefined : m('div', { role: 'status' }, coverageLabel),
    selected.pdfImagesEnabled
      ? m(
          '.fm-semantic-pdf-image-evidence',
          { role: 'status' },
          selected.pdfImagePageBudget == null
            ? t('semanticLibrary', 'pdfImagesAllPages')
            : t('semanticLibrary', 'pdfImagesPageBudget', {
                pages: selected.pdfImagePageBudget,
              }),
        )
      : undefined,
    (selected.bestEvidence.pdfImageSkippedPages ?? 0) > 0
      ? m(
          '.fm-semantic-pdf-image-evidence',
          { role: 'status' },
          t('semanticLibrary', 'pdfImagesSkippedPages', {
            pages: selected.bestEvidence.pdfImageSkippedPages ?? 0,
          }),
        )
      : undefined,
    m('details', [
      m(
        'summary',
        t('search', 'semanticEvidenceSummary', {
          count: evidence.length,
          score: formatNumber(selected.score, 2),
        }),
      ),
      kind === undefined
        ? renderedPage !== undefined
          ? m(
              '.fm-semantic-pdf-image-evidence',
              t('knowledgeSearch', 'pdfPageRenderResult', renderedPage),
            )
          : pdfImage === undefined
            ? undefined
            : m('.fm-semantic-pdf-image-evidence', t('knowledgeSearch', 'pdfImageResult', pdfImage))
        : m('.fm-semantic-media', [
            kind !== 'audio' &&
            mediaAvailable &&
            entry !== undefined &&
            attrs.tableConfig.thumbnailLoader !== undefined
              ? m(SemanticMediaPreview, {
                  entry,
                  loader: attrs.tableConfig.thumbnailLoader,
                })
              : undefined,
            m('.fm-semantic-media-description', [
              m('strong', mediaLabel(kind)),
              modifiedLabel === undefined ? undefined : m('small', modifiedLabel),
            ]),
          ]),
      evidence.map((item) => {
        const image =
          item.chunkKind === 'pdf_image' && entry?.mimeType === 'application/pdf'
            ? pdfImageProvenance(item.provenanceJson)
            : undefined;
        const rendered =
          item.chunkKind === 'pdf_image' && entry?.mimeType === 'application/pdf'
            ? pdfPageRenderProvenance(item.provenanceJson)
            : undefined;
        return m('.fm-semantic-evidence-item', [
          m(
            'p',
            item.chunkKind === 'pdf_image' && entry?.mimeType === 'application/pdf'
              ? rendered !== undefined
                ? t('knowledgeSearch', 'pdfPageRenderResult', rendered)
                : image === undefined
                  ? t('knowledgeSearch', 'pdfImageEvidence')
                  : t('knowledgeSearch', 'pdfImageCitation', image)
              : kind === undefined
                ? item.excerpt
                : mediaDescription(item.excerpt),
          ),
          m(
            'small',
            [
              item.generated ? t('search', 'semanticGenerated') : undefined,
              item.stale ? t('search', 'semanticStale') : undefined,
              !item.available ? t('search', 'semanticUnavailable') : undefined,
            ]
              .filter((label): label is string => label !== undefined)
              .join(' · '),
          ),
        ]);
      }),
      m('.fm-semantic-evidence-actions', [
        m(
          'button',
          {
            type: 'button',
            disabled: entry === undefined || !selected.bestEvidence.available,
            onclick: () => {
              if (entry !== undefined && selected.bestEvidence.available) {
                if (pdfImage !== undefined || renderedPage !== undefined) {
                  void attrs.onOpenEntry(entry, undefined, (pdfImage ?? renderedPage)?.page);
                } else {
                  void attrs.onOpenEntry(
                    entry,
                    kind === undefined && selected.bestEvidence.chunkKind !== 'pdf_image'
                      ? selected.bestEvidence.excerpt
                      : undefined,
                  );
                }
              }
            },
          },
          kind === undefined
            ? t('search', 'openEvidence')
            : t('search', 'openMedia', { type: mediaLabel(kind).toLowerCase() }),
        ),
        m(
          'button',
          {
            type: 'button',
            disabled: entry === undefined,
            onclick: () => {
              if (entry !== undefined) attrs.onDocumentSummary?.(entry);
            },
          },
          t('documentSummary', documentSummaryActionKey(entry)),
        ),
        m(
          'button',
          {
            type: 'button',
            onclick: () => recordSemanticFeedback(query, selected, true),
          },
          t('search', 'relevant'),
        ),
        m(
          'button',
          {
            type: 'button',
            onclick: () => recordSemanticFeedback(query, selected, false),
          },
          t('search', 'notRelevant'),
        ),
        attrs.onSearchKnowledge === undefined
          ? undefined
          : m(
              'button.fm-semantic-search-knowledge',
              { type: 'button', onclick: () => attrs.onSearchKnowledge?.() },
              t('knowledgeSearch', 'openTitle'),
            ),
        m(
          'button',
          { type: 'button', onclick: exportSemanticEvaluationCases },
          t('search', 'exportEvaluation'),
        ),
      ]),
    ]),
  ]);
}

// ── Component ─────────────────────────────────────────────────────────────────

/** Compact pane containing its single tab, path controls, directory grid, and status. */
const DEFAULT_SELECTION_MASK = '*.*';
/** Last mask used by select/deselect-by-mask, shared by both panes and kept across restarts. */
export const SELECTION_MASK_STORAGE_KEY = 'procyon.selectionMask';

function loadSelectionMask(): string {
  try {
    const stored = localStorage.getItem(SELECTION_MASK_STORAGE_KEY)?.trim();
    return stored === undefined || stored === '' ? DEFAULT_SELECTION_MASK : stored;
  } catch {
    return DEFAULT_SELECTION_MASK;
  }
}

function saveSelectionMask(mask: string): void {
  const trimmed = mask.trim();
  if (trimmed === '') return;
  try {
    localStorage.setItem(SELECTION_MASK_STORAGE_KEY, trimmed);
  } catch {
    // Storage may be unavailable (private mode, quota); remembering the mask is best-effort.
  }
}

/** Actions bound to bare `+`, `-` and `*` characters (task 0090/0128: Total Commander's Numpad keys). */
const NUMPAD_STYLE_ACTIONS = new Set([
  'core.selectByMask',
  'core.deselectByMask',
  'core.invertSelection',
]);

/**
 * Whether a key that matched a Numpad-style selection binding is really just a typed character.
 *
 * Those bindings are the Numpad `+` `-` `*` keys and their Shift forms (for keyboards without a
 * numpad), but a binding matches by character, so the same characters typed on the main row would
 * trigger them too. They must not: a bare main-row `-` is part of a file name, and while a
 * type-to-select prefix is being typed every character, `+` and `_` included, belongs to it.
 */
function isTypedCharacterNotMaskKey(
  actionId: string | undefined,
  event: KeyboardEvent,
  typeaheadActive: boolean,
): boolean {
  if (actionId === undefined || !NUMPAD_STYLE_ACTIONS.has(actionId)) return false;
  if (event.code.startsWith('Numpad')) return false;
  return typeaheadActive || !event.shiftKey;
}

/** The folders leading to `folder`, outermost first. */
function foldersAbove(folder: Location | undefined): readonly Location[] {
  if (folder === undefined) return [];
  const up = parentLocation(folder);
  return up.uri === folder.uri ? [] : [...foldersAbove(up), up];
}

function folderLabel(folder: Location): string {
  const path = decodeURIComponent(new URL(folder.uri).pathname).replace(/\/+$/, '');
  return path.split('/').at(-1) || '/';
}

export const Pane: FactoryComponent<PaneAttrs> = () => {
  let editing = false;
  let draftPath = '';
  let favouritesOpen = false;
  /** Open breadcrumb separator menu: the folder whose subfolders are listed, anchored below the chevron. */
  let subfolderMenu:
    | {
        readonly path: string;
        readonly label: string;
        readonly x: number;
        readonly y: number;
        names: readonly string[] | undefined;
      }
    | undefined;
  let favouriteLabel = '';
  let favouriteError: string | undefined;
  /** True while an add-favourite request is in flight, so a second click before the first
   * request's redraw arrives cannot submit the same location twice. */
  let favouriteSubmitting = false;
  let favouritesPreviousFocus: HTMLElement | undefined;
  let viewMenuOpen = false;
  let sortMenuOpen = false;
  const menuOwner = {};
  /** Shuts every popup of this pane (favourites, view, sort, breadcrumb subfolders). */
  function closePaneMenus(): void {
    // Not `closeFavourites`: that returns focus, which would pull it out of a dialog that just opened.
    favouritesOpen = false;
    favouritesPreviousFocus = undefined;
    viewMenuOpen = false;
    sortMenuOpen = false;
    subfolderMenu = undefined;
  }
  const unregisterMenus = registerMenus(menuOwner, closePaneMenus);
  let latestAttrs: PaneAttrs | undefined;
  /** What was picked up, so a drag-out stays the same after spring-loading left its folder. */
  let pointerDragged: readonly EntrySummary[] = [];
  const dropZones = createPaneDropZones({
    targets: () => latestAttrs?.dropTargets,
    favouritesOpen: () => favouritesOpen,
    openFavourites: () => {
      if (latestAttrs !== undefined) openFavourites(latestAttrs);
      m.redraw();
    },
    closeFavourites: () => {
      closeFavourites();
      m.redraw();
    },
  });
  let selectionMaskCommand: 'selectByMask' | 'deselectByMask' | undefined;
  let selectionMask = DEFAULT_SELECTION_MASK;
  let selectionMaskNeedsFocus = false;
  let photoModeByTab = new Map<TabId, boolean>();
  /** Photo mode's grouping and date per tab (task 0313); a tab with no entry groups by modified day. */
  let timelineByTab = new Map<TabId, { granularity: TimelineGranularity; axis: TimelineAxis }>();
  let typeaheadPath: string | undefined;
  let visibleSearchEntryIndices: readonly number[] | undefined;
  /** The pane's own `section.fm-pane` DOM node - the actual keyboard target (`onkeydown` is bound
   * here, see the view below). Mouse row clicks only ever changed selection *state*; nothing moved
   * real DOM focus here to match, so a keypress immediately after a click could still be racing (or
   * entirely missing) this element's focus depending on whatever had focus beforehand. Captured so
   * `onCursorChange` can call `.focus()` itself instead of relying on incidental browser behaviour. */
  let sectionElement: HTMLElement | undefined;

  /** Latest quick-filter match mode, captured from attrs in the view (the controller is created
   * once at body scope, so it can't read `attrs` directly — task 0314). */
  let currentMatchMode: QuickFilterMatchMode = 'fuzzy';

  const typeaheadCtrl = createTypeaheadController(
    () => m.redraw(),
    () => currentMatchMode,
  );

  /** In photo mode the tiles sit bucket by bucket, not in the pane's sort order, so a cursor key
   * moves along what is on screen: the same step or edge, expressed as an offset in pane order. */
  function photoDisplayMove(
    attrs: PaneAttrs,
    target: { readonly steps: number } | { readonly edge: 'first' | 'last' },
  ): { type: 'moveCursor'; offset: number } | undefined {
    if (attrs.cursorIndex === undefined || attrs.tableConfig.viewMode !== 'grid') {
      return undefined;
    }
    const photos = attrs.tableConfig.photos;
    if (photos !== undefined) {
      // The Photos view hides non-pictures, so the cursor skips them too (task 0450).
      const offset = displayStepOffset(
        photosDisplayOrder(attrs.entries, photos.showOthers),
        attrs.cursorIndex,
        target,
      );
      return offset === undefined ? undefined : { type: 'moveCursor', offset };
    }
    if (photoModeByTab.get(attrs.activeTabId) !== true) return undefined;
    const timeline = timelineByTab.get(attrs.activeTabId);
    const axis = timeline?.axis ?? 'modified';
    const loader = attrs.tableConfig.pictureInfo?.summaryLoader;
    const order = timelineOrder(
      attrs.entries,
      timeline?.granularity ?? 'day',
      axis,
      axis === 'taken' && loader !== undefined
        ? (entry) => loader.summaryFor(entry)?.takenAt
        : undefined,
    );
    const offset = displayStepOffset(order, attrs.cursorIndex, target);
    return offset === undefined ? undefined : { type: 'moveCursor', offset };
  }

  /** What a culling key needs to know about the pane. */
  function cullingKeys(attrs: PaneAttrs, culling: PaneCulling): CullingKeyContext {
    const neighbour = (steps: -1 | 1): EntrySummary | undefined => {
      if (attrs.cursorIndex === undefined) return undefined;
      const offset = photoDisplayMove(attrs, { steps })?.offset ?? steps;
      return attrs.entries[attrs.cursorIndex + offset];
    };
    return {
      culling,
      entries: attrs.entries,
      cursorIndex: attrs.cursorIndex,
      selectedEntryIds: attrs.selectedEntryIds,
      nextEntry: () => neighbour(1),
      previousEntry: () => neighbour(-1),
      moveCursor: (entry) => attrs.onSelectionAction({ type: 'positionCursor', entryId: entry.id }),
    };
  }

  /** Rows of the Photos view as last laid out, shared with the grid (task 0450). */
  const photosRows: PhotosRowsRef = { rows: [], pageRows: 1 };

  /** Photos view: Up/Down move one visual row (nearest picture horizontally), Page Up/Down a screen
   * of rows. Returns whether the key was handled. */
  function movePhotosRows(attrs: PaneAttrs, rows: number): boolean {
    if (attrs.cursorIndex === undefined) return false;
    const target = photosRowMove(photosRows.rows, attrs.cursorIndex, { rows });
    const entry = target === undefined ? undefined : attrs.entries[target];
    if (entry !== undefined) attrs.onSelectionAction({ type: 'positionCursor', entryId: entry.id });
    return true;
  }

  function moveVisibleSearchCursor(
    attrs: PaneAttrs,
    offset: number,
    edge?: 'first' | 'last',
  ): boolean {
    if (visibleSearchEntryIndices === undefined || typeaheadCtrl.prefix !== undefined) return false;
    const indices = visibleSearchEntryIndices;
    const cursor = attrs.cursorIndex ?? -1;
    const nextPosition =
      offset > 0
        ? indices.findIndex((index) => index > cursor)
        : indices.findLastIndex((index) => index < cursor);
    const next =
      edge === 'first'
        ? indices[0]
        : edge === 'last'
          ? indices.at(-1)
          : nextPosition < 0
            ? undefined
            : indices[
                Math.max(
                  0,
                  Math.min(
                    nextPosition + (offset > 0 ? offset - 1 : offset + 1),
                    indices.length - 1,
                  ),
                )
              ];
    const entry = next === undefined ? undefined : attrs.entries[next];
    if (entry !== undefined && next !== cursor) {
      attrs.onSelectionAction({ type: 'positionCursor', entryId: entry.id });
    }
    return true;
  }
  const renameCtrl = createRenameEditingController();
  let renameContext: { readonly path: string; readonly tabId: TabId } | undefined;
  /** Selection just before the current keystroke, for the Numpad `/` "restore" shortcut. */
  let previousSelectionSnapshot: readonly EntryId[] = [];

  function closeSelectionMask(): void {
    selectionMaskCommand = undefined;
    sectionElement?.focus();
  }

  function applySelectionMask(attrs: PaneAttrs): void {
    if (selectionMaskCommand === undefined) return;
    saveSelectionMask(selectionMask);
    attrs.onSelectionAction({
      type: selectionMaskCommand,
      matchingEntryIds: attrs.entries
        .filter(
          (entry) => !isParentEntry(entry.id) && matchesGlobMask(entry.name, selectionMask.trim()),
        )
        .map((entry) => entry.id),
    });
    closeSelectionMask();
  }

  function openFavourites(attrs: PaneAttrs): void {
    closeAllMenus();
    favouritesPreviousFocus = document.activeElement as HTMLElement;
    favouriteLabel = attrs.favourites.defaultLabel ?? defaultFavouriteLabel(attrs.path);
    favouriteError = undefined;
    favouritesOpen = true;
    void attrs.favourites.onRefreshConnections?.();
  }

  function closeFavourites(): void {
    favouritesOpen = false;
    favouritesPreviousFocus?.focus();
    favouritesPreviousFocus = undefined;
  }

  async function navigateFavourite(location: Location, attrs: PaneAttrs): Promise<void> {
    if (renameCtrl.entry !== undefined || attrs.favourites.onNavigateLocation === undefined) return;
    const previousFocus = favouritesPreviousFocus;
    closeFavourites();
    m.redraw();
    try {
      await attrs.favourites.onNavigateLocation(location);
      favouriteError = undefined;
    } catch (error: unknown) {
      favouriteError = errorMessage(error);
      favouritesPreviousFocus = previousFocus;
      favouritesOpen = true;
    }
    m.redraw();
  }

  function addCurrentFavourite(attrs: PaneAttrs): void {
    const { favourites } = attrs;
    if (
      favouriteSubmitting ||
      !canAddCurrentFavourite(favourites) ||
      favourites.location === undefined
    ) {
      return;
    }
    const label =
      favouriteLabel.trim() || favourites.defaultLabel || defaultFavouriteLabel(attrs.path);
    favouriteSubmitting = true;
    Promise.resolve(favourites.onAddFavourite?.(label, favourites.location)).finally(() => {
      favouriteSubmitting = false;
      m.redraw();
    });
    favouriteLabel = '';
  }

  function moveFavouritesFocus(menu: HTMLElement, offset: 1 | -1): void {
    const items = Array.from(
      menu.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)'),
    );
    if (items.length === 0) return;
    const currentIndex = items.indexOf(document.activeElement as HTMLButtonElement);
    const nextIndex =
      currentIndex === -1 ? 0 : (currentIndex + offset + items.length) % items.length;
    items[nextIndex]?.focus();
  }

  function beginRename(attrs: PaneAttrs, targetEntryIds?: readonly EntryId[]): void {
    const targets = targetEntryIds === undefined ? attrs.selectedEntryIds : new Set(targetEntryIds);
    const selectedEntries = attrs.entries.filter(
      (entry) => targets.has(entry.id) && !isParentEntry(entry.id),
    );
    if (selectedEntries.length > 1) {
      attrs.onMultiRename?.(selectedEntries);
      return;
    }
    const entry =
      targetEntryIds !== undefined
        ? selectedEntries[0]
        : attrs.cursorIndex === undefined
          ? undefined
          : attrs.entries[attrs.cursorIndex];
    if (entry === undefined || isParentEntry(entry.id)) return;
    renameCtrl.open(entry);
    renameContext = { path: attrs.path, tabId: attrs.activeTabId };
    m.redraw();
  }

  function cancelRename(): void {
    renameCtrl.cancel();
    renameContext = undefined;
  }

  function closeSubfolderMenu(): void {
    subfolderMenu = undefined;
  }

  async function openSubfolderMenu(
    segment: BreadcrumbSegment,
    anchor: HTMLElement,
    attrs: PaneAttrs,
  ): Promise<void> {
    const list = attrs.navigation.onListSubfolders;
    if (list === undefined || renameCtrl.entry !== undefined) return;
    if (subfolderMenu?.path === segment.path) {
      closeSubfolderMenu();
      return;
    }
    closeAllMenus();
    const rect = anchor.getBoundingClientRect();
    const menu = {
      path: segment.path,
      label: segment.label,
      x: rect.left,
      y: rect.bottom,
      names: undefined as readonly string[] | undefined,
    };
    subfolderMenu = menu;
    m.redraw();
    try {
      menu.names = await list(segment.path);
    } catch {
      menu.names = [];
    }
    m.redraw();
  }

  function beginEditing(path: string): void {
    if (renameCtrl.entry !== undefined) return;
    editing = true;
    draftPath = path;
    m.redraw();
  }

  function cancelEditing(): void {
    editing = false;
    m.redraw();
  }

  async function navigate(rawPath: string, attrs: PaneAttrs, fromEditor: boolean): Promise<void> {
    if (renameCtrl.entry !== undefined) return;
    const path = fromEditor ? normalizeTypedPath(rawPath) : rawPath;
    if (!isAcceptedPath(path)) {
      if (fromEditor) editing = false;
      toast({ text: t('pane', 'unableToOpenPath') });
      m.redraw();
      return;
    }
    try {
      await attrs.navigation.onNavigate(path);
      if (fromEditor) editing = false;
    } catch {
      if (fromEditor) editing = false;
      toast({ text: t('pane', 'unableToOpenPath') });
    }
    m.redraw();
  }

  let renameRequestSeen = false;
  let handledRenameRevision: number | undefined;
  let handledLocationEditRevision: number | undefined;

  return {
    onremove: () => {
      typeaheadCtrl.clearTimer();
      unregisterMenus();
    },
    view: ({ attrs }) => {
      latestAttrs = attrs;
      dropZones.breadcrumbs.reset();
      dropZones.favourites.reset();
      currentMatchMode = attrs.filter.matchMode;
      if (!renameRequestSeen) {
        renameRequestSeen = true;
        handledRenameRevision = attrs.renameRequest?.revision;
        handledLocationEditRevision = attrs.locationEditRequest;
      } else if (
        attrs.renameRequest !== undefined &&
        attrs.renameRequest.revision !== handledRenameRevision
      ) {
        handledRenameRevision = attrs.renameRequest.revision;
        beginRename(attrs, attrs.renameRequest.entryIds);
      }
      if (attrs.locationEditRequest !== handledLocationEditRevision) {
        handledLocationEditRevision = attrs.locationEditRequest;
        if (attrs.locationEditRequest !== undefined && attrs.viewerContent === undefined) {
          beginEditing(attrs.path);
        }
      }
      if (
        renameCtrl.entry !== undefined &&
        (renameContext?.path !== attrs.path || renameContext.tabId !== attrs.activeTabId)
      ) {
        cancelRename();
      }
      if (attrs.viewerContent !== undefined) {
        return m(
          'section.fm-pane.fm-pane-viewer',
          {
            'data-active': String(attrs.active),
            tabindex: -1,
            oncreate: ({ dom }: VnodeDOM) => {
              sectionElement = dom as HTMLElement;
            },
            // Guard against a stale removal firing after a replacement node's `oncreate` (this
            // vnode has no explicit `key`, so a positional diff can create-then-remove rather
            // than patch in place) - an unconditional clear here would wipe the fresh reference
            // and leave clicks unable to grab keyboard focus until a full remount.
            onremove: ({ dom }: VnodeDOM) => {
              if (sectionElement === dom) sectionElement = undefined;
            },
          },
          [
            m(TabStrip, {
              paneId: attrs.paneId,
              tabs: attrs.tabs,
              activeTabId: attrs.activeTabId,
              onSelectTab: attrs.onSelectTab,
              onCloseTab: attrs.onCloseTab,
              onNewTab: attrs.onNewTab,
              onMoveTab: attrs.onMoveTab,
              onTabDragOver: attrs.onTabDragOver,
              onTabDrop: attrs.onTabDrop,
              tabSpring: attrs.dropTargets?.tabSpring,
              favouritesOpen: false,
              onToggleFavourites: () => undefined,
              showActions: attrs.viewerOwnsTabActions !== true,
            }),
            attrs.viewerContent,
          ],
        );
      }
      if (attrs.filter.filterOpen && editing) {
        editing = false;
      }
      const pathChanged = typeaheadPath !== attrs.path;
      if (pathChanged) {
        typeaheadPath = attrs.path;
        closeSubfolderMenu();
        typeaheadCtrl.reset();
        visibleSearchEntryIndices = undefined;
      }
      const activeLocationUri = attrs.locationUri ?? attrs.path;
      const vaultName = vaultNameOf(activeLocationUri);
      const isSearchLocation = activeLocationUri.startsWith('search://');
      const searchScope = isSearchLocation ? searchScopeLabel(attrs.searchPresentation) : undefined;
      // An archive on a server belongs to that server's connection.
      const serverUri = remoteArchiveOf(activeLocationUri)?.file.uri ?? activeLocationUri;
      const remoteScheme = remoteSchemeOf(serverUri);
      const activeConnection = connectionForLocation(
        { providerId: remoteScheme ?? '', uri: serverUri },
        attrs.favourites.connections,
      );
      const connectionRoot =
        activeConnection !== undefined && isBrowsable(activeConnection)
          ? remoteRootLocation(activeConnection)
          : undefined;
      const breadcrumbRoot =
        activeConnection !== undefined && remoteScheme === 'sftp'
          ? { providerId: 'sftp', uri: `sftp://${activeConnection.id}/` }
          : connectionRoot;
      const recentLocations = (attrs.favourites.recentLocations ?? []).filter(
        isRestorableRecentLocation,
      );
      const ordinaryEntries = attrs.entries.filter((entry) => !isParentEntry(entry.id));
      const selectedCount = attrs.selectedEntryIds.size;
      const totalSelectedSize = selectedSize(ordinaryEntries, attrs.selectedEntryIds);
      const { directorySummary: ds } = attrs;
      const parentEntryAdjustment = attrs.entries.length - ordinaryEntries.length;
      const backendTotalEntries =
        ds.totalKnownEntries === undefined
          ? undefined
          : ds.totalKnownEntries - parentEntryAdjustment;
      const backendListingSummary =
        attrs.filter.filterQuery.trim() === '' &&
        ds.totalKnownSize !== undefined &&
        ds.totalKnownFileCount !== undefined &&
        backendTotalEntries !== undefined
          ? formatListingSummary(
              ds.totalKnownFileCount,
              backendTotalEntries - ds.totalKnownFileCount,
              ds.totalKnownSize,
            )
          : undefined;
      const volumeCapacityText =
        ds.volumeCapacity === undefined ? undefined : volumeCapacityLabel(ds.volumeCapacity);

      return m(
        'section.fm-pane',
        {
          'data-active': String(attrs.active),
          tabindex: -1,
          oncreate: ({ dom }: VnodeDOM) => {
            sectionElement = dom as HTMLElement;
          },
          // Guard against a stale removal firing after a replacement node's `oncreate` (this
          // vnode has no explicit `key`, so a positional diff can create-then-remove rather than
          // patch in place) - an unconditional clear here would wipe the fresh reference and
          // leave clicks unable to grab keyboard focus until a full remount.
          onremove: ({ dom }: VnodeDOM) => {
            if (sectionElement === dom) sectionElement = undefined;
          },
          onkeydown: (event: KeyboardEvent) => {
            if (isEditableTarget(event.target)) return;
            if (renameCtrl.entry !== undefined) {
              event.preventDefault();
              return;
            }
            previousSelectionSnapshot = [...attrs.selectedEntryIds];
            if (
              hasPrimaryModifier(event, attrs.platform) &&
              !event.altKey &&
              !event.shiftKey &&
              event.key.toLowerCase() === 'd'
            ) {
              event.preventDefault();
              if (favouritesOpen) closeFavourites();
              else openFavourites(attrs);
              m.redraw();
              return;
            }
            if (
              hasPrimaryModifier(event, attrs.platform) &&
              !event.altKey &&
              !event.shiftKey &&
              event.key.toLowerCase() === 'i'
            ) {
              // Task 0347: show (or hide) the info tooltip of the cursor entry from the keyboard.
              const cursorEntry =
                attrs.cursorIndex === undefined ? undefined : attrs.entries[attrs.cursorIndex];
              const cursorElement = sectionElement?.querySelector<HTMLElement>(
                '.fm-cursor-row, .fm-cursor-tile',
              );
              const anchor = cursorElement?.matches('.fm-cursor-row')
                ? (cursorElement.querySelector<HTMLElement>('[role=gridcell]') ?? cursorElement)
                : cursorElement;
              if (
                cursorEntry !== undefined &&
                anchor !== undefined &&
                anchor !== null &&
                pictureTooltip.toggle(
                  cursorEntry,
                  anchor,
                  attrs.tableConfig.pictureInfo,
                  attrs.tableConfig.thumbnailLoader,
                )
              ) {
                event.preventDefault();
                return;
              }
            }
            if (
              event.key === ' ' &&
              !event.ctrlKey &&
              !event.metaKey &&
              !event.altKey &&
              !event.shiftKey &&
              typeaheadCtrl.prefix === undefined &&
              attrs.tableConfig.viewMode === 'grid' &&
              attrs.tableConfig.photos !== undefined &&
              attrs.tableConfig.onOpenLightbox !== undefined
            ) {
              // Task 0450: Space opens the gallery lightbox at the cursor's picture.
              const cursorEntry =
                attrs.cursorIndex === undefined ? undefined : attrs.entries[attrs.cursorIndex];
              if (cursorEntry !== undefined && isPhotoEntry(cursorEntry)) {
                event.preventDefault();
                attrs.tableConfig.onOpenLightbox(cursorEntry);
                return;
              }
            }
            const culling = attrs.tableConfig.culling;
            if (
              culling !== undefined &&
              attrs.tableConfig.viewMode === 'grid' &&
              typeaheadCtrl.prefix === undefined &&
              visibleSearchEntryIndices === undefined &&
              handleCullingKey(event, cullingKeys(attrs, culling))
            ) {
              return;
            }
            const photosActive =
              attrs.tableConfig.viewMode === 'grid' &&
              attrs.tableConfig.photos !== undefined &&
              typeaheadCtrl.prefix === undefined &&
              visibleSearchEntryIndices === undefined;
            if (
              photosActive &&
              !event.ctrlKey &&
              !event.metaKey &&
              !event.altKey &&
              !event.shiftKey &&
              (event.key === 'ArrowLeft' || event.key === 'ArrowRight')
            ) {
              // Task 0450: Left/Right step one picture, wrapping to the neighbouring row.
              const step = photoDisplayMove(attrs, { steps: event.key === 'ArrowLeft' ? -1 : 1 });
              if (step !== undefined) {
                event.preventDefault();
                attrs.onSelectionAction(step);
                return;
              }
            }
            const typeaheadConsumesSpace =
              event.key === ' ' &&
              typeaheadCtrl.prefix !== undefined &&
              !event.ctrlKey &&
              !event.metaKey &&
              !event.altKey;
            const dispatchedActionId = typeaheadConsumesSpace
              ? undefined
              : dispatchKeybinding(
                  event,
                  {
                    scope: 'table',
                    platform: attrs.platform,
                    runtime: attrs.keybindingRuntime ?? 'browser',
                  },
                  attrs.actions ?? [],
                  attrs.keybindingOverrides ?? {},
                );
            const actionId = isTypedCharacterNotMaskKey(
              dispatchedActionId,
              event,
              typeaheadCtrl.prefix !== undefined,
            )
              ? undefined
              : dispatchedActionId;
            if (actionId === 'core.rename') {
              event.preventDefault();
              beginRename(attrs);
              return;
            }
            if (event.key === 'Escape') {
              event.preventDefault();
              typeaheadCtrl.reset();
              attrs.onSelectionAction({ type: 'clear' });
              m.redraw();
              return;
            }
            if (event.key === 'Backspace' && typeaheadCtrl.prefix !== undefined) {
              event.preventDefault();
              typeaheadCtrl.handleBackspace();
              m.redraw();
              return;
            }
            if (actionId === 'core.focusLocation') {
              event.preventDefault();
              beginEditing(attrs.path);
              return;
            }
            if (photosActive) {
              const rows =
                actionId === 'core.moveCursorUp'
                  ? -1
                  : actionId === 'core.moveCursorDown'
                    ? 1
                    : actionId === 'core.moveCursorPageUp'
                      ? -photosRows.pageRows
                      : actionId === 'core.moveCursorPageDown'
                        ? photosRows.pageRows
                        : undefined;
              if (rows !== undefined && movePhotosRows(attrs, rows)) {
                event.preventDefault();
                return;
              }
            }
            const command =
              actionId === 'core.moveCursorUp'
                ? { type: 'moveCursor' as const, offset: -1 as const }
                : actionId === 'core.moveCursorDown'
                  ? { type: 'moveCursor' as const, offset: 1 as const }
                  : actionId === 'core.moveCursorPageUp'
                    ? { type: 'moveCursorByPage' as const, pages: -1 as const }
                    : actionId === 'core.moveCursorPageDown'
                      ? { type: 'moveCursorByPage' as const, pages: 1 as const }
                      : actionId === 'core.moveCursorFirst'
                        ? { type: 'moveCursorTo' as const, edge: 'first' as const }
                        : actionId === 'core.moveCursorLast'
                          ? { type: 'moveCursorTo' as const, edge: 'last' as const }
                          : actionId === 'core.extendSelectionUp'
                            ? { type: 'extendRange' as const, offset: -1 as const }
                            : actionId === 'core.extendSelectionDown'
                              ? { type: 'extendRange' as const, offset: 1 as const }
                              : actionId === 'core.toggleSelection'
                                ? { type: 'toggleCursorSelection' as const }
                                : actionId === 'core.selectAll'
                                  ? { type: 'selectAll' as const }
                                  : actionId === 'core.invertSelection'
                                    ? { type: 'invert' as const }
                                    : actionId === 'core.selectByMask'
                                      ? { type: 'selectByMask' as const }
                                      : actionId === 'core.deselectByMask'
                                        ? { type: 'deselectByMask' as const }
                                        : actionId === 'core.open' &&
                                            !(event.altKey && event.key.toUpperCase() === 'F3')
                                          ? { type: 'open' as const }
                                          : actionId === 'core.parent'
                                            ? { type: 'parent' as const }
                                            : actionId === 'core.toggleSelectionAndAdvance'
                                              ? { type: 'toggleCursorSelectionAndAdvance' as const }
                                              : actionId === 'core.restoreSelection'
                                                ? { type: 'restoreSelection' as const }
                                                : undefined;
            if (actionId === 'core.switchPane') {
              return;
            }
            if (command?.type === 'open' && attrs.cursorIndex !== undefined) {
              const entry = attrs.entries[attrs.cursorIndex];
              if (entry !== undefined) {
                event.preventDefault();
                void attrs.onOpenEntry(entry);
              }
            } else if (command?.type === 'parent') {
              event.preventDefault();
              void attrs.navigation.onParent();
            } else if (command?.type === 'moveCursor') {
              event.preventDefault();
              if (moveVisibleSearchCursor(attrs, command.offset)) return;
              const cursorEntry =
                attrs.cursorIndex === undefined ? undefined : attrs.entries[attrs.cursorIndex];
              const taResult = typeaheadCtrl.moveWithinMatches(
                attrs.entries,
                cursorEntry,
                command.offset,
                undefined,
                false,
              );
              if (taResult === false) {
                attrs.onSelectionAction(
                  photoDisplayMove(attrs, { steps: command.offset }) ?? command,
                );
              } else if (taResult !== undefined) {
                attrs.onSelectionAction(taResult);
              }
            } else if (command?.type === 'moveCursorByPage') {
              event.preventDefault();
              const offset = command.pages * 10;
              if (moveVisibleSearchCursor(attrs, offset)) return;
              const cursorEntry =
                attrs.cursorIndex === undefined ? undefined : attrs.entries[attrs.cursorIndex];
              const taResult = typeaheadCtrl.moveWithinMatches(
                attrs.entries,
                cursorEntry,
                offset,
                undefined,
                false,
              );
              if (taResult === false) {
                attrs.onSelectionAction(
                  photoDisplayMove(attrs, { steps: offset }) ?? { type: 'moveCursor', offset },
                );
              } else if (taResult !== undefined) {
                attrs.onSelectionAction(taResult);
              }
            } else if (command?.type === 'moveCursorTo') {
              event.preventDefault();
              if (moveVisibleSearchCursor(attrs, 0, command.edge)) return;
              const cursorEntry =
                attrs.cursorIndex === undefined ? undefined : attrs.entries[attrs.cursorIndex];
              const taResult = typeaheadCtrl.moveWithinMatches(
                attrs.entries,
                cursorEntry,
                0,
                command.edge,
                false,
              );
              if (taResult === false) {
                attrs.onSelectionAction(photoDisplayMove(attrs, { edge: command.edge }) ?? command);
              } else if (taResult !== undefined) {
                attrs.onSelectionAction(taResult);
              }
            } else if (command?.type === 'extendRange') {
              event.preventDefault();
              const cursorEntry =
                attrs.cursorIndex === undefined ? undefined : attrs.entries[attrs.cursorIndex];
              const taResult = typeaheadCtrl.moveWithinMatches(
                attrs.entries,
                cursorEntry,
                command.offset,
                undefined,
                true,
              );
              if (taResult === false) {
                attrs.onSelectionAction(command);
              } else if (taResult !== undefined) {
                attrs.onSelectionAction(taResult);
              }
            } else if (command?.type === 'toggleCursorSelection') {
              const entry =
                attrs.cursorIndex === undefined ? undefined : attrs.entries[attrs.cursorIndex];
              if (entry !== undefined && !isParentEntry(entry.id)) {
                event.preventDefault();
                attrs.onSelectionAction({ type: 'toggle', entryId: entry.id });
              }
            } else if (command?.type === 'toggleCursorSelectionAndAdvance') {
              // Insert/Space: toggle the entry under the cursor and move down one row, as a
              // single atomic `toggleAndAdvance` dispatch (Total Commander parity) - not two
              // separate `toggle`/`moveCursor` dispatches, which observably dropped the toggle in
              // practice despite each individually reading fresh selection state.
              const entry =
                attrs.cursorIndex === undefined ? undefined : attrs.entries[attrs.cursorIndex];
              if (entry !== undefined && !isParentEntry(entry.id)) {
                event.preventDefault();
                attrs.onSelectionAction({ type: 'toggleAndAdvance', entryId: entry.id, offset: 1 });
              }
            } else if (command?.type === 'restoreSelection') {
              event.preventDefault();
              attrs.onSelectionAction({ type: 'restore', entryIds: previousSelectionSnapshot });
            } else if (command?.type === 'selectAll') {
              event.preventDefault();
              attrs.onSelectionAction({ type: 'selectAll' });
            } else if (command?.type === 'invert') {
              event.preventDefault();
              attrs.onSelectionAction({ type: 'invert' });
            } else if (command?.type === 'selectByMask' || command?.type === 'deselectByMask') {
              event.preventDefault();
              selectionMaskCommand = command.type;
              selectionMask = loadSelectionMask();
              selectionMaskNeedsFocus = true;
            } else if (event.altKey && event.key === 'ArrowLeft') {
              event.preventDefault();
              void attrs.navigation.onBack();
            } else if (event.altKey && event.key === 'ArrowRight') {
              event.preventDefault();
              void attrs.navigation.onForward();
            } else if (
              event.key.length === 1 &&
              !event.ctrlKey &&
              !event.metaKey &&
              !event.altKey
            ) {
              event.preventDefault();
              const action = typeaheadCtrl.handleChar(
                event.key,
                attrs.entries,
                Date.now(),
                event.shiftKey,
              );
              if (action !== undefined) {
                attrs.onSelectionAction(action);
              }
              if (typeaheadCtrl.prefix !== undefined && attrs.directorySummary.hasMore === true) {
                // Only the entries loaded so far were searched above - a better (or the only)
                // match may exist among the entries not loaded yet. Let the workspace layer
                // background-load the rest of the directory and retry once it's in (task:
                // type-to-select only searching loaded entries).
                attrs.onSelectionAction({
                  type: 'typeaheadPending',
                  prefix: typeaheadCtrl.prefix,
                });
              }
              m.redraw();
            }
          },
          onmouseup: (event: MouseEvent) => {
            if (renameCtrl.entry !== undefined) {
              event.preventDefault();
              return;
            }
            if (event.button === 3) {
              event.preventDefault();
              void attrs.navigation.onBack();
            } else if (event.button === 4) {
              event.preventDefault();
              void attrs.navigation.onForward();
            }
          },
        },
        [
          m(TabStrip, {
            paneId: attrs.paneId,
            tabs: attrs.tabs,
            activeTabId: attrs.activeTabId,
            onSelectTab: (tabId) => {
              if (renameCtrl.entry === undefined) attrs.onSelectTab(tabId);
            },
            onCloseTab: (tabId) => {
              if (renameCtrl.entry === undefined) attrs.onCloseTab(tabId);
            },
            onNewTab: () => {
              if (renameCtrl.entry === undefined) attrs.onNewTab();
            },
            onMoveTab: attrs.onMoveTab,
            onTabDragOver: attrs.onTabDragOver,
            onTabDrop: attrs.onTabDrop,
            tabSpring: attrs.dropTargets?.tabSpring,
            favouritesOpen,
            onToggleFavourites: () => {
              if (renameCtrl.entry !== undefined) return;
              if (favouritesOpen) closeFavourites();
              else openFavourites(attrs);
              m.redraw();
            },
            showActions: false,
          }),
          subfolderMenu !== undefined && [
            m('.fm-favourites-menu-backdrop', {
              onclick: () => {
                closeSubfolderMenu();
                m.redraw();
              },
            }),
            m(
              '.fm-subfolder-menu',
              {
                role: 'menu',
                tabindex: -1,
                'aria-label': t('pane', 'subfolders', { name: subfolderMenu.label }),
                style: {
                  left: `${Math.max(0, Math.min(subfolderMenu.x, window.innerWidth - 240))}px`,
                  top: `${subfolderMenu.y}px`,
                },
                oncreate: ({ dom }: VnodeDOM) => (dom as HTMLElement).focus(),
                onclick: (event: MouseEvent) => event.stopPropagation(),
                onkeydown: (event: KeyboardEvent) => {
                  event.stopPropagation();
                  if (event.key === 'Escape') {
                    event.preventDefault();
                    closeSubfolderMenu();
                    m.redraw();
                  } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                    event.preventDefault();
                    moveFavouritesFocus(
                      event.currentTarget as HTMLElement,
                      event.key === 'ArrowDown' ? 1 : -1,
                    );
                  }
                },
              },
              subfolderMenu.names === undefined
                ? m('.fm-subfolder-empty', t('pane', 'subfoldersLoading'))
                : subfolderMenu.names.length === 0
                  ? m('.fm-subfolder-empty', t('pane', 'noSubfolders'))
                  : subfolderMenu.names.map((name) => {
                      const menuPath = subfolderMenu?.path ?? '';
                      return m(
                        'button.fm-subfolder-item',
                        {
                          key: name,
                          type: 'button',
                          role: 'menuitem',
                          onclick: () => {
                            closeSubfolderMenu();
                            void navigate(childPath(menuPath, name), attrs, false);
                          },
                        },
                        name,
                      );
                    }),
            ),
          ],
          favouritesOpen && [
            m('.fm-favourites-menu-backdrop', {
              onclick: () => {
                closeFavourites();
                m.redraw();
              },
            }),
            m(
              '.fm-favourites-menu',
              {
                role: 'menu',
                tabindex: -1,
                'aria-label': t('pane', 'favourites'),
                oncreate: ({ dom }: VnodeDOM) => (dom as HTMLElement).focus(),
                onclick: (event: MouseEvent) => event.stopPropagation(),
                ondblclick: (event: MouseEvent) => event.stopPropagation(),
                onkeydown: (event: KeyboardEvent) => {
                  event.stopPropagation();
                  if (event.key === 'Escape') {
                    event.preventDefault();
                    closeFavourites();
                    m.redraw();
                  } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                    event.preventDefault();
                    moveFavouritesFocus(
                      event.currentTarget as HTMLElement,
                      event.key === 'ArrowDown' ? 1 : -1,
                    );
                  }
                },
              },
              [
                m('.fm-favourites-menu-scroll', [
                  (attrs.favourites.favouriteLocations?.length ?? 0) > 0 &&
                    m('.fm-favourites-recents', dropZones.favourites.container, [
                      m('strong', t('pane', 'favourites')),
                      ...(attrs.favourites.favouriteLocations ?? []).map((favourite, index) =>
                        m('.fm-favourites-item', [
                          m(
                            'button',
                            {
                              ...dropZones.favourites.item(favourite.location),
                              type: 'button',
                              role: 'menuitem',
                              onclick: () => void navigateFavourite(favourite.location, attrs),
                            },
                            attrs.favourites.unavailableLocations?.has(
                              locationKey(favourite.location),
                            )
                              ? t('pane', 'favouriteUnavailable', { name: favourite.label })
                              : favourite.label,
                          ),
                          attrs.favourites.onReorderFavourites === undefined
                            ? undefined
                            : m(
                                'button',
                                {
                                  type: 'button',
                                  disabled: index === 0,
                                  'aria-label': t('pane', 'moveFavouriteUp', {
                                    name: favourite.label,
                                  }),
                                  onclick: () =>
                                    void attrs.favourites.onReorderFavourites?.(index, index - 1),
                                },
                                '↑',
                              ),
                          attrs.favourites.onDeleteFavourite === undefined
                            ? undefined
                            : m(
                                'button',
                                {
                                  type: 'button',
                                  'aria-label': t('pane', 'removeFavourite', {
                                    name: favourite.label,
                                  }),
                                  onclick: () =>
                                    void attrs.favourites.onDeleteFavourite?.(favourite.location),
                                },
                                '×',
                              ),
                        ]),
                      ),
                    ]),
                  canAddCurrentFavourite(attrs.favourites)
                    ? m(
                        'form.fm-favourites-add',
                        {
                          onsubmit: (event: SubmitEvent) => {
                            event.preventDefault();
                            addCurrentFavourite(attrs);
                          },
                        },
                        [
                          m('input[type=text]', {
                            ...technicalTextInputAttrs,
                            value: favouriteLabel,
                            placeholder: t('pane', 'favouriteName'),
                            'aria-label': t('pane', 'favouriteName'),
                            oninput: (event: InputEvent) => {
                              favouriteLabel = (event.currentTarget as HTMLInputElement).value;
                            },
                          }),
                          tooltip(
                            t('pane', 'addCurrentLocation'),
                            m(
                              IconButton,
                              {
                                className: 'fm-favourites-add-button',
                                'aria-label': t('pane', 'addCurrentLocation'),
                                disabled: favouriteSubmitting,
                                onclick: () => addCurrentFavourite(attrs),
                              },
                              plusIcon(),
                            ),
                          ),
                        ],
                      )
                    : undefined,
                  (attrs.favourites.savedSearches?.some((saved) => saved.pinned) ?? false) &&
                    m('.fm-favourites-recents.fm-smart-folders', [
                      m('strong', t('pane', 'smartFolders')),
                      ...(attrs.favourites.savedSearches ?? [])
                        .filter((saved) => saved.pinned)
                        .map((saved) =>
                          m(
                            'button.fm-saved-search-favourite',
                            {
                              type: 'button',
                              role: 'menuitem',
                              onclick: () => {
                                closeFavourites();
                                attrs.favourites.onOpenSavedSearch?.(saved);
                              },
                            },
                            [
                              searchIcon({ size: 12, className: 'fm-saved-search-icon' }),
                              m('span', saved.name),
                            ],
                          ),
                        ),
                    ]),
                  (attrs.favourites.tagSummary ?? []).length > 0 &&
                    m('.fm-favourites-recents.fm-color-tag-folders', [
                      m('strong', t('fileTags', 'sidebar')),
                      ...(attrs.favourites.tagSummary ?? []).map(({ tag, count }) =>
                        m(
                          'button.fm-color-tag-folder',
                          {
                            type: 'button',
                            role: 'menuitem',
                            onclick: () => {
                              closeFavourites();
                              attrs.favourites.onOpenTag?.(tag.id);
                            },
                          },
                          [
                            m('span.fm-color-tag-swatch.is-all', {
                              style: {
                                '--fm-color-tag': finderTagColorSwatch(tag.color) ?? 'transparent',
                              },
                            }),
                            m('span', tag.name),
                            m('span.fm-color-tag-count', String(count)),
                          ],
                        ),
                      ),
                    ]),
                  (attrs.favourites.volumes ?? []).filter((volume) => !isRootVolume(volume))
                    .length > 0 &&
                    m('.fm-favourites-recents.fm-volumes-locations', [
                      m('strong', t('pane', 'volumes')),
                      ...(attrs.favourites.volumes ?? [])
                        .filter((volume) => !isRootVolume(volume))
                        .map((volume) => {
                          const open = m(
                            'button',
                            {
                              type: 'button',
                              role: 'menuitem',
                              title: volume.location.uri,
                              onclick: () => void navigateFavourite(volume.location, attrs),
                            },
                            attrs.favourites.unavailableLocations?.has(locationKey(volume.location))
                              ? t('pane', 'unavailableSuffix', { name: volume.name })
                              : volume.name,
                          );
                          return volume.ejectable === true
                            ? m('.fm-volume-row', [
                                open,
                                m(
                                  'button.fm-volume-eject',
                                  {
                                    type: 'button',
                                    role: 'menuitem',
                                    title: t('trash', 'eject', { name: volume.name }),
                                    'aria-label': t('trash', 'eject', { name: volume.name }),
                                    onclick: () => void attrs.favourites.onEjectVolume?.(volume),
                                  },
                                  '⏏',
                                ),
                              ])
                            : open;
                        }),
                    ]),
                  attrs.favourites.volumesError === undefined
                    ? undefined
                    : m('.fm-path-error.fm-volumes-locations-error', { role: 'status' }, [
                        t('pane', 'volumesUnavailable'),
                        m(
                          'button',
                          {
                            type: 'button',
                            onclick: () => void attrs.favourites.onRetryVolumes?.(),
                          },
                          t('pane', 'retry'),
                        ),
                      ]),
                  (attrs.favourites.connections?.some(
                    (connection) => connection.kind !== 'oneDrive',
                  ) ??
                    false) &&
                    m('.fm-favourites-recents.fm-servers-locations', [
                      m('strong', { key: '__servers_label__' }, t('pane', 'servers')),
                      ...(attrs.favourites.connections ?? [])
                        .filter((connection) => connection.kind !== 'oneDrive')
                        .map((connection) =>
                          (() => {
                            const openInPane = attrs.tabs.some(
                              (tab) => tab.locationUri?.includes(`://${connection.id}/`) === true,
                            );
                            const status = openInPane ? 'connected' : connection.status;
                            return m(
                              'button.fm-server-item',
                              {
                                key: connection.id,
                                type: 'button',
                                role: 'menuitem',
                                title: isBrowsable(connection)
                                  ? t('pane', 'openServerTitle', {
                                      status: connectionStatusLabel(status),
                                      name: connection.name,
                                    })
                                  : connectionStatusLabel(status),
                                disabled: !isBrowsable(connection),
                                onclick: isBrowsable(connection)
                                  ? () =>
                                      void navigateFavourite(remoteRootLocation(connection), attrs)
                                  : undefined,
                              },
                              [
                                m('span.fm-server-name', connection.name),
                                m('span.fm-server-status', connectionStatusGlyph(status)),
                              ],
                            );
                          })(),
                        ),
                    ]),
                  ((attrs.favourites.systemLocations?.some(({ kind }) => kind === 'cloud') ??
                    false) ||
                    (attrs.favourites.connections?.some(
                      (connection) => connection.kind === 'oneDrive' && isBrowsable(connection),
                    ) ??
                      false)) &&
                    m('.fm-favourites-recents.fm-cloud-locations', [
                      m('strong', { key: '__cloud_label__' }, t('pane', 'cloud')),
                      ...(attrs.favourites.connections ?? [])
                        .filter(
                          (connection) => connection.kind === 'oneDrive' && isBrowsable(connection),
                        )
                        .map((connection) => {
                          const openInPane = attrs.tabs.some(
                            (tab) => tab.locationUri?.includes(`://${connection.id}/`) === true,
                          );
                          const status = openInPane ? 'connected' : connection.status;
                          return m(
                            'button.fm-cloud-item',
                            {
                              key: connection.id,
                              type: 'button',
                              role: 'menuitem',
                              title: t('pane', 'openCloudTitle', {
                                status: connectionStatusLabel(status),
                                name: connection.name,
                              }),
                              onclick: () =>
                                void navigateFavourite(remoteRootLocation(connection), attrs),
                            },
                            [
                              m('span.fm-server-name', connection.name),
                              m('span.fm-server-status', connectionStatusGlyph(status)),
                            ],
                          );
                        }),
                      ...(attrs.favourites.systemLocations ?? [])
                        .filter(({ kind }) => kind === 'cloud')
                        .map((systemLocation) =>
                          m(
                            'button',
                            {
                              key: `system:${locationKey(systemLocation.location)}`,
                              type: 'button',
                              role: 'menuitem',
                              title: systemLocation.location.uri,
                              onclick: () => void navigateFavourite(systemLocation.location, attrs),
                            },
                            attrs.favourites.unavailableLocations?.has(
                              locationKey(systemLocation.location),
                            )
                              ? t('pane', 'unavailableSuffix', { name: systemLocation.name })
                              : systemLocation.name,
                          ),
                        ),
                    ]),
                  (attrs.favourites.systemLocations?.some(({ kind }) => kind === 'network') ??
                    false) &&
                    m('.fm-favourites-recents.fm-network-locations', [
                      m('strong', t('pane', 'network')),
                      ...(attrs.favourites.systemLocations ?? [])
                        .filter(({ kind }) => kind === 'network')
                        .map((systemLocation) =>
                          m(
                            'button',
                            {
                              type: 'button',
                              role: 'menuitem',
                              title: systemLocation.location.uri,
                              onclick: () => void navigateFavourite(systemLocation.location, attrs),
                            },
                            attrs.favourites.unavailableLocations?.has(
                              locationKey(systemLocation.location),
                            )
                              ? t('pane', 'unavailableSuffix', { name: systemLocation.name })
                              : systemLocation.readOnly === true
                                ? t('pane', 'readOnlySuffix', { name: systemLocation.name })
                                : systemLocation.name,
                          ),
                        ),
                    ]),
                  renderDiscoveredHosts(attrs.favourites),
                  attrs.favourites.systemLocationsError === undefined
                    ? undefined
                    : m('.fm-path-error.fm-cloud-locations-error', { role: 'status' }, [
                        t('pane', 'systemLocationsUnavailable'),
                        m(
                          'button',
                          {
                            type: 'button',
                            onclick: () => void attrs.favourites.onRetrySystemLocations?.(),
                          },
                          t('pane', 'retry'),
                        ),
                      ]),
                  recentLocations.length > 0 &&
                    m('.fm-favourites-recents', [
                      m('strong', t('pane', 'recentLocations')),
                      ...recentLocations.map((location) =>
                        m(
                          'button',
                          {
                            type: 'button',
                            role: 'menuitem',
                            title: location.uri,
                            onclick: () => void navigateFavourite(location, attrs),
                          },
                          attrs.favourites.unavailableLocations?.has(locationKey(location))
                            ? t('pane', 'unavailableSuffix', {
                                name: recentLocationDisplayName(
                                  location,
                                  attrs.favourites.connections,
                                ),
                              })
                            : recentLocationDisplayName(location, attrs.favourites.connections),
                        ),
                      ),
                    ]),
                  favouriteError === undefined
                    ? undefined
                    : m('.fm-path-error', { role: 'alert' }, favouriteError),
                ]),
                attrs.favourites.onManageConnections === undefined
                  ? undefined
                  : m(
                      'button.fm-manage-connections',
                      {
                        type: 'button',
                        role: 'menuitem',
                        onclick: () => {
                          closeFavourites();
                          attrs.favourites.onManageConnections?.();
                        },
                      },
                      [plugIcon({ size: 16 }), m('span', t('pane', 'manageConnections'))],
                    ),
              ],
            ),
          ],
          m('.fm-breadcrumb-row', [
            attrs.filter.filterOpen
              ? m(QuickFilterInput, {
                  query: attrs.filter.filterQuery,
                  onQueryChange: attrs.filter.onFilterQueryChange,
                  onCommit: attrs.filter.onFilterCommit,
                  onClose: () => {
                    attrs.filter.onFilterClose();
                    sectionElement?.focus();
                  },
                  ...(attrs.filter.advanced === undefined
                    ? {}
                    : {
                        advanced: {
                          open: attrs.filter.advanced.panelOpen,
                          activeCount: activeCriteriaIds(attrs.filter.advanced.criteria).length,
                          onToggle: attrs.filter.advanced.onTogglePanel,
                        },
                      }),
                  ...(attrs.filter.scope === undefined ? {} : { scope: attrs.filter.scope }),
                  matchMode: attrs.filter.matchMode,
                  onToggleMatchMode: attrs.filter.onToggleMatchMode,
                })
              : attrs.breadcrumbLabel !== undefined
                ? m(
                    'nav.fm-breadcrumb',
                    { 'aria-label': t('pane', 'currentPath') },
                    m('span.fm-breadcrumb-segment', attrs.breadcrumbLabel),
                  )
                : editing
                  ? m('.fm-path-editor', [
                      m('input[type=text].fm-path-input', {
                        ...technicalTextInputAttrs,
                        value: draftPath,
                        'aria-label': t('pane', 'path'),
                        oncreate: (vnode: VnodeDOM) => {
                          const input = vnode.dom as HTMLInputElement;
                          input.focus();
                          input.select();
                        },
                        onblur: cancelEditing,
                        oninput: (event: InputEvent) => {
                          draftPath = (event.currentTarget as HTMLInputElement).value;
                        },
                        onkeydown: (event: KeyboardEvent) => {
                          event.stopPropagation();
                          if (event.key === 'Escape') {
                            cancelEditing();
                          } else if (event.key === 'Enter') {
                            event.preventDefault();
                            void navigate(draftPath, attrs, true);
                          }
                        },
                      }),
                    ])
                  : m(
                      isSearchLocation ? 'div.fm-breadcrumb' : 'nav.fm-breadcrumb',
                      {
                        ...(isSearchLocation ? {} : dropZones.breadcrumbs.container),
                        'aria-label': isSearchLocation
                          ? t('search', 'resultsTitle')
                          : t('pane', 'currentPath'),
                        role: isSearchLocation ? 'group' : undefined,
                        ondblclick: isSearchLocation ? undefined : () => beginEditing(attrs.path),
                      },
                      [
                        vaultName !== undefined
                          ? [
                              foldersAbove(vaultFolderOf(activeLocationUri)).map((above) => [
                                m(
                                  'button.fm-breadcrumb-segment',
                                  {
                                    ...dropZones.breadcrumbs.item(above),
                                    type: 'button',
                                    onclick: () => void navigateFavourite(above, attrs),
                                  },
                                  folderLabel(above),
                                ),
                                m('span.fm-breadcrumb-scheme', { 'aria-hidden': 'true' }, '›'),
                              ]),
                              m(
                                'button.fm-breadcrumb-scheme',
                                { type: 'button', onclick: () => void navigate('/', attrs, false) },
                                vaultName,
                              ),
                              attrs.path === '/'
                                ? undefined
                                : m('span.fm-breadcrumb-scheme', { 'aria-hidden': 'true' }, '›'),
                            ]
                          : undefined,
                        remoteScheme === undefined
                          ? undefined
                          : breadcrumbRoot === undefined ||
                              attrs.favourites.onNavigateLocation === undefined
                            ? m(
                                'span.fm-breadcrumb-scheme',
                                { 'aria-hidden': 'true' },
                                `${remoteScheme}://`,
                              )
                            : m(
                                'button.fm-breadcrumb-scheme',
                                {
                                  ...dropZones.breadcrumbs.item(breadcrumbRoot),
                                  type: 'button',
                                  onclick: () => void navigateFavourite(breadcrumbRoot, attrs),
                                },
                                `${remoteScheme}://`,
                              ),
                        m(
                          BreadcrumbTrail,
                          {
                            pathKey: `${activeLocationUri}\0${attrs.path}\0${attrs.searchPresentation?.kind ?? ''}\0${attrs.searchPresentation?.label ?? attrs.searchPresentation?.term ?? ''}`,
                          },
                          isSearchLocation
                            ? [
                                m(
                                  'span.fm-breadcrumb-segment.fm-search-results-title',
                                  searchResultTitle(attrs.searchPresentation),
                                ),
                                searchScope === undefined
                                  ? undefined
                                  : m(
                                      'span.fm-search-result-scope',
                                      { title: searchScope },
                                      searchScope,
                                    ),
                              ]
                            : (vaultName !== undefined ||
                              (remoteScheme !== undefined && attrs.path !== '/')
                                ? breadcrumbSegments(attrs.path).slice(1)
                                : breadcrumbSegments(attrs.path)
                              ).map((segment, index, segments) =>
                                m.fragment({ key: segment.path }, [
                                  m(
                                    'button.fm-breadcrumb-segment',
                                    {
                                      ...dropZones.breadcrumbs.item(
                                        attrs.dropTargets?.pathLocation(segment.path),
                                      ),
                                      type: 'button',
                                      onclick: () => void navigate(segment.path, attrs, false),
                                    },
                                    segment.label,
                                  ),
                                  // The last folder has no separator: nothing follows it to open.
                                  index === segments.length - 1
                                    ? undefined
                                    : m(
                                        'button.fm-breadcrumb-separator',
                                        {
                                          type: 'button',
                                          'aria-label': t('pane', 'subfolders', {
                                            name: segment.label,
                                          }),
                                          'aria-haspopup': 'menu',
                                          'aria-expanded': String(
                                            subfolderMenu?.path === segment.path,
                                          ),
                                          onclick: (event: MouseEvent) =>
                                            void openSubfolderMenu(
                                              segment,
                                              event.currentTarget as HTMLElement,
                                              attrs,
                                            ),
                                        },
                                        '›',
                                      ),
                                ]),
                              ),
                        ),
                        isSearchLocation && attrs.onRefreshSearch !== undefined
                          ? actionTooltip(
                              'core.refresh',
                              t('search', 'refresh'),
                              m(
                                IconButton,
                                {
                                  className: 'fm-search-refresh',
                                  'aria-label': t('search', 'refresh'),
                                  onclick: attrs.onRefreshSearch,
                                },
                                refreshIcon({ size: 14 }),
                              ),
                            )
                          : undefined,
                      ],
                    ),
            actionTooltip(
              'core.newTab',
              t('pane', 'newTab'),
              m(
                IconButton,
                {
                  className: 'fm-pane-tab-new',
                  'aria-label': t('pane', 'newTab'),
                  onclick: () => {
                    if (renameCtrl.entry === undefined) attrs.onNewTab();
                  },
                },
                plusIcon({ size: 16 }),
              ),
            ),
            m('.fm-view-mode-menu-wrapper', [
              tooltip(
                t('pane', 'view'),
                toggleIconButton(
                  {
                    className: `fm-pane-view-mode${attrs.tableConfig.viewRemembered === true ? ' fm-pane-view-remembered' : ''}`,
                    'aria-label':
                      attrs.tableConfig.viewRemembered === true
                        ? `${t('pane', 'view')} - ${t('pane', 'viewRemembered')}`
                        : t('pane', 'view'),
                    'aria-haspopup': 'menu',
                    'aria-expanded': String(viewMenuOpen),
                    onclick: () => {
                      const opening = !viewMenuOpen;
                      if (opening) closeAllMenus();
                      viewMenuOpen = opening;
                    },
                  },
                  (attrs.tableConfig.viewMode ?? 'table') === 'table'
                    ? listIcon({ size: 16 })
                    : gridDotsIcon({ size: 16 }),
                ),
              ),
              viewMenuOpen && [
                m('.fm-view-mode-menu-backdrop', { onclick: () => (viewMenuOpen = false) }),
                m(
                  '.fm-view-mode-menu',
                  { role: 'menu', 'aria-label': t('pane', 'viewMode') },
                  (
                    [
                      { label: t('pane', 'list'), viewMode: 'table', icon: listIcon() },
                      { label: t('pane', 'smallIcons'), viewMode: 'grid', size: 'small' },
                      { label: t('pane', 'mediumIcons'), viewMode: 'grid', size: 'medium' },
                      { label: t('pane', 'largeIcons'), viewMode: 'grid', size: 'large' },
                      ...(attrs.tableConfig.onPhotosChange === undefined
                        ? []
                        : [{ label: t('pane', 'photosView'), viewMode: 'photos' } as const]),
                    ] as const
                  ).map((option) => {
                    const inPhotos =
                      (attrs.tableConfig.viewMode ?? 'table') === 'grid' &&
                      attrs.tableConfig.photos !== undefined;
                    const active =
                      option.viewMode === 'photos'
                        ? inPhotos
                        : option.viewMode === 'table'
                          ? (attrs.tableConfig.viewMode ?? 'table') === 'table'
                          : !inPhotos &&
                            (attrs.tableConfig.viewMode ?? 'table') === 'grid' &&
                            (attrs.tableConfig.iconSize ?? 'medium') === option.size;
                    return m(
                      'button.fm-view-mode-menu-item',
                      {
                        key: option.label,
                        type: 'button',
                        role: 'menuitemradio',
                        'aria-checked': String(active),
                        onclick: () => {
                          viewMenuOpen = false;
                          if (option.viewMode === 'photos') {
                            // One persisted change: the builder sets the mode and the settings together.
                            attrs.tableConfig.onPhotosChange?.(
                              attrs.tableConfig.photos ?? DEFAULT_PHOTOS_VIEW,
                            );
                            return;
                          }
                          attrs.tableConfig.onViewModeChange?.(
                            option.viewMode,
                            option.viewMode === 'grid' ? option.size : 'medium',
                          );
                        },
                      },
                      option.label,
                    );
                  }),
                  (attrs.tableConfig.viewMode ?? 'table') === 'grid' &&
                    attrs.tableConfig.onFolderThumbnailsChange !== undefined
                    ? (
                        [
                          { label: t('pane', 'folderCoversOff'), style: 'off' },
                          { label: t('pane', 'folderCoversPlain'), style: 'plain' },
                          { label: t('pane', 'folderCoversCdCase'), style: 'cdCase' },
                        ] as const
                      ).map((option, optionIndex) =>
                        m(
                          'button.fm-view-mode-menu-item.fm-folder-covers-item',
                          {
                            key: `folder-covers-${option.style}`,
                            class: optionIndex === 0 ? 'fm-view-mode-menu-separated' : '',
                            type: 'button',
                            role: 'menuitemradio',
                            'aria-checked': String(
                              (attrs.tableConfig.folderThumbnails ?? 'off') === option.style,
                            ),
                            onclick: () => {
                              viewMenuOpen = false;
                              attrs.tableConfig.onFolderThumbnailsChange?.(option.style);
                            },
                          },
                          option.label,
                        ),
                      )
                    : undefined,
                  attrs.tableConfig.viewRemembered === true &&
                    attrs.tableConfig.onForgetView !== undefined
                    ? m(
                        'button.fm-view-mode-menu-item.fm-view-forget',
                        {
                          type: 'button',
                          role: 'menuitem',
                          onclick: () => {
                            viewMenuOpen = false;
                            attrs.tableConfig.onForgetView?.();
                          },
                        },
                        t('pane', 'forgetView'),
                      )
                    : undefined,
                ),
              ],
            ]),
            (attrs.tableConfig.viewMode ?? 'table') === 'grid'
              ? m('.fm-grid-sort-menu-wrapper', [
                  tooltip(
                    t('pane', 'sort'),
                    toggleIconButton(
                      {
                        className: 'fm-pane-grid-sort',
                        'aria-label': t('pane', 'sort'),
                        'aria-haspopup': 'menu',
                        'aria-expanded': String(sortMenuOpen),
                        onclick: () => {
                          const opening = !sortMenuOpen;
                          if (opening) closeAllMenus();
                          sortMenuOpen = opening;
                          m.redraw();
                        },
                      },
                      arrowsSortIcon(),
                    ),
                  ),
                  sortMenuOpen
                    ? [
                        m('.fm-view-mode-menu-backdrop', { onclick: () => (sortMenuOpen = false) }),
                        m(
                          '.fm-view-mode-menu.fm-grid-sort-menu',
                          { role: 'menu', 'aria-label': t('pane', 'sortBy') },
                          (
                            [
                              { label: t('table', 'name'), columnId: 'core.name' },
                              { label: t('pane', 'dateModified'), columnId: 'core.modified' },
                              { label: t('table', 'size'), columnId: 'core.size' },
                              { label: t('pane', 'extension'), columnId: 'core.extension' },
                            ] as const
                          ).flatMap((column) =>
                            (['ascending', 'descending'] as const).map((direction) => {
                              const active =
                                attrs.tableConfig.sort[0]?.columnId === column.columnId &&
                                attrs.tableConfig.sort[0]?.direction === direction;
                              return m(
                                'button.fm-view-mode-menu-item',
                                {
                                  key: `${column.columnId}-${direction}`,
                                  type: 'button',
                                  role: 'menuitemradio',
                                  'aria-checked': String(active),
                                  onclick: () => {
                                    sortMenuOpen = false;
                                    attrs.onSortChange([{ columnId: column.columnId, direction }]);
                                  },
                                },
                                t('pane', 'sortDirectionLabel', {
                                  column: column.label,
                                  direction:
                                    direction === 'ascending'
                                      ? t('pane', 'sortAscending')
                                      : t('pane', 'sortDescending'),
                                }),
                              );
                            }),
                          ),
                        ),
                      ]
                    : undefined,
                ])
              : undefined,
            (attrs.tableConfig.viewMode ?? 'table') === 'grid'
              ? tooltip(
                  photoModeByTab.get(attrs.activeTabId) === true
                    ? t('pane', 'photoModeOff')
                    : t('pane', 'photoModeOn'),
                  toggleIconButton(
                    {
                      className: 'fm-pane-photo-mode',
                      'aria-label': t('pane', 'photoMode'),
                      'aria-pressed': String(photoModeByTab.get(attrs.activeTabId) === true),
                      onclick: () => {
                        const next = new Map(photoModeByTab);
                        next.set(attrs.activeTabId, next.get(attrs.activeTabId) !== true);
                        photoModeByTab = next;
                        m.redraw();
                      },
                    },
                    photoIcon(),
                  ),
                )
              : undefined,
            m('span.fm-favourites-spring', dropZones.favouritesButton(), [
              tooltip(
                t('pane', 'favourites'),
                toggleIconButton(
                  {
                    className: 'fm-pane-tab-favourites',
                    'aria-label': t('pane', 'favourites'),
                    'aria-expanded': String(favouritesOpen),
                    onclick: () => {
                      if (favouritesOpen) closeFavourites();
                      else openFavourites(attrs);
                      m.redraw();
                    },
                  },
                  canAddCurrentFavourite(attrs.favourites)
                    ? favouriteStarIcon({ size: 16 })
                    : favouriteStarFilledIcon({ size: 16 }),
                ),
              ),
            ]),
          ]),
          attrs.filter.filterOpen && attrs.filter.advanced !== undefined
            ? m(AdvancedFilterBar, {
                criteria: attrs.filter.advanced.criteria,
                presets: attrs.filter.advanced.presets,
                panelOpen: attrs.filter.advanced.panelOpen,
                notices: attrs.filter.advanced.notices,
                onChange: attrs.filter.advanced.onChange,
                onClear: () => {
                  attrs.filter.advanced?.onClear();
                  sectionElement?.focus();
                },
                onPresetsChange: attrs.filter.advanced.onPresetsChange,
              })
            : undefined,
          semanticEvidencePanel(attrs),
          archiveScanBanner(attrs),
          (() => {
            const isGridView = attrs.tableConfig.viewMode === 'grid';
            const suppressedThumbnails = new Set(
              attrs.searchPresentation?.semanticResults
                ?.filter((result) =>
                  [result.bestEvidence, ...result.additionalEvidence].some(
                    (evidence) => !evidence.available || evidence.stale,
                  ),
                )
                .map((result) => result.entryId),
            );
            const sharedListAttrs = {
              state: attrs.state,
              directoryName: attrs.tabTitle,
              source: entryArraySource(attrs.entries, ds.totalKnownEntries),
              selectedEntryIds: attrs.selectedEntryIds,
              cutEntryIds: attrs.cutEntryIds,
              ...(attrs.activeSourceStates === undefined
                ? {}
                : { activeSourceStates: attrs.activeSourceStates }),
              ...(attrs.tableConfig.nativeIconLoader === undefined
                ? {}
                : { nativeIconLoader: attrs.tableConfig.nativeIconLoader }),
              ...(attrs.tableConfig.thumbnailLoader === undefined
                ? {}
                : { thumbnailLoader: attrs.tableConfig.thumbnailLoader }),
              ...(attrs.tableConfig.pictureInfo === undefined
                ? {}
                : { pictureInfo: attrs.tableConfig.pictureInfo }),
              ...(attrs.searchPresentation?.semanticResults === undefined
                ? {}
                : {
                    thumbnailAllowed: (entry: EntrySummary) => !suppressedThumbnails.has(entry.id),
                  }),
              ...(attrs.tableConfig.fileTagsLoader === undefined
                ? {}
                : { fileTagsLoader: attrs.tableConfig.fileTagsLoader }),
              ...(attrs.tableConfig.finderTagsLoader === undefined
                ? {}
                : { finderTagsLoader: attrs.tableConfig.finderTagsLoader }),
              label: t('pane', 'directoryLabel', { name: attrs.tabTitle }),
              onRetry: () => void attrs.onRetry(),
              onEndReached: () => void attrs.onLoadNextPage(),
              onCursorChange: (index: number, modifiers?: CursorClickModifiers) => {
                if (renameCtrl.entry !== undefined) return;
                const entry = attrs.entries[index];
                if (entry === undefined) return;
                if (modifiers?.metaKey === true && !isParentEntry(entry.id)) {
                  // Cmd+click types the entry's path at the terminal prompt (task 0333).
                  if (document.activeElement !== sectionElement) sectionElement?.focus();
                  attrs.onInsertEntryPath?.(entry);
                  return;
                }
                // A mouse click only ever changed selection *state* - nothing moved real DOM focus
                // to match, so a keypress immediately after clicking a row could race (or entirely
                // miss) this pane's `onkeydown` handler depending on whatever had focus beforehand.
                // Grabbing focus here makes a click reliably prime keyboard input the same way
                // clicking anywhere else in the app already does.
                if (document.activeElement !== sectionElement) sectionElement?.focus();
                if (isParentEntry(entry.id)) {
                  attrs.onSelectionAction({ type: 'selectOnly', entryId: entry.id });
                } else if (modifiers?.shiftKey === true) {
                  attrs.onSelectionAction({ type: 'extendRangeTo', entryId: entry.id });
                } else if (modifiers?.ctrlKey === true) {
                  attrs.onSelectionAction({ type: 'toggle', entryId: entry.id });
                } else {
                  // A plain click only repositions the cursor (Total Commander parity) - it must
                  // not mark the row, or the very next Space (a toggle) would immediately un-mark
                  // whatever the click just landed on instead of marking it. `positionCursor` (not
                  // `setCursor`, which typeahead uses and leaves marks untouched) also drops a
                  // stale lone mark left over from elsewhere, matching `moveCursor`'s convention.
                  attrs.onSelectionAction({ type: 'positionCursor', entryId: entry.id });
                }
              },
              onActivate: (index: number) => {
                if (renameCtrl.entry !== undefined) return;
                const entry = attrs.entries[index];
                if (entry !== undefined) {
                  void attrs.onOpenEntry(entry);
                }
              },
              onContextMenu: (index: number | undefined, x: number, y: number) => {
                if (index === undefined) {
                  attrs.onContextMenu([], x, y);
                  return;
                }
                const target = attrs.entries[index];
                if (target === undefined) {
                  attrs.onContextMenu([], x, y);
                  return;
                }
                if (isParentEntry(target.id)) {
                  attrs.onContextMenu([target], x, y);
                  return;
                }
                if (!attrs.selectedEntryIds.has(target.id)) {
                  if (index !== attrs.cursorIndex) {
                    attrs.onSelectionAction({ type: 'setCursor', entryId: target.id });
                  }
                  attrs.onContextMenu([target], x, y);
                  return;
                }
                attrs.onContextMenu(
                  attrs.entries.filter(
                    (entry) => !isParentEntry(entry.id) && attrs.selectedEntryIds.has(entry.id),
                  ),
                  x,
                  y,
                );
              },
              onDragStart: (index: number, event: DragEvent) => {
                const dragged = attrs.entries[index];
                if (dragged === undefined || isParentEntry(dragged.id)) return;
                const selection = attrs.selectedEntryIds.has(dragged.id)
                  ? attrs.entries.filter(
                      (entry) => !isParentEntry(entry.id) && attrs.selectedEntryIds.has(entry.id),
                    )
                  : [dragged];
                attrs.onDragStart?.(selection, event);
              },
              ...(attrs.onPointerDragStart === undefined
                ? {}
                : {
                    onPointerDragStart: (index: number, event: DropModifiers) => {
                      const dragged = attrs.entries[index];
                      if (dragged === undefined || isParentEntry(dragged.id)) return;
                      const selection = attrs.selectedEntryIds.has(dragged.id)
                        ? attrs.entries.filter(
                            (entry) =>
                              !isParentEntry(entry.id) && attrs.selectedEntryIds.has(entry.id),
                          )
                        : [dragged];
                      pointerDragged = selection;
                      attrs.onPointerDragStart?.(selection, event);
                    },
                  }),
              ...(attrs.onPointerDragOut === undefined
                ? {}
                : {
                    onPointerDragOut: () =>
                      pointerDragged.length === 0
                        ? undefined
                        : attrs.onPointerDragOut?.(pointerDragged),
                  }),
              ...(attrs.onPointerDragCancel === undefined
                ? {}
                : { onPointerDragCancel: attrs.onPointerDragCancel }),
              ...(attrs.pointerDragEffect === undefined
                ? {}
                : { pointerDragEffect: attrs.pointerDragEffect }),
              onDragOver: (index: number | undefined, event: DropEventState) =>
                attrs.onDragOver?.(index === undefined ? undefined : attrs.entries[index], event) ??
                false,
              onDrop: (index: number | undefined, event: DropEventState) =>
                attrs.onDrop?.(index === undefined ? undefined : attrs.entries[index], event),
              springTarget: (index: number | undefined) =>
                attrs.dropTargets?.entrySpring(
                  index === undefined ? undefined : attrs.entries[index],
                ),
              ...(attrs.cursorIndex === undefined ? {} : { cursorIndex: attrs.cursorIndex }),
              ...(attrs.contextTargetEntryId === undefined
                ? {}
                : { contextTargetEntryId: attrs.contextTargetEntryId }),
            };

            const gridCulling = attrs.tableConfig.culling;
            return isGridView
              ? m(DirectoryGrid, {
                  ...sharedListAttrs,
                  iconSize: attrs.tableConfig.iconSize ?? 'medium',
                  folderThumbnails: attrs.tableConfig.folderThumbnails ?? 'off',
                  ...(gridCulling === undefined
                    ? {}
                    : {
                        badges: (entry: EntrySummary) =>
                          isPhotoEntry(entry)
                            ? cullingBadges(
                                gridCulling.cullingFor(entry),
                                gridCulling.partnersOf(entry),
                              )
                            : undefined,
                      }),
                  ...(attrs.tableConfig.photos === undefined
                    ? {}
                    : {
                        photos: {
                          ...attrs.tableConfig.photos,
                          rowsRef: photosRows,
                          ...(gridCulling === undefined
                            ? {}
                            : {
                                tools: () =>
                                  cullingToolbar(
                                    gridCulling,
                                    selectedPhotos(attrs.entries, attrs.selectedEntryIds),
                                  ),
                              }),
                          onChange: (next: PhotosViewState) =>
                            attrs.tableConfig.onPhotosChange?.(next),
                        },
                      }),
                  photoMode: photoModeByTab.get(attrs.activeTabId) === true,
                  timelineGranularity: timelineByTab.get(attrs.activeTabId)?.granularity ?? 'day',
                  timelineAxis: timelineByTab.get(attrs.activeTabId)?.axis ?? 'modified',
                  onTimelineChange: (granularity: TimelineGranularity, axis: TimelineAxis) => {
                    const next = new Map(timelineByTab);
                    next.set(attrs.activeTabId, { granularity, axis });
                    timelineByTab = next;
                    m.redraw();
                  },
                })
              : m(DirectoryTable, {
                  ...sharedListAttrs,
                  active: attrs.active,
                  centerCursor: pathChanged,
                  sort: attrs.tableConfig.sort,
                  ...(attrs.tableConfig.pluginColumns === undefined
                    ? {}
                    : { pluginColumns: attrs.tableConfig.pluginColumns }),
                  ...(attrs.tableConfig.visibleColumnIds === undefined
                    ? {}
                    : { visibleColumnIds: attrs.tableConfig.visibleColumnIds }),
                  ...(attrs.tableConfig.formatSettings === undefined
                    ? {}
                    : { formatSettings: attrs.tableConfig.formatSettings }),
                  ...(attrs.tableConfig.columnWidths === undefined
                    ? {}
                    : { columnWidths: attrs.tableConfig.columnWidths }),
                  ...(attrs.tableConfig.onColumnWidthChange === undefined
                    ? {}
                    : { onColumnWidthChange: attrs.tableConfig.onColumnWidthChange }),
                  showGitStatusColumn: attrs.tableConfig.showGitStatusColumn === true,
                  showFullPath: isSearchLocation,
                  groupByParent: isSearchLocation || attrs.tableConfig.groupByParent === true,
                  groupByExtension: attrs.tableConfig.groupByExtension === true,
                  homeDirectory: attrs.tableConfig.homeDirectory,
                  collapsibleGroups: isSearchLocation,
                  ...(isSearchLocation ? { groupScope: activeLocationUri } : {}),
                  ...(isSearchLocation
                    ? {
                        onGroupVisibilityChange: (
                          indices: readonly number[] | undefined,
                          relocateCursor: boolean,
                        ) => {
                          visibleSearchEntryIndices = indices;
                          const cursor = attrs.cursorIndex;
                          if (
                            !relocateCursor ||
                            indices === undefined ||
                            cursor === undefined ||
                            indices.includes(cursor)
                          ) {
                            return;
                          }
                          const nextIndex =
                            indices.find((index) => index > cursor) ?? indices.at(-1);
                          const entry =
                            nextIndex === undefined ? undefined : attrs.entries[nextIndex];
                          if (entry !== undefined) {
                            attrs.onSelectionAction({
                              type: 'positionCursor',
                              entryId: entry.id,
                            });
                          }
                        },
                      }
                    : {}),
                  ...(renameCtrl.entry === undefined
                    ? {}
                    : { renamingEntryId: renameCtrl.entry.id }),
                  renameValue: renameCtrl.value,
                  ...(renameCtrl.error === undefined ? {} : { renameError: renameCtrl.error }),
                  onRenameInput: (value: string) => {
                    renameCtrl.updateValue(value);
                  },
                  onRenameCancel: () => {
                    cancelRename();
                    m.redraw();
                  },
                  onRenameCommit: () => {
                    const renaming = renameCtrl.entry;
                    if (
                      renaming !== undefined &&
                      renameCtrl.error === undefined &&
                      findRenameCollision(renaming, renameCtrl.value, attrs.entries) !== undefined
                    ) {
                      toast({
                        text: t('pane', 'renameTargetExists', {
                          name: renameCtrl.value,
                        }),
                        className: 'fm-toast-warning',
                      });
                      return;
                    }
                    const committed = renameCtrl.commit();
                    if (committed !== undefined) {
                      renameContext = undefined;
                      void attrs.onRename(committed.entry, committed.name);
                      m.redraw.sync();
                      sectionElement?.focus();
                    } else {
                      m.redraw();
                    }
                  },
                  ...(typeaheadCtrl.prefix === undefined
                    ? {}
                    : { nameMatchPrefix: typeaheadCtrl.prefix }),
                  onSortChange: attrs.onSortChange,
                });
          })(),
          m('.fm-pane-status', { role: 'status' }, [
            m(
              'span',
              attrs.filter.filterQuery.trim() === ''
                ? (backendListingSummary ?? listingSummary(ordinaryEntries))
                : t(
                    'pane',
                    ds.hasMore === true ? 'filteredSummaryMoreAvailable' : 'filteredSummary',
                    {
                      summary: listingSummary(ordinaryEntries),
                      shown: ordinaryEntries.length,
                      total: ds.totalEntryCount,
                    },
                  ),
            ),
            selectedCount === 0
              ? undefined
              : m(
                  'span',
                  ds.hiddenSelectedCount > 0
                    ? t('pane', 'selectedSummaryHidden', {
                        size: sizeLabel(totalSelectedSize),
                        count: selectedCount,
                        hidden: ds.hiddenSelectedCount,
                      })
                    : t('pane', 'selectedSummary', {
                        size: sizeLabel(totalSelectedSize),
                        count: selectedCount,
                      }),
                ),
            attrs.searchPresentation?.skippedByIgnoreRules === undefined
              ? undefined
              : m(
                  'span',
                  t('pane', 'skippedByIgnoreRules', {
                    count: formatNumber(attrs.searchPresentation.skippedByIgnoreRules),
                  }),
                ),
            volumeCapacityText === undefined
              ? undefined
              : m('span.fm-pane-volume-capacity', volumeCapacityText),
            ds.git === undefined ? undefined : m(GitBranchControl, ds.git),
            typeaheadCtrl.prefix === undefined
              ? undefined
              : m(
                  `span.fm-typeahead-status${typeaheadCtrl.hasError ? '.fm-typeahead-status-error' : ''}`,
                  typeaheadCtrl.prefix,
                ),
          ]),
          m(LazyModalPanel, {
            className: 'fm-dense-modal fm-selection-mask-modal',
            title:
              selectionMaskCommand === 'deselectByMask'
                ? t('pane', 'deselectFilesMatchingMask')
                : t('pane', 'selectFilesMatchingMask'),
            description: m('label.fm-selection-mask-field', [
              m('span', t('pane', 'fileMask')),
              m('input[type=text]', {
                ...technicalTextInputAttrs,
                value: selectionMask,
                oninput: (event: InputEvent) => {
                  selectionMask = (event.currentTarget as HTMLInputElement).value;
                },
                onupdate: ({ dom }: VnodeDOM) => {
                  if (!selectionMaskNeedsFocus) return;
                  selectionMaskNeedsFocus = false;
                  (dom as HTMLInputElement).focus();
                  (dom as HTMLInputElement).select();
                },
                onkeydown: (event: KeyboardEvent) => {
                  event.stopPropagation();
                  if (event.key === 'Escape') {
                    closeSelectionMask();
                  } else if (event.key === 'Enter') {
                    event.preventDefault();
                    applySelectionMask(attrs);
                  }
                },
              }),
            ]),
            isOpen: selectionMaskCommand !== undefined,
            closeOnEsc: true,
            onToggle: (open: boolean) => {
              if (!open) closeSelectionMask();
            },
            buttons: [
              { label: t('button', 'cancel'), onclick: closeSelectionMask },
              {
                label:
                  selectionMaskCommand === 'deselectByMask'
                    ? t('pane', 'deselectMatching')
                    : t('pane', 'selectMatching'),
                onclick: () => applySelectionMask(attrs),
              },
            ],
          }),
        ],
      );
    },
  };
};
