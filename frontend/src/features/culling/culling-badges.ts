import m from 'mithril';
import { t } from '../../i18n';
import type { EntrySummary, PhotoCulling } from '../../models';
import './culling.css';

/** Stars, flag, label and the RAW+JPEG mark drawn over a tile. */
export function cullingBadges(
  culling: PhotoCulling | undefined,
  partners: readonly EntrySummary[],
): m.Children {
  const marks: m.Children[] = [];
  if (partners.length > 0) marks.push(m('span.fm-culling-pair', 'RAW+JPEG'));
  if (culling !== undefined) {
    if (culling.flag !== 'none') {
      const name = t('culling', culling.flag === 'pick' ? 'picked' : 'rejected');
      marks.push(
        m(
          `span.fm-culling-flag.fm-culling-${culling.flag}`,
          { title: name, 'aria-label': name, role: 'img' },
          culling.flag === 'pick' ? '✓' : '✕',
        ),
      );
    }
    if (culling.rating > 0) {
      const name = t('culling', 'ratingValue', { number: culling.rating });
      marks.push(
        m(
          'span.fm-culling-rating',
          { title: name, 'aria-label': name, role: 'img' },
          '★'.repeat(culling.rating),
        ),
      );
    }
    if (culling.label !== 'none') {
      const name = t('culling', culling.label);
      marks.push(
        m(`span.fm-culling-label.fm-culling-label-${culling.label}`, {
          title: name,
          'aria-label': name,
          role: 'img',
        }),
      );
    }
  }
  return marks.length === 0 ? undefined : m('span.fm-culling-badges', marks);
}
