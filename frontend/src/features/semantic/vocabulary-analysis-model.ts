import type {
  ConceptAnalysis,
  ConceptAnalysisGranularity,
  ConceptAnalysisTimelinePoint,
  ConceptAnalysisTimelineSeries,
} from '../../models';
import { themeColour } from './themes-model';

/** A cell accepted by the small CSV encoder below. */
export type CsvCell = string | number | null | undefined;

/** One mutable row, ready to pass to `toCsv`. */
export type CsvRow = CsvCell[];

/** The common shape returned by all analysis CSV builders. */
export interface CsvTable {
  readonly headers: readonly string[];
  readonly rows: readonly CsvRow[];
}

/** The horizontal position and unweighted total of one timeline bucket. */
export interface TimelinePointGeometry {
  readonly bucketStartMs: number;
  /** SVG x coordinate, in pixels. */
  readonly x: number;
  /** Sum of the bucket's series `count` values. */
  readonly total: number;
}

/** One series' stacked segment at one timeline bucket. */
export interface TimelineStackInterval {
  readonly bucketStartMs: number;
  /** SVG x coordinate, in pixels. */
  readonly x: number;
  /** Lower stacked value in count units. */
  readonly stackStart: number;
  /** Upper stacked value in count units. */
  readonly stackEnd: number;
  /** The unweighted count plotted by this segment. */
  readonly value: number;
  /** The DTO count, repeated here for convenient table/chart consumers. */
  readonly count: number;
  /** The DTO facet-weighted sum; it does not change the count-based stack. */
  readonly weighted: number;
  /** SVG y coordinate of the lower edge, in pixels (y grows downwards). */
  readonly y0: number;
  /** SVG y coordinate of the upper edge, in pixels (y grows downwards). */
  readonly y1: number;
}

/** A concept series and its stacked segments in timeline order. */
export interface TimelineSeriesGeometry {
  readonly conceptUri: string;
  readonly label: string;
  readonly intervals: readonly TimelineStackInterval[];
}

/** Pure geometry for an SVG stacked-area timeline. */
export interface TimelineGeometry {
  readonly points: readonly TimelinePointGeometry[];
  readonly series: readonly TimelineSeriesGeometry[];
  /** Maps a UTC bucket start to an SVG x coordinate. */
  readonly xScale: (bucketStartMs: number) => number;
  /** Maps a count to an SVG y coordinate; larger counts are higher on the chart. */
  readonly yScale: (value: number) => number;
  readonly maxTotal: number;
}

/**
 * Lays out a timeline without touching Mithril or the DOM.
 *
 * Series are kept in the DTO's concept-URI order. Every series has an interval at every point,
 * including a zero-height interval when that concept was absent from the bucket, so adjacent area
 * paths line up. The plotted value is the DTO's unweighted `count`; `weighted` is retained for
 * consumers that display or export facet-weighted values. x is time-based, while y is inverted for
 * SVG.
 */
export function timelineGeometry(
  points: readonly ConceptAnalysisTimelinePoint[],
  width: number,
  height: number,
  padding: number,
): TimelineGeometry {
  const innerWidth = Math.max(1, width - 2 * padding);
  const innerHeight = Math.max(1, height - 2 * padding);
  const firstBucket = points[0]?.bucketStartMs ?? 0;
  const lastBucket = points.at(-1)?.bucketStartMs ?? firstBucket;

  const xScale = (bucketStartMs: number): number => {
    if (points.length < 2 || lastBucket === firstBucket) {
      return padding + innerWidth / 2;
    }
    return padding + ((bucketStartMs - firstBucket) / (lastBucket - firstBucket)) * innerWidth;
  };

  const seriesByUri = new Map<string, ConceptAnalysisTimelineSeries>();
  for (const point of points) {
    for (const series of point.series) {
      if (!seriesByUri.has(series.conceptUri)) seriesByUri.set(series.conceptUri, series);
    }
  }
  const seriesOrder = [...seriesByUri.values()].sort((left, right) =>
    left.conceptUri.localeCompare(right.conceptUri),
  );

  const totals = points.map((point) =>
    point.series.reduce((total, series) => total + series.count, 0),
  );
  const maxTotal = totals.reduce((maximum, total) => Math.max(maximum, total), 0);
  const yScale = (value: number): number =>
    padding + innerHeight - (maxTotal > 0 ? (value / maxTotal) * innerHeight : 0);

  const intervalsByPoint: TimelineStackInterval[][] = [];
  for (const point of points) {
    const byUri = new Map(point.series.map((series) => [series.conceptUri, series] as const));
    const intervals: TimelineStackInterval[] = [];
    let stack = 0;
    for (const metadata of seriesOrder) {
      const current = byUri.get(metadata.conceptUri);
      const count = current?.count ?? 0;
      const stackEnd = stack + count;
      intervals.push({
        bucketStartMs: point.bucketStartMs,
        x: xScale(point.bucketStartMs),
        stackStart: stack,
        stackEnd,
        value: count,
        count,
        weighted: current?.weighted ?? 0,
        y0: yScale(stack),
        y1: yScale(stackEnd),
      });
      stack = stackEnd;
    }
    intervalsByPoint.push(intervals);
  }

  return {
    points: points.map((point, index) => ({
      bucketStartMs: point.bucketStartMs,
      x: xScale(point.bucketStartMs),
      total: totals[index] ?? 0,
    })),
    series: seriesOrder.map((metadata, seriesIndex) => ({
      conceptUri: metadata.conceptUri,
      label: metadata.label,
      intervals: intervalsByPoint
        .map((intervals) => intervals[seriesIndex])
        .filter((interval): interval is TimelineStackInterval => interval !== undefined),
    })),
    xScale,
    yScale,
    maxTotal,
  };
}

const pad2 = (value: number): string => String(value).padStart(2, '0');

const utcDay = (date: Date): string =>
  `${String(date.getUTCFullYear()).padStart(4, '0')}-${pad2(date.getUTCMonth() + 1)}-${pad2(
    date.getUTCDate(),
  )}`;

/** UTC label for a timeline bucket; weeks are labelled by their Monday start. */
export function bucketLabel(
  bucketStartMs: number,
  granularity: ConceptAnalysisGranularity,
): string {
  const date = new Date(bucketStartMs);
  if (granularity === 'month') {
    return `${String(date.getUTCFullYear()).padStart(4, '0')}-${pad2(date.getUTCMonth() + 1)}`;
  }
  if (granularity === 'week') {
    const monday = new Date(date);
    monday.setUTCDate(date.getUTCDate() - ((date.getUTCDay() + 6) % 7));
    return `w/c ${utcDay(monday)}`;
  }
  return utcDay(date);
}

const HEAT_ACCENT = themeColour(0);
const HEAT_COLOURS = [
  'var(--fm-surface)',
  `color-mix(in srgb, ${HEAT_ACCENT} 25%, var(--fm-surface))`,
  `color-mix(in srgb, ${HEAT_ACCENT} 50%, var(--fm-surface))`,
  `color-mix(in srgb, ${HEAT_ACCENT} 75%, var(--fm-surface))`,
  HEAT_ACCENT,
] as const;

/**
 * Five sequential heat steps, from the surface to the first theme accent. The view must still
 * print the cell count/share: colour is a supplementary cue, never the only information.
 */
export function heatColour(share: number): string {
  if (Number.isNaN(share) || share <= 0) return HEAT_COLOURS[0];
  const step = Math.min(HEAT_COLOURS.length - 1, Math.floor(share * HEAT_COLOURS.length));
  return HEAT_COLOURS[step] ?? HEAT_ACCENT;
}

function csvCell(value: CsvCell): string {
  if (value === null || value === undefined) return '';
  const text = String(value);
  return /[",\r\n]/u.test(text) ? `"${text.replace(/"/gu, '""')}"` : text;
}

/** Encodes RFC 4180-style CSV with CRLF record separators and a final CRLF. */
export function toCsv(
  headers: readonly string[],
  rows: readonly (string | number | null | undefined)[][],
): string {
  if (headers.length === 0 && rows.length === 0) return '';
  const records = [headers, ...rows];
  return `${records.map((row) => row.map(csvCell).join(',')).join('\r\n')}\r\n`;
}

const TIMELINE_HEADERS = ['bucket', 'bucketStartMs', 'conceptUri', 'label', 'count', 'weighted'];
const MATRIX_HEADERS = ['sourceId', 'title', 'conceptUri', 'label', 'count', 'share', 'weighted'];
const EDGE_HEADERS = ['conceptA', 'conceptALabel', 'conceptB', 'conceptBLabel', 'count', 'lift'];
const EMERGING_HEADERS = [
  'conceptUri',
  'label',
  'latestBucket',
  'latestBucketStartMs',
  'latestCount',
  'latestShare',
  'baselineShare',
  'ratio',
];

/** Long-form timeline rows: one row per concept per bucket. */
export function timelineCsv(analysis: ConceptAnalysis): CsvTable {
  const rows: CsvRow[] = [];
  for (const point of analysis.timeline) {
    const bucket = bucketLabel(point.bucketStartMs, analysis.timelineGranularity);
    for (const series of point.series) {
      rows.push([
        bucket,
        point.bucketStartMs,
        series.conceptUri,
        series.label,
        series.count,
        series.weighted,
      ]);
    }
  }
  return { headers: TIMELINE_HEADERS, rows };
}

/** One row per observed source/concept matrix cell. */
export function matrixCsv(analysis: ConceptAnalysis): CsvTable {
  return {
    headers: MATRIX_HEADERS,
    rows: analysis.matrix.cells.map((cell) => [
      cell.sourceId,
      cell.title,
      cell.conceptUri,
      cell.label,
      cell.count,
      cell.share,
      cell.weighted,
    ]),
  };
}

/** One row per co-occurrence edge, retaining both identities and labels. */
export function edgesCsv(analysis: ConceptAnalysis): CsvTable {
  return {
    headers: EDGE_HEADERS,
    rows: analysis.edges.map((edge) => [
      edge.conceptA,
      edge.conceptALabel,
      edge.conceptB,
      edge.conceptBLabel,
      edge.count,
      edge.lift,
    ]),
  };
}

/** One row per emerging concept, with both raw and labelled latest-bucket timestamps. */
export function emergingCsv(analysis: ConceptAnalysis): CsvTable {
  return {
    headers: EMERGING_HEADERS,
    rows: analysis.emerging.map((concept) => [
      concept.conceptUri,
      concept.label,
      bucketLabel(concept.latestBucketStartMs, analysis.timelineGranularity),
      concept.latestBucketStartMs,
      concept.latestCount,
      concept.latestShare,
      concept.baselineShare,
      concept.ratio,
    ]),
  };
}
