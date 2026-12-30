import m, { type FactoryComponent, type Vnode } from 'mithril';
import type { SemanticClient } from '../../api/client/semantic-client.ts';
import { t } from '../../i18n';
import type {
  LlmProfile,
  RagScope,
  Stance,
  StanceJobStatus,
  StanceVerdict,
  VocabularyConceptPassage,
} from '../../models';
import { type FacetFilter, withFacetFilters } from './facet-filters';

export const STANCES: readonly Stance[] = ['promotes', 'neutralReport', 'refutes', 'unrelated'];

/** What the passage list is narrowed to; `unverified` is passages with no verdict yet. */
export type StanceFilter = Stance | 'unverified' | 'all';

const stanceKey = {
  promotes: 'stancePromotes',
  neutralReport: 'stanceNeutralReport',
  refutes: 'stanceRefutes',
  unrelated: 'stanceUnrelated',
  unverified: 'stanceUnverified',
  all: 'stanceAll',
} as const satisfies Record<StanceFilter, string>;

export function stanceLabel(stance: StanceFilter): string {
  return t('themes', stanceKey[stance]);
}

function stanceOf(passage: VocabularyConceptPassage): Stance | 'unverified' {
  return passage.stance?.stance ?? 'unverified';
}

export function hasVerdicts(passages: readonly VocabularyConceptPassage[]): boolean {
  return passages.some((passage) => passage.stance != null);
}

export function filterByStance(
  passages: readonly VocabularyConceptPassage[],
  filter: StanceFilter,
): readonly VocabularyConceptPassage[] {
  // With nothing verified there is nothing to filter on.
  if (filter === 'all' || !hasVerdicts(passages)) return passages;
  // What the analyst confirmed or moved here stays in view whatever the model says.
  return passages.filter(
    (passage) =>
      stanceOf(passage) === filter ||
      passage.decision === 'confirm' ||
      passage.decision === 'reassign',
  );
}

/** The filter with the split of one concept's passages; hidden until something is verified. */
export function stanceFilterSelect(
  passages: readonly VocabularyConceptPassage[],
  selected: StanceFilter,
  onSelect: (filter: StanceFilter) => void,
): Vnode | undefined {
  if (!hasVerdicts(passages)) return undefined;
  const count = (filter: StanceFilter): number =>
    filter === 'all' ? passages.length : passages.filter((p) => stanceOf(p) === filter).length;
  return m('label.fm-stance-filter', [
    m('span', t('themes', 'stanceFilter')),
    m(
      'select',
      {
        value: selected,
        onchange: (event: Event) => {
          onSelect((event.target as HTMLSelectElement).value as StanceFilter);
        },
      },
      ([...STANCES, 'unverified', 'all'] as const).map((filter) =>
        m('option', { value: filter }, `${stanceLabel(filter)} (${count(filter)})`),
      ),
    ),
  ]);
}

/** One passage's verdict with its rationale, and the control that replaces it. */
export function stanceVerdictRow(
  verdict: StanceVerdict,
  busy: boolean,
  onOverrule: (stance: Stance) => void,
): Vnode {
  return m('.fm-stance-verdict', [
    m('span.fm-stance-chip', { 'data-stance': verdict.stance }, stanceLabel(verdict.stance)),
    m('span.fm-themes-muted.fm-stance-rationale', verdict.rationale),
    verdict.target == null
      ? undefined
      : m('span.fm-themes-muted', t('themes', 'stanceTarget', { target: verdict.target })),
    verdict.overruled
      ? m('span.fm-themes-muted', t('themes', 'stanceOverruled'))
      : m(
          'span.fm-themes-muted',
          t('themes', 'stanceConfidence', { percent: Math.round(verdict.confidence * 100) }),
        ),
    m(
      'select.fm-stance-overrule',
      {
        'aria-label': t('themes', 'stanceOverrule'),
        disabled: busy,
        value: verdict.stance,
        onchange: (event: Event) => {
          onOverrule((event.target as HTMLSelectElement).value as Stance);
        },
      },
      STANCES.map((stance) => m('option', { value: stance }, stanceLabel(stance))),
    ),
  ]);
}

export interface StancePanelAttrs {
  readonly client: SemanticClient;
  readonly scope: RagScope;
  readonly vocabularyId: string;
  readonly facets: readonly FacetFilter[];
  readonly busy: boolean;
  /** Called when a run ends, so the passages are read again with their verdicts. */
  readonly onVerified: () => void;
}

const POLL_MS = 1500;

/** Starts, follows and cancels the verification job of one vocabulary. */
export const StancePanel: FactoryComponent<StancePanelAttrs> = () => {
  let profiles: readonly LlmProfile[] = [];
  let profileId = '';
  let status: StanceJobStatus | undefined;
  let notice: string | undefined;
  let error: string | undefined;
  let poll: ReturnType<typeof setTimeout> | undefined;
  let vocabularyId: string | undefined;
  let latest: StancePanelAttrs | undefined;
  let removed = false;

  function failed(cause: unknown): void {
    error = cause instanceof Error && cause.message ? cause.message : t('themes', 'stanceError');
  }

  function follow(attrs: StancePanelAttrs, next: StanceJobStatus, wasRunning: boolean): void {
    if (removed || next.vocabularyId !== latest?.vocabularyId) return;
    status = next;
    clearTimeout(poll);
    if (next.running) {
      poll = setTimeout(() => void check(attrs, true), POLL_MS);
    } else if (wasRunning) {
      latest.onVerified();
    }
    m.redraw();
  }

  async function check(attrs: StancePanelAttrs, wasRunning: boolean): Promise<void> {
    try {
      const next = await attrs.client.getStanceJobStatus({ vocabularyId: attrs.vocabularyId });
      error = undefined;
      follow(attrs, next, wasRunning);
    } catch (cause) {
      if (removed || latest?.vocabularyId !== attrs.vocabularyId) return;
      failed(cause);
      // A running job is still running: keep asking.
      if (wasRunning) poll = setTimeout(() => void check(attrs, true), POLL_MS);
      m.redraw();
    }
  }

  async function verify(attrs: StancePanelAttrs, acknowledgeProvider: boolean): Promise<void> {
    error = undefined;
    notice = undefined;
    try {
      const response = await attrs.client.verifyConceptHits(
        withFacetFilters(
          {
            scope: attrs.scope,
            vocabularyId: attrs.vocabularyId,
            profileId,
            acknowledgeProvider,
          },
          attrs.facets,
        ),
      );
      // An answer about another vocabulary must not offer its notice here.
      if (latest?.vocabularyId !== attrs.vocabularyId) return;
      if (response.outcome === 'needsNotice') {
        notice = response.provider ?? '';
        m.redraw();
        return;
      }
      // A run with nothing left to verify ends at once and changes nothing to read again.
      follow(attrs, response.status, false);
    } catch (cause) {
      if (latest?.vocabularyId !== attrs.vocabularyId) return;
      failed(cause);
      m.redraw();
    }
  }

  async function load(attrs: StancePanelAttrs): Promise<void> {
    try {
      profiles = await attrs.client.listLlmProfiles();
      profileId = profiles[0]?.id ?? '';
    } catch (cause) {
      failed(cause);
    }
    m.redraw();
  }

  function watch(attrs: StancePanelAttrs): void {
    latest = attrs;
    if (attrs.vocabularyId === vocabularyId) return;
    vocabularyId = attrs.vocabularyId;
    status = undefined;
    notice = undefined;
    error = undefined;
    clearTimeout(poll);
    void check(attrs, false);
  }

  return {
    oninit: ({ attrs }) => {
      watch(attrs);
      void load(attrs);
    },
    onbeforeupdate: ({ attrs }) => {
      watch(attrs);
    },
    onremove: () => {
      removed = true;
      clearTimeout(poll);
    },
    view: ({ attrs }) => {
      const running = status?.running === true;
      return m('section.fm-stance-panel', [
        m('h5', t('themes', 'stanceTitle')),
        m('p.fm-themes-muted', t('themes', 'stanceDisclaimer')),
        profiles.length === 0
          ? m('p.fm-themes-muted', t('themes', 'stanceNoProfile'))
          : m('.fm-stance-actions', [
              m(
                'select',
                {
                  'aria-label': t('themes', 'stanceProfile'),
                  value: profileId,
                  disabled: running,
                  onchange: (event: Event) => {
                    profileId = (event.target as HTMLSelectElement).value;
                    notice = undefined;
                  },
                },
                profiles.map((profile) =>
                  m('option', { value: profile.id }, `${profile.name} · ${profile.model}`),
                ),
              ),
              running
                ? m(
                    'button.btn-flat.fm-stance-cancel',
                    {
                      type: 'button',
                      onclick: () => {
                        void attrs.client
                          .cancelStanceJob({ vocabularyId: attrs.vocabularyId })
                          .then((next) => follow(attrs, next, true))
                          .catch((cause: unknown) => {
                            failed(cause);
                            m.redraw();
                          });
                      },
                    },
                    t('themes', 'stanceCancel'),
                  )
                : m(
                    'button.btn-flat.fm-stance-verify',
                    {
                      type: 'button',
                      disabled: attrs.busy,
                      onclick: () => void verify(attrs, false),
                    },
                    t('themes', 'stanceVerify'),
                  ),
            ]),
        notice === undefined
          ? undefined
          : m('.fm-themes-notice.fm-stance-notice', { role: 'status' }, [
              m('span', t('themes', 'stanceNotice', { provider: notice })),
              m(
                'button.btn-flat',
                { type: 'button', onclick: () => void verify(attrs, true) },
                t('themes', 'stanceNoticeAccept'),
              ),
            ]),
        status === undefined || status.total === 0
          ? undefined
          : m(
              'p.fm-themes-muted.fm-stance-progress',
              { role: 'status' },
              t('themes', 'stanceProgress', {
                done: status.done,
                total: status.total,
                failed: status.failed,
              }),
            ),
        status?.error == null ? undefined : m('p.fm-themes-error', { role: 'alert' }, status.error),
        error === undefined ? undefined : m('p.fm-themes-error', { role: 'alert' }, error),
      ]);
    },
  };
};
