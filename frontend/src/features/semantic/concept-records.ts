import m, { type FactoryComponent, type Vnode } from 'mithril';
import type { SemanticClient } from '../../api/client/semantic-client.ts';
import { t } from '../../i18n';
import { formatNumber } from '../../i18n/format';
import type {
  ConceptRecord,
  ConceptRecords,
  ConceptRecordsRequest,
  RagScope,
  RecordKey,
  RecordPassage,
  RecordSort,
  ThemePassage,
} from '../../models';
import type { PinContext } from './cases';
import { summarise, timestampOf, urlAtTime } from './concept-records-model';
import { type FacetFilter, withFacetFilters } from './facet-filters';
import type { PassageHighlight } from './passage-highlight';
import { stanceLabel } from './stance';

/** Why a passage matched, shown with it. */
export interface PassageExplanation {
  readonly why: string;
  readonly highlight: PassageHighlight;
  readonly pin?: PinContext;
  /** Where in a transcript the passage is, with a link when the original can start there. */
  readonly time?: { readonly label: string; readonly href?: string };
}

/** The cell, edge or period a record list was opened from. */
export type RecordNarrowing = Pick<
  ConceptRecordsRequest,
  'exact' | 'alsoConceptUri' | 'source' | 'period' | 'weightKey' | 'stance'
>;

export interface ConceptRecordsAttrs {
  readonly narrow?: RecordNarrowing;
  /** `p` on a row pins its strongest passage. */
  readonly onPin?: (passage: ThemePassage, context?: PinContext) => void;
  readonly client: SemanticClient;
  readonly scope: RagScope;
  readonly vocabularyId: string;
  readonly conceptUri: string;
  readonly facets: readonly FacetFilter[];
  readonly renderPassage: (
    passage: ThemePassage,
    failed: (message: string) => void,
    explanation: PassageExplanation,
  ) => Vnode;
}

/** Most passages of one record whose closest sentence is looked up. */
const SENTENCE_LOOKUPS = 10;

const SORTS = {
  strength: 'recordSortStrength',
  count: 'recordSortCount',
  date: 'recordSortDate',
  reach: 'recordSortReach',
} as const satisfies Record<RecordSort, string>;

/** A concept's matches as one row per record, and the passages of the opened one (task 0482). */
export const ConceptRecordsPanel: FactoryComponent<ConceptRecordsAttrs> = () => {
  let sort: RecordSort = 'strength';
  let records: ConceptRecords | undefined;
  let opened: ConceptRecord | undefined;
  let sentences = new Map<string, string>();
  let error: string | undefined;
  let requested: string | undefined;
  let generation = 0;

  const signature = (attrs: ConceptRecordsAttrs): string =>
    JSON.stringify([attrs.scope, attrs.vocabularyId, attrs.conceptUri, attrs.facets, attrs.narrow]);

  function failed(cause: unknown): void {
    error = cause instanceof Error && cause.message ? cause.message : t('themes', 'recordsFailed');
  }

  async function fetch(attrs: ConceptRecordsAttrs, record?: RecordKey) {
    return attrs.client.listConceptRecords(
      withFacetFilters(
        {
          scope: attrs.scope,
          vocabularyId: attrs.vocabularyId,
          conceptUri: attrs.conceptUri,
          sort,
          ...attrs.narrow,
          ...(record === undefined ? {} : { record }),
        },
        attrs.facets,
      ),
    );
  }

  async function list(attrs: ConceptRecordsAttrs): Promise<void> {
    const current = ++generation;
    requested = signature(attrs);
    records = undefined;
    opened = undefined;
    error = undefined;
    try {
      const next = await fetch(attrs);
      if (current !== generation) return;
      records = next;
    } catch (cause) {
      if (current !== generation) return;
      failed(cause);
    }
    m.redraw();
  }

  async function open(attrs: ConceptRecordsAttrs, record: ConceptRecord): Promise<void> {
    const current = ++generation;
    opened = undefined;
    sentences = new Map();
    error = undefined;
    try {
      const next = (await fetch(attrs, record.key)).records[0];
      if (current !== generation) return;
      opened = next;
      m.redraw();
      for (const passage of next?.passages.slice(0, SENTENCE_LOOKUPS) ?? []) {
        const { sentence } = await attrs.client.findBestSentence({
          workspaceId: attrs.scope.workspaceId,
          vocabularyId: attrs.vocabularyId,
          conceptUri: passage.hit.originalConceptUri || attrs.conceptUri,
          text: passage.hit.passage.excerpt,
        });
        if (current !== generation) return;
        if (sentence != null) sentences.set(passage.hit.passage.chunkId, sentence);
        m.redraw();
      }
    } catch (cause) {
      if (current !== generation) return;
      // Without sentence scores the passages still stand.
      if (opened === undefined) failed(cause);
    }
    m.redraw();
  }

  function explain(
    attrs: ConceptRecordsAttrs,
    passage: RecordPassage,
    url?: string,
  ): PassageExplanation {
    const sentence = sentences.get(passage.hit.passage.chunkId);
    const at = timestampOf(passage.hit.passage.excerpt, sentence);
    const href = at === undefined || url === undefined ? undefined : urlAtTime(url, at.seconds);
    return {
      pin: {
        vocabularyId: attrs.vocabularyId,
        conceptUri: passage.hit.originalConceptUri || attrs.conceptUri,
      },
      ...(at === undefined
        ? {}
        : { time: { label: at.label, ...(href === undefined ? {} : { href }) } }),
      why: t('themes', 'recordWhy', {
        label: passage.label,
        score: formatNumber(passage.score, 2),
        threshold: formatNumber(passage.threshold, 2),
      }),
      highlight: {
        term: passage.label,
        ...(sentence === undefined ? {} : { sentence }),
      },
    };
  }

  function facts(record: ConceptRecord): string {
    const summary = summarise(record);
    // The strongest passage speaks for the record, in the list and when it is opened.
    const stance = record.passages.toSorted((a, b) => b.hit.confidence - a.hit.confidence)[0]?.hit
      .stance?.stance;
    return [
      summary.date,
      summary.source,
      summary.reach === undefined
        ? undefined
        : t('themes', 'recordReach', { reach: summary.reach }),
      t('themes', 'recordMatches', {
        matching: record.matchingChunks,
        total: record.totalChunks,
        percent: summary.coverage,
      }),
      stance === undefined ? undefined : stanceLabel(stance),
    ]
      .filter((part) => part !== undefined)
      .join(' · ');
  }

  /** Scrolls the opened record to one of its passages. */
  function jumps(event: Event, index: number): void {
    const host = (event.currentTarget as HTMLElement).closest('.fm-record-detail');
    host?.querySelector('ol')?.children[index]?.scrollIntoView({ block: 'nearest' });
  }

  function detail(attrs: ConceptRecordsAttrs, record: ConceptRecord): Vnode {
    const summary = summarise(record);
    return m('.fm-record-detail', [
      m(
        'button.btn-flat',
        { type: 'button', onclick: () => void list(attrs) },
        t('themes', 'recordsBack'),
      ),
      m('h5', summary.title),
      m('p.fm-themes-muted', facts(record)),
      record.matchingChunks > record.passages.length
        ? m(
            'p.fm-themes-muted',
            t('themes', 'recordPassagesShown', {
              shown: record.passages.length,
              total: record.matchingChunks,
            }),
          )
        : undefined,
      record.passages.length < 2
        ? undefined
        : m(
            '.fm-record-jumps',
            record.passages.map((passage, index) =>
              m(
                'button.btn-flat',
                {
                  type: 'button',
                  onclick: (event: Event) => jumps(event, index),
                },
                timestampOf(passage.hit.passage.excerpt)?.label ?? String(index + 1),
              ),
            ),
          ),
      m(
        'ol.fm-themes-passages',
        record.passages.map((passage) =>
          attrs.renderPassage(
            passage.hit.passage,
            (message) => {
              error = message;
            },
            explain(attrs, passage, summary.url),
          ),
        ),
      ),
    ]);
  }

  function rows(attrs: ConceptRecordsAttrs, list_: ConceptRecords): Vnode {
    return m('.fm-records', [
      m('label.fm-records-sort', [
        m('span', t('themes', 'recordSort')),
        m(
          'select',
          {
            value: sort,
            onchange: (event: Event) => {
              sort = (event.target as HTMLSelectElement).value as RecordSort;
              void list(attrs);
            },
          },
          (Object.keys(SORTS) as RecordSort[]).map((key) =>
            m('option', { value: key }, t('themes', SORTS[key])),
          ),
        ),
      ]),
      list_.totalRecords > list_.records.length
        ? m(
            'p.fm-themes-muted',
            t('themes', 'recordsTruncated', {
              shown: list_.records.length,
              total: list_.totalRecords,
            }),
          )
        : undefined,
      m(
        'ul.fm-record-list',
        list_.records.map((record) => {
          const passage = record.passages[0];
          return m(
            'li',
            { key: `${record.key.documentId}:${record.key.recordLine ?? ''}` },
            m(
              'button.fm-record-row',
              {
                type: 'button',
                onclick: () => void open(attrs, record),
                onkeydown: (event: KeyboardEvent) => {
                  if (event.key !== 'p' || event.ctrlKey || event.metaKey || event.altKey) return;
                  if (passage === undefined || attrs.onPin === undefined) return;
                  event.preventDefault();
                  attrs.onPin(passage.hit.passage, explain(attrs, passage).pin);
                },
              },
              [
                m('span.fm-record-title', summarise(record).title),
                m('span.fm-themes-muted', facts(record)),
                passage === undefined
                  ? undefined
                  : m('span.fm-record-excerpt', passage.hit.passage.excerpt),
                passage === undefined
                  ? undefined
                  : m('span.fm-themes-muted', explain(attrs, passage).why),
              ],
            ),
          );
        }),
      ),
    ]);
  }

  return {
    oncreate: ({ attrs }) => void list(attrs),
    onupdate: ({ attrs }) => {
      if (signature(attrs) !== requested) void list(attrs);
    },
    onremove: () => {
      generation += 1;
    },
    view: ({ attrs }) =>
      m('.fm-concept-records', [
        error === undefined ? undefined : m('p.fm-themes-error', { role: 'alert' }, error),
        opened !== undefined
          ? detail(attrs, opened)
          : records === undefined
            ? error === undefined
              ? m('p.fm-themes-muted', t('themes', 'analyzing'))
              : undefined
            : rows(attrs, records),
      ]),
  };
};
