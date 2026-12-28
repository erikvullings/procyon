import m, { type FactoryComponent } from 'mithril';
import { errorText, t } from '../../i18n';
import type { EntrySummary, PhotoCulling } from '../../models';
import { captureFocus } from '../../utilities/focus-return';
import { cullingBadges } from './culling-badges';
import './culling.css';

export interface CompareViewAttrs {
  /** Two to four photos. */
  readonly entries: readonly EntrySummary[];
  readonly loadImage: (entry: EntrySummary, signal: AbortSignal) => Promise<string>;
  readonly cullingFor: (entry: EntrySummary) => PhotoCulling | undefined;
  readonly partnersOf: (entry: EntrySummary) => readonly EntrySummary[];
  /** Picks `chosen` and rejects `rest`. */
  readonly onPromote: (chosen: EntrySummary, rest: readonly EntrySummary[]) => void;
  readonly onClose: () => void;
}

const MAX_ZOOM = 16;
const ZOOM_STEP = 1.25;
const PAN_STEP = 0.05;

/** Side-by-side comparison with one zoom and pan shared by every picture. */
export const CompareView: FactoryComponent<CompareViewAttrs> = () => {
  const images = new Map<string, { data?: string; error?: string }>();
  const abort = new AbortController();
  let zoom = 1;
  /** Pan as a fraction of a picture's box, so differently sized boxes move together. */
  let x = 0;
  let y = 0;
  let drag: { x: number; y: number } | undefined;
  let pending: number | undefined;

  function move(nextZoom: number, nextX: number, nextY: number): void {
    zoom = Math.min(MAX_ZOOM, Math.max(1, nextZoom));
    const limit = (zoom - 1) / 2;
    x = Math.min(limit, Math.max(-limit, nextX));
    y = Math.min(limit, Math.max(-limit, nextY));
  }

  function load(attrs: CompareViewAttrs, entry: EntrySummary): void {
    const uri = entry.location.uri;
    if (images.has(uri)) return;
    const state: { data?: string; error?: string } = {};
    images.set(uri, state);
    attrs.loadImage(entry, abort.signal).then(
      (data) => {
        state.data = data;
        m.redraw();
      },
      (error: unknown) => {
        state.error = errorText(error);
        m.redraw();
      },
    );
  }

  function promote(attrs: CompareViewAttrs): void {
    const chosen = pending === undefined ? undefined : attrs.entries[pending];
    pending = undefined;
    if (chosen === undefined) return;
    attrs.onPromote(
      chosen,
      attrs.entries.filter((entry) => entry !== chosen),
    );
  }

  function onkeydown(event: KeyboardEvent, attrs: CompareViewAttrs): void {
    // Nothing behind the overlay reacts to these keys.
    event.stopPropagation();
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const { key } = event;
    if (key === 'Escape') {
      if (pending === undefined) attrs.onClose();
      else pending = undefined;
    } else if (key === 'Enter' && pending !== undefined) promote(attrs);
    else if (/^[1-4]$/.test(key) && Number(key) <= attrs.entries.length) pending = Number(key) - 1;
    else if (key === '+' || key === '=') move(zoom * ZOOM_STEP, x * ZOOM_STEP, y * ZOOM_STEP);
    else if (key === '-') move(zoom / ZOOM_STEP, x / ZOOM_STEP, y / ZOOM_STEP);
    else if (key === '0') move(1, 0, 0);
    else if (key === 'ArrowLeft') move(zoom, x + PAN_STEP, y);
    else if (key === 'ArrowRight') move(zoom, x - PAN_STEP, y);
    else if (key === 'ArrowUp') move(zoom, x, y + PAN_STEP);
    else if (key === 'ArrowDown') move(zoom, x, y - PAN_STEP);
    else return;
    event.preventDefault();
  }

  const restoreFocus = captureFocus();

  return {
    onremove: () => {
      abort.abort();
      restoreFocus();
    },
    view: ({ attrs }) => {
      for (const entry of attrs.entries) load(attrs, entry);
      const chosen = pending === undefined ? undefined : attrs.entries[pending];
      return m(
        '.fm-compare',
        {
          role: 'dialog',
          'aria-modal': 'true',
          'aria-label': t('culling', 'compareTitle'),
          tabindex: -1,
          oncreate: ({ dom }: m.VnodeDOM) => (dom as HTMLElement).focus(),
          // The confirmation takes the focused button with it; the keys must stay here.
          onupdate: ({ dom }: m.VnodeDOM) => {
            if (!dom.contains(document.activeElement)) (dom as HTMLElement).focus();
          },
          onkeydown: (event: KeyboardEvent) => onkeydown(event, attrs),
        },
        [
          m('.fm-compare-header', [
            m('span', t('culling', 'zoomHint')),
            m(
              'button.fm-compare-close',
              { type: 'button', onclick: attrs.onClose },
              t('culling', 'close'),
            ),
          ]),
          m(
            '.fm-compare-pictures',
            attrs.entries.map((entry, index) => {
              const image = images.get(entry.location.uri);
              return m('figure.fm-compare-item', { key: entry.location.uri }, [
                m(
                  '.fm-compare-frame',
                  {
                    onwheel: (event: WheelEvent) => {
                      event.preventDefault();
                      const factor = event.deltaY < 0 ? ZOOM_STEP : 1 / ZOOM_STEP;
                      move(zoom * factor, x * factor, y * factor);
                    },
                    onpointerdown: (event: PointerEvent) => {
                      drag = { x: event.clientX, y: event.clientY };
                      (event.currentTarget as HTMLElement).setPointerCapture?.(event.pointerId);
                    },
                    onpointermove: (event: PointerEvent) => {
                      if (drag === undefined) return;
                      const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
                      move(
                        zoom,
                        x + (event.clientX - drag.x) / (box.width || 1),
                        y + (event.clientY - drag.y) / (box.height || 1),
                      );
                      drag = { x: event.clientX, y: event.clientY };
                    },
                    onpointerup: () => {
                      drag = undefined;
                    },
                    onpointercancel: () => {
                      drag = undefined;
                    },
                  },
                  image?.data !== undefined
                    ? m('img', {
                        src: image.data,
                        alt: entry.name,
                        draggable: false,
                        style: {
                          transform: `translate(${x * 100}%, ${y * 100}%) scale(${zoom})`,
                        },
                      })
                    : m('.fm-compare-status', { role: 'status' }, image?.error ?? '…'),
                ),
                m('figcaption', [
                  m(
                    'button',
                    {
                      type: 'button',
                      onclick: () => {
                        pending = index;
                      },
                    },
                    t('culling', 'promote', { number: index + 1 }),
                  ),
                  m('span.fm-compare-name', entry.name),
                  cullingBadges(attrs.cullingFor(entry), attrs.partnersOf(entry)),
                ]),
              ]);
            }),
          ),
          chosen === undefined
            ? undefined
            : m('.fm-compare-confirm', { role: 'alertdialog' }, [
                m('span', t('culling', 'promoteConfirm', { name: chosen.name })),
                m(
                  'button.fm-compare-confirm-ok',
                  { type: 'button', onclick: () => promote(attrs) },
                  t('culling', 'promote', { number: (pending ?? 0) + 1 }),
                ),
                m(
                  'button',
                  {
                    type: 'button',
                    onclick: () => {
                      pending = undefined;
                    },
                  },
                  t('button', 'cancel'),
                ),
              ]),
        ],
      );
    },
  };
};
