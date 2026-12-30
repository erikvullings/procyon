import m, { type FactoryComponent } from 'mithril';
import type { SemanticClient } from '../../api/client/semantic-client.ts';
import { t } from '../../i18n';
import type { RagScope, SemanticVocabulary, ThemeGap, ThemePassage } from '../../models';
import type { FacetFilter } from './facet-filters';
import { percentText } from './themes-model';

export interface ThemeGapsAttrs {
  readonly client: SemanticClient;
  readonly scope: RagScope;
  /** The theme analysis on screen. */
  readonly fingerprint: string;
  readonly facets: readonly FacetFilter[];
  readonly labelOf: (theme: number) => string;
  readonly renderPassage: (passage: ThemePassage) => m.Children;
  /** Called once an accepted concept has its labelling running. */
  readonly onLabelling?: () => void;
}

type Proposal =
  | { readonly state: 'proposed'; readonly candidateId: string; readonly broader?: string }
  | { readonly state: 'accepted' | 'rejected' };

/** Themes the chosen vocabulary covers least, with a way to add them to it. */
export const ThemeGapsPanel: FactoryComponent<ThemeGapsAttrs> = () => {
  let vocabularies: readonly SemanticVocabulary[] | undefined;
  let vocabularyId = '';
  let gaps: readonly ThemeGap[] | undefined;
  let shownFor = '';
  let proposals = new Map<number, Proposal>();
  let busy = false;
  let error: string | undefined;

  const run = async (work: () => Promise<void>): Promise<void> => {
    if (busy) return;
    busy = true;
    error = undefined;
    try {
      await work();
    } catch (cause) {
      error = cause instanceof Error ? cause.message : String(cause);
    } finally {
      busy = false;
      m.redraw();
    }
  };

  const analysisOf = (attrs: ThemeGapsAttrs) => ({
    scope: attrs.scope,
    vocabularyId,
    fingerprint: attrs.fingerprint,
    facets: [...attrs.facets],
  });

  // An answer counts only while the analysis and vocabulary it was asked for are on screen.
  const ticket = () => `${shownFor}\n${vocabularyId}`;

  const load = (attrs: ThemeGapsAttrs) =>
    run(async () => {
      const asked = ticket();
      const found = await attrs.client.getThemeGaps(analysisOf(attrs));
      if (asked !== ticket()) return;
      gaps = found.gaps;
      proposals = new Map();
    });

  const propose = (attrs: ThemeGapsAttrs, theme: number) =>
    run(async () => {
      const asked = ticket();
      const proposed = await attrs.client.proposeThemeConcept({
        analysis: analysisOf(attrs),
        theme,
        label: attrs.labelOf(theme),
      });
      if (asked !== ticket()) return;
      proposals.set(
        theme,
        proposed.status === 'pending'
          ? {
              state: 'proposed',
              candidateId: proposed.candidateId,
              ...(proposed.broaderLabel == null ? {} : { broader: proposed.broaderLabel }),
            }
          : { state: proposed.status },
      );
    });

  const accept = (attrs: ThemeGapsAttrs, theme: number, candidateId: string) =>
    run(async () => {
      const asked = ticket();
      const vocabulary = vocabularyId;
      await attrs.client.reviewSemanticConceptCandidate({
        vocabularyId,
        candidateId,
        action: 'accept',
      });
      if (asked === ticket()) proposals.set(theme, { state: 'accepted' });
      // The new concept is labelled in the background, only where needed.
      await attrs.client.analyzeVocabularyThemes({
        scope: attrs.scope,
        vocabularyId: vocabulary,
        backgroundLabelling: true,
      });
      attrs.onLabelling?.();
    });

  const action = (attrs: ThemeGapsAttrs, gap: ThemeGap) => {
    const proposal = proposals.get(gap.theme);
    if (proposal === undefined) {
      return m(
        'button.btn-flat.fm-gap-propose',
        { type: 'button', disabled: busy, onclick: () => void propose(attrs, gap.theme) },
        t('themes', 'gapPropose'),
      );
    }
    if (proposal.state !== 'proposed') {
      const key = proposal.state === 'accepted' ? 'gapAccepted' : 'gapRejected';
      return m('p', { role: 'status' }, t('themes', key));
    }
    return m('p', { role: 'status' }, [
      m(
        'span',
        proposal.broader === undefined
          ? t('themes', 'gapProposed')
          : t('themes', 'gapProposedUnder', { broader: proposal.broader }),
      ),
      m(
        'button.btn-flat.fm-gap-accept',
        {
          type: 'button',
          disabled: busy,
          onclick: () => void accept(attrs, gap.theme, proposal.candidateId),
        },
        t('semanticVocabulary', 'accept'),
      ),
    ]);
  };

  const gapItem = (attrs: ThemeGapsAttrs, gap: ThemeGap) =>
    m('li.fm-gap', { key: gap.theme }, [
      m('h5', attrs.labelOf(gap.theme)),
      m(
        'p.fm-themes-muted',
        t('themes', 'gapSize', {
          unmatched: gap.unmatchedCount,
          total: gap.chunkCount,
          share: percentText(gap.unmatchedCount / Math.max(1, gap.chunkCount)),
        }),
      ),
      gap.sources.length === 0
        ? undefined
        : m(
            'p.fm-themes-muted',
            gap.sources.map((source) => `${source.title} (${source.passages})`).join(' · '),
          ),
      m('ul.fm-themes-passages', gap.passages.slice(0, 3).map(attrs.renderPassage)),
      gap.unmatchedCount === 0 ? undefined : action(attrs, gap),
    ]);

  return {
    view: ({ attrs }) => {
      // Another analysis on screen: what was shown belongs to the previous one.
      if (shownFor !== attrs.fingerprint) {
        shownFor = attrs.fingerprint;
        gaps = undefined;
        proposals = new Map();
      }
      return m(
        'details.fm-theme-gaps',
        {
          ontoggle: (event: Event) => {
            if (!(event.currentTarget as HTMLDetailsElement).open || vocabularies !== undefined) {
              return;
            }
            void run(async () => {
              vocabularies = await attrs.client.listSemanticVocabularies();
              vocabularyId = vocabularies[0]?.id ?? '';
            });
          },
        },
        [
          m('summary', t('themes', 'gapsHeading')),
          vocabularies?.length === 0 ? m('p', t('semanticVocabulary', 'empty')) : undefined,
          vocabularies === undefined || vocabularies.length === 0
            ? undefined
            : m('.fm-gap-controls', [
                m(
                  'select.browser-default',
                  {
                    'aria-label': t('themes', 'gapVocabulary'),
                    value: vocabularyId,
                    disabled: busy,
                    onchange: (event: Event) => {
                      vocabularyId = (event.currentTarget as HTMLSelectElement).value;
                      gaps = undefined;
                      proposals = new Map();
                    },
                  },
                  vocabularies.map(({ id, name }) => m('option', { value: id }, name)),
                ),
                m(
                  'button.btn-flat.fm-gap-show',
                  { type: 'button', disabled: busy, onclick: () => void load(attrs) },
                  t('themes', 'gapShow'),
                ),
              ]),
          busy
            ? m('p', { role: 'status', 'aria-busy': 'true' }, t('themes', 'analyzing'))
            : undefined,
          error === undefined ? undefined : m('p.fm-themes-error', { role: 'alert' }, error),
          gaps === undefined
            ? undefined
            : m(
                'ol.fm-gaps',
                gaps.map((gap) => gapItem(attrs, gap)),
              ),
        ],
      );
    },
  };
};
