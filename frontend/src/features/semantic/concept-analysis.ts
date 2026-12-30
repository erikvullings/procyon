import m, { type FactoryComponent, type Vnode } from 'mithril';
import { t } from '../../i18n';
import { formatNumber } from '../../i18n/format';
import type { ConceptAnalysis, Period } from '../../models';
import {
  downloadCsv,
  isoDay,
  periodOfBucket,
  timelineBars,
  volumeValue,
} from './concept-analysis-model';
import {
  type ConceptRecordsAttrs,
  ConceptRecordsPanel,
  type RecordNarrowing,
} from './concept-records';
import { withFacetFilters } from './facet-filters';
import { themeColour } from './themes-model';

export interface ConceptAnalysisAttrs extends Omit<ConceptRecordsAttrs, 'conceptUri' | 'narrow'> {
  /** The concept broken down into its narrower ones; the top concepts otherwise. */
  readonly focus: string | undefined;
  readonly period: Period | undefined;
  readonly stance: RecordNarrowing['stance'];
  readonly onPeriod: (period: Period | undefined) => void;
}

interface Drill {
  readonly title: string;
  readonly conceptUri: string;
  readonly narrow: RecordNarrowing;
}

const CHART_HEIGHT = 120;
const BAR_WIDTH = 8;
const GRAPH_SIZE = 260;

/** Timeline, source matrix, co-occurrence and emerging concepts of a vocabulary (task 0481). */
export const ConceptAnalysisPanel: FactoryComponent<ConceptAnalysisAttrs> = () => {
  let data: ConceptAnalysis | undefined;
  let error: string | undefined;
  let drill: Drill | undefined;
  let weighted = false;
  let weightKey: string | undefined;
  let sortBy: string | undefined;
  let anchor: number | undefined;
  let requested: string | undefined;
  let generation = 0;

  const signature = (attrs: ConceptAnalysisAttrs): string =>
    JSON.stringify([
      attrs.scope,
      attrs.vocabularyId,
      attrs.focus,
      attrs.facets,
      attrs.period,
      attrs.stance,
      weightKey,
    ]);

  async function load(attrs: ConceptAnalysisAttrs): Promise<void> {
    const current = ++generation;
    requested = signature(attrs);
    error = undefined;
    drill = undefined;
    try {
      const next = await attrs.client.analyzeConceptCounts(
        withFacetFilters(
          {
            scope: attrs.scope,
            vocabularyId: attrs.vocabularyId,
            ...(attrs.focus === undefined ? {} : { focus: attrs.focus }),
            ...(attrs.period === undefined ? {} : { period: attrs.period }),
            ...(attrs.stance == null ? {} : { stance: attrs.stance }),
            ...(weightKey === undefined ? {} : { weightKey }),
          },
          attrs.facets,
        ),
      );
      if (current !== generation) return;
      data = next;
    } catch (cause) {
      if (current !== generation) return;
      data = undefined;
      error =
        cause instanceof Error && cause.message ? cause.message : t('themes', 'recordsFailed');
    }
    m.redraw();
  }

  const label = (uri: string): string => data?.labels[uri] ?? uri;
  const colour = (uri: string): string =>
    themeColour(data?.concepts.findIndex((concept) => concept.conceptUri === uri) ?? -1);
  const sourceName = (source: string | null | undefined): string =>
    source ?? t('themes', 'analysisNoSource');

  function show(attrs: ConceptAnalysisAttrs, next: Omit<Drill, 'narrow'> & Partial<Drill>): void {
    drill = {
      ...next,
      narrow: {
        ...next.narrow,
        ...(attrs.period === undefined ? {} : { period: attrs.period }),
        ...(attrs.stance == null ? {} : { stance: attrs.stance }),
        ...(weightKey === undefined ? {} : { weightKey }),
      },
    };
  }

  function exportButton(name: string, rows: () => (string | number)[][]): Vnode {
    return m(
      'button.btn-flat.fm-analysis-export',
      { type: 'button', onclick: () => downloadCsv(name, rows()) },
      t('themes', 'exportCsv'),
    );
  }

  function section(
    title: string,
    name: string,
    rows: () => (string | number)[][],
    body: m.Children,
  ) {
    return m('section.fm-analysis-section', [
      m('.fm-analysis-head', [m('h5', title), exportButton(name, rows)]),
      body,
    ]);
  }

  function selectBucket(attrs: ConceptAnalysisAttrs, start: number, extend: boolean): void {
    const bucket = data?.bucket ?? 'day';
    if (extend && anchor !== undefined) {
      attrs.onPeriod({
        fromMs: Math.min(anchor, start),
        toMs: periodOfBucket(Math.max(anchor, start), bucket).toMs,
      });
      return;
    }
    anchor = start;
    attrs.onPeriod(periodOfBucket(start, bucket));
  }

  function timeline(attrs: ConceptAnalysisAttrs, found: ConceptAnalysis): Vnode {
    const bars = timelineBars(found, weighted);
    const top = Math.max(1, ...bars.map((bar) => bar.total));
    const chosen = (start: number) =>
      attrs.period === undefined || (start >= attrs.period.fromMs && start <= attrs.period.toMs);
    return section(
      t('themes', 'analysisTimeline'),
      'timeline',
      () => [
        ['period', 'concept_uri', 'concept', 'records', 'weight'],
        ...found.timeline.map((point) => [
          isoDay(point.startMs),
          point.conceptUri,
          label(point.conceptUri),
          point.volume.records,
          point.volume.weight,
        ]),
      ],
      [
        attrs.period === undefined
          ? undefined
          : m('p.fm-analysis-period', [
              `${isoDay(attrs.period.fromMs)} – ${isoDay(attrs.period.toMs)} `,
              m(
                'button.btn-flat',
                { type: 'button', onclick: () => attrs.onPeriod(undefined) },
                t('themes', 'analysisClearPeriod'),
              ),
            ]),
        bars.length === 0
          ? m('p.fm-themes-muted', t('themes', 'analysisUndated'))
          : [
              m('p.fm-themes-muted', t('themes', 'analysisBrushHint')),
              m(
                '.fm-analysis-scroll',
                m(
                  'svg.fm-analysis-timeline',
                  { width: bars.length * BAR_WIDTH, height: CHART_HEIGHT },
                  bars.map((bar, index) => {
                    let base = CHART_HEIGHT;
                    const title = `${isoDay(bar.startMs)}: ${formatNumber(bar.total)}`;
                    return m(
                      'g.fm-analysis-bar',
                      {
                        role: 'button',
                        tabindex: 0,
                        'aria-label': title,
                        'aria-pressed': String(attrs.period !== undefined && chosen(bar.startMs)),
                        opacity: chosen(bar.startMs) ? 1 : 0.3,
                        onclick: (event: MouseEvent) =>
                          selectBucket(attrs, bar.startMs, event.shiftKey),
                        onkeydown: (event: KeyboardEvent) => {
                          if (event.key !== 'Enter' && event.key !== ' ') return;
                          event.preventDefault();
                          selectBucket(attrs, bar.startMs, event.shiftKey);
                        },
                      },
                      [
                        m('title', title),
                        // The whole column takes the click, also where the bar is short.
                        m('rect', {
                          x: index * BAR_WIDTH,
                          y: 0,
                          width: BAR_WIDTH,
                          height: CHART_HEIGHT,
                          fill: 'transparent',
                        }),
                        bar.parts.map((part) => {
                          const height = (part.value / top) * CHART_HEIGHT;
                          base -= height;
                          return m('rect', {
                            x: index * BAR_WIDTH + 1,
                            y: base,
                            width: BAR_WIDTH - 2,
                            height,
                            style: { fill: colour(part.conceptUri) },
                          });
                        }),
                      ],
                    );
                  }),
                ),
              ),
              m(
                'ul.fm-analysis-legend',
                found.concepts.map((concept) =>
                  m('li', [
                    m('span.fm-vocab-swatch', {
                      style: { background: colour(concept.conceptUri) },
                      'aria-hidden': 'true',
                    }),
                    label(concept.conceptUri),
                  ]),
                ),
              ),
            ],
      ],
    );
  }

  function matrix(attrs: ConceptAnalysisAttrs, found: ConceptAnalysis): Vnode {
    const cell = (row: ConceptAnalysis['sources'][number], uri: string) =>
      row.cells.find((candidate) => candidate.conceptUri === uri)?.volume;
    const rank = (row: ConceptAnalysis['sources'][number]): number => {
      const volume = sortBy === undefined ? row.total : cell(row, sortBy);
      return volume === undefined ? 0 : volumeValue(volume, weighted);
    };
    const heading = (uri: string | undefined, text: string): Vnode =>
      m(
        'th',
        { scope: 'col', 'aria-sort': sortBy === uri ? 'descending' : undefined },
        m(
          'button.btn-flat',
          {
            type: 'button',
            onclick: () => {
              sortBy = uri;
            },
          },
          text,
        ),
      );
    return section(
      t('themes', 'analysisSources'),
      'sources',
      () => [
        ['source', 'concept_uri', 'concept', 'records', 'weight', 'source_records'],
        ...found.sources.flatMap((row) =>
          row.cells.map((item) => [
            row.source ?? '',
            item.conceptUri,
            label(item.conceptUri),
            item.volume.records,
            item.volume.weight,
            row.total.records,
          ]),
        ),
      ],
      m(
        '.fm-analysis-scroll',
        m('table.fm-analysis-matrix', [
          m(
            'thead',
            m('tr', [
              heading(undefined, t('themes', 'analysisTotal')),
              found.concepts.map((concept) =>
                heading(concept.conceptUri, label(concept.conceptUri)),
              ),
            ]),
          ),
          m(
            'tbody',
            found.sources
              .toSorted((a, b) => rank(b) - rank(a))
              .map((row) =>
                m('tr', { key: row.source ?? '' }, [
                  m('th', { scope: 'row' }, [
                    sourceName(row.source),
                    ' ',
                    m('span.fm-themes-muted', formatNumber(volumeValue(row.total, weighted))),
                  ]),
                  found.concepts.map((concept) => {
                    const volume = cell(row, concept.conceptUri);
                    if (volume === undefined) return m('td');
                    const share =
                      volumeValue(volume, weighted) / Math.max(volumeValue(row.total, weighted), 1);
                    return m(
                      'td',
                      { style: { '--fm-heat': `${Math.round(share * 60)}%` } },
                      m(
                        'button.fm-analysis-cell',
                        {
                          type: 'button',
                          onclick: () =>
                            show(attrs, {
                              title: `${sourceName(row.source)} · ${label(concept.conceptUri)}`,
                              conceptUri: concept.conceptUri,
                              narrow: {
                                source: row.source ?? '',
                                exact: concept.conceptUri === attrs.focus,
                              },
                            }),
                        },
                        `${formatNumber(volumeValue(volume, weighted))} (${Math.round(share * 100)}%)`,
                      ),
                    );
                  }),
                ]),
              ),
          ),
        ]),
      ),
    );
  }

  function graph(attrs: ConceptAnalysisAttrs, found: ConceptAnalysis): Vnode {
    const nodes = [...new Set(found.pairs.flatMap((pair) => [pair.first, pair.second]))];
    const position = new Map(
      nodes.map((uri, index) => {
        const angle = (index / nodes.length) * Math.PI * 2;
        const radius = GRAPH_SIZE / 2 - 30;
        return [
          uri,
          {
            x: GRAPH_SIZE / 2 + radius * Math.cos(angle),
            y: GRAPH_SIZE / 2 + radius * Math.sin(angle),
          },
        ];
      }),
    );
    const open = (first: string, second: string) =>
      show(attrs, {
        title: `${label(first)} + ${label(second)}`,
        conceptUri: first,
        // The edge counts records carrying exactly these two.
        narrow: { alsoConceptUri: second, exact: true },
      });
    return section(
      t('themes', 'analysisCooccurrence'),
      'cooccurrence',
      () => [
        ['first_uri', 'first', 'second_uri', 'second', 'records', 'lift'],
        ...found.pairs.map((pair) => [
          pair.first,
          label(pair.first),
          pair.second,
          label(pair.second),
          pair.records,
          pair.lift,
        ]),
      ],
      found.pairs.length === 0
        ? m('p.fm-themes-muted', t('themes', 'analysisNoPairs'))
        : [
            m(
              'svg.fm-analysis-graph',
              { viewBox: `0 0 ${GRAPH_SIZE} ${GRAPH_SIZE}`, 'aria-hidden': 'true' },
              [
                found.pairs.map((pair) => {
                  const from = position.get(pair.first);
                  const to = position.get(pair.second);
                  return m('line', {
                    x1: from?.x,
                    y1: from?.y,
                    x2: to?.x,
                    y2: to?.y,
                    'stroke-width': Math.min(pair.lift, 8),
                    onclick: () => open(pair.first, pair.second),
                  });
                }),
                nodes.map((uri) => {
                  const at = position.get(uri);
                  return m('g', [
                    m('circle', { cx: at?.x, cy: at?.y, r: 5 }),
                    m('text', { x: at?.x, y: (at?.y ?? 0) - 8 }, label(uri)),
                  ]);
                }),
              ],
            ),
            m(
              'ul.fm-analysis-pairs',
              found.pairs.map((pair) =>
                m(
                  'li',
                  m(
                    'button.btn-flat',
                    { type: 'button', onclick: () => open(pair.first, pair.second) },
                    t('themes', 'analysisPair', {
                      first: label(pair.first),
                      second: label(pair.second),
                      records: pair.records,
                      lift: formatNumber(pair.lift, 1),
                    }),
                  ),
                ),
              ),
            ),
          ],
    );
  }

  function emerging(found: ConceptAnalysis): Vnode {
    const since = found.latestBucketMs == null ? '' : isoDay(found.latestBucketMs);
    return section(
      t('themes', 'analysisEmerging'),
      'emerging',
      () => [
        ['period_start', 'concept_uri', 'concept', 'records', 'share', 'baseline'],
        ...found.emerging.map((item) => [
          since,
          item.conceptUri,
          label(item.conceptUri),
          item.records,
          item.share,
          item.baseline,
        ]),
      ],
      found.emerging.length === 0
        ? m('p.fm-themes-muted', t('themes', 'analysisNoEmerging'))
        : m(
            'ul',
            found.emerging.map((item) =>
              m(
                'li',
                t('themes', 'analysisEmergingRow', {
                  concept: label(item.conceptUri),
                  records: item.records,
                  date: since,
                  share: Math.round(item.share * 100),
                  baseline: Math.round(item.baseline * 100),
                }),
              ),
            ),
          ),
    );
  }

  function controls(attrs: ConceptAnalysisAttrs, found: ConceptAnalysis): Vnode {
    return m('.fm-analysis-controls', [
      m(
        'span.fm-themes-muted',
        t('themes', 'analysisSummary', {
          records: found.matchingRecords,
          undated: found.undatedRecords,
        }),
      ),
      found.numericKeys.length === 0
        ? undefined
        : [
            m('label', [
              m('span', t('themes', 'analysisWeighBy')),
              m(
                'select',
                {
                  value: weighted ? (weightKey ?? '') : '',
                  onchange: (event: Event) => {
                    const value = (event.target as HTMLSelectElement).value;
                    weighted = value.length > 0;
                    weightKey = weighted ? value : undefined;
                    void load(attrs);
                  },
                },
                [
                  m('option', { value: '' }, t('themes', 'analysisMessageCount')),
                  found.numericKeys.map((key) => m('option', { value: key }, key)),
                ],
              ),
            ]),
          ],
      attrs.stance == null
        ? undefined
        : m('span.fm-themes-muted', t('themes', 'analysisStanceNote')),
    ]);
  }

  return {
    oncreate: ({ attrs }) => void load(attrs),
    onupdate: ({ attrs }) => {
      if (signature(attrs) !== requested) void load(attrs);
    },
    onremove: () => {
      generation += 1;
    },
    view: ({ attrs }) =>
      m('.fm-concept-analysis', [
        error === undefined ? undefined : m('p.fm-themes-error', { role: 'alert' }, error),
        data === undefined
          ? error === undefined
            ? m('p.fm-themes-muted', t('themes', 'analyzing'))
            : undefined
          : [
              controls(attrs, data),
              timeline(attrs, data),
              matrix(attrs, data),
              graph(attrs, data),
              emerging(data),
              drill === undefined
                ? undefined
                : m('section.fm-analysis-section', [
                    m('.fm-analysis-head', [
                      m('h5', drill.title),
                      m(
                        'button.btn-flat',
                        {
                          type: 'button',
                          onclick: () => {
                            drill = undefined;
                          },
                        },
                        t('themes', 'analysisCloseRecords'),
                      ),
                    ]),
                    m(ConceptRecordsPanel, {
                      client: attrs.client,
                      scope: attrs.scope,
                      vocabularyId: attrs.vocabularyId,
                      conceptUri: drill.conceptUri,
                      facets: attrs.facets,
                      narrow: drill.narrow,
                      ...(attrs.onPin === undefined ? {} : { onPin: attrs.onPin }),
                      renderPassage: attrs.renderPassage,
                    }),
                  ]),
            ],
      ]),
  };
};
