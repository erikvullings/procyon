import m, { type FactoryComponent, type VnodeDOM } from 'mithril';
import { linkIcon } from '../../components/tabler-icons';
import { t } from '../../i18n';
import { formatDateTime } from '../../i18n/format';
import type { EntryId, EntrySummary, LoadingState } from '../../models';
import type { DropEventState, DropModifiers } from '../drag-drop/drag-drop';
import {
  beginPointerFileDrag,
  consumePointerFileDragClick,
  registerPointerFileDropTarget,
} from '../drag-drop/pointer-file-drag';
import type { SpringTarget } from '../drag-drop/spring-load';
import type { ActiveSourceState } from '../operations/operation-state';
import { isParentEntry } from '../panes/parent-entry';
import {
  activeSourceLabel,
  type CursorClickModifiers,
  type DirectoryEntrySource,
} from './directory-table';
import { entryIcon } from './entry-icons';
import {
  CAPTION_LINE_HEIGHT_PX,
  captionBlockHeight,
  captionFieldsFor,
  captionLines,
  needsImageSummary,
} from './image-caption';
import { type ImageSummaryViewport, isMediaEntry, summaryKey } from './image-summary-loader';
import type { NativeIconLoader } from './native-icon-loader';
import {
  bucketKeyOfDay,
  type GridLine,
  layoutPhotoLines,
  occupiedDays,
  type TakenAtLookup,
  TIMELINE_AXES,
  TIMELINE_GRANULARITIES,
  type TimelineAxis,
  type TimelineGranularity,
} from './photo-grouping';
import {
  aspectRatioOf,
  clampRowHeight,
  isPhotoEntry,
  justifyRows,
  MAX_ROW_HEIGHT,
  MIN_ROW_HEIGHT,
  type PhotosRowsRef,
  type PhotosViewState,
  ROW_HEIGHT_STEP,
  scrollTopToReveal,
  visibleRows,
} from './photos-layout';
import type { GridPictureInfo } from './picture-info';
import { pictureTooltip } from './picture-tooltip';
import type { ThumbnailLoader, ThumbnailSize, ThumbnailViewport } from './thumbnail-loader';
import { monthOfBucketKey, timelineCalendar } from './timeline-calendar';
import { calculateVisibleWindow } from './windowing';
import './directory-grid.css';

const DEFAULT_TILE_WIDTH = 128;
const DEFAULT_TILE_HEIGHT = 148;
const DEFAULT_VIEWPORT_HEIGHT = 300;
const DEFAULT_VIEWPORT_WIDTH = 300;
const DEFAULT_OVERSCAN = 1;
const DAY_HEADER_HEIGHT = 40;
/** Space between pictures and around the Photos view's rows. */
const PHOTO_GAP = 4;
/** Most picture sizes remembered for layout; a larger folder just starts learning them again. */
const MAX_REMEMBERED_SIZES = 50_000;

/** Icon/grid-view mode a pane can be switched to (task 0134). Reuses
 * {@link ThumbnailSize} directly since a tile's on-disk thumbnail size and
 * its on-screen tile size are the same three steps. */
export type GridIconSize = ThumbnailSize;

/** How a folder tile shows the cover art found inside the folder (task 0346). */
export type FolderThumbnailStyle = 'off' | 'plain' | 'cdCase';

/** The justified Photos layout of a grid (task 0450): rows of pictures at their own aspect ratios. */
export interface DirectoryGridPhotos extends PhotosViewState {
  /** The person changed the row height or the non-picture toggle; the host keeps the choice per tab. */
  readonly onChange: (next: PhotosViewState) => void;
  /** Receives the laid-out rows after every render, for row-aware keyboard navigation. */
  readonly rowsRef?: PhotosRowsRef;
  /** More controls for the Photos toolbar (culling, task 0518). */
  readonly tools?: () => m.Children;
}

/** Rendering inputs, mirroring `DirectoryTableAttrs` (task 0024) closely
 * enough that a pane can swap between the two views with the same callback
 * wiring. Selection/cursor semantics, entry source and loading states are
 * shared with the table; only the layout (wrapping tiles instead of fixed
 * rows) differs. */
export interface DirectoryGridAttrs {
  readonly state: LoadingState;
  /** Display name of the directory being listed, used to name it in load errors. */
  readonly directoryName?: string;
  readonly source?: DirectoryEntrySource;
  readonly cursorIndex?: number;
  readonly contextTargetEntryId?: EntryId;
  readonly selectedEntryIds?: ReadonlySet<EntryId>;
  readonly cutEntryIds?: ReadonlySet<EntryId>;
  readonly activeSourceStates?: ReadonlyMap<string, ActiveSourceState>;
  readonly viewportHeight?: number;
  readonly overscan?: number;
  readonly label?: string;
  readonly iconSize?: GridIconSize;
  /** "Photo app mode" (task 0134): groups tiles into day sections with a header, derived from
   * each entry's `modifiedAt`. Only the entries already loaded into `source` can be grouped -
   * exactly like the plain grid, an unloaded tail triggers `onEndReached` rather than guessing. */
  readonly photoMode?: boolean;
  /** Justified Photos view (task 0450): images and videos in rows at their own aspect ratios,
   * everything else hidden (with a count and a toggle). Supersedes `photoMode` and `iconSize`. */
  readonly photos?: DirectoryGridPhotos;
  /** How coarsely photo mode groups (task 0313); `day` when unset. */
  readonly timelineGranularity?: TimelineGranularity;
  /** Which date places an entry on the timeline (task 0313); `modified` when unset. */
  readonly timelineAxis?: TimelineAxis;
  /** The person picked another granularity or date; the host keeps the choice per tab. */
  readonly onTimelineChange?: (granularity: TimelineGranularity, axis: TimelineAxis) => void;
  readonly nativeIconLoader?: NativeIconLoader;
  readonly thumbnailLoader?: ThumbnailLoader;
  readonly thumbnailAllowed?: (entry: EntrySummary) => boolean;
  /** Marks drawn over a tile: rating, flag, label, RAW+JPEG (task 0518). */
  readonly badges?: (entry: EntrySummary) => m.Children;
  /** Caption lines under tiles and the hover tooltip (task 0347). */
  readonly pictureInfo?: GridPictureInfo;
  /** How folders with cover art are drawn (task 0346); folders keep the plain icon when `off`. */
  readonly folderThumbnails?: FolderThumbnailStyle;
  readonly onCursorChange?: (index: number, modifiers?: CursorClickModifiers) => void;
  readonly onActivate?: (index: number) => void;
  readonly onRetry?: () => void;
  readonly onEndReached?: () => void;
  readonly onContextMenu?: (index: number | undefined, x: number, y: number) => void;
  readonly onDragStart?: (index: number, event: DragEvent) => void;
  readonly onDragOver?: (index: number | undefined, event: DropEventState) => boolean;
  readonly onDrop?: (index: number | undefined, event: DropEventState) => void;
  /** What hovering this entry during a drag opens. */
  readonly springTarget?: (index: number | undefined) => SpringTarget | undefined;
  readonly onPointerDragStart?: (index: number, event: DropModifiers) => void;
  readonly onPointerDragOut?: (index: number) => void | Promise<void>;
  readonly onPointerDragCancel?: () => void;
  readonly pointerDragEffect?: (event: DropModifiers) => 'copy' | 'move';
}

function tileDimensions(element: HTMLElement | undefined): { width: number; height: number } {
  const style = element === undefined ? undefined : getComputedStyle(element);
  const width = Number.parseFloat(style?.getPropertyValue('--fm-grid-tile-width') ?? '');
  const height = Number.parseFloat(style?.getPropertyValue('--fm-grid-tile-height') ?? '');
  return {
    width: Number.isFinite(width) && width > 0 ? width : DEFAULT_TILE_WIDTH,
    height: Number.isFinite(height) && height > 0 ? height : DEFAULT_TILE_HEIGHT,
  };
}

function thumbnailImage(src: string, onload?: (image: HTMLImageElement) => void): m.Vnode {
  return m('img.fm-grid-thumbnail', {
    src,
    alt: '',
    'aria-hidden': 'true',
    ...(onload === undefined
      ? {}
      : { onload: (event: Event) => onload(event.currentTarget as HTMLImageElement) }),
  });
}

/**
 * One grid row: an empty element that names its cells with `aria-owns`. The cells are one flat
 * keyed list, so a tile that changes row keeps its DOM node and its loaded picture.
 */
function gridRow(index: number, cellIds: readonly string[]): m.Vnode {
  return m('.fm-grid-row', {
    key: `row-${index}`,
    role: 'row',
    'aria-rowindex': index + 1,
    'aria-owns': cellIds.join(' '),
  });
}

/** How a tile is drawn in the Photos view: no caption, and the thumbnail reports its real size. */
interface PhotoTile {
  readonly onImageLoad: (image: HTMLImageElement) => void;
}

/** Thumbnails at least as large as the row's pictures (task 0450). */
function photoThumbnailSize(rowHeight: number): GridIconSize {
  return rowHeight > 160 ? 'large' : 'medium';
}

function stateView(attrs: DirectoryGridAttrs): m.Children | undefined {
  if (attrs.state.type === 'loading') {
    if ((attrs.source?.length ?? 0) > 0) return undefined;
    return m(
      '.fm-directory-state',
      { role: 'status', 'aria-live': 'polite' },
      t('table', 'loadingDirectory'),
    );
  }
  if (attrs.state.type === 'error') {
    const genericMessage =
      attrs.directoryName === undefined || attrs.directoryName.length === 0
        ? t('table', 'unableToLoad')
        : t('table', 'unableToLoadNamed', { name: attrs.directoryName });
    const detail = attrs.state.message.trim();
    return m('.fm-directory-state.fm-directory-error', { role: 'alert' }, [
      m('strong', genericMessage),
      detail.length > 0 ? m('span', detail) : undefined,
      attrs.onRetry === undefined
        ? undefined
        : m(
            'button.fm-directory-retry',
            { type: 'button', onclick: attrs.onRetry },
            t('table', 'retry'),
          ),
    ]);
  }
  if (attrs.state.type === 'idle') {
    return m('.fm-directory-state', { role: 'status' }, t('table', 'notLoaded'));
  }
  // With culling tools the toolbar stays, or a filter that hides everything could not be undone.
  if ((attrs.source?.length ?? 0) === 0 && attrs.photos?.tools === undefined) {
    return m('.fm-directory-state', { role: 'status' }, t('pane', 'emptyDirectory'));
  }
  return undefined;
}

let gridCount = 0;

/** Virtualized thumbnail grid: rows of tiles, windowed the same way the
 * directory table windows fixed rows (task 0134) - a "row" here is a
 * horizontal band of tiles rather than one entry, computed from how many
 * tiles fit across the measured viewport width. */
export const DirectoryGrid: FactoryComponent<DirectoryGridAttrs> = () => {
  gridCount += 1;
  /** Makes tile ids unique when several panes show a grid. */
  const gridId = `fm-grid-${gridCount}`;
  const tileId = (index: number): string => `${gridId}-${index}`;
  let element: HTMLElement | undefined;
  /** Where each timeline bucket starts in the scrolled content, from the last photo-mode layout. */
  let timelineStops: { key: string; label: string; top: number }[] = [];
  /** Days with entries on the chosen axis, for the calendar. */
  let timelineDays = new Set<string>();
  let calendarOpen = false;
  /** The month the calendar shows once the user paged it; follows the current bucket until then. */
  let calendarMonth: string | undefined;
  /** Capture times read so far by file version, `null` when a file has none (axis `taken`). */
  const takenByKey = new Map<string, string | null>();
  /** Real picture sizes learned from summaries and thumbnails, by file version, for the Photos layout. */
  const knownSizes = new Map<string, { width: number; height: number }>();
  /** Photos view: the cursor the view last scrolled to, so it follows the keyboard but not the wheel. */
  let revealedCursorIndex: number | undefined;
  let photosOthersCount = 0;
  /** Row height while the slider is being dragged; committed (and persisted) on release. */
  let draftRowHeight: number | undefined;
  let currentAttrs: DirectoryGridAttrs | undefined;
  let unregisterPointerDropTarget: (() => void) | undefined;
  let scrollTop = 0;
  let thumbnailLoader: ThumbnailLoader | undefined;
  let thumbnailViewport: ThumbnailViewport | undefined;
  let summaryViewport: ImageSummaryViewport | undefined;
  let summaryLoaderInUse: GridPictureInfo['summaryLoader'] | undefined;

  function renderTile(
    attrs: DirectoryGridAttrs,
    size: GridIconSize,
    tileWidth: number,
    tileHeight: number,
    index: number,
    entry: EntrySummary,
    x: number,
    y: number,
    photo?: PhotoTile,
  ): m.Children {
    const cursor = index === attrs.cursorIndex;
    const selected = attrs.selectedEntryIds?.has(entry.id) ?? false;
    const activeSource =
      entry.kind === 'directory'
        ? attrs.activeSourceStates?.get(`${entry.location.providerId}:${entry.location.uri}`)
        : undefined;
    const folderStyle = attrs.folderThumbnails ?? 'off';
    const thumbnailDataUri =
      attrs.thumbnailAllowed?.(entry) === false ||
      (entry.kind === 'directory' && folderStyle === 'off')
        ? undefined
        : thumbnailViewport?.thumbnailDataUri(entry, size);
    const cdCase =
      thumbnailDataUri !== undefined && entry.kind === 'directory' && folderStyle === 'cdCase';
    const nativeIconDataUri = attrs.nativeIconLoader?.iconDataUri(entry);
    const captionFields = captionFieldsFor(size, attrs.pictureInfo?.captionFields);
    const captions =
      attrs.pictureInfo === undefined || captionFields.length === 0
        ? []
        : captionLines(
            captionFields,
            entry,
            needsImageSummary(captionFields) ? summaryViewport?.summaryFor(entry) : undefined,
            attrs.pictureInfo.formatSettings,
          );
    return m(
      '.fm-grid-tile',
      {
        key: entry.id,
        id: tileId(index),
        title: photo === undefined ? undefined : entry.name,
        role: 'gridcell',
        'aria-selected': selected ? 'true' : 'false',
        'data-entry-index': index,
        'data-active-source': activeSource,
        draggable:
          attrs.onPointerDragStart !== undefined
            ? false
            : attrs.onDragStart === undefined
              ? undefined
              : true,
        ondragstart: (event: DragEvent) => attrs.onDragStart?.(index, event),
        onpointerenter: (event: PointerEvent) =>
          pictureTooltip.schedule(
            entry,
            event.currentTarget as HTMLElement,
            attrs.pictureInfo,
            attrs.thumbnailLoader,
            event.buttons,
          ),
        onpointerleave: () => pictureTooltip.hide(),
        onpointerdown: (event: PointerEvent) => {
          if (attrs.onPointerDragStart === undefined) return;
          beginPointerFileDrag(event, {
            index,
            onStart: (sourceIndex, eventModifiers) =>
              attrs.onPointerDragStart?.(sourceIndex, eventModifiers),
            onNativeDragOut: (sourceIndex) => attrs.onPointerDragOut?.(sourceIndex),
            onCancel: () => attrs.onPointerDragCancel?.(),
            ...(attrs.pointerDragEffect === undefined
              ? {}
              : { effectForModifiers: attrs.pointerDragEffect }),
          });
        },
        ondragover: (event: DragEvent) => {
          if (attrs.onDragOver?.(index, event) !== true) return;
          event.preventDefault();
        },
        ondrop: (event: DragEvent) => {
          event.preventDefault();
          attrs.onDrop?.(index, event);
        },
        onclick: (event: MouseEvent) => {
          if (consumePointerFileDragClick()) return;
          attrs.onCursorChange?.(index, {
            shiftKey: event.shiftKey,
            ctrlKey: event.ctrlKey || event.metaKey,
          });
        },
        oncontextmenu: (event: MouseEvent) => {
          event.preventDefault();
          attrs.onContextMenu?.(index, event.clientX, event.clientY);
        },
        ondblclick: () => attrs.onActivate?.(index),
        class: [
          entry.hidden ? 'fm-hidden-entry' : '',
          cursor ? 'fm-cursor-tile' : '',
          selected ? 'fm-selected-tile' : '',
          attrs.contextTargetEntryId === entry.id ? 'fm-context-target-tile' : '',
          attrs.cutEntryIds?.has(entry.id) === true ? 'fm-cut-entry' : '',
          activeSource !== undefined ? 'fm-active-source' : '',
          photo === undefined ? '' : 'fm-photo-tile',
        ].join(' '),
        style: {
          transform: `translate(${x}px, ${y}px)`,
          width: `${tileWidth}px`,
          height: `${tileHeight}px`,
        },
      },
      [
        thumbnailDataUri !== undefined
          ? cdCase
            ? m('.fm-cd-case', thumbnailImage(thumbnailDataUri))
            : thumbnailImage(thumbnailDataUri, photo === undefined ? undefined : photo.onImageLoad)
          : nativeIconDataUri === undefined
            ? entryIcon(entry, { className: 'fm-grid-icon', size: 32 })
            : m('img.fm-grid-icon.fm-native-grid-icon', {
                src: nativeIconDataUri,
                alt: '',
                'aria-hidden': 'true',
              }),
        attrs.badges?.(entry),
        // What a screen reader calls the cell; pictures show no text of their own (task 0530).
        photo !== undefined || (attrs.photoMode === true && isMediaEntry(entry))
          ? m('span.fm-visually-hidden', cellDescription(entry, photo !== undefined))
          : undefined,
        entry.kind === 'symlink'
          ? m(
              'span.fm-grid-link-badge',
              { title: t('table', 'linkEntry'), 'aria-label': t('table', 'linkEntry') },
              linkIcon({ size: 14 }),
            )
          : undefined,
        photo === undefined
          ? m('span.fm-grid-tile-name', [
              entry.name,
              activeSource === undefined
                ? undefined
                : m('span.fm-source-state', ` · ${activeSourceLabel(activeSource)}`),
            ])
          : undefined,
        captionFields.length === 0 || photo !== undefined
          ? undefined
          : m(
              '.fm-grid-tile-captions',
              { style: { height: `${captionFields.length * CAPTION_LINE_HEIGHT_PX}px` } },
              captions.map((line) => m('span.fm-grid-tile-caption', { title: line }, line)),
            ),
      ],
    );
  }

  /** Capture times for the `taken` axis, read lazily through the picture-summary loader the grid
   * already uses for captions. Files not read yet (or without EXIF) fall back to their modification
   * time and move into place as their summaries arrive. Results are kept here, not only in the
   * loader's bounded cache, so a folder larger than that cache is not read over and over. */
  function takenAtLookup(attrs: DirectoryGridAttrs, axis: TimelineAxis): TakenAtLookup | undefined {
    const loader = attrs.pictureInfo?.summaryLoader;
    if (axis !== 'taken' || loader === undefined) {
      takenByKey.clear();
      return undefined;
    }
    return (entry) => {
      if (!isMediaEntry(entry)) return undefined;
      const key = summaryKey(entry);
      const known = takenByKey.get(key);
      if (known !== undefined) return known;
      const summary = loader.summaryFor(entry);
      if (summary === undefined) return undefined;
      const taken = summary.takenAt ?? null;
      takenByKey.set(key, taken);
      return taken;
    };
  }

  /** `name, date` in the Photos view; only the date where the name is already on screen. */
  function cellDescription(entry: EntrySummary, withName: boolean): string {
    const taken =
      withName && isMediaEntry(entry) ? summaryViewport?.summaryFor(entry)?.takenAt : undefined;
    const value = taken ?? entry.modifiedAt;
    const date = value === undefined ? undefined : new Date(value);
    const text = date === undefined || Number.isNaN(date.getTime()) ? '' : formatDateTime(date);
    return [withName ? entry.name : '', text].filter((part) => part !== '').join(', ');
  }

  /** Remembers a picture's size for the Photos layout; true when that changes what is known. */
  function rememberSize(entry: EntrySummary, width: number, height: number): boolean {
    if (!(width > 0) || !(height > 0)) return false;
    const key = summaryKey(entry);
    const known = knownSizes.get(key);
    if (known?.width === width && known.height === height) return false;
    if (knownSizes.size >= MAX_REMEMBERED_SIZES) knownSizes.clear();
    knownSizes.set(key, { width, height });
    return true;
  }

  /** Photos view toolbar (task 0450): row height, and the count of hidden non-picture files. */
  function photosBar(photos: DirectoryGridPhotos, othersCount: number): m.Children {
    return m('.fm-photos-bar', { role: 'toolbar', 'aria-label': t('photos', 'toolbar') }, [
      m('label.fm-photos-row-height', [
        m('span', t('photos', 'rowHeight')),
        m('input', {
          type: 'range',
          min: MIN_ROW_HEIGHT,
          max: MAX_ROW_HEIGHT,
          step: ROW_HEIGHT_STEP,
          value: draftRowHeight ?? photos.rowHeight,
          oninput: (event: Event) => {
            draftRowHeight = clampRowHeight(
              Number((event.currentTarget as HTMLInputElement).value),
            );
          },
          onchange: (event: Event) => {
            draftRowHeight = undefined;
            photos.onChange({
              rowHeight: clampRowHeight(Number((event.currentTarget as HTMLInputElement).value)),
              showOthers: photos.showOthers,
            });
          },
        }),
      ]),
      photos.tools?.(),
      othersCount === 0
        ? undefined
        : m('.fm-photos-others', [
            m(
              'span',
              { role: 'status' },
              t('photos', photos.showOthers ? 'othersShown' : 'othersHidden', othersCount),
            ),
            m(
              'button.fm-photos-others-toggle',
              {
                type: 'button',
                'aria-pressed': String(photos.showOthers),
                onclick: () =>
                  photos.onChange({
                    rowHeight: clampRowHeight(photos.rowHeight),
                    showOthers: !photos.showOthers,
                  }),
              },
              t('photos', photos.showOthers ? 'hideOthers' : 'showOthers'),
            ),
          ]),
    ]);
  }

  /** The bucket the top of the view is in: the last one that starts at or above it. */
  function currentStop(): number {
    let current = 0;
    timelineStops.forEach((stop, index) => {
      if (stop.top <= scrollTop + 1) current = index;
    });
    return current;
  }

  function jumpToStop(index: number): void {
    const stop = timelineStops[index];
    if (stop === undefined || element === undefined) return;
    element.scrollTop = stop.top;
    scrollTop = element.scrollTop;
    m.redraw();
  }

  /** Photo mode's timeline bar (task 0313): granularity and date choice, previous and next
   * bucket, and one chip per occupied bucket that jumps there and marks where you are. */
  function timelineBar(attrs: DirectoryGridAttrs): m.Children {
    const granularity = attrs.timelineGranularity ?? 'day';
    const axis = attrs.timelineAxis ?? 'modified';
    const current = currentStop();
    const choose = (nextGranularity: TimelineGranularity, nextAxis: TimelineAxis) => () => {
      attrs.onTimelineChange?.(nextGranularity, nextAxis);
      if (element !== undefined) element.scrollTop = 0;
      scrollTop = 0;
    };
    const bar = m(
      '.fm-timeline-bar',
      { role: 'toolbar', 'aria-label': t('photoGrouping', 'timeline') },
      [
        m(
          '.fm-timeline-group',
          { role: 'group', 'aria-label': t('photoGrouping', 'groupBy') },
          TIMELINE_GRANULARITIES.map((option) =>
            m(
              'button.fm-timeline-option',
              {
                type: 'button',
                'aria-pressed': String(option === granularity),
                onclick: choose(option, axis),
              },
              t('photoGrouping', `granularity_${option}`),
            ),
          ),
        ),
        m(
          '.fm-timeline-group',
          { role: 'group', 'aria-label': t('photoGrouping', 'dateUsed') },
          TIMELINE_AXES.map((option) =>
            m(
              'button.fm-timeline-option',
              {
                type: 'button',
                'aria-pressed': String(option === axis),
                onclick: choose(granularity, option),
              },
              t('photoGrouping', `axis_${option}`),
            ),
          ),
        ),
        m(
          'button.fm-timeline-step',
          {
            type: 'button',
            title: t('photoGrouping', 'previousPeriod'),
            'aria-label': t('photoGrouping', 'previousPeriod'),
            disabled: current <= 0,
            onclick: () => jumpToStop(current - 1),
          },
          '‹',
        ),
        m(
          'button.fm-timeline-step',
          {
            type: 'button',
            title: t('photoGrouping', 'nextPeriod'),
            'aria-label': t('photoGrouping', 'nextPeriod'),
            disabled: current >= timelineStops.length - 1,
            onclick: () => jumpToStop(current + 1),
          },
          '›',
        ),
        m(
          'button.fm-timeline-option',
          {
            type: 'button',
            'aria-pressed': String(calendarOpen),
            'aria-expanded': String(calendarOpen),
            onclick: () => {
              calendarOpen = !calendarOpen;
            },
          },
          t('photoGrouping', 'calendar'),
        ),
        m(
          '.fm-timeline-strip',
          timelineStops.map((stop, index) =>
            m(
              'button.fm-timeline-chip',
              {
                key: stop.key,
                type: 'button',
                title: stop.label,
                'aria-current': index === current ? 'true' : undefined,
                onclick: () => jumpToStop(index),
              },
              stop.key,
            ),
          ),
        ),
      ],
    );
    const currentKey = timelineStops[current]?.key;
    const shownMonth =
      calendarMonth ?? (currentKey === undefined ? undefined : monthOfBucketKey(currentKey));
    if (!calendarOpen || shownMonth === undefined) return bar;
    return [
      bar,
      timelineCalendar({
        month: shownMonth,
        occupied: timelineDays,
        isCurrent: (day) => bucketKeyOfDay(day, granularity) === currentKey,
        onMonthChange: (month) => {
          calendarMonth = month;
        },
        onPick: (day) => {
          const key = bucketKeyOfDay(day, granularity);
          const index = timelineStops.findIndex((stop) => stop.key === key);
          calendarMonth = undefined;
          if (index >= 0) jumpToStop(index);
        },
      }),
    ];
  }

  return {
    onremove: () => {
      thumbnailViewport?.dispose();
      summaryViewport?.dispose();
      pictureTooltip.hide();
      unregisterPointerDropTarget?.();
    },
    view: ({ attrs }) => {
      currentAttrs = attrs;
      if (attrs.thumbnailLoader !== thumbnailLoader) {
        thumbnailViewport?.dispose();
        thumbnailLoader = attrs.thumbnailLoader;
        thumbnailViewport = thumbnailLoader?.createViewport();
      }
      thumbnailViewport?.beginFrame();
      if (attrs.pictureInfo?.summaryLoader !== summaryLoaderInUse) {
        summaryViewport?.dispose();
        summaryLoaderInUse = attrs.pictureInfo?.summaryLoader;
        summaryViewport = summaryLoaderInUse?.createViewport();
      }
      summaryViewport?.beginFrame();
      const state = stateView(attrs);
      const source = attrs.source;
      const size: GridIconSize = attrs.iconSize ?? 'medium';
      const { width: tileWidth, height: baseTileHeight } = tileDimensions(element);
      // Captions make every tile the same amount taller; the small size shows none.
      const tileHeight =
        baseTileHeight +
        captionBlockHeight(captionFieldsFor(size, attrs.pictureInfo?.captionFields).length);
      const viewportHeight =
        attrs.viewportHeight ?? (element?.clientHeight || DEFAULT_VIEWPORT_HEIGHT);
      const viewportWidth = element?.clientWidth || DEFAULT_VIEWPORT_WIDTH;
      const columnsPerRow = Math.max(1, Math.floor(viewportWidth / tileWidth));
      const entryCount = source?.length ?? 0;

      const rows: m.Vnode[] = [];
      /** Tiles and day headers of every visible row, in reading order. */
      const tiles: m.Children[] = [];
      let rowCountTotal = 0;
      let cursorRendered = false;
      let sawUnloadedEntry = false;
      let contentHeight = 0;

      const photos = attrs.photos;
      if (photos !== undefined) {
        const rowHeight = clampRowHeight(draftRowHeight ?? photos.rowHeight);
        const shown: { index: number; entry: EntrySummary }[] = [];
        photosOthersCount = 0;
        if (source !== undefined && state === undefined) {
          for (let index = 0; index < entryCount; index += 1) {
            const entry = source.entryAt(index);
            if (entry === undefined) {
              sawUnloadedEntry = true;
              break;
            }
            if (isParentEntry(entry.id)) continue;
            if (!isPhotoEntry(entry)) {
              photosOthersCount += 1;
              if (!photos.showOthers) continue;
            }
            shown.push({ index, entry });
          }
        }
        const layout = justifyRows(
          shown.map(({ entry }) => {
            if (!isPhotoEntry(entry)) return 1;
            const known = knownSizes.get(summaryKey(entry));
            return aspectRatioOf(known?.width, known?.height);
          }),
          {
            width: Math.max(1, viewportWidth - 2 * PHOTO_GAP),
            targetHeight: rowHeight,
            gap: PHOTO_GAP,
          },
        );
        if (attrs.cursorIndex !== revealedCursorIndex) {
          revealedCursorIndex = attrs.cursorIndex;
          const position = shown.findIndex(({ index }) => index === attrs.cursorIndex);
          const row = position < 0 ? undefined : layout.rowOfItem[position];
          const target =
            row === undefined
              ? undefined
              : scrollTopToReveal(layout, row, scrollTop, viewportHeight);
          if (target !== undefined && element !== undefined) {
            element.scrollTop = target;
            scrollTop = target;
          }
        }
        contentHeight = layout.totalHeight + 2 * PHOTO_GAP;
        if (photos.rowsRef !== undefined) {
          photos.rowsRef.rows = layout.rows.map((row) =>
            row.items.flatMap((item) => {
              const shownEntry = shown[item.index];
              return shownEntry === undefined
                ? []
                : [{ index: shownEntry.index, center: item.left + item.width / 2 }];
            }),
          );
          photos.rowsRef.pageRows = Math.max(
            1,
            Math.floor(viewportHeight / (rowHeight + PHOTO_GAP)),
          );
        }
        const range = visibleRows(
          layout,
          scrollTop,
          viewportHeight,
          (attrs.overscan ?? DEFAULT_OVERSCAN) * rowHeight,
        );
        rowCountTotal = layout.rows.length;
        const thumbnailSize = photoThumbnailSize(rowHeight);
        let learnedSize = false;
        for (let rowIndex = range.start; rowIndex < range.end; rowIndex += 1) {
          const row = layout.rows[rowIndex];
          if (row === undefined) continue;
          const cellIds: string[] = [];
          for (const item of row.items) {
            const shownEntry = shown[item.index];
            if (shownEntry === undefined) continue;
            const { index, entry } = shownEntry;
            const isPhoto = isPhotoEntry(entry);
            if (isPhoto) {
              const summary = summaryViewport?.summaryFor(entry);
              if (summary?.width != null && summary.height != null) {
                learnedSize = rememberSize(entry, summary.width, summary.height) || learnedSize;
              }
            }
            cursorRendered ||= index === attrs.cursorIndex;
            cellIds.push(tileId(index));
            tiles.push(
              renderTile(
                attrs,
                thumbnailSize,
                item.width,
                row.height,
                index,
                entry,
                PHOTO_GAP + item.left,
                PHOTO_GAP + row.top,
                isPhoto
                  ? {
                      onImageLoad: (image) => {
                        rememberSize(entry, image.naturalWidth, image.naturalHeight);
                      },
                    }
                  : undefined,
              ),
            );
          }
          rows.push(gridRow(rowIndex, cellIds));
        }
        if (learnedSize) m.redraw();
      } else if (attrs.photoMode === true) {
        const loadedEntries: EntrySummary[] = [];
        if (source !== undefined && state === undefined) {
          for (let index = 0; index < entryCount; index += 1) {
            const entry = source.entryAt(index);
            if (entry === undefined) {
              sawUnloadedEntry = true;
              break;
            }
            loadedEntries.push(entry);
          }
        }
        const granularity = attrs.timelineGranularity ?? 'day';
        const axis = attrs.timelineAxis ?? 'modified';
        const takenAt = takenAtLookup(attrs, axis);
        const lines: GridLine[] = layoutPhotoLines(
          loadedEntries,
          columnsPerRow,
          granularity,
          axis,
          takenAt,
        );
        timelineDays = occupiedDays(loadedEntries, axis, takenAt);
        const lineHeights = lines.map((line) =>
          line.kind === 'header' ? DAY_HEADER_HEIGHT : tileHeight,
        );
        const lineOffsets: number[] = [];
        let cursorY = 0;
        for (const height of lineHeights) {
          lineOffsets.push(cursorY);
          cursorY += height;
        }
        contentHeight = cursorY;
        timelineStops = [];
        lines.forEach((line, lineIndex) => {
          const top = lineOffsets[lineIndex];
          if (line.kind === 'header' && top !== undefined) {
            timelineStops.push({ key: line.key, label: line.label, top });
          }
        });
        const overscanPx = (attrs.overscan ?? DEFAULT_OVERSCAN) * tileHeight;
        const viewStart = scrollTop - overscanPx;
        const viewEnd = scrollTop + viewportHeight + overscanPx;
        rowCountTotal = lines.length;
        for (let lineIndex = 0; lineIndex < lines.length; lineIndex += 1) {
          const line = lines[lineIndex];
          const top = lineOffsets[lineIndex];
          const height = lineHeights[lineIndex];
          if (line === undefined || top === undefined || height === undefined) continue;
          if (top + height < viewStart || top > viewEnd) continue;
          if (line.kind === 'header') {
            const id = `${gridId}-header-${lineIndex}`;
            tiles.push(
              m(
                '.fm-grid-day-header',
                {
                  key: `header:${line.key}`,
                  id,
                  role: 'rowheader',
                  style: { transform: `translateY(${top}px)`, height: `${height}px` },
                },
                line.label,
              ),
            );
            rows.push(gridRow(lineIndex, [id]));
          } else {
            const cellIds: string[] = [];
            line.indices.forEach((index, col) => {
              const entry = loadedEntries[index];
              if (entry === undefined) return;
              cursorRendered ||= index === attrs.cursorIndex;
              cellIds.push(tileId(index));
              tiles.push(
                renderTile(attrs, size, tileWidth, tileHeight, index, entry, col * tileWidth, top),
              );
            });
            rows.push(gridRow(lineIndex, cellIds));
          }
        }
      } else {
        const rowCount = Math.ceil(entryCount / columnsPerRow);
        const window =
          source === undefined
            ? undefined
            : calculateVisibleWindow({
                entryCount: rowCount,
                rowHeight: tileHeight,
                scrollTop,
                viewportHeight,
                overscan: attrs.overscan ?? DEFAULT_OVERSCAN,
              });
        rowCountTotal = rowCount;
        if (source !== undefined && window !== undefined && state === undefined) {
          for (let row = window.start; row < window.end; row += 1) {
            const cellIds: string[] = [];
            const startIndex = row * columnsPerRow;
            const endIndex = Math.min(entryCount, startIndex + columnsPerRow);
            for (let index = startIndex; index < endIndex; index += 1) {
              const entry = source.entryAt(index);
              if (entry === undefined) {
                sawUnloadedEntry = true;
                continue;
              }
              cursorRendered ||= index === attrs.cursorIndex;
              cellIds.push(tileId(index));
              tiles.push(
                renderTile(
                  attrs,
                  size,
                  tileWidth,
                  tileHeight,
                  index,
                  entry,
                  (index - startIndex) * tileWidth,
                  window.offsetTop + (row - window.start) * tileHeight,
                ),
              );
            }
            if (cellIds.length > 0) rows.push(gridRow(row, cellIds));
          }
        }
        contentHeight = window?.totalHeight ?? 0;
      }
      if (sawUnloadedEntry) attrs.onEndReached?.();
      thumbnailViewport?.endFrame();
      summaryViewport?.endFrame();

      const photosEmpty =
        photos !== undefined &&
        state === undefined &&
        tiles.length === 0 &&
        (entryCount > 0 || photos.tools !== undefined);
      return m(
        '.fm-directory-grid',
        { class: `fm-grid-icon-size-${size}${photos === undefined ? '' : ' fm-photos-grid'}` },
        [
          state,
          photos !== undefined && state === undefined
            ? photosBar(photos, photosOthersCount)
            : undefined,
          photosEmpty && !sawUnloadedEntry
            ? m('.fm-directory-state', { role: 'status' }, t('photos', 'noPhotos'))
            : undefined,
          attrs.photoMode === true && photos === undefined && state === undefined
            ? timelineBar(attrs)
            : undefined,
          m(
            '.fm-directory-grid-viewport',
            {
              role: 'grid',
              'aria-label': attrs.label,
              'aria-rowcount': rowCountTotal,
              'aria-activedescendant': cursorRendered
                ? `${gridId}-${attrs.cursorIndex}`
                : undefined,
              tabindex: 0,
              oncreate: (vnode: VnodeDOM) => {
                element = vnode.dom as HTMLElement;
                unregisterPointerDropTarget = registerPointerFileDropTarget(element, {
                  onDragOver: (index, event) => currentAttrs?.onDragOver?.(index, event) ?? false,
                  onDrop: (index, event) => currentAttrs?.onDrop?.(index, event),
                  springTarget: (index) => currentAttrs?.springTarget?.(index),
                });
              },
              onscroll: (event: UIEvent) => {
                const target = event.currentTarget as HTMLElement;
                scrollTop = target.scrollTop;
                pictureTooltip.hide();
                const nearBottom =
                  target.scrollTop + target.clientHeight >= target.scrollHeight - tileHeight * 2;
                if (nearBottom) attrs.onEndReached?.();
                m.redraw();
              },
            },
            state === undefined
              ? m('.fm-directory-grid-content', { style: { height: `${contentHeight}px` } }, [
                  m('.fm-grid-rows', rows),
                  m('.fm-grid-cells', tiles),
                ])
              : undefined,
          ),
        ],
      );
    },
  };
};
