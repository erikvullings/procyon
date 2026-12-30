import type { ConceptRecord, RecordFacet } from '../../models';

export interface Timestamp {
  readonly label: string;
  readonly seconds: number;
}

const MARKER = /\[(?:(\d{1,2}):)?([0-5]?\d):([0-5]\d)\]/gu;

/**
 * The `[mm:ss]` or `[h:mm:ss]` marker a sentence of a transcript passage falls under: the last one
 * up to where it starts, or the passage's first.
 */
export function timestampOf(text: string, sentence?: string): Timestamp | undefined {
  const at = sentence === undefined ? -1 : text.indexOf(sentence);
  const markers = [...text.matchAll(MARKER)];
  const match = markers.filter((marker) => marker.index <= at).at(-1) ?? markers[0];
  if (match === undefined) return undefined;
  const [marker, hours, minutes, seconds] = match;
  return {
    label: marker.slice(1, -1),
    seconds: Number(hours ?? 0) * 3600 + Number(minutes) * 60 + Number(seconds),
  };
}

/** `url` opened at `seconds`, for hosts whose links can say where to start (YouTube). */
export function urlAtTime(url: string, seconds: number): string | undefined {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return undefined;
  }
  const host = parsed.hostname.replace(/^(www|m)\./u, '');
  if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') return undefined;
  if (host !== 'youtube.com' && host !== 'youtu.be') return undefined;
  parsed.searchParams.set('t', String(seconds));
  return parsed.href;
}

function facet(
  record: ConceptRecord,
  kind: string,
  names: readonly string[],
): RecordFacet | undefined {
  const ofKind = record.facets.filter((candidate) => candidate.kind === kind);
  return ofKind.find((candidate) => names.includes(candidate.key)) ?? ofKind[0];
}

function textFacet(record: ConceptRecord, name: string): string | undefined {
  return record.facets.find((candidate) => candidate.key === name)?.text ?? undefined;
}

export interface RecordSummary {
  readonly title: string;
  readonly date?: string;
  readonly reach?: number;
  readonly source?: string;
  readonly url?: string;
  /** Share of the record's chunks that match, in percent. */
  readonly coverage: number;
}

export function summarise(record: ConceptRecord): RecordSummary {
  const line = record.key.recordLine;
  const date = facet(record, 'date', ['published_at', 'date']);
  const reach = facet(record, 'number', ['reach', 'views'])?.number;
  const source = textFacet(record, 'source') ?? textFacet(record, 'channel');
  const url = textFacet(record, 'url');
  return {
    title: textFacet(record, 'title') ?? (line == null ? record.title : `${record.title}:${line}`),
    ...(date?.number == null ? {} : { date: new Date(date.number).toISOString().slice(0, 10) }),
    ...(reach == null ? {} : { reach }),
    ...(source === undefined ? {} : { source }),
    ...(url === undefined ? {} : { url }),
    coverage: Math.round((record.matchingChunks / Math.max(record.totalChunks, 1)) * 100),
  };
}
