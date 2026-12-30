import m, { type FactoryComponent } from 'mithril';
import { t } from '../../i18n';
import type {
  CaseExportFormat,
  CaseItem,
  ConceptAnalysisRequest,
  ManifestCheck,
} from '../../models';
import { type Cases, manifestOf } from './cases';

export interface CasePanelAttrs {
  readonly cases: Cases;
  /** The analysis on screen, recorded in an export's manifest. */
  readonly analysis: ConceptAnalysisRequest;
}

const FORMATS: readonly CaseExportFormat[] = ['csv', 'jsonl', 'html'];

/** The pinned findings of the workspace: notes, tags, export, re-check and the activity log. */
export const CasePanel: FactoryComponent<CasePanelAttrs> = () => {
  let name = '';
  let check: ManifestCheck | undefined;
  let checkFailed = false;
  let loadedFor: string | undefined;

  const workspaceOf = (attrs: CasePanelAttrs) => attrs.analysis.scope.workspaceId;

  async function recheck(attrs: CasePanelAttrs, input: HTMLInputElement): Promise<void> {
    const file = input.files?.[0];
    if (file === undefined) return;
    const manifest = manifestOf(await file.text());
    input.value = '';
    checkFailed = manifest === undefined;
    check = manifest === undefined ? undefined : await attrs.cases.verify(manifest);
    m.redraw();
  }

  function item(attrs: CasePanelAttrs, caseId: string, entry: CaseItem) {
    const annotate = (note: string, tags: readonly string[]) =>
      void attrs.cases.change(workspaceOf(attrs), {
        action: 'annotate',
        caseId,
        itemId: entry.id,
        note,
        tags: [...tags],
      });
    return m('li.fm-case-item', { key: entry.id }, [
      m('strong', entry.line == null ? entry.title : `${entry.title}:${entry.line}`),
      m(
        'span.fm-themes-muted',
        [entry.date, entry.source, entry.conceptLabel, entry.stance].filter(Boolean).join(' · '),
      ),
      m('blockquote', entry.excerpt),
      m('label', [
        m('span', t('themes', 'caseNote')),
        m('textarea', {
          value: entry.note,
          onchange: (event: Event) =>
            annotate((event.target as HTMLTextAreaElement).value, entry.tags),
        }),
      ]),
      m('label', [
        m('span', t('themes', 'caseTags')),
        m('input', {
          type: 'text',
          value: entry.tags.join(', '),
          onchange: (event: Event) =>
            annotate(
              entry.note,
              (event.target as HTMLInputElement).value
                .split(',')
                .map((tag) => tag.trim())
                .filter(Boolean),
            ),
        }),
      ]),
      m(
        'button.btn-flat',
        {
          type: 'button',
          onclick: () =>
            void attrs.cases.change(workspaceOf(attrs), {
              action: 'remove',
              caseId,
              itemId: entry.id,
            }),
        },
        t('themes', 'caseRemove'),
      ),
    ]);
  }

  return {
    view: ({ attrs }) => {
      if (loadedFor !== workspaceOf(attrs)) {
        loadedFor = workspaceOf(attrs);
        check = undefined;
        void attrs.cases.load(loadedFor);
      }
      const active = attrs.cases.active();
      const create = () => {
        if (name.trim().length === 0) return;
        void attrs.cases.change(workspaceOf(attrs), { action: 'create', name });
        name = '';
      };
      return m('details.fm-cases', [
        m('summary', t('themes', 'cases', { count: active?.items.length ?? 0 })),
        m('.fm-analysis-controls', [
          attrs.cases.list().length === 0
            ? undefined
            : m(
                'select',
                {
                  'aria-label': t('themes', 'caseSelect'),
                  value: active?.id,
                  onchange: (event: Event) =>
                    attrs.cases.select((event.target as HTMLSelectElement).value),
                },
                attrs.cases
                  .list()
                  .map((entry) => m('option', { value: entry.id, key: entry.id }, entry.name)),
              ),
          m('input', {
            type: 'text',
            'aria-label': t('themes', 'caseName'),
            placeholder: t('themes', 'caseName'),
            value: name,
            oninput: (event: Event) => {
              name = (event.target as HTMLInputElement).value;
            },
          }),
          m(
            'button.btn-flat.fm-case-new',
            { type: 'button', onclick: create },
            t('themes', 'caseNew'),
          ),
        ]),
        active === undefined
          ? m('p.fm-themes-muted', t('themes', 'caseEmpty'))
          : [
              m('.fm-analysis-controls', [
                FORMATS.map((format) =>
                  m(
                    'button.btn-flat',
                    {
                      type: 'button',
                      'data-export': format,
                      onclick: () => void attrs.cases.exportActive(format, attrs.analysis),
                    },
                    t('themes', 'caseExport', { format: format.toUpperCase() }),
                  ),
                ),
              ]),
              active.items.length === 0
                ? m('p.fm-themes-muted', t('themes', 'caseEmpty'))
                : m(
                    'ul.fm-case-items',
                    active.items.map((entry) => item(attrs, active.id, entry)),
                  ),
              m('details', [
                m('summary', t('themes', 'caseLog')),
                m(
                  'ul',
                  active.log.map((entry) =>
                    m(
                      'li',
                      `${new Date(entry.atMs).toISOString()} ${entry.action} ${entry.detail}`,
                    ),
                  ),
                ),
              ]),
            ],
        m('label.fm-case-verify', [
          m('span', t('themes', 'caseVerify')),
          m('input', {
            type: 'file',
            accept: '.jsonl,.json',
            onchange: (event: Event) => void recheck(attrs, event.target as HTMLInputElement),
          }),
        ]),
        checkFailed ? m('p.fm-themes-error', t('themes', 'caseNoManifest')) : undefined,
        check === undefined
          ? undefined
          : m('.fm-case-check', { role: 'status' }, [
              m('p', t('themes', check.reproduced ? 'caseReproduced' : 'caseDiffers')),
              m(
                'ul',
                check.changes.map((change) =>
                  m('li', `${change.field}: ${change.before} → ${change.after}`),
                ),
              ),
            ]),
      ]);
    },
  };
};
