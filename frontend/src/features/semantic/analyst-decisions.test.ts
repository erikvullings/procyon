import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  mockChunkHash,
  mockConceptPassage,
  mockVocabularyThemes,
} from '../../api/client/mock-corpus-themes';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { setLocale } from '../../i18n';
import type { RagScope } from '../../models';
import { ThemesView } from './themes-view';

const ROOT = 'https://example.test/concepts/radicalisation';
const CHILD = 'https://example.test/concepts/conspiracy';
const UNUSED = 'https://example.test/concepts/unused';
const SCOPE = {
  kind: 'entireLibrary',
  label: 'Library',
  workspaceId: 'w',
} as unknown as RagScope;
const VOCABULARY = JSON.stringify({
  format: 'procyon-skos-1',
  id: 'v1',
  name: 'Topics',
  concepts: [
    {
      uri: ROOT,
      prefLabels: { en: 'Radicalisering' },
      altLabels: {},
      definitions: {},
      broader: [],
      narrower: [CHILD],
      related: [],
    },
    {
      uri: CHILD,
      prefLabels: { en: 'Complotdenken' },
      altLabels: {},
      definitions: {},
      broader: [ROOT],
      narrower: [],
      related: [],
    },
    {
      uri: UNUSED,
      prefLabels: { en: 'Geweld' },
      altLabels: {},
      definitions: {},
      broader: [],
      narrower: [],
      related: [],
    },
  ],
});

let root: HTMLElement;

beforeEach(() => {
  setLocale('en');
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
  vi.restoreAllMocks();
});

async function seedVocabulary(client: MockFileManagerClient): Promise<void> {
  await client.importSemanticVocabulary(VOCABULARY);
}

function mountThemes(client: MockFileManagerClient): void {
  m.mount(root, {
    view: () =>
      m(ThemesView, {
        client,
        scopes: [SCOPE],
        onOpenPassage: vi.fn(),
        onSearchSources: vi.fn(),
      }),
  });
}

async function openVocabulary(): Promise<void> {
  const mode = [...root.querySelectorAll<HTMLButtonElement>('.fm-themes-mode')].find(
    (button) => button.textContent === 'By vocabulary',
  );
  if (mode === undefined) throw new Error('missing By vocabulary mode');
  mode.click();
  m.redraw.sync();
  await vi.waitFor(() => expect(root.querySelector('.fm-vocab-tree')).not.toBeNull());
}

async function selectChild(): Promise<void> {
  await vi.waitFor(() => expect(root.querySelector('.fm-vocab-tree')).not.toBeNull());
  const label = [...root.querySelectorAll<HTMLButtonElement>('.fm-vocab-label')].find(
    (button) => button.textContent === 'Complotdenken',
  );
  if (label === undefined) throw new Error('missing child concept');
  label.click();
  m.redraw.sync();
  await vi.waitFor(() => expect(root.querySelector('.fm-vocab-details')).not.toBeNull());
}

function passages(): HTMLLIElement[] {
  return [...root.querySelectorAll<HTMLLIElement>('.fm-vocab-details li.fm-themes-passage')];
}

describe('analyst decisions', () => {
  it('mock applies Confirm/Reject examples once and latest-wins overrides counts', async () => {
    const client = new MockFileManagerClient();
    await seedVocabulary(client);
    const request = { scope: SCOPE, vocabularyId: 'v1', facets: [] };
    const initial = await client.analyzeVocabularyThemes(request);
    if (initial.themes === null || initial.themes === undefined) throw new Error('missing themes');
    const child = initial.themes.concepts.find((concept) => concept.conceptUri === CHILD);
    if (child === undefined || child.passages.length < 2) throw new Error('missing passages');
    const before = child.chunkCount;
    const [first, second] = child.passages;
    if (first === undefined || second === undefined) throw new Error('missing passages');
    const identity = (passage: (typeof child.passages)[number]) => ({
      scope: SCOPE,
      vocabularyId: 'v1',
      conceptUri: CHILD,
      recordId: passage.passage.chunkId,
      chunkHash: passage.chunkHash ?? '',
      facets: [],
    });
    await client.recordAnalystDecision({ ...identity(first), decision: 'confirm' });
    await client.recordAnalystDecision({ ...identity(second), decision: 'reject' });
    const after = await client.analyzeVocabularyThemes(request);
    const overridden = after.themes?.concepts.find((concept) => concept.conceptUri === CHILD);
    expect(overridden?.chunkCount).toBe(before - 1);
    expect(overridden?.passages.some((passage) => passage.decision === 'confirm')).toBe(true);

    const applied = await client.applyAnalystExamples({
      scope: SCOPE,
      vocabularyId: 'v1',
      conceptUri: CHILD,
      facets: [],
    });
    expect(applied.positiveExamples).toBe(1);
    expect(applied.negativeExamples).toBe(1);
    expect(applied.revision).toBe(2);
    const vocabularies = await client.listSemanticVocabularies();
    const concept = vocabularies[0]?.concepts.find(({ uri }) => uri === CHILD);
    expect(concept?.example).toEqual([first.passage.excerpt]);
    expect(concept?.procyonNegativeExample).toEqual([second.passage.excerpt]);

    const repeated = await client.applyAnalystExamples({
      scope: SCOPE,
      vocabularyId: 'v1',
      conceptUri: CHILD,
      facets: [],
    });
    expect(repeated.revision).toBe(2);

    await client.recordAnalystDecision({ ...identity(first), decision: 'reject' });
    const latest = await client.analyzeVocabularyThemes(request);
    expect(
      latest.themes?.concepts.find((concept) => concept.conceptUri === CHILD)?.chunkCount,
    ).toBe(before - 2);
  });

  it('mock reassigns counts without creating examples', async () => {
    const client = new MockFileManagerClient();
    await seedVocabulary(client);
    const request = { scope: SCOPE, vocabularyId: 'v1', facets: [] };
    const initial = await client.analyzeVocabularyThemes(request);
    const child = initial.themes?.concepts.find((concept) => concept.conceptUri === CHILD);
    const passage = child?.passages[0];
    if (child === undefined || passage === undefined) throw new Error('missing passage');
    const rootPassage = initial.themes?.concepts.find((concept) => concept.conceptUri === ROOT)
      ?.passages[0];
    expect(rootPassage?.originalConceptUri).toBe(CHILD);
    const before = child.chunkCount;
    const unusedBefore =
      initial.themes?.concepts.find((concept) => concept.conceptUri === UNUSED)?.chunkCount ?? 0;
    await client.recordAnalystDecision({
      scope: SCOPE,
      vocabularyId: 'v1',
      conceptUri: CHILD,
      recordId: passage.passage.chunkId,
      chunkHash: passage.chunkHash ?? '',
      decision: 'reassign',
      targetConceptUri: UNUSED,
      facets: [],
    });
    const after = await client.analyzeVocabularyThemes(request);
    expect(after.themes?.concepts.find((concept) => concept.conceptUri === CHILD)?.chunkCount).toBe(
      before - 1,
    );
    expect(
      after.themes?.concepts.find((concept) => concept.conceptUri === UNUSED)?.chunkCount,
    ).toBe(unusedBefore + 1);
    const applied = await client.applyAnalystExamples({
      scope: SCOPE,
      vocabularyId: 'v1',
      conceptUri: CHILD,
      facets: [],
    });
    expect(applied.positiveExamples).toBe(0);
    expect(applied.negativeExamples).toBe(0);
    expect(applied.revision).toBe(1);
  });

  it('mock accepts and applies decisions for active non-top concept chunks', async () => {
    const client = new MockFileManagerClient();
    await seedVocabulary(client);
    const request = { scope: SCOPE, vocabularyId: 'v1', facets: [] };
    const initial = await client.analyzeVocabularyThemes(request);
    const child = initial.themes?.concepts.find((concept) => concept.conceptUri === CHILD);
    const passage = mockConceptPassage(CHILD, 'chunk-2');
    if (child === undefined || passage === undefined) throw new Error('missing active chunk');
    expect(child.passages.some(({ passage }) => passage.chunkId === 'chunk-2')).toBe(false);
    await client.recordAnalystDecision({
      scope: SCOPE,
      vocabularyId: 'v1',
      conceptUri: CHILD,
      recordId: 'chunk-2',
      chunkHash: mockChunkHash('chunk-2'),
      decision: 'reject',
      facets: [],
    });
    const after = await client.analyzeVocabularyThemes(request);
    expect(after.themes?.concepts.find((concept) => concept.conceptUri === CHILD)?.chunkCount).toBe(
      child.chunkCount - 1,
    );
    const applied = await client.applyAnalystExamples({
      scope: SCOPE,
      vocabularyId: 'v1',
      conceptUri: CHILD,
      facets: [],
    });
    expect(applied.negativeExamples).toBe(1);
  });

  it('shows controls only for vocabulary passages and supports buttons, keys and reassignment', async () => {
    const client = new MockFileManagerClient();
    await seedVocabulary(client);
    const record = vi.spyOn(client, 'recordAnalystDecision');
    const analyse = vi.spyOn(client, 'analyzeVocabularyThemes');
    mountThemes(client);
    await vi.waitFor(() => expect(root.querySelector('.fm-themes-row')).not.toBeNull());
    (root.querySelector('.fm-themes-row') as HTMLButtonElement).click();
    m.redraw.sync();
    expect(root.querySelector('[data-decision-confirm]')).toBeNull();

    await openVocabulary();
    await selectChild();
    expect(passages().length).toBeGreaterThan(0);
    expect(root.querySelector('[data-decision-confirm]')).not.toBeNull();
    expect(root.querySelector('[data-decision-reject]')).not.toBeNull();
    expect(root.querySelector('[data-decision-reassign]')).not.toBeNull();

    passages()[0]?.querySelector<HTMLButtonElement>('[data-decision-confirm]')?.click();
    await vi.waitFor(() => expect(record).toHaveBeenCalledTimes(1));
    expect(record.mock.calls[0]?.[0]).toMatchObject({
      vocabularyId: 'v1',
      conceptUri: CHILD,
      decision: 'confirm',
    });
    await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(2));

    await selectChild();
    const keyboardRow = passages()[0];
    if (keyboardRow === undefined) throw new Error('missing keyboard row');
    keyboardRow.focus();
    keyboardRow.dispatchEvent(new KeyboardEvent('keydown', { key: 'n', bubbles: true }));
    await vi.waitFor(() => expect(record).toHaveBeenCalledTimes(2));
    expect(record.mock.calls[1]?.[0].decision).toBe('reject');
    await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(3));

    await selectChild();
    const reassignRow = passages()[0];
    if (reassignRow === undefined) throw new Error('missing reassignment row');
    reassignRow.focus();
    reassignRow.dispatchEvent(new KeyboardEvent('keydown', { key: 'c', bubbles: true }));
    m.redraw.sync();
    const picker = root.querySelector<HTMLSelectElement>('select.fm-passage-reassign');
    if (picker === null) throw new Error('missing reassignment picker');
    picker.value = UNUSED;
    picker.dispatchEvent(new Event('change', { bubbles: true }));
    await vi.waitFor(() => expect(record).toHaveBeenCalledTimes(3));
    expect(record.mock.calls[2]?.[0]).toMatchObject({
      decision: 'reassign',
      targetConceptUri: UNUSED,
    });
  });

  it('ignores queued decisions from a stale passage result', async () => {
    const client = new MockFileManagerClient();
    await seedVocabulary(client);
    const record = vi.spyOn(client, 'recordAnalystDecision');
    type AnalyzeResponse = Awaited<ReturnType<MockFileManagerClient['analyzeVocabularyThemes']>>;
    const initial: AnalyzeResponse = {
      outcome: 'ready',
      themes: mockVocabularyThemes('v1'),
    };
    let resolveAnalysis!: (response: AnalyzeResponse) => void;
    const pending = new Promise<AnalyzeResponse>((resolve) => {
      resolveAnalysis = resolve;
    });
    const analyse = vi
      .spyOn(client, 'analyzeVocabularyThemes')
      .mockResolvedValueOnce(initial)
      .mockReturnValueOnce(pending);
    mountThemes(client);
    await openVocabulary();
    await selectChild();
    const staleDecision = root.querySelector<HTMLButtonElement>('[data-decision-confirm]');
    if (staleDecision === null) throw new Error('missing stale decision button');

    const include = root.querySelector<HTMLInputElement>('.fm-facet-filter-include');
    if (include === null) throw new Error('missing source filter');
    include.value = 'mock-source-a';
    include.dispatchEvent(new InputEvent('input', { bubbles: true }));
    m.redraw.sync();
    root.querySelector<HTMLButtonElement>('.fm-facet-filters-apply')?.click();
    await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(2));
    resolveAnalysis(initial);
    await vi.waitFor(() => expect(root.querySelector('.fm-vocab-tree')).not.toBeNull());

    staleDecision.disabled = false;
    staleDecision.click();
    await Promise.resolve();
    expect(record).not.toHaveBeenCalled();
  });

  it.each(['accept', 'decline'] as const)(
    'offers example application at five decisions, not before, and handles %s',
    async (action) => {
      const client = new MockFileManagerClient();
      await seedVocabulary(client);
      const base = mockVocabularyThemes('v1');
      const child = base.concepts.find((concept) => concept.conceptUri === CHILD);
      const template = child?.passages[0];
      if (child === undefined || template === undefined) throw new Error('missing fixture');
      child.passages = Array.from({ length: 5 }, (_, index) => ({
        ...template,
        chunkHash: mockChunkHash(`decision-${index}`),
        originalConceptUri: CHILD,
        passage: { ...template.passage, chunkId: `decision-${index}` },
      }));
      vi.spyOn(client, 'analyzeVocabularyThemes').mockResolvedValue({
        outcome: 'ready',
        themes: base,
      });
      let count = 0;
      vi.spyOn(client, 'recordAnalystDecision').mockImplementation(async (request) => {
        count += 1;
        return {
          decision: {
            vocabularyId: request.vocabularyId,
            conceptUri: request.conceptUri,
            recordId: request.recordId,
            chunkHash: request.chunkHash,
            decision: request.decision,
            ...(request.targetConceptUri == null
              ? {}
              : { targetConceptUri: request.targetConceptUri }),
            atMs: Date.now(),
          },
          decisionsForConcept: count,
        };
      });
      const apply = vi.spyOn(client, 'applyAnalystExamples').mockResolvedValue({
        vocabularyId: 'v1',
        conceptUri: CHILD,
        positiveExamples: 1,
        negativeExamples: 0,
        skippedExamples: 0,
        revision: 2,
      });
      const analyse = vi.spyOn(client, 'analyzeVocabularyThemes');
      mountThemes(client);
      await openVocabulary();

      for (let index = 0; index < 5; index += 1) {
        await selectChild();
        const row = passages()[index];
        if (row === undefined) throw new Error(`missing passage ${index}`);
        row.querySelector<HTMLButtonElement>('[data-decision-confirm]')?.click();
        await vi.waitFor(() => expect(count).toBe(index + 1));
        await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(index + 2));
        if (index < 4) expect(root.querySelector('.fm-examples-prompt')).toBeNull();
      }
      await vi.waitFor(() => expect(root.querySelector('.fm-examples-prompt')).not.toBeNull());
      expect(root.querySelector('.fm-examples-prompt')?.textContent).toContain('5 decisions');
      if (action === 'accept') {
        root.querySelector<HTMLButtonElement>('.fm-examples-prompt button')?.click();
        await vi.waitFor(() => expect(apply).toHaveBeenCalledOnce());
        await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(7));
      } else {
        root.querySelectorAll<HTMLButtonElement>('.fm-examples-prompt button')[1]?.click();
        await vi.waitFor(() => expect(root.querySelector('.fm-examples-prompt')).toBeNull());
        await selectChild();
        passages()[0]?.querySelector<HTMLButtonElement>('[data-decision-confirm]')?.click();
        await vi.waitFor(() => expect(count).toBe(6));
        await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(7));
        expect(apply).not.toHaveBeenCalled();
      }
      await vi.waitFor(() => expect(root.querySelector('.fm-examples-prompt')).toBeNull());
    },
  );
});
