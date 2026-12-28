import m, { type FactoryComponent } from 'mithril';
import { t } from '../../i18n';
import type { GeocodePlace, GeocodeResponse } from '../../models';

export interface MapSearchAttrs {
  readonly search: (query: string, signal: AbortSignal) => Promise<GeocodeResponse>;
  readonly onPick: (place: GeocodePlace) => void;
}

/** Wait for typing to pause. */
export const SEARCH_DEBOUNCE_MS = 400;
/** Public geocoders allow at most one request a second. */
export const SEARCH_INTERVAL_MS = 1000;
const MIN_QUERY = 2;
const MAX_QUERY = 200;

/** Shared by every map, so several open maps do not add up to a higher rate. */
let lastSent = Number.NEGATIVE_INFINITY;

/**
 * Place search over the map (task 0532). A request goes out only in response to typing, after a
 * pause and never more than once a second; names are rendered as text.
 */
export const MapSearch: FactoryComponent<MapSearchAttrs> = () => {
  let query = '';
  let response: GeocodeResponse | undefined;
  let failed = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let request: AbortController | undefined;

  function cancel(): void {
    clearTimeout(timer);
    request?.abort();
    request = undefined;
  }

  function reset(): void {
    cancel();
    response = undefined;
    failed = false;
  }

  async function send(attrs: MapSearchAttrs, text: string): Promise<void> {
    lastSent = Date.now();
    const controller = new AbortController();
    request = controller;
    try {
      const found = await attrs.search(text, controller.signal);
      if (controller.signal.aborted) return;
      response = found;
    } catch {
      if (controller.signal.aborted) return;
      failed = true;
    }
    m.redraw();
  }

  function schedule(attrs: MapSearchAttrs): void {
    reset();
    const text = query.trim();
    if (text.length < MIN_QUERY) return;
    const wait = Math.max(SEARCH_DEBOUNCE_MS, lastSent + SEARCH_INTERVAL_MS - Date.now());
    timer = setTimeout(() => void send(attrs, text), wait);
  }

  function pick(attrs: MapSearchAttrs, place: GeocodePlace): void {
    reset();
    query = place.name;
    attrs.onPick(place);
  }

  return {
    onremove: cancel,
    view: ({ attrs }) =>
      m(
        '.fm-map-search',
        {
          // Keys typed here must not reach the file manager's shortcuts.
          onkeydown: (event: KeyboardEvent) => {
            event.stopPropagation();
            if (event.key === 'Escape') {
              query = '';
              reset();
            } else if (event.key === 'Enter') {
              const first = response?.places[0];
              if (first !== undefined) pick(attrs, first);
            }
          },
        },
        [
          m('input.fm-map-search-input', {
            type: 'search',
            maxlength: MAX_QUERY,
            placeholder: t('map', 'searchPlaces'),
            'aria-label': t('map', 'searchPlaces'),
            autocomplete: 'off',
            value: query,
            oninput: (event: Event) => {
              query = (event.target as HTMLInputElement).value;
              schedule(attrs);
            },
          }),
          failed
            ? m('.fm-map-search-status', { role: 'alert' }, t('map', 'searchFailed'))
            : undefined,
          response === undefined
            ? undefined
            : m('.fm-map-search-results', [
                response.places.length === 0
                  ? m('.fm-map-search-status', { role: 'status' }, t('map', 'searchNothing'))
                  : m(
                      'ul',
                      response.places.map((place) =>
                        m(
                          'li',
                          m('button', { type: 'button', onclick: () => pick(attrs, place) }, [
                            m('span.fm-map-search-name', place.name),
                            m('span.fm-map-search-detail', place.detail),
                          ]),
                        ),
                      ),
                    ),
                m('.fm-map-search-credit', response.attribution),
              ]),
        ],
      ),
  };
};
