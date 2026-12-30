import m, { type FactoryComponent } from 'mithril';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { t } from '../../i18n';
import { formatBytes, formatDateTime } from '../../i18n/format';
import type { EntrySummary, Location } from '../../models';
import { canUseSystemTrash } from '../operations/system-trash';
import { buildCleanupReport, DEFAULT_JUNK_PATTERNS, parseJunkPatterns } from './cleanup-report';

const isFolder = (entry: EntrySummary): boolean => entry.kind === 'directory';

const PATTERN_KEY = 'procyon.cleanupJunkPatterns';
/** Folders whose contents are counted to find the empty ones. */
const MAX_COUNTED_FOLDERS = 200;

export interface CleanupReportDialogAttrs {
  readonly folderName: string;
  readonly folder: Location;
  /** More of the folder is still to be loaded. */
  readonly partial: boolean;
  /** The entries the pane has loaded. */
  readonly entries: readonly EntrySummary[];
  /** Files anywhere below a folder. */
  readonly countFiles: (location: Location) => Promise<number>;
  readonly trash: (locations: readonly Location[]) => void;
  readonly deletePermanently: (locations: readonly Location[]) => void;
  readonly close: () => void;
}

type Tab = 'byType' | 'largest' | 'oldest' | 'empty' | 'junk';
const TABS: readonly Tab[] = ['byType', 'largest', 'oldest', 'empty', 'junk'];

/** The path below the folder, or the whole location for a result from somewhere else. */
function labelOf(folder: Location, entry: EntrySummary): string {
  const prefix = `${folder.uri.replace(/\/+$/, '')}/`;
  const uri = entry.location.uri;
  const path = uri.startsWith(prefix) ? uri.slice(prefix.length) : uri;
  try {
    return decodeURIComponent(path);
  } catch {
    return path;
  }
}

function storedPatterns(): string {
  return localStorage.getItem(PATTERN_KEY) ?? DEFAULT_JUNK_PATTERNS.join(', ');
}

/** What takes up a folder, with the selection handed to the ordinary trash and delete flows. */
export const CleanupReportDialog: FactoryComponent<CleanupReportDialogAttrs> = () => {
  let tab: Tab = 'byType';
  let patterns = storedPatterns();
  const selected = new Map<string, EntrySummary>();
  let empty: readonly EntrySummary[] | undefined;
  let counting = false;
  let closed = false;

  async function findEmpty(attrs: CleanupReportDialogAttrs): Promise<void> {
    if (counting || empty !== undefined) return;
    counting = true;
    const found: EntrySummary[] = [];
    const folders = attrs.entries.filter(isFolder).slice(0, MAX_COUNTED_FOLDERS);
    for (const folder of folders) {
      if (closed) return;
      // A folder that cannot be read is not reported as empty.
      const files = await attrs.countFiles(folder.location).catch(() => undefined);
      if (files === 0) found.push(folder);
    }
    empty = found;
    counting = false;
    m.redraw();
  }

  const toggle = (entries: readonly EntrySummary[], on: boolean): void => {
    for (const entry of entries) {
      if (on) selected.set(entry.id, entry);
      else selected.delete(entry.id);
    }
  };

  const total = (entries: readonly EntrySummary[]): number =>
    entries.reduce((sum, entry) => sum + (entry.kind === 'file' ? (entry.size ?? 0) : 0), 0);

  const row = (label: string, detail: string, entries: readonly EntrySummary[]) =>
    m('li', [
      m('label', [
        m('input', {
          type: 'checkbox',
          checked: entries.every((entry) => selected.has(entry.id)),
          onchange: (event: Event) =>
            toggle(entries, (event.currentTarget as HTMLInputElement).checked),
        }),
        m('span.fm-cleanup-name', label),
      ]),
      m('span.fm-cleanup-detail', detail),
    ]);

  const list = (
    folder: Location,
    entries: readonly EntrySummary[],
    detail: (entry: EntrySummary) => string,
  ) =>
    entries.length === 0
      ? m('p', t('cleanupReport', 'nothing'))
      : m(
          'ul.fm-cleanup-list',
          entries.map((entry) => row(labelOf(folder, entry), detail(entry), [entry])),
        );

  function body(attrs: CleanupReportDialogAttrs): m.Children {
    const report = buildCleanupReport(attrs.entries, parseJunkPatterns(patterns));
    const size = (entry: EntrySummary): string =>
      entry.kind === 'file' ? formatBytes(entry.size ?? 0) : '';
    const content = (): m.Children => {
      switch (tab) {
        case 'byType':
          return report.byType.length === 0
            ? m('p', t('cleanupReport', 'nothing'))
            : m(
                'ul.fm-cleanup-list',
                report.byType.map((group) =>
                  row(
                    group.extension === ''
                      ? t('cleanupReport', 'noExtension')
                      : `.${group.extension}`,
                    t('cleanupReport', 'groupDetail', {
                      count: group.entries.length,
                      size: formatBytes(group.bytes),
                    }),
                    group.entries,
                  ),
                ),
              );
        case 'largest':
          return list(attrs.folder, report.largest, size);
        case 'oldest':
          return list(attrs.folder, report.oldest, (entry) =>
            formatDateTime(entry.modifiedAt ?? ''),
          );
        case 'empty':
          if (!attrs.folder.uri.startsWith('file:')) {
            return m('p', t('cleanupReport', 'localOnly'));
          }
          if (attrs.entries.filter(isFolder).length > MAX_COUNTED_FOLDERS && !counting) {
            return [
              m('p', t('cleanupReport', 'folderLimit', { count: MAX_COUNTED_FOLDERS })),
              list(attrs.folder, empty ?? [], () => ''),
            ];
          }
          return counting || empty === undefined
            ? m('p', { role: 'status' }, t('cleanupReport', 'counting'))
            : list(attrs.folder, empty, () => '');
        case 'junk':
          return [
            m('label.fm-cleanup-patterns', [
              t('cleanupReport', 'patterns'),
              m('input', {
                type: 'text',
                value: patterns,
                onchange: (event: Event) => {
                  patterns = (event.currentTarget as HTMLInputElement).value;
                  selected.clear();
                  localStorage.setItem(PATTERN_KEY, patterns);
                },
              }),
            ]),
            list(attrs.folder, report.junk, size),
          ];
      }
    };
    // An entry that has left the listing is no longer acted on.
    const listed = new Set(attrs.entries.map((entry) => entry.id));
    const chosen = [...selected.values()].filter((entry) => listed.has(entry.id));
    const act = async (run: (locations: readonly Location[]) => void): Promise<void> => {
      let targets = chosen;
      if (tab === 'empty') {
        // A folder may have been filled since it was counted.
        const counts = await Promise.all(
          targets.map((entry) => attrs.countFiles(entry.location).catch(() => undefined)),
        );
        targets = targets.filter((_, index) => counts[index] === 0);
      }
      if (targets.length > 0) run(targets.map((entry) => entry.location));
      // The listing changes under the report once the operation runs.
      attrs.close();
    };
    const trashable = canUseSystemTrash(chosen.map((entry) => entry.location));
    return m('.fm-cleanup-report', [
      m('p', t('cleanupReport', 'scope', { count: attrs.entries.length })),
      attrs.partial ? m('p', { role: 'status' }, t('cleanupReport', 'partial')) : undefined,
      m(
        '.fm-cleanup-tabs',
        { role: 'tablist' },
        TABS.map((id) =>
          m(
            'button.btn-flat',
            {
              type: 'button',
              role: 'tab',
              'aria-selected': String(tab === id),
              onclick: () => {
                // Nothing stays selected out of sight.
                if (tab !== id) selected.clear();
                tab = id;
                if (id === 'empty' && attrs.folder.uri.startsWith('file:')) void findEmpty(attrs);
              },
            },
            t('cleanupReport', `tab_${id}`),
          ),
        ),
      ),
      m('.fm-cleanup-content', { role: 'tabpanel' }, content()),
      m('.fm-cleanup-actions', [
        m(
          'span',
          { role: 'status' },
          // A folder's size is not known here, so none is claimed.
          chosen.some(isFolder)
            ? t('cleanupReport', 'selectedCount', { count: chosen.length })
            : t('cleanupReport', 'selected', {
                count: chosen.length,
                size: formatBytes(total(chosen)),
              }),
        ),
        m(
          'button.btn.fm-cleanup-trash',
          {
            type: 'button',
            disabled: chosen.length === 0 || !trashable,
            onclick: () => void act(attrs.trash),
          },
          t('diskUsage', 'cleanupTrash'),
        ),
        m(
          'button.btn-flat.fm-cleanup-delete',
          {
            type: 'button',
            disabled: chosen.length === 0 || chosen.some((entry) => entry.readOnly),
            onclick: () => void act(attrs.deletePermanently),
          },
          t('cleanupReport', 'delete'),
        ),
      ]),
    ]);
  }

  return {
    onremove: () => {
      closed = true;
    },
    view: ({ attrs }) =>
      m(LazyModalPanel, {
        className: 'fm-dense-modal fm-cleanup-dialog',
        title: t('cleanupReport', 'title', { folder: attrs.folderName }),
        isOpen: true,
        closeOnEsc: true,
        onToggle: (open: boolean) => {
          if (!open) attrs.close();
        },
        description: body(attrs),
      }),
  };
};
