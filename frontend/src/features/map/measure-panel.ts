import m from 'mithril';
import { t } from '../../i18n';
import { formatArea, formatDistance, type MeasurePoint, measure } from './measure';

export interface MeasureState {
  active: boolean;
  closed: boolean;
  points: MeasurePoint[];
}

export function idleMeasure(): MeasureState {
  return { active: false, closed: false, points: [] };
}

/** A click on the map while measuring; a click after closing starts a new shape. */
export function addMeasurePoint(state: MeasureState, point: MeasurePoint): void {
  if (state.closed) {
    state.closed = false;
    state.points = [];
  }
  state.points = [...state.points, point];
}

/** The measure button and, while measuring, the distances with undo and close. */
export function measurePanel(state: MeasureState, changed: () => void): m.Children {
  const button = (label: string, run: () => void, disabled = false): m.Children =>
    m(
      'button',
      {
        type: 'button',
        disabled,
        onclick: () => {
          run();
          changed();
        },
      },
      label,
    );
  const found = measure(state.points, state.closed);
  return m(
    '.fm-map-measure',
    {
      onkeydown: (event: KeyboardEvent) => {
        if (event.key !== 'Escape' || !state.active) return;
        event.stopPropagation();
        Object.assign(state, idleMeasure());
        changed();
      },
    },
    [
      m(
        'button.fm-map-measure-toggle',
        {
          type: 'button',
          'aria-pressed': String(state.active),
          onclick: () => {
            Object.assign(state, idleMeasure(), { active: !state.active });
            changed();
          },
        },
        t('map', 'measure'),
      ),
      state.active
        ? m('.fm-map-measure-panel', [
            state.points.length === 0
              ? m('p', t('map', 'measureHint'))
              : m('p', { role: 'status' }, [
                  m(
                    'span',
                    `${t('map', state.closed ? 'measurePerimeter' : 'measureDistance')}: ${formatDistance(found.length)}`,
                  ),
                  found.area === undefined
                    ? undefined
                    : m('span', `${t('map', 'measureArea')}: ${formatArea(found.area)}`),
                ]),
            button(
              t('map', 'measureClose'),
              () => {
                state.closed = true;
              },
              state.closed || state.points.length < 3,
            ),
            button(
              t('map', 'measureUndo'),
              () => {
                // Undoing a closed shape first opens it again.
                if (state.closed) state.closed = false;
                else state.points = state.points.slice(0, -1);
              },
              state.points.length === 0,
            ),
          ])
        : undefined,
    ],
  );
}
