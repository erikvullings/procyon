import m, { type FactoryComponent, type Vnode } from 'mithril';
import type { SemanticClient } from '../../api/client/semantic-client.ts';
import { createSortableTable } from '../../components/sortable-table';
import { type MapOrList, viewToggle } from '../../components/view-toggle';
import { t } from '../../i18n';
import type {
  AnalystDecisionKind,
  ConceptAnalysisRequest,
  ConceptReviewSample,
  CorpusThemeOutcome,
  Period,
  RagScope,
  SemanticVocabulary,
  Stance,
  StanceVerdict,
  ThemePassage,
  VocabularyConceptPassage,
  VocabularyConceptTheme,
  VocabularyThemes,
} from '../../models';
import type { PinContext } from './cases';
import { ConceptAnalysisPanel } from './concept-analysis';
import { ConceptRecordsPanel, type PassageExplanation } from './concept-records';
import {
  EMPTY_FACET_FILTER_DRAFT,
  type FacetFilter,
  type FacetFilterDraft,
  withFacetFilters,
} from './facet-filters';
import { FacetFiltersView } from './facet-filters-view';
import { createLabellingJobs, type LabellingJobs } from './labelling-jobs';
import { createScatter } from './scatter';
import { filterByStance, type StanceFilter, StancePanel, stanceFilterSelect } from './stance';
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

/** Identity and actions for a vocabulary-labelled passage row. */
export interface PassageDecisionContext {
  readonly vocabularyId: string;
  readonly conceptUri: string;
  readonly chunkHash: string;
  readonly decision: AnalystDecisionKind | null | undefined;
  readonly concepts: readonly Pick<VocabularyConceptTheme, 'conceptUri' | 'label'>[];
  readonly busy?: boolean;
  readonly onDecision: (decision: AnalystDecisionKind, targetConceptUri?: string) => void;
  /** A model's reading of the passage, shown with a control that replaces it. */
  readonly stance?: StanceVerdict | null | undefined;
  readonly onOverrule?: (stance: Stance) => void;
}

export interface VocabularyThemesAttrs {
  readonly client: SemanticClient;
  /** The scope to analyse; undefined while the host is still resolving it. */
  readonly scope: RagScope | undefined;
  /** One passage row (source link, excerpt), shared with the cluster view. */
  readonly renderPassage: (
    passage: ThemePassage,
    failed: (message: string) => void,
    decision?: PassageDecisionContext,
    explanation?: PassageExplanation,
  ) => Vnode;
  /** Pins a passage to the active case. */
  readonly onPin?: (passage: ThemePassage, context?: PinContext) => void;
  /** The case file panel, given the analysis on screen. */
  readonly renderCases?: (analysis: ConceptAnalysisRequest) => m.Children;
  /** Starts a search limited to the given authorized sources, about the given subject. */
  readonly onSearchSources: (sourceIds: readonly string[], subject: string) => void;
  /** Controlled filter state shared with the parent across mode remounts. */
  readonly appliedFilters?: readonly FacetFilter[];
  readonly filterDraft?: FacetFilterDraft;
  readonly onFiltersApply?: (filters: FacetFilter[]) => void;
  readonly onFilterDraftChange?: (draft: FacetFilterDraft) => void;
  /** The host's labelling jobs; the panel follows its own when none are shared. */
  readonly labellingJobs?: LabellingJobs;
}

/**
 * What makes two scopes the same analysis. The parent builds a fresh scope object on every
 * redraw, so identity would restart the analysis each time the view repaints.
 */
function scopeSignature(scope: RagScope | undefined): string | undefined {
  return scope === undefined ? undefined : JSON.stringify(scope);
}

const Scatter = createScatter<ConceptMapPoint>();
const PointTable = createSortableTable<ConceptMapPoint>();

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
  let reviewSample: ConceptReviewSample | undefined;
  let reviewSampleFor: { readonly vocabularyId: string; readonly conceptUri: string } | undefined;
  let latestAttrs: VocabularyThemesAttrs | undefined;
  let expanded = new Set<string>();
  let analysedScope: string | undefined;
  let analysedFilters: string | undefined;
  let generation = 0;
  let map: ReturnType<typeof conceptMap> | undefined;
  let mapGroup: number | undefined;
  let hovered: ConceptMapPoint | undefined;
  let mapAs: MapOrList = 'map';
  let examplePrompt:
    | { readonly vocabularyId: string; readonly conceptUri: string; readonly count: number }
    | undefined;
  let skippedExamples = 0;
  let conceptMode: 'passages' | 'messages' = 'passages';
  let showAnalysis = false;
  // Brushed on the timeline; narrows the other panels and the message list.
  let period: Period | undefined;
  let stanceFilter: StanceFilter = 'promotes';
  let jobs: LabellingJobs | undefined;
  let unsubscribe: (() => void) | undefined;
  /** Publications seen when the shown labels were read. */
  let labelsSeen = 0;
  const offeredExamples = new Set<string>();
  const declinedExamples = new Set<string>();

  function clearReviewSample(): void {
    reviewSample = undefined;
    reviewSampleFor = undefined;
  }

  /** A fresh seed, which is what asks the backend to replace the stored sample. */
  function newSampleSeed(): string {
    return String(crypto.getRandomValues(new BigUint64Array(1))[0]);
  }

  function selectConcept(uri: string): void {
    if (selectedUri !== uri) clearReviewSample();
    selectedUri = uri;
  }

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
    options: { preserveSelection?: boolean } = {},
  ): Promise<void> {
    const preserveSelection = options.preserveSelection === true;
    if (!preserveSelection) {
      selectedUri = undefined;
      clearReviewSample();
    }
    if (vocabularyId.length === 0 || attrs.scope === undefined) return;
    const previousSelectedUri = selectedUri;
    const previousExpanded = new Set(expanded);
    const current = ++generation;
    busy = true;
    error = undefined;
    outcome = undefined;
    // A result belongs to one analysis generation. Do not leave its map or source IDs actionable
    // while the replacement analysis is still in flight. Triage re-analysis retains tree state.
    result = undefined;
    map = undefined;
    mapGroup = undefined;
    hovered = undefined;
    if (!preserveSelection) expanded = new Set();
    analysedScope = scopeSignature(attrs.scope);
    analysedFilters = JSON.stringify(filters);
    m.redraw();
    try {
      // Read first, so a job that publishes while the themes are read is still noticed.
      await jobs?.refresh();
      if (current !== generation) return;
      labelsSeen = jobs?.jobOf(vocabularyId)?.published ?? 0;
      const response = await attrs.client.analyzeVocabularyThemes(
        withFacetFilters(
          {
            scope: attrs.scope,
            vocabularyId,
            backgroundLabelling: true,
          },
          filters,
        ),
      );
      if (current !== generation) return;
      outcome = response.outcome;
      result = response.outcome === 'ready' ? (response.themes ?? undefined) : undefined;
      const conceptUris = new Set(result?.concepts.map((concept) => concept.conceptUri) ?? []);
      selectedUri =
        preserveSelection &&
        previousSelectedUri !== undefined &&
        conceptUris.has(previousSelectedUri)
          ? previousSelectedUri
          : undefined;
      if (selectedUri === undefined) clearReviewSample();
      mapGroup = undefined;
      hovered = undefined;
      map = result === undefined ? undefined : conceptMap(result.concepts, result.mapPoints);
      expanded = preserveSelection
        ? new Set([...previousExpanded].filter((uri) => conceptUris.has(uri)))
        : new Set(result?.concepts.filter((c) => c.broader.length === 0).map((c) => c.conceptUri));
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
    // The request started a labelling job; follow it.
    if (current === generation) await jobs?.refresh();
  }

  /** Reads the themes again once a job has published newer labels. */
  function followLabels(): void {
    const published = jobs?.jobOf(vocabularyId)?.published ?? 0;
    if (busy || latestAttrs === undefined || published <= labelsSeen) return;
    labelsSeen = published;
    void readVerdictsAgain(latestAttrs);
  }

  function labellingNotice(): Vnode | undefined {
    const job = jobs?.jobOf(vocabularyId);
    if (job === undefined) return undefined;
    if (!job.running)
      return job.error == null
        ? undefined
        : m(
            'p.fm-themes-error',
            { role: 'alert' },
            `${t('themes', 'labellingFailed')} ${job.error}`,
          );
    return m('.fm-themes-notice.fm-labelling-notice', { role: 'status' }, [
      m('span', t('themes', 'labelsUpdating')),
      job.total === 0
        ? undefined
        : m(
            'span.fm-themes-muted',
            t('themes', 'labellingProgress', { done: job.done, total: job.total }),
          ),
      m(
        'button',
        { type: 'button', onclick: () => void jobs?.cancel(job.vocabularyId) },
        t('themes', 'labellingCancel'),
      ),
    ]);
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
                selectConcept(concept.conceptUri);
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

  function pickPoint(point: ConceptMapPoint): void {
    mapGroup = point.theme ?? undefined;
    if (point.conceptUri !== undefined) selectConcept(point.conceptUri);
  }

  function mapView(
    current: VocabularyThemes,
    placed: { readonly points: ConceptMapPoint[]; readonly groups: ConceptGroup[] },
  ): Vnode {
    const labelOf = (uri: string | undefined): string | undefined =>
      current.concepts.find((concept) => concept.conceptUri === uri)?.label;
    return m('section.fm-vocab-map', [
      m('h4', t('themes', 'vocabularyMapHeading')),
      viewToggle(mapAs, (next) => {
        mapAs = next;
        hovered = undefined;
      }),
      mapAs === 'list'
        ? m(PointTable, {
            caption: t('a11y', 'mapPoints'),
            rows: placed.points,
            rowKey: (point) => point.passage.chunkId,
            onActivate: pickPoint,
            columns: [
              {
                id: 'document',
                label: t('a11y', 'document'),
                value: (point) => point.passage.title,
              },
              {
                id: 'concept',
                label: t('a11y', 'concept'),
                value: (point) =>
                  labelOf(point.conceptUri) ?? t('themes', 'vocabularyMapUnmatched'),
              },
              {
                id: 'excerpt',
                label: t('a11y', 'excerpt'),
                value: (point) => point.passage.excerpt,
              },
            ],
          })
        : m(Scatter, {
            points: placed.points,
            selected: mapGroup,
            hovered,
            onHover: (point) => {
              hovered = point;
            },
            onPick: pickPoint,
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

  async function fetchReviewSample(
    attrs: VocabularyThemesAttrs,
    conceptUri: string,
    seed: string | undefined,
    requested: number,
  ): Promise<void> {
    const currentAttrs = latestAttrs ?? attrs;
    if (
      busy ||
      attrs.scope === undefined ||
      scopeSignature(currentAttrs.scope) !== scopeSignature(attrs.scope) ||
      JSON.stringify(filtersFor(currentAttrs)) !== JSON.stringify(filtersFor(attrs))
    ) {
      return;
    }
    const ticket = generation;
    const sourceResult = result;
    const sourceConcept = selectedUri;
    const sourceVocabulary = vocabularyId;
    const sourceScope = scopeSignature(attrs.scope);
    const sourceFilters = JSON.stringify(filtersFor(attrs));
    if (seed === undefined) clearReviewSample();
    busy = true;
    error = undefined;
    m.redraw();
    try {
      const sample = await attrs.client.sampleConceptHits(
        withFacetFilters(
          {
            scope: attrs.scope,
            vocabularyId,
            conceptUri,
            sampleSize: requested,
            ...(seed === undefined ? {} : { seed }),
          },
          filtersFor(attrs),
        ),
      );
      const current = latestAttrs ?? attrs;
      if (
        ticket !== generation ||
        result !== sourceResult ||
        selectedUri !== sourceConcept ||
        sourceConcept !== conceptUri ||
        vocabularyId !== sourceVocabulary ||
        scopeSignature(current.scope) !== sourceScope ||
        JSON.stringify(filtersFor(current)) !== sourceFilters
      ) {
        return;
      }
      reviewSample = sample;
      reviewSampleFor = { vocabularyId: sourceVocabulary, conceptUri };
    } catch (cause) {
      const current = latestAttrs ?? attrs;
      if (
        ticket !== generation ||
        result !== sourceResult ||
        selectedUri !== conceptUri ||
        vocabularyId !== sourceVocabulary ||
        scopeSignature(current.scope) !== sourceScope ||
        JSON.stringify(filtersFor(current)) !== sourceFilters
      ) {
        return;
      }
      error = errorText(cause, t('themes', 'sampleFailed'));
    } finally {
      if (ticket === generation) busy = false;
      m.redraw();
    }
  }

  async function decide(
    attrs: VocabularyThemesAttrs,
    concept: VocabularyConceptTheme,
    hit: VocabularyConceptPassage,
    decision: AnalystDecisionKind,
    targetConceptUri?: string,
  ): Promise<void> {
    if (busy || attrs.scope === undefined || hit.chunkHash === undefined || hit.chunkHash === '') {
      return;
    }
    const originalConceptUri = hit.originalConceptUri || concept.conceptUri;
    const ticket = generation;
    const decisionVocabulary = vocabularyId;
    const decisionScope = scopeSignature(attrs.scope);
    const decisionFilters = JSON.stringify(filtersFor(attrs));
    const sampleRequest =
      reviewSample !== undefined &&
      reviewSampleFor !== undefined &&
      reviewSampleFor.vocabularyId === decisionVocabulary &&
      reviewSampleFor.conceptUri === originalConceptUri &&
      selectedUri === reviewSampleFor.conceptUri &&
      concept.conceptUri === reviewSampleFor.conceptUri
        ? {
            vocabularyId: reviewSampleFor.vocabularyId,
            conceptUri: reviewSampleFor.conceptUri,
            seed: reviewSample.seed,
            requested: reviewSample.requested,
          }
        : undefined;
    busy = true;
    error = undefined;
    m.redraw();
    try {
      const ack = await attrs.client.recordAnalystDecision(
        withFacetFilters(
          {
            scope: attrs.scope,
            vocabularyId,
            conceptUri: originalConceptUri,
            recordId: hit.passage.chunkId,
            chunkHash: hit.chunkHash,
            decision,
            ...(targetConceptUri === undefined ? {} : { targetConceptUri }),
          },
          filtersFor(attrs),
        ),
      );
      if (ticket !== generation) return;
      const key = `${vocabularyId}\0${originalConceptUri}`;
      if (
        ack.decisionsForConcept >= 5 &&
        examplePrompt === undefined &&
        !offeredExamples.has(key) &&
        !declinedExamples.has(key)
      ) {
        offeredExamples.add(key);
        examplePrompt = {
          vocabularyId,
          conceptUri: originalConceptUri,
          count: ack.decisionsForConcept,
        };
      }
      const current = latestAttrs ?? attrs;
      await analyse(current, filtersFor(current), { preserveSelection: true });
      if (
        sampleRequest !== undefined &&
        reviewSample !== undefined &&
        reviewSampleFor?.vocabularyId === sampleRequest.vocabularyId &&
        reviewSampleFor.conceptUri === sampleRequest.conceptUri &&
        selectedUri === sampleRequest.conceptUri &&
        vocabularyId === decisionVocabulary &&
        scopeSignature(current.scope) === decisionScope &&
        JSON.stringify(filtersFor(current)) === decisionFilters &&
        result !== undefined
      ) {
        await fetchReviewSample(
          current,
          sampleRequest.conceptUri,
          sampleRequest.seed,
          sampleRequest.requested,
        );
      }
    } catch (cause) {
      if (ticket !== generation) return;
      error = errorText(cause, t('themes', 'decisionFailed'));
      busy = false;
      m.redraw();
    }
  }

  /** Reads passages, and an open review sample, again after their verdicts changed. */
  async function readVerdictsAgain(attrs: VocabularyThemesAttrs): Promise<void> {
    const open =
      reviewSample === undefined || reviewSampleFor === undefined
        ? undefined
        : { ...reviewSampleFor, seed: reviewSample.seed, requested: reviewSample.requested };
    await analyse(attrs, filtersFor(attrs), { preserveSelection: true });
    if (
      open !== undefined &&
      selectedUri === open.conceptUri &&
      vocabularyId === open.vocabularyId
    ) {
      await fetchReviewSample(attrs, open.conceptUri, open.seed, open.requested);
    }
  }

  async function overrule(
    attrs: VocabularyThemesAttrs,
    conceptUri: string,
    chunkHash: string,
    stance: Stance,
  ): Promise<void> {
    if (busy) return;
    const ticket = generation;
    busy = true;
    error = undefined;
    m.redraw();
    try {
      if (attrs.scope === undefined) return;
      await attrs.client.overruleStance(
        withFacetFilters(
          { scope: attrs.scope, vocabularyId, conceptUri, chunkHash, stance },
          filtersFor(attrs),
        ),
      );
      if (ticket !== generation) return;
      await readVerdictsAgain(attrs);
    } catch (cause) {
      if (ticket !== generation) return;
      error = errorText(cause, t('themes', 'stanceError'));
      busy = false;
      m.redraw();
    }
  }

  async function applyExamples(attrs: VocabularyThemesAttrs): Promise<void> {
    const prompt = examplePrompt;
    if (busy || prompt === undefined || attrs.scope === undefined) return;
    const ticket = generation;
    busy = true;
    error = undefined;
    skippedExamples = 0;
    m.redraw();
    try {
      const applied = await attrs.client.applyAnalystExamples(
        withFacetFilters(
          {
            scope: attrs.scope,
            vocabularyId: prompt.vocabularyId,
            conceptUri: prompt.conceptUri,
          },
          filtersFor(attrs),
        ),
      );
      // The accepted prompt belongs to this application even if a newer analysis
      // generation started while the vocabulary update was in flight. Do not
      // clear a different concept's prompt if the user changed selection meanwhile.
      if (examplePrompt === prompt) examplePrompt = undefined;
      skippedExamples = applied.skippedExamples;
      if (ticket !== generation) return;
      await analyse(attrs, filtersFor(attrs), { preserveSelection: true });
    } catch (cause) {
      if (ticket !== generation) return;
      error = errorText(cause, t('themes', 'examplesFailed'));
      busy = false;
      m.redraw();
    }
  }

  function passageKeydown(event: KeyboardEvent): void {
    if (busy || !['y', 'n', 'c'].includes(event.key)) return;
    const target = event.target as HTMLElement;
    if (target.closest('select, input, textarea') !== null) return;
    const row = target.closest<HTMLElement>('li.fm-themes-passage');
    if (row === null) return;
    const selector =
      event.key === 'y'
        ? '[data-decision-confirm]'
        : event.key === 'n'
          ? '[data-decision-reject]'
          : '[data-decision-reassign]';
    const button = row.querySelector<HTMLButtonElement>(selector);
    if (button !== null) {
      event.preventDefault();
      button.click();
    }
  }

  function passageRow(
    hit: VocabularyConceptPassage,
    concept: VocabularyConceptTheme,
    attrs: VocabularyThemesAttrs,
    sourceResult: VocabularyThemes | undefined,
    sourceGeneration: number,
  ): Vnode {
    return attrs.renderPassage(
      hit.passage,
      (message) => {
        error = message;
      },
      {
        vocabularyId,
        conceptUri: hit.originalConceptUri || concept.conceptUri,
        chunkHash: hit.chunkHash ?? '',
        decision: hit.decision,
        concepts: sourceResult?.concepts ?? [],
        busy,
        stance: hit.stance,
        onOverrule: (stance) => {
          if (generation !== sourceGeneration || result !== sourceResult) return;
          void overrule(
            attrs,
            hit.originalConceptUri || concept.conceptUri,
            hit.chunkHash ?? '',
            stance,
          );
        },
        onDecision: (decision, targetConceptUri) => {
          const current = latestAttrs ?? attrs;
          if (
            busy ||
            generation !== sourceGeneration ||
            result !== sourceResult ||
            scopeSignature(current.scope) !== scopeSignature(attrs.scope) ||
            JSON.stringify(filtersFor(current)) !== JSON.stringify(filtersFor(attrs))
          ) {
            return;
          }
          void decide(attrs, concept, hit, decision, targetConceptUri);
        },
      },
    );
  }

  function details(concept: VocabularyConceptTheme, attrs: VocabularyThemesAttrs): Vnode {
    const sourceResult = result;
    const sourceGeneration = generation;
    const sample =
      selectedUri === concept.conceptUri &&
      reviewSampleFor !== undefined &&
      reviewSampleFor.vocabularyId === vocabularyId &&
      reviewSampleFor.conceptUri === concept.conceptUri
        ? reviewSample
        : undefined;
    const precision = sample?.precision;
    // A click queued from an old details view must not sample after its analysis was replaced.
    const requestSample = (seed: string | undefined): void => {
      const current = latestAttrs ?? attrs;
      if (
        busy ||
        generation !== sourceGeneration ||
        result !== sourceResult ||
        scopeSignature(current.scope) !== scopeSignature(attrs.scope) ||
        JSON.stringify(filtersFor(current)) !== JSON.stringify(filtersFor(attrs))
      ) {
        return;
      }
      void fetchReviewSample(attrs, concept.conceptUri, seed, 30);
    };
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
      m(
        'button.btn-flat.fm-themes-action.fm-review-sample',
        {
          type: 'button',
          disabled: busy || result !== sourceResult,
          onclick: () => requestSample(undefined),
        },
        t('themes', 'reviewSample'),
      ),
      concept.sourcesTruncated
        ? m(
            'p.fm-themes-muted',
            t('themes', 'conceptTruncated', { count: concept.sourceIds.length }),
          )
        : undefined,
      sample === undefined
        ? undefined
        : m('section.fm-review-sample', [
            m('h5', t('themes', 'reviewSampleHeading')),
            m(
              'p.fm-themes-muted.fm-review-precision',
              precision == null
                ? t('themes', 'reviewPrecisionPending')
                : t('themes', 'reviewPrecision', {
                    percent: Math.round(precision.estimate * 100),
                    lower: Math.round(precision.lower * 100),
                    upper: Math.round(precision.upper * 100),
                    n: precision.reviewed,
                  }),
            ),
            m(
              'button.btn-flat.fm-themes-action.fm-redraw-sample',
              {
                type: 'button',
                // With nothing left to draw, a new sample would only discard the reviewed one.
                disabled: busy || result !== sourceResult || sample.eligible === 0,
                onclick: () => requestSample(newSampleSeed()),
              },
              t('themes', 'redrawSample'),
            ),
            sample.passages.length === 0
              ? m('p.fm-themes-muted', t('themes', 'reviewSampleEmpty'))
              : m(
                  'ul.fm-themes-passages.fm-review-passages',
                  { onkeydown: passageKeydown },
                  sample.passages.map((hit) =>
                    passageRow(hit, concept, attrs, sourceResult, sourceGeneration),
                  ),
                ),
          ]),
      stanceFilterSelect(concept.passages, stanceFilter, (filter) => {
        stanceFilter = filter;
      }),
      m(
        '.fm-concept-mode',
        { role: 'group' },
        (['passages', 'messages'] as const).map((mode) =>
          m(
            'button.btn-flat',
            {
              type: 'button',
              'aria-pressed': String(conceptMode === mode),
              onclick: () => {
                conceptMode = mode;
              },
            },
            t('themes', mode === 'passages' ? 'modePassages' : 'modeMessages'),
          ),
        ),
      ),
      ...(conceptMode === 'messages' && attrs.scope !== undefined
        ? [
            m('.fm-concept-records-host', [
              m(ConceptRecordsPanel, {
                // New labels replace the analysis generation, and with it this list.
                key: `records:${concept.conceptUri}:${sourceGeneration}`,
                client: attrs.client,
                scope: attrs.scope,
                vocabularyId,
                conceptUri: concept.conceptUri,
                facets: filtersFor(attrs),
                narrow: {
                  ...(period === undefined ? {} : { period }),
                  ...(stanceFilter === 'all' ? {} : { stance: stanceFilter }),
                },
                ...(attrs.onPin === undefined ? {} : { onPin: attrs.onPin }),
                renderPassage: (passage, failed, explanation) =>
                  attrs.renderPassage(passage, failed, undefined, explanation),
              }),
            ]),
          ]
        : [
            m(
              'ul.fm-themes-passages',
              { onkeydown: passageKeydown },
              filterByStance(concept.passages, stanceFilter).map((hit) =>
                passageRow(hit, concept, attrs, sourceResult, sourceGeneration),
              ),
            ),
          ]),
    ]);
  }

  return {
    oncreate: ({ attrs }) => {
      latestAttrs = attrs;
      jobs = attrs.labellingJobs ?? createLabellingJobs(() => attrs.client);
      unsubscribe = jobs.subscribe(followLabels);
      void load(attrs);
    },
    onupdate: ({ attrs }) => {
      latestAttrs = attrs;
      // The scope or controlled filters changed under us (folders dialog or parent state).
      const filtersChanged =
        analysedFilters !== undefined && JSON.stringify(filtersFor(attrs)) !== analysedFilters;
      const analysisChanged = scopeSignature(attrs.scope) !== analysedScope || filtersChanged;
      if (analysisChanged) {
        period = undefined;
        clearReviewSample();
        examplePrompt = undefined;
      }
      if (vocabularies !== undefined && !busy && analysisChanged) {
        void analyse(attrs);
      }
    },
    onremove: () => {
      unsubscribe?.();
      generation += 1;
      latestAttrs = undefined;
    },
    view: ({ attrs }) => {
      latestAttrs = attrs;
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
                examplePrompt = undefined;
                skippedExamples = 0;
                period = undefined;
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
            examplePrompt = undefined;
            // The parent may not have redrawn its controlled props yet; analyse the applied
            // values directly so this request cannot fall back to the previous filter set.
            void analyse(attrs, filters);
          },
        }),
        attrs.scope === undefined || vocabularyId.length === 0
          ? undefined
          : m(StancePanel, {
              client: attrs.client,
              scope: attrs.scope,
              vocabularyId,
              facets: filtersFor(attrs),
              busy,
              onVerified: () => {
                void readVerdictsAgain(latestAttrs ?? attrs);
              },
            }),
        busy
          ? m(
              'p.fm-themes-muted',
              { role: 'status', 'aria-busy': 'true' },
              t('themes', 'vocabularyAnalyzing'),
            )
          : undefined,
        labellingNotice(),
        error === undefined ? undefined : m('p.fm-themes-error', { role: 'alert' }, error),
        examplePrompt === undefined
          ? undefined
          : m('.fm-themes-notice.fm-examples-prompt', { role: 'status' }, [
              m('span', t('themes', 'useExamples', { count: examplePrompt.count })),
              m(
                'button.btn-flat',
                {
                  type: 'button',
                  disabled: busy,
                  onclick: () => void applyExamples(attrs),
                },
                t('themes', 'useExamplesAccept'),
              ),
              m(
                'button.btn-flat',
                {
                  type: 'button',
                  disabled: busy,
                  onclick: () => {
                    declinedExamples.add(
                      `${examplePrompt?.vocabularyId}\0${examplePrompt?.conceptUri}`,
                    );
                    examplePrompt = undefined;
                    m.redraw();
                  },
                },
                t('themes', 'useExamplesDecline'),
              ),
            ]),
        skippedExamples === 0
          ? undefined
          : m(
              'p.fm-themes-notice',
              { role: 'status' },
              t('themes', 'examplesSkipped', { count: skippedExamples }),
            ),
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
              result.labelled
                ? m(
                    'button.btn-flat.fm-themes-action.fm-analysis-toggle',
                    {
                      type: 'button',
                      'aria-expanded': String(showAnalysis),
                      onclick: () => {
                        showAnalysis = !showAnalysis;
                        if (!showAnalysis) period = undefined;
                      },
                    },
                    t('themes', 'analysisToggle'),
                  )
                : undefined,
              showAnalysis && result.labelled && attrs.scope !== undefined
                ? m(
                    '.fm-analysis-host',
                    m(ConceptAnalysisPanel, {
                      client: attrs.client,
                      scope: attrs.scope,
                      vocabularyId,
                      focus: selected?.conceptUri,
                      facets: filtersFor(attrs),
                      period,
                      stance: stanceFilter === 'all' ? undefined : stanceFilter,
                      onPeriod: (next) => {
                        period = next;
                        if (next !== undefined) conceptMode = 'messages';
                      },
                      ...(attrs.onPin === undefined ? {} : { onPin: attrs.onPin }),
                      renderPassage: (passage, failed, explanation) =>
                        attrs.renderPassage(passage, failed, undefined, explanation),
                    }),
                  )
                : undefined,
              attrs.scope === undefined
                ? undefined
                : attrs.renderCases?.({
                    scope: attrs.scope,
                    vocabularyId,
                    ...(stanceFilter === 'all' ? {} : { stance: stanceFilter }),
                    ...(period === undefined ? {} : { period }),
                    facets: [...filtersFor(attrs)],
                  }),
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
