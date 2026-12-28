/**
 * Side-by-side comparison of two files (tasks 0256 and 0513): text rows, hex or images, merging
 * the two, and resolving conflicts.
 */
import { EditorView } from '@codemirror/view';
import m, { type FactoryComponent } from 'mithril';
import type { OperationClient } from '../../api/client/operation-client.ts';
import { LazyModalPanel } from '../../components/lazy-modal-panel';
import { tickBox } from '../../components/tick-box';
import { errorText, t } from '../../i18n';
import { formatBytes } from '../../i18n/format';
import type { FileDiffResult } from '../../models';
import { addUnsavedSource } from '../editor/unsaved-work';
import type { RangeClient } from './byte-source';
import { createCloseGuard } from './close-guard';
import { type ConflictSession, createConflictSession } from './conflict-session';
import { ConflictView } from './conflict-view';
import type { EditableFileClient, EditSession, NamedLocation } from './edit-session';
import { adjacentChange, changeBlockAt } from './file-diff-actions';
import { createHexDiffSession, type HexDiffSession } from './hex-diff-session';
import { HexDiffView } from './hex-diff-view';
import {
  createImageDiffSession,
  type ImageDiffSession,
  imageMediaType,
  MAX_IMAGE_BYTES,
} from './image-diff-session';
import { ImageDiffView } from './image-diff-view';
import { createMergeSession, type MergeSession } from './merge-session';
import { MergeView } from './merge-view';
import { createRowSource, type RowSource } from './row-source';
import { DIFF_ROW_HEIGHT, diffRow, languageOf, type SideLanguages } from './text-rows';
import { type RevealRow, VirtualRows } from './virtual-rows';
import type { ChangeBlock } from './virtual-scroll';
import './file-diff.css';

export { DIFF_ROW_HEIGHT };

/** Two files to compare, optionally with the base both were changed from. */
export interface FilePairRequest {
  readonly left: NamedLocation;
  readonly right: NamedLocation;
  readonly base?: NamedLocation;
}

/** One file holding conflict markers. */
export interface ConflictFileRequest {
  readonly conflicted: NamedLocation;
}

export type FileDiffRequest = FilePairRequest | ConflictFileRequest;

export type FileDiffClient = Pick<OperationClient, 'diffFiles' | 'diffRows' | 'closeDiff'> &
  EditableFileClient &
  RangeClient;

export interface FileDiffDialogAttrs {
  readonly request: FileDiffRequest | undefined;
  readonly client: FileDiffClient;
  readonly onClose: () => void;
}

/** The runs of changed rows, for the overview ruler. */
function changeBlocks(result: FileDiffResult): ChangeBlock[] {
  return result.changeStarts.map((start, index) => ({
    start,
    length: result.changeLengths[index] ?? 1,
  }));
}

function canShowImages(request: FilePairRequest, result: FileDiffResult): boolean {
  return (
    imageMediaType(request.left.name) !== undefined &&
    imageMediaType(request.right.name) !== undefined &&
    result.leftSize <= MAX_IMAGE_BYTES &&
    result.rightSize <= MAX_IMAGE_BYTES
  );
}

/**
 * Whether Escape closes something of an editor's first: its find or go-to-line panel, the
 * completion list, or an extended selection.
 */
function isForCodeMirror(event: KeyboardEvent): boolean {
  if (!(event.target instanceof Element)) return false;
  const editor = event.target.closest<HTMLElement>('.cm-editor');
  if (editor === null) return false;
  if (editor.querySelector('.cm-panel, .cm-tooltip-autocomplete') !== null) return true;
  const selection = EditorView.findFromDOM(editor)?.state.selection;
  return selection !== undefined && (selection.ranges.length > 1 || !selection.main.empty);
}

export const FileDiffDialog: FactoryComponent<FileDiffDialogAttrs> = () => {
  let latest: FileDiffDialogAttrs | undefined;
  let loadedKey = '';
  let wasOpen = false;
  let ignoreWhitespace = false;
  let ignoreCase = false;
  let keyListener: ((event: KeyboardEvent) => void) | undefined;

  // What the comparison shows.
  let result: FileDiffResult | undefined;
  let failure: string | undefined;
  let abort: AbortController | undefined;
  let rowSource: RowSource | undefined;
  let hexSession: HexDiffSession | undefined;
  let imageSession: ImageDiffSession | undefined;
  /** Images that are also text or bytes can be shown that way instead. */
  let showContent = false;
  let blocks: readonly ChangeBlock[] = [];
  let reveal: RevealRow | undefined;
  let currentRow = -1;
  /** The comparison was made again and no rows have been read from it yet. */
  let comparedAgain = false;

  // What is being edited.
  let merge: MergeSession | undefined;
  let conflicts: ConflictSession | undefined;
  const editing = (): EditSession | undefined => merge ?? conflicts;
  const guard = createCloseGuard(editing);

  const removeUnsaved = addUnsavedSource(() => editing()?.dirty === true);

  function releaseComparison(): void {
    abort?.abort();
    rowSource?.dispose();
    hexSession?.dispose();
    imageSession?.dispose();
    rowSource = undefined;
    hexSession = undefined;
    imageSession = undefined;
    result = undefined;
    failure = undefined;
  }

  function releaseEditing(): void {
    merge?.dispose();
    conflicts?.dispose();
    merge = undefined;
    conflicts = undefined;
    guard.reset();
  }

  function openConflicts(attrs: FileDiffDialogAttrs, request: FileDiffRequest): void {
    const redraw = () => m.redraw();
    if ('conflicted' in request) {
      conflicts = createConflictSession(attrs.client, request.conflicted, redraw);
    } else if (request.base !== undefined) {
      conflicts = createConflictSession(attrs.client, request.left, redraw, {
        base: request.base,
        theirs: request.right,
      });
    }
  }

  // Few indexes are held by the backend, so another view may have pushed this one out.
  function compareAgain(row: number): boolean {
    if (comparedAgain || latest === undefined) return false;
    comparedAgain = true;
    load(latest, row);
    m.redraw();
    return true;
  }

  function load(attrs: FileDiffDialogAttrs, row = 0): void {
    const request = attrs.request;
    if (request === undefined) return;
    releaseComparison();
    if ('conflicted' in request) {
      openConflicts(attrs, request);
      return;
    }
    const controller = new AbortController();
    abort = controller;
    currentRow = -1;
    reveal = { row };
    attrs.client
      .diffFiles(
        request.left.location,
        request.right.location,
        { ignoreWhitespace, ignoreCase },
        controller.signal,
      )
      .then((response) => {
        const redraw = () => m.redraw();
        const source = createRowSource(attrs.client, response, redraw, {
          onExpired: compareAgain,
          onFetched: () => {
            comparedAgain = false;
          },
        });
        // An answer nobody waits for still holds an index on the backend.
        if (controller.signal.aborted) {
          source.dispose();
          return;
        }
        result = response;
        blocks = changeBlocks(response);
        rowSource = source;
        if (response.outcome === 'binary') {
          hexSession = createHexDiffSession(attrs.client, request, response, redraw);
        }
        if (canShowImages(request, response)) {
          imageSession = createImageDiffSession(attrs.client, request, redraw);
        }
        redraw();
      })
      .catch((error: unknown) => {
        if (controller.signal.aborted) return;
        failure = errorText(error);
        m.redraw();
      });
  }

  // The files may have changed while editing them, so the comparison is read again.
  function backToCompare(): void {
    releaseEditing();
    if (latest !== undefined) load(latest);
  }

  function close(): void {
    guard.guarded(() => {
      releaseEditing();
      latest?.onClose();
    });
  }

  function requestKey(request: FileDiffRequest | undefined): string {
    if (request === undefined) return '';
    if ('conflicted' in request) return request.conflicted.location.uri;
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
      if (merge !== undefined) merge.go(direction);
      else if (conflicts !== undefined) conflicts.go(direction);
      else if (imageSession !== undefined && !showContent) return false;
      // Differences in bytes are only searched forward.
      else if (hexSession !== undefined && direction > 0) hexSession.next();
      else if (hexSession !== undefined) return false;
      else goToChange(direction);
      return true;
    }
    if (merge !== undefined && event.ctrlKey && event.altKey) {
      if (event.key === 'ArrowRight') merge.copy('right');
      else if (event.key === 'ArrowLeft') merge.copy('left');
      else return false;
      return true;
    }
    // With unsaved edits the dialog does not close by itself, so Escape asks first.
    if (event.key === 'Escape' && editing()?.dirty === true && !isForCodeMirror(event)) {
      close();
      return true;
    }
    return false;
  }

  // Taken in the capture phase, so the panes behind never see these keys.
  function listen(): void {
    if (keyListener !== undefined) return;
    keyListener = (event) => {
      if (!handleKey(event)) return;
      event.preventDefault();
      event.stopPropagation();
      m.redraw();
    };
    window.addEventListener('keydown', keyListener, true);
  }

  function stopListening(): void {
    if (keyListener !== undefined) window.removeEventListener('keydown', keyListener, true);
    keyListener = undefined;
  }

  function option(label: string, checked: boolean, onchange: (value: boolean) => void): m.Vnode {
    return tickBox({ className: 'fm-diff-option', checked, onToggle: onchange, label });
  }

  function navigation(
    disabled: boolean,
    summary: string,
    go: (direction: 1 | -1) => void,
  ): m.Vnode {
    const button = (label: string, shortcut: string, direction: 1 | -1) =>
      m(
        'button.fm-diff-nav',
        {
          type: 'button',
          disabled,
          title: shortcut,
          'aria-keyshortcuts': shortcut,
          onclick: () => go(direction),
        },
        label,
      );
    return m('.fm-diff-toolbar', [
      button(t('fileDiff', 'previousChange'), 'Shift+F7', -1),
      button(t('fileDiff', 'nextChange'), 'F7', 1),
      m('span.fm-diff-summary', { role: 'status' }, summary),
    ]);
  }

  function changeSummary(count: number, position: number): string {
    return position < 0
      ? t('fileDiff', 'changes', count)
      : t('fileDiff', 'changePosition', { current: position + 1, total: count });
  }

  function modeButtons(attrs: FileDiffDialogAttrs, request: FilePairRequest): m.Children {
    const button = (className: string, pressed: boolean, label: string, onclick: () => void) =>
      m(
        `button.${className}`,
        { type: 'button', 'aria-pressed': pressed ? 'true' : 'false', onclick },
        label,
      );
    if (editing() !== undefined) {
      return button('fm-diff-mode', true, t('fileDiff', 'compareView'), () =>
        guard.guarded(backToCompare),
      );
    }
    return [
      // Merging holds both files in an editor, which large files are too big for.
      result?.outcome === 'text' &&
      result.windowId == null &&
      !(request.left.readOnly && request.right.readOnly)
        ? button('fm-diff-mode', false, t('fileDiff', 'merge'), () => {
            merge = createMergeSession(attrs.client, request, () => m.redraw());
          })
        : undefined,
      request.base === undefined
        ? undefined
        : button(
            'fm-diff-threeway',
            false,
            t('fileDiff', 'mergeWithBase', { name: request.base.name }),
            () => openConflicts(attrs, request),
          ),
      imageSession === undefined
        ? undefined
        : button('fm-diff-content', showContent, t('fileDiff', 'showContent'), () => {
            showContent = !showContent;
          }),
    ];
  }

  function comparison(request: FilePairRequest, languages: SideLanguages): m.Children {
    if (failure !== undefined) {
      return m(
        'p.fm-field-error',
        { role: 'alert' },
        t('fileDiff', 'failed', { message: failure }),
      );
    }
    if (result === undefined) return m('p', { role: 'status' }, t('fileDiff', 'loading'));
    if (imageSession !== undefined && !showContent) {
      return m(ImageDiffView, {
        session: imageSession,
        names: { left: request.left.name, right: request.right.name },
      });
    }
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
    if (hexSession !== undefined) return m(HexDiffView, { session: hexSession });
    const source = rowSource;
    const unreadable = source?.failure();
    if (unreadable !== undefined) {
      return m(
        'p.fm-field-error',
        { role: 'alert' },
        t('fileDiff', 'failed', { message: unreadable }),
      );
    }
    const count = result.changeStarts.length;
    return [
      navigation(
        count === 0,
        result.identical
          ? t('fileDiff', 'identical')
          : changeSummary(count, changeBlockAt(result.changeStarts, currentRow)),
        goToChange,
      ),
      m(VirtualRows, {
        rowCount: result.totalRows,
        rowHeight: DIFF_ROW_HEIGHT,
        label: t('fileDiff', 'title'),
        reveal,
        changes: blocks,
        rulerLabel: t('fileDiff', 'overview'),
        onRange: (start, end) => source?.ensure(start, end),
        renderRow: (index) => diffRow(source?.row(index), index, languages),
      }),
    ];
  }

  function content(attrs: FileDiffDialogAttrs, request: FileDiffRequest): m.Children {
    if ('conflicted' in request) {
      return m('.fm-file-diff', [
        m('.fm-diff-name', request.conflicted.name),
        guard.prompt(),
        conflicts === undefined ? undefined : m(ConflictView, { session: conflicts }),
      ]);
    }
    const names = { left: request.left.name, right: request.right.name };
    let body: m.Children;
    if (conflicts !== undefined) body = m(ConflictView, { session: conflicts });
    else if (merge !== undefined) {
      const session = merge;
      session.setOptions({ ignoreWhitespace, ignoreCase });
      const count = session.hunks().length;
      body = [
        navigation(count === 0, changeSummary(count, session.current()), (direction) =>
          session.go(direction),
        ),
        m(MergeView, { session, names }),
      ];
    } else {
      body = comparison(request, {
        left: languageOf(names.left),
        right: languageOf(names.right),
      });
    }
    return m('.fm-file-diff', [
      m('.fm-diff-header', [
        m('span.fm-diff-name', names.left),
        m('span.fm-diff-name', names.right),
      ]),
      m('.fm-diff-options', [
        option(t('fileDiff', 'ignoreWhitespace'), ignoreWhitespace, (value) => {
          ignoreWhitespace = value;
        }),
        option(t('fileDiff', 'ignoreCase'), ignoreCase, (value) => {
          ignoreCase = value;
        }),
        modeButtons(attrs, request),
      ]),
      guard.prompt(),
      body,
    ]);
  }

  return {
    onupdate: ({ attrs }) => {
      latest = attrs;
      const open = attrs.request !== undefined;
      const key = requestKey(attrs.request);
      if (open) listen();
      else stopListening();
      // While editing, the changes are computed from the buffers instead.
      if (open && editing() === undefined && (!wasOpen || key !== loadedKey)) {
        loadedKey = key;
        comparedAgain = false;
        load(attrs);
        // The request was made in a redraw that has already drawn the dialog.
        m.redraw();
      }
      if (!open) {
        releaseEditing();
        releaseComparison();
        loadedKey = '';
        showContent = false;
      }
      wasOpen = open;
    },
    onremove: () => {
      releaseEditing();
      releaseComparison();
      stopListening();
      removeUnsaved();
    },
    view: ({ attrs }) => {
      latest = attrs;
      const request = attrs.request;
      const dirty = editing()?.dirty === true;
      return m(LazyModalPanel, {
        title: t('fileDiff', 'title'),
        className: 'fm-dense-modal fm-file-diff-modal',
        description: request === undefined ? undefined : content(attrs, request),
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
