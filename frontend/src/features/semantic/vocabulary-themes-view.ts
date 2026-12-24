import m, { type FactoryComponent, type Vnode } from 'mithril';
import type { SemanticClient } from '../../api/client/semantic-client.ts';
import { t } from '../../i18n';
import type {
  CorpusThemeOutcome,
  RagScope,
  SemanticVocabulary,
  ThemePassage,
  VocabularyConceptTheme,
  VocabularyThemes,
} from '../../models';
import {
  EMPTY_FACET_FILTER_DRAFT,
  type FacetFilter,
  type FacetFilterDraft,
  withFacetFilters,
} from './facet-filters';
import { FacetFiltersView } from './facet-filters-view';
import { createScatter } from './scatter';
import { themeColour } from './themes-model';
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
  /** Controlled filter state shared with the parent across mode remounts. */
  readonly appliedFilters?: readonly FacetFilter[];
  readonly filterDraft?: FacetFilterDraft;
  readonly onFiltersApply?: (filters: FacetFilter[]) => void;
  readonly onFilterDraftChange?: (draft: FacetFilterDraft) => void;
}

/**
 * What makes two scopes the same analysis. The parent builds a fresh scope object on every
 * redraw, so identity would restart the analysis each time the view repaints.
 */
function scopeSignature(scope: RagScope | undefined): string | undefined {
  return scope === undefined ? undefined : JSON.stringify(scope);
}

const Scatter = createScatter<ConceptMapPoint>();

function errorText(cause: unknown, fallback: string): string {
  return cause instanceof Error && cause.message.length > 0 ? cause.message : fallback;
}

function outcomeText(outcome: CorpusThemeOutcome | undefined): string | undefined {
  switch (outcome) {
    case 'noContent':
      return t('themes', 'outcomeNoContent');
    case 'insufficientContent':
      return t('themes', 'outcomeInsufficient');
    case 'profileTooWeak':
      // Vocabulary analysis has no model id in its response; use the existing generic failure.
      return t('themes', 'vocabularyFailed');
    case 'ready':
    case undefined:
      return undefined;
  }
}

/**
 * Themes taken from the user's own SKOS vocabulary: which concepts occur in the indexed
 * documents, how widely, and in which documents in particular.
 */
export const VocabularyThemesPanel: FactoryComponent<VocabularyThemesAttrs> = () => {
  let vocabularies: readonly SemanticVocabulary[] | undefined;
  let vocabularyId = '';
  let result: VocabularyThemes | undefined;
  let outcome: CorpusThemeOutcome | undefined;
  let localAppliedFilters: FacetFilter[] = [];
  let localFilterDraft: FacetFilterDraft = EMPTY_FACET_FILTER_DRAFT;
  let busy = false;
  let error: string | undefined;
  let selectedUri: string | undefined;
  let expanded = new Set<string>();
  let analysedScope: string | undefined;
  let analysedFilters: string | undefined;
  let generation = 0;
  let map: ReturnType<typeof conceptMap> | undefined;
  let mapGroup: number | undefined;
  let hovered: ConceptMapPoint | undefined;

  function filtersFor(attrs: VocabularyThemesAttrs): readonly FacetFilter[] {
    return attrs.appliedFilters ?? localAppliedFilters;
  }

  function draftFor(attrs: VocabularyThemesAttrs): FacetFilterDraft {
    return attrs.filterDraft ?? localFilterDraft;
  }

  function changeDraft(attrs: VocabularyThemesAttrs, draft: FacetFilterDraft): void {
    if (attrs.onFilterDraftChange === undefined) localFilterDraft = draft;
    else attrs.onFilterDraftChange(draft);
  }

  function applyFilters(attrs: VocabularyThemesAttrs, filters: FacetFilter[]): void {
    if (attrs.onFiltersApply === undefined) localAppliedFilters = filters;
    else attrs.onFiltersApply(filters);
  }

  async function analyse(
    attrs: VocabularyThemesAttrs,
    filters: readonly FacetFilter[] = filtersFor(attrs),
  ): Promise<void> {
    if (vocabularyId.length === 0 || attrs.scope === undefined) return;
    const current = ++generation;
    busy = true;
    error = undefined;
    outcome = undefined;
    // A result belongs to one analysis generation. Do not leave its map, selection or source IDs
    // actionable while the replacement filtered analysis is still in flight.
    result = undefined;
    map = undefined;
    selectedUri = undefined;
    mapGroup = undefined;
    hovered = undefined;
    expanded = new Set();
    analysedScope = scopeSignature(attrs.scope);
    analysedFilters = JSON.stringify(filters);
    m.redraw();
    try {
      const response = await attrs.client.analyzeVocabularyThemes(
        withFacetFilters(
          {
            scope: attrs.scope,
            vocabularyId,
          },
          filters,
        ),
      );
      if (current !== generation) return;
      outcome = response.outcome;
      result = response.outcome === 'ready' ? (response.themes ?? undefined) : undefined;
      selectedUri = undefined;
      mapGroup = undefined;
      hovered = undefined;
      map = result === undefined ? undefined : conceptMap(result.concepts, result.mapPoints);
      expanded = new Set(
        result?.concepts.filter((c) => c.broader.length === 0).map((c) => c.conceptUri),
      );
    } catch (cause) {
      if (current !== generation) return;
      outcome = undefined;
      result = undefined;
      map = undefined;
      error = errorText(cause, t('themes', 'vocabularyFailed'));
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
          if (point.conceptUri !== undefined) selectedUri = point.conceptUri;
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
        t(
          'themes',
          current.mapSampled || current.mapPointsTruncated
            ? 'vocabularyMapLabelSampled'
            : 'vocabularyMapLabel',
          { points: placed.points.length },
        ),
      ),
    ]);
  }

  function details(concept: VocabularyConceptTheme, attrs: VocabularyThemesAttrs): Vnode {
    const sourceResult = result;
    const sourceGeneration = generation;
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
              disabled: busy || result !== sourceResult,
              onclick: () => {
                // A queued click from an old details view must not search its captured IDs after
                // a filter, vocabulary or scope generation has changed.
                if (busy || generation !== sourceGeneration || result !== sourceResult) return;
                attrs.onSearchSources(concept.sourceIds, `${concept.label} `);
              },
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

  return {
    oncreate: ({ attrs }) => void load(attrs),
    onupdate: ({ attrs }) => {
      // The scope or controlled filters changed under us (folders dialog or parent state).
      const filtersChanged =
        analysedFilters !== undefined && JSON.stringify(filtersFor(attrs)) !== analysedFilters;
      if (
        vocabularies !== undefined &&
        !busy &&
        (scopeSignature(attrs.scope) !== analysedScope || filtersChanged)
      )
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
      const outcomeMessage = outcomeText(outcome);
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
        m(FacetFiltersView, {
          busy,
          draft: draftFor(attrs),
          onDraftChange: (draft) => changeDraft(attrs, draft),
          onApply: (filters) => {
            applyFilters(attrs, filters);
            // The parent may not have redrawn its controlled props yet; analyse the applied
            // values directly so this request cannot fall back to the previous filter set.
            void analyse(attrs, filters);
          },
        }),
        busy
          ? m(
              'p.fm-themes-muted',
              { role: 'status', 'aria-busy': 'true' },
              t('themes', 'vocabularyAnalyzing'),
            )
          : undefined,
        error === undefined ? undefined : m('p.fm-themes-error', { role: 'alert' }, error),
        outcomeMessage === undefined
          ? undefined
          : m('p.fm-themes-notice', { role: 'status' }, outcomeMessage),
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
              result.responseTruncated === true
                ? m('p.fm-themes-notice', { role: 'status' }, t('themes', 'responseTruncated'))
                : undefined,
              !result.labelled
                ? m('p.fm-themes-notice', { role: 'status' }, t('themes', 'vocabularyUnlabelled'))
                : !hasMatches(result.concepts) && result.responseTruncated !== true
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
                selected === undefined ? undefined : details(selected, attrs),
              ]),
            ],
      ]);
    },
  };
};
