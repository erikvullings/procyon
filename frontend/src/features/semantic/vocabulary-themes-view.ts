import m, { type FactoryComponent, type Vnode } from 'mithril';
import type { SemanticClient } from '../../api/client/semantic-client.ts';
import { t } from '../../i18n';
import { formatNumber } from '../../i18n/format';
import type {
  AnalyzeConceptAnalysisRequest,
  ConceptAnalysis,
  ConceptAnalysisCooccurrenceEdge,
  ConceptAnalysisSourceCell,
  RagScope,
  SemanticVocabulary,
  ThemePassage,
  VocabularyConceptTheme,
  VocabularyThemes,
} from '../../models';
import { createScatter } from './scatter';
import { themeColour } from './themes-model';
import {
  bucketLabel,
  type CsvTable,
  edgesCsv,
  emergingCsv,
  heatColour,
  matrixCsv,
  type TimelineStackInterval,
  timelineCsv,
  timelineGeometry,
  toCsv,
} from './vocabulary-analysis-model';
import {
  buildConceptTree,
  type ConceptGroup,
  type ConceptMapPoint,
  type ConceptNode,
  conceptMap,
  documentSharePercent,
  hasMatches,
} from './vocabulary-themes-model';

export interface VocabularyThemesAttrs {
  readonly client: SemanticClient;
  /** The scope to analyse; undefined while the host is still resolving it. */
  readonly scope: RagScope | undefined;
  /** One passage row (source link, excerpt), shared with the cluster view. */
  readonly renderPassage: (passage: ThemePassage, failed: (message: string) => void) => Vnode;
  /** Starts a search limited to the given authorized sources, about the given subject. */
  readonly onSearchSources: (sourceIds: readonly string[], subject: string) => void;
}

interface AnalysisFilters {
  readonly dateFromMs?: number | undefined;
  readonly dateToMs?: number | undefined;
  readonly sourceIds?: readonly string[] | undefined;
  readonly concepts?: readonly string[] | undefined;
  readonly weightBy?: string | undefined;
}

interface AnalysisFocus {
  /** Undefined means all concepts; an empty array is not used as a filter. */
  readonly conceptUris?: readonly string[];
  /** Undefined means all sources; matrix selections narrow both dimensions. */
  readonly sourceIds?: readonly string[];
  readonly label: string;
}

interface BrushState {
  readonly startMs: number;
  currentMs: number;
  readonly startClientX: number;
}

const TIMELINE_WIDTH = 640;
const TIMELINE_HEIGHT = 220;
const TIMELINE_PADDING = 24;
const MAX_COOCCURRENCE_EDGES = 40;

/** What makes two scopes the same analysis. The parent builds a fresh scope object on every
 * redraw, so identity would restart the analysis each time the view repaints. */
function scopeSignature(scope: RagScope | undefined): string | undefined {
  return scope === undefined ? undefined : JSON.stringify(scope);
}

const Scatter = createScatter<ConceptMapPoint>();

function errorText(cause: unknown, fallback: string): string {
  return cause instanceof Error && cause.message.length > 0 ? cause.message : fallback;
}

function numberText(value: number): string {
  return new Intl.NumberFormat().format(value);
}

function shareText(value: number): string {
  return `${formatNumber(value * 100, 1)}%`;
}

function ratioText(value: number): string {
  return `${formatNumber(value, 2)}×`;
}

function analysisRequest(
  scope: RagScope,
  vocabularyId: string,
  filters: AnalysisFilters,
): AnalyzeConceptAnalysisRequest {
  const request: AnalyzeConceptAnalysisRequest = { scope, vocabularyId };
  if (filters.concepts !== undefined) request.concepts = [...filters.concepts];
  if (filters.dateFromMs !== undefined) request.dateFromMs = filters.dateFromMs;
  if (filters.dateToMs !== undefined) request.dateToMs = filters.dateToMs;
  if (filters.sourceIds !== undefined) request.sourceIds = [...filters.sourceIds];
  if (filters.weightBy !== undefined) request.weightBy = filters.weightBy;
  return request;
}

/** A small local download helper; the other export helpers in the frontend use the same pattern. */
function downloadCsv(filename: string, table: CsvTable): void {
  const blob = new Blob([toCsv(table.headers, table.rows)], {
    type: 'text/csv;charset=utf-8',
  });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = filename;
  anchor.click();
  URL.revokeObjectURL(url);
}

function areaPath(intervals: readonly TimelineStackInterval[]): string {
  if (intervals.length === 0) return '';
  const upper = intervals
    .map((interval, index) => `${index === 0 ? 'M' : 'L'} ${interval.x} ${interval.y1}`)
    .join(' ');
  const lower = [...intervals]
    .reverse()
    .map((interval) => `L ${interval.x} ${interval.y0}`)
    .join(' ');
  return `${upper} ${lower} Z`;
}

/**
 * Themes taken from the user's own SKOS vocabulary: which concepts occur in the indexed
 * documents, how widely, and in which documents in particular.
 */
export const VocabularyThemesPanel: FactoryComponent<VocabularyThemesAttrs> = () => {
  let vocabularies: readonly SemanticVocabulary[] | undefined;
  let vocabularyId = '';
  let result: VocabularyThemes | undefined;
  let analysis: ConceptAnalysis | undefined;
  let analysisLoaded = false;
  let analysisFilters: AnalysisFilters = {};
  let analysisFocus: AnalysisFocus | undefined;
  let matrixSort: 'total' | 'concept' = 'total';
  let brush: BrushState | undefined;
  let busy = false;
  let error: string | undefined;
  let selectedUri: string | undefined;
  let expanded = new Set<string>();
  let analysedScope: string | undefined;
  let generation = 0;
  let map: ReturnType<typeof conceptMap> | undefined;
  let mapGroup: number | undefined;
  let hovered: ConceptMapPoint | undefined;

  async function analyse(attrs: VocabularyThemesAttrs): Promise<void> {
    if (vocabularyId.length === 0 || attrs.scope === undefined) return;
    const current = ++generation;
    busy = true;
    error = undefined;
    analysedScope = scopeSignature(attrs.scope);
    analysis = undefined;
    analysisLoaded = false;
    analysisFilters = {};
    analysisFocus = undefined;
    brush = undefined;
    m.redraw();
    try {
      const response = await attrs.client.analyzeVocabularyThemes({
        scope: attrs.scope,
        vocabularyId,
      });
      if (current !== generation) return;
      result = response.themes ?? undefined;
      selectedUri = undefined;
      mapGroup = undefined;
      hovered = undefined;
      map = result === undefined ? undefined : conceptMap(result.concepts, result.mapPoints);
      expanded = new Set(
        result?.concepts.filter((c) => c.broader.length === 0).map((c) => c.conceptUri),
      );
      // Keep the existing tree/map useful while the second, more detailed request runs.
      m.redraw();
      try {
        const analysisResponse = await attrs.client.analyzeConceptAnalysis(
          analysisRequest(attrs.scope, vocabularyId, analysisFilters),
        );
        if (current !== generation) return;
        analysis = analysisResponse.analysis ?? undefined;
        analysisLoaded = true;
      } catch (cause) {
        if (current !== generation) return;
        analysis = undefined;
        analysisLoaded = false;
        error = errorText(cause, t('themes', 'analysisFailed'));
      }
    } catch (cause) {
      if (current !== generation) return;
      result = undefined;
      analysis = undefined;
      analysisLoaded = false;
      map = undefined;
      error = errorText(cause, t('themes', 'vocabularyFailed'));
    } finally {
      if (current === generation) busy = false;
      m.redraw();
    }
  }

  /** Refetch only the detailed analysis, retaining the already loaded themes and generation guard. */
  async function refreshAnalysis(
    attrs: VocabularyThemesAttrs,
    patch: AnalysisFilters = {},
  ): Promise<void> {
    if (vocabularyId.length === 0 || attrs.scope === undefined) return;
    analysisFilters = { ...analysisFilters, ...patch };
    const current = ++generation;
    busy = true;
    error = undefined;
    brush = undefined;
    m.redraw();
    try {
      const response = await attrs.client.analyzeConceptAnalysis(
        analysisRequest(attrs.scope, vocabularyId, analysisFilters),
      );
      if (current !== generation) return;
      analysis = response.analysis ?? undefined;
      analysisLoaded = true;
    } catch (cause) {
      if (current !== generation) return;
      error = errorText(cause, t('themes', 'analysisFailed'));
    } finally {
      if (current === generation) busy = false;
      m.redraw();
    }
  }

  async function load(attrs: VocabularyThemesAttrs): Promise<void> {
    try {
      vocabularies = await attrs.client.listSemanticVocabularies();
    } catch (cause) {
      vocabularies = [];
      error = errorText(cause, t('themes', 'vocabularyFailed'));
    }
    vocabularyId = vocabularies[0]?.id ?? '';
    m.redraw();
    await analyse(attrs);
  }

  function row(
    node: ConceptNode,
    depth: number,
    total: number,
    attrs: VocabularyThemesAttrs,
  ): Vnode {
    const { concept } = node;
    const open = expanded.has(concept.conceptUri);
    const percent = documentSharePercent(concept.documentCount, total);
    return m('li.fm-vocab-concept', { key: `${depth}:${concept.conceptUri}` }, [
      m(
        '.fm-vocab-row',
        {
          class: concept.conceptUri === selectedUri ? 'is-selected' : '',
          style: { paddingInlineStart: `${depth * 18}px` },
        },
        [
          node.children.length > 0
            ? m(
                'button.fm-vocab-toggle',
                {
                  type: 'button',
                  'aria-expanded': String(open),
                  'aria-label': concept.label,
                  onclick: () => {
                    if (open) expanded.delete(concept.conceptUri);
                    else expanded.add(concept.conceptUri);
                  },
                },
                open ? '▾' : '▸',
              )
            : m('span.fm-vocab-toggle-spacer'),
          m(
            'button.fm-vocab-label',
            {
              type: 'button',
              disabled: concept.chunkCount === 0,
              onclick: () => {
                selectedUri = concept.conceptUri;
                analysisFocus = undefined;
              },
            },
            concept.label,
          ),
          m('span.fm-vocab-bar', { 'aria-hidden': 'true' }, [
            m('span.fm-vocab-bar-fill', { style: { width: `${percent}%` } }),
          ]),
          m(
            'span.fm-themes-muted.fm-vocab-count',
            concept.documentCount === 0
              ? t('themes', 'conceptNoMatch')
              : t('themes', 'conceptDocuments', { count: concept.documentCount, percent }),
          ),
        ],
      ),
      open && node.children.length > 0
        ? m(
            'ul.fm-vocab-children',
            node.children.map((child) => row(child, depth + 1, total, attrs)),
          )
        : undefined,
    ]);
  }

  function mapView(
    current: VocabularyThemes,
    placed: { readonly points: ConceptMapPoint[]; readonly groups: ConceptGroup[] },
  ): Vnode {
    const labelOf = (uri: string | undefined): string | undefined =>
      current.concepts.find((concept) => concept.conceptUri === uri)?.label;
    return m('section.fm-vocab-map', [
      m('h4', t('themes', 'vocabularyMapHeading')),
      m(Scatter, {
        points: placed.points,
        selected: mapGroup,
        hovered,
        onHover: (point) => {
          hovered = point;
        },
        onPick: (point) => {
          mapGroup = point.theme ?? undefined;
          if (point.conceptUri !== undefined) {
            selectedUri = point.conceptUri;
            analysisFocus = undefined;
          }
        },
      }),
      m(
        'ul.fm-vocab-legend',
        placed.groups.map((group) =>
          m('li', { key: group.concept.conceptUri }, [
            m(
              'button.fm-vocab-legend-item',
              {
                type: 'button',
                'aria-pressed': String(mapGroup === group.index),
                onclick: () => {
                  mapGroup = mapGroup === group.index ? undefined : group.index;
                },
              },
              [
                m('span.fm-vocab-swatch', {
                  style: { background: themeColour(group.index) },
                  'aria-hidden': 'true',
                }),
                `${group.concept.label} (${group.pointCount})`,
              ],
            ),
          ]),
        ),
      ),
      m(
        'p.fm-themes-hover',
        { role: 'status' },
        hovered === undefined
          ? undefined
          : [
              m('strong', labelOf(hovered.conceptUri) ?? t('themes', 'vocabularyMapUnmatched')),
              ` — ${hovered.passage.excerpt}`,
            ],
      ),
      m(
        'p.fm-themes-muted',
        t('themes', current.mapSampled ? 'vocabularyMapLabelSampled' : 'vocabularyMapLabel', {
          points: placed.points.length,
        }),
      ),
    ]);
  }

  function details(concept: VocabularyConceptTheme, attrs: VocabularyThemesAttrs): Vnode {
    return m('section.fm-vocab-details', [
      m('h4', concept.label),
      m(
        'p.fm-themes-muted',
        t('themes', 'conceptDetail', {
          documents: concept.documentCount,
          chunks: concept.chunkCount,
          confidence: Math.round(concept.maxConfidence * 100),
        }),
      ),
      concept.sourceIds.length === 0
        ? undefined
        : m(
            'button.btn-flat.fm-themes-action',
            {
              type: 'button',
              onclick: () => attrs.onSearchSources(concept.sourceIds, `${concept.label} `),
            },
            t('themes', 'searchConcept'),
          ),
      concept.sourcesTruncated
        ? m(
            'p.fm-themes-muted',
            t('themes', 'conceptTruncated', { count: concept.sourceIds.length }),
          )
        : undefined,
      m(
        'ul.fm-themes-passages',
        concept.passages.map((hit) =>
          attrs.renderPassage(hit.passage, (message) => {
            error = message;
          }),
        ),
      ),
    ]);
  }

  function analysisPassagesView(attrs: VocabularyThemesAttrs): Vnode | undefined {
    if (analysis === undefined || analysisFocus === undefined) return undefined;
    const allowed = analysisFocus.conceptUris;
    const allowedSources = analysisFocus.sourceIds;
    const passages = analysis.passages.filter(
      (hit) =>
        (allowed === undefined || allowed.includes(hit.conceptUri)) &&
        (allowedSources === undefined || allowedSources.includes(hit.passage.sourceId)),
    );
    if (analysisFilters.weightBy !== undefined) {
      passages.sort((left, right) => {
        const leftValue = left.facetValue ?? Number.NEGATIVE_INFINITY;
        const rightValue = right.facetValue ?? Number.NEGATIVE_INFINITY;
        if (leftValue === rightValue) return 0;
        return leftValue > rightValue ? -1 : 1;
      });
    }
    return m('section.fm-vocab-details.fm-vocab-analysis-passages', [
      m('h4', analysisFocus.label),
      passages.length === 0
        ? m('p.fm-themes-muted', t('themes', 'analysisPassagesEmpty'))
        : m(
            'ul.fm-themes-passages.fm-vocab-analysis-passages-list',
            passages.map((hit) =>
              attrs.renderPassage(hit.passage, (message) => {
                error = message;
              }),
            ),
          ),
    ]);
  }

  function analysisPanel(title: string, body: Vnode, filename: string, table: CsvTable): Vnode {
    return m('section.fm-vocab-analysis-panel', [
      m('.fm-vocab-analysis-panel-header', [
        m('h4', title),
        m(
          'button.btn-flat.fm-vocab-analysis-export',
          {
            type: 'button',
            onclick: () => downloadCsv(filename, table),
          },
          t('themes', 'analysisExportCsv'),
        ),
      ]),
      body,
    ]);
  }

  function clearDateFilter(attrs: VocabularyThemesAttrs): Vnode | undefined {
    if (analysisFilters.dateFromMs === undefined && analysisFilters.dateToMs === undefined)
      return undefined;
    return m(
      'button.btn-flat.fm-vocab-analysis-clear',
      {
        type: 'button',
        onclick: () => {
          analysisFocus = { label: t('themes', 'analysisPassages') };
          void refreshAnalysis(attrs, { dateFromMs: undefined, dateToMs: undefined });
        },
      },
      t('themes', 'analysisClearDate'),
    );
  }

  function timelinePanel(attrs: VocabularyThemesAttrs, current: ConceptAnalysis): Vnode {
    if (current.timeline.length === 0) {
      return analysisPanel(
        t('themes', 'analysisTimeline'),
        m('.fm-vocab-analysis-timeline', [
          m('p.fm-themes-muted', t('themes', 'analysisTimelineEmpty')),
          clearDateFilter(attrs),
        ]),
        'concept-timeline.csv',
        timelineCsv(current),
      );
    }
    const geometryInput =
      analysisFilters.weightBy === undefined
        ? current.timeline
        : current.timeline.map((point) => ({
            ...point,
            series: point.series.map((series) => ({ ...series, count: series.weighted })),
          }));
    const geometry = timelineGeometry(
      geometryInput,
      TIMELINE_WIDTH,
      TIMELINE_HEIGHT,
      TIMELINE_PADDING,
    );
    const dateAt = (event: PointerEvent): number => {
      const svg = event.currentTarget as SVGSVGElement;
      const bounds = svg.getBoundingClientRect();
      const x =
        bounds.width > 0
          ? ((event.clientX - bounds.left) / bounds.width) * TIMELINE_WIDTH
          : event.clientX;
      let nearest = current.timeline[0];
      let distance = Number.POSITIVE_INFINITY;
      for (const point of current.timeline) {
        const candidate = Math.abs(geometry.xScale(point.bucketStartMs) - x);
        if (candidate < distance) {
          nearest = point;
          distance = candidate;
        }
      }
      return nearest?.bucketStartMs ?? 0;
    };
    const beginBrush = (event: PointerEvent): void => {
      event.preventDefault();
      const startMs = dateAt(event);
      brush = { startMs, currentMs: startMs, startClientX: event.clientX };
      const svg = event.currentTarget as SVGSVGElement;
      if (typeof svg.setPointerCapture === 'function') svg.setPointerCapture(event.pointerId);
    };
    const moveBrush = (event: PointerEvent): void => {
      if (brush === undefined) return;
      brush.currentMs = dateAt(event);
    };
    const endBrush = (event: PointerEvent): void => {
      if (brush === undefined) return;
      const start = brush;
      const endMs = dateAt(event);
      const moved = Math.abs(event.clientX - start.startClientX) > 2 || endMs !== start.startMs;
      brush = undefined;
      if (!moved) return;
      analysisFocus = { label: t('themes', 'analysisPassages') };
      void refreshAnalysis(attrs, {
        dateFromMs: Math.min(start.startMs, endMs),
        dateToMs: Math.max(start.startMs, endMs),
      });
    };
    const labelIndexes = [
      ...new Set([0, Math.floor((current.timeline.length - 1) / 2), current.timeline.length - 1]),
    ];
    const hasDateFilter =
      analysisFilters.dateFromMs !== undefined || analysisFilters.dateToMs !== undefined;
    return analysisPanel(
      t('themes', 'analysisTimeline'),
      m('.fm-vocab-analysis-timeline', [
        m('p.fm-vocab-analysis-note', t('themes', 'analysisTimelineHint')),
        m(
          'svg.fm-vocab-analysis-timeline-svg',
          {
            viewBox: `0 0 ${TIMELINE_WIDTH} ${TIMELINE_HEIGHT}`,
            role: 'img',
            'aria-label': t('themes', 'analysisTimelineHint'),
            onpointerdown: beginBrush,
            onpointermove: moveBrush,
            onpointerup: endBrush,
            onpointercancel: () => {
              brush = undefined;
            },
          },
          [
            geometry.series.map((series, seriesIndex) =>
              m(
                'path.fm-vocab-analysis-timeline-area',
                {
                  'data-concept-uri': series.conceptUri,
                  d: areaPath(series.intervals),
                  fill: themeColour(seriesIndex),
                  'fill-opacity': '0.78',
                },
                m(
                  'title',
                  `${series.label}: ${series.intervals
                    .map((interval) => {
                      const value =
                        analysisFilters.weightBy === undefined ? interval.count : interval.weighted;
                      return `${bucketLabel(
                        interval.bucketStartMs,
                        current.timelineGranularity,
                      )} ${numberText(value)}`;
                    })
                    .join(' · ')}`,
                ),
              ),
            ),
            brush === undefined
              ? undefined
              : m('rect.fm-vocab-analysis-brush', {
                  x: geometry.xScale(Math.min(brush.startMs, brush.currentMs)),
                  y: 0,
                  width: Math.max(
                    1,
                    Math.abs(geometry.xScale(brush.currentMs) - geometry.xScale(brush.startMs)),
                  ),
                  height: TIMELINE_HEIGHT,
                  'pointer-events': 'none',
                }),
            m(
              'text.fm-vocab-analysis-timeline-axis',
              { x: 4, y: 12 },
              numberText(geometry.maxTotal),
            ),
            labelIndexes.map((index) => {
              const point = current.timeline[index];
              if (point === undefined) return undefined;
              return m(
                'text.fm-vocab-analysis-timeline-axis',
                {
                  x: geometry.xScale(point.bucketStartMs),
                  y: TIMELINE_HEIGHT - 4,
                  'text-anchor':
                    index === 0
                      ? 'start'
                      : index === current.timeline.length - 1
                        ? 'end'
                        : 'middle',
                },
                bucketLabel(point.bucketStartMs, current.timelineGranularity),
              );
            }),
          ],
        ),
        m(
          'ul.fm-vocab-analysis-legend',
          geometry.series.map((series, seriesIndex) => {
            const weighted = current.timeline.reduce(
              (total, point) =>
                total +
                (point.series.find((candidate) => candidate.conceptUri === series.conceptUri)
                  ?.weighted ?? 0),
              0,
            );
            return m('li', { key: series.conceptUri }, [
              m('span.fm-vocab-analysis-swatch', {
                style: { background: themeColour(seriesIndex) },
                'aria-hidden': 'true',
              }),
              `${series.label}${analysisFilters.weightBy === undefined ? '' : ` (${numberText(weighted)})`}`,
            ]);
          }),
        ),
        analysisFilters.weightBy === undefined
          ? undefined
          : m('.fm-vocab-analysis-weighted', [
              m(
                'p.fm-vocab-analysis-note',
                t('themes', 'analysisWeightedBy', { facet: analysisFilters.weightBy }),
              ),
              m(
                'ul.fm-vocab-analysis-weighted-values',
                current.timeline.map((point) =>
                  m(
                    'li',
                    { key: point.bucketStartMs },
                    `${bucketLabel(point.bucketStartMs, current.timelineGranularity)}: ${point.series
                      .map((series) => `${series.label} ${numberText(series.weighted)}`)
                      .join(' · ')}`,
                  ),
                ),
              ),
            ]),
        hasDateFilter
          ? m('p.fm-vocab-analysis-note', [
              `${bucketLabel(
                analysisFilters.dateFromMs ?? current.timeline[0]?.bucketStartMs ?? 0,
                current.timelineGranularity,
              )} – ${bucketLabel(
                analysisFilters.dateToMs ?? current.timeline.at(-1)?.bucketStartMs ?? 0,
                current.timelineGranularity,
              )}`,
              ' ',
              clearDateFilter(attrs),
            ])
          : undefined,
      ]),
      'concept-timeline.csv',
      timelineCsv(current),
    );
  }

  function matrixPanel(attrs: VocabularyThemesAttrs, current: ConceptAnalysis): Vnode {
    const observed = current.matrix.cells;
    const sourceIds = [
      ...new Set([...current.matrix.sources, ...observed.map((cell) => cell.sourceId)]),
    ];
    const conceptUris = [
      ...new Set([...current.matrix.concepts, ...observed.map((cell) => cell.conceptUri)]),
    ];
    const sourceTitle = (sourceId: string): string =>
      observed.find((cell) => cell.sourceId === sourceId)?.title ?? sourceId;
    const conceptLabel = (conceptUri: string): string =>
      observed.find((cell) => cell.conceptUri === conceptUri)?.label ?? conceptUri;
    const allCells: ConceptAnalysisSourceCell[] = sourceIds.flatMap((sourceId) =>
      conceptUris.map((conceptUri) => {
        const existing = observed.find(
          (cell) => cell.sourceId === sourceId && cell.conceptUri === conceptUri,
        );
        return (
          existing ?? {
            sourceId,
            conceptUri,
            title: sourceTitle(sourceId),
            label: conceptLabel(conceptUri),
            count: 0,
            share: 0,
            weighted: 0,
          }
        );
      }),
    );
    const displayedValue = (cell: ConceptAnalysisSourceCell): number =>
      analysisFilters.weightBy === undefined ? cell.count : cell.weighted;
    const totalFor = (key: 'sourceId' | 'conceptUri', value: string): number =>
      allCells
        .filter((cell) => cell[key] === value)
        .reduce((total, cell) => total + displayedValue(cell), 0);
    const sources = [...sourceIds].sort((left, right) =>
      matrixSort === 'total'
        ? totalFor('sourceId', right) - totalFor('sourceId', left) ||
          sourceTitle(left).localeCompare(sourceTitle(right))
        : sourceTitle(left).localeCompare(sourceTitle(right)),
    );
    const concepts = [...conceptUris].sort((left, right) =>
      matrixSort === 'total'
        ? totalFor('conceptUri', right) - totalFor('conceptUri', left) ||
          conceptLabel(left).localeCompare(conceptLabel(right))
        : conceptLabel(left).localeCompare(conceptLabel(right)),
    );
    const cells = sources.flatMap((sourceId) =>
      concepts.map((conceptUri) =>
        allCells.find((cell) => cell.sourceId === sourceId && cell.conceptUri === conceptUri),
      ),
    );
    const exportAnalysis: ConceptAnalysis = {
      ...current,
      matrix: {
        ...current.matrix,
        cells: cells.filter((cell): cell is ConceptAnalysisSourceCell => cell !== undefined),
      },
    };
    const body =
      observed.length === 0 || sources.length === 0 || concepts.length === 0
        ? m('p.fm-themes-muted', t('themes', 'analysisMatrixEmpty'))
        : m('.fm-vocab-analysis-matrix-wrap', [
            m('label.fm-vocab-analysis-sort', [
              m('span', t('themes', 'analysisSortLabel')),
              m(
                'select',
                {
                  value: matrixSort,
                  onchange: (event: Event) => {
                    matrixSort = (event.target as HTMLSelectElement).value as 'total' | 'concept';
                  },
                },
                [
                  m('option', { value: 'total' }, t('themes', 'analysisSortTotal')),
                  m('option', { value: 'concept' }, t('themes', 'analysisSortConcept')),
                ],
              ),
            ]),
            m('table.fm-vocab-analysis-matrix', [
              m(
                'thead',
                m('tr', [
                  m('th', { key: 'source' }, t('themes', 'analysisSource')),
                  ...concepts.map((conceptUri) =>
                    m('th', { key: conceptUri, scope: 'col' }, conceptLabel(conceptUri)),
                  ),
                ]),
              ),
              m(
                'tbody',
                sources.map((sourceId) =>
                  m('tr', { key: sourceId }, [
                    m('th', { key: 'source', scope: 'row' }, sourceTitle(sourceId)),
                    ...concepts.map((conceptUri) => {
                      const cell = allCells.find(
                        (candidate) =>
                          candidate.sourceId === sourceId && candidate.conceptUri === conceptUri,
                      );
                      if (cell === undefined) return m('td', { key: conceptUri });
                      const label = t('themes', 'analysisCellLabel', {
                        source: sourceTitle(sourceId),
                        concept: conceptLabel(conceptUri),
                        count: numberText(displayedValue(cell)),
                        share: shareText(cell.share),
                      });
                      return m('td', { key: conceptUri }, [
                        m(
                          'button.fm-vocab-analysis-matrix-cell',
                          {
                            type: 'button',
                            'data-source-id': cell.sourceId,
                            'data-concept-uri': cell.conceptUri,
                            style: { background: heatColour(cell.share) },
                            title: label,
                            'aria-label': label,
                            onclick: () => {
                              analysisFocus = {
                                conceptUris: [cell.conceptUri],
                                sourceIds: [cell.sourceId],
                                label: cell.label,
                              };
                              selectedUri = cell.conceptUri;
                              void refreshAnalysis(attrs, {
                                sourceIds: [cell.sourceId],
                                concepts: [cell.conceptUri],
                              });
                            },
                          },
                          numberText(displayedValue(cell)),
                        ),
                      ]);
                    }),
                  ]),
                ),
              ),
            ]),
          ]);
    return analysisPanel(
      t('themes', 'analysisMatrix'),
      body,
      'concept-sources.csv',
      matrixCsv(exportAnalysis),
    );
  }

  function reachPanel(_attrs: VocabularyThemesAttrs, current: ConceptAnalysis): Vnode {
    const facets = current.numericFacets;
    const body =
      facets.length === 0
        ? m('p.fm-themes-muted', t('themes', 'analysisReachNone'))
        : m('label.fm-vocab-analysis-reach', [
            m('span', t('themes', 'analysisReachLabel')),
            m(
              'select',
              {
                value: analysisFilters.weightBy ?? '',
                onchange: (event: Event) => {
                  const weightBy = (event.target as HTMLSelectElement).value;
                  analysisFocus = { label: t('themes', 'analysisPassages') };
                  void refreshAnalysis(_attrs, { weightBy: weightBy || undefined });
                },
              },
              [
                m('option', { value: '', key: 'unweighted' }, t('themes', 'analysisReachAll')),
                ...facets.map((facet) => m('option', { value: facet, key: facet }, facet)),
              ],
            ),
          ]);
    return analysisPanel(t('themes', 'analysisReach'), body, 'concept-reach.csv', {
      headers: ['numericFacet'],
      rows: facets.map((facet) => [facet]),
    });
  }

  function cooccurrencePanel(attrs: VocabularyThemesAttrs, current: ConceptAnalysis): Vnode {
    const edges = current.edges.slice(0, MAX_COOCCURRENCE_EDGES);
    const chooseEdge = (edge: ConceptAnalysisCooccurrenceEdge): void => {
      analysisFocus = {
        conceptUris: [edge.conceptA, edge.conceptB],
        label: `${edge.conceptALabel} + ${edge.conceptBLabel}`,
      };
      selectedUri = edge.conceptA;
      void refreshAnalysis(attrs, {
        concepts: [edge.conceptA, edge.conceptB],
        sourceIds: undefined,
      });
    };
    const edgeLabel = (edge: ConceptAnalysisCooccurrenceEdge): string =>
      t('themes', 'analysisEdgeLabel', {
        conceptA: edge.conceptALabel,
        conceptB: edge.conceptBLabel,
        count: numberText(edge.count),
        lift: numberText(edge.lift),
      });
    const nodes = [...new Set(edges.flatMap((edge) => [edge.conceptA, edge.conceptB]))].sort();
    const labels = new Map<string, string>();
    for (const edge of edges) {
      labels.set(edge.conceptA, edge.conceptALabel);
      labels.set(edge.conceptB, edge.conceptBLabel);
    }
    const positions = new Map(
      nodes.map((uri, index) => {
        const angle = (index / Math.max(1, nodes.length)) * Math.PI * 2 - Math.PI / 2;
        return [uri, { x: 160 + Math.cos(angle) * 78, y: 105 + Math.sin(angle) * 78 }] as const;
      }),
    );
    const graph =
      edges.length === 0
        ? m('p.fm-themes-muted', t('themes', 'analysisCooccurrenceEmpty'))
        : m('.fm-vocab-analysis-cooccurrence', [
            m(
              'svg.fm-vocab-analysis-cooccurrence-graph',
              {
                viewBox: '0 0 320 210',
                role: 'img',
                'aria-label': t('themes', 'analysisCooccurrence'),
              },
              [
                edges.map((edge) => {
                  const from = positions.get(edge.conceptA);
                  const to = positions.get(edge.conceptB);
                  if (from === undefined || to === undefined) return undefined;
                  const label = edgeLabel(edge);
                  return m('g', { key: `${edge.conceptA}:${edge.conceptB}` }, [
                    m('line.fm-vocab-analysis-edge', {
                      x1: from.x,
                      y1: from.y,
                      x2: to.x,
                      y2: to.y,
                      'stroke-width': Math.min(8, 1 + edge.count / 2),
                      'data-concept-a': edge.conceptA,
                      'data-concept-b': edge.conceptB,
                      onclick: () => chooseEdge(edge),
                      role: 'button',
                      'aria-label': label,
                    }),
                    m(
                      'text.fm-vocab-analysis-edge-lift',
                      {
                        x: (from.x + to.x) / 2,
                        y: (from.y + to.y) / 2 - 4,
                        'text-anchor': 'middle',
                      },
                      t('themes', 'analysisLift', { lift: numberText(edge.lift) }),
                    ),
                    m('title', label),
                  ]);
                }),
                nodes.map((uri, index) => {
                  const position = positions.get(uri);
                  if (position === undefined) return undefined;
                  return m('g.fm-vocab-analysis-node', { key: uri }, [
                    m('circle', { cx: position.x, cy: position.y, r: 5 }),
                    m(
                      'text',
                      {
                        x: position.x,
                        y: position.y + (index % 2 === 0 ? -10 : 18),
                        'text-anchor': 'middle',
                      },
                      labels.get(uri) ?? uri,
                    ),
                  ]);
                }),
              ],
            ),
            m(
              'ul.fm-vocab-analysis-edge-list',
              edges.map((edge) =>
                m('li', { key: `${edge.conceptA}:${edge.conceptB}` }, [
                  m(
                    'button.btn-flat.fm-vocab-analysis-edge-button',
                    {
                      type: 'button',
                      'data-concept-a': edge.conceptA,
                      'data-concept-b': edge.conceptB,
                      onclick: () => chooseEdge(edge),
                    },
                    edgeLabel(edge),
                  ),
                ]),
              ),
            ),
          ]);
    return analysisPanel(
      t('themes', 'analysisCooccurrence'),
      graph,
      'concept-cooccurrence.csv',
      edgesCsv({ ...current, edges }),
    );
  }

  function emergingPanel(current: ConceptAnalysis): Vnode {
    return analysisPanel(
      t('themes', 'analysisEmerging'),
      current.emerging.length === 0
        ? m('p.fm-themes-muted', t('themes', 'analysisEmergingEmpty'))
        : m(
            'ul.fm-vocab-analysis-emerging',
            current.emerging.map((concept) =>
              m('li', { key: concept.conceptUri, 'data-concept-uri': concept.conceptUri }, [
                m('strong', concept.label),
                m(
                  'span.fm-vocab-analysis-emerging-detail',
                  `${bucketLabel(concept.latestBucketStartMs, current.timelineGranularity)} · ${t(
                    'themes',
                    'analysisLatestCount',
                  )}: ${numberText(concept.latestCount)} · ${t(
                    'themes',
                    'analysisBaselineShare',
                  )}: ${shareText(concept.baselineShare)} · ${t('themes', 'analysisRatio')}: ${ratioText(
                    concept.ratio,
                  )}`,
                ),
              ]),
            ),
          ),
      'concept-emerging.csv',
      emergingCsv(current),
    );
  }

  function analysisPanels(attrs: VocabularyThemesAttrs, current: ConceptAnalysis): Vnode {
    return m('.fm-vocab-analysis', [
      m('p.fm-vocab-analysis-note', t('themes', 'analysisActiveAnnotations')),
      analysisFilters.weightBy === undefined
        ? undefined
        : m(
            'p.fm-vocab-analysis-note',
            t('themes', 'analysisWeightedBy', { facet: analysisFilters.weightBy }),
          ),
      timelinePanel(attrs, current),
      matrixPanel(attrs, current),
      reachPanel(attrs, current),
      cooccurrencePanel(attrs, current),
      emergingPanel(current),
    ]);
  }

  return {
    oncreate: ({ attrs }) => void load(attrs),
    onupdate: ({ attrs }) => {
      // The scope changed under us (folders dialog): analyse the new one.
      if (vocabularies !== undefined && scopeSignature(attrs.scope) !== analysedScope && !busy)
        void analyse(attrs);
    },
    onremove: () => {
      generation += 1;
    },
    view: ({ attrs }) => {
      if (vocabularies === undefined)
        return m('.fm-vocab', m('p.fm-themes-muted', t('themes', 'analyzing')));
      if (vocabularies.length === 0)
        return m(
          '.fm-vocab',
          m('p.fm-themes-notice', { role: 'status' }, t('themes', 'vocabularyNone')),
        );
      const tree = result === undefined ? [] : buildConceptTree(result.concepts);
      const selected = result?.concepts.find((concept) => concept.conceptUri === selectedUri);
      return m('.fm-vocab', [
        m('label.fm-vocab-select', [
          m('span', t('themes', 'vocabularyLabel')),
          m(
            'select',
            {
              value: vocabularyId,
              disabled: busy,
              onchange: (event: Event) => {
                vocabularyId = (event.target as HTMLSelectElement).value;
                void analyse(attrs);
              },
            },
            vocabularies.map((vocabulary) =>
              m('option', { value: vocabulary.id, key: vocabulary.id }, vocabulary.name),
            ),
          ),
        ]),
        busy
          ? m(
              'p.fm-themes-muted',
              { role: 'status', 'aria-busy': 'true' },
              t('themes', 'vocabularyAnalyzing'),
            )
          : undefined,
        error === undefined ? undefined : m('p.fm-themes-error', { role: 'alert' }, error),
        result === undefined
          ? undefined
          : [
              m(
                'p.fm-themes-muted',
                t('themes', 'vocabularySummary', {
                  matched: result.matchedDocumentCount,
                  documents: result.documentCount,
                  chunks: result.matchedChunkCount,
                }),
              ),
              !result.labelled
                ? m('p.fm-themes-notice', { role: 'status' }, t('themes', 'vocabularyUnlabelled'))
                : !hasMatches(result.concepts)
                  ? m('p.fm-themes-notice', { role: 'status' }, t('themes', 'vocabularyNoMatches'))
                  : undefined,
              map === undefined || map.points.length === 0 || !result.labelled
                ? undefined
                : mapView(result, map),
              m('.fm-vocab-layout', [
                m(
                  'ul.fm-vocab-tree',
                  tree.map((node) => row(node, 0, result?.documentCount ?? 0, attrs)),
                ),
                m('.fm-vocab-details-column', [
                  selected === undefined || analysisFocus !== undefined
                    ? undefined
                    : details(selected, attrs),
                  analysisPassagesView(attrs),
                ]),
              ]),
              analysis === undefined
                ? analysisLoaded && error === undefined
                  ? m('p.fm-vocab-analysis-note', t('themes', 'analysisUnavailable'))
                  : undefined
                : analysisPanels(attrs, analysis),
            ],
      ]);
    },
  };
};
