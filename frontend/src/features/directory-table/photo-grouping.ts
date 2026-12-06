import { t } from '../../i18n';
import type { EntryId, EntrySummary } from '../../models';

/** Mirrors `panes/parent-entry.ts::isParentEntry` (not imported directly to avoid a
 * directory-table -> panes dependency edge). */
const PARENT_ENTRY_PREFIX = 'fm:parent:';

function isParentEntryId(id: EntryId | undefined): boolean {
  return id?.startsWith(PARENT_ENTRY_PREFIX) ?? false;
}

/** How coarsely photo mode groups entries (task 0313). */
export type TimelineGranularity = 'day' | 'week' | 'month' | 'year';

export const TIMELINE_GRANULARITIES: readonly TimelineGranularity[] = [
  'day',
  'week',
  'month',
  'year',
];

/** Which timestamp places an entry on the timeline (task 0313). The photo's own "date taken" is a
 * later step: it needs image metadata the entry list does not carry. */
export type TimelineAxis = 'modified' | 'created';

export const TIMELINE_AXES: readonly TimelineAxis[] = ['modified', 'created'];

/** The entries of one timeline bucket: every entry whose date falls in the same day, week,
 * month or year, wherever they sit in the given order. */
export interface DateBucket {
  /** Stable and sortable: `2026-08-04`, `2026-W32` (the week's Monday), `2026-08`, `2026`. */
  readonly key: string;
  readonly label: string;
  /** Positions in the given entry order, in that order. */
  readonly indices: readonly number[];
}

const UNKNOWN_KEY = 'unknown';

const dayFormatter = new Intl.DateTimeFormat(undefined, { dateStyle: 'full', timeZone: 'UTC' });
const monthFormatter = new Intl.DateTimeFormat(undefined, {
  month: 'long',
  year: 'numeric',
  timeZone: 'UTC',
});
const weekFormatter = new Intl.DateTimeFormat(undefined, { dateStyle: 'long', timeZone: 'UTC' });

const pad = (value: number): string => String(value).padStart(2, '0');

function dayOf(date: Date): string {
  return `${date.getUTCFullYear()}-${pad(date.getUTCMonth() + 1)}-${pad(date.getUTCDate())}`;
}

/** The Monday on or before `date`, at UTC midnight. */
function mondayOf(date: Date): Date {
  const midnight = Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate());
  const sinceMonday = (date.getUTCDay() + 6) % 7;
  return new Date(midnight - sinceMonday * 86_400_000);
}

function timestampOf(entry: EntrySummary, axis: TimelineAxis): string | undefined {
  return axis === 'created' ? entry.createdAt : entry.modifiedAt;
}

/** The bucket of one timestamp, or `undefined` when it is missing or not a date. */
function bucketOf(
  timestamp: string | undefined,
  granularity: TimelineGranularity,
): { key: string; label: string } | undefined {
  if (timestamp === undefined) return undefined;
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return undefined;
  switch (granularity) {
    case 'day':
      return { key: dayOf(date), label: dayFormatter.format(date) };
    case 'week': {
      const monday = mondayOf(date);
      return {
        key: `${dayOf(monday).slice(0, 4)}-W${dayOf(monday).slice(5)}`,
        label: t('photoGrouping', 'weekOf', { date: weekFormatter.format(monday) }),
      };
    }
    case 'month':
      return {
        key: dayOf(date).slice(0, 7),
        label: monthFormatter.format(date),
      };
    case 'year':
      return { key: String(date.getUTCFullYear()), label: String(date.getUTCFullYear()) };
  }
}

/** Groups entries into timeline buckets, newest first, whatever the order they arrive in: a
 * month is one bucket even when the pane is sorted by name. Inside a bucket the given order is
 * kept, and entries without a usable date come last. Parent-directory rows are not entries and
 * are left to the caller. */
export function bucketEntriesByDate(
  entries: readonly EntrySummary[],
  granularity: TimelineGranularity,
  axis: TimelineAxis,
): DateBucket[] {
  const byKey = new Map<string, { label: string; indices: number[] }>();
  for (let index = 0; index < entries.length; index += 1) {
    const entry = entries[index];
    if (entry === undefined) continue;
    const bucket = bucketOf(timestampOf(entry, axis), granularity) ?? {
      key: UNKNOWN_KEY,
      label: t('photoGrouping', 'unknownDate'),
    };
    const known = byKey.get(bucket.key);
    if (known === undefined) byKey.set(bucket.key, { label: bucket.label, indices: [index] });
    else known.indices.push(index);
  }
  return [...byKey.entries()]
    .sort(([a], [b]) => {
      if (a === b) return 0;
      if (a === UNKNOWN_KEY) return 1;
      if (b === UNKNOWN_KEY) return -1;
      return a < b ? 1 : -1;
    })
    .map(([key, { label, indices }]) => ({ key, label, indices }));
}

/** One rendered line in photo-mode layout: a full-width bucket header, or a row of tiles. Rows list
 * their entries' positions because a bucket's entries need not be contiguous in the pane order. */
export type GridLine =
  | { readonly kind: 'header'; readonly key: string; readonly label: string }
  | { readonly kind: 'row'; readonly indices: readonly number[] };

/** Expands buckets into the header/row line sequence a virtualized grid can window over. The
 * presentation-only parent-directory row (`..`) is rendered ungrouped, ahead of any header - it
 * isn't a real file and grouping it under "Unknown date" reads as a bogus title. */
export function layoutPhotoLines(
  entries: readonly EntrySummary[],
  columnsPerRow: number,
  granularity: TimelineGranularity = 'day',
  axis: TimelineAxis = 'modified',
): GridLine[] {
  const lines: GridLine[] = [];
  let parentCount = 0;
  while (parentCount < entries.length && isParentEntryId(entries[parentCount]?.id)) {
    parentCount += 1;
  }
  const rows = (indices: readonly number[]): void => {
    for (let offset = 0; offset < indices.length; offset += columnsPerRow) {
      lines.push({ kind: 'row', indices: indices.slice(offset, offset + columnsPerRow) });
    }
  };
  rows(Array.from({ length: parentCount }, (_, index) => index));
  for (const bucket of bucketEntriesByDate(entries.slice(parentCount), granularity, axis)) {
    lines.push({ kind: 'header', key: bucket.key, label: bucket.label });
    rows(bucket.indices.map((index) => parentCount + index));
  }
  return lines;
}
