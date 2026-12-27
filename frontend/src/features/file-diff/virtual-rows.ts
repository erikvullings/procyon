/**
 * A virtualised list of fixed-height rows with an optional change overview ruler, shared by the
 * text, windowed and hex comparisons.
 */
import m, { type FactoryComponent } from 'mithril';
import { calculateVisibleWindow } from '../directory-table/windowing';
import { type ChangeBlock, rulerMarks, scrollGeometry } from './virtual-scroll';

/** A request to bring a row into the middle of the view; a new object scrolls again. */
export interface RevealRow {
  readonly row: number;
}

export interface VirtualRowsAttrs {
  readonly rowCount: number;
  readonly rowHeight: number;
  readonly label: string;
  readonly renderRow: (index: number) => m.Children;
  /** The rows about to be shown, so their data can be fetched. */
  readonly onRange?: (start: number, end: number) => void;
  readonly reveal?: RevealRow | undefined;
  /** Changed runs shown in the ruler; omitted for no ruler. */
  readonly changes?: readonly ChangeBlock[];
  readonly rulerLabel?: string;
}

const OVERSCAN = 12;
const DEFAULT_VIEWPORT_HEIGHT = 480;

export const VirtualRows: FactoryComponent<VirtualRowsAttrs> = () => {
  let logicalTop = 0;
  let viewportHeight = DEFAULT_VIEWPORT_HEIGHT;
  let scroller: HTMLElement | undefined;
  let revealed: RevealRow | undefined;
  let latest: VirtualRowsAttrs | undefined;

  const geometry = () =>
    scrollGeometry((latest?.rowCount ?? 0) * (latest?.rowHeight ?? 0), viewportHeight);

  function scrollToLogical(top: number): void {
    const current = geometry();
    logicalTop = Math.min(current.maxLogical, Math.max(0, top));
    if (scroller !== undefined) scroller.scrollTop = current.toPhysical(logicalTop);
  }

  function reveal(row: number): void {
    const rowHeight = latest?.rowHeight ?? 0;
    scrollToLogical(row * rowHeight - (viewportHeight - rowHeight) / 2);
  }

  function applyReveal(attrs: VirtualRowsAttrs): void {
    latest = attrs;
    if (attrs.reveal === revealed) return;
    revealed = attrs.reveal;
    if (revealed !== undefined) reveal(revealed.row);
  }

  // A scaled list scrolls by logical pixels for the wheel and keys: the scrollbar's own steps
  // would jump dozens of rows.
  function scrollBy(event: Event, delta: number): void {
    if (!geometry().scaled) return;
    event.preventDefault();
    scrollToLogical(logicalTop + delta);
  }

  return {
    oninit: ({ attrs }) => applyReveal(attrs),
    onbeforeupdate: ({ attrs }) => {
      applyReveal(attrs);
      return true;
    },
    view: ({ attrs }) => {
      latest = attrs;
      const current = geometry();
      logicalTop = Math.min(logicalTop, current.maxLogical);
      const visible = calculateVisibleWindow({
        entryCount: attrs.rowCount,
        rowHeight: attrs.rowHeight,
        scrollTop: logicalTop,
        viewportHeight,
        overscan: OVERSCAN,
      });
      attrs.onRange?.(visible.start, visible.end);
      const offset = current.toPhysical(logicalTop) - (logicalTop - visible.offsetTop);
      const rows: m.Children[] = [];
      for (let index = visible.start; index < visible.end; index++) {
        rows.push(attrs.renderRow(index));
      }
      return m('.fm-diff-body', [
        m(
          '.fm-diff-scroll[role=table]',
          {
            tabindex: 0,
            'aria-label': attrs.label,
            onscroll: (event: Event) => {
              const element = event.currentTarget as HTMLElement;
              viewportHeight = element.clientHeight || viewportHeight;
              const now = geometry();
              // An echo of our own scrolling must not round the logical position.
              if (Math.abs(element.scrollTop - now.toPhysical(logicalTop)) > 1) {
                logicalTop = now.toLogical(element.scrollTop);
              }
            },
            onwheel: (event: WheelEvent) => scrollBy(event, event.deltaY),
            onkeydown: (event: KeyboardEvent) => {
              const page = viewportHeight - attrs.rowHeight;
              if (event.key === 'ArrowDown') scrollBy(event, attrs.rowHeight);
              else if (event.key === 'ArrowUp') scrollBy(event, -attrs.rowHeight);
              else if (event.key === 'PageDown') scrollBy(event, page);
              else if (event.key === 'PageUp') scrollBy(event, -page);
            },
            oncreate: ({ dom }) => {
              scroller = dom as HTMLElement;
              viewportHeight = scroller.clientHeight || viewportHeight;
              if (revealed !== undefined) reveal(revealed.row);
            },
            onremove: () => {
              scroller = undefined;
            },
          },
          m(
            '.fm-diff-spacer',
            { style: { height: `${current.spacerHeight}px` } },
            m('.fm-diff-window', { style: { transform: `translateY(${offset}px)` } }, rows),
          ),
        ),
        attrs.changes === undefined
          ? undefined
          : m(
              '.fm-diff-ruler',
              { 'aria-label': attrs.rulerLabel, role: 'group' },
              rulerMarks(attrs.changes, attrs.rowCount).map((mark) =>
                m('button.fm-diff-ruler-mark', {
                  type: 'button',
                  tabindex: -1,
                  'aria-label': String(mark.row + 1),
                  style: { top: `${mark.top * 100}%`, height: `${mark.height * 100}%` },
                  onclick: () => reveal(mark.row),
                }),
              ),
            ),
      ]);
    },
  };
};
