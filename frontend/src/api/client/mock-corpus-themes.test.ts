import { describe, expect, it } from 'vitest';

import type { RagScope } from '../../models';
import { mockCorpusThemes, mockVocabularyThemes } from './mock-corpus-themes';
import { MockFileManagerClient } from './mock-file-manager-client';

const SCOPE = {
  kind: 'entireLibrary',
  workspaceId: 'workspace-1',
  label: 'Library',
  selectedFiles: [],
  semanticSourceIds: [],
  enrolledRootIds: [],
} as unknown as RagScope;

const sourceFilter = (sourceId: string) => ({ key: 'source', op: 'eq' as const, value: sourceId });

async function expectInvalidFacet(promise: Promise<unknown>): Promise<void> {
  const error = await promise.then(
    () => null,
    (cause: unknown) => cause,
  );
  expect(error).toMatchObject({ code: 'invalidRequest' });
  expect((error as { details?: { reason?: string } } | null)?.details?.reason).not.toBe(
    'corpusThemesStale',
  );
}

describe('mock corpus themes', () => {
  it('describes every chunk exactly once and never exposes vectors', () => {
    const themes = mockCorpusThemes();
    const assigned = themes.themes.reduce((total, theme) => total + theme.chunkCount, 0);
    expect(assigned + themes.noTheme.chunkCount).toBe(themes.chunkCount);
    expect(themes.themes.map((theme) => theme.id)).toEqual([0, 1, 2]);
    expect(
      themes.themes.every((theme, index, all) => {
        const previous = all[index - 1];
        return previous === undefined || previous.chunkCount >= theme.chunkCount;
      }),
    ).toBe(true);
    expect(JSON.stringify(themes)).not.toMatch(/"(vector|embedding|centroid)s?"\s*:/i);
  });

  it('mixtures reference known themes and sum to one', () => {
    const themes = mockCorpusThemes();
    const ids = new Set(themes.themes.map((theme) => theme.id));
    for (const mixture of themes.documentMixtures) {
      const total = mixture.shares.reduce((sum, share) => sum + share.share, 0);
      expect(total).toBeCloseTo(1, 5);
      for (const share of mixture.shares) {
        expect(share.theme === null || share.theme === undefined || ids.has(share.theme)).toBe(
          true,
        );
      }
    }
  });

  it('derives every corpus projection from the same canonical chunks', () => {
    const themes = mockCorpusThemes();
    expect(themes.chunkCount).toBe(30);
    expect(themes.documentCount).toBe(4);
    expect(themes.mapPoints).toHaveLength(30);
    expect(
      themes.themes.map((theme) => ({
        id: theme.id,
        chunks: theme.chunkCount,
        documents: theme.documentCount,
        passages: theme.passages.map((entry) => entry.chunkId),
      })),
    ).toEqual([
      { id: 0, chunks: 10, documents: 2, passages: ['chunk-a'] },
      { id: 1, chunks: 8, documents: 1, passages: ['chunk-b'] },
      { id: 2, chunks: 5, documents: 2, passages: ['chunk-c'] },
    ]);
    expect(themes.noTheme).toMatchObject({ chunkCount: 7, documentCount: 3 });
    expect(themes.noTheme.passages.map((entry) => entry.chunkId)).toEqual(['chunk-d']);
    expect(
      themes.documentMixtures.map((mixture) => ({
        sourceId: mixture.sourceId,
        chunks: mixture.chunkCount,
        shares: mixture.shares.map((share) => [share.theme, share.chunkCount]),
      })),
    ).toEqual([
      {
        sourceId: 'mock-source-a',
        chunks: 12,
        shares: [
          [0, 9],
          [2, 2],
          [null, 1],
        ],
      },
      {
        sourceId: 'mock-source-b',
        chunks: 12,
        shares: [
          [1, 8],
          [2, 3],
          [0, 1],
        ],
      },
      {
        sourceId: 'mock-source-c',
        chunks: 3,
        shares: [[null, 3]],
      },
      {
        sourceId: 'mock-source-d',
        chunks: 3,
        shares: [[null, 3]],
      },
    ]);
  });

  it('keeps corpus counts, mixtures, passages and sources exact for both sources', () => {
    const expected = {
      'mock-source-a': {
        ids: [
          'chunk-a',
          'chunk-1',
          'chunk-2',
          'chunk-3',
          'chunk-4',
          'chunk-5',
          'chunk-6',
          'chunk-7',
          'chunk-8',
          'chunk-21',
          'chunk-22',
          'chunk-d',
        ],
        themes: [
          [0, 9],
          [2, 2],
        ],
        noTheme: 1,
        passages: ['chunk-a', 'chunk-21', 'chunk-d'],
      },
      'mock-source-b': {
        ids: [
          'chunk-9',
          'chunk-b',
          'chunk-11',
          'chunk-12',
          'chunk-13',
          'chunk-14',
          'chunk-15',
          'chunk-16',
          'chunk-17',
          'chunk-c',
          'chunk-19',
          'chunk-20',
        ],
        themes: [
          [1, 8],
          [2, 3],
          [0, 1],
        ],
        noTheme: 0,
        passages: ['chunk-b', 'chunk-c', 'chunk-9'],
      },
    } as const;

    for (const [sourceId, expectation] of Object.entries(expected)) {
      const themes = mockCorpusThemes([sourceFilter(sourceId)]);
      const expectedIds: readonly string[] = expectation.ids;
      expect(themes.chunkCount).toBe(12);
      expect(themes.documentCount).toBe(1);
      expect(themes.mapPoints.map((point) => point.passage.chunkId)).toEqual(expectation.ids);
      expect(themes.themes.map((theme) => [theme.id, theme.chunkCount])).toEqual(
        expectation.themes,
      );
      expect(themes.noTheme.chunkCount).toBe(expectation.noTheme);
      expect(themes.documentMixtures).toHaveLength(1);
      expect(themes.documentMixtures[0]).toMatchObject({ sourceId, chunkCount: 12 });
      expect(
        themes.themes
          .flatMap((theme) => theme.passages)
          .concat(themes.noTheme.passages)
          .map((entry) => entry.chunkId),
      ).toEqual(expectation.passages);
      for (const theme of themes.themes) {
        expect(theme.documentCount).toBe(1);
        expect(theme.passages.every((entry) => entry.sourceId === sourceId)).toBe(true);
        expect(theme.passages.every((entry) => expectedIds.includes(entry.chunkId))).toBe(true);
      }
    }
  });

  it('applies date and numeric filters to every corpus projection', () => {
    const dateFiltered = mockCorpusThemes([
      {
        key: 'published_at',
        op: 'range',
        value: { min: Date.UTC(2024, 0, 1), max: Date.UTC(2024, 11, 31, 23, 59, 59, 999) },
      },
    ]);
    expect(dateFiltered.chunkCount).toBe(15);
    expect(dateFiltered.documentCount).toBe(4);
    expect(dateFiltered.mapPoints.map((point) => point.passage.chunkId)).toEqual([
      'chunk-a',
      'chunk-2',
      'chunk-4',
      'chunk-6',
      'chunk-8',
      'chunk-b',
      'chunk-12',
      'chunk-14',
      'chunk-16',
      'chunk-c',
      'chunk-20',
      'chunk-22',
      'chunk-24',
      'chunk-26',
      'chunk-28',
    ]);
    expect(dateFiltered.themes.map((theme) => [theme.id, theme.chunkCount])).toEqual([
      [0, 5],
      [1, 4],
      [2, 3],
    ]);
    expect(dateFiltered.noTheme.chunkCount).toBe(3);
    expect(dateFiltered.documentMixtures.map((mixture) => mixture.chunkCount)).toEqual([
      6, 6, 2, 1,
    ]);

    const numericFiltered = mockCorpusThemes([{ key: 'views', op: 'gte', value: 500 }]);
    expect(numericFiltered.chunkCount).toBe(10);
    expect(numericFiltered.documentCount).toBe(4);
    expect(numericFiltered.mapPoints.map((point) => point.passage.chunkId)).toEqual([
      'chunk-2',
      'chunk-5',
      'chunk-8',
      'chunk-11',
      'chunk-14',
      'chunk-17',
      'chunk-20',
      'chunk-d',
      'chunk-26',
      'chunk-29',
    ]);
    expect(numericFiltered.themes.map((theme) => [theme.id, theme.chunkCount])).toEqual([
      [0, 3],
      [1, 3],
      [2, 1],
    ]);
    expect(numericFiltered.noTheme.chunkCount).toBe(3);
    expect(numericFiltered.documentMixtures.map((mixture) => mixture.chunkCount)).toEqual([
      4, 4, 1, 1,
    ]);
    for (const themes of [dateFiltered, numericFiltered]) {
      const ids = new Set(themes.mapPoints.map((point) => point.passage.chunkId));
      for (const theme of themes.themes) {
        expect(theme.passages.every((entry) => ids.has(entry.chunkId))).toBe(true);
      }
      expect(themes.noTheme.passages.every((entry) => ids.has(entry.chunkId))).toBe(true);
    }
  });

  it('serves the same index revision from status and analysis', async () => {
    const client = new MockFileManagerClient();
    const status = await client.getCorpusThemeStatus({ scope: SCOPE });
    const response = await client.analyzeCorpusThemes({ scope: SCOPE });
    expect(response.outcome).toBe('ready');
    expect(response.themes?.indexRevision).toBe(status.indexRevision);
    expect(status.profileTooWeak).toBe(false);
  });

  it('filters returned theme records, status, sources, and export counts', async () => {
    const client = new MockFileManagerClient();
    const facets = [sourceFilter('mock-source-a')];
    const unfiltered = await client.analyzeCorpusThemes({ scope: SCOPE });
    const filtered = await client.analyzeCorpusThemes({ scope: SCOPE, facets });
    expect(
      filtered.themes?.mapPoints.every((point) => point.passage.sourceId === 'mock-source-a'),
    ).toBe(true);
    expect(
      filtered.themes?.documentMixtures.every((mixture) => mixture.sourceId === 'mock-source-a'),
    ).toBe(true);
    expect(filtered.themes?.chunkCount).toBeLessThan(unfiltered.themes?.chunkCount ?? 0);

    const status = await client.getCorpusThemeStatus({ scope: SCOPE, facets });
    expect(status.chunkCount).toBe(filtered.themes?.chunkCount);
    const sources = await client.getCorpusThemeSources({
      scope: SCOPE,
      theme: 1,
      fingerprint: filtered.themes?.fingerprint ?? '',
      facets,
    });
    expect(sources.sourceIds).toEqual([]);

    const exported = await client.exportCorpusThemes({
      scope: SCOPE,
      format: 'markdown',
      destination: { providerId: 'file', uri: 'mock:///filtered-themes.md' },
      overwrite: false,
      themes: [],
      labels: [],
      includePassages: false,
      includeDocuments: false,
      facets,
    });
    expect(exported.themeCount).toBeLessThan(unfiltered.themes?.themes.length ?? 0);
  });

  it('rejects invalid facet DTOs at every theme entry point', async () => {
    const client = new MockFileManagerClient();
    const facets = [{ key: 'source', op: 'in' as const, value: { include: [], exclude: [] } }];
    const requests = [
      () => client.getCorpusThemeStatus({ scope: SCOPE, facets }),
      () => client.analyzeCorpusThemes({ scope: SCOPE, facets }),
      () =>
        client.analyzeVocabularyThemes({
          scope: SCOPE,
          vocabularyId: 'topics',
          facets,
        }),
      () =>
        client.exportCorpusThemes({
          scope: SCOPE,
          format: 'markdown',
          destination: { providerId: 'file', uri: 'mock:///invalid-facets.md' },
          overwrite: false,
          themes: [],
          labels: [],
          includePassages: false,
          includeDocuments: false,
          facets,
        }),
      () =>
        client.getCorpusThemeSources({
          scope: SCOPE,
          theme: 1,
          fingerprint: mockCorpusThemes().fingerprint,
          facets,
        }),
    ];
    for (const request of requests) await expectInvalidFacet(request());
    expect(() => mockCorpusThemes(facets)).toThrow();
    expect(() => mockVocabularyThemes('topics', facets)).toThrow();
  });

  it('mirrors noContent for empty filtered populations and rejects their export', async () => {
    const client = new MockFileManagerClient();
    const facets = [{ key: 'source', op: 'in' as const, value: [] }];

    const corpus = await client.analyzeCorpusThemes({ scope: SCOPE, facets });
    expect(corpus).toMatchObject({ outcome: 'noContent', themes: null });
    const vocabulary = await client.analyzeVocabularyThemes({
      scope: SCOPE,
      vocabularyId: 'topics',
      facets,
    });
    expect(vocabulary).toMatchObject({ outcome: 'noContent', themes: null });
    await expect(
      client.exportCorpusThemes({
        scope: SCOPE,
        format: 'markdown',
        destination: { providerId: 'file', uri: 'mock:///empty-themes.md' },
        overwrite: false,
        themes: [],
        labels: [],
        includePassages: false,
        includeDocuments: false,
        facets,
      }),
    ).rejects.toMatchObject({ code: 'invalidRequest' });
  });

  it('mirrors insufficientContent for small corpus results but not vocabulary results', async () => {
    const client = new MockFileManagerClient();
    const facets = [
      sourceFilter('mock-source-a'),
      { key: 'views', op: 'gte' as const, value: 500 },
    ];

    const corpus = await client.analyzeCorpusThemes({ scope: SCOPE, facets });
    expect(corpus).toMatchObject({ outcome: 'insufficientContent', themes: null });
    const vocabulary = await client.analyzeVocabularyThemes({
      scope: SCOPE,
      vocabularyId: 'topics',
      facets,
    });
    expect(vocabulary.outcome).toBe('ready');
    expect(vocabulary.themes?.chunkCount).toBe(4);
    await expect(
      client.exportCorpusThemes({
        scope: SCOPE,
        format: 'markdown',
        destination: { providerId: 'file', uri: 'mock:///small-themes.md' },
        overwrite: false,
        themes: [],
        labels: [],
        includePassages: false,
        includeDocuments: false,
        facets,
      }),
    ).rejects.toMatchObject({ code: 'invalidRequest' });
  });

  it('uses the same source-c/d population for corpus and vocabulary outcomes', async () => {
    const client = new MockFileManagerClient();
    for (const sourceId of ['mock-source-c', 'mock-source-d']) {
      const facets = [sourceFilter(sourceId)];
      const status = await client.getCorpusThemeStatus({ scope: SCOPE, facets });
      const corpus = await client.analyzeCorpusThemes({ scope: SCOPE, facets });
      const vocabulary = await client.analyzeVocabularyThemes({
        scope: SCOPE,
        vocabularyId: 'topics',
        facets,
      });

      expect(status).toMatchObject({ chunkCount: 3, documentCount: 1 });
      expect(corpus).toMatchObject({ outcome: 'insufficientContent', themes: null });
      expect(vocabulary).toMatchObject({
        outcome: 'ready',
        themes: {
          chunkCount: 3,
          documentCount: 1,
          matchedChunkCount: 0,
          unmatchedChunkCount: 3,
        },
      });
      expect(vocabulary.themes?.mapPoints).toHaveLength(3);
      expect(
        vocabulary.themes?.mapPoints.every((point) => point.passage.sourceId === sourceId),
      ).toBe(true);
    }
  });

  it('derives vocabulary concepts, passages and source IDs from filtered chunks', () => {
    for (const sourceId of ['mock-source-a', 'mock-source-b']) {
      const themes = mockVocabularyThemes('topics', [sourceFilter(sourceId)]);
      expect(themes.chunkCount).toBe(12);
      expect(themes.documentCount).toBe(1);
      expect(themes.matchedChunkCount).toBe(3);
      expect(themes.matchedDocumentCount).toBe(1);
      expect(themes.unmatchedChunkCount).toBe(9);
      expect(themes.mapPoints).toHaveLength(12);
      expect(themes.mapPoints.every((point) => point.passage.sourceId === sourceId)).toBe(true);
      const root = themes.concepts.find((concept) => concept.label === 'Radicalisering');
      const child = themes.concepts.find((concept) => concept.label === 'Complotdenken');
      const unused = themes.concepts.find((concept) => concept.label === 'Geweld');
      expect(root).toMatchObject({
        chunkCount: 3,
        documentCount: 1,
        ownChunkCount: 0,
        ownDocumentCount: 0,
        sourceIds: [sourceId],
      });
      expect(child).toMatchObject({
        chunkCount: 3,
        documentCount: 1,
        ownChunkCount: 3,
        ownDocumentCount: 1,
        sourceIds: [sourceId],
      });
      expect(root?.passages).toHaveLength(1);
      expect(child?.passages).toHaveLength(1);
      expect(root?.passages[0]?.passage.sourceId).toBe(sourceId);
      expect(child?.passages[0]?.passage.sourceId).toBe(sourceId);
      expect(unused).toMatchObject({
        chunkCount: 0,
        documentCount: 0,
        ownChunkCount: 0,
        ownDocumentCount: 0,
        sourceIds: [],
        passages: [],
      });
      for (const concept of [root, child]) {
        expect(concept?.passages.every((entry) => entry.passage.sourceId === sourceId)).toBe(true);
      }
    }
  });

  it('applies date and numeric filters to vocabulary aggregates and concepts', () => {
    const dateFiltered = mockVocabularyThemes('topics', [
      {
        key: 'published_at',
        op: 'range',
        value: { min: Date.UTC(2024, 0, 1), max: Date.UTC(2024, 11, 31, 23, 59, 59, 999) },
      },
    ]);
    expect(dateFiltered).toMatchObject({
      chunkCount: 15,
      documentCount: 4,
      matchedChunkCount: 6,
      matchedDocumentCount: 2,
      unmatchedChunkCount: 9,
    });
    expect(dateFiltered.mapPoints).toHaveLength(15);
    expect(
      dateFiltered.concepts.find((concept) => concept.label === 'Complotdenken'),
    ).toMatchObject({ chunkCount: 6, documentCount: 2, ownChunkCount: 6 });

    const numericFiltered = mockVocabularyThemes('topics', [
      { key: 'views', op: 'gte', value: 500 },
    ]);
    expect(numericFiltered).toMatchObject({
      chunkCount: 10,
      documentCount: 4,
      matchedChunkCount: 2,
      matchedDocumentCount: 2,
      unmatchedChunkCount: 8,
    });
    expect(numericFiltered.mapPoints).toHaveLength(10);
    expect(
      numericFiltered.concepts.find((concept) => concept.label === 'Complotdenken'),
    ).toMatchObject({ chunkCount: 2, documentCount: 2, ownChunkCount: 2 });
    for (const themes of [dateFiltered, numericFiltered]) {
      const ids = new Set(themes.mapPoints.map((point) => point.passage.chunkId));
      for (const concept of themes.concepts) {
        expect(concept.passages.every((entry) => ids.has(entry.passage.chunkId))).toBe(true);
        expect(
          concept.sourceIds.every((sourceId) =>
            concept.passages.some((entry) => entry.passage.sourceId === sourceId),
          ),
        ).toBe(true);
      }
    }
  });

  it('lists the sources of a theme and rejects a stale fingerprint like the backend', async () => {
    const client = new MockFileManagerClient();
    const { themes } = await client.analyzeCorpusThemes({ scope: SCOPE });
    const fingerprint = themes?.fingerprint ?? '';
    const sources = await client.getCorpusThemeSources({ scope: SCOPE, theme: 1, fingerprint });
    expect(sources.sourceIds).toEqual(['mock-source-b']);
    const none = await client.getCorpusThemeSources({ scope: SCOPE, theme: null, fingerprint });
    expect(none.sourceIds).toEqual(['mock-source-a', 'mock-source-c', 'mock-source-d']);
    await expect(
      client.getCorpusThemeSources({ scope: SCOPE, theme: 1, fingerprint: 'old' }),
    ).rejects.toMatchObject({ details: { reason: 'corpusThemesStale' } });
  });

  it('draws deterministic review samples and updates precision for the stored cohort', async () => {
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
    const request = {
      scope: SCOPE,
      vocabularyId: 'v1',
      conceptUri: childUri,
      sampleSize: 3,
      seed: '42',
    };
    const first = await client.sampleConceptHits(request);
    const repeated = await client.sampleConceptHits(request);
    expect(repeated).toEqual(first);
    const sampled = first.passages[0];
    if (sampled === undefined) throw new Error('missing sampled passage');
    await client.recordAnalystDecision({
      scope: SCOPE,
      vocabularyId: 'v1',
      conceptUri: childUri,
      recordId: sampled.passage.chunkId,
      chunkHash: sampled.chunkHash ?? '',
      decision: 'confirm',
    });
    const reviewed = await client.sampleConceptHits(request);
    expect(reviewed.passages.map((passage) => passage.passage.chunkId)).toEqual(
      first.passages.map((passage) => passage.passage.chunkId),
    );
    expect(reviewed.precision).toMatchObject({ reviewed: 1, confirmed: 1, estimate: 1 });
    const different = await client.sampleConceptHits({ ...request, seed: '43' });
    expect(different.passages.map((passage) => passage.passage.chunkId)).not.toEqual(
      first.passages.map((passage) => passage.passage.chunkId),
    );

    const maximumSeed = '18446744073709551615';
    const maximum = await client.sampleConceptHits({ ...request, seed: maximumSeed });
    const maximumRepeated = await client.sampleConceptHits({ ...request, seed: maximumSeed });
    expect(maximum.seed).toBe(maximumSeed);
    expect(maximumRepeated).toEqual(maximum);

    const generated = await client.sampleConceptHits({
      scope: request.scope,
      vocabularyId: request.vocabularyId,
      conceptUri: request.conceptUri,
      sampleSize: request.sampleSize,
    });
    expect(generated.seed).toMatch(/^[0-9]+$/u);
    await expect(client.sampleConceptHits({ ...request, seed: '12a' })).rejects.toMatchObject({
      code: 'invalidRequest',
    });
    await expect(
      client.sampleConceptHits({ ...request, seed: '18446744073709551616' }),
    ).rejects.toMatchObject({ code: 'invalidRequest' });
  });
});
