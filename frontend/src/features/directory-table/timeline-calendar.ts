import m from 'mithril';

import { t } from '../../i18n';

/** `YYYY-MM` of the month a timeline bucket key (`2026-08-04`, `2026-W32-03`, `2026-08`, `2026`)
 * starts in, or `undefined` for the "unknown date" bucket. */
export function monthOfBucketKey(key: string): string | undefined {
  const week = /^(\d{4})-W(\d{2})-\d{2}$/.exec(key);
  if (week !== null) return `${week[1]}-${week[2]}`;
  if (/^\d{4}-\d{2}(-\d{2})?$/.test(key)) return key.slice(0, 7);
  if (/^\d{4}$/.test(key)) return `${key}-01`;
  return undefined;
}

/** The month `offset` months from `month` (`YYYY-MM`). */
export function shiftMonth(month: string, offset: number): string {
  const [year = 1970, number = 1] = month.split('-').map(Number);
  const shifted = new Date(Date.UTC(year, number - 1 + offset, 1));
  return `${shifted.getUTCFullYear()}-${String(shifted.getUTCMonth() + 1).padStart(2, '0')}`;
}

/** The days of `month` as weeks starting on Monday; `undefined` pads the first and last week. */
export function monthWeeks(month: string): (string | undefined)[][] {
  const [year = 1970, number = 1] = month.split('-').map(Number);
  const daysInMonth = new Date(Date.UTC(year, number, 0)).getUTCDate();
  const leading = (new Date(Date.UTC(year, number - 1, 1)).getUTCDay() + 6) % 7;
  const cells: (string | undefined)[] = Array.from({ length: leading }, () => undefined);
  for (let day = 1; day <= daysInMonth; day += 1) {
    cells.push(`${month}-${String(day).padStart(2, '0')}`);
  }
  while (cells.length % 7 !== 0) cells.push(undefined);
  const weeks: (string | undefined)[][] = [];
  for (let offset = 0; offset < cells.length; offset += 7)
    weeks.push(cells.slice(offset, offset + 7));
  return weeks;
}

const monthFormatter = new Intl.DateTimeFormat(undefined, {
  month: 'long',
  year: 'numeric',
  timeZone: 'UTC',
});
const weekdayFormatter = new Intl.DateTimeFormat(undefined, { weekday: 'narrow', timeZone: 'UTC' });

export interface TimelineCalendarAttrs {
  /** The month shown, `YYYY-MM`. */
  readonly month: string;
  /** Days (`YYYY-MM-DD`) that have entries; only these can be picked. */
  readonly occupied: ReadonlySet<string>;
  /** True for the days inside the bucket the view is currently in. */
  readonly isCurrent: (day: string) => boolean;
  readonly onPick: (day: string) => void;
  readonly onMonthChange: (month: string) => void;
}

/** A month grid for the timeline (task 0313): days with entries are buttons that jump to their
 * bucket, the days of the current bucket are marked, the others are inert. */
export function timelineCalendar(attrs: TimelineCalendarAttrs): m.Children {
  const [year = 1970, number = 1] = attrs.month.split('-').map(Number);
  // 2024-01-01 is a Monday, so these seven dates give the weekday header in Monday-first order.
  const weekdays = Array.from({ length: 7 }, (_, index) =>
    weekdayFormatter.format(new Date(Date.UTC(2024, 0, 1 + index))),
  );
  return m(
    '.fm-timeline-calendar',
    { role: 'group', 'aria-label': t('photoGrouping', 'calendar') },
    [
      m('.fm-timeline-calendar-head', [
        m(
          'button.fm-timeline-step',
          {
            type: 'button',
            title: t('photoGrouping', 'previousMonth'),
            'aria-label': t('photoGrouping', 'previousMonth'),
            onclick: () => attrs.onMonthChange(shiftMonth(attrs.month, -1)),
          },
          '‹',
        ),
        m(
          '.fm-timeline-calendar-title',
          monthFormatter.format(new Date(Date.UTC(year, number - 1, 1))),
        ),
        m(
          'button.fm-timeline-step',
          {
            type: 'button',
            title: t('photoGrouping', 'nextMonth'),
            'aria-label': t('photoGrouping', 'nextMonth'),
            onclick: () => attrs.onMonthChange(shiftMonth(attrs.month, 1)),
          },
          '›',
        ),
      ]),
      m(
        '.fm-timeline-calendar-grid',
        weekdays
          .map((weekday, index) => m('span.fm-timeline-weekday', { key: `w${index}` }, weekday))
          .concat(
            monthWeeks(attrs.month).flatMap((week, weekIndex) =>
              week.map((day, dayIndex) => {
                const key = `d${weekIndex}-${dayIndex}`;
                if (day === undefined) return m('span.fm-timeline-day.is-pad', { key });
                const label = String(Number(day.slice(8)));
                if (!attrs.occupied.has(day)) return m('span.fm-timeline-day', { key }, label);
                return m(
                  'button.fm-timeline-day.is-occupied',
                  {
                    key,
                    type: 'button',
                    title: day,
                    'aria-current': attrs.isCurrent(day) ? 'true' : undefined,
                    onclick: () => attrs.onPick(day),
                  },
                  label,
                );
              }),
            ),
          ),
      ),
    ],
  );
}
