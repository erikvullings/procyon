import m, { type FactoryComponent, type VnodeDOM } from 'mithril';
import { toast } from 'mithril-materialized';
import { technicalTextInputAttrs } from '../../a11y/technical-text-input';
import type { IconBackground } from '../../components/icons';
import {
  checkIcon,
  chevronDownIcon,
  cloudIcon,
  copyIcon,
  downloadIcon,
  eyeOffIcon,
  linkIcon,
} from '../../components/tabler-icons';
import { tooltip } from '../../components/tooltip';
import { type EnglishCatalogue, errorText, t } from '../../i18n';
import type {
  EntryId,
  EntrySummary,
  GitFileStatus,
  LoadingState,
  SortDescriptor,
} from '../../models';
import { writeSystemClipboardText } from '../clipboard/copy-selection-actions';
import type { DropEventState, DropModifiers } from '../drag-drop/drag-drop';
import {
  beginPointerFileDrag,
  consumePointerFileDragClick,
  registerPointerFileDropTarget,
} from '../drag-drop/pointer-file-drag';
import type { SpringTarget } from '../drag-drop/spring-load';
import {
  DEFAULT_ENTRY_FORMAT_SETTINGS,
  type EntryFormatSettings,
  formatEntryModifiedAt,
  formatEntrySize,
} from '../entry-formatting/entry-formatting';
import type { ActiveSourceState } from '../operations/operation-state';
import { isParentEntry } from '../panes/parent-entry';
import { fileAgeColumn } from '../plugin-columns/file-age-column';
import { entryIcon } from './entry-icons';
import { extensionGroupKey, hubParentFolderName } from './extension-groups';
import type { FileTagsLoader } from './file-tags-loader';
import { finderTagColorSwatch } from './finder-tag-colors';
import type { FinderTagsLoader } from './finder-tags-loader';
import type { NativeIconLoader } from './native-icon-loader';
import type { GridPictureInfo } from './picture-info';
import { pictureTooltip } from './picture-tooltip';
import type { ThumbnailLoader } from './thumbnail-loader';
import { calculateVisibleWindow, scrollOffsetForIndex } from './windowing';
import './directory-table.css';
import { isPaneFocused, isWindowBlurred } from '../../themes/window-focus';

const DEFAULT_ROW_HEIGHT = 20;
const DEFAULT_VIEWPORT_HEIGHT = 300;
const DEFAULT_OVERSCAN = 1;
const MIN_COLUMN_WIDTH = 60;

export function activeSourceLabel(state: ActiveSourceState): string {
  switch (state) {
    case 'move':
      return t('shell', 'movingFolder');
    case 'delete':
      return t('shell', 'deletingFolder');
    case 'paused':
      return t('shell', 'folderOperationPaused');
    case 'waiting':
      return t('shell', 'folderOperationWaiting');
  }
}

/** A PDF's first-page render, or a video/comic's first frame/page, reads as a nice preview at
 * grid-tile size but not at this 16px list-row size - fetching/decoding one here is wasted work
 * for a result the user won't be able to make out. Fall through to the native/generic icon
 * instead; grid view is unaffected. Plain images (including svg) stay thumbnailed even this
 * small, since a tiny real image is still a legible preview of itself. */
/**
 * Cloud badge for a file's availability (task 0164): a cloud for an online-only placeholder, a
 * download arrow while it is being fetched, and a check for a local copy that iCloud can also
 * keep. Local and unreported entries get no badge.
 */
function availabilityBadge(availability: EntrySummary['availability']): m.Children {
  switch (availability) {
    case 'onlineOnly':
      return m(
        'span.fm-availability-indicator.fm-directory-availability',
        { title: t('table', 'onlineOnly'), 'aria-label': t('table', 'onlineOnly') },
        cloudIcon({ size: 14 }),
      );
    case 'downloading':
      return m(
        'span.fm-availability-indicator.fm-directory-availability',
        { title: t('table', 'downloading'), 'aria-label': t('table', 'downloading') },
        downloadIcon({ size: 14 }),
      );
    case 'localEvictable':
      return m(
        'span.fm-availability-indicator.fm-directory-availability',
        { title: t('table', 'localCopyInCloud'), 'aria-label': t('table', 'localCopyInCloud') },
        checkIcon({ size: 14 }),
      );
    default:
      return undefined;
  }
}

/** Formats whose thumbnail is too costly to make for a 16px list icon. */
const LIST_VIEW_THUMBNAIL_SKIP_EXTENSIONS = new Set([
  'pdf',
  'mp4',
  'm4v',
  'mov',
  'mkv',
  'webm',
  'avi',
  'wmv',
  'mpg',
  'mpeg',
  '3gp',
  'flv',
  'cbz',
  'cbr',
]);

function listEntryIcon(
  entry: EntrySummary,
  nativeIconLoader?: NativeIconLoader,
  thumbnailLoader?: ThumbnailLoader,
  background: IconBackground = 'pane',
): m.Children {
  const skipThumbnail = LIST_VIEW_THUMBNAIL_SKIP_EXTENSIONS.has(
    (entry.extension ?? '').toLocaleLowerCase(),
  );
  const thumbnailDataUri = skipThumbnail
    ? undefined
    : thumbnailLoader?.thumbnailDataUri(entry, 'small');
  if (thumbnailDataUri !== undefined) {
    return m('img.fm-entry-icon.fm-thumbnail-entry-icon', {
      src: thumbnailDataUri,
      width: 16,
      height: 16,
      alt: '',
      'aria-hidden': 'true',
    });
  }

  const nativeIconDataUri = nativeIconLoader?.iconDataUri(entry);
  return nativeIconDataUri === undefined
    ? entryIcon(entry, { className: 'fm-entry-icon', background })
    : m('img.fm-entry-icon.fm-native-entry-icon', {
        src: nativeIconDataUri,
        width: 16,
        height: 16,
        alt: '',
        'aria-hidden': 'true',
      });
}

type DirectoryDisplayRow =
  | {
      readonly type: 'group';
      readonly label: string;
      readonly path: string;
      readonly key: string;
      readonly entryIndex: number;
      /** Files in the group, shown in the heading of extension groups. */
      readonly count?: number;
    }
  | { readonly type: 'entry'; readonly entry: EntrySummary; readonly entryIndex: number };

function groupKey(entry: EntrySummary): string {
  const uri = new URL(entry.location.uri);
  return `${entry.location.providerId}:${uri.host}:${parentPath(entry)}`;
}

/** The group an entry falls in: its extension in the document hub, else its parent folder. */
function entryGroupKey(entry: EntrySummary, byExtension: boolean): string {
  return byExtension ? `ext:${extensionGroupKey(entry)}` : groupKey(entry);
}

function fullParentPath(entry: EntrySummary): string {
  if (entry.location.providerId === 'local' || entry.location.providerId === 'mock') {
    return parentPath(entry);
  }
  const uri = entry.location.uri;
  return decodeURIComponent(uri.slice(0, uri.lastIndexOf('/')));
}

function directoryDisplayRows(
  source: DirectoryEntrySource,
  collapsed?: ReadonlySet<string>,
  byExtension = false,
): readonly DirectoryDisplayRow[] {
  const rows: DirectoryDisplayRow[] = [];
  let previousKey: string | undefined;
  const counts = new Map<string, number>();
  if (byExtension) {
    for (let index = 0; index < (source.loadedLength ?? source.length); index += 1) {
      const entry = source.entryAt(index);
      if (entry === undefined) break;
      counts.set(extensionGroupKey(entry), (counts.get(extensionGroupKey(entry)) ?? 0) + 1);
    }
  }
  for (let index = 0; index < (source.loadedLength ?? source.length); index += 1) {
    const entry = source.entryAt(index);
    if (entry === undefined) break;
    if (isParentEntry(entry.id)) {
      rows.push({ type: 'entry', entry, entryIndex: index });
      previousKey = undefined;
      continue;
    }
    const extension = byExtension ? extensionGroupKey(entry) : undefined;
    const label =
      extension === undefined
        ? parentPathLabel(entry)
        : extension === ''
          ? t('table', 'noExtensionGroup')
          : extension;
    const path = extension === undefined ? fullParentPath(entry) : label;
    const key = extension === undefined ? groupKey(entry) : `ext:${extension}`;
    if (key !== previousKey) {
      rows.push({
        type: 'group',
        label,
        path,
        key,
        entryIndex: index,
        ...(extension === undefined ? {} : { count: counts.get(extension) ?? 0 }),
      });
      previousKey = key;
    }
    if (!collapsed?.has(key)) rows.push({ type: 'entry', entry, entryIndex: index });
  }
  return rows;
}

/** A single column's persisted width, keyed by column id. */
export interface ColumnWidthEntry {
  readonly columnId: string;
  readonly width: number;
}

/** Random-access entry collection; large mock sources need not materialize an array. */
export interface DirectoryEntrySource {
  readonly length: number;
  /** Number of entries currently available without fetching another page. */
  readonly loadedLength?: number;
  entryAt(index: number): EntrySummary | undefined;
}

/** Adapts an ordinary directory snapshot to the random-access table surface.
 * `totalCount`, when larger than `entries.length`, lets the scrollbar/virtualized
 * content height reflect the directory's real size before every page has loaded. */
export function entryArraySource(
  entries: readonly EntrySummary[],
  totalCount?: number,
): DirectoryEntrySource {
  return {
    length: Math.max(totalCount ?? entries.length, entries.length),
    loadedLength: entries.length,
    entryAt: (index) => entries[index],
  };
}

/** Mouse modifiers held during a row click, for shift/ctrl range and toggle selection. */
export interface CursorClickModifiers {
  readonly shiftKey: boolean;
  readonly ctrlKey: boolean;
  /** Cmd on macOS: inserts the entry's path into the terminal (task 0333) instead of selecting. */
  readonly metaKey?: boolean;
}

/** Rendering inputs. Cursor and selection behavior are owned by tasks 0028/0029. */
export interface DirectoryTableAttrs {
  readonly state: LoadingState;
  /** Display name of the directory being listed, used to name it in load errors. */
  readonly directoryName?: string;
  readonly source?: DirectoryEntrySource;
  readonly cursorIndex?: number;
  readonly contextTargetEntryId?: EntryId;
  readonly centerCursor?: boolean;
  readonly selectedEntryIds?: ReadonlySet<EntryId>;
  readonly cutEntryIds?: ReadonlySet<EntryId>;
  readonly activeSourceStates?: ReadonlyMap<string, ActiveSourceState>;
  readonly active?: boolean;
  readonly viewportHeight?: number;
  readonly overscan?: number;
  readonly label?: string;
  readonly nameMatchPrefix?: string;
  /** Splits search-result names into compact parent-path and filename columns. */
  readonly showFullPath?: boolean;
  /** Inserts non-interactive parent-folder rows before groups; entry indices remain unchanged. */
  readonly groupByParent?: boolean;
  /** With `groupByParent`: headings are extensions with a file count, not parent folders. */
  readonly groupByExtension?: boolean;
  readonly homeDirectory?: string | undefined;
  /** Search-only collapsible parent headings; other grouped virtual folders stay unchanged. */
  readonly collapsibleGroups?: boolean;
  readonly groupScope?: string;
  readonly onGroupVisibilityChange?: (
    visibleEntryIndices: readonly number[] | undefined,
    relocateCursor: boolean,
  ) => void;
  readonly sort?: readonly SortDescriptor[];
  readonly onSortChange?: (sort: readonly SortDescriptor[]) => void;
  readonly formatSettings?: EntryFormatSettings;
  readonly nativeIconLoader?: NativeIconLoader;
  /** Overlays a downscaled preview onto the icon column for supported files (task 0134). */
  readonly thumbnailLoader?: ThumbnailLoader;
  /** Info tooltip of pictures, tracks and videos on the name cell (task 0347). */
  readonly pictureInfo?: GridPictureInfo;
  /** Suppresses previews for results whose indexed source is stale or unavailable. */
  readonly thumbnailAllowed?: (entry: EntrySummary) => boolean;
  /** Overlays Finder-tag color dots next to the name for supported hosts (task 0136). */
  readonly finderTagsLoader?: FinderTagsLoader;
  /** Overlays Procyon colour-tag dots next to the name (task 0330). */
  readonly fileTagsLoader?: FileTagsLoader;
  /** Enabled declarative plugin columns, already validated by the host. */
  readonly pluginColumns?: readonly DirectoryColumnDescriptor[];
  readonly onCursorChange?: (index: number, modifiers?: CursorClickModifiers) => void;
  readonly onActivate?: (index: number) => void;
  readonly onRetry?: () => void;
  readonly onEndReached?: () => void;
  readonly renamingEntryId?: EntryId;
  readonly renameValue?: string;
  readonly renameError?: string;
  readonly onRenameInput?: (value: string) => void;
  readonly onRenameCancel?: () => void;
  readonly onRenameCommit?: () => void;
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
  /** Persisted per-column widths; a column with no entry falls back to its default track. */
  readonly columnWidths?: readonly ColumnWidthEntry[];
  readonly onColumnWidthChange?: (columnId: string, width: number) => void;
  /** Restricts non-mandatory columns (everything but `core.name`) to this set; `undefined` shows
   * every column. `core.gitStatus` is controlled by `showGitStatusColumn` instead, regardless of
   * membership here. */
  readonly visibleColumnIds?: ReadonlySet<string>;
  /** Shows the Git-status column; only meaningful for directories inside a git repository, and
   * defaults to hidden even then (some users have no git projects). */
  readonly showGitStatusColumn?: boolean;
}

function readRowHeight(element: HTMLElement): number {
  const configured = Number.parseFloat(
    getComputedStyle(element).getPropertyValue('--fm-row-height'),
  );
  return Number.isFinite(configured) && configured > 0 ? configured : DEFAULT_ROW_HEIGHT;
}

/** The viewport reserves scrollbar space via `scrollbar-gutter: stable` (see
 * directory-table.css), so its content remains narrower than the header above it by the
 * platform's actual scrollbar width. Measuring and republishing that width as a CSS custom
 * property lets the header reserve the same amount via `padding-inline-end`, keeping every
 * column aligned whether or not the list is actually tall enough to need scrolling. */
function syncScrollbarWidth(viewport: HTMLElement): void {
  const width = viewport.offsetWidth - viewport.clientWidth;
  const table = viewport.parentElement;
  if (table === null) return;
  const current = table.style.getPropertyValue('--fm-scrollbar-width');
  const next = `${width}px`;
  if (current !== next) table.style.setProperty('--fm-scrollbar-width', next);
}

function fileExtension(entry: EntrySummary): string | undefined {
  if (entry.kind !== 'file') return undefined;
  if (entry.extension !== undefined && entry.extension.length > 0) return entry.extension;

  const separatorIndex = entry.name.lastIndexOf('.');
  return separatorIndex > 0 && separatorIndex < entry.name.length - 1
    ? entry.name.slice(separatorIndex + 1)
    : undefined;
}

function typeLabel(entry: EntrySummary): string {
  if (entry.kind === 'directory' || entry.kind === 'symlink') return '';
  return fileExtension(entry) ?? entry.mimeType ?? t('table', 'file');
}

function displayName(entry: EntrySummary, separateExtension: boolean): string {
  if (!separateExtension || entry.kind !== 'file') return entry.name;
  const extension = fileExtension(entry);
  if (extension === undefined || extension.length === 0) return entry.name;
  const suffix = `.${extension}`;
  if (
    entry.name.length <= suffix.length ||
    !entry.name.toLocaleLowerCase().endsWith(suffix.toLocaleLowerCase())
  ) {
    return entry.name;
  }
  return entry.name.slice(0, -suffix.length);
}

function rowId(entryId: EntryId): string {
  let hash = 2_166_136_261;
  for (const character of entryId) {
    hash ^= character.codePointAt(0) ?? 0;
    hash = Math.imul(hash, 16_777_619);
  }
  return `fm-directory-row-${(hash >>> 0).toString(36)}`;
}

export interface DirectoryColumnDescriptor {
  readonly id: string;
  readonly label: string;
  readonly cellClass: string;
  /** Overrides the shared `MIN_COLUMN_WIDTH` clamp for narrow columns (e.g. a one-letter badge). */
  readonly minWidth?: number;
  render(
    entry: EntrySummary,
    nameMatchPrefix?: string,
    formatSettings?: EntryFormatSettings,
    now?: number,
    nativeIconLoader?: NativeIconLoader,
    showFullPath?: boolean,
    thumbnailLoader?: ThumbnailLoader,
    finderTagsLoader?: FinderTagsLoader,
    previousEntry?: EntrySummary,
    separateExtension?: boolean,
    hubFolder?: string,
    iconBackground?: IconBackground,
    fileTagsLoader?: FileTagsLoader,
  ): m.Children;
}

function parentPath(entry: EntrySummary): string {
  try {
    const url = new URL(entry.location.uri);
    const path = decodeURIComponent(url.pathname);
    const separator = path.replace(/\/+$/u, '').lastIndexOf('/');
    return separator <= 0 ? '/' : path.slice(0, separator);
  } catch {
    return entry.location.uri;
  }
}

function hubFolderPath(entry: EntrySummary, homeDirectory?: string): string {
  const path = parentPath(entry);
  if (!entry.location.uri.startsWith('file:')) return path;
  const nativePath = path.replace(/^\/([A-Za-z]:)/u, '$1');
  const home = homeDirectory?.replaceAll('\\', '/').replace(/\/+$/u, '');
  if (home && nativePath === home) return '~/';
  if (home && nativePath.startsWith(`${home}/`)) return `~${nativePath.slice(home.length)}`;
  return nativePath;
}

export function parentPathLabel(entry: EntrySummary): string {
  const path = parentPath(entry);
  const { prefix, segments } = displayPathParts(path);
  if (prefix === '~') return segments.length === 0 ? '~' : `~/${segments.join('/')}`;
  if (prefix === '/') return `/${segments.join('/')}`;
  return [prefix, ...segments].filter(Boolean).join('/');
}

function displayPathParts(path: string): { prefix: string; segments: readonly string[] } {
  const homeRelative = path.replace(/^\/Users\/[^/]+(?=\/|$)/u, '~');
  if (homeRelative === '~') return { prefix: '~', segments: [] };
  if (homeRelative.startsWith('~/')) {
    return { prefix: '~', segments: homeRelative.slice(2).split('/') };
  }
  if (homeRelative.startsWith('/')) {
    return { prefix: '/', segments: homeRelative.slice(1).split('/').filter(Boolean) };
  }
  return { prefix: '', segments: homeRelative.split('/').filter(Boolean) };
}

interface CompactPathParts {
  readonly prefix: string;
  readonly collapsedSegments: number;
  readonly segments: readonly string[];
}

function pathGroupRoot(path: string): string {
  const homeGroup = path.match(/^\/Users\/[^/]+(?:\/[^/]+)?/u)?.[0];
  if (homeGroup !== undefined) return homeGroup;
  const volumeGroup = path.match(/^\/Volumes\/[^/]+/u)?.[0];
  if (volumeGroup !== undefined) return volumeGroup;
  return path.match(/^\/[^/]+/u)?.[0] ?? path;
}

function compactParentPath(entry: EntrySummary, previousEntry?: EntrySummary): CompactPathParts {
  const currentPath = parentPath(entry);
  const current = displayPathParts(currentPath);
  if (
    previousEntry === undefined ||
    pathGroupRoot(parentPath(previousEntry)) !== pathGroupRoot(currentPath)
  ) {
    return { ...current, collapsedSegments: 0 };
  }

  const previous = displayPathParts(parentPath(previousEntry));
  let collapsedSegments = 0;
  while (
    collapsedSegments < current.segments.length &&
    current.segments[collapsedSegments] === previous.segments[collapsedSegments]
  ) {
    collapsedSegments += 1;
  }
  if (collapsedSegments === 0) return { ...current, collapsedSegments: 0 };
  return {
    prefix: '',
    collapsedSegments,
    segments: current.segments.slice(collapsedSegments),
  };
}

const GIT_STATUS_LETTERS: Record<GitFileStatus, string> = {
  clean: '',
  modified: 'M',
  staged: 'S',
  untracked: 'U',
  ignored: 'I',
};

const GIT_STATUS_LABEL_KEYS: Record<GitFileStatus, keyof EnglishCatalogue['table']> = {
  clean: 'gitClean',
  modified: 'gitModified',
  staged: 'gitStaged',
  untracked: 'gitUntracked',
  ignored: 'gitIgnored',
};

const INITIAL_COLUMNS: readonly DirectoryColumnDescriptor[] = [
  {
    id: 'core.name',
    label: t('table', 'name'),
    cellClass: 'fm-directory-name',
    render: (
      entry,
      nameMatchPrefix,
      _formatSettings,
      _now,
      nativeIconLoader,
      showFullPath,
      thumbnailLoader,
      finderTagsLoader,
      previousEntry,
      separateExtension = false,
      hubFolder,
      iconBackground,
      fileTagsLoader,
    ) => {
      const searchResult =
        showFullPath === true && hubFolder === undefined && !isParentEntry(entry.id);
      const name = displayName(entry, separateExtension);
      const resultParentPath = searchResult ? parentPath(entry) : undefined;
      const displayedParentPath = searchResult
        ? compactParentPath(entry, previousEntry)
        : undefined;
      const finderTagDots = [
        ...(finderTagsLoader?.finderTags(entry)?.tags ?? []).map((tag) => ({
          color: tag.color,
          name: tag.name,
        })),
        ...(fileTagsLoader?.tags(entry) ?? []).map((tag) => ({
          color: tag.color,
          name: tag.name,
        })),
      ].flatMap((tag) => {
        const swatch = finderTagColorSwatch(tag.color);
        return swatch === undefined ? [] : [{ swatch, name: tag.name }];
      });
      const matchIndex =
        nameMatchPrefix === undefined
          ? -1
          : name.toLocaleLowerCase().indexOf(nameMatchPrefix.toLocaleLowerCase());
      const filename = m(
        searchResult || hubFolder !== undefined ? 'span.fm-search-result-name' : 'span',
        { title: hubFolder === undefined ? entry.name : undefined },
        matchIndex < 0 || nameMatchPrefix === undefined
          ? name
          : [
              name.slice(0, matchIndex),
              m(
                'span.fm-typeahead-match',
                name.slice(matchIndex, matchIndex + nameMatchPrefix.length),
              ),
              name.slice(matchIndex + nameMatchPrefix.length),
            ],
      );
      return [
        listEntryIcon(entry, nativeIconLoader, thumbnailLoader, iconBackground),
        hubFolder !== undefined
          ? tooltip(
              `${hubFolder}${hubFolder.endsWith('/') ? '' : '/'}${entry.name}`,
              [
                filename,
                m(
                  'span.fm-search-result-parent',
                  m('span.fm-search-result-path-part', hubParentFolderName(entry)),
                ),
              ],
              { class: 'fm-entry-name fm-search-result' },
            )
          : m(searchResult ? 'span.fm-entry-name.fm-search-result' : 'span.fm-entry-name', [
              searchResult && resultParentPath !== undefined && displayedParentPath !== undefined
                ? m(
                    'span.fm-search-result-parent',
                    { title: resultParentPath },
                    (() => {
                      const { prefix, collapsedSegments, segments } = displayedParentPath;
                      return [
                        prefix.length === 0
                          ? undefined
                          : m('span.fm-search-result-path-prefix', prefix),
                        ...Array.from({ length: collapsedSegments }, (_, index) => [
                          index === 0 ? undefined : ' ',
                          m('span.fm-search-result-path-collapse', { 'aria-hidden': 'true' }, '.'),
                        ]),
                        ...segments.flatMap((segment, index) => [
                          collapsedSegments > 0 && index === 0
                            ? m(
                                'span.fm-search-result-path-separator',
                                { 'aria-hidden': 'true' },
                                ' /',
                              )
                            : prefix === '~' || index > 0
                              ? m(
                                  'span.fm-search-result-path-separator',
                                  { 'aria-hidden': 'true' },
                                  '/',
                                )
                              : undefined,
                          m('span.fm-search-result-path-part', segment),
                        ]),
                      ];
                    })(),
                  )
                : undefined,
              filename,
            ]),
        entry.kind === 'symlink'
          ? m(
              'span.fm-entry-symlink-indicator',
              { title: t('table', 'linkEntry'), 'aria-label': t('table', 'linkEntry') },
              linkIcon({ size: 14 }),
            )
          : undefined,
        availabilityBadge(entry.availability),
        entry.hidden
          ? m(
              'span.fm-entry-hidden-indicator',
              { title: t('table', 'hiddenEntry'), 'aria-label': t('table', 'hiddenEntry') },
              eyeOffIcon({ size: 14 }),
            )
          : undefined,
        finderTagDots.length === 0
          ? undefined
          : (() => {
              const label = finderTagDots.map((dot) => dot.name).join(', ');
              return m(
                'span.fm-entry-finder-tags',
                { title: label, 'aria-label': label },
                finderTagDots.map((dot, index) =>
                  m('span.fm-entry-finder-tag-dot', {
                    key: index,
                    style: { background: dot.swatch },
                  }),
                ),
              );
            })(),
      ];
    },
  },
  {
    id: 'core.extension',
    label: t('table', 'ext'),
    cellClass: 'fm-directory-type',
    minWidth: 48,
    render: (entry) => {
      const value = typeLabel(entry);
      return value === '' ? '' : m('span', { title: value }, value);
    },
  },
  {
    id: 'core.size',
    label: t('table', 'size'),
    cellClass: 'fm-directory-size',
    render: (entry, _nameMatchPrefix, settings = DEFAULT_ENTRY_FORMAT_SETTINGS) => {
      if (isParentEntry(entry.id) || entry.kind === 'symlink') return '';
      const value = formatEntrySize(entry, settings);
      return m('span', { title: value }, value);
    },
  },
  {
    id: 'core.gitStatus',
    label: t('table', 'gitStatus'),
    cellClass: 'fm-directory-git-status',
    minWidth: 32,
    render: (entry) => {
      if (isParentEntry(entry.id) || entry.gitStatus === undefined) return '';
      const letter = GIT_STATUS_LETTERS[entry.gitStatus];
      return letter === ''
        ? ''
        : tooltip(
            t('table', GIT_STATUS_LABEL_KEYS[entry.gitStatus]),
            m(
              `span.fm-directory-git-status-badge.fm-directory-git-status-badge--${entry.gitStatus}`,
              letter,
            ),
          );
    },
  },
  {
    id: 'core.modified',
    label: t('table', 'modified'),
    cellClass: 'fm-directory-modified',
    render: (entry, _nameMatchPrefix, settings = DEFAULT_ENTRY_FORMAT_SETTINGS) => {
      if (isParentEntry(entry.id)) return '';
      const value = formatEntryModifiedAt(entry.modifiedAt, settings);
      const compactValue = formatEntryModifiedAt(entry.modifiedAt, {
        ...settings,
        // ISO is already compact and unambiguous; only the locale formats need shortening.
        dateFormat: settings.dateFormat === 'iso' ? 'iso' : 'short',
      });
      return m('span', { title: value }, [
        m('span.fm-directory-modified-full', value),
        m('span.fm-directory-modified-compact', { 'aria-hidden': 'true' }, compactValue),
      ]);
    },
  },
];

/** Safe host-side rendering for the sample plugin's data-only contribution. */
export const SAMPLE_FILE_AGE_COLUMN: DirectoryColumnDescriptor = {
  id: fileAgeColumn.id,
  label: t('table', 'age'),
  cellClass: 'fm-directory-file-age',
  render: (entry, _nameMatchPrefix, _formatSettings, now = Date.now()) => {
    if (isParentEntry(entry.id)) return '';
    const value = fileAgeColumn.display(entry.modifiedAt, now);
    return m('span', { title: value }, value);
  },
};

function stateView(attrs: DirectoryTableAttrs, rowHeight: number): m.Children | undefined {
  if (attrs.state.type === 'loading') {
    if ((attrs.source?.length ?? 0) > 0) {
      return undefined;
    }
    const count = Math.max(
      1,
      Math.ceil((attrs.viewportHeight ?? DEFAULT_VIEWPORT_HEIGHT) / rowHeight),
    );
    return m('.fm-directory-state', { role: 'status', 'aria-live': 'polite' }, [
      m('.fm-visually-hidden', t('table', 'loadingDirectory')),
      Array.from({ length: count }, (_, index) =>
        m('.fm-directory-placeholder', {
          key: index,
          'aria-hidden': 'true',
          style: { height: `${rowHeight}px` },
        }),
      ),
    ]);
  }
  if (attrs.state.type === 'error') {
    const genericMessage =
      attrs.directoryName === undefined || attrs.directoryName.length === 0
        ? t('table', 'unableToLoad')
        : t('table', 'unableToLoadNamed', { name: attrs.directoryName });
    const detail = attrs.state.message.trim();
    const normalizedDetail = detail.replace(/[.!?]+$/, '').toLocaleLowerCase();
    const normalizedGeneric = t('table', 'unableToLoad')
      .replace(/[.!?]+$/, '')
      .toLocaleLowerCase();
    return m('.fm-directory-state.fm-directory-error', { role: 'alert' }, [
      m('strong', genericMessage),
      detail.length > 0 && normalizedDetail !== normalizedGeneric ? m('span', detail) : undefined,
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
  if ((attrs.source?.length ?? 0) === 0) {
    return m('.fm-directory-state', { role: 'status' }, t('state', 'empty'));
  }
  return undefined;
}

function nextSort(
  columnId: string,
  sort: readonly SortDescriptor[] | undefined,
): readonly SortDescriptor[] {
  const active = sort?.[0];
  const direction =
    active?.columnId === columnId
      ? active.direction === 'ascending'
        ? 'descending'
        : 'ascending'
      : columnId === 'core.modified'
        ? 'descending'
        : 'ascending';
  return [
    {
      columnId,
      direction,
    },
  ];
}

function sortActionTitle(
  columnId: string,
  sort: readonly SortDescriptor[] | undefined,
): string | undefined {
  if (columnId !== 'core.modified') return undefined;
  return nextSort(columnId, sort)[0]?.direction === 'descending'
    ? t('table', 'sortNewestFirst')
    : t('table', 'sortOldestFirst');
}

function headerView(
  attrs: DirectoryTableAttrs,
  columns: readonly DirectoryColumnDescriptor[],
  widths: ReadonlyMap<string, number> | undefined,
  onResizeStart: (event: PointerEvent, columnId: string, currentWidth: number) => void,
): m.Children {
  return m(
    '.fm-directory-header',
    {
      role: 'row',
      style: {
        gridTemplateColumns: gridTemplate(columns, widths),
        ...directoryGridStyle(columns),
      },
    },
    columns.map((column) =>
      m(
        `button.fm-directory-cell.${column.cellClass}`,
        {
          key: column.id,
          type: 'button',
          role: 'columnheader',
          'data-column-id': column.id,
          'aria-sort': attrs.sort?.[0]?.columnId === column.id ? attrs.sort[0].direction : 'none',
          title: sortActionTitle(column.id, attrs.sort),
          onclick: () => attrs.onSortChange?.(nextSort(column.id, attrs.sort)),
          onkeydown: (event: KeyboardEvent) => {
            if (event.key === 'Enter' || event.key === ' ') {
              event.preventDefault();
              attrs.onSortChange?.(nextSort(column.id, attrs.sort));
            }
          },
        },
        [
          column.label,
          attrs.sort?.[0]?.columnId === column.id
            ? m(
                'svg.fm-sort-indicator',
                {
                  'aria-hidden': 'true',
                  viewBox: '0 0 16 16',
                  width: 12,
                  height: 12,
                },
                m('path', {
                  d: attrs.sort[0].direction === 'ascending' ? 'M4 9 8 5l4 4' : 'M4 7l4 4 4-4',
                  fill: 'none',
                  stroke: 'currentColor',
                  'stroke-width': 1.5,
                  'stroke-linecap': 'round',
                  'stroke-linejoin': 'round',
                }),
              )
            : undefined,
          attrs.onColumnWidthChange === undefined
            ? undefined
            : m('span.fm-directory-resize-handle', {
                'aria-hidden': 'true',
                onclick: (event: MouseEvent) => event.stopPropagation(),
                onpointerdown: (event: PointerEvent) => {
                  const button = (event.currentTarget as HTMLElement).closest('button');
                  const currentWidth =
                    widths?.get(column.id) ?? button?.getBoundingClientRect().width ?? 160;
                  // Without capture, a fast/excessive drag that carries the pointer outside the
                  // window loses the `pointermove`/`pointerup` pair entirely - the next drag's own
                  // cleanup then discards the abandoned session with no commit, which looks like
                  // the resize "reverted". Capturing keeps both events targeted at this element
                  // for the rest of the gesture regardless of where the pointer physically is.
                  (event.currentTarget as Element).setPointerCapture?.(event.pointerId);
                  onResizeStart(event, column.id, currentWidth);
                },
              }),
        ],
      ),
    ),
  );
}

function gridTemplate(
  columns: readonly DirectoryColumnDescriptor[],
  widths: ReadonlyMap<string, number> | undefined,
): string {
  // Keyed by column id, not position: `columns` is a *filtered* view of `INITIAL_COLUMNS` (git
  // status is hidden when there's no repo, other core columns are settings-gated, plugin columns
  // are appended). Matching by array index against a fixed-order fallback list meant every column
  // after a hidden one shift left and inherit the WRONG neighbour's fallback track - e.g. with the
  // git-status column hidden, `core.modified` used to land on git-status's tiny
  // `minmax(2.5rem, 0.08fr)` track instead of its own, rendering a few px wide with truncated text.
  const fallbacks: Record<string, string> = {
    'core.name': 'minmax(12rem, 1fr)',
    'core.extension': 'minmax(5rem, 0.2fr)',
    'core.size': 'minmax(6rem, 0.2fr)',
    'core.gitStatus': 'minmax(2.5rem, 0.08fr)',
    'core.modified': 'minmax(10rem, 0.35fr)',
  };
  return columns
    .map((column) => {
      const width = widths?.get(column.id);
      if (width === undefined) return fallbacks[column.id] ?? 'minmax(5rem, 0.2fr)';
      // A stale/legacy persisted width (e.g. from before a column had a resize handle at all)
      // must still be clamped here, not just at drag time - otherwise it renders below the
      // column's minimum forever, with no handle wide enough to grab to fix it.
      return `${Math.max(column.minWidth ?? MIN_COLUMN_WIDTH, width)}px`;
    })
    .join(' ');
}

function compactGridTemplate(columns: readonly DirectoryColumnDescriptor[]): string {
  const fallbacks: Record<string, string> = {
    'core.name': 'minmax(7rem, 1fr)',
    'core.extension': 'minmax(2.5rem, 0.18fr)',
    'core.size': 'minmax(3.75rem, 0.22fr)',
    'core.gitStatus': 'minmax(1.75rem, 0.1fr)',
    'core.modified': 'minmax(6.5rem, 0.42fr)',
  };
  return columns.map((column) => fallbacks[column.id] ?? 'minmax(4rem, 0.2fr)').join(' ');
}

function directoryGridStyle(columns: readonly DirectoryColumnDescriptor[]): {
  '--fm-compact-directory-grid-template': string;
} {
  return { '--fm-compact-directory-grid-template': compactGridTemplate(columns) };
}

/**
 * Fixed-row virtualized directory grid. It mounts only the visible window and
 * accepts random-access sources so million-entry fixtures remain lazy.
 */
export const DirectoryTable: FactoryComponent<DirectoryTableAttrs> = () => {
  let element: HTMLElement | undefined;
  let currentAttrs: DirectoryTableAttrs | undefined;
  let unregisterPointerDropTarget: (() => void) | undefined;
  let rowHeight = DEFAULT_ROW_HEIGHT;
  let scrollTop = 0;
  let previousCursorIndex: number | undefined;
  let previousCursorEntryId: EntryId | undefined;
  // The correct scroll target for a given cursorIndex depends on the entry
  // count too: while `loadAllPages` progressively appends pages, the cursor can
  // jump to (and stay pinned at) the last index before every page has arrived,
  // so the very first sync computes a scrollTop clamped to a small, partial
  // entryCount. Once later pages arrive the entryCount grows but cursorIndex is
  // unchanged, so tracking cursorIndex alone would never re-trigger a resync,
  // leaving the viewport stuck short of the real last entry.
  let previousEntryCount: number | undefined;
  let refreshTimer: ReturnType<typeof setInterval> | undefined;
  // When the cursor jumps to an index that requires a large scrollTop while the
  // DOM's scrollable content is still sized for the *previous* render (e.g. right
  // after switching back to a tab whose directory is much longer than whatever
  // tab was showing a moment ago), the browser silently clamps the assignment to
  // fit the stale (smaller) content height. `previousCursorIndex` alone can't
  // detect that: it already recorded the intended index, so nothing would retry
  // the scroll once Mithril patches the content to its real (larger) height.
  // `pendingCursorIndex` tracks that a post-patch recheck is still owed.
  let pendingCursorIndex: number | undefined;
  let pendingCursorAlignment: 'nearest' | 'center' = 'nearest';
  let resizeObserver: ResizeObserver | undefined;
  let dragTargetIndex: number | undefined;
  /** Live column widths shown while a resize drag is in flight, overriding `attrs.columnWidths`
   * until the persisted value (`sourceColumnWidths`) catches up - mirrors `displayedLayout` in
   * workspace-layout.ts for the split-pane divider. */
  let sourceColumnWidths: readonly ColumnWidthEntry[] | undefined;
  let displayedColumnWidths: readonly ColumnWidthEntry[] | undefined;
  let stopColumnResize: (() => void) | undefined;
  const collapsedGroups = new Set<string>();
  let previousGroupScope: string | undefined;

  function columnWidthMap(entries: readonly ColumnWidthEntry[] | undefined): Map<string, number> {
    return new Map((entries ?? []).map((entry) => [entry.columnId, entry.width]));
  }

  /** `attrs.columnWidths` is rebuilt with a fresh array (and fresh entry objects) on every render
   * by `pane-content-builder.ts`, even when nothing actually changed - so comparing it against
   * `sourceColumnWidths` by reference (as `workspace-layout.ts` does for `attrs.workspace.layout`,
   * which *is* referentially stable) was true on almost every render, including ones triggered by
   * this component's own `m.redraw()` mid-drag. That stomped `displayedColumnWidths` back to the
   * stale persisted value on the very next render after every `move` handler ran, so a drag never
   * showed any visual feedback (the final width still landed correctly on release, since that path
   * reads the drag's own closure variable rather than `displayedColumnWidths`). Comparing by value
   * instead makes the reconciliation only fire when the persisted width has actually changed. */
  function columnWidthsEqual(
    a: readonly ColumnWidthEntry[] | undefined,
    b: readonly ColumnWidthEntry[] | undefined,
  ): boolean {
    if (a === b) return true;
    if (a === undefined || b === undefined || a.length !== b.length) return false;
    return a.every(
      (entry, index) => entry.columnId === b[index]?.columnId && entry.width === b[index]?.width,
    );
  }

  function beginColumnResize(
    event: PointerEvent,
    attrs: DirectoryTableAttrs,
    columns: readonly DirectoryColumnDescriptor[],
    columnId: string,
    startWidth: number,
  ): void {
    event.preventDefault();
    stopColumnResize?.();
    const startX = event.clientX;
    const minWidth = columns.find((column) => column.id === columnId)?.minWidth ?? MIN_COLUMN_WIDTH;
    let latestWidth = startWidth;
    const move = (moveEvent: PointerEvent): void => {
      // Rounded to a whole pixel: the persisted setting is a `u32` on the backend, and a
      // fractional width (from `getBoundingClientRect()`'s subpixel `startWidth`) fails that
      // validation with a 422, silently discarding the resize before it ever reaches other
      // panes/tabs that share this same global setting.
      latestWidth = Math.round(Math.max(minWidth, startWidth + (moveEvent.clientX - startX)));
      const next = columnWidthMap(displayedColumnWidths ?? attrs.columnWidths);
      next.set(columnId, latestWidth);
      displayedColumnWidths = [...next].map(([id, width]) => ({ columnId: id, width }));
      m.redraw();
    };
    const end = (): void => {
      stopColumnResize?.();
      attrs.onColumnWidthChange?.(columnId, latestWidth);
    };
    stopColumnResize = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', end);
      stopColumnResize = undefined;
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', end);
  }

  function applyScrollForCursor(
    attrs: DirectoryTableAttrs,
    cursorIndex: number,
    alignment: 'nearest' | 'center',
  ): void {
    if (element === undefined || attrs.source === undefined) return;
    const displayRows =
      attrs.groupByParent === true
        ? directoryDisplayRows(
            attrs.source,
            attrs.collapsibleGroups === true ? collapsedGroups : undefined,
            attrs.groupByExtension === true,
          )
        : undefined;
    const rowIndex =
      displayRows?.findIndex((row) => row.type === 'entry' && row.entryIndex === cursorIndex) ??
      cursorIndex;
    const nextScrollTop = scrollOffsetForIndex({
      index: rowIndex < 0 ? cursorIndex : rowIndex,
      entryCount: displayRows?.length ?? attrs.source.length,
      rowHeight,
      scrollTop: element.scrollTop,
      viewportHeight: attrs.viewportHeight ?? (element.clientHeight || DEFAULT_VIEWPORT_HEIGHT),
      alignment,
    });
    if (nextScrollTop !== element.scrollTop) {
      element.scrollTop = nextScrollTop;
    }
    // Read back the value the browser actually applied rather than assuming the
    // assignment stuck: if the content wasn't tall enough yet, the browser clamps
    // it and `scrollTop` must reflect that reality, not the intended target.
    scrollTop = element.scrollTop;
    pendingCursorIndex = scrollTop === nextScrollTop ? undefined : cursorIndex;
    pendingCursorAlignment = alignment;
  }

  function syncCursor(attrs: DirectoryTableAttrs): void {
    if (element === undefined || attrs.cursorIndex === undefined || attrs.source === undefined) {
      return;
    }
    const entryCount = attrs.source.length;
    const cursorEntryId = attrs.source.entryAt(attrs.cursorIndex)?.id;
    if (
      attrs.cursorIndex === previousCursorIndex &&
      cursorEntryId === previousCursorEntryId &&
      entryCount === previousEntryCount
    ) {
      return;
    }
    if (attrs.collapsibleGroups === true && attrs.groupByParent === true) {
      const entry = attrs.source.entryAt(attrs.cursorIndex);
      if (entry !== undefined && attrs.cursorIndex !== previousCursorIndex) {
        collapsedGroups.delete(entryGroupKey(entry, attrs.groupByExtension === true));
      }
    }
    previousCursorIndex = attrs.cursorIndex;
    previousCursorEntryId = cursorEntryId;
    previousEntryCount = entryCount;
    applyScrollForCursor(
      attrs,
      attrs.cursorIndex,
      attrs.centerCursor === true ? 'center' : 'nearest',
    );
  }

  /** Re-verifies the scroll position once Mithril has patched the DOM with this
   * render's (possibly newly grown) content height, correcting any scrollTop
   * clamped during `syncCursor`'s pre-patch attempt. Returns whether a redraw is
   * needed to re-render the row window at the corrected position. */
  function recheckScroll(attrs: DirectoryTableAttrs): boolean {
    if (pendingCursorIndex === undefined || element === undefined) return false;
    const cursorIndex = pendingCursorIndex;
    const before = scrollTop;
    applyScrollForCursor(attrs, cursorIndex, pendingCursorAlignment);
    return scrollTop !== before;
  }

  return {
    onremove: () => {
      if (refreshTimer !== undefined) clearInterval(refreshTimer);
      resizeObserver?.disconnect();
      stopColumnResize?.();
      unregisterPointerDropTarget?.();
      pictureTooltip.hide();
    },
    view: ({ attrs }) => {
      currentAttrs = attrs;
      if (previousGroupScope !== attrs.groupScope) {
        collapsedGroups.clear();
        previousGroupScope = attrs.groupScope;
        previousCursorIndex = undefined;
      }
      syncCursor(attrs);
      if (!columnWidthsEqual(sourceColumnWidths, attrs.columnWidths)) {
        sourceColumnWidths = attrs.columnWidths;
        displayedColumnWidths = sourceColumnWidths;
      }
      const columnWidths = columnWidthMap(displayedColumnWidths);
      const state = stateView(attrs, rowHeight);
      const source = attrs.source;
      const cursorEntry =
        attrs.cursorIndex === undefined ? undefined : source?.entryAt(attrs.cursorIndex);
      const viewportHeight =
        attrs.viewportHeight ?? (element?.clientHeight || DEFAULT_VIEWPORT_HEIGHT);
      const displayRows =
        source !== undefined && attrs.groupByParent === true
          ? directoryDisplayRows(
              source,
              attrs.collapsibleGroups === true ? collapsedGroups : undefined,
              attrs.groupByExtension === true,
            )
          : undefined;
      const displayLength = displayRows?.length ?? source?.length;
      const visibleEntryIndices =
        attrs.collapsibleGroups === true && collapsedGroups.size > 0
          ? displayRows?.filter((row) => row.type === 'entry').map((row) => row.entryIndex)
          : undefined;
      attrs.onGroupVisibilityChange?.(visibleEntryIndices, false);
      const window =
        source === undefined
          ? undefined
          : calculateVisibleWindow({
              entryCount: displayLength ?? source.length,
              rowHeight,
              scrollTop,
              viewportHeight,
              overscan: attrs.overscan ?? DEFAULT_OVERSCAN,
            });
      const rows: m.Children[] = [];
      const columns = [...INITIAL_COLUMNS, ...(attrs.pluginColumns ?? [])].filter((column) => {
        if (column.id === 'core.gitStatus') return attrs.showGitStatusColumn === true;
        // Only the fixed built-in columns (besides Name and Git) are settings-gated; plugin
        // columns manage their own visibility upstream.
        if (column.id === 'core.name' || !column.id.startsWith('core.')) return true;
        return attrs.visibleColumnIds === undefined || attrs.visibleColumnIds.has(column.id);
      });
      const separateExtension = columns.some((column) => column.id === 'core.extension');
      const now = Date.now();
      let sawUnloadedEntry = false;
      if (source !== undefined && window !== undefined && state === undefined) {
        // A listing can briefly carry one entry twice (a refresh racing a page append). Mithril's
        // keyed diff mutates its old children and then dereferences null for a repeated key, which
        // aborts the patch and strands the previous listing's rows, so repeats get a distinct key.
        const usedRowKeys = new Set<string>();
        for (let index = window.start; index < window.end; index += 1) {
          const displayRow = displayRows?.[index];
          if (displayRow?.type === 'group') {
            const setGroupCollapsed = (collapsed: boolean): void => {
              if (collapsed) collapsedGroups.add(displayRow.key);
              else collapsedGroups.delete(displayRow.key);
              const visible =
                collapsedGroups.size === 0
                  ? undefined
                  : directoryDisplayRows(source, collapsedGroups, attrs.groupByExtension === true)
                      .filter((row) => row.type === 'entry')
                      .map((row) => row.entryIndex);
              attrs.onGroupVisibilityChange?.(visible, true);
            };
            rows.push(
              m(
                '.fm-directory-row.fm-directory-group-row',
                {
                  key: `group:${displayRow.key}`,
                  role: 'row',
                  'aria-rowindex': index + 2,
                  'data-row-stripe': index % 2 === 1 ? 'alternate' : undefined,
                  style: {
                    height: `${rowHeight}px`,
                    transform: `translateY(${window.offsetTop + (index - window.start) * rowHeight}px)`,
                    gridTemplateColumns: gridTemplate(columns, columnWidths),
                    ...directoryGridStyle(columns),
                  },
                },
                m(
                  '.fm-directory-cell.fm-directory-group-cell',
                  { role: 'rowheader', style: { gridColumn: `1 / ${columns.length + 1}` } },
                  attrs.collapsibleGroups === true
                    ? [
                        m(
                          'button.fm-directory-group-toggle',
                          {
                            type: 'button',
                            title: displayRow.path,
                            'aria-label':
                              displayRow.count === undefined
                                ? t(
                                    'table',
                                    collapsedGroups.has(displayRow.key)
                                      ? 'expandFolder'
                                      : 'collapseFolder',
                                    { path: displayRow.path },
                                  )
                                : t(
                                    'table',
                                    collapsedGroups.has(displayRow.key)
                                      ? 'expandGroup'
                                      : 'collapseGroup',
                                    { name: displayRow.label },
                                  ),
                            'aria-expanded': collapsedGroups.has(displayRow.key) ? 'false' : 'true',
                            onclick: () => setGroupCollapsed(!collapsedGroups.has(displayRow.key)),
                            onkeydown: (event: KeyboardEvent) => {
                              if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
                                event.preventDefault();
                                event.stopPropagation();
                                setGroupCollapsed(event.key === 'ArrowLeft');
                                m.redraw();
                              } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
                                element?.focus();
                              }
                            },
                          },
                          m(
                            'span.fm-directory-group-chevron',
                            { 'aria-hidden': 'true' },
                            chevronDownIcon({ size: 14 }),
                          ),
                          m(
                            'span.fm-directory-group-label',
                            displayRow.count === undefined
                              ? displayRow.label
                              : `${displayRow.label} (${displayRow.count})`,
                          ),
                        ),
                        displayRow.count !== undefined
                          ? undefined
                          : m(
                              'button.fm-directory-group-copy',
                              {
                                type: 'button',
                                title: t('table', 'copyFolderPath'),
                                'aria-label': `${t('table', 'copyFolderPath')}: ${displayRow.path}`,
                                onclick: () => {
                                  void writeSystemClipboardText(displayRow.path).catch(
                                    (error: unknown) => {
                                      const message = document.createElement('span');
                                      message.textContent = errorText(error);
                                      toast({
                                        html: message.outerHTML,
                                        className: 'fm-toast-warning',
                                      });
                                    },
                                  );
                                },
                              },
                              copyIcon({ size: 14 }),
                            ),
                      ]
                    : displayRow.label,
                ),
              ),
            );
            continue;
          }
          const entryIndex = displayRow?.entryIndex ?? index;
          const entry = displayRow?.entry ?? source.entryAt(index);
          if (entry === undefined) {
            // Not yet fetched (beyond the loaded pages, ahead of the total known count):
            // request more immediately rather than waiting for the physical scroll bottom,
            // which a fast scroll/jump can reach well before the fetch completes.
            sawUnloadedEntry = true;
            continue;
          }
          const cursor = entryIndex === attrs.cursorIndex;
          const selected = attrs.selectedEntryIds?.has(entry.id) ?? false;
          const activeSource =
            entry.kind === 'directory'
              ? attrs.activeSourceStates?.get(`${entry.location.providerId}:${entry.location.uri}`)
              : undefined;
          // The surface the name and icon sit on: the cursor fill, then the selection tint, then the
          // pane. The fills exist only in the active pane while it holds DOM focus (see `theme.css`); an
          // unfocused or inactive pane shows an outline and coloured text on the plain pane surface.
          const filled = attrs.active !== false && isPaneFocused() && !isWindowBlurred();
          const cursorFilled = cursor && filled && attrs.renamingEntryId !== entry.id;
          const iconBackground: IconBackground = cursorFilled
            ? 'cursor'
            : selected && filled
              ? 'selected'
              : 'pane';
          const repeated = usedRowKeys.has(entry.id);
          usedRowKeys.add(entry.id);
          rows.push(
            m(
              '.fm-directory-row',
              {
                key: repeated ? `${entry.id}#${index}` : entry.id,
                id: repeated ? undefined : rowId(entry.id),
                role: 'row',
                'aria-rowindex': index + 2,
                'aria-selected': selected ? 'true' : 'false',
                'data-entry-index': entryIndex,
                'data-active-source': activeSource,
                title: activeSource === undefined ? undefined : activeSourceLabel(activeSource),
                'data-row-stripe': index % 2 === 1 ? 'alternate' : undefined,
                draggable:
                  attrs.onPointerDragStart !== undefined
                    ? false
                    : attrs.onDragStart === undefined
                      ? undefined
                      : true,
                ondragstart: (event: DragEvent) => attrs.onDragStart?.(entryIndex, event),
                onpointerdown: (event: PointerEvent) => {
                  if (attrs.onPointerDragStart === undefined) return;
                  beginPointerFileDrag(event, {
                    index: entryIndex,
                    onStart: (sourceIndex, eventModifiers) =>
                      attrs.onPointerDragStart?.(sourceIndex, eventModifiers),
                    onNativeDragOut: () => attrs.onPointerDragOut?.(entryIndex),
                    onCancel: () => attrs.onPointerDragCancel?.(),
                    ...(attrs.pointerDragEffect === undefined
                      ? {}
                      : { effectForModifiers: attrs.pointerDragEffect }),
                  });
                },
                ondragover: (event: DragEvent) => {
                  if (attrs.onDragOver?.(entryIndex, event) !== true) return;
                  event.preventDefault();
                  dragTargetIndex = entryIndex;
                },
                ondragleave: () => {
                  if (dragTargetIndex === entryIndex) dragTargetIndex = undefined;
                },
                ondrop: (event: DragEvent) => {
                  event.preventDefault();
                  dragTargetIndex = undefined;
                  attrs.onDrop?.(entryIndex, event);
                },
                onclick: (event: MouseEvent) => {
                  if (consumePointerFileDragClick()) return;
                  attrs.onCursorChange?.(entryIndex, {
                    shiftKey: event.shiftKey,
                    ctrlKey: event.ctrlKey,
                    metaKey: event.metaKey,
                  });
                },
                oncontextmenu: (event: MouseEvent) => {
                  event.preventDefault();
                  attrs.onContextMenu?.(entryIndex, event.clientX, event.clientY);
                },
                ondblclick: () => attrs.onActivate?.(entryIndex),
                class: [
                  attrs.collapsibleGroups === true && !isParentEntry(entry.id)
                    ? 'fm-grouped-entry'
                    : '',
                  entry.hidden ? 'fm-hidden-entry' : '',
                  cursor && attrs.renamingEntryId !== entry.id ? 'fm-cursor-row' : '',
                  cursor && attrs.renamingEntryId !== entry.id && isWindowBlurred()
                    ? 'fm-window-blurred'
                    : '',
                  selected ? 'fm-selected-row' : '',
                  attrs.contextTargetEntryId === entry.id ? 'fm-context-target-row' : '',
                  attrs.cutEntryIds?.has(entry.id) === true ? 'fm-cut-entry' : '',
                  activeSource !== undefined ? 'fm-active-source' : '',
                  dragTargetIndex === entryIndex ? 'fm-drop-target' : '',
                ].join(' '),
                style: {
                  height: `${rowHeight}px`,
                  transform: `translateY(${window.offsetTop + (index - window.start) * rowHeight}px)`,
                  gridTemplateColumns: gridTemplate(columns, columnWidths),
                  ...directoryGridStyle(columns),
                },
              },
              columns.map((column) =>
                m(
                  `.fm-directory-cell.${column.cellClass}`,
                  {
                    key: column.id,
                    role: 'gridcell',
                    ...(column.id === 'core.name'
                      ? {
                          onpointerenter: (event: PointerEvent) =>
                            pictureTooltip.schedule(
                              entry,
                              event.currentTarget as HTMLElement,
                              attrs.pictureInfo,
                              attrs.thumbnailAllowed?.(entry) === false
                                ? undefined
                                : attrs.thumbnailLoader,
                              event.buttons,
                            ),
                          onpointerleave: () => pictureTooltip.hide(),
                        }
                      : {}),
                  },
                  column.id === 'core.name' && attrs.renamingEntryId === entry.id
                    ? [
                        listEntryIcon(
                          entry,
                          attrs.nativeIconLoader,
                          attrs.thumbnailAllowed?.(entry) === false
                            ? undefined
                            : attrs.thumbnailLoader,
                          iconBackground,
                        ),
                        m('input[type=text].fm-inline-rename-input', {
                          ...technicalTextInputAttrs,
                          value: attrs.renameValue ?? entry.name,
                          'aria-label': t('table', 'rename', { name: entry.name }),
                          'aria-invalid': attrs.renameError === undefined ? undefined : 'true',
                          oncreate: ({ dom }: VnodeDOM) => {
                            const input = dom as HTMLInputElement;
                            input.focus();
                            const dot = entry.kind === 'file' ? entry.name.lastIndexOf('.') : -1;
                            input.setSelectionRange(0, dot > 0 ? dot : entry.name.length);
                          },
                          oninput: (event: InputEvent) =>
                            attrs.onRenameInput?.((event.currentTarget as HTMLInputElement).value),
                          onkeydown: (event: KeyboardEvent) => {
                            if (event.key === 'Escape') {
                              event.preventDefault();
                              event.stopPropagation();
                              attrs.onRenameCancel?.();
                            } else if (event.key === 'Enter') {
                              event.preventDefault();
                              event.stopPropagation();
                              attrs.onRenameCommit?.();
                            }
                          },
                        }),
                        attrs.renameError === undefined
                          ? undefined
                          : m('.fm-inline-rename-error', { role: 'alert' }, attrs.renameError),
                      ]
                    : [
                        column.render(
                          entry,
                          attrs.nameMatchPrefix,
                          attrs.formatSettings,
                          now,
                          attrs.nativeIconLoader,
                          attrs.showFullPath && attrs.collapsibleGroups !== true,
                          attrs.thumbnailAllowed?.(entry) === false
                            ? undefined
                            : attrs.thumbnailLoader,
                          attrs.finderTagsLoader,
                          entryIndex === 0 ? undefined : source.entryAt(entryIndex - 1),
                          separateExtension,
                          column.id === 'core.name' &&
                            attrs.groupByExtension &&
                            !isParentEntry(entry.id)
                            ? hubFolderPath(entry, attrs.homeDirectory)
                            : undefined,
                          iconBackground,
                          attrs.fileTagsLoader,
                        ),
                        column.id === 'core.name' && activeSource !== undefined
                          ? m('span.fm-source-state', ` · ${activeSourceLabel(activeSource)}`)
                          : undefined,
                      ],
                ),
              ),
            ),
          );
        }
        const prefetchRows = Math.ceil(viewportHeight / rowHeight);
        const approachingUnloadedEntries =
          source.loadedLength !== undefined &&
          source.loadedLength < source.length &&
          window.end + prefetchRows >= source.loadedLength;
        if (sawUnloadedEntry || approachingUnloadedEntries) {
          attrs.onEndReached?.();
        }
      }

      return m(
        '.fm-directory-table',
        { style: { height: attrs.viewportHeight === undefined ? '100%' : `${viewportHeight}px` } },
        [
          headerView(attrs, columns, columnWidths, (event, columnId, startWidth) =>
            beginColumnResize(event, attrs, columns, columnId, startWidth),
          ),
          m(
            '.fm-directory-viewport',
            {
              role: 'grid',
              tabindex: 0,
              'aria-label': attrs.label ?? t('table', 'directoryContents'),
              'aria-rowcount': (displayLength ?? 0) + 1,
              'aria-colcount': columns.length,
              'aria-activedescendant':
                cursorEntry === undefined ||
                (attrs.collapsibleGroups === true &&
                  collapsedGroups.has(entryGroupKey(cursorEntry, attrs.groupByExtension === true)))
                  ? undefined
                  : rowId(cursorEntry.id),
              'aria-busy': attrs.state.type === 'loading' ? 'true' : undefined,
              'data-active': attrs.active ? 'true' : 'false',
              oncreate: (vnode: VnodeDOM) => {
                const viewport = vnode.dom as HTMLElement;
                element = viewport;
                unregisterPointerDropTarget = registerPointerFileDropTarget(viewport, {
                  onDragOver: (index, event) => currentAttrs?.onDragOver?.(index, event) ?? false,
                  onDrop: (index, event) => currentAttrs?.onDrop?.(index, event),
                  springTarget: (index) => currentAttrs?.springTarget?.(index),
                });
                rowHeight = readRowHeight(viewport);
                syncScrollbarWidth(viewport);
                if (
                  attrs.pluginColumns?.some((column) => column.id === fileAgeColumn.id) === true
                ) {
                  refreshTimer = setInterval(() => m.redraw(), fileAgeColumn.refreshIntervalMs);
                }
                // Neither a window resize nor a split-pane divider drag triggers a Mithril
                // redraw on its own, so the row window (sized off `element.clientHeight`)
                // would otherwise only catch up once something unrelated redraws.
                if (attrs.viewportHeight === undefined && typeof ResizeObserver !== 'undefined') {
                  resizeObserver = new ResizeObserver(() => {
                    syncScrollbarWidth(viewport);
                    m.redraw();
                  });
                  resizeObserver.observe(viewport);
                }
                syncCursor(attrs);
                m.redraw();
              },
              onupdate: (vnode: VnodeDOM) => {
                element = vnode.dom as HTMLElement;
                syncScrollbarWidth(element);
                const nextRowHeight = readRowHeight(element);
                const rowHeightChanged = nextRowHeight !== rowHeight;
                rowHeight = nextRowHeight;
                const heightChangedAfterLayout =
                  attrs.viewportHeight === undefined && element.clientHeight !== viewportHeight;
                if (rowHeightChanged || heightChangedAfterLayout || recheckScroll(attrs)) {
                  m.redraw();
                }
              },
              onscroll: (event: Event) => {
                const target = event.currentTarget as HTMLElement;
                scrollTop = target.scrollTop;
                if (target.scrollTop + target.clientHeight >= target.scrollHeight - rowHeight) {
                  attrs.onEndReached?.();
                }
              },
              ondragover: (event: DragEvent) => {
                if (
                  event.target instanceof Element &&
                  event.target.closest('.fm-directory-row') !== null
                )
                  return;
                if (attrs.onDragOver?.(undefined, event) === true) event.preventDefault();
              },
              ondrop: (event: DragEvent) => {
                if (
                  event.target instanceof Element &&
                  event.target.closest('.fm-directory-row') !== null
                )
                  return;
                event.preventDefault();
                attrs.onDrop?.(undefined, event);
              },
              oncontextmenu: (event: MouseEvent) => {
                if (
                  !(event.target instanceof Element) ||
                  event.target.closest('.fm-directory-row') === null
                ) {
                  event.preventDefault();
                  attrs.onContextMenu?.(undefined, event.clientX, event.clientY);
                }
              },
              onkeydown: (event: KeyboardEvent) => {
                if (event.key !== 'ContextMenu' && !(event.shiftKey && event.key === 'F10')) return;
                event.preventDefault();
                const bounds = (event.currentTarget as HTMLElement).getBoundingClientRect();
                attrs.onContextMenu?.(attrs.cursorIndex, bounds.left + 12, bounds.top + 12);
              },
            },
            [
              state ??
                m(
                  '.fm-directory-body',
                  {
                    role: 'rowgroup',
                    style: {
                      height: `${Math.max((displayLength ?? 0) * rowHeight, viewportHeight)}px`,
                    },
                  },
                  rows,
                ),
              m(
                '.fm-visually-hidden',
                {
                  role: 'status',
                  'aria-live': 'polite',
                  'aria-atomic': 'true',
                  style: { top: '0', left: '0' },
                },
                cursorEntry === undefined
                  ? ''
                  : t('table', 'focusedEntry', { name: cursorEntry.name }),
              ),
            ],
          ),
        ],
      );
    },
  };
};
