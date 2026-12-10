import m from 'mithril';
import { t } from '../../i18n';
import type { Location } from '../../models';
import { lastPathSegment } from '../navigation/navigation';

const VISIBLE_NAMES = 4;

/** Names the top-level items a confirmation acts on, so users confirm files rather than a count.
 *  Renders a `dt`/`dd` pair for use inside a `dl.fm-operation-confirmation-facts` grid. */
export function affectedItems(
  locations: readonly Location[],
  companions: readonly Location[] = [],
): m.Children {
  if (locations.length === 0) return undefined;
  const names = locations.map((location) => lastPathSegment(location) ?? location.uri);
  const visible = names.slice(0, VISIBLE_NAMES);
  const hidden = names.length - visible.length;
  return [
    m('dt.fm-operation-confirmation-label', t('operation', 'affectedItems')),
    m(
      'dd.fm-affected-items',
      m('ul.fm-affected-items-list', { title: names.join('\n') }, [
        ...visible.map((name) => m('li', name)),
        hidden > 0
          ? m('li.fm-affected-items-more', t('operation', 'affectedMore', { n: hidden }))
          : undefined,
      ]),
    ),
    companions.length === 0
      ? undefined
      : [
          m('dt.fm-operation-confirmation-label', t('operation', 'sidecarsLabel')),
          m(
            'dd.fm-affected-items',
            m(
              'ul.fm-affected-items-list',
              {
                title: companions
                  .map((location) => lastPathSegment(location) ?? location.uri)
                  .join('\n'),
              },
              [
                ...companions
                  .slice(0, VISIBLE_NAMES)
                  .map((location) => m('li', lastPathSegment(location) ?? location.uri)),
                companions.length > VISIBLE_NAMES
                  ? m(
                      'li.fm-affected-items-more',
                      t('operation', 'affectedMore', { n: companions.length - VISIBLE_NAMES }),
                    )
                  : undefined,
              ],
            ),
          ),
        ],
  ];
}

/** "3 photos and 2 sidecars" (or "3 items and 2 sidecars" when not every source is a photo). */
export function itemsWithSidecars(
  sources: number,
  companions: { readonly primaryCount: number; readonly companions: readonly unknown[] },
): string {
  const items =
    companions.primaryCount === sources
      ? t('operation', 'photosCount', sources)
      : t('operation', 'itemsProgress', sources);
  if (companions.companions.length === 0) return items;
  return t('operation', 'itemsAndSidecars', {
    items,
    sidecars: t('operation', 'sidecarsCount', companions.companions.length),
  });
}
