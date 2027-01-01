import { EditorView } from '@codemirror/view';
import m, { type FactoryComponent } from 'mithril';
import { PaginationControls, Select, Skeleton } from 'mithril-materialized';
import type { PhotosClient } from '../../api/client/photos-client';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import {
  closeIcon,
  copyIcon,
  eyeIcon,
  infoCircleIcon,
  menuIcon,
  searchIcon,
} from '../../components/tabler-icons';
import { actionTooltip, tooltip } from '../../components/tooltip';
import { t } from '../../i18n';
import type {
  CsvGeoOptions,
  EntrySummary,
  GitLogEntry,
  GpsPosition,
  Location,
  PdfEdit,
} from '../../models';
import { DEFAULT_LIGHTBOX_SETTINGS, type LightboxSettings } from '../../models/settings';
import { calculateVisibleWindow } from '../directory-table/windowing';
import { type EditableLanguage, editableLanguageForExtension } from '../editor/editor-language';
import type { EditorLinkHandlers } from '../editor/link-actions';
import { LinkAwareEditor } from '../editor/link-aware-editor';
import { markdownLinkClickHandler } from '../editor/markdown-links';
import { safeMarkdownHtml } from '../editor/markdown-preview';
import {
  DEFAULT_ENTRY_FORMAT_SETTINGS,
  formatEntryModifiedAt,
  formatEntrySize,
} from '../entry-formatting/entry-formatting';
import { isCsvEntry } from '../geo/geo-document';
import { GeoView, type GeoViewAttrs } from '../geo/geo-view';
import { newTabButton } from '../panes/tab-strip';
import { pageStripToggle, pdfWorkspace } from '../pdf-pages/pdf-workspace';
import { PhotoRecordSection } from '../photos/photo-record-view';
import { PlaylistView, type PlaylistViewAttrs } from '../playlist/playlist-view';
import { joinExclusivePlayback, readAudioAutoplay, writeAudioAutoplay } from './audio-playback';
import { copyText } from './clipboard';
import { previewExtension } from './content-preview';
import { copyWithToast } from './copy-with-toast';
import type { DocumentActions } from './document/document-loader';
import { DocumentView } from './document/document-view';
import { documentSummaryActionKey, supportsDocumentSummary } from './document-summary-support';
import type { FileViewerMetadata } from './file-metadata';
import type {
  FileViewerEpubSearchState,
  FileViewerPdfSearchState,
  FileViewerSearchState,
  FileViewerState,
  FileViewerTextContent,
} from './file-viewer-controller';
import {
  STRUCTURED_SORT_MAX_BYTES,
  searchExpression,
  TEXT_WINDOW_BYTES,
} from './file-viewer-controller';
import { swipeDelta } from './gallery';
import { formatHexDump } from './hex-preview';
import { isHtmlPreviewExtension, sandboxedHtmlDocument } from './html-preview';
import { searchHtml } from './html-search-highlight';
import { imageNeedsLightBackdrop } from './image-backdrop';
import { ImageMetadataView } from './image-metadata-view';
import {
  type LightboxWindowHost,
  leaveLightboxFullscreen,
  toggleLightboxFullscreen,
} from './lightbox-fullscreen';
import {
  nextSlideshowPace,
  setSlideshowPace,
  slideshowRunning,
  startSlideshow,
  stopSlideshow,
} from './lightbox-slideshow';
import { renderMarkdownWithHighlight } from './markdown-search-highlight';
import { PdfLock } from './pdf-lock';
import {
  type PDFDocumentProxy,
  renderPdfPageToCanvas,
  renderPdfSearchHighlights,
} from './pdf-preview';
import { SqliteBrowser, type SqliteBrowserActions, sqliteTablePicker } from './sqlite-view';
import { COMMON_ENCODINGS, isDecodableLabel, type TextEncodingLabel } from './text-encoding';
import { VideoView } from './video-view';
import './file-viewer.css';
import { tickBox } from '../../components/tick-box';
import { formatNumber } from '../../i18n/format';

const noop = (): void => undefined;

/** Presentational Lister-style large-file viewer (task 0088); all state/async work lives in
 * `createFileViewerController` - this component only renders `attrs.state` and forwards intent
 * via callbacks, per this repo's convention of keeping application logic out of components. */
export interface FileViewerAttrs {
  readonly state: FileViewerState;
  /** Shown under the content; a note's backlinks (task 0531). */
  readonly footer?: m.Children;
  /** Opens a GPS position on the map; the button is hidden when absent (task 0276). */
  readonly onOpenOnMap?: (position: GpsPosition) => void;
  readonly onLoadMore: () => void;
  readonly onLoadPrevious: () => void;
  readonly onLoadTextPage: (pageIndex: number) => void;
  /** Re-reads a text file in the encoding the person picked in the status bar (task 0503). */
  readonly onSetTextEncoding?: (label: TextEncodingLabel) => void;
  readonly onLoadStructuredRows: (startRow: number) => void;
  readonly onStructuredOptionsChange: (
    delimiter: string,
    headerMode: 'auto' | 'firstRow' | 'none',
  ) => void;
  readonly onSelectStructuredSheet: (sheetName: string) => void;
  readonly onToggleStructuredRowNumbers: () => void;
  readonly onLoadJsonWindow: (offset: number) => void;
  readonly onSearchStructuredRows: (query: string, cursor?: number) => void;
  readonly onSortStructuredRows: (column: number) => void;
  readonly sqlite: SqliteBrowserActions;
  readonly onSearchQueryChange: (query: string) => void;
  readonly onSearchOptionChange: (
    patch: Partial<Pick<FileViewerSearchState, 'regex' | 'caseSensitive' | 'wholeWord'>>,
  ) => void;
  readonly onRunSearch: () => void;
  readonly onNextMatch: () => void;
  readonly onPreviousMatch: () => void;
  readonly onZoomIn: () => void;
  readonly onZoomOut: () => void;
  readonly onZoomChange: (zoom: number) => void;
  readonly onResetZoom: () => void;
  readonly onCopy: () => Promise<void>;
  readonly onToggleMetadata: () => void;
  readonly onNextPage: () => void;
  readonly onPreviousPage: () => void;
  readonly onPdfSearchQueryChange: (query: string) => void;
  readonly onNextPdfMatch: () => void;
  readonly onPreviousPdfMatch: () => void;
  readonly onEpubSearchQueryChange: (query: string) => void;
  readonly onNextEpubMatch: () => void;
  readonly onPreviousEpubMatch: () => void;
  readonly onSelectEpubSection: (sectionIndex: number, fragment?: string) => void;
  readonly onFollowEpubLink: (href: string) => void;
  readonly onOpenExternalLink: (url: string) => void;
  readonly onSelectPdfPage: (pageNumber: number) => void;
  /** Writes the pages arranged in the PDF page strip to a new file; without it, no strip. */
  readonly onSavePdfPages?: (edit: PdfEdit) => Promise<void>;
  readonly onNavigateTextOffset: (offset: number, length: number) => void;
  readonly videoPosterDataUri?: string;
  /** Plays another audio track of a multi-track video. */
  readonly onSelectVideoAudio?: (id: number) => void;
  /** The video element or its stream failed. */
  readonly onVideoPlaybackFailed?: () => void;
  readonly quickLookAvailable: boolean;
  readonly onQuickLook: () => void;
  readonly onOpenExternally: () => void;
  readonly onDocumentSummary?: () => void;
  /** Sends playable playlist rows to the audio queue (task 0262); absent when no player exists. */
  readonly onPlayTracks?: PlaylistViewAttrs['onPlay'];
  /** Client used by the geographic map view for settings and tiles (task 0277). */
  readonly mapClient?: GeoViewAttrs['client'];
  /** Reads a photo's annotation for the image info panel (task 0425); absent hides the section. */
  readonly photoClient?: Pick<PhotosClient, 'getPhotoRecord' | 'resetReusedPhotoCaptions'>;
  /** Opens the photo a reused caption came from (task 0433). */
  readonly onOpenPhoto?: (location: Location) => void;
  /** The host window, for the lightbox's full screen; absent means the element Fullscreen API. */
  readonly windowHost?: LightboxWindowHost;
  /** Actions of the document previews (task 0520). */
  /** Lists a message's attachments in another pane (task 0520). */
  readonly onBrowseAttachments?: (root: Location) => void;
  readonly documentActions?: DocumentActions;
  readonly onSelectGeoFeature?: (index: number | undefined) => void;
  readonly onToggleGeoRaw?: () => void;
  readonly onOpenCsvOnMap?: () => void;
  readonly onCsvOptions?: (options: CsvGeoOptions) => void;
  /** Shows another layer of a GeoPackage (task 0532). */
  readonly onGeoLayer?: (layer: string) => void;
  /** Reads the features of a large FlatGeobuf file in the view (task 0532). */
  readonly onGeoViewport?: (bounds: [number, number, number, number]) => void;
  /** Opens the file in the editor (GeoJSON offers the map editor there, task 0278). */
  readonly onEditGeo?: () => void;
  /** Minifies the viewed geographic file (task 0282). */
  readonly onMinifyGeo?: () => void;
  /** Converts the viewed geographic file to another format (task 0281). */
  readonly onConvertGeo?: () => void;
  /** Actions for paths and URLs in the viewed text (task 0271). */
  readonly links?: EditorLinkHandlers;
  /** The lightbox preferences (captions, thumbnails, slideshow pace), shared by every folder. */
  readonly lightbox?: LightboxSettings;
  /** Changes the lightbox preferences; the change is saved with the settings. */
  readonly onLightbox?: (update: (lightbox: LightboxSettings) => LightboxSettings) => void;
  /** Lightbox navigation over the folder's media (task 0311); absent for a single item. */
  readonly gallery?: {
    readonly index: number;
    readonly count: number;
    readonly onPrevious: () => void;
    readonly onNext: () => void;
    /** Items before / after the strip's window, shown as "+n" at its ends. */
    readonly stripBefore?: number;
    readonly stripAfter?: number;
    /** Thumbnails around the current item for the lightbox strip. */
    readonly strip?: readonly {
      readonly key: string;
      readonly name: string;
      readonly current: boolean;
      /** Data URI once the thumbnail loader has one. */
      readonly thumbnail?: string;
      readonly onSelect: () => void;
    }[];
  };
  readonly onClose: () => void;
  /** Rating, flag and label of the photo, drawn over the lightbox (task 0518). */
  readonly marks?: m.Children;
  /** Opens a new tab beside this one; the header shows it in place of the close button when set. */
  readonly onNewTab?: () => void;
  /** Opens the app's own context menu for the viewed file at a screen position (lightbox). */
  readonly onContextMenu?: (x: number, y: number) => void;
}

/** Renders markdown as sanitized HTML and, whenever a search match is highlighted, wraps it in a
 * `<mark>` and scrolls it into view via `renderMarkdownWithHighlight` - see that module's doc
 * comment for how it locates a match inside the rendered HTML. This owns the container's DOM
 * entirely and imperatively (like `code-mirror-editor.ts` owns its own) - `view()` below never
 * gives Mithril an `innerHTML` attribute to diff, so nothing here fights a Mithril redraw. A key
 * of `text`/`highlightOffset`/`highlightLength` skips re-rendering (and so re-scrolling) when
 * none of those actually changed since the last render (e.g. the user typed further in the
 * search box without navigating), mirroring `code-mirror-editor.ts`'s own guard against fighting
 * the user's manual scrolling. */
interface MarkdownPreviewAttrs {
  readonly text: string;
  /** Resolves and opens clicked links; without it, link clicks do nothing. */
  readonly links: EditorLinkHandlers | undefined;
  /** Asks before handing a web link to the system browser. */
  readonly onExternalLink: (url: string) => void;
  readonly highlightOffset: number | undefined;
  readonly highlightLength: number | undefined;
}

/** Select-all inside a focused piece of viewed content selects just that content (not the
 * directory's entries); copy stays with the browser so the selected text reaches the clipboard. */
function selectContentOnShortcut(event: KeyboardEvent): void {
  if (!(event.metaKey || event.ctrlKey) || event.altKey) return;
  const key = event.key.toLowerCase();
  if (key === 'a') {
    event.preventDefault();
    event.stopPropagation();
    const range = document.createRange();
    range.selectNodeContents(event.currentTarget as HTMLElement);
    const selection = document.getSelection();
    selection?.removeAllRanges();
    selection?.addRange(range);
  } else if (key === 'c') {
    event.stopPropagation();
  }
}

/** Attributes that make a piece of viewed content focusable, mouse-selectable and Cmd/Ctrl+A-able. */
const selectableContent = {
  tabindex: 0,
  onkeydown: selectContentOnShortcut,
} as const;

const MarkdownPreview: FactoryComponent<MarkdownPreviewAttrs> = () => {
  let lastKey: string | undefined;
  function render(vnode: m.VnodeDOM<MarkdownPreviewAttrs>): void {
    const { text, highlightOffset, highlightLength } = vnode.attrs;
    const key = `${highlightOffset}:${highlightLength}:${text}`;
    if (key === lastKey) return;
    lastKey = key;
    renderMarkdownWithHighlight(
      vnode.dom as HTMLElement,
      safeMarkdownHtml(text),
      text,
      highlightOffset,
      highlightLength,
    );
  }
  return {
    oncreate: render,
    onupdate: render,
    view: (vnode) =>
      m('.fm-file-viewer-markdown.browser-default', {
        tabindex: 0,
        onclick: (event: MouseEvent) =>
          markdownLinkClickHandler(vnode.attrs.links, vnode.attrs.onExternalLink)(event),
        onkeydown: selectContentOnShortcut,
      }),
  };
};

/** Normalizes the paged content kinds' differing field names (PDF's 1-based `currentPage`;
 * comic/EPUB's 0-based `currentPage`/`currentChapter`) into a single 1-based `{current, total}`
 * for the shared page-controls header UI. */
function pagedContentInfo(
  content: Extract<FileViewerState, { status: 'ready' }>['content'],
  entrySize?: number,
): { readonly current: number; readonly total: number } | undefined {
  // Text is read in fixed byte windows; a window is a page, so long files get page controls too.
  if (content.kind === 'text') {
    if (content.atStart && content.atEnd) return undefined;
    if (content.markdownPages === true) {
      const current = content.page ?? 1;
      return { current, total: content.pageCount ?? current };
    }
    const totalBytes = Math.max(entrySize ?? content.windowEnd, content.windowEnd);
    return {
      current: Math.floor(content.windowOffset / TEXT_WINDOW_BYTES) + 1,
      total: Math.ceil(totalBytes / TEXT_WINDOW_BYTES),
    };
  }
  // JSON is read in the same 64 KB windows as text, so each window is a page. The last window is
  // bounded to the file's end, so it is the last page by flag rather than by offset.
  if (content.kind === 'structuredJson') {
    if (content.atStart && content.atEnd) return undefined;
    const total = Math.max(1, Math.ceil(content.sourceBytes / TEXT_WINDOW_BYTES));
    return {
      current: content.atEnd ? total : Math.floor(content.windowOffset / TEXT_WINDOW_BYTES) + 1,
      total,
    };
  }
  if (content.kind === 'pdf')
    // A PowerPoint preview reports the deck size up front (only the first page is loaded at first),
    // so prefer that over the 1-page first-slide document until the full PDF finishes converting.
    return { current: content.currentPage, total: content.slideTotal ?? content.pageCount };
  if (content.kind === 'comic')
    return { current: content.currentPage + 1, total: content.pageCount };
  if (content.kind === 'epub')
    return { current: content.currentChapter + 1, total: content.chapterCount };
  return undefined;
}

type ViewerOutlineItem = {
  readonly label: string;
  readonly level: number;
  readonly destination:
    | { readonly kind: 'epub'; readonly index: number; readonly fragment?: string }
    | { readonly kind: 'pdf'; readonly page: number }
    | { readonly kind: 'heading'; readonly index: number }
    | { readonly kind: 'text'; readonly offset: number; readonly length: number };
};

function htmlHeadingOutline(html: string): readonly ViewerOutlineItem[] {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  return Array.from(doc.querySelectorAll('h1, h2, h3, h4, h5, h6')).flatMap((heading, index) => {
    const label = heading.textContent?.replace(/\s+/g, ' ').trim();
    if (label === undefined || label === '') return [];
    const level = Number(heading.tagName.slice(1));
    return [{ label, level, destination: { kind: 'heading' as const, index } }];
  });
}

function htmlSourceHeadingOutline(html: string): readonly ViewerOutlineItem[] {
  const headings: ViewerOutlineItem[] = [];
  for (const match of html.matchAll(/<h([1-6])\b[^>]*>([\s\S]*?)<\/h\1\s*>/giu)) {
    const label = new DOMParser()
      .parseFromString(match[2] ?? '', 'text/html')
      .body.textContent?.replace(/\s+/g, ' ')
      .trim();
    if (label === undefined || label === '') continue;
    headings.push({
      label,
      level: Number(match[1]),
      destination: {
        kind: 'text',
        offset: match.index,
        length: Math.max(1, match[0].length),
      },
    });
  }
  return headings;
}

function viewerOutline(
  state: Extract<FileViewerState, { status: 'ready' }>,
): readonly ViewerOutlineItem[] {
  const content = state.content;
  if (content.kind === 'epub') {
    if (content.outline !== undefined && content.outline.length > 0) {
      return content.outline.map((item) => ({
        label: item.label,
        level: item.level,
        destination: {
          kind: 'epub' as const,
          index: item.chapterIndex,
          ...(item.fragment === undefined ? {} : { fragment: item.fragment }),
        },
      }));
    }
    return content.sectionLabels.map((label, index) => ({
      label: label ?? t('viewer', 'sectionNumber', { number: index + 1 }),
      level: 1,
      destination: { kind: 'epub', index },
    }));
  }
  if (content.kind === 'pdf') {
    return (content.outline ?? []).map((item) => ({
      label: item.label,
      level: item.level,
      destination: { kind: 'pdf', page: item.page },
    }));
  }
  if (content.kind === 'docx') return htmlHeadingOutline(content.sourceHtml);
  if (content.kind !== 'text') return [];
  const language = editableLanguageForExtension(state.entry.extension, state.entry.name);
  if (language === 'markdown') return htmlHeadingOutline(safeMarkdownHtml(content.text));
  const extension = state.entry.extension?.toLowerCase();
  if (extension === 'html' || extension === 'htm') {
    return htmlSourceHeadingOutline(content.text);
  }
  return [];
}

function metadataField(label: string, value: string, href?: string): m.Children {
  return m('.fm-file-viewer-metadata-field', [
    m('dt', label),
    m('dd', [
      href === undefined
        ? m('span', value)
        : m('a', { href, target: '_blank', rel: 'noopener noreferrer' }, value),
      tooltip(
        t('viewer', 'copyLabel', { label }),
        m(
          'button.fm-file-viewer-metadata-copy',
          {
            type: 'button',
            'aria-label': t('viewer', 'copyLabel', { label }),
            onclick: () =>
              void copyWithToast(() => copyText(value), t('viewer', 'labelCopied', { label })),
          },
          copyIcon({ size: 12 }),
        ),
      ),
    ]),
  ]);
}

function renderMetadataPanel(metadata: FileViewerMetadata | 'loading' | undefined): m.Children {
  if (metadata === undefined) return undefined;
  if (metadata === 'loading') {
    return m('.fm-file-viewer-metadata', [
      m('span', { role: 'status' }, t('viewer', 'loadingMetadata')),
      m(Skeleton, { count: 3, className: 'fm-file-viewer-metadata-skeleton' }),
    ]);
  }
  const fields: m.Children[] = [];
  if (metadata.kind === 'image') {
    if (metadata.width !== undefined && metadata.height !== undefined) {
      fields.push(
        metadataField(t('viewer', 'dimensions'), `${metadata.width} × ${metadata.height}`),
      );
    }
    fields.push(metadataField(t('viewer', 'type'), metadata.mimeType));
    if (metadata.sizeBytes !== undefined) {
      fields.push(
        metadataField(
          t('viewer', 'size'),
          formatEntrySize(
            { kind: 'file', size: metadata.sizeBytes },
            DEFAULT_ENTRY_FORMAT_SETTINGS,
          ),
        ),
      );
    }
    if (metadata.cameraMake !== undefined || metadata.cameraModel !== undefined) {
      fields.push(
        metadataField(
          t('viewer', 'camera'),
          [metadata.cameraMake, metadata.cameraModel].filter(Boolean).join(' '),
        ),
      );
    }
    if (metadata.dateTaken !== undefined) {
      fields.push(metadataField(t('viewer', 'dateTaken'), metadata.dateTaken));
    }
    if (metadata.gpsLatitude !== undefined && metadata.gpsLongitude !== undefined) {
      fields.push(
        metadataField(
          t('viewer', 'location'),
          `${metadata.gpsLatitude.toFixed(6)}, ${metadata.gpsLongitude.toFixed(6)}`,
        ),
      );
    }
  } else {
    fields.push(
      m('.fm-file-viewer-metadata-row', [
        metadataField(
          t('viewer', 'size'),
          metadata.sizeBytes === undefined
            ? '--'
            : formatEntrySize(
                { kind: 'file', size: metadata.sizeBytes },
                DEFAULT_ENTRY_FORMAT_SETTINGS,
              ),
        ),
        metadataField(
          metadata.windowedCount
            ? t('viewer', 'metadataLinesWindowed')
            : t('viewer', 'metadataLines'),
          String(metadata.lineCount),
        ),
        metadataField(
          metadata.windowedCount
            ? t('viewer', 'metadataCharactersWindowed')
            : t('viewer', 'metadataCharacters'),
          String(metadata.characterCount),
        ),
        metadataField(t('viewer', 'language'), metadata.language),
      ]),
    );
  }
  return m('.fm-file-viewer-metadata', m('dl', fields));
}

/** Renders the info panel's git history section (task 0135): commits touching this file, newest
 * first. Renders nothing while `gitHistory` is unset (panel closed, or the fetch hasn't started
 * yet) and nothing once resolved empty (the file has no history to show) - only a loading state
 * and a populated list are visible, so a plain file never grows an empty "History" heading. */
function renderGitHistorySection(
  gitHistory: readonly GitLogEntry[] | 'loading' | undefined,
): m.Children {
  if (gitHistory === undefined) return undefined;
  if (gitHistory === 'loading') {
    return m('.fm-file-viewer-git-history', [
      m('span', { role: 'status' }, t('viewer', 'loadingHistory')),
      m(Skeleton, { count: 2, className: 'fm-file-viewer-history-skeleton' }),
    ]);
  }
  if (gitHistory.length === 0) return undefined;
  return m('.fm-file-viewer-git-history', [
    m('h4.fm-file-viewer-git-history-heading', t('viewer', 'history')),
    m(
      'ul.fm-file-viewer-git-history-list',
      gitHistory.map((commit) =>
        m('li.fm-file-viewer-git-history-entry', { key: commit.commitId }, [
          m('span.fm-file-viewer-git-history-summary', commit.summary),
          m(
            'span.fm-file-viewer-git-history-meta',
            t('viewer', 'gitHistoryMeta', {
              author: commit.authorName,
              date: formatEntryModifiedAt(commit.committedAt),
              shortId: commit.shortId,
            }),
          ),
        ]),
      ),
    ),
  ]);
}

function renderSearchBar(
  attrs: FileViewerAttrs,
  search: FileViewerSearchState | undefined,
  onInputRef: (el: HTMLInputElement) => void,
  onClose: () => void,
): m.Children {
  const query = search?.query ?? '';
  const matches = search?.matches ?? [];
  const currentMatchIndex = search?.currentMatchIndex;
  return m('.fm-file-viewer-search', [
    m('input.fm-file-viewer-search-input', {
      type: 'text',
      autocomplete: 'new-password',
      autocapitalize: 'none',
      placeholder: t('viewer', 'searchPlaceholder'),
      value: query,
      'aria-label': t('viewer', 'searchThisFile'),
      oncreate: ({ dom }) => {
        const input = dom as HTMLInputElement;
        disableSearchInputCorrections(input);
        onInputRef(input);
      },
      onupdate: ({ dom }) => disableSearchInputCorrections(dom as HTMLInputElement),
      oninput: (event: InputEvent) =>
        attrs.onSearchQueryChange((event.currentTarget as HTMLInputElement).value),
      onkeydown: (event: KeyboardEvent) => {
        if (event.key === 'Escape') {
          onClose();
          return;
        }
        if (event.key === 'Enter') {
          event.preventDefault();
          attrs.onRunSearch();
        }
      },
    }),
    m(
      'button.fm-file-viewer-search-toggle',
      {
        type: 'button',
        title: t('viewer', 'matchCase'),
        'aria-pressed': search?.caseSensitive === true ? 'true' : 'false',
        onclick: () =>
          attrs.onSearchOptionChange({ caseSensitive: search?.caseSensitive !== true }),
      },
      'Aa',
    ),
    m(
      'button.fm-file-viewer-search-toggle',
      {
        type: 'button',
        title: t('viewer', 'matchWholeWord'),
        'aria-pressed': search?.wholeWord === true ? 'true' : 'false',
        onclick: () => attrs.onSearchOptionChange({ wholeWord: search?.wholeWord !== true }),
      },
      'Ab',
    ),
    m(
      'button.fm-file-viewer-search-toggle',
      {
        type: 'button',
        title: t('viewer', 'useRegex'),
        'aria-pressed': search?.regex === true ? 'true' : 'false',
        onclick: () => attrs.onSearchOptionChange({ regex: search?.regex !== true }),
      },
      '.*',
    ),
    m(
      'span.fm-file-viewer-search-count',
      search === undefined
        ? undefined
        : search.searching && matches.length === 0
          ? t('viewer', 'searching')
          : search.error !== undefined
            ? search.error
            : matches.length === 0
              ? query.trim() === ''
                ? undefined
                : t('viewer', 'noResults')
              : `${(currentMatchIndex ?? 0) + 1} of ${matches.length}${search.truncated ? '+' : ''}`,
    ),
    m(
      'button.fm-file-viewer-search-nav',
      {
        type: 'button',
        title: t('viewer', 'previousMatch'),
        disabled: matches.length === 0,
        onclick: attrs.onPreviousMatch,
      },
      '▲',
    ),
    m(
      'button.fm-file-viewer-search-nav',
      {
        type: 'button',
        title: t('viewer', 'nextMatch'),
        disabled: matches.length === 0,
        onclick: attrs.onNextMatch,
      },
      '▼',
    ),
    tooltip(
      t('viewer', 'closeSearch'),
      m(
        'button.fm-file-viewer-search-close',
        { type: 'button', 'aria-label': t('viewer', 'closeSearch'), onclick: onClose },
        closeIcon({ size: 13 }),
      ),
    ),
  ]);
}

function disableSearchInputCorrections(input: HTMLInputElement): void {
  const webkitInput = input as HTMLInputElement & { autocorrect: boolean };
  webkitInput.autocorrect = false;
  input.spellcheck = false;
  input.setAttribute('autocorrect', 'off');
  input.setAttribute('spellcheck', 'false');
}

interface TextContentAttrs {
  readonly viewerAttrs: FileViewerAttrs;
  readonly entryUri: string;
  readonly language: EditableLanguage;
  /** The entry is an HTML page, which has a rendered preview (the language is plain XML). */
  readonly isHtml: boolean;
  /** Shows the raw source instead of the rendered preview (the header's eye toggle). */
  readonly showSource: boolean;
  readonly text: string;
  readonly highlightOffset: number | undefined;
  readonly highlightLength: number | undefined;
  readonly onFindShortcut: () => void;
  readonly onExternalLink: (url: string) => void;
}

/** Whether a text file opens rendered (Markdown or HTML) and so has the header's preview toggle. */
function hasRenderedPreview(entry: EntrySummary): boolean {
  return (
    editableLanguageForExtension(entry.extension, entry.name) === 'markdown' ||
    isHtmlPreviewExtension(previewExtension(entry))
  );
}

/** Markdown and HTML open rendered, with a toggle to the raw text (syntax highlighted and
 * word-wrapped, read-only CodeMirror). Every other text file is the raw source only. The mode
 * is per opened file: it resets when the viewer moves to another entry. */
const TextContent: FactoryComponent<TextContentAttrs> = () => {
  return {
    view: ({ attrs }) => {
      const showSource = attrs.showSource;
      const rendered =
        attrs.language === 'markdown' ? 'markdown' : attrs.isHtml ? 'html' : undefined;
      const source = () =>
        m(LinkAwareEditor, {
          content: attrs.text,
          readOnly: true,
          ...(attrs.viewerAttrs.links === undefined ? {} : { links: attrs.viewerAttrs.links }),
          language: attrs.language,
          extensions: [EditorView.lineWrapping],
          // The viewer only ever holds a lazily-loaded window of a large file in memory (see
          // `TEXT_WINDOW_BYTES`), so CodeMirror's own find panel - which only searches that
          // window - is disabled in favor of the toolbar search above, backed by a whole-file
          // backend scan. Mod-F still does something useful: it focuses that search box.
          enableBuiltInSearch: false,
          onFindShortcut: attrs.onFindShortcut,
          ...(attrs.highlightOffset === undefined || attrs.highlightLength === undefined
            ? {}
            : {
                selection: {
                  from: attrs.highlightOffset,
                  to: attrs.highlightOffset + attrs.highlightLength,
                },
              }),
        });
      if (rendered === undefined || showSource) return source();
      return rendered === 'markdown'
        ? m(MarkdownPreview, {
            text: attrs.text,
            links: attrs.viewerAttrs.links,
            onExternalLink: attrs.onExternalLink,
            highlightOffset: attrs.highlightOffset,
            highlightLength: attrs.highlightLength,
          })
        : m('iframe.fm-file-viewer-html', {
            sandbox: '',
            title: t('viewer', 'htmlPreviewTitle'),
            srcdoc: sandboxedHtmlDocument(attrs.text),
          });
    },
  };
};

function renderTextBody(
  attrs: FileViewerAttrs,
  state: Extract<FileViewerState, { status: 'ready' }>,
  onFindShortcut: () => void,
  showSource: boolean,
  onExternalLink: (url: string) => void,
): m.Children {
  const content = state.content;
  if (content.kind !== 'text') return undefined;
  const editableLanguage = editableLanguageForExtension(state.entry.extension, state.entry.name);
  // Paging is in the breadcrumb bar (see `pagedContentInfo`), not under the text.
  return m('.fm-file-viewer-body.fm-file-viewer-body-text', {}, [
    m(TextContent, {
      viewerAttrs: attrs,
      entryUri: state.entry.location.uri,
      language: editableLanguage,
      isHtml: isHtmlPreviewExtension(previewExtension(state.entry)),
      showSource,
      text: content.text,
      highlightOffset: content.highlightOffset,
      highlightLength: content.highlightLength,
      onFindShortcut,
      onExternalLink,
    }),
    content.loadingMore ? m('.fm-file-viewer-loading-more', t('viewer', 'loadingMore')) : undefined,
    renderTextStatus(attrs, content),
  ]);
}

/** Encoding picker, line ending and byte order mark of a text file (task 0503). */
function renderTextStatus(attrs: FileViewerAttrs, content: FileViewerTextContent): m.Children {
  if (content.encoding === undefined || attrs.onSetTextEncoding === undefined) return undefined;
  const onSetTextEncoding = attrs.onSetTextEncoding;
  const lineEnding =
    content.lineEnding === undefined || content.lineEnding === 'none'
      ? undefined
      : content.lineEnding === 'mixed'
        ? t('viewer', 'lineEndingMixed')
        : content.lineEnding.toUpperCase();
  return m('.fm-file-viewer-text-status', [
    m('input.fm-file-viewer-encoding', {
      type: 'text',
      list: 'fm-file-viewer-encodings',
      value: content.encoding,
      title: t('viewer', 'textEncoding'),
      'aria-label': t('viewer', 'textEncoding'),
      onfocus: (event: FocusEvent) => (event.target as HTMLInputElement).select(),
      onchange: (event: Event) => {
        const picked = (event.target as HTMLInputElement).value.trim().toLowerCase();
        if (picked !== content.encoding && isDecodableLabel(picked)) {
          onSetTextEncoding(picked as TextEncodingLabel);
        } else {
          (event.target as HTMLInputElement).value = content.encoding ?? '';
        }
      },
    }),
    m(
      'datalist#fm-file-viewer-encodings',
      COMMON_ENCODINGS.map((label) => m('option', { value: label })),
    ),
    lineEnding === undefined ? undefined : m('span.fm-file-viewer-line-ending', lineEnding),
    content.byteOrderMark === true ? m('span.fm-file-viewer-bom', 'BOM') : undefined,
  ]);
}

function renderHexBody(
  attrs: FileViewerAttrs,
  state: Extract<FileViewerState, { status: 'ready' }>,
): m.Children {
  const content = state.content;
  if (content.kind !== 'hex') return undefined;
  const paginated = !content.atStart || !content.atEnd;
  const totalBytes = Math.max(state.entry.size ?? content.windowEnd, content.windowEnd);
  return m('.fm-file-viewer-body.fm-file-viewer-body-hex', {}, [
    m(
      'pre.fm-file-viewer-hex',
      selectableContent,
      formatHexDump(content.bytes, content.windowOffset),
    ),
    content.loadingMore ? m('.fm-file-viewer-loading-more', t('viewer', 'loadingMore')) : undefined,
    paginated
      ? m(
          '.fm-file-viewer-text-pagination',
          m(PaginationControls, {
            pagination: {
              page: Math.floor(content.windowOffset / TEXT_WINDOW_BYTES),
              pageSize: TEXT_WINDOW_BYTES,
              total: totalBytes,
            },
            onPaginationChange: ({ page }) => attrs.onLoadTextPage(page),
          }),
        )
      : undefined,
  ]);
}

function renderPluginPreviewBody(state: Extract<FileViewerState, { status: 'ready' }>): m.Children {
  const content = state.content;
  if (content.kind !== 'pluginPreview') return undefined;
  return m('.fm-file-viewer-body.fm-file-viewer-body-plugin-preview', [
    content.truncated
      ? m('.fm-file-viewer-plugin-preview-note', t('viewer', 'pluginPreviewTruncated'))
      : undefined,
    content.format === 'html'
      ? m('.fm-file-viewer-plugin-preview-html', m.trust(content.body))
      : m('pre.fm-file-viewer-plugin-preview-text', selectableContent, content.body),
  ]);
}

const STRUCTURED_ROW_HEIGHT = 20;
const STRUCTURED_COLUMN_WIDTH = 180;
const STRUCTURED_ROW_NUMBER_DIGIT_WIDTH = 7;
const STRUCTURED_ROW_NUMBER_PADDING = 8;

function structuredSortIndicator(direction: 'ascending' | 'descending'): m.Children {
  return m(
    'svg.fm-sort-indicator',
    {
      'aria-hidden': 'true',
      viewBox: '0 0 16 16',
      width: 12,
      height: 12,
    },
    m('path', {
      d: direction === 'ascending' ? 'M4 9 8 5l4 4' : 'M4 7l4 4 4-4',
      fill: 'none',
      stroke: 'currentColor',
      'stroke-width': 1.5,
      'stroke-linecap': 'round',
      'stroke-linejoin': 'round',
    }),
  );
}

const StructuredTable: FactoryComponent<{
  readonly attrs: FileViewerAttrs;
  readonly state: Extract<FileViewerState, { status: 'ready' }>;
}> = () => {
  let scrollTop = 0;
  let scrollLeft = 0;
  let viewportHeight = 480;
  let viewportWidth = 800;
  return {
    view: ({ attrs: wrapper }) => {
      const { attrs, state } = wrapper;
      if (state.content.kind !== 'structuredTable') return undefined;
      const content = state.content;
      const workbook = (content.sheets?.length ?? 0) > 0;
      const largestRowNumber = content.totalRows ?? content.indexedRows;
      const rowNumberWidth =
        content.showRowNumbers === true
          ? Math.max(1, String(largestRowNumber).length) * STRUCTURED_ROW_NUMBER_DIGIT_WIDTH +
            STRUCTURED_ROW_NUMBER_PADDING
          : 0;
      const sortEnabled =
        content.searchQuery !== '' ||
        (content.indexingComplete && content.sourceBytes <= STRUCTURED_SORT_MAX_BYTES);
      const sortDisabledReason = content.indexingComplete
        ? t('viewer', 'structuredSortLimit', {
            size: `${Math.round(STRUCTURED_SORT_MAX_BYTES / 1024)} KiB`,
          })
        : t('viewer', 'structuredSortAfterIndex');
      const visible = calculateVisibleWindow({
        entryCount: content.indexedRows,
        rowHeight: STRUCTURED_ROW_HEIGHT,
        scrollTop,
        viewportHeight,
        overscan: 6,
      });
      const columnCount = Math.max(
        content.headers.length,
        ...content.rows.map((row) => row.cells.length),
        1,
      );
      const dataScrollLeft = Math.max(0, scrollLeft - rowNumberWidth);
      const columnStart = Math.max(0, Math.floor(dataScrollLeft / STRUCTURED_COLUMN_WIDTH) - 2);
      const columnEnd = Math.min(
        columnCount,
        Math.ceil((dataScrollLeft + viewportWidth) / STRUCTURED_COLUMN_WIDTH) + 2,
      );
      const visibleRows = content.rows.filter(
        (row) => row.index >= visible.start && row.index < visible.end,
      );
      if (
        !content.loadingRows &&
        content.indexedRows > 0 &&
        (visible.start < content.rowStart || visible.end > content.rowStart + content.rows.length)
      ) {
        queueMicrotask(() => attrs.onLoadStructuredRows(visible.start));
      }
      const columns = Array.from(
        { length: columnEnd - columnStart },
        (_, index) => columnStart + index,
      );
      return m('.fm-structured-view', [
        m('.fm-structured-toolbar', [
          m('.fm-structured-search', [
            searchIcon({ size: 14, className: 'fm-structured-search-icon' }),
            m('input', {
              type: 'search',
              value: content.searchQuery,
              placeholder: t('viewer', 'structuredSearchRows'),
              oninput: (event: InputEvent) =>
                attrs.onSearchStructuredRows((event.currentTarget as HTMLInputElement).value),
            }),
          ]),
          workbook
            ? undefined
            : m(Select<string>, {
                className: 'fm-structured-option',
                appearance: 'outlined',
                label: t('viewer', 'structuredDelimiter'),
                options: [
                  { id: ',', label: t('viewer', 'structuredComma') },
                  { id: ';', label: t('viewer', 'structuredSemicolon') },
                  { id: '\t', label: t('viewer', 'structuredTab') },
                  { id: '|', label: t('viewer', 'structuredPipe') },
                ],
                checkedId: content.delimiter,
                onchange: (values: string[]) => {
                  const delimiter = values[0];
                  if (delimiter !== undefined)
                    attrs.onStructuredOptionsChange(delimiter, content.headerMode);
                },
              }),
          workbook
            ? undefined
            : m(Select<'auto' | 'firstRow' | 'none'>, {
                className: 'fm-structured-option',
                appearance: 'outlined',
                label: t('viewer', 'structuredHeader'),
                options: [
                  { id: 'auto' as const, label: t('viewer', 'structuredAuto') },
                  { id: 'firstRow' as const, label: t('viewer', 'structuredFirstRow') },
                  { id: 'none' as const, label: t('viewer', 'structuredNoHeader') },
                ],
                checkedId: content.headerMode,
                onchange: (values: ('auto' | 'firstRow' | 'none')[]) => {
                  const headerMode = values[0];
                  if (headerMode !== undefined)
                    attrs.onStructuredOptionsChange(content.delimiter, headerMode);
                },
              }),
          m(
            'span.fm-structured-progress',
            content.indexingComplete
              ? t('viewer', 'structuredRows', {
                  count: formatNumber(content.totalRows ?? content.indexedRows),
                })
              : t('viewer', 'structuredIndexedRows', {
                  count: formatNumber(content.indexedRows),
                }),
          ),
        ]),
        content.warning === undefined ? undefined : m('.fm-structured-warning', content.warning),
        m('.fm-structured-header-viewport', [
          m(
            '.fm-structured-header-row',
            {
              style: {
                width: `${rowNumberWidth + columnCount * STRUCTURED_COLUMN_WIDTH}px`,
                transform: `translateX(${-scrollLeft}px)`,
              },
            },
            [
              content.showRowNumbers === true
                ? m(
                    '.fm-structured-cell.fm-structured-header-cell.fm-structured-header-row-number',
                    {
                      style: {
                        left: '0',
                        width: `${rowNumberWidth}px`,
                      },
                    },
                    '#',
                  )
                : undefined,
              columns.map((column) =>
                m(
                  '.fm-structured-cell.fm-structured-header-cell',
                  {
                    style: {
                      left: `${rowNumberWidth + column * STRUCTURED_COLUMN_WIDTH}px`,
                      width: `${STRUCTURED_COLUMN_WIDTH}px`,
                    },
                  },
                  m(
                    'button.fm-structured-sort',
                    {
                      type: 'button',
                      disabled: !sortEnabled,
                      'aria-sort':
                        content.sortColumn === column ? content.sortDirection : undefined,
                      title: sortEnabled
                        ? content.sortColumn === column && content.sortDirection === 'descending'
                          ? t('viewer', 'structuredClearSort')
                          : t('viewer', 'structuredSortColumn')
                        : sortDisabledReason,
                      onclick: () => attrs.onSortStructuredRows(column),
                    },
                    [
                      content.headers[column] ??
                        t('viewer', 'structuredColumn', { number: column + 1 }),
                      content.sortColumn === column && content.sortDirection !== undefined
                        ? structuredSortIndicator(content.sortDirection)
                        : undefined,
                    ],
                  ),
                ),
              ),
            ],
          ),
        ]),
        m(
          '.fm-structured-scroll',
          {
            onscroll: (event: Event) => {
              const target = event.currentTarget as HTMLElement;
              scrollTop = target.scrollTop;
              scrollLeft = target.scrollLeft;
              viewportHeight = target.clientHeight;
              viewportWidth = target.clientWidth;
            },
          },
          m(
            '.fm-structured-canvas',
            {
              style: {
                height: `${visible.totalHeight}px`,
                width: `${rowNumberWidth + columnCount * STRUCTURED_COLUMN_WIDTH}px`,
              },
            },
            visibleRows.map((row) =>
              m(
                '.fm-structured-row',
                {
                  key: row.index,
                  style: {
                    top: `${row.index * STRUCTURED_ROW_HEIGHT}px`,
                    height: `${STRUCTURED_ROW_HEIGHT}px`,
                  },
                  'data-row-stripe': row.index % 2 === 1 ? 'alternate' : undefined,
                },
                [
                  content.showRowNumbers === true
                    ? m(
                        '.fm-structured-cell.fm-structured-row-number-cell',
                        {
                          style: {
                            left: '0',
                            width: `${rowNumberWidth}px`,
                          },
                        },
                        row.index + 1,
                      )
                    : undefined,
                  columns.map((column) =>
                    (() => {
                      const detail = row.cellDetails?.find((cell) => cell.column === column);
                      const formula = detail?.formula ?? undefined;
                      const title =
                        formula === undefined
                          ? (row.cells[column] ?? '')
                          : t('viewer', 'structuredFormulaValue', {
                              formula,
                              value: detail?.display ?? row.cells[column] ?? '',
                            });
                      return m(
                        '.fm-structured-cell',
                        {
                          style: {
                            left: `${rowNumberWidth + column * STRUCTURED_COLUMN_WIDTH}px`,
                            width: `${STRUCTURED_COLUMN_WIDTH}px`,
                          },
                          title,
                          'data-value-type': detail?.valueType,
                        },
                        row.cells[column] ?? '',
                      );
                    })(),
                  ),
                ],
              ),
            ),
          ),
        ),
        workbook
          ? m('.fm-structured-sheet-tabs', [
              m(
                '.fm-structured-sheet-tab-list',
                content.sheets?.map((sheet) =>
                  m(
                    'button.fm-structured-sheet-tab',
                    {
                      type: 'button',
                      className: sheet.name === content.selectedSheet ? 'active' : undefined,
                      'aria-pressed': sheet.name === content.selectedSheet,
                      onclick: () => attrs.onSelectStructuredSheet(sheet.name),
                    },
                    sheet.name,
                  ),
                ),
              ),
              tooltip(
                t('viewer', 'structuredShowRowNumbers'),
                tickBox({
                  className: 'fm-structured-row-number-toggle',
                  checked: content.showRowNumbers === true,
                  name: t('viewer', 'structuredShowRowNumbers'),
                  onToggle: () => attrs.onToggleStructuredRowNumbers(),
                  label: t('viewer', 'structuredRowsToggle'),
                }),
                {
                  className: 'fm-structured-row-number-control',
                  'data-tooltip-placement': 'above',
                },
              ),
            ])
          : undefined,
      ]);
    },
  };
};

function renderStructuredJson(state: Extract<FileViewerState, { status: 'ready' }>): m.Children {
  if (state.content.kind !== 'structuredJson') return undefined;
  const content = state.content;
  const bytes = Uint8Array.from(content.data);
  const decoder = new TextDecoder();
  const parts: m.Children[] = [];
  let cursor = 0;
  for (const token of content.tokens) {
    if (token.start > cursor) parts.push(decoder.decode(bytes.slice(cursor, token.start)));
    const end = token.start + token.length;
    parts.push(
      m(`span.fm-json-token-${token.kind}`, {}, decoder.decode(bytes.slice(token.start, end))),
    );
    cursor = end;
  }
  if (cursor < bytes.length) parts.push(decoder.decode(bytes.slice(cursor)));
  // Paging is in the breadcrumb bar (see `pagedContentInfo`), like text and PDF pages.
  return m('.fm-structured-json', [
    content.warning === undefined ? undefined : m('.fm-structured-warning', content.warning),
    m('pre.fm-structured-json-source.fm-structured-json-source-wrap', selectableContent, parts),
  ]);
}

/** Where the current touch began; module-level because Mithril re-runs the view between events. */
let swipeStart: { x: number; y: number } | undefined;

/** "+n" at an end of the thumbnail strip: how many items lie beyond the visible window. */
function moreIndicator(side: 'before' | 'after', count: number | undefined): m.Vnode[] {
  if (count === undefined || count <= 0) return [];
  return [
    m(
      'span.fm-file-viewer-strip-more',
      { key: `more-${side}`, 'aria-label': t('viewer', 'galleryMore', { count }) },
      `+${count}`,
    ),
  ];
}

function renderImageBody(
  attrs: FileViewerAttrs,
  state: Extract<FileViewerState, { status: 'ready' }>,
  onImageLoad: (image: HTMLImageElement, source: string) => void,
): m.Children {
  const content = state.content;
  if (content.kind !== 'image') return undefined;
  return m(
    '.fm-file-viewer-body.fm-file-viewer-body-image',
    {
      onwheel: (event: WheelEvent) => {
        event.preventDefault();
        if (event.deltaY < 0) attrs.onZoomIn();
        else if (event.deltaY > 0) attrs.onZoomOut();
      },
      // Swipe pages the lightbox (task 0311); a zoomed image keeps touch for panning.
      ontouchstart: (event: TouchEvent) => {
        const touch = event.touches.length === 1 ? event.touches[0] : undefined;
        swipeStart = touch === undefined ? undefined : { x: touch.clientX, y: touch.clientY };
      },
      ontouchend: (event: TouchEvent) => {
        const touch = event.changedTouches[0];
        const start = swipeStart;
        swipeStart = undefined;
        if (attrs.gallery === undefined || !content.fitToContainer) return;
        if (start === undefined || touch === undefined) return;
        const delta = swipeDelta(touch.clientX - start.x, touch.clientY - start.y);
        if (delta === -1) attrs.gallery.onPrevious();
        else if (delta === 1) attrs.gallery.onNext();
      },
    },
    m('img', {
      src: content.dataUri,
      onload: (event: Event & { redraw?: boolean }) => {
        event.redraw = false;
        if (event.target instanceof HTMLImageElement) onImageLoad(event.target, content.dataUri);
      },
      alt: state.entry.name,
      class: content.fitToContainer ? 'fm-file-viewer-image-fit' : undefined,
      style: content.fitToContainer ? undefined : { width: `${content.zoom * 100}%` },
    }),
  );
}

/** Renders one PDF page onto a canvas via pdf.js, scaled to fit the container on both axes.
 * Re-renders whenever `pageNumber` changes - tracked in local component state (`renderedPage`)
 * and checked from both `oncreate` and `onupdate`, rather than relying on Mithril's keyed-vnode
 * remount: a single, non-array child (as this is, inside `.fm-file-viewer-body-pdf`) only calls
 * `onupdate` on prop changes, never a fresh `oncreate`, so a `key`-only approach left page
 * navigation only moving the header's page counter without ever redrawing the canvas. Also
 * re-renders the current page (at the new size) whenever the container is resized, via
 * `ResizeObserver`, so the page keeps fitting the window rather than staying pinned to whatever
 * size the viewer happened to be when the page was first drawn. Surfaces render failures as text
 * instead of silently leaving the canvas blank, since a bad page (or a transient decode error) is
 * otherwise indistinguishable from "still loading". */
export function pdfRenderBounds(container: HTMLElement | null): {
  readonly width: number;
  readonly height: number;
} {
  if (container === null) return { width: 800, height: 1000 };
  const style = getComputedStyle(container);
  const pixels = (value: string): number => {
    const parsed = Number.parseFloat(value);
    return Number.isFinite(parsed) ? parsed : 0;
  };
  return {
    width: Math.max(
      1,
      Math.floor(container.clientWidth - pixels(style.paddingLeft) - pixels(style.paddingRight)),
    ),
    height: Math.max(
      1,
      Math.floor(container.clientHeight - pixels(style.paddingTop) - pixels(style.paddingBottom)),
    ),
  };
}

const PdfPageCanvas: FactoryComponent<{
  readonly document: PDFDocumentProxy;
  readonly searchDocument?: PDFDocumentProxy;
  readonly pageNumber: number;
  readonly zoom: number;
  readonly search?: FileViewerPdfSearchState;
}> = () => {
  let renderedDocument: PDFDocumentProxy | undefined;
  let renderedPage: number | undefined;
  let renderedZoom: number | undefined;
  let renderingDocument: PDFDocumentProxy | undefined;
  let renderingPage: number | undefined;
  let renderingZoom: number | undefined;
  let canvasRenderGeneration = 0;
  let renderedHighlightDocument: PDFDocumentProxy | undefined;
  let renderedHighlightKey: string | undefined;
  let error: string | undefined;
  let resizeObserver: ResizeObserver | undefined;
  // The canvas element itself persists across page navigation (no key remount - see the class
  // doc comment), so `oncreate` only fires once; the resize observer it sets up there must read
  // the *current* attrs on every resize, not the ones captured when it was created.
  let latestAttrs:
    | {
        document: PDFDocumentProxy;
        searchDocument?: PDFDocumentProxy;
        pageNumber: number;
        zoom: number;
        search?: FileViewerPdfSearchState;
      }
    | undefined;

  async function render(
    root: HTMLElement,
    attrs: {
      document: PDFDocumentProxy;
      searchDocument?: PDFDocumentProxy;
      pageNumber: number;
      zoom: number;
      search?: FileViewerPdfSearchState;
    },
  ): Promise<boolean> {
    const canvas = root.querySelector<HTMLCanvasElement>('.fm-file-viewer-pdf-canvas');
    if (canvas === null) return false;
    const generation = canvasRenderGeneration + 1;
    canvasRenderGeneration = generation;
    renderingDocument = attrs.document;
    renderingPage = attrs.pageNumber;
    renderingZoom = attrs.zoom;
    error = undefined;
    const { width, height } = pdfRenderBounds(root.parentElement);
    try {
      await renderPdfPageToCanvas(
        attrs.document,
        attrs.pageNumber,
        canvas,
        width,
        height,
        attrs.zoom,
      );
      if (canvasRenderGeneration !== generation) return false;
      renderedDocument = attrs.document;
      renderedPage = attrs.pageNumber;
      renderedZoom = attrs.zoom;
      renderingDocument = undefined;
      renderingPage = undefined;
      renderingZoom = undefined;
      return true;
    } catch (cause: unknown) {
      if (canvasRenderGeneration !== generation) return false;
      renderedPage = undefined;
      error = cause instanceof Error ? cause.message : t('viewer', 'failedToRenderPage');
      m.redraw();
      return false;
    }
  }
  function renderHighlights(
    root: HTMLElement,
    attrs: {
      document: PDFDocumentProxy;
      searchDocument?: PDFDocumentProxy;
      pageNumber: number;
      zoom: number;
      search?: FileViewerPdfSearchState;
    },
    force = false,
  ): void {
    const layer = root.querySelector<HTMLElement>('.fm-file-viewer-pdf-text-layer');
    if (layer === null) return;
    const search = attrs.search;
    const activeMatch = search?.matches[search.currentMatchIndex ?? -1];
    const activeOccurrenceIndex =
      activeMatch?.pageNumber === attrs.pageNumber ? activeMatch.occurrenceIndex : undefined;
    const highlightKey = `${attrs.pageNumber}:${attrs.zoom}:${search?.query ?? ''}:${search?.regex === true}:${search?.caseSensitive === true}:${search?.wholeWord === true}:${search?.searching === true}:${activeOccurrenceIndex ?? ''}`;
    if (
      !force &&
      renderedHighlightDocument === attrs.searchDocument &&
      renderedHighlightKey === highlightKey
    )
      return;
    renderedHighlightDocument = attrs.searchDocument;
    renderedHighlightKey = highlightKey;
    let expression: RegExp | undefined;
    if (
      attrs.searchDocument !== undefined &&
      search !== undefined &&
      search.query.trim() !== '' &&
      !search.searching &&
      search.error === undefined &&
      search.matches.some((match) => match.pageNumber === attrs.pageNumber)
    ) {
      try {
        expression = searchExpression(search);
      } catch {
        expression = undefined;
      }
    }
    const container = root.parentElement;
    const width = container?.clientWidth ?? 800;
    const height = container?.clientHeight ?? 1000;
    renderPdfSearchHighlights(
      attrs.searchDocument ?? attrs.document,
      attrs.pageNumber,
      layer,
      width,
      height,
      expression,
      activeOccurrenceIndex,
      attrs.zoom,
    ).catch(() => layer.replaceChildren());
  }
  function renderIfChanged(root: HTMLElement, attrs: NonNullable<typeof latestAttrs>): void {
    latestAttrs = attrs;
    if (
      renderedDocument === attrs.document &&
      renderedPage === attrs.pageNumber &&
      renderedZoom === attrs.zoom
    ) {
      renderHighlights(root, attrs);
      return;
    }
    if (
      renderingDocument === attrs.document &&
      renderingPage === attrs.pageNumber &&
      renderingZoom === attrs.zoom
    )
      return;
    void render(root, attrs).then((rendered) => {
      const latest = latestAttrs;
      if (
        rendered &&
        latest !== undefined &&
        latest.document === attrs.document &&
        latest.pageNumber === attrs.pageNumber &&
        latest.zoom === attrs.zoom
      ) {
        renderHighlights(root, latest, true);
      }
    });
  }
  return {
    view: ({ attrs }) =>
      error !== undefined
        ? m(
            '.fm-file-viewer-pdf-page-error',
            t('viewer', 'pageRenderFailed', { page: attrs.pageNumber, error }),
          )
        : m(
            '.fm-file-viewer-pdf-page',
            {
              oncreate: (vnode) => {
                const root = vnode.dom as HTMLElement;
                renderIfChanged(root, attrs);
                if (typeof ResizeObserver === 'function' && root.parentElement !== null) {
                  resizeObserver = new ResizeObserver(() => {
                    if (latestAttrs !== undefined) {
                      const resizedAttrs = latestAttrs;
                      void render(root, resizedAttrs).then((rendered) => {
                        if (rendered && latestAttrs === resizedAttrs) {
                          renderHighlights(root, resizedAttrs, true);
                        }
                      });
                    }
                  });
                  resizeObserver.observe(root.parentElement);
                }
              },
              onupdate: (vnode) => renderIfChanged(vnode.dom as HTMLElement, attrs),
              onremove: () => {
                resizeObserver?.disconnect();
                resizeObserver = undefined;
              },
            },
            [
              m('canvas.fm-file-viewer-pdf-canvas'),
              m('.fm-file-viewer-pdf-text-layer', { 'aria-hidden': 'true' }),
            ],
          ),
  };
};

function renderPagedSearchBar(
  search: FileViewerPdfSearchState | FileViewerEpubSearchState | undefined,
  placeholder: string,
  matchLabel: string,
  onQueryChange: (query: string) => void,
  onPreviousMatch: () => void,
  onNextMatch: () => void,
  onOptionChange: FileViewerAttrs['onSearchOptionChange'],
  onClose: () => void,
): m.Children {
  const query = search?.query ?? '';
  const matches = search?.matches ?? [];
  const currentMatchIndex = search?.currentMatchIndex;
  const currentMatch = matches[currentMatchIndex ?? 0];
  const matchPosition =
    currentMatch === undefined
      ? undefined
      : 'pageNumber' in currentMatch
        ? currentMatch.pageNumber
        : currentMatch.chapterNumber;
  return m('.fm-file-viewer-search', [
    m('input.fm-file-viewer-search-input', {
      type: 'text',
      autocomplete: 'new-password',
      autocapitalize: 'none',
      placeholder,
      value: query,
      'aria-label': placeholder,
      oncreate: ({ dom }) => disableSearchInputCorrections(dom as HTMLInputElement),
      onupdate: ({ dom }) => disableSearchInputCorrections(dom as HTMLInputElement),
      oninput: (event: InputEvent) =>
        onQueryChange((event.currentTarget as HTMLInputElement).value),
      onkeydown: (event: KeyboardEvent) => {
        if (event.key === 'Escape') onClose();
      },
    }),
    m(
      'button.fm-file-viewer-search-toggle',
      {
        type: 'button',
        title: t('viewer', 'matchCase'),
        'aria-pressed': search?.caseSensitive === true ? 'true' : 'false',
        onclick: () => onOptionChange({ caseSensitive: search?.caseSensitive !== true }),
      },
      'Aa',
    ),
    m(
      'button.fm-file-viewer-search-toggle',
      {
        type: 'button',
        title: t('viewer', 'matchWholeWord'),
        'aria-pressed': search?.wholeWord === true ? 'true' : 'false',
        onclick: () => onOptionChange({ wholeWord: search?.wholeWord !== true }),
      },
      'Ab',
    ),
    m(
      'button.fm-file-viewer-search-toggle',
      {
        type: 'button',
        title: t('viewer', 'useRegex'),
        'aria-pressed': search?.regex === true ? 'true' : 'false',
        onclick: () => onOptionChange({ regex: search?.regex !== true }),
      },
      '.*',
    ),
    m(
      'span.fm-file-viewer-search-count',
      search === undefined
        ? undefined
        : search.searching
          ? t('viewer', 'searching')
          : search.error !== undefined
            ? search.error
            : matches.length === 0
              ? query.trim() === ''
                ? undefined
                : t('viewer', 'noResults')
              : `${matchLabel} ${matchPosition} · ${(currentMatchIndex ?? 0) + 1} of ${matches.length}${search.searching ? '+' : ''}`,
    ),
    m(
      'button.fm-file-viewer-search-nav',
      {
        type: 'button',
        title: t('viewer', 'previousMatch'),
        disabled: matches.length === 0,
        onclick: onPreviousMatch,
      },
      '▲',
    ),
    m(
      'button.fm-file-viewer-search-nav',
      {
        type: 'button',
        title: t('viewer', 'nextMatch'),
        disabled: matches.length === 0,
        onclick: onNextMatch,
      },
      '▼',
    ),
    tooltip(
      t('viewer', 'closeSearch'),
      m(
        'button.fm-file-viewer-search-close',
        { type: 'button', 'aria-label': t('viewer', 'closeSearch'), onclick: onClose },
        closeIcon({ size: 13 }),
      ),
    ),
  ]);
}

const PDF_WHEEL_TURN_COOLDOWN_MS = 350;
let lastPdfWheelTurn = Number.NEGATIVE_INFINITY;

function renderPdfBody(
  attrs: FileViewerAttrs,
  state: Extract<FileViewerState, { status: 'ready' }>,
): m.Children {
  const content = state.content;
  if (content.kind !== 'pdf') return undefined;
  const body = m(
    '.fm-file-viewer-body.fm-file-viewer-body-pdf',
    {
      // Ctrl/Cmd + wheel (a trackpad pinch arrives as Ctrl + wheel) zooms. A plain wheel scrolls a
      // page taller than the pane and, once at its edge (or when it all fits), turns the page.
      onwheel: (event: WheelEvent) => {
        if (event.deltaY === 0) return;
        const down = event.deltaY > 0;
        if (event.ctrlKey || event.metaKey) {
          event.preventDefault();
          if (down) attrs.onZoomOut();
          else attrs.onZoomIn();
          return;
        }
        const body = event.currentTarget as HTMLElement;
        const atEdge = down
          ? body.scrollTop + body.clientHeight >= body.scrollHeight - 1
          : body.scrollTop <= 0;
        if (!atEdge) return;
        event.preventDefault();
        // Trackpad momentum keeps emitting events; one page turn per gesture burst.
        const now = event.timeStamp;
        if (now - lastPdfWheelTurn < PDF_WHEEL_TURN_COOLDOWN_MS) return;
        lastPdfWheelTurn = now;
        if (down) attrs.onNextPage();
        else attrs.onPreviousPage();
      },
    },
    m(PdfPageCanvas, {
      document: content.document,
      pageNumber: content.currentPage,
      zoom: content.zoom,
      ...(content.searchDocument === undefined ? {} : { searchDocument: content.searchDocument }),
      ...(state.pdfSearch === undefined ? {} : { search: state.pdfSearch }),
    }),
    // The converting bar is rendered *after* the canvas on purpose: a leading conditional sibling
    // would shift the canvas's index in this children array when the bar disappears, and Mithril
    // would remount PdfPageCanvas (destroying and recreating the <canvas>) - flashing the whole
    // page exactly when the deck finishes. Trailing it keeps the canvas's index stable. It is
    // absolutely positioned, so DOM order does not affect its place pinned to the top edge.
    content.slidesConverting
      ? m(
          '.fm-file-viewer-slide-progress[role=status]',
          { 'aria-label': t('viewer', 'convertingSlides') },
          m('span.fm-file-viewer-slide-progress-bar', { 'aria-hidden': 'true' }),
        )
      : undefined,
  );
  return pdfWorkspace(body, {
    content,
    name: state.entry.name,
    onSelectPage: attrs.onSelectPdfPage,
    ...(attrs.onSavePdfPages === undefined ? {} : { onSave: attrs.onSavePdfPages }),
  });
}
function renderComicBody(state: Extract<FileViewerState, { status: 'ready' }>): m.Children {
  const content = state.content;
  if (content.kind !== 'comic') return undefined;
  return m(
    '.fm-file-viewer-body.fm-file-viewer-body-image',
    content.currentPageDataUri === undefined
      ? m('span', t('viewer', 'loadingPage'))
      : m('img.fm-file-viewer-image-fit', {
          src: content.currentPageDataUri,
          alt: t('viewer', 'pageAlt', { page: content.currentPage + 1, name: state.entry.name }),
        }),
  );
}

function externalEpubUrl(href: string): string | undefined {
  const trimmed = href.trim();
  const candidate = trimmed.startsWith('//') ? `https:${trimmed}` : trimmed;
  try {
    const url = new URL(candidate);
    return url.protocol === 'http:' || url.protocol === 'https:' || url.protocol === 'mailto:'
      ? url.href
      : undefined;
  } catch {
    return undefined;
  }
}

function renderEpubBody(
  attrs: FileViewerAttrs,
  state: Extract<FileViewerState, { status: 'ready' }>,
  requestExternalLink: (url: string) => void,
): m.Children {
  const content = state.content;
  if (content.kind !== 'epub') return undefined;
  let chapterHtml = content.currentChapterHtml;
  const search = state.epubSearch;
  if (chapterHtml !== undefined && search !== undefined && search.query !== '') {
    try {
      const activeMatch =
        search.currentMatchIndex === undefined ||
        search.matches[search.currentMatchIndex]?.chapterNumber !== content.currentChapter + 1
          ? undefined
          : search.matches[search.currentMatchIndex]?.occurrenceIndex;
      chapterHtml = searchHtml(
        chapterHtml,
        search.query,
        search.regex === true,
        search.caseSensitive === true,
        search.wholeWord === true,
        activeMatch,
      ).html;
    } catch {
      // The controller reports malformed regexes; preserve readable chapter HTML meanwhile.
    }
  }
  const revealTarget = (vnode: m.VnodeDOM): void => {
    if (content.targetFragment !== undefined) {
      let fragment = content.targetFragment;
      try {
        fragment = decodeURIComponent(fragment);
      } catch {
        // Keep the literal fragment when an EPUB contains malformed percent encoding.
      }
      (vnode.dom as Element).querySelector(`#${CSS.escape(fragment)}`)?.scrollIntoView({
        block: 'start',
        inline: 'nearest',
      });
      return;
    }
    const activeMatch = (vnode.dom as Element).querySelector('.fm-document-search-match-active');
    if (activeMatch instanceof HTMLElement && typeof activeMatch.scrollIntoView === 'function') {
      activeMatch.scrollIntoView({ block: 'center', inline: 'nearest' });
    }
  };
  return m(
    '.fm-file-viewer-body.fm-file-viewer-body-epub',
    {
      tabindex: 0,
      'data-viewer-focus-target': true,
      onclick: (event: MouseEvent) => {
        const anchor =
          event.target instanceof Element
            ? event.target.closest<HTMLAnchorElement>('a[href]')
            : null;
        if (anchor === null) return;
        const href = anchor.getAttribute('href');
        if (href === null) return;
        event.preventDefault();
        const externalUrl = externalEpubUrl(href);
        if (externalUrl === undefined) attrs.onFollowEpubLink(href);
        else requestExternalLink(externalUrl);
      },
    },
    chapterHtml === undefined
      ? m('span', t('viewer', 'loadingChapter'))
      : m('.fm-file-viewer-epub-chapter.browser-default', {
          innerHTML: chapterHtml,
          style: { fontSize: `${content.zoom}em` },
          oncreate: revealTarget,
          onupdate: revealTarget,
        }),
  );
}

function renderDocxBody(state: Extract<FileViewerState, { status: 'ready' }>): m.Children {
  const content = state.content;
  if (content.kind !== 'docx') return undefined;
  const revealActiveMatch = (vnode: m.VnodeDOM): void => {
    (vnode.dom as Element)
      .querySelector('.fm-document-search-match-active')
      ?.scrollIntoView({ block: 'center', inline: 'nearest' });
  };
  return m('.fm-file-viewer-body.fm-file-viewer-body-docx', [
    m('.fm-file-viewer-docx-content.browser-default', {
      innerHTML: content.html,
      oncreate: revealActiveMatch,
      onupdate: revealActiveMatch,
    }),
    content.omittedFeatures.length === 0
      ? undefined
      : m(
          'p.fm-file-viewer-docx-limitations',
          t('viewer', 'docxContentOnly', { features: content.omittedFeatures.join(', ') }),
        ),
  ]);
}

interface PlaybackState {
  leave?: () => void;
}

function renderAudioBody(state: Extract<FileViewerState, { status: 'ready' }>): m.Children {
  const content = state.content;
  if (content.kind !== 'audio') return undefined;
  const autoplay = readAudioAutoplay();
  return m('.fm-file-viewer-body.fm-file-viewer-body-audio', [
    m('audio', {
      controls: true,
      autoplay,
      src: content.src,
      'aria-label': state.entry.name,
      oncreate: ({ dom, state: player }: m.VnodeDOM<unknown, PlaybackState>) => {
        player.leave = joinExclusivePlayback(dom as HTMLAudioElement);
      },
      onremove: ({ state: player }: m.VnodeDOM<unknown, PlaybackState>) => player.leave?.(),
    }),
    m('label.fm-file-viewer-autoplay', [
      m('input[type=checkbox]', {
        checked: autoplay,
        onchange: (event: Event) => writeAudioAutoplay((event.target as HTMLInputElement).checked),
      }),
      m('span', t('viewer', 'audioAutoplay')),
    ]),
  ]);
}

function formatArchiveBytes(bytes: number): string {
  if (bytes === 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  const unit = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const value = bytes / 1024 ** unit;
  return `${new Intl.NumberFormat(undefined, { maximumFractionDigits: unit === 0 ? 0 : 1 }).format(value)} ${units[unit]}`;
}

function renderArchiveSummary(state: Extract<FileViewerState, { status: 'ready' }>): m.Children {
  const content = state.content;
  if (content.kind !== 'archiveSummary') return undefined;
  const compressionRatio =
    content.compressedSize === undefined || content.compressedSize === 0
      ? t('viewer', 'archiveNotAvailable')
      : `${new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 }).format(
          content.uncompressedSize / content.compressedSize,
        )}:1`;
  const fields = [
    [t('viewer', 'archiveFormat'), content.format.toLocaleUpperCase()],
    [t('viewer', 'archiveFiles'), t('viewer', 'archiveFileCount', content.fileCount)],
    [
      t('viewer', 'archiveDirectories'),
      t('viewer', 'archiveDirectoryCount', content.directoryCount),
    ],
    [t('viewer', 'archiveUncompressedSize'), formatArchiveBytes(content.uncompressedSize)],
    [
      t('viewer', 'archiveCompressedSize'),
      content.compressedSize === undefined
        ? t('viewer', 'archiveNotAvailable')
        : formatArchiveBytes(content.compressedSize),
    ],
    [t('viewer', 'archiveCompressionRatio'), compressionRatio],
  ] as const;
  return m(
    '.fm-file-viewer-body.fm-file-viewer-archive-summary',
    m(
      'dl',
      fields.map(([label, value]) =>
        m('.fm-file-viewer-archive-summary-field', [m('dt', label), m('dd', value)]),
      ),
    ),
  );
}

function renderVideoBody(
  attrs: FileViewerAttrs,
  state: Extract<FileViewerState, { status: 'ready' }>,
): m.Children {
  const content = state.content;
  if (content.kind === 'videoExternal') {
    return renderExternalFallback(
      attrs,
      content.codecs === undefined
        ? t('viewer', 'videoExternalOnly')
        : `${t('viewer', 'videoCodecUnsupported')}: ${content.codecs.join(', ')}`,
    );
  }
  if (content.kind !== 'video') return undefined;
  // Keyed: another file gets a fresh element and fresh subtitle state.
  return [
    m(VideoView, {
      key: state.entry.location.uri,
      name: state.entry.name,
      content,
      ...(attrs.videoPosterDataUri === undefined ? {} : { poster: attrs.videoPosterDataUri }),
      ...(attrs.onSelectVideoAudio === undefined ? {} : { onAudioTrack: attrs.onSelectVideoAudio }),
      ...(attrs.onVideoPlaybackFailed === undefined
        ? {}
        : { onPlaybackFailed: attrs.onVideoPlaybackFailed }),
    }),
  ];
}

/**
 * Renders a preview-unavailable message: the human-readable reason on its own line, the raw
 * technical detail (everything after the first ": ") in a distinct, wrapping mono block so the
 * "reason: detail" colon pair no longer reads as one long wrapped line, plus a button that copies
 * the whole message verbatim. The detail keeps its own internal punctuation (e.g. "Format error
 * decoding Png: Invalid PNG signature") untouched.
 */
function renderPreviewErrorMessage(message: string): m.Children {
  const separator = message.indexOf(': ');
  const reason = separator < 0 ? message : message.slice(0, separator);
  const detail = separator < 0 ? undefined : message.slice(separator + 2);
  return m('.fm-file-viewer-error', [
    m('p.fm-file-viewer-error-reason', reason),
    detail === undefined ? undefined : m('pre.fm-file-viewer-error-detail', {}, detail),
    tooltip(
      t('viewer', 'copyText'),
      m(
        'button.fm-file-viewer-error-copy',
        {
          type: 'button',
          'aria-label': t('viewer', 'copyText'),
          onclick: () => void copyWithToast(() => copyText(message), t('viewer', 'textCopied')),
        },
        copyIcon({ size: 12 }),
      ),
    ),
  ]);
}

function renderExternalFallback(attrs: FileViewerAttrs, message: string): m.Children {
  return m('.fm-file-viewer-body.fm-file-viewer-external-fallback', [
    renderPreviewErrorMessage(message),
    m('.fm-file-viewer-fallback-actions', [
      attrs.quickLookAvailable
        ? m(
            'button.fm-file-viewer-quick-look',
            { type: 'button', onclick: attrs.onQuickLook },
            t('viewer', 'quickLook'),
          )
        : undefined,
      m(
        'button.fm-file-viewer-open-externally',
        { type: 'button', onclick: attrs.onOpenExternally },
        t('viewer', 'openExternally'),
      ),
    ]),
  ]);
}

/** macOS draws its window buttons top left, over the lightbox title. */
const isMacOS = typeof navigator !== 'undefined' && /Mac/i.test(navigator.platform);

/** The lightbox preferences, or the defaults when the host does not keep them. */
function lightboxOf(attrs: FileViewerAttrs): LightboxSettings {
  return attrs.lightbox ?? DEFAULT_LIGHTBOX_SETTINGS;
}

/** Shows or hides the caption under a lightbox photo; the key C does the same. */
function captionToggle(attrs: FileViewerAttrs): m.Children {
  const on = lightboxOf(attrs).captionsVisible;
  const label = t('viewer', 'captionToggle');
  return tooltip(
    label,
    m(
      'button.fm-file-viewer-caption-toggle',
      {
        type: 'button',
        'aria-label': label,
        'aria-pressed': on ? 'true' : 'false',
        onclick: () =>
          attrs.onLightbox?.((lightbox) => ({
            ...lightbox,
            captionsVisible: !lightbox.captionsVisible,
          })),
      },
      'CC',
    ),
  );
}

/** Play/stop the lightbox slideshow and set its pace; the keys S, Shift+= and Shift+- do the same. */
function slideshowControls(attrs: FileViewerAttrs): m.Children {
  const gallery = attrs.gallery;
  if (gallery === undefined) return undefined;
  const running = slideshowRunning();
  const advance = (): boolean => {
    if (gallery.index >= gallery.count - 1) return false;
    gallery.onNext();
    return true;
  };
  const pace = lightboxOf(attrs).slideshowIntervalMs;
  const changePace = (direction: 'faster' | 'slower'): void => {
    const next = nextSlideshowPace(pace, direction);
    attrs.onLightbox?.((lightbox) => ({ ...lightbox, slideshowIntervalMs: next }));
    setSlideshowPace(next);
  };
  const seconds = (pace / 1000).toLocaleString(undefined, {
    maximumFractionDigits: 1,
  });
  return m('.fm-file-viewer-slideshow', [
    tooltip(
      running ? t('viewer', 'slideshowStop') : t('viewer', 'slideshowStart'),
      m(
        'button.fm-file-viewer-slideshow-toggle',
        {
          type: 'button',
          'aria-label': running ? t('viewer', 'slideshowStop') : t('viewer', 'slideshowStart'),
          'aria-pressed': running ? 'true' : 'false',
          onclick: () => (running ? stopSlideshow() : startSlideshow(advance, pace)),
        },
        running ? '❚❚' : '▶',
      ),
    ),
    tooltip(
      t('viewer', 'slideshowSlower'),
      m(
        'button',
        {
          type: 'button',
          'aria-label': t('viewer', 'slideshowSlower'),
          onclick: () => changePace('slower'),
        },
        '−',
      ),
    ),
    m('span.fm-file-viewer-slideshow-pace', t('viewer', 'slideshowPace', { seconds })),
    tooltip(
      t('viewer', 'slideshowFaster'),
      m(
        'button',
        {
          type: 'button',
          'aria-label': t('viewer', 'slideshowFaster'),
          onclick: () => changePace('faster'),
        },
        '+',
      ),
    ),
  ]);
}

export const FileViewer: FactoryComponent<FileViewerAttrs> = () => {
  let searchInput: HTMLInputElement | undefined;
  let editingPage = false;
  let pageInputValue = '';
  let editingZoom = false;
  let zoomInputValue = '';
  let searchOpen = false;
  let initialSearchVisibilitySet = false;
  let outlineOpen = false;
  /** The file whose rendered Markdown/HTML is switched to its source; others open rendered. */
  let markdownSourceUri: string | undefined;
  let pendingExternalLink: string | undefined;
  let viewerElement: HTMLElement | undefined;
  let lightboxOpen = false;
  /** Source of the image detected as dark-and-transparent, and the person's own backdrop choice. */
  let darkImageSource: string | undefined;
  let backdropChoice: { readonly source: string; readonly light: boolean } | undefined;
  /** The thumbnail strip: shown outside the lightbox; inside it, the saved preference. */
  const thumbnailsShown = (attrs: FileViewerAttrs): boolean =>
    lightboxOpen ? lightboxOf(attrs).thumbnailsVisible : true;

  function onImageLoad(image: HTMLImageElement, source: string): void {
    const dark = imageNeedsLightBackdrop(image);
    if (dark === (darkImageSource === source)) return;
    darkImageSource = dark ? source : undefined;
    m.redraw();
  }

  function toggleBackdrop(source: string): void {
    backdropChoice = { source, light: !lightBackdropFor(source) };
  }

  /** Light backdrop for the current image: the person's toggle wins over the automatic guess. */
  function lightBackdropFor(source: string | undefined): boolean {
    if (source === undefined) return false;
    return backdropChoice?.source === source ? backdropChoice.light : darkImageSource === source;
  }
  let focusBeforeLightbox: HTMLElement | undefined;

  /** Moves focus into the lightbox when it opens and back to where it was when it closes. */
  function syncLightboxFocus(
    dom: HTMLElement,
    active: boolean,
    host: LightboxWindowHost | undefined,
  ): void {
    if (active === lightboxOpen) return;
    lightboxOpen = active;
    if (active) {
      const previous = document.activeElement;
      focusBeforeLightbox =
        previous instanceof HTMLElement && !dom.contains(previous) ? previous : undefined;
      dom.focus();
      return;
    }
    stopSlideshow();
    void leaveLightboxFullscreen(dom, host);
    const previous = focusBeforeLightbox;
    focusBeforeLightbox = undefined;
    if (previous?.isConnected) previous.focus();
  }

  /** Keeps Tab inside the modal lightbox. */
  function trapTab(event: KeyboardEvent, dom: HTMLElement): void {
    if (event.key !== 'Tab' || !lightboxOpen) return;
    const focusable = [
      ...dom.querySelectorAll<HTMLElement>(
        'button:not([disabled]), input:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])',
      ),
    ];
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (first === undefined || last === undefined) {
      event.preventDefault();
      return;
    }
    const current = document.activeElement;
    if (event.shiftKey && (current === first || current === dom)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && current === last) {
      event.preventDefault();
      first.focus();
    }
  }
  let currentAttrs: FileViewerAttrs | undefined;
  const closeSearch = (attrs: FileViewerAttrs): void => {
    searchOpen = false;
    const state = attrs.state;
    if (state.status !== 'ready') return;
    if (state.content.kind === 'pdf') attrs.onPdfSearchQueryChange('');
    else if (state.content.kind === 'epub') attrs.onEpubSearchQueryChange('');
    else if (state.content.kind === 'text' || state.content.kind === 'docx') {
      attrs.onSearchQueryChange('');
    }
  };
  const toggleSearch = (): void => {
    if (searchOpen && currentAttrs !== undefined) closeSearch(currentAttrs);
    else searchOpen = true;
    m.redraw.sync();
    if (searchOpen) {
      searchInput =
        viewerElement?.querySelector<HTMLInputElement>('.fm-file-viewer-search-input') ?? undefined;
      searchInput?.focus();
    }
  };
  return {
    view: ({ attrs }) => {
      currentAttrs = attrs;
      const state = attrs.state;
      if (!initialSearchVisibilitySet && state.status === 'ready') {
        initialSearchVisibilitySet = true;
        const initialQuery =
          state.content.kind === 'pdf'
            ? state.pdfSearch?.query
            : state.content.kind === 'epub'
              ? state.epubSearch?.query
              : state.search?.query;
        searchOpen = initialQuery !== undefined && initialQuery !== '';
      }
      const outline = state.status === 'ready' ? viewerOutline(state) : [];
      const imageSource =
        state.status === 'ready' && state.content.kind === 'image'
          ? state.content.dataUri
          : undefined;
      const search =
        state.status === 'ready' && (state.content.kind === 'text' || state.content.kind === 'docx')
          ? state.search
          : undefined;
      return m(
        'section.fm-file-viewer',
        {
          // A gallery item fills the window as a lightbox; Esc closes it (task 0311).
          class:
            attrs.gallery === undefined
              ? undefined
              : [
                  'fm-file-viewer-lightbox',
                  lightBackdropFor(imageSource) ? 'is-light-backdrop' : '',
                  isMacOS ? 'is-macos' : '',
                ]
                  .filter((name) => name !== '')
                  .join(' '),
          ...(attrs.gallery === undefined
            ? {}
            : { role: 'dialog', 'aria-modal': 'true', tabindex: '-1' }),
          'aria-label': t('viewer', 'viewing', { name: state.entry.name }),
          // The browser's own image menu (copy, download, inspect) means nothing for a local
          // file; the lightbox offers the file's regular commands instead.
          oncontextmenu: (event: MouseEvent) => {
            if (attrs.gallery === undefined || attrs.onContextMenu === undefined) return;
            if (event.target instanceof HTMLInputElement) return;
            event.preventDefault();
            attrs.onContextMenu(event.clientX, event.clientY);
          },
          onkeydown: (event: KeyboardEvent) => {
            if (viewerElement === undefined) return;
            trapTab(event, viewerElement);
            if (!lightboxOpen || event.ctrlKey || event.metaKey || event.altKey) return;
            const typing =
              event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement;
            if (typing) return;
            if (event.key === 'f' || event.key === 'F') {
              event.preventDefault();
              void toggleLightboxFullscreen(viewerElement, attrs.windowHost);
            } else if ((event.key === 'b' || event.key === 'B') && imageSource !== undefined) {
              event.preventDefault();
              toggleBackdrop(imageSource);
            }
          },
          oncreate: ({ dom }) => {
            viewerElement = dom as HTMLElement;
            viewerElement.addEventListener('fm-viewer-toggle-search', toggleSearch);
            syncLightboxFocus(viewerElement, attrs.gallery !== undefined, attrs.windowHost);
          },
          onupdate: ({ dom }) => {
            syncLightboxFocus(dom as HTMLElement, attrs.gallery !== undefined, attrs.windowHost);
          },
          onbeforeremove: () => {
            if (viewerElement !== undefined)
              syncLightboxFocus(viewerElement, false, attrs.windowHost);
            void leaveLightboxFullscreen(viewerElement, attrs.windowHost);
          },
          onremove: () => {
            // `onbeforeremove` is skipped when an ancestor is what gets removed.
            if (viewerElement !== undefined)
              syncLightboxFocus(viewerElement, false, attrs.windowHost);
            viewerElement?.removeEventListener('fm-viewer-toggle-search', toggleSearch);
            viewerElement = undefined;
            currentAttrs = undefined;
          },
        },
        [
          m('.fm-file-viewer-header', [
            outline.length > 0
              ? tooltip(
                  t('viewer', 'documentOutline'),
                  m(
                    'button.fm-file-viewer-outline-toggle',
                    {
                      type: 'button',
                      'aria-label': t('viewer', 'documentOutline'),
                      'aria-expanded': outlineOpen ? 'true' : 'false',
                      onclick: () => {
                        outlineOpen = !outlineOpen;
                      },
                    },
                    menuIcon({ size: 15 }),
                  ),
                )
              : undefined,
            m(
              'strong.fm-file-viewer-title',
              {
                class:
                  state.status === 'ready' && state.content.kind === 'sqlite'
                    ? 'is-crumb'
                    : undefined,
              },
              state.entry.name,
            ),
            state.status === 'ready' && state.content.kind === 'sqlite'
              ? sqliteTablePicker(state.content, attrs.sqlite)
              : undefined,
            attrs.gallery === undefined
              ? undefined
              : m('.fm-file-viewer-gallery', { role: 'group' }, [
                  tooltip(
                    t('viewer', 'galleryPrevious'),
                    m(
                      'button',
                      {
                        type: 'button',
                        'aria-label': t('viewer', 'galleryPrevious'),
                        disabled: attrs.gallery.index === 0,
                        onclick: attrs.gallery.onPrevious,
                      },
                      '‹',
                    ),
                  ),
                  m(
                    'span.fm-file-viewer-gallery-count',
                    { 'aria-live': 'polite' },
                    t('viewer', 'galleryPosition', {
                      index: attrs.gallery.index + 1,
                      count: attrs.gallery.count,
                    }),
                  ),
                  tooltip(
                    t('viewer', 'galleryNext'),
                    m(
                      'button',
                      {
                        type: 'button',
                        'aria-label': t('viewer', 'galleryNext'),
                        disabled: attrs.gallery.index === attrs.gallery.count - 1,
                        onclick: attrs.gallery.onNext,
                      },
                      '›',
                    ),
                  ),
                  lightboxOpen && state.status === 'ready' && state.content.kind === 'image'
                    ? slideshowControls(attrs)
                    : undefined,
                  lightboxOpen && state.status === 'ready' && state.content.kind === 'image'
                    ? captionToggle(attrs)
                    : undefined,
                  tooltip(
                    t('viewer', 'galleryThumbnails'),
                    m(
                      'button.fm-file-viewer-thumbnails-toggle',
                      {
                        type: 'button',
                        'aria-label': t('viewer', 'galleryThumbnails'),
                        'aria-pressed': thumbnailsShown(attrs) ? 'true' : 'false',
                        onclick: () =>
                          attrs.onLightbox?.((lightbox) => ({
                            ...lightbox,
                            thumbnailsVisible: !thumbnailsShown(attrs),
                          })),
                      },
                      '▦',
                    ),
                  ),
                  imageSource === undefined
                    ? undefined
                    : m(
                        'button.fm-file-viewer-backdrop',
                        {
                          type: 'button',
                          title: t('viewer', 'galleryBackdrop'),
                          'aria-label': t('viewer', 'galleryBackdrop'),
                          'aria-pressed': lightBackdropFor(imageSource) ? 'true' : 'false',
                          onclick: () => toggleBackdrop(imageSource),
                        },
                        '◐',
                      ),
                  m(
                    'button.fm-file-viewer-fullscreen',
                    {
                      type: 'button',
                      title: t('viewer', 'galleryFullscreen'),
                      'aria-label': t('viewer', 'galleryFullscreen'),
                      onclick: () => {
                        if (viewerElement !== undefined)
                          void toggleLightboxFullscreen(viewerElement, attrs.windowHost);
                      },
                    },
                    '⛶',
                  ),
                ]),
            state.status === 'ready' &&
            state.content.kind === 'pdf' &&
            state.content.editable === true &&
            attrs.onSavePdfPages !== undefined
              ? pageStripToggle(state.content.document)
              : undefined,
            state.status === 'ready' &&
            (state.content.kind === 'image' ||
              state.content.kind === 'pdf' ||
              state.content.kind === 'epub')
              ? m('.fm-file-viewer-zoom-controls', [
                  tooltip(
                    t('viewer', 'zoomOut'),
                    m('button', { type: 'button', onclick: attrs.onZoomOut }, '−'),
                  ),
                  editingZoom
                    ? m('input.fm-file-viewer-zoom-input', {
                        type: 'text',
                        inputmode: 'numeric',
                        min: '10',
                        max: '800',
                        value: zoomInputValue,
                        'aria-label': t('viewer', 'zoomPercent'),
                        oncreate: ({ dom }) => (dom as HTMLInputElement).select(),
                        oninput: (event: InputEvent) => {
                          zoomInputValue = (event.currentTarget as HTMLInputElement).value;
                        },
                        onkeydown: (event: KeyboardEvent) => {
                          if (event.key === 'Escape') editingZoom = false;
                          if (event.key !== 'Enter') return;
                          const value = Number((event.currentTarget as HTMLInputElement).value);
                          if (Number.isFinite(value)) attrs.onZoomChange(value / 100);
                          editingZoom = false;
                        },
                        onblur: () => {
                          editingZoom = false;
                          zoomInputValue = '';
                        },
                      })
                    : m(
                        'button.fm-file-viewer-zoom-level',
                        {
                          type: 'button',
                          title: t('viewer', 'zoomPercent'),
                          onclick: () => {
                            const content =
                              attrs.state.status === 'ready' ? attrs.state.content : undefined;
                            if (
                              content?.kind !== 'image' &&
                              content?.kind !== 'pdf' &&
                              content?.kind !== 'epub'
                            )
                              return;
                            zoomInputValue = String(Math.round(content.zoom * 100));
                            editingZoom = true;
                          },
                        },
                        state.content.kind === 'image' && state.content.fitToContainer
                          ? t('viewer', 'fit')
                          : `${Math.round(state.content.zoom * 100)}%`,
                      ),
                  tooltip(
                    t('viewer', 'zoomIn'),
                    m('button', { type: 'button', onclick: attrs.onZoomIn }, '+'),
                  ),
                  tooltip(
                    t('viewer', 'fitToWindow'),
                    m('button', { type: 'button', onclick: attrs.onResetZoom }, t('viewer', 'fit')),
                  ),
                ])
              : undefined,
            state.status === 'ready' &&
            pagedContentInfo(state.content, state.entry.size) !== undefined
              ? (() => {
                  const pageInfo = pagedContentInfo(state.content, state.entry.size);
                  if (pageInfo === undefined) return undefined;
                  const stepPage = (delta: -1 | 1) => {
                    if (state.content.kind === 'text')
                      attrs.onLoadTextPage(pageInfo.current - 1 + delta);
                    else if (state.content.kind === 'structuredJson')
                      attrs.onLoadJsonWindow((pageInfo.current - 1 + delta) * TEXT_WINDOW_BYTES);
                    else if (delta < 0) attrs.onPreviousPage();
                    else attrs.onNextPage();
                  };
                  return m('.fm-file-viewer-page-controls', [
                    tooltip(
                      t('viewer', 'previousPage'),
                      m(
                        'button',
                        {
                          type: 'button',
                          'aria-label': t('viewer', 'previousPage'),
                          disabled: pageInfo.current <= 1,
                          onclick: () => stepPage(-1),
                        },
                        '◀',
                      ),
                    ),
                    editingPage && (state.content.kind === 'epub' || state.content.kind === 'pdf')
                      ? m('.fm-file-viewer-page-editor', [
                          m('input.fm-file-viewer-page-input', {
                            type: 'text',
                            inputmode: 'numeric',
                            min: '1',
                            max: String(pageInfo.total),
                            value: pageInputValue,
                            'aria-label':
                              state.content.kind === 'epub'
                                ? t('viewer', 'selectSection')
                                : t('viewer', 'goToPage'),
                            oncreate: ({ dom }) => (dom as HTMLInputElement).select(),
                            oninput: (event: InputEvent) => {
                              pageInputValue = (event.currentTarget as HTMLInputElement).value;
                            },
                            onkeydown: (event: KeyboardEvent) => {
                              if (event.key === 'Escape') editingPage = false;
                              if (event.key !== 'Enter') return;
                              const value = Math.trunc(
                                Number((event.currentTarget as HTMLInputElement).value),
                              );
                              if (value >= 1 && value <= pageInfo.total) {
                                if (state.content.kind === 'epub') {
                                  attrs.onSelectEpubSection(value - 1);
                                } else {
                                  attrs.onSelectPdfPage(value);
                                }
                              }
                              editingPage = false;
                            },
                            onblur: () => {
                              editingPage = false;
                              pageInputValue = '';
                            },
                          }),
                          m('span', `/ ${pageInfo.total}`),
                        ])
                      : state.content.kind === 'epub' || state.content.kind === 'pdf'
                        ? m(
                            'button.fm-file-viewer-page-count',
                            {
                              type: 'button',
                              title:
                                state.content.kind === 'epub'
                                  ? t('viewer', 'selectSection')
                                  : t('viewer', 'goToPage'),
                              onclick: () => {
                                pageInputValue = String(pageInfo.current);
                                editingPage = true;
                              },
                            },
                            `${pageInfo.current} / ${pageInfo.total}`,
                          )
                        : m(
                            'span.fm-file-viewer-page-count',
                            `${pageInfo.current} / ${pageInfo.total}`,
                          ),
                    tooltip(
                      t('viewer', 'nextPage'),
                      m(
                        'button',
                        {
                          type: 'button',
                          'aria-label': t('viewer', 'nextPage'),
                          // Only the first slide is loaded while the rest convert.
                          disabled:
                            pageInfo.current >= pageInfo.total ||
                            (state.content.kind === 'pdf' && state.content.slidesConverting),
                          onclick: () => stepPage(1),
                        },
                        '▶',
                      ),
                    ),
                  ]);
                })()
              : undefined,
            state.status === 'ready' &&
            (state.content.kind === 'text' || state.content.kind === 'image')
              ? tooltip(
                  state.content.kind === 'image'
                    ? t('viewer', 'copyImage')
                    : t('viewer', 'copyText'),
                  m(
                    'button.fm-file-viewer-copy',
                    {
                      type: 'button',
                      'aria-label':
                        state.content.kind === 'image'
                          ? t('viewer', 'copyImage')
                          : t('viewer', 'copyText'),
                      onclick: () =>
                        void copyWithToast(
                          attrs.onCopy,
                          state.content.kind === 'image'
                            ? t('viewer', 'imageCopied')
                            : t('viewer', 'textCopied'),
                        ),
                    },
                    copyIcon({ size: 15 }),
                  ),
                )
              : undefined,
            // Rendered Markdown/HTML: eye on shows the preview, off shows the source.
            state.status === 'ready' &&
            state.content.kind === 'text' &&
            hasRenderedPreview(state.entry)
              ? (() => {
                  const showingSource = markdownSourceUri === state.entry.location.uri;
                  return tooltip(
                    t('viewer', 'textModeLabel'),
                    m(
                      'button.fm-file-viewer-preview-toggle',
                      {
                        type: 'button',
                        'aria-label': t(
                          'viewer',
                          showingSource ? 'textModeSource' : 'textModePreview',
                        ),
                        'aria-pressed': showingSource ? 'false' : 'true',
                        onclick: () => {
                          markdownSourceUri = showingSource ? undefined : state.entry.location.uri;
                        },
                      },
                      eyeIcon({ size: 15 }),
                    ),
                  );
                })()
              : undefined,
            state.status === 'ready' &&
            (state.content.kind === 'text' || state.content.kind === 'image')
              ? tooltip(
                  t('viewer', 'showInfo'),
                  m(
                    'button.fm-file-viewer-metadata-toggle',
                    {
                      type: 'button',
                      'aria-label': t('viewer', 'showInfo'),
                      'aria-pressed': state.metadataPanelOpen === true ? 'true' : 'false',
                      onclick: attrs.onToggleMetadata,
                    },
                    infoCircleIcon({ size: 15 }),
                  ),
                )
              : undefined,
            state.status === 'ready' &&
            state.geoView === undefined &&
            attrs.onOpenCsvOnMap !== undefined &&
            isCsvEntry(state.entry)
              ? m(
                  'button.fm-file-viewer-geo-toggle',
                  { type: 'button', onclick: attrs.onOpenCsvOnMap },
                  t('geo', 'showCsvOnMap'),
                )
              : undefined,
            state.status === 'ready' && state.geoView !== undefined && attrs.onToggleGeoRaw
              ? m(
                  'button.fm-file-viewer-geo-toggle',
                  { type: 'button', onclick: attrs.onToggleGeoRaw },
                  state.geoView === 'map' ? t('geo', 'showRaw') : t('geo', 'showMap'),
                )
              : undefined,
            state.status === 'ready' &&
            state.content.kind === 'geo' &&
            state.content.document.error == null &&
            attrs.onMinifyGeo !== undefined
              ? m(
                  'button.fm-file-viewer-geo-minify',
                  { type: 'button', onclick: attrs.onMinifyGeo },
                  t('geoMinify', 'viewerButton'),
                )
              : undefined,
            state.status === 'ready' &&
            state.content.kind === 'geo' &&
            state.content.document.error == null &&
            attrs.onConvertGeo !== undefined
              ? m(
                  'button.fm-file-viewer-geo-convert',
                  { type: 'button', onclick: attrs.onConvertGeo },
                  t('geoConvert', 'viewerButton'),
                )
              : undefined,
            state.status === 'ready' &&
            state.content.kind === 'geo' &&
            state.content.document.error == null &&
            state.entry.name.toLowerCase().endsWith('.geojson') &&
            attrs.onEditGeo !== undefined
              ? m(
                  'button.fm-file-viewer-geo-edit',
                  { type: 'button', onclick: attrs.onEditGeo },
                  t('geoEdit', 'edit'),
                )
              : undefined,
            attrs.onDocumentSummary === undefined || !supportsDocumentSummary(state.entry)
              ? undefined
              : m(
                  'button.fm-file-viewer-summary',
                  {
                    type: 'button',
                    onclick: attrs.onDocumentSummary,
                  },
                  t('documentSummary', documentSummaryActionKey(state.entry)),
                ),
            // A pane tab is closed from the tab header, so the header offers a new tab instead.
            // A standalone viewer window has no tab header and keeps the close button.
            attrs.onNewTab === undefined
              ? actionTooltip(
                  'core.view',
                  t('viewer', 'closeViewer'),
                  m(
                    'button.fm-file-viewer-close',
                    {
                      type: 'button',
                      'aria-label': t('viewer', 'closeViewer'),
                      onclick: attrs.onClose,
                    },
                    closeIcon({ size: 13 }),
                  ),
                )
              : newTabButton(attrs.onNewTab),
          ]),
          outlineOpen && outline.length > 0
            ? m(
                '.fm-file-viewer-outline',
                {
                  role: 'menu',
                  'aria-label': t('viewer', 'documentOutline'),
                  onkeydown: (event: KeyboardEvent) => {
                    if (event.key === 'Escape') outlineOpen = false;
                  },
                },
                outline.map((item, index) =>
                  m(
                    'button.fm-file-viewer-outline-item',
                    {
                      type: 'button',
                      role: 'menuitem',
                      title: item.label,
                      style: { paddingInlineStart: `${0.5 + (item.level - 1) * 0.75}rem` },
                      onclick: () => {
                        outlineOpen = false;
                        if (item.destination.kind === 'epub') {
                          if (item.destination.fragment === undefined) {
                            attrs.onSelectEpubSection(item.destination.index);
                          } else {
                            attrs.onSelectEpubSection(
                              item.destination.index,
                              item.destination.fragment,
                            );
                          }
                        } else if (item.destination.kind === 'pdf') {
                          attrs.onSelectPdfPage(item.destination.page);
                        } else if (item.destination.kind === 'text') {
                          attrs.onNavigateTextOffset(
                            item.destination.offset,
                            item.destination.length,
                          );
                        } else {
                          viewerElement
                            ?.querySelectorAll<HTMLElement>(
                              '.fm-file-viewer-markdown h1, .fm-file-viewer-markdown h2, .fm-file-viewer-markdown h3, .fm-file-viewer-markdown h4, .fm-file-viewer-markdown h5, .fm-file-viewer-markdown h6, .fm-file-viewer-docx-content h1, .fm-file-viewer-docx-content h2, .fm-file-viewer-docx-content h3, .fm-file-viewer-docx-content h4, .fm-file-viewer-docx-content h5, .fm-file-viewer-docx-content h6',
                            )
                            [item.destination.index]?.scrollIntoView({
                              block: 'start',
                              inline: 'nearest',
                            });
                        }
                      },
                    },
                    [
                      m('span.fm-file-viewer-outline-index', String(index + 1)),
                      m('span', item.label),
                    ],
                  ),
                ),
              )
            : undefined,
          m('.fm-file-viewer-search-slot', [
            searchOpen &&
            state.status === 'ready' &&
            (state.content.kind === 'text' || state.content.kind === 'docx')
              ? renderSearchBar(
                  attrs,
                  search,
                  (el) => {
                    searchInput = el;
                  },
                  () => closeSearch(attrs),
                )
              : undefined,
            searchOpen && state.status === 'ready' && state.content.kind === 'pdf'
              ? renderPagedSearchBar(
                  state.pdfSearch,
                  t('viewer', 'searchPdfPlaceholder'),
                  t('viewer', 'pageWord'),
                  attrs.onPdfSearchQueryChange,
                  attrs.onPreviousPdfMatch,
                  attrs.onNextPdfMatch,
                  attrs.onSearchOptionChange,
                  () => closeSearch(attrs),
                )
              : undefined,
            searchOpen && state.status === 'ready' && state.content.kind === 'epub'
              ? renderPagedSearchBar(
                  state.epubSearch,
                  t('viewer', 'searchThisFile'),
                  t('viewer', 'chapter'),
                  attrs.onEpubSearchQueryChange,
                  attrs.onPreviousEpubMatch,
                  attrs.onNextEpubMatch,
                  attrs.onSearchOptionChange,
                  () => closeSearch(attrs),
                )
              : undefined,
          ]),
          state.status === 'loading'
            ? m(
                '.fm-file-viewer-loading',
                {
                  role: 'status',
                  'aria-label': t('shell', 'loading'),
                },
                m('span.fm-file-viewer-loading-spinner', { 'aria-hidden': 'true' }),
              )
            : state.status === 'unsupported'
              ? renderExternalFallback(attrs, t('viewer', 'previewUnavailableGeneric'))
              : state.status === 'error'
                ? renderExternalFallback(attrs, state.message)
                : state.content.kind === 'text'
                  ? renderTextBody(
                      attrs,
                      state,
                      () => searchInput?.focus(),
                      markdownSourceUri === state.entry.location.uri,
                      (url) => {
                        pendingExternalLink = url;
                      },
                    )
                  : state.content.kind === 'hex'
                    ? renderHexBody(attrs, state)
                    : state.content.kind === 'pluginPreview'
                      ? renderPluginPreviewBody(state)
                      : state.content.kind === 'structuredTable'
                        ? m(StructuredTable, { attrs, state })
                        : state.content.kind === 'structuredJson'
                          ? renderStructuredJson(state)
                          : state.content.kind === 'sqlite'
                            ? m(SqliteBrowser, { content: state.content, actions: attrs.sqlite })
                            : state.content.kind === 'structuredFallback'
                              ? renderExternalFallback(attrs, state.content.message)
                              : state.content.kind === 'docxExternal' ||
                                  state.content.kind === 'pptxExternal'
                                ? renderExternalFallback(attrs, state.content.message)
                                : state.content.kind === 'audio'
                                  ? renderAudioBody(state)
                                  : state.content.kind === 'video' ||
                                      state.content.kind === 'videoExternal'
                                    ? renderVideoBody(attrs, state)
                                    : state.content.kind === 'pdfLocked'
                                      ? m(PdfLock, {
                                          key: state.entry.location.uri,
                                          wrongPassword: state.content.wrongPassword,
                                          onUnlock: attrs.documentActions?.onUnlock ?? noop,
                                        })
                                      : state.content.kind === 'pdf'
                                        ? renderPdfBody(attrs, state)
                                        : state.content.kind === 'comic'
                                          ? renderComicBody(state)
                                          : state.content.kind === 'epub'
                                            ? renderEpubBody(attrs, state, (url) => {
                                                pendingExternalLink = url;
                                              })
                                            : state.content.kind === 'docx'
                                              ? renderDocxBody(state)
                                              : state.content.kind === 'archiveSummary'
                                                ? renderArchiveSummary(state)
                                                : state.content.kind === 'geo'
                                                  ? attrs.mapClient === undefined
                                                    ? m('p.fm-geo-hint', t('geo', 'errorTitle'))
                                                    : m(GeoView, {
                                                        client: attrs.mapClient,
                                                        name: state.entry.name,
                                                        document: state.content.document,
                                                        selectedIndex: state.content.selectedIndex,
                                                        onSelect: attrs.onSelectGeoFeature ?? noop,
                                                        onShowRaw: attrs.onToggleGeoRaw ?? noop,
                                                        ...(attrs.onCsvOptions === undefined
                                                          ? {}
                                                          : { onCsvOptions: attrs.onCsvOptions }),
                                                        ...(attrs.onGeoLayer === undefined
                                                          ? {}
                                                          : { onLayer: attrs.onGeoLayer }),
                                                        ...(attrs.onGeoViewport === undefined
                                                          ? {}
                                                          : { onViewport: attrs.onGeoViewport }),
                                                      })
                                                  : state.content.kind === 'playlist'
                                                    ? m(PlaylistView, {
                                                        content: state.content,
                                                        ...(attrs.onPlayTracks === undefined
                                                          ? {}
                                                          : { onPlay: attrs.onPlayTracks }),
                                                      })
                                                    : state.content.kind === 'document'
                                                      ? [
                                                          // Keyed: another file gets fresh state.
                                                          m(DocumentView, {
                                                            key: state.entry.location.uri,
                                                            document: state.content.document,
                                                            actions: attrs.documentActions ?? {
                                                              onUnlock: noop,
                                                              onShowSource: noop,
                                                            },
                                                          }),
                                                        ]
                                                      : renderImageBody(attrs, state, onImageLoad),
          state.status === 'ready' && state.metadataPanelOpen === true
            ? m(
                // A plain text file's details fit one line: shown as a status bar, like the pane's.
                typeof state.metadata === 'object' &&
                  state.metadata.kind !== 'image' &&
                  state.fullMetadata === undefined &&
                  (state.gitHistory === undefined ||
                    (Array.isArray(state.gitHistory) && state.gitHistory.length === 0))
                  ? '.fm-file-viewer-info-panel.is-status'
                  : '.fm-file-viewer-info-panel',
                [
                  renderMetadataPanel(state.metadata),
                  // Above the long EXIF list, so the annotation is in view without scrolling.
                  attrs.photoClient === undefined || state.content.kind !== 'image'
                    ? undefined
                    : m(PhotoRecordSection, {
                        client: attrs.photoClient,
                        location: state.entry.location,
                        ...(attrs.onOpenPhoto === undefined
                          ? {}
                          : { onOpenPhoto: attrs.onOpenPhoto }),
                      }),
                  state.fullMetadata === undefined
                    ? undefined
                    : m(ImageMetadataView, {
                        metadata: state.fullMetadata,
                        ...(attrs.onOpenOnMap === undefined
                          ? {}
                          : { onOpenOnMap: attrs.onOpenOnMap }),
                      }),
                  renderGitHistorySection(state.gitHistory),
                ],
              )
            : undefined,
          lightboxOpen && attrs.marks !== undefined
            ? m('.fm-culling-lightbox', attrs.marks)
            : undefined,
          // The caption has its own room, reserved before its text arrives, so the picture keeps its
          // size when the caption loads (and never sits under it).
          lightboxOpen &&
          state.status === 'ready' &&
          attrs.photoClient !== undefined &&
          state.content.kind === 'image'
            ? m(
                '.fm-file-viewer-caption',
                {
                  // Hiding the caption keeps its room (empty), so the picture never resizes on toggle.
                  class: lightboxOf(attrs).captionsVisible ? undefined : 'is-hidden',
                  'aria-hidden': lightboxOf(attrs).captionsVisible ? undefined : 'true',
                  style: {
                    '--fm-caption-scale': String(lightboxOf(attrs).captionScalePercent / 100),
                  },
                },
                lightboxOf(attrs).captionsVisible
                  ? m(PhotoRecordSection, {
                      client: attrs.photoClient,
                      location: state.entry.location,
                      compact: true,
                      // The caption alone: tags make it harder to read under the picture.
                      withTags: false,
                    })
                  : undefined,
              )
            : undefined,
          attrs.gallery?.strip === undefined ||
          attrs.gallery.strip.length === 0 ||
          !thumbnailsShown(attrs)
            ? undefined
            : m(
                '.fm-file-viewer-strip',
                { role: 'group', 'aria-label': t('viewer', 'galleryStrip') },
                [
                  ...moreIndicator('before', attrs.gallery.stripBefore),
                  ...attrs.gallery.strip.map((item) =>
                    m(
                      'button.fm-file-viewer-strip-item',
                      {
                        key: item.key,
                        type: 'button',
                        title: item.name,
                        'aria-label': item.name,
                        'aria-current': item.current ? 'true' : undefined,
                        class: item.current ? 'is-current' : undefined,
                        onclick: item.onSelect,
                        oncreate: ({ dom }) => {
                          if (item.current)
                            (dom as HTMLElement).scrollIntoView?.({ inline: 'center' });
                        },
                      },
                      item.thumbnail === undefined
                        ? m('span.fm-file-viewer-strip-fallback', item.name)
                        : m('img', { src: item.thumbnail, alt: '', draggable: false }),
                    ),
                  ),
                  ...moreIndicator('after', attrs.gallery.stripAfter),
                ],
              ),
          // The photo's labels and description: a status bar, or in the lightbox a subtitle under the
          // picture (above the thumbnails).
          !lightboxOpen &&
          state.status === 'ready' &&
          attrs.photoClient !== undefined &&
          state.content.kind === 'image'
            ? m(PhotoRecordSection, {
                client: attrs.photoClient,
                location: state.entry.location,
                compact: true,
              })
            : undefined,
          attrs.footer,
          m(LazyModalPanel, {
            title: t('viewer', 'openExternalLinkTitle'),
            description: m(
              'p',
              t('viewer', 'openExternalLinkMessage', { url: pendingExternalLink ?? '' }),
            ),
            isOpen: pendingExternalLink !== undefined,
            closeOnEsc: true,
            onToggle: (open: boolean) => {
              if (!open) pendingExternalLink = undefined;
            },
            buttons: [
              {
                label: t('button', 'cancel'),
                onclick: () => {
                  pendingExternalLink = undefined;
                },
              },
              {
                label: t('viewer', 'openLink'),
                onclick: () => {
                  const url = pendingExternalLink;
                  pendingExternalLink = undefined;
                  if (url !== undefined) attrs.onOpenExternalLink(url);
                },
              },
            ],
          }),
        ],
      );
    },
  };
};
