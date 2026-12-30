import m, { type FactoryComponent } from 'mithril';
import type { SemanticClient } from '../../api/client/semantic-client.ts';
import { t } from '../../i18n';
import {
  type ConceptCandidate,
  isLabellingConfigValid,
  type LabellingConfig,
  labellingConfigOrDefault,
  type SemanticVocabulary,
  type SkosDocument,
  type WorkspaceId,
} from '../../models';
import { SKOS_FILE_EXTENSIONS } from '../semantic/skos-import';
import { busyButtonAttrs } from './busy-button';

/** What accepting a candidate would add besides its label. */
const candidateContext = (vocabulary: SemanticVocabulary, candidate: ConceptCandidate) => {
  const broader = vocabulary.concepts.find(({ uri }) => uri === candidate.broader);
  return [
    broader === undefined
      ? undefined
      : m(
          'span',
          t('semanticVocabulary', 'candidateBroader', {
            broader: Object.values(broader.prefLabels)[0] ?? broader.uri,
          }),
        ),
    candidate.examples === undefined || candidate.examples.length === 0
      ? undefined
      : m('details', [
          m('summary', t('semanticVocabulary', 'candidateExamples')),
          candidate.examples.map((example) => m('blockquote', example)),
        ]),
  ];
};

export interface SemanticVocabularyManagementAttrs {
  readonly client: SemanticClient;
  readonly workspaceId?: WorkspaceId;
  /** An attachment starts a background labelling job in the host. */
  readonly onAttached?: () => void;
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : t('semanticVocabulary', 'unknownError');
}

export const SemanticVocabularyManagement: FactoryComponent<
  SemanticVocabularyManagementAttrs
> = () => {
  let vocabularies: readonly SemanticVocabulary[] = [];
  let source = '';
  let loading = true;
  let busy = false;
  let importing = false;
  let error: string | undefined;
  let pendingDelete: string | undefined;
  let labellingDrafts: Record<string, LabellingConfig> = {};

  const draftFor = (vocabulary: SemanticVocabulary): LabellingConfig =>
    labellingDrafts[vocabulary.id] ?? labellingConfigOrDefault(vocabulary.labellingConfig);

  const updateDraft = (
    vocabulary: SemanticVocabulary,
    key: keyof LabellingConfig,
    value: number,
  ): void => {
    labellingDrafts = {
      ...labellingDrafts,
      [vocabulary.id]: { ...draftFor(vocabulary), [key]: value },
    };
  };

  const replaceVocabulary = (updated: SemanticVocabulary): void => {
    vocabularies = vocabularies.map((item) => (item.id === updated.id ? updated : item));
    labellingDrafts = {
      ...labellingDrafts,
      [updated.id]: labellingConfigOrDefault(updated.labellingConfig),
    };
  };

  const load = async (client: SemanticClient): Promise<void> => {
    loading = true;
    error = undefined;
    try {
      vocabularies = await client.listSemanticVocabularies();
      labellingDrafts = Object.fromEntries(
        vocabularies.map((vocabulary) => [
          vocabulary.id,
          labellingConfigOrDefault(vocabulary.labellingConfig),
        ]),
      );
    } catch (cause) {
      error = message(cause);
    } finally {
      loading = false;
      m.redraw();
    }
  };

  /** A file with several concept schemes, waiting for a choice. */
  let choice: { document: string; schemes: SkosDocument['schemes'] } | undefined;
  let unused: readonly string[] = [];

  const schemeChooser = (client: SemanticClient) => {
    if (choice === undefined) return undefined;
    const { document, schemes } = choice;
    const pick = (label: string, scheme: string) =>
      m(
        'button.btn-flat',
        {
          type: 'button',
          disabled: busy,
          'data-scheme': scheme,
          onclick: () => void importVocabulary(client, document, scheme),
        },
        label,
      );
    return m('div.fm-semantic-schemes', { role: 'group' }, [
      m('p', t('semanticVocabulary', 'chooseScheme')),
      ...schemes.map(({ uri, name, concepts }) =>
        pick(t('semanticVocabulary', 'schemeOption', { name, concepts }), uri),
      ),
      pick(t('semanticVocabulary', 'allSchemes'), ''),
    ]);
  };

  const importVocabulary = async (
    client: SemanticClient,
    document: string,
    scheme?: string,
  ): Promise<boolean> => {
    busy = true;
    importing = true;
    error = undefined;
    try {
      if (scheme === undefined) {
        const found = await client.inspectSemanticVocabulary(document);
        unused = found.unknownPredicates;
        if (found.schemes.length > 1) {
          choice = { document, schemes: found.schemes };
          return false;
        }
      }
      choice = undefined;
      const imported = await client.importSemanticVocabulary(
        document,
        scheme === '' ? undefined : scheme,
      );
      vocabularies = [...vocabularies, imported];
      labellingDrafts = {
        ...labellingDrafts,
        [imported.id]: labellingConfigOrDefault(imported.labellingConfig),
      };
      return true;
    } catch (cause) {
      error = message(cause);
      return false;
    } finally {
      busy = false;
      importing = false;
      m.redraw();
    }
  };

  const saveLabelling = async (
    client: SemanticClient,
    vocabulary: SemanticVocabulary,
  ): Promise<void> => {
    const labellingConfig = draftFor(vocabulary);
    if (!isLabellingConfigValid(labellingConfig)) {
      error = t('semanticVocabulary', 'labellingInvalid');
      m.redraw();
      return;
    }
    busy = true;
    error = undefined;
    try {
      const updated = await client.updateSemanticVocabularyLabelling({
        vocabularyId: vocabulary.id,
        labellingConfig,
      });
      replaceVocabulary(updated);
    } catch (cause) {
      error = message(cause);
    } finally {
      busy = false;
      m.redraw();
    }
  };

  const labellingControls = (client: SemanticClient, vocabulary: SemanticVocabulary) => {
    const config = draftFor(vocabulary);
    const fields = [
      ['spreadFactor', 'spreadFactor', 0, 100, 0.1],
      ['minScore', 'minScore', 0, 1, 0.05],
      ['maxConceptsPerChunk', 'maxConceptsPerChunk', 1, 32, 1],
    ] as const;
    return m('details.fm-semantic-labelling', [
      m('summary', t('semanticVocabulary', 'advancedLabelling')),
      m(
        'div.fm-semantic-labelling-fields',
        fields.map(([key, label, min, max, step]) =>
          m('label', [
            t('semanticVocabulary', label),
            m('input', {
              type: 'number',
              min,
              max,
              step,
              value: config[key],
              oninput: (event: InputEvent) => {
                const raw = (event.currentTarget as HTMLInputElement).value;
                updateDraft(vocabulary, key, raw === '' ? Number.NaN : Number(raw));
              },
            }),
          ]),
        ),
      ),
      m(
        'button.btn-flat',
        {
          type: 'button',
          disabled: busy,
          onclick: () => void saveLabelling(client, vocabulary),
        },
        t('semanticVocabulary', 'saveLabelling'),
      ),
    ]);
  };

  return {
    oninit: ({ attrs }) => void load(attrs.client),
    view: ({ attrs }) =>
      m('section.fm-semantic-vocabularies.col.s12', { 'aria-busy': loading || busy }, [
        m('p', t('semanticVocabulary', 'description')),
        m(
          'label.btn-flat.fm-semantic-vocabulary-file',
          { class: busy || loading ? 'disabled' : '' },
          [
            t('semanticVocabulary', 'chooseFile'),
            m('input', {
              type: 'file',
              accept: `${SKOS_FILE_EXTENSIONS.map((extension) => `.${extension}`).join(',')},text/turtle,application/rdf+xml,application/ld+json`,
              hidden: true,
              disabled: busy || loading,
              onchange: async (event: Event) => {
                const input = event.currentTarget as HTMLInputElement;
                const file = input.files?.[0];
                input.value = '';
                if (file === undefined) return;
                try {
                  await importVocabulary(attrs.client, await file.text());
                } catch (cause) {
                  error = message(cause);
                  m.redraw();
                }
              },
            }),
          ],
        ),
        m('label', { for: 'semantic-vocabulary-source' }, t('semanticVocabulary', 'importLabel')),
        m('textarea#semantic-vocabulary-source.materialize-textarea', {
          value: source,
          rows: 5,
          placeholder: t('semanticVocabulary', 'importPlaceholder'),
          oninput: (event: InputEvent) => {
            source = (event.currentTarget as HTMLTextAreaElement).value;
          },
        }),
        m(
          'button.btn',
          {
            type: 'button',
            ...busyButtonAttrs(importing),
            disabled: busy || loading || source.trim().length === 0,
            onclick: async () => {
              if (await importVocabulary(attrs.client, source)) {
                source = '';
                m.redraw();
              }
            },
          },
          t('semanticVocabulary', 'importAction'),
        ),
        schemeChooser(attrs.client),
        unused.length === 0
          ? undefined
          : m(
              'p.fm-semantic-unused',
              { role: 'status' },
              t('semanticVocabulary', 'keptUnused', { predicates: unused.join(', ') }),
            ),
        error ? m('p.fm-semantic-error', { role: 'alert' }, error) : undefined,
        loading
          ? m('p', { role: 'status' }, t('semanticVocabulary', 'loading'))
          : vocabularies.length === 0
            ? m('p', t('semanticVocabulary', 'empty'))
            : vocabularies.map((vocabulary) =>
                m('article.fm-semantic-vocabulary', { key: vocabulary.id }, [
                  m('h5', vocabulary.name),
                  m(
                    'p',
                    t('semanticVocabulary', 'summary', {
                      concepts: vocabulary.concepts.length,
                      pending: vocabulary.reviewQueue.filter(({ status }) => status === 'pending')
                        .length,
                    }),
                  ),
                  labellingControls(attrs.client, vocabulary),
                  m(
                    'button.btn-flat',
                    {
                      type: 'button',
                      onclick: async () => {
                        busy = true;
                        error = undefined;
                        try {
                          if (pendingDelete !== vocabulary.id) {
                            const impact = await attrs.client.deleteSemanticVocabulary(
                              vocabulary.id,
                              false,
                            );
                            if (impact.requiresConfirmation) {
                              pendingDelete = vocabulary.id;
                              return;
                            }
                          } else {
                            await attrs.client.deleteSemanticVocabulary(vocabulary.id, true);
                          }
                          vocabularies = vocabularies.filter(({ id }) => id !== vocabulary.id);
                          labellingDrafts = { ...labellingDrafts };
                          delete labellingDrafts[vocabulary.id];
                          pendingDelete = undefined;
                        } catch (cause) {
                          error = message(cause);
                        } finally {
                          busy = false;
                          m.redraw();
                        }
                      },
                    },
                    pendingDelete === vocabulary.id
                      ? t('semanticVocabulary', 'confirmDelete')
                      : t('semanticVocabulary', 'delete'),
                  ),
                  attrs.workspaceId && !vocabulary.workspaceIds.includes(attrs.workspaceId)
                    ? m(
                        'button.btn-flat',
                        {
                          type: 'button',
                          onclick: async () => {
                            busy = true;
                            try {
                              const updated = await attrs.client.attachSemanticVocabulary({
                                vocabularyId: vocabulary.id,
                                ...(attrs.workspaceId === undefined
                                  ? {}
                                  : { workspaceId: attrs.workspaceId }),
                              });
                              replaceVocabulary(updated);
                              attrs.onAttached?.();
                            } catch (cause) {
                              error = message(cause);
                            } finally {
                              busy = false;
                              m.redraw();
                            }
                          },
                        },
                        t('semanticVocabulary', 'attachWorkspace'),
                      )
                    : undefined,
                  m(
                    'ul.fm-semantic-concept-list',
                    vocabulary.concepts.map((concept) =>
                      m(
                        'li',
                        { key: concept.uri },
                        concept.prefLabels.en ??
                          concept.prefLabels.nl ??
                          Object.values(concept.prefLabels)[0] ??
                          concept.uri,
                      ),
                    ),
                  ),
                  vocabulary.reviewQueue
                    .filter(({ status }) => status === 'pending')
                    .map((candidate) =>
                      m('div.fm-semantic-candidate', { key: candidate.id }, [
                        m('strong', candidate.label),
                        m(
                          'span',
                          t('semanticVocabulary', 'candidateEvidence', {
                            confidence: Math.round(candidate.confidence * 100),
                            frequency: candidate.corpusFrequency,
                          }),
                        ),
                        candidateContext(vocabulary, candidate),
                        (['accept', 'reject'] as const).map((action) =>
                          m(
                            'button.btn-flat',
                            {
                              type: 'button',
                              onclick: async () => {
                                busy = true;
                                try {
                                  const updated = await attrs.client.reviewSemanticConceptCandidate(
                                    {
                                      vocabularyId: vocabulary.id,
                                      candidateId: candidate.id,
                                      action,
                                    },
                                  );
                                  replaceVocabulary(updated);
                                } catch (cause) {
                                  error = message(cause);
                                } finally {
                                  busy = false;
                                  m.redraw();
                                }
                              },
                            },
                            t('semanticVocabulary', action),
                          ),
                        ),
                      ]),
                    ),
                ]),
              ),
      ]),
  };
};
