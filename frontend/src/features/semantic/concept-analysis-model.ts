import type { ConceptAnalysis, Period, RecordVolume } from '../../models';

const DAY_MS = 86_400_000;

/** The start of the bucket after the one starting at `startMs` (UTC). */
export function nextBucket(startMs: number, bucket: string): number {
  if (bucket === 'month') {
    const date = new Date(startMs);
    return Date.UTC(date.getUTCFullYear(), date.getUTCMonth() + 1, 1);
  }
  return startMs + (bucket === 'week' ? 7 * DAY_MS : DAY_MS);
}

/** The inclusive span of one bucket. */
export function periodOfBucket(startMs: number, bucket: string): Period {
  return { fromMs: startMs, toMs: nextBucket(startMs, bucket) - 1 };
}

export interface TimelineBar {
  readonly startMs: number;
  readonly total: number;
  readonly parts: readonly { readonly conceptUri: string; readonly value: number }[];
}

export function volumeValue(volume: RecordVolume, weighted: boolean): number {
  return weighted ? volume.weight : volume.records;
}

/** One bar per bucket from the first to the last, the empty ones included. */
export function timelineBars(analysis: ConceptAnalysis, weighted: boolean): TimelineBar[] {
  const byStart = new Map<number, TimelineBar['parts'][number][]>();
  for (const point of analysis.timeline) {
    const parts = byStart.get(point.startMs) ?? [];
    parts.push({ conceptUri: point.conceptUri, value: volumeValue(point.volume, weighted) });
    byStart.set(point.startMs, parts);
  }
  const starts = [...byStart.keys()].toSorted((a, b) => a - b);
  const first = starts[0];
  const last = starts.at(-1);
  if (first === undefined || last === undefined) return [];
  const bars: TimelineBar[] = [];
  for (let start = first; start <= last; start = nextBucket(start, analysis.bucket)) {
    const parts = byStart.get(start) ?? [];
    bars.push({ startMs: start, parts, total: parts.reduce((sum, part) => sum + part.value, 0) });
  }
  return bars;
}

export function isoDay(ms: number): string {
  return new Date(ms).toISOString().slice(0, 10);
}

/** A CSV table; text a spreadsheet would read as a formula is quoted with an apostrophe. */
export function csv(rows: readonly (readonly (string | number)[])[]): string {
  const cell = (value: string | number): string => {
    if (typeof value === 'number') return String(value);
    const safe = /^[=+\-@\t\r]/u.test(value) ? `'${value}` : value;
    return /[",\n\r]/u.test(safe) ? `"${safe.replaceAll('"', '""')}"` : safe;
  };
  return `${rows.map((row) => row.map(cell).join(',')).join('\r\n')}\r\n`;
}

export function downloadCsv(name: string, rows: readonly (readonly (string | number)[])[]): void {
  const url = URL.createObjectURL(new Blob([csv(rows)], { type: 'text/csv;charset=utf-8' }));
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = `${name}.csv`;
  anchor.click();
  URL.revokeObjectURL(url);
}
