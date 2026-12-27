import m, { type FactoryComponent } from 'mithril';
import type { OperationClient } from '../../api/client/operation-client.ts';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { errorText, t } from '../../i18n';
import type { DiffRow, DiffSegment, FileDiffResult, Location } from '../../models';
import { adjacentChange, changeBlockAt } from './file-diff-actions';
import './file-diff.css';
import { tickBox } from '../../components/tick-box';
import { formatBytes } from '../../i18n/format';
import { activeTheme } from '../../themes/active-theme';
import { type EditableLanguage, editableLanguageForExtension } from '../editor/editor-language';
import { highlightLine } from '../editor/line-highlight';
import { diffSpans } from './diff-spans';
import type { EditableFileClient, EditSession } from './edit-session';
import { createMergeSession, type MergeSession } from './merge-session';
import { MergeView } from './merge-view';
import { createRowSource, type RowSource } from './row-source';
import { type RevealRow, VirtualRows } from './virtual-rows';
import type { ChangeBlock } from './virtual-scroll';

/** The two files to diff, with the names shown in the header. */
export interface FileDiffRequest {
  readonly left: { readonly location: Location; readonly name: string };
  readonly right: { readonly location: Location; readonly name: string };
}

export interface FileDiffDialogAttrs {
  readonly request: FileDiffRequest | undefined;
  readonly client: Pick<OperationClient, 'diffFiles' | 'diffRows' | 'closeDiff'> &
    EditableFileClient;
  readonly onClose: () => void;
}

/** Height of one diff row in pixels; fixed so the list can be virtualized. */
export const DIFF_ROW_HEIGHT = 20;
/** The runs of changed rows, for the overview ruler. */
function changeBlocks(result: FileDiffResult): ChangeBlock[] {
  return result.changeStarts.map((start, index) => ({
    start,
    length: result.changeLengths[index] ?? 1,
  }));
}

function languageOf(name: string): EditableLanguage {
  const dot = name.lastIndexOf('.');
  return editableLanguageForExtension(dot < 0 ? undefined : name.slice(dot + 1), name);
}

function textCell(
  text: string | null | undefined,
  segments: readonly DiffSegment[],
  side: 'left' | 'right',
  language: EditableLanguage,
): m.Children {
  if (text == null) return undefined;
  const { syntax } = activeTheme();
  return diffSpans(highlightLine(text, language), segments).map((span) => {
    const style = span.token === undefined ? {} : { style: { color: syntax[span.token] } };
    if (span.changed) return m(`mark.fm-diff-mark.fm-diff-mark-${side}`, style, span.text);
    return span.token === undefined ? span.text : m('span', style, span.text);
  });
}

interface SideLanguages {
  readonly left: EditableLanguage;
  readonly right: EditableLanguage;
}

function diffRow(row: DiffRow, index: number, languages: SideLanguages): m.Vnode {
  return m(
    `.fm-diff-row.fm-diff-${row.kind}`,
    { key: index, role: 'row', style: { height: `${DIFF_ROW_HEIGHT}px` } },
    [
      m('span.fm-diff-line', row.leftLine ?? ''),
      m(
        'span.fm-diff-text.fm-diff-text-left',
        textCell(row.leftText, row.leftSegments, 'left', languages.left),
      ),
      m('span.fm-diff-line', row.rightLine ?? ''),
      m(
        'span.fm-diff-text.fm-diff-text-right',
        textCell(row.rightText, row.rightSegments, 'right', languages.right),
      ),
    ],
  );
}

/**
 * Read-only side-by-side file diff (task 0256). The backend aligns the lines and marks the
 * intra-line changes; this view only mounts the rows near the scroll position, so large diffs
 * stay cheap, and offers next/previous change navigation plus the ignore options.
 */
export const FileDiffDialog: FactoryComponent<FileDiffDialogAttrs> = () => {
  let result: FileDiffResult | undefined;
  let failure: string | undefined;
  let ignoreWhitespace = false;
  let ignoreCase = false;
  let loadedKey = '';
  let wasOpen = false;
  let abort: AbortController | undefined;
  let reveal: RevealRow | undefined;
  let currentRow = -1;
  let blocksOfResult: readonly ChangeBlock[] = [];
  let keyListener: ((event: KeyboardEvent) => void) | undefined;
  let merge: MergeSession | undefined;
  let rowSource: RowSource | undefined;
  /** The session whose edits are at risk, if any. */
  const session = (): EditSession | undefined => merge;
  /** What the person asked for while there were unsaved edits. */
  let pending: (() => void) | undefined;
  let latest: FileDiffDialogAttrs | undefined;

  const unloadGuard = (event: BeforeUnloadEvent) => {
    if (session()?.dirty === true) event.preventDefault();
  };

  /** Runs `proceed` now, or once the person has decided about unsaved edits. */
  function guarded(proceed: () => void): void {
    if (session()?.dirty === true) pending = proceed;
    else proceed();
  }

  function leaveEditing(): void {
    merge?.dispose();
    merge = undefined;
    pending = undefined;
  }

  // The files may have changed while editing them, so the comparison is read again.
  function backToCompare(): void {
    leaveEditing();
    if (latest !== undefined) load(latest);
  }

  function close(): void {
    guarded(() => {
      leaveEditing();
      latest?.onClose();
    });
  }

  function unsavedPrompt(): m.Children {
    const proceed = pending;
    if (proceed === undefined) return undefined;
    return m('.fm-diff-guard', { role: 'alertdialog', 'aria-label': t('fileDiff', 'unsaved') }, [
      m('strong', t('fileDiff', 'unsaved')),
      m(
        'button.fm-diff-guard-save',
        {
          type: 'button',
          onclick: () => {
            void session()
              ?.saveAll()
              .then((saved) => {
                pending = undefined;
                // A conflict or error stays visible beside its file.
                if (saved) proceed();
                m.redraw();
              });
          },
        },
        t('fileDiff', 'saveAndContinue'),
      ),
      m(
        'button.fm-diff-guard-discard',
        {
          type: 'button',
          onclick: () => {
            pending = undefined;
            proceed();
          },
        },
        t('fileDiff', 'discard'),
      ),
      m(
        'button.fm-diff-guard-cancel',
        {
          type: 'button',
          onclick: () => {
            pending = undefined;
          },
        },
        t('fileDiff', 'keepEditing'),
      ),
    ]);
  }

  function load(attrs: FileDiffDialogAttrs): void {
    const request = attrs.request;
    if (request === undefined) return;
    abort?.abort();
    const controller = new AbortController();
    abort = controller;
    releaseRows();
    result = undefined;
    failure = undefined;
    currentRow = -1;
    reveal = { row: 0 };
    attrs.client
      .diffFiles(
        request.left.location,
        request.right.location,
        { ignoreWhitespace, ignoreCase },
        controller.signal,
      )
      .then((response) => {
        if (controller.signal.aborted) {
          // An answer nobody waits for still holds an index on the backend.
          createRowSource(attrs.client, response, () => {}).dispose();
          return;
        }
        result = response;
        blocksOfResult = changeBlocks(response);
        rowSource = createRowSource(attrs.client, response, () => m.redraw());
        m.redraw();
      })
      .catch((error: unknown) => {
        if (controller.signal.aborted) return;
        failure = errorText(error);
        m.redraw();
      });
  }

  function releaseRows(): void {
    rowSource?.dispose();
    rowSource = undefined;
  }

  function requestKey(attrs: FileDiffDialogAttrs): string {
    const request = attrs.request;
    if (request === undefined) return '';
    return [
      request.left.location.uri,
      request.right.location.uri,
      ignoreWhitespace,
      ignoreCase,
    ].join('|');
  }

  function goToChange(direction: 1 | -1): void {
    if (result === undefined) return;
    const target = adjacentChange(result.changeStarts, currentRow, direction);
    if (target === undefined) return;
    currentRow = target;
    reveal = { row: target };
  }

  function handleKey(event: KeyboardEvent): boolean {
    if (event.key === 'F7' && !event.ctrlKey && !event.metaKey && !event.altKey) {
      const direction = event.shiftKey ? -1 : 1;
      if (merge === undefined) goToChange(direction);
      else merge.go(direction);
      return true;
    }
    if (merge === undefined) return false;
    if (event.ctrlKey && event.altKey && event.key === 'ArrowRight') merge.copy('right');
    else if (event.ctrlKey && event.altKey && event.key === 'ArrowLeft') merge.copy('left');
    // With unsaved edits the dialog does not close by itself, so Escape asks first.
    else if (event.key === 'Escape' && merge.dirty) close();
    else return false;
    return true;
  }

  // F7 / Shift+F7, taken in the capture phase so the panes behind never see them.
  function listenForKeys(): void {
    keyListener = (event) => {
      if (!handleKey(event)) return;
      event.preventDefault();
      event.stopPropagation();
      m.redraw();
    };
    window.addEventListener('keydown', keyListener, true);
    window.addEventListener('beforeunload', unloadGuard);
  }

  function stopListening(): void {
    if (keyListener !== undefined) window.removeEventListener('keydown', keyListener, true);
    window.removeEventListener('beforeunload', unloadGuard);
    keyListener = undefined;
  }

  function option(label: string, checked: boolean, onchange: (value: boolean) => void): m.Vnode {
    return tickBox({ className: 'fm-diff-option', checked, onToggle: onchange, label });
  }

  function mergeToolbar(current: MergeSession): m.Vnode {
    current.setOptions({ ignoreWhitespace, ignoreCase });
    const blocks = current.hunks().length;
    const position = current.current();
    return m('.fm-diff-toolbar', [
      m(
        'button.fm-diff-nav',
        {
          type: 'button',
          disabled: blocks === 0,
          title: 'Shift+F7',
          onclick: () => current.go(-1),
        },
        t('fileDiff', 'previousChange'),
      ),
      m(
        'button.fm-diff-nav',
        { type: 'button', disabled: blocks === 0, title: 'F7', onclick: () => current.go(1) },
        t('fileDiff', 'nextChange'),
      ),
      m(
        'span.fm-diff-summary',
        { role: 'status' },
        position < 0
          ? t('fileDiff', 'changes', blocks)
          : t('fileDiff', 'changePosition', { current: position + 1, total: blocks }),
      ),
    ]);
  }

  function modeSwitch(attrs: FileDiffDialogAttrs): m.Children {
    const request = attrs.request;
    if (request === undefined || result?.outcome !== 'text') return undefined;
    // Merging holds both files in an editor, which large files are too big for.
    if (result.windowId != null) return undefined;
    return m(
      'button.fm-diff-mode',
      {
        type: 'button',
        'aria-pressed': merge !== undefined ? 'true' : 'false',
        onclick: () => {
          if (merge === undefined) {
            merge = createMergeSession(attrs.client, request, () => m.redraw());
          } else guarded(backToCompare);
        },
      },
      merge === undefined ? t('fileDiff', 'merge') : t('fileDiff', 'compareView'),
    );
  }

  function body(languages: SideLanguages): m.Children {
    if (failure !== undefined) {
      return m(
        'p.fm-field-error',
        { role: 'alert' },
        t('fileDiff', 'failed', { message: failure }),
      );
    }
    if (result === undefined) return m('p', { role: 'status' }, t('fileDiff', 'loading'));
    if (result.outcome === 'tooLarge') {
      return m(
        'p.fm-diff-notice',
        { role: 'status' },
        t('fileDiff', 'tooLarge', {
          size: formatBytes(result.sizeLimitBytes),
          lines: result.lineLimit,
          left: formatBytes(result.leftSize),
          right: formatBytes(result.rightSize),
        }),
      );
    }
    if (result.outcome === 'binary') {
      return m(
        'p.fm-diff-notice',
        { role: 'status' },
        result.identical
          ? t('fileDiff', 'binaryIdentical')
          : t('fileDiff', 'binaryDifferent', { offset: result.firstDifferenceOffset ?? 0 }),
      );
    }
    const blocks = result.changeStarts.length;
    const position = changeBlockAt(result.changeStarts, currentRow);
    const source = rowSource;
    const failed = source?.failure();
    if (failed !== undefined) {
      return m('p.fm-field-error', { role: 'alert' }, t('fileDiff', 'failed', { message: failed }));
    }
    return [
      m('.fm-diff-toolbar', [
        m(
          'button.fm-diff-nav',
          {
            type: 'button',
            disabled: blocks === 0,
            'aria-keyshortcuts': 'Shift+F7',
            title: 'Shift+F7',
            onclick: () => goToChange(-1),
          },
          t('fileDiff', 'previousChange'),
        ),
        m(
          'button.fm-diff-nav',
          {
            type: 'button',
            disabled: blocks === 0,
            'aria-keyshortcuts': 'F7',
            title: 'F7',
            onclick: () => goToChange(1),
          },
          t('fileDiff', 'nextChange'),
        ),
        m(
          'span.fm-diff-summary',
          { role: 'status' },
          result.identical
            ? t('fileDiff', 'identical')
            : position < 0
              ? t('fileDiff', 'changes', blocks)
              : t('fileDiff', 'changePosition', { current: position + 1, total: blocks }),
        ),
      ]),
      m(VirtualRows, {
        rowCount: result.totalRows,
        rowHeight: DIFF_ROW_HEIGHT,
        label: t('fileDiff', 'title'),
        reveal,
        changes: blocksOfResult,
        rulerLabel: t('fileDiff', 'overview'),
        onRange: (start, end) => source?.ensure(start, end),
        renderRow: (index) => {
          const row = source?.row(index);
          return row === undefined
            ? m('.fm-diff-row', { key: index, style: { height: `${DIFF_ROW_HEIGHT}px` } })
            : diffRow(row, index, languages);
        },
      }),
    ];
  }

  return {
    onupdate: ({ attrs }) => {
      latest = attrs;
      const open = attrs.request !== undefined;
      const key = requestKey(attrs);
      if (open && keyListener === undefined) listenForKeys();
      if (!open) stopListening();
      // While editing, the merge view computes its own changes from the buffers.
      if (open && merge === undefined && (!wasOpen || key !== loadedKey)) {
        loadedKey = key;
        load(attrs);
      }
      if (!open) {
        leaveEditing();
        abort?.abort();
        releaseRows();
        result = undefined;
        failure = undefined;
        loadedKey = '';
      }
      wasOpen = open;
    },
    onremove: () => {
      abort?.abort();
      releaseRows();
      leaveEditing();
      stopListening();
    },
    view: ({ attrs }) => {
      latest = attrs;
      const request = attrs.request;
      const dirty = session()?.dirty === true;
      return m(LazyModalPanel, {
        title: t('fileDiff', 'title'),
        className: 'fm-dense-modal fm-file-diff-modal',
        description:
          request === undefined
            ? undefined
            : m('.fm-file-diff', [
                m('.fm-diff-header', [
                  m('span.fm-diff-name', request.left.name),
                  m('span.fm-diff-name', request.right.name),
                ]),
                m('.fm-diff-options', [
                  option(t('fileDiff', 'ignoreWhitespace'), ignoreWhitespace, (value) => {
                    ignoreWhitespace = value;
                  }),
                  option(t('fileDiff', 'ignoreCase'), ignoreCase, (value) => {
                    ignoreCase = value;
                  }),
                  modeSwitch(attrs),
                ]),
                unsavedPrompt(),
                merge === undefined
                  ? body({
                      left: languageOf(request.left.name),
                      right: languageOf(request.right.name),
                    })
                  : [
                      mergeToolbar(merge),
                      m(MergeView, {
                        session: merge,
                        names: { left: request.left.name, right: request.right.name },
                      }),
                    ],
              ]),
        isOpen: request !== undefined,
        closeOnEsc: !dirty,
        closeOnBackdropClick: !dirty,
        showCloseButton: !dirty,
        onToggle: (open: boolean) => {
          if (!open) close();
        },
        buttons: [{ label: t('button', 'close'), onclick: close }],
      });
    },
  };
};
