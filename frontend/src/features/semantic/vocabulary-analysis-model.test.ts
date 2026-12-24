import { describe, expect, it } from 'vitest';
import { mockConceptAnalysis } from '../../api/client/mock-corpus-themes';
import type {
  ConceptAnalysis,
  ConceptAnalysisTimelinePoint,
  ConceptAnalysisTimelineSeries,
} from '../../models';
import {
  bucketLabel,
  edgesCsv,
  emergingCsv,
  heatColour,
  matrixCsv,
  timelineCsv,
  timelineGeometry,
  toCsv,
} from './vocabulary-analysis-model';

const series = (
  conceptUri: string,
  count: number,
  weighted = count,
): ConceptAnalysisTimelineSeries => ({
  conceptUri,
  label: conceptUri.toUpperCase(),
  count,
  weighted,
});

const timelinePoints: ConceptAnalysisTimelinePoint[] = [
  {
    bucketStartMs: Date.UTC(2024, 0, 1),
    series: [series('a', 2, 20), series('b', 3, 30)],
  },
  {
    bucketStartMs: Date.UTC(2024, 0, 3),
    series: [series('a', 4, 40), series('b', 2, 20)],
  },
];

function fixtureAnalysis(): ConceptAnalysis {
  const analysis = mockConceptAnalysis().analysis;
  if (analysis === null || analysis === undefined) throw new Error('fixture has an analysis');
  return analysis;
}

describe('timelineGeometry', () => {
  it('stacks series in order, sums each point total and provides SVG scales', () => {
    const geometry = timelineGeometry(timelinePoints, 220, 120, 10);

    expect(geometry.points.map((point) => point.x)).toEqual([10, 210]);
    expect(geometry.points.map((point) => point.total)).toEqual([5, 6]);
    expect(geometry.maxTotal).toBe(6);
    expect(geometry.yScale(0)).toBe(110);
    expect(geometry.yScale(6)).toBe(10);
    expect(geometry.yScale(3)).toBe(60);
    expect(geometry.series.map((series) => series.conceptUri)).toEqual(['a', 'b']);

    for (let pointIndex = 0; pointIndex < geometry.points.length; pointIndex += 1) {
      const intervals = geometry.series.map((series) => series.intervals[pointIndex]);
      const point = geometry.points[pointIndex];
      if (point === undefined) throw new Error('missing geometry point');
      expect(intervals.reduce((total, interval) => total + (interval?.value ?? 0), 0)).toBe(
        point.total,
      );

      let expectedStackStart = 0;
      for (const interval of intervals) {
        if (interval === undefined) throw new Error('missing stacked interval');
        expect(interval.stackStart).toBe(expectedStackStart);
        expect(interval.stackEnd).toBe(interval.stackStart + interval.value);
        expect(interval.y0).toBe(geometry.yScale(interval.stackStart));
        expect(interval.y1).toBe(geometry.yScale(interval.stackEnd));
        expectedStackStart = interval.stackEnd;
      }
      expect(expectedStackStart).toBe(point.total);
    }
  });

  it('centres a single bucket and keeps empty input finite', () => {
    const single = timelineGeometry(
      [timelinePoints[0] as ConceptAnalysisTimelinePoint],
      220,
      120,
      10,
    );
    expect(single.points[0]?.x).toBe(110);

    const empty = timelineGeometry([], 220, 120, 10);
    expect(empty.points).toEqual([]);
    expect(empty.series).toEqual([]);
    expect(empty.xScale(0)).toBe(110);
    expect(empty.yScale(0)).toBe(110);
  });

  it('keeps URI stack order stable when a series is absent from a bucket', () => {
    const geometry = timelineGeometry(
      [
        { bucketStartMs: 0, series: [series('b', 2)] },
        { bucketStartMs: 86_400_000, series: [series('a', 1), series('b', 2)] },
      ],
      220,
      120,
      10,
    );

    expect(geometry.series.map((series) => series.conceptUri)).toEqual(['a', 'b']);
    expect(geometry.series.map((series) => series.intervals[0]?.value)).toEqual([0, 2]);
    expect(geometry.series.map((series) => series.intervals[1]?.stackStart)).toEqual([0, 1]);
  });
});

describe('bucketLabel', () => {
  it('uses UTC day, Monday week and month labels from fixed epoch values', () => {
    expect(bucketLabel(0, 'day')).toBe('1970-01-01');
    expect(bucketLabel(0, 'week')).toBe('w/c 1969-12-29');
    expect(bucketLabel(0, 'month')).toBe('1970-01');
    expect(bucketLabel(Date.UTC(2024, 0, 7), 'week')).toBe('w/c 2024-01-01');
    expect(bucketLabel(Date.UTC(2024, 1, 29), 'month')).toBe('2024-02');
  });
});

describe('heatColour', () => {
  it('provides five ordered steps and clamps shares to the ends', () => {
    const steps = [0, 0.2, 0.4, 0.6, 0.8].map(heatColour);
    expect(new Set(steps).size).toBe(5);
    expect(heatColour(-1)).toBe(steps[0]);
    expect(heatColour(0.19)).toBe(steps[0]);
    expect(heatColour(0.2)).toBe(steps[1]);
    expect(heatColour(0.4)).toBe(steps[2]);
    expect(heatColour(0.6)).toBe(steps[3]);
    expect(heatColour(1)).toBe(steps[4]);
    expect(heatColour(2)).toBe(steps[4]);
  });
});

describe('toCsv', () => {
  it('quotes commas, quotes, newlines and carriage returns and writes empty cells', () => {
    expect(
      toCsv(
        ['text', 'number', 'null', 'undefined'],
        [
          ['a,b', 12, null, undefined],
          ['say "hi"', 0, '', 'line 1\nline 2'],
          ['carriage\rreturn', 3.5, 'plain', 'end'],
        ],
      ),
    ).toBe(
      'text,number,null,undefined\r\n' +
        '"a,b",12,,\r\n' +
        '"say ""hi""",0,,"line 1\nline 2"\r\n' +
        '"carriage\rreturn",3.5,plain,end\r\n',
    );
  });
});

describe('analysis CSV builders', () => {
  it('returns consistent headers and the expected fixture row counts', () => {
    const analysis = fixtureAnalysis();
    const timeline = timelineCsv(analysis);
    const matrix = matrixCsv(analysis);
    const edges = edgesCsv(analysis);
    const emerging = emergingCsv(analysis);

    expect(timeline.headers).toEqual([
      'bucket',
      'bucketStartMs',
      'conceptUri',
      'label',
      'count',
      'weighted',
    ]);
    expect(timeline.rows).toHaveLength(6);
    expect(timeline.rows[0]).toEqual([
      'w/c 2026-01-05',
      Date.UTC(2026, 0, 5),
      'https://example.test/concepts/conspiracy',
      'Complotdenken',
      2,
      20,
    ]);
    expect(matrix.headers).toEqual([
      'sourceId',
      'title',
      'conceptUri',
      'label',
      'count',
      'share',
      'weighted',
    ]);
    expect(matrix.rows).toHaveLength(4);
    expect(edges.headers).toEqual([
      'conceptA',
      'conceptALabel',
      'conceptB',
      'conceptBLabel',
      'count',
      'lift',
    ]);
    expect(edges.rows).toHaveLength(1);
    expect(emerging.headers).toEqual([
      'conceptUri',
      'label',
      'latestBucket',
      'latestBucketStartMs',
      'latestCount',
      'latestShare',
      'baselineShare',
      'ratio',
    ]);
    expect(emerging.rows).toHaveLength(1);
    expect(emerging.rows[0]?.[2]).toBe('w/c 2026-01-19');

    const csv = toCsv(timeline.headers, timeline.rows);
    expect(csv.endsWith('\r\n')).toBe(true);
    expect(csv.split('\r\n')).toHaveLength(8);
  });
});
