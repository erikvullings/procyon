import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mockVocabularyThemes } from '../../api/client/mock-corpus-themes';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { setLocale } from '../../i18n';
import type { RagScope } from '../../models';
import { VocabularyThemesPanel } from './vocabulary-themes-view';

let root: HTMLElement;

const SCOPE = { kind: 'entireLibrary', label: 'Library', workspaceId: 'w' } as unknown as RagScope;

beforeEach(() => {
  setLocale('en');
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

describe('VocabularyThemesPanel', () => {
  it('shows the concept tree with counts and searches within a concept', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    const analyse = vi.spyOn(client, 'analyzeVocabularyThemes');
    const onSearchSources = vi.fn();
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: (passage) => m('li.passage', passage.title),
          onSearchSources,
        }),
    });
    await vi.waitFor(() => expect(analyse).toHaveBeenCalledOnce());
    await vi.waitFor(() => expect(root.textContent).toContain('Radicalisering'));
    expect(analyse.mock.calls[0]?.[0]).toMatchObject({ vocabularyId: 'v1' });
    expect(root.textContent).toContain('2 of 4 documents');

    // The child is nested under the expanded root; pick it to see its passages.
    const labels = [...root.querySelectorAll<HTMLButtonElement>('.fm-vocab-label')];
    labels.find((button) => button.textContent === 'Complotdenken')?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-vocab-details')?.textContent).toContain('Complotdenken');
    expect(root.querySelectorAll('li.passage').length).toBe(2);
    root.querySelector<HTMLButtonElement>('.fm-vocab-details button')?.click();
    expect(onSearchSources).toHaveBeenCalledWith(
      ['mock-source-a', 'mock-source-b'],
      'Complotdenken ',
    );
  });

  it('preserves the selected concept and nested expansion after an analyst decision', async () => {
    const client = new MockFileManagerClient();
    const rootUri = 'https://example.test/concepts/radicalisation';
    const childUri = 'https://example.test/concepts/conspiracy';
    await client.importSemanticVocabulary(
      JSON.stringify({
        format: 'procyon-skos-1',
        id: 'v1',
        name: 'Subversief',
        concepts: [
          {
            uri: rootUri,
            prefLabels: { en: 'Radicalisering' },
            broader: [],
            narrower: [childUri],
          },
          {
            uri: childUri,
            prefLabels: { en: 'Complotdenken' },
            broader: [rootUri],
            narrower: [],
          },
        ],
      }),
    );
    const themes = mockVocabularyThemes('v1');
    const child = themes.concepts.find((concept) => concept.conceptUri === childUri);
    const passage = child?.passages[0];
    if (child === undefined || passage === undefined) throw new Error('missing fixture');
    const grandchild = {
      ...child,
      conceptUri: 'https://example.test/concepts/grandchild',
      label: 'Grandchild concept',
      broader: [child.conceptUri],
      chunkCount: 0,
      documentCount: 0,
      ownChunkCount: 0,
      ownDocumentCount: 0,
      share: 0,
      maxConfidence: 0,
      passages: [],
      sourceIds: [],
    };
    const response = {
      outcome: 'ready' as const,
      themes: { ...themes, concepts: [...themes.concepts, grandchild] },
    };
    let resolveAnalysis!: (value: typeof response) => void;
    const pending = new Promise<typeof response>((resolve) => {
      resolveAnalysis = resolve;
    });
    const analyse = vi
      .spyOn(client, 'analyzeVocabularyThemes')
      .mockResolvedValueOnce(response)
      .mockReturnValueOnce(pending);
    const record = vi.spyOn(client, 'recordAnalystDecision');
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: (passage, _failed, decision) =>
            m('li.passage', [
              m('span', passage.title),
              decision === undefined
                ? undefined
                : m(
                    'button',
                    {
                      type: 'button',
                      'data-decision-confirm': '',
                      onclick: () => decision.onDecision('confirm'),
                    },
                    'Confirm',
                  ),
            ]),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Complotdenken'));

    const nestedToggle = root.querySelector<HTMLButtonElement>(
      '.fm-vocab-toggle[aria-label="Complotdenken"]',
    );
    if (nestedToggle === null) throw new Error('missing nested concept toggle');
    nestedToggle.click();
    m.redraw.sync();
    expect(root.textContent).toContain('Grandchild concept');
    const label = [...root.querySelectorAll<HTMLButtonElement>('.fm-vocab-label')].find(
      (button) => button.textContent === 'Complotdenken',
    );
    if (label === undefined) throw new Error('missing child concept');
    label.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-vocab-details')?.textContent).toContain('Complotdenken');

    const confirm = root.querySelector<HTMLButtonElement>(
      '.fm-vocab-details [data-decision-confirm]',
    );
    if (confirm === null) throw new Error('missing decision button');
    confirm.click();
    await vi.waitFor(() => expect(record).toHaveBeenCalledOnce());
    expect(record.mock.calls[0]?.[0]).toMatchObject({
      conceptUri: childUri,
      chunkHash: passage.chunkHash,
      decision: 'confirm',
    });
    await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(2));
    // Render the pending state before resolving so the final assertions cannot read stale DOM.
    m.redraw.sync();
    resolveAnalysis(response);
    await vi.waitFor(() => {
      expect(root.querySelector('.fm-vocab-details h4')?.textContent).toBe('Complotdenken');
      expect(
        root
          .querySelector('.fm-vocab-toggle[aria-label="Complotdenken"]')
          ?.getAttribute('aria-expanded'),
      ).toBe('true');
    });
    expect(root.textContent).toContain('Grandchild concept');
  });

  it('says how many passages did not fit as examples', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    vi.spyOn(client, 'analyzeVocabularyThemes').mockResolvedValue({
      outcome: 'ready',
      themes: mockVocabularyThemes('v1'),
    });
    vi.spyOn(client, 'recordAnalystDecision').mockResolvedValue({
      decisionsForConcept: 5,
    } as never);
    vi.spyOn(client, 'applyAnalystExamples').mockResolvedValue({ skippedExamples: 3 } as never);
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: (_passage, _failed, decision) =>
            m('li.passage', [
              m('button[data-decide]', { onclick: () => decision?.onDecision('confirm') }),
            ]),
          onSearchSources: vi.fn(),
        }),
    });
    const click = async (selector: string) => {
      await vi.waitFor(() =>
        expect(root.querySelector<HTMLButtonElement>(selector)?.disabled).toBe(false),
      );
      root.querySelector<HTMLButtonElement>(selector)?.click();
    };
    await vi.waitFor(() => expect(root.textContent).toContain('Complotdenken'));
    [...root.querySelectorAll<HTMLButtonElement>('.fm-vocab-label')]
      .find((button) => button.textContent === 'Complotdenken')
      ?.click();
    m.redraw.sync();

    await click('[data-decide]');
    await click('.fm-examples-prompt button');

    await vi.waitFor(() => expect(root.textContent).toContain('3 passages were not added'));
  });

  it('explains how to get a vocabulary when none exists', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([]);
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: () => m('li'),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('No SKOS vocabulary yet'));
  });

  it('does not analyse again when the parent repaints with an equal scope', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    const analyse = vi.spyOn(client, 'analyzeVocabularyThemes');
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          // A fresh object on every repaint, as the themes view builds it.
          scope: { ...SCOPE } as RagScope,
          renderPassage: () => m('li'),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Radicalisering'));
    for (let repaint = 0; repaint < 3; repaint += 1) m.redraw.sync();
    expect(analyse).toHaveBeenCalledOnce();
  });

  it('shows a partial-result notice instead of no matches for an empty truncated result', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    vi.spyOn(client, 'analyzeVocabularyThemes').mockResolvedValue({
      outcome: 'ready',
      themes: {
        ...mockVocabularyThemes('v1'),
        concepts: [],
        mapPoints: [],
        responseTruncated: true,
        mapPointsTruncated: true,
      },
    });
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: () => m('li'),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() =>
      expect(root.textContent).toContain('Some results were omitted because the response'),
    );
    expect(root.textContent).not.toContain('None of the vocabulary concepts matched');
  });

  it('keeps the genuine no-matches message for a complete empty result', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    const themes = mockVocabularyThemes('v1');
    vi.spyOn(client, 'analyzeVocabularyThemes').mockResolvedValue({
      outcome: 'ready',
      themes: {
        ...themes,
        concepts: themes.concepts.map((concept) => ({
          ...concept,
          chunkCount: 0,
          documentCount: 0,
          ownChunkCount: 0,
          ownDocumentCount: 0,
        })),
        mapPoints: [],
      },
    });
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: () => m('li'),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() =>
      expect(root.textContent).toContain('None of the vocabulary concepts matched'),
    );
    expect(root.textContent).not.toContain('Some results were omitted because the response');
  });

  it('clears stale results and suppresses queued concept searches during reanalysis', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    const initial: Awaited<ReturnType<MockFileManagerClient['analyzeVocabularyThemes']>> = {
      outcome: 'ready',
      themes: mockVocabularyThemes('v1'),
    };
    let resolveAnalysis!: (value: typeof initial) => void;
    const pending = new Promise<typeof initial>((resolve) => {
      resolveAnalysis = resolve;
    });
    const analyse = vi
      .spyOn(client, 'analyzeVocabularyThemes')
      .mockResolvedValueOnce(initial)
      .mockReturnValueOnce(pending);
    const onSearchSources = vi.fn();
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: () => m('li'),
          onSearchSources,
        }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Radicalisering'));
    const labels = [...root.querySelectorAll<HTMLButtonElement>('.fm-vocab-label')];
    labels.find((button) => button.textContent === 'Complotdenken')?.click();
    m.redraw.sync();
    const oldSearch = root.querySelector<HTMLButtonElement>('.fm-vocab-details button');
    if (oldSearch === null) throw new Error('missing concept search button');

    const include = root.querySelector<HTMLInputElement>('.fm-facet-filter-include');
    if (include === null) throw new Error('missing source filter');
    include.value = 'mock-source-a';
    include.dispatchEvent(new InputEvent('input', { bubbles: true }));
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-facet-filters-apply')?.click();
    await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(2));
    m.redraw.sync();
    expect(root.querySelector('.fm-vocab-layout')).toBeNull();

    // Model a click already queued when the old details were removed.
    oldSearch.disabled = false;
    oldSearch.click();
    expect(onSearchSources).not.toHaveBeenCalled();

    resolveAnalysis(initial);
    await vi.waitFor(() => expect(root.querySelector('.fm-vocab-layout')).not.toBeNull());
    oldSearch.disabled = false;
    oldSearch.click();
    expect(onSearchSources).not.toHaveBeenCalled();
  });

  it('explains when the filtered vocabulary population has no content', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    vi.spyOn(client, 'analyzeVocabularyThemes').mockResolvedValue({
      outcome: 'noContent',
      themes: null,
    });
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: () => m('li'),
          onSearchSources: vi.fn(),
        }),
    });

    await vi.waitFor(() =>
      expect(root.textContent).toContain('No indexed documents are available in this scope.'),
    );
    expect(root.querySelector('.fm-vocab-layout')).toBeNull();
  });

  it('re-fetches the exact seed string after a regular-list decision updates precision', async () => {
    const client = new MockFileManagerClient();
    const rootUri = 'https://example.test/concepts/radicalisation';
    const childUri = 'https://example.test/concepts/conspiracy';
    await client.importSemanticVocabulary(
      JSON.stringify({
        format: 'procyon-skos-1',
        id: 'v1',
        name: 'Subversief',
        concepts: [
          {
            uri: rootUri,
            prefLabels: { en: 'Radicalisering' },
            broader: [],
            narrower: [childUri],
          },
          {
            uri: childUri,
            prefLabels: { en: 'Complotdenken' },
            broader: [rootUri],
            narrower: [],
          },
        ],
      }),
    );
    const sampleConceptHits = client.sampleConceptHits.bind(client);
    const maximumSeed = '18446744073709551615';
    const sample = vi
      .spyOn(client, 'sampleConceptHits')
      .mockImplementationOnce((request) => sampleConceptHits({ ...request, seed: maximumSeed }));
    const record = vi.spyOn(client, 'recordAnalystDecision');
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: (passage, _failed, decision) =>
            m('li.fm-themes-passage', [
              m('span', passage.title),
              decision === undefined
                ? undefined
                : m(
                    'button',
                    {
                      type: 'button',
                      'data-decision-confirm': '',
                      onclick: () => decision.onDecision('confirm'),
                    },
                    'Confirm',
                  ),
            ]),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Complotdenken'));
    const label = [...root.querySelectorAll<HTMLButtonElement>('.fm-vocab-label')].find(
      (button) => button.textContent === 'Complotdenken',
    );
    if (label === undefined) throw new Error('missing child concept');
    label.click();
    m.redraw.sync();
    const review = root.querySelector<HTMLButtonElement>('.fm-review-sample');
    if (review === null) throw new Error('missing review-sample action');
    review.click();
    await vi.waitFor(() => expect(sample).toHaveBeenCalledTimes(1));
    const first = await sample.mock.results[0]?.value;
    if (first === undefined) throw new Error('missing sample response');
    expect(first.seed).toBe(maximumSeed);
    expect(typeof first.seed).toBe('string');
    await vi.waitFor(() => expect(root.textContent).toContain('Not yet reviewed'));
    const confirm = root.querySelector<HTMLButtonElement>(
      '.fm-vocab-details > ul.fm-themes-passages [data-decision-confirm]',
    );
    if (confirm === null) throw new Error('missing sampled decision action');
    confirm.click();
    await vi.waitFor(() => expect(record).toHaveBeenCalledOnce());
    await vi.waitFor(() => expect(sample).toHaveBeenCalledTimes(2));
    expect(sample.mock.calls[1]?.[0]).toMatchObject({
      seed: maximumSeed,
      sampleSize: first.requested,
    });
    expect(typeof sample.mock.calls[1]?.[0].seed).toBe('string');
    await vi.waitFor(() => expect(root.textContent).toContain('Precision 100%'));
    expect(root.textContent).toContain('n = 1');

    // Leaving the concept and coming back re-reads the stored sample and its precision.
    const other = [...root.querySelectorAll<HTMLButtonElement>('.fm-vocab-label')].find(
      (button) => button.textContent === 'Radicalisering',
    );
    if (other === undefined) throw new Error('missing root concept');
    other.click();
    m.redraw.sync();
    expect(root.textContent).not.toContain('Precision 100%');
    [...root.querySelectorAll<HTMLButtonElement>('.fm-vocab-label')]
      .find((button) => button.textContent === 'Complotdenken')
      ?.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('button.fm-review-sample')?.click();
    await vi.waitFor(() => expect(sample).toHaveBeenCalledTimes(3));
    expect(sample.mock.calls[2]?.[0].seed).toBeUndefined();
    await vi.waitFor(() => expect(root.textContent).toContain('Precision 100%'));

    // A new sample is an explicit choice.
    const redraw = root.querySelector<HTMLButtonElement>('button.fm-redraw-sample');
    if (redraw === null) throw new Error('missing new-sample action');
    redraw.click();
    await vi.waitFor(() => expect(sample).toHaveBeenCalledTimes(4));
    const seed = sample.mock.calls[3]?.[0].seed;
    expect(seed).toMatch(/^[0-9]+$/u);
    expect(seed).not.toBe(maximumSeed);
    await vi.waitFor(() => expect(root.textContent).toContain('Not yet reviewed'));
  });

  it('does not refresh a sample when the decision belongs to another concept', async () => {
    const client = new MockFileManagerClient();
    const rootUri = 'https://example.test/concepts/radicalisation';
    const childUri = 'https://example.test/concepts/conspiracy';
    await client.importSemanticVocabulary(
      JSON.stringify({
        format: 'procyon-skos-1',
        id: 'v1',
        name: 'Subversief',
        concepts: [
          {
            uri: rootUri,
            prefLabels: { en: 'Radicalisering' },
            broader: [],
            narrower: [childUri],
          },
          {
            uri: childUri,
            prefLabels: { en: 'Complotdenken' },
            broader: [rootUri],
            narrower: [],
          },
        ],
      }),
    );
    const sample = vi.spyOn(client, 'sampleConceptHits');
    const record = vi.spyOn(client, 'recordAnalystDecision');
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: (passage, _failed, decision) =>
            m('li.fm-themes-passage', [
              m('span', passage.title),
              decision === undefined
                ? undefined
                : m(
                    'button',
                    {
                      type: 'button',
                      'data-decision-confirm': '',
                      onclick: () => decision.onDecision('confirm'),
                    },
                    'Confirm',
                  ),
            ]),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Radicalisering'));
    const label = [...root.querySelectorAll<HTMLButtonElement>('.fm-vocab-label')].find(
      (button) => button.textContent === 'Radicalisering',
    );
    if (label === undefined) throw new Error('missing root concept');
    label.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-review-sample')?.click();
    await vi.waitFor(() => expect(sample).toHaveBeenCalledTimes(1));
    await vi.waitFor(() => expect(root.querySelector('.fm-review-sample')).not.toBeNull());

    // The root's regular passages retain the child as their original concept. Deciding one
    // must not refresh the root sample, because that is a different review cohort.
    const confirm = root.querySelector<HTMLButtonElement>(
      '.fm-vocab-details > ul.fm-themes-passages [data-decision-confirm]',
    );
    if (confirm === null) throw new Error('missing regular-list decision action');
    confirm.click();
    await vi.waitFor(() => expect(record).toHaveBeenCalledOnce());
    expect(record.mock.calls[0]?.[0]).toMatchObject({ conceptUri: childUri });
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLButtonElement>('.fm-review-sample')?.disabled).toBe(false),
    );
    expect(sample).toHaveBeenCalledTimes(1);
  });

  it('does not re-fetch an old sample after the scope changes during a decision', async () => {
    const client = new MockFileManagerClient();
    const rootUri = 'https://example.test/concepts/radicalisation';
    const childUri = 'https://example.test/concepts/conspiracy';
    await client.importSemanticVocabulary(
      JSON.stringify({
        format: 'procyon-skos-1',
        id: 'v1',
        name: 'Subversief',
        concepts: [
          {
            uri: rootUri,
            prefLabels: { en: 'Radicalisering' },
            broader: [],
            narrower: [childUri],
          },
          {
            uri: childUri,
            prefLabels: { en: 'Complotdenken' },
            broader: [rootUri],
            narrower: [],
          },
        ],
      }),
    );
    const sample = vi.spyOn(client, 'sampleConceptHits');
    let resolveDecision!: (value: never) => void;
    const pendingDecision = new Promise<never>((resolve) => {
      resolveDecision = resolve;
    });
    const record = vi.spyOn(client, 'recordAnalystDecision').mockReturnValue(pendingDecision);
    const analyse = vi.spyOn(client, 'analyzeVocabularyThemes');
    let scope = SCOPE;
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope,
          renderPassage: (passage, _failed, decision) =>
            m('li.fm-themes-passage', [
              m('span', passage.title),
              decision === undefined
                ? undefined
                : m(
                    'button',
                    {
                      type: 'button',
                      'data-decision-confirm': '',
                      onclick: () => decision.onDecision('confirm'),
                    },
                    'Confirm',
                  ),
            ]),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Complotdenken'));
    const label = [...root.querySelectorAll<HTMLButtonElement>('.fm-vocab-label')].find(
      (button) => button.textContent === 'Complotdenken',
    );
    if (label === undefined) throw new Error('missing child concept');
    label.click();
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-review-sample')?.click();
    await vi.waitFor(() => expect(sample).toHaveBeenCalledTimes(1));
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-review-passages [data-decision-confirm]')).not.toBeNull(),
    );
    const confirm = root.querySelector<HTMLButtonElement>(
      '.fm-review-passages [data-decision-confirm]',
    );
    if (confirm === null) throw new Error('missing sampled decision action');
    confirm.click();
    await vi.waitFor(() => expect(record).toHaveBeenCalledOnce());

    scope = { ...SCOPE, label: 'Changed library' };
    m.redraw.sync();
    resolveDecision({ decisionsForConcept: 1 } as never);
    await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(2));
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLButtonElement>('.fm-review-sample')?.disabled).toBe(false),
    );
    expect(sample).toHaveBeenCalledTimes(1);
  });
});

describe('VocabularyThemesPanel map as a list (task 0530)', () => {
  it('offers the map points as a sortable table', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: (passage) => m('li.passage', passage.title),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => {
      m.redraw.sync();
      expect(root.querySelector('.fm-vocab-map [data-view="list"]')).not.toBeNull();
    });
    root.querySelector<HTMLButtonElement>('.fm-vocab-map [data-view="list"]')?.click();
    m.redraw.sync();

    expect(root.querySelector('.fm-vocab-map canvas')).toBeNull();
    expect(root.querySelectorAll('.fm-vocab-map thead th[aria-sort]')).toHaveLength(3);
    expect(root.querySelectorAll('.fm-vocab-map tbody tr').length).toBeGreaterThan(0);
  });

  it('reads the themes again once the labelling job publishes', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    const analyse = vi.spyOn(client, 'analyzeVocabularyThemes');
    const job = { vocabularyId: 'v1', name: 'Subversief', done: 1, total: 4, cancelled: false };
    const jobs = vi
      .spyOn(client, 'getLabellingJobs')
      .mockResolvedValue({ jobs: [{ ...job, running: true, published: 0 }] });
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: (passage) => m('li.passage', passage.title),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('1 of 4 passages'));
    expect(analyse).toHaveBeenCalledOnce();
    expect(analyse.mock.calls[0]?.[0]).toMatchObject({ backgroundLabelling: true });

    jobs.mockResolvedValue({ jobs: [{ ...job, running: false, published: 1 }] });
    await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(2), { timeout: 3_000 });
    await vi.waitFor(() => expect(root.textContent).not.toContain('Labels are updating'));
  });
});
