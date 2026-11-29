import m, { type FactoryComponent } from 'mithril';
import { FlatButton } from 'mithril-materialized';

import { t } from '../../i18n';
import type { DuplicateFile, DuplicateGroup, DuplicateScanProgress, Location } from '../../models';
import {
  type EntryFormatSettings,
  formatEntryModifiedAt,
} from '../entry-formatting/entry-formatting';
import type { DuplicateKeepRule } from './checksum-state';

export interface DuplicateReviewViewAttrs {
  readonly groups: readonly DuplicateGroup[];
  readonly isComplete: boolean;
  readonly isCancelled: boolean;
  readonly warningsCount: number;
  readonly selectedUris: ReadonlySet<string>;
  readonly totalReclaimableBytes: number;
  /** Where a running scan has got to. */
  readonly progress?: DuplicateScanProgress;
  readonly error?: string;
  /** Whether ticking this URI would remove the group's last surviving copy. */
  readonly isLastCopy: (uri: string) => boolean;
  readonly onToggle: (uri: string) => void;
  readonly onDeleteSelected: () => void;
  /** Ticks every copy except the newest or oldest in each group. */
  readonly onSelectKeeping: (rule: DuplicateKeepRule) => void;
  readonly onClearSelection: () => void;
  /** The file manager's date and size formats, so dates read as they do in the panes. */
  readonly formatSettings?: EntryFormatSettings;
}

/** What a running scan is doing, in words, with counts once the stage knows its total. */
export function duplicateProgressLabel(progress: DuplicateScanProgress | undefined): string {
  if (progress === undefined) return t('checksums', 'duplicateScanning');
  switch (progress.stage) {
    case 'listing':
      return t('checksums', 'duplicateStageListing');
    case 'groupBySize':
      return t('checksums', 'duplicateStageGroupBySize');
    case 'partialHash':
      return t('checksums', 'duplicateStagePartialHash', {
        processed: progress.filesProcessed,
        total: progress.filesTotal,
      });
    case 'fullHash':
      return t('checksums', 'duplicateStageFullHash', {
        processed: progress.filesProcessed,
        total: progress.filesTotal,
      });
  }
}

/** The folder path that holds a copy, decoded, without its file name. */
function parentPath(location: Location): string {
  const uri = location.uri.endsWith('/') ? location.uri.slice(0, -1) : location.uri;
  return decodeURIComponent(uri.slice(0, Math.max(0, uri.lastIndexOf('/'))));
}

/**
 * Labels each folder by the part of its path that differs from the others in the
 * same group, so two folders with the same name stay distinguishable.
 */
function folderLabels(paths: readonly string[]): string[] {
  const segments = paths.map((path) => path.split('/'));
  let shared = Math.min(...segments.map((parts) => parts.length));
  for (const parts of segments) {
    let length = 0;
    while (length < shared && parts[length] === segments[0]?.[length]) length++;
    shared = length;
  }
  return segments.map((parts) => {
    const distinct = parts.slice(shared);
    return distinct.length > 0 ? distinct.join('/') : parts.slice(-1).join('/');
  });
}

function name(location: Location): string {
  const uri = location.uri.endsWith('/') ? location.uri.slice(0, -1) : location.uri;
  const index = uri.lastIndexOf('/');
  return decodeURIComponent(index === -1 ? uri : uri.slice(index + 1));
}

function bytes(value: number): string {
  if (value < 1024) return `${value} B`;
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KB`;
  if (value < 1024 * 1024 * 1024) return `${(value / (1024 * 1024)).toFixed(1)} MB`;
  return `${(value / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

/**
 * One copy's row: a tick box and the copy's text, drawn by this app so no library
 * checkbox styling can change its size or position. The whole row toggles, and the
 * box is keyboard-operable with Space or Enter, announced as a checkbox.
 */
function copyRow(options: {
  checked: boolean;
  disabled: boolean;
  label: string;
  onToggle: () => void;
  children: m.Children;
}): m.Vnode {
  const toggle = (): void => {
    if (!options.disabled) options.onToggle();
  };
  return m(
    'div.duplicate-review__copy',
    {
      onclick: toggle,
      'data-disabled': options.disabled ? 'true' : undefined,
    },
    [
      m(
        'span.duplicate-review__tick',
        {
          role: 'checkbox',
          'aria-checked': String(options.checked),
          'aria-disabled': options.disabled ? 'true' : undefined,
          'aria-label': options.label,
          tabindex: options.disabled ? -1 : 0,
          onclick: (event: MouseEvent) => {
            event.stopPropagation();
            toggle();
          },
          onkeydown: (event: KeyboardEvent) => {
            if (event.key !== ' ' && event.key !== 'Enter') return;
            event.preventDefault();
            toggle();
          },
        },
        m('span.duplicate-review__tick-mark'),
      ),
      ...(Array.isArray(options.children) ? options.children : [options.children]),
    ],
  );
}

/**
 * Reviews duplicate groups before anything is deleted (spec §35, task 0077).
 *
 * Hardlink clusters are rendered as their own, visually distinct block: their
 * paths are one file, so deleting one reclaims nothing, and the checkbox is
 * annotated accordingly rather than being silently mixed in with real
 * duplicates. Deletion itself is delegated to the application's normal
 * delete-with-confirmation flow.
 */
export const DuplicateReviewView: FactoryComponent<DuplicateReviewViewAttrs> = () => ({
  view: ({ attrs }) => {
    const selectedCount = attrs.selectedUris.size;
    return m('section.duplicate-review', { 'aria-label': t('checksums', 'duplicateFiles') }, [
      m(
        'p.duplicate-review__summary',
        { role: 'status' },
        attrs.isCancelled
          ? t('checksums', 'duplicateCancelled')
          : attrs.isComplete
            ? t('checksums', 'duplicateSummary', {
                count: attrs.groups.length,
                size: bytes(attrs.totalReclaimableBytes),
              })
            : duplicateProgressLabel(attrs.progress),
      ),

      attrs.error !== undefined &&
        m('p.duplicate-review__error', { role: 'alert' }, [
          m('strong', t('checksums', 'errorLabel')),
          ` ${attrs.error}`,
        ]),

      attrs.warningsCount > 0 &&
        m(
          'p.duplicate-review__warnings',
          t('checksums', 'duplicateUnreadable', { count: attrs.warningsCount }),
        ),

      attrs.isComplete &&
        attrs.groups.length === 0 &&
        !attrs.isCancelled &&
        m('p.duplicate-review__empty', t('checksums', 'noDuplicateFiles')),

      m(
        'ul.duplicate-review__groups',
        attrs.groups.map((group) =>
          m('li.duplicate-review__group', { key: group.fullHash }, [
            m('h3.duplicate-review__group-title', [
              t('checksums', 'duplicateSizeEach', { size: bytes(group.size) }),
              m(
                'span.duplicate-review__reclaimable',
                t('checksums', 'duplicateReclaimable', {
                  size: bytes(group.reclaimableBytes),
                }),
              ),
            ]),

            group.distinctLocations.length > 0 &&
              m(
                'ul.duplicate-review__copies',
                (() => {
                  const files: readonly DuplicateFile[] =
                    group.distinctFiles ??
                    group.distinctLocations.map((location) => ({ location }));
                  const labels = folderLabels(files.map((file) => parentPath(file.location)));
                  return files.map((file, index) => {
                    const { location } = file;
                    const last = attrs.isLastCopy(location.uri);
                    const folder = { path: parentPath(location), name: labels[index] ?? '' };
                    const modified =
                      file.modifiedAt === undefined
                        ? undefined
                        : formatEntryModifiedAt(file.modifiedAt, attrs.formatSettings);
                    return m(
                      'li',
                      { key: location.uri },
                      copyRow({
                        checked: attrs.selectedUris.has(location.uri),
                        disabled: last,
                        label: name(location),
                        onToggle: () => attrs.onToggle(location.uri),
                        children: [
                          m('span.duplicate-review__path', { title: location.uri }, name(location)),
                          m(
                            'span.duplicate-review__folder',
                            { title: folder.path },
                            t('checksums', 'duplicateInFolder', { folder: folder.name }),
                          ),
                          modified !== undefined && m('span.duplicate-review__modified', modified),
                          last &&
                            m(
                              'span.duplicate-review__keep-hint',
                              t('checksums', 'duplicateLastCopyKept'),
                            ),
                        ],
                      }),
                    );
                  });
                })(),
              ),

            // Deliberately unkeyed: these sit alongside the unkeyed heading
            // and copy list above, and Mithril rejects a fragment that mixes
            // keyed and unkeyed siblings.
            ...group.hardlinkClusters.map((cluster) =>
              m('div.duplicate-review__hardlinks', [
                m('p.duplicate-review__hardlink-note', t('checksums', 'duplicateHardlinked')),
                m(
                  'ul.duplicate-review__copies',
                  cluster.locations.map((location) =>
                    m(
                      'li',
                      { key: location.uri },
                      copyRow({
                        checked: attrs.selectedUris.has(location.uri),
                        disabled: attrs.isLastCopy(location.uri),
                        label: name(location),
                        onToggle: () => attrs.onToggle(location.uri),
                        children: [
                          m('span.duplicate-review__path', { title: location.uri }, name(location)),
                        ],
                      }),
                    ),
                  ),
                ),
              ]),
            ),
          ]),
        ),
      ),

      m('div.duplicate-review__actions', [
        m(
          FlatButton,
          {
            className: 'duplicate-review__select',
            disabled: attrs.groups.length === 0,
            onclick: () => attrs.onSelectKeeping('newest'),
          },
          t('checksums', 'duplicateKeepNewest'),
        ),
        m(
          FlatButton,
          {
            className: 'duplicate-review__select',
            disabled: attrs.groups.length === 0,
            onclick: () => attrs.onSelectKeeping('oldest'),
          },
          t('checksums', 'duplicateKeepOldest'),
        ),
        m(
          FlatButton,
          {
            className: 'duplicate-review__select',
            disabled: selectedCount === 0,
            onclick: () => attrs.onClearSelection(),
          },
          t('checksums', 'duplicateClearSelection'),
        ),
        m(
          FlatButton,
          {
            className: 'duplicate-review__delete',
            disabled: selectedCount === 0,
            onclick: () => attrs.onDeleteSelected(),
          },
          selectedCount === 0
            ? t('checksums', 'deleteSelectedDuplicates')
            : t('checksums', 'deleteSelectedDuplicateCount', { count: selectedCount }),
        ),
      ]),
    ]);
  },
});
