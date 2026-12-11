import m, { type FactoryComponent } from 'mithril';
import type { WorkspaceClient } from '../../api/client/workspace-client';
import { tickBox } from '../../components/tick-box';
import { byteCount, t } from '../../i18n';
import type { EnglishCatalogue } from '../../i18n/en';
import type { Location, PhotoSource, PhotoSourceEntry, PhotoSourceEvidence } from '../../models';
import { PhotoThumbnail, photoFileName } from './photo-search-panel';
import {
  PHOTO_SOURCES,
  type PhotoSourceController,
  type PhotoSourceViewState,
  selectedBytes,
} from './photo-source-controller';

type SourceText = keyof EnglishCatalogue['photoSource'];

const SOURCE_LABEL: Readonly<Record<PhotoSource, SourceText>> = {
  messaging: 'sourceMessaging',
  screenshot: 'sourceScreenshot',
  camera: 'sourceCamera',
  editedExported: 'sourceEditedExported',
  unknown: 'sourceUnknown',
};

/** Rule names from the backend's rule table (`fm-metadata` photo_source) to readable text. */
const RULE_TEXT: Readonly<Record<string, SourceText>> = {
  'name-whatsapp-android': 'r_nameWhatsappAndroid',
  'name-whatsapp-export': 'r_nameWhatsappExport',
  'name-telegram': 'r_nameTelegram',
  'name-signal': 'r_nameSignal',
  'name-messenger': 'r_nameMessenger',
  'folder-whatsapp': 'r_folderWhatsapp',
  'folder-messaging-app': 'r_folderMessagingApp',
  'name-screenshot': 'r_nameScreenshot',
  'name-screenshot-macos-legacy': 'r_nameScreenshotMacosLegacy',
  'name-screenshot-localised': 'r_nameScreenshotLocalised',
  'name-screen-capture': 'r_nameScreenCapture',
  'folder-screenshots': 'r_folderScreenshots',
  'exif-camera-capture': 'r_exifCameraCapture',
  'software-editor': 'r_softwareEditor',
  'name-ios-png': 'r_nameIosPng',
  'device-screen-size': 'r_deviceScreenSize',
  'name-camera': 'r_nameCamera',
  'exif-camera-make-model': 'r_exifCameraMakeModel',
  'exif-gps': 'r_exifGps',
  'exif-stripped-messaging-edge': 'r_exifStrippedMessagingEdge',
  'messaging-small-file': 'r_messagingSmallFile',
  'name-edited-suffix': 'r_nameEditedSuffix',
  'content-messaging': 'r_contentMessaging',
  'content-screenshot': 'r_contentScreenshot',
};

export function sourceLabel(source: PhotoSource): string {
  return t('photoSource', SOURCE_LABEL[source]);
}

/** A rule name as readable text; a rule this build does not know stays as its raw name. */
export function evidenceText(evidence: PhotoSourceEvidence): string {
  const key = RULE_TEXT[evidence.rule];
  const text = key === undefined ? evidence.rule : t('photoSource', key);
  return `${text} (${t('photoSource', evidence.strong ? 'strong' : 'weak')})`;
}

/** The evidence of one photo's source as a list, or a note that none was recorded. */
export function evidenceList(evidence: readonly PhotoSourceEvidence[]): m.Vnode {
  return evidence.length === 0
    ? m('p.fm-photo-source-evidence', t('photoSource', 'noEvidence'))
    : m(
        'ul.fm-photo-source-evidence',
        evidence.map((item) => m('li', { key: item.rule }, evidenceText(item))),
      );
}

export const TILE_WIDTH = 132;
export const TILE_HEIGHT = 164;
const DEFAULT_VIEWPORT = { width: 640, height: 480 };
const OVERSCAN_ROWS = 2;

/** Rows of a fixed-height grid that intersect the viewport, plus a little overscan. */
export function visibleRows(
  scrollTop: number,
  viewportHeight: number,
  rowHeight: number,
  rowCount: number,
  overscan = OVERSCAN_ROWS,
): { readonly start: number; readonly end: number } {
  const first = Math.floor(scrollTop / rowHeight) - overscan;
  const last = Math.ceil((scrollTop + viewportHeight) / rowHeight) + overscan;
  return { start: Math.max(0, first), end: Math.min(rowCount, Math.max(0, last)) };
}

interface GridAttrs {
  readonly client: Pick<WorkspaceClient, 'getThumbnail'>;
  readonly entries: readonly PhotoSourceEntry[];
  readonly selected: PhotoSourceViewState['selected'];
  readonly hasMore: boolean;
  readonly onToggle: (entry: PhotoSourceEntry) => void;
  readonly onOpen?: ((location: Location) => void) | undefined;
  readonly onNearEnd: () => void;
}

/** A thumbnail grid that renders only the rows in view; scrolling near the end asks for more. */
const SourceGrid: FactoryComponent<GridAttrs> = () => {
  let scrollTop = 0;
  let width = DEFAULT_VIEWPORT.width;
  let height = DEFAULT_VIEWPORT.height;
  let expanded: string | undefined;

  function measure(element: HTMLElement): void {
    if (element.clientWidth > 0) width = element.clientWidth;
    if (element.clientHeight > 0) height = element.clientHeight;
  }

  return {
    oncreate: ({ dom }) => measure(dom as HTMLElement),
    onupdate: ({ dom }) => measure(dom as HTMLElement),
    view: ({ attrs }) => {
      const columns = Math.max(1, Math.floor(width / TILE_WIDTH));
      const rowCount = Math.ceil(attrs.entries.length / columns);
      const { start, end } = visibleRows(scrollTop, height, TILE_HEIGHT, rowCount);
      const tiles = attrs.entries.slice(start * columns, end * columns);
      if (attrs.hasMore && end >= rowCount) queueMicrotask(attrs.onNearEnd);
      return m(
        '.fm-photo-source-grid',
        {
          tabindex: 0,
          onscroll: (event: Event & { redraw?: boolean }) => {
            const target = event.currentTarget as HTMLElement;
            measure(target);
            if (Math.abs(target.scrollTop - scrollTop) >= 1) {
              scrollTop = target.scrollTop;
            } else {
              event.redraw = false;
            }
          },
        },
        m(
          '.fm-photo-source-grid__canvas',
          { style: { height: `${rowCount * TILE_HEIGHT}px` } },
          tiles.map((entry, offset) => {
            const index = start * columns + offset;
            const row = Math.floor(index / columns);
            const column = index % columns;
            const uri = entry.location.uri;
            const isSelected = attrs.selected.has(uri);
            return m(
              '.fm-photo-source-tile',
              {
                key: uri,
                class: [isSelected ? 'is-selected' : '', entry.mine ? 'is-mine' : ''].join(' '),
                title: photoFileName(entry.location),
                style: {
                  width: `${TILE_WIDTH - 8}px`,
                  height: `${TILE_HEIGHT - 8}px`,
                  transform: `translate(${column * TILE_WIDTH}px, ${row * TILE_HEIGHT}px)`,
                },
              },
              [
                m(
                  'button.fm-photo-source-tile__open',
                  {
                    type: 'button',
                    onclick: () => attrs.onOpen?.(entry.location),
                  },
                  m(PhotoThumbnail, { client: attrs.client, location: entry.location }),
                ),
                tickBox({
                  className: 'fm-photo-source-tile__select',
                  checked: isSelected,
                  onToggle: () => attrs.onToggle(entry),
                  name: t('photoSource', 'tileSelect', { name: photoFileName(entry.location) }),
                }),
                m('.fm-photo-source-tile__meta', [
                  m(`span.fm-photo-source.is-${entry.source}`, sourceLabel(entry.source)),
                  m(
                    'button.btn-flat.fm-photo-source-tile__why',
                    {
                      type: 'button',
                      'aria-expanded': String(expanded === uri),
                      onclick: () => {
                        expanded = expanded === uri ? undefined : uri;
                      },
                    },
                    t('photoSource', 'showEvidence'),
                  ),
                ]),
                expanded === uri
                  ? m('.fm-photo-source-tile__evidence', [
                      m('strong', t('photoSource', 'evidenceTitle')),
                      evidenceList(entry.evidence),
                    ])
                  : undefined,
              ],
            );
          }),
        ),
      );
    },
  };
};

export interface PhotoSourceViewAttrs {
  readonly client: Pick<WorkspaceClient, 'getThumbnail'>;
  readonly controller: PhotoSourceController;
  readonly canDelete: boolean;
  readonly onOpen?: ((location: Location) => void) | undefined;
}

function dateInput(
  label: string,
  value: string,
  className: string,
  onChange: (value: string) => void,
): m.Vnode {
  return m('label.fm-photo-source-date', [
    label,
    m(`input.${className}`, {
      type: 'date',
      value,
      oninput: (event: InputEvent) => onChange((event.currentTarget as HTMLInputElement).value),
    }),
  ]);
}

/** "Photos by source": chips, folder, dates, a virtualised thumbnail grid and bulk actions. */
export const PhotoSourceView: FactoryComponent<PhotoSourceViewAttrs> = () => ({
  view: ({ attrs: { client, controller, canDelete, onOpen } }) => {
    const state = controller.state();
    const selectedCount = state.selected.size;
    return m('.fm-photo-source-view', [
      m('p.fm-photo-source-view__intro', t('photoSource', 'intro')),
      m(
        '.fm-photo-source-chips',
        { role: 'group', 'aria-label': t('photoSource', 'title') },
        PHOTO_SOURCES.map((source) =>
          m(
            `button.btn-flat.fm-photo-source-chip.is-${source}`,
            {
              key: source,
              type: 'button',
              'aria-pressed': String(state.sources.includes(source)),
              onclick: () => controller.toggleSource(source),
            },
            sourceLabel(source),
          ),
        ),
      ),
      m('.fm-photo-source-filter', [
        m(
          'span.fm-photo-source-folder',
          { title: state.folder?.uri },
          `${t('photoSource', 'folder')}: ${
            state.folder === undefined ? t('photoSource', 'noFolder') : photoFileName(state.folder)
          }`,
        ),
        tickBox({
          className: 'fm-photo-source-recursive',
          checked: state.recursive,
          onToggle: (checked) => controller.setRecursive(checked),
          label: t('photoSource', 'recursive'),
        }),
        dateInput(t('photoSource', 'from'), state.fromDate, 'fm-photo-source-from', (value) =>
          controller.setDates(value, state.toDate),
        ),
        dateInput(t('photoSource', 'to'), state.toDate, 'fm-photo-source-to', (value) =>
          controller.setDates(state.fromDate, value),
        ),
        tickBox({
          className: 'fm-photo-source-include-mine',
          checked: state.includeMine,
          onToggle: (checked) => controller.setIncludeMine(checked),
          label: t('photoSource', 'includeMine'),
        }),
        m(
          'button.btn.fm-photo-source-search',
          { type: 'button', disabled: state.busy, onclick: () => void controller.search() },
          state.loaded ? t('photoSource', 'refresh') : t('photoSource', 'search'),
        ),
      ]),
      state.error === undefined
        ? undefined
        : m('p.fm-knowledge-error', { role: 'alert' }, state.error),
      state.loaded
        ? m(
            'p.fm-photo-source-summary',
            { role: 'status' },
            t('photoSource', 'summary', {
              count: String(state.totalCount),
              size: byteCount(state.totalSizeBytes),
            }),
          )
        : undefined,
      m('.fm-photo-source-actions', [
        m(
          'button.btn-flat.fm-photo-source-select-messaging',
          {
            type: 'button',
            disabled: state.busy || state.folder === undefined,
            onclick: () => void controller.selectAllMessaging(),
          },
          t('photoSource', 'selectAllMessaging'),
        ),
        m(
          'button.btn-flat.fm-photo-source-select-all',
          {
            type: 'button',
            disabled: state.busy || state.sources.length === 0,
            onclick: () => void controller.selectAllMatching(),
          },
          t('photoSource', 'selectAllMatching'),
        ),
      ]),
      selectedCount === 0
        ? undefined
        : m('.fm-photo-source-selection', [
            m(
              'span.fm-photo-source-selected',
              { role: 'status' },
              t('photoSource', 'selected', {
                count: String(selectedCount),
                size: byteCount(selectedBytes(state)),
              }),
            ),
            state.truncated
              ? m(
                  'p.fm-photo-source-truncated',
                  { role: 'alert' },
                  t('photoSource', 'selectionTruncated', { count: String(selectedCount) }),
                )
              : undefined,
            canDelete
              ? m(
                  'button.btn.fm-photo-source-delete',
                  { type: 'button', onclick: () => void controller.deleteSelected() },
                  t('photoSource', 'deleteSelected'),
                )
              : undefined,
            m(
              'button.btn-flat.fm-photo-source-mine',
              { type: 'button', onclick: () => void controller.markSelected(true) },
              t('photoSource', 'markMine'),
            ),
            state.includeMine
              ? m(
                  'button.btn-flat.fm-photo-source-unmine',
                  { type: 'button', onclick: () => void controller.markSelected(false) },
                  t('photoSource', 'unmarkMine'),
                )
              : undefined,
            m(
              'button.btn-flat.fm-photo-source-clear',
              { type: 'button', onclick: () => controller.clearSelection() },
              t('photoSource', 'clearSelection'),
            ),
          ]),
      state.lastMarked.length === 0
        ? undefined
        : m(
            'button.btn-flat.fm-photo-source-undo',
            { type: 'button', onclick: () => void controller.undoMarked() },
            t('photoSource', 'undoMine'),
          ),
      state.loaded && state.entries.length === 0 && !state.busy
        ? m('p.fm-knowledge-status', { role: 'status' }, t('photoSource', 'empty'))
        : undefined,
      state.entries.length === 0
        ? undefined
        : m(SourceGrid, {
            client,
            entries: state.entries,
            selected: state.selected,
            hasMore: state.hasMore,
            onToggle: (entry) => controller.toggle(entry),
            onOpen,
            onNearEnd: () => void controller.loadMore(),
          }),
      state.hasMore
        ? m(
            'button.btn-flat.fm-photo-source-more',
            {
              type: 'button',
              disabled: state.busy,
              onclick: () => void controller.loadMore(),
            },
            t('photoSource', 'loadMore'),
          )
        : undefined,
    ]);
  },
});
