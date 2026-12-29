import m, { type FactoryComponent } from 'mithril';
import { t } from '../../i18n';
import type { PdfEdit } from '../../models';
import { toast } from '../../utilities/toast';
import type { PDFDocumentProxy } from '../preview/pdf-preview';
import {
  arrangementOf,
  clickPage,
  deleteSelection,
  dropIndex,
  initialEdits,
  isChanged,
  moveCursor,
  moveSelection,
  moveSelectionTo,
  type PageEdits,
  rotateSelection,
  selectAll,
  toggleAtCursor,
  visibleRange,
} from './page-edits';
import { PageThumbnail } from './page-thumbnail';
import { SavePagesDialog } from './save-pages-dialog';
import './page-strip.css';

export const ROW_HEIGHT = 128;
const SPARE_ROWS = 3;
/** Used until the list has been laid out. */
const ASSUMED_HEIGHT = 640;
const DRAG_THRESHOLD = 4;
const EDGE = 32;
const EDGE_STEP = 24;

export interface PageStripAttrs {
  readonly document: PDFDocumentProxy;
  /** Name of the file being edited. */
  readonly name: string;
  readonly currentPage: number;
  /** The password the file was opened with. */
  readonly password?: string;
  readonly onSelectPage: (page: number) => void;
  readonly onSave: (edit: PdfEdit) => Promise<void>;
}

/** Edits outlive the strip, so closing it or switching panes does not throw them away. */
const editsByDocument = new WeakMap<PDFDocumentProxy, PageEdits>();

const pageId = (page: number): string => `fm-pdf-page-${page}`;

/** The page strip of the PDF viewer (task 0537): select pages, reorder them by dragging or with
 * Alt+arrows, turn and delete them, and save the result as a new file. Only rows in view are
 * drawn. */
export const PageStrip: FactoryComponent<PageStripAttrs> = (initial) => {
  let list: HTMLElement | undefined;
  let scrollTop = 0;
  let height = ASSUMED_HEIGHT;
  let saving = false;
  let encrypted = initial.attrs.password !== undefined;
  let dropAt: number | undefined;
  let stopDrag: (() => void) | undefined;
  let observer: ResizeObserver | undefined;
  let current: PageStripAttrs = initial.attrs;

  const edits = (): PageEdits => {
    let found = editsByDocument.get(current.document);
    if (found === undefined) {
      found = initialEdits(current.document.numPages);
      editsByDocument.set(current.document, found);
    }
    return found;
  };

  const change = (next: PageEdits): void => {
    editsByDocument.set(current.document, next);
    reveal(next.cursor);
  };

  /** Scrolls so that the row at `index` is drawn and visible. */
  function reveal(index: number): void {
    const top = index * ROW_HEIGHT;
    if (top < scrollTop) scrollTop = top;
    else if (top + ROW_HEIGHT > scrollTop + height) scrollTop = top + ROW_HEIGHT - height;
    else return;
    if (list !== undefined) list.scrollTop = scrollTop;
  }

  function showCursorPage(): void {
    const entry = edits().pages[edits().cursor];
    if (entry !== undefined) current.onSelectPage(entry.page);
  }

  function keyCommand(event: KeyboardEvent): (() => PageEdits | undefined) | undefined {
    const now = edits();
    const command = event.ctrlKey || event.metaKey;
    switch (event.key) {
      case 'ArrowUp':
      case 'ArrowDown': {
        const delta = event.key === 'ArrowUp' ? -1 : 1;
        return event.altKey
          ? () => moveSelection(now, delta)
          : () => moveCursor(now, delta, event.shiftKey);
      }
      case 'Home':
        return () => moveCursor(now, -now.pages.length, event.shiftKey);
      case 'End':
        return () => moveCursor(now, now.pages.length, event.shiftKey);
      case ' ':
        return () => toggleAtCursor(now);
      case 'Enter':
        return () => {
          showCursorPage();
          return undefined;
        };
      case 'Delete':
      case 'Backspace':
      case 'F8':
        return () => deleteSelection(now);
      case 'a':
      case 'A':
        return command ? () => selectAll(now) : undefined;
      case 'r':
      case 'R':
        return command ? undefined : () => rotateSelection(now, event.shiftKey ? 270 : 90);
      default:
        return undefined;
    }
  }

  function onListKeydown(event: KeyboardEvent): void {
    const command = keyCommand(event);
    if (command === undefined) return;
    event.preventDefault();
    event.stopPropagation();
    const next = command();
    if (next !== undefined) change(next);
  }

  /** The viewer's delete keys act on the file itself; none may leave the strip. */
  function guardDeleteKeys(event: KeyboardEvent): void {
    if (event.key !== 'Delete' && event.key !== 'Backspace' && event.key !== 'F8') return;
    if (event.target instanceof HTMLInputElement) return;
    event.preventDefault();
    event.stopPropagation();
  }

  function onPointerDown(event: PointerEvent, index: number): void {
    if (event.button !== 0) return;
    event.preventDefault();
    list?.focus();
    const entry = edits().pages[index];
    if (entry === undefined) return;
    const toggle = event.ctrlKey || event.metaKey;
    const range = event.shiftKey;
    // Pressing on a selected page keeps the selection, so that all of it can be dragged.
    const keeps = !toggle && !range && edits().selected.has(entry.page);
    if (!keeps) change(clickPage(edits(), index, { toggle, range }));
    const startY = event.clientY;
    let dragging = false;
    const move = (moved: PointerEvent): void => {
      if (!dragging && Math.abs(moved.clientY - startY) < DRAG_THRESHOLD) return;
      dragging = true;
      if (list === undefined) return;
      const box = list.getBoundingClientRect();
      if (moved.clientY < box.top + EDGE) list.scrollTop -= EDGE_STEP;
      else if (box.height > 0 && moved.clientY > box.bottom - EDGE) list.scrollTop += EDGE_STEP;
      scrollTop = list.scrollTop;
      dropAt = dropIndex(moved.clientY - box.top, scrollTop, ROW_HEIGHT, edits().pages.length);
      m.redraw();
    };
    const finish = (commit: boolean): void => {
      stopDrag?.();
      if (commit && dragging && dropAt !== undefined) change(moveSelectionTo(edits(), dropAt));
      else if (commit && !dragging && !toggle && !range) {
        if (keeps) change(clickPage(edits(), index));
        current.onSelectPage(entry.page);
      }
      dropAt = undefined;
      m.redraw();
    };
    const up = (): void => finish(true);
    const cancel = (): void => finish(false);
    stopDrag?.();
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', cancel);
    stopDrag = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', cancel);
      stopDrag = undefined;
    };
  }

  async function save(edit: PdfEdit): Promise<void> {
    saving = false;
    const name = edit.name ?? '';
    try {
      await current.onSave(edit);
      toast({ text: t('pdfPages', 'started', { name }) });
    } catch (error: unknown) {
      const message = error instanceof Error ? error.message : String(error);
      toast({ text: t('pdfPages', 'failed', { message }) });
    }
    m.redraw();
  }

  function tool(label: string, symbol: string, run: () => void, disabled = false): m.Vnode {
    return m(
      'button.fm-pdf-strip-tool',
      {
        type: 'button',
        title: label,
        'aria-label': label,
        disabled,
        onclick: () => {
          run();
          // A button that becomes disabled would drop the focus on the page behind the viewer.
          list?.focus();
        },
      },
      symbol,
    );
  }

  function rows(): m.Children {
    const state = edits();
    const { first, last } = visibleRange(
      scrollTop,
      height,
      ROW_HEIGHT,
      state.pages.length,
      SPARE_ROWS,
    );
    // The row under the cursor stays drawn, so that it can be named as the active one.
    const indices = Array.from({ length: last - first }, (_, offset) => first + offset);
    if (state.cursor < first || state.cursor >= last) indices.push(state.cursor);
    return indices.map((index) => {
      const entry = state.pages[index];
      if (entry === undefined) return null;
      const { page, rotate } = entry;
      return m(
        '.fm-pdf-strip-page',
        {
          key: page,
          id: pageId(page),
          role: 'option',
          'aria-selected': state.selected.has(page) ? 'true' : 'false',
          'aria-posinset': index + 1,
          'aria-setsize': state.pages.length,
          'aria-label':
            rotate === 0
              ? t('pdfPages', 'page', { page })
              : t('pdfPages', 'pageTurned', { page, degrees: rotate }),
          'data-cursor': index === state.cursor ? 'true' : undefined,
          'data-shown': page === current.currentPage ? 'true' : undefined,
          style: { top: `${index * ROW_HEIGHT}px`, height: `${ROW_HEIGHT}px` },
          onpointerdown: (event: PointerEvent) => onPointerDown(event, index),
        },
        [
          m(PageThumbnail, { document: current.document, page, rotate }),
          m('span.fm-pdf-strip-number', t('pdfPages', 'page', { page })),
        ],
      );
    });
  }

  return {
    oninit: () => {
      current.document
        .getMetadata()
        .then(({ info }) => {
          const filter = (info as { EncryptFilterName?: unknown }).EncryptFilterName;
          if (typeof filter === 'string') encrypted = true;
        })
        .catch(() => undefined);
    },
    onremove: () => {
      stopDrag?.();
      observer?.disconnect();
    },
    view: ({ attrs }) => {
      current = attrs;
      const state = edits();
      const count = attrs.document.numPages;
      const active = state.pages[state.cursor];
      // The pane takes the focus on any click that reaches it, so none may leave the strip.
      const guards = {
        onkeydown: guardDeleteKeys,
        onclick: (event: Event) => event.stopPropagation(),
      };
      return m('.fm-pdf-strip', guards, [
        m('.fm-pdf-strip-tools', { role: 'toolbar', 'aria-label': t('pdfPages', 'title') }, [
          tool(t('pdfPages', 'moveUp'), '↑', () => change(moveSelection(edits(), -1))),
          tool(t('pdfPages', 'moveDown'), '↓', () => change(moveSelection(edits(), 1))),
          tool(t('pdfPages', 'rotateLeft'), '↺', () => change(rotateSelection(edits(), 270))),
          tool(t('pdfPages', 'rotateRight'), '↻', () => change(rotateSelection(edits(), 90))),
          tool(t('pdfPages', 'delete'), '✕', () => change(deleteSelection(edits()))),
          tool(
            t('pdfPages', 'reset'),
            '⟲',
            () => change(initialEdits(count)),
            !isChanged(state, count),
          ),
          m(
            'button.fm-pdf-strip-save',
            {
              type: 'button',
              'aria-label': t('pdfPages', 'saveAs'),
              disabled: !isChanged(state, count),
              onclick: () => {
                saving = true;
              },
            },
            t('pdfPages', 'saveAs'),
          ),
        ]),
        m(
          '.fm-pdf-strip-list',
          {
            role: 'listbox',
            tabindex: 0,
            // Focus here makes this pane the active one.
            'data-viewer-focus-target': true,
            title: t('pdfPages', 'keys'),
            'aria-label': t('pdfPages', 'list'),
            'aria-multiselectable': 'true',
            'aria-activedescendant': active === undefined ? undefined : pageId(active.page),
            onkeydown: onListKeydown,
            onscroll: (event: Event) => {
              scrollTop = (event.currentTarget as HTMLElement).scrollTop;
            },
            oncreate: ({ dom }: m.VnodeDOM) => {
              list = dom as HTMLElement;
              list.scrollTop = scrollTop;
              if (typeof ResizeObserver !== 'function') return;
              observer = new ResizeObserver(() => {
                const measured = list?.clientHeight ?? 0;
                if (measured === 0 || measured === height) return;
                height = measured;
                m.redraw();
              });
              observer.observe(list);
            },
          },
          m(
            '.fm-pdf-strip-rows',
            { role: 'presentation', style: { height: `${state.pages.length * ROW_HEIGHT}px` } },
            [rows()],
          ),
          dropAt === undefined
            ? null
            : m('.fm-pdf-strip-drop', {
                'aria-hidden': 'true',
                style: { top: `${dropAt * ROW_HEIGHT}px` },
              }),
        ),
        saving
          ? m(SavePagesDialog, {
              source: attrs.name,
              arrangement: arrangementOf(state),
              encrypted,
              ...(attrs.password === undefined ? {} : { password: attrs.password }),
              onSave: (edit: PdfEdit) => void save(edit),
              onCancel: () => {
                saving = false;
                m.redraw();
              },
            })
          : null,
      ]);
    },
  };
};
