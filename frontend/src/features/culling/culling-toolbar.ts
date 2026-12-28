import m from 'mithril';
import { t } from '../../i18n';
import type { EntrySummary, PhotoColorLabel } from '../../models';
import { COLOR_LABELS, type CullingFilter } from './culling-model';
import { MAX_COMPARE, MIN_COMPARE, type PaneCulling } from './pane-culling';
import './culling.css';

function choice(
  label: string,
  value: string,
  options: readonly (readonly [string, string])[],
  onPick: (value: string) => void,
): m.Children {
  return m(
    'select.fm-culling-filter.browser-default',
    {
      'aria-label': label,
      value,
      onchange: (event: Event) => onPick((event.currentTarget as HTMLSelectElement).value),
      // The pane's keys (digits, letters) stay out of the list box.
      onkeydown: (event: KeyboardEvent) => event.stopPropagation(),
    },
    options.map(([option, text]) =>
      m('option', { value: option, selected: option === value }, text),
    ),
  );
}

/** The culling part of the Photos view toolbar: quick filters, advance, compare and rejects. */
export function cullingToolbar(
  culling: PaneCulling,
  selected: readonly EntrySummary[],
): m.Children {
  const { filter } = culling;
  const set = (patch: Partial<CullingFilter>) => culling.setFilter({ ...filter, ...patch });
  return m('.fm-culling-bar', { role: 'group', 'aria-label': t('culling', 'toolbar') }, [
    choice(
      t('culling', 'stars'),
      String(filter.minRating),
      [
        ['0', t('culling', 'anyRating')],
        ...[1, 2, 3, 4, 5].map((stars) => [String(stars), `≥ ${'★'.repeat(stars)}`] as const),
      ],
      (value) => set({ minRating: Number(value) }),
    ),
    choice(
      t('culling', 'flags'),
      filter.flag,
      [
        ['all', t('culling', 'allPhotos')],
        ['picks', t('culling', 'picks')],
        ['rejects', t('culling', 'rejects')],
      ],
      (value) => set({ flag: value as CullingFilter['flag'] }),
    ),
    choice(
      t('culling', 'labels'),
      filter.label,
      [
        ['none', t('culling', 'anyLabel')],
        ...COLOR_LABELS.map((label) => [label, t('culling', label)] as const),
      ],
      (value) => set({ label: value as PhotoColorLabel }),
    ),
    m('label.fm-culling-advance', [
      m('input.browser-default', {
        type: 'checkbox',
        checked: culling.advance,
        onchange: (event: Event) =>
          culling.setAdvance((event.currentTarget as HTMLInputElement).checked),
      }),
      m('span', t('culling', 'advance')),
    ]),
    m(
      'button.fm-culling-compare',
      {
        type: 'button',
        disabled: selected.length < MIN_COMPARE || selected.length > MAX_COMPARE,
        onclick: () => culling.compare(selected),
      },
      t('culling', 'compare'),
    ),
    m(
      'button.fm-culling-trash',
      { type: 'button', onclick: () => culling.trashRejects() },
      t('culling', 'trashRejects'),
    ),
  ]);
}
