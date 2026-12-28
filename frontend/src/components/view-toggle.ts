/** Switches a map between the picture and its list (task 0530). */
import m from 'mithril';

import { t } from '../i18n';
import './sortable-table.css';

export type MapOrList = 'map' | 'list';

export function viewToggle(current: MapOrList, onChange: (next: MapOrList) => void): m.Children {
  return m(
    '.fm-view-toggle',
    { role: 'group', 'aria-label': t('a11y', 'viewAs') },
    (['map', 'list'] as const).map((view) =>
      m(
        'button.btn-flat',
        {
          type: 'button',
          'data-view': view,
          'aria-pressed': String(current === view),
          onclick: () => onChange(view),
        },
        t('a11y', view === 'map' ? 'mapView' : 'listView'),
      ),
    ),
  );
}
