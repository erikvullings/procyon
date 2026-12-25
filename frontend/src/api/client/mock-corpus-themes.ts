import type {
  AnalystDecision,
  AnalystDecisionKind,
  CorpusThemeStatus,
  CorpusThemes,
  ThemeMapPoint,
  ThemePassage,
  VocabularyConceptTheme,
  VocabularyMapPoint,
  VocabularyThemes,
} from '../../models';
import type { FacetFilterDto } from '../generated/models';
import {
  type MockFacetValues,
  mockFacetFingerprint,
  mockRecordMatchesFacets,
  validateMockFacetFilters,
} from './mock-facet-filters';

/** Index revision of the in-process fixture library. */
export const MOCK_THEME_INDEX_REVISION = 'mock-revision-1';

const passage = (
  chunkId: string,
  sourceId: string,
  title: string,
  position: number,
  excerpt: string,
): ThemePassage => ({
  chunkId,
  sourceId,
  title,
  sourcePosition: position,
  sectionPath: [],
  provenance: JSON.stringify({
    kind: 'textLines',
    start_line: position + 1,
    end_line: position + 2,
  }),
  excerpt,
});

const SOURCE_TITLES: Readonly<Record<string, string>> = {
  'mock-source-a': 'Port report.txt',
  'mock-source-b': 'Finance notes.txt',
  'mock-source-c': 'Archive notes.txt',
  'mock-source-d': 'Music notes.txt',
};

const CLUSTER_CENTRES: readonly (readonly [number, number])[] = [
  [-0.6, 0.4],
  [0.6, 0.3],
  [0.0, -0.7],
];
const CLUSTER_COUNTS = [10, 8, 5] as const;
const MOCK_CONCEPT_ROOT = 'https://example.test/concepts/radicalisation';
const MOCK_CONCEPT_CHILD = 'https://example.test/concepts/conspiracy';
const MOCK_CONCEPT_UNUSED = 'https://example.test/concepts/unused';
const MATCHED_CHUNK_INDICES = new Set([0, 2, 4, 10, 12, 14]);

interface MockThemeChunk {
  readonly passage: ThemePassage;
  readonly theme: number | null;
  readonly conceptUri?: string;
  readonly originalConceptUri?: string;
  readonly analystDecision?: AnalystDecisionKind;
  readonly x: number;
  readonly y: number;
  readonly facets: MockFacetValues;
}

interface MockThemeSpec {
  readonly sourceId: string;
  readonly theme: number | null;
}

// Corpus and vocabulary analyses share this population. The final six rows
// give both fixtures sources c and d with no assigned theme or concept.
const MOCK_THEME_SPECS: readonly MockThemeSpec[] = [
  ...Array.from({ length: 9 }, () => ({ sourceId: 'mock-source-a', theme: 0 })),
  { sourceId: 'mock-source-b', theme: 0 },
  ...Array.from({ length: 8 }, () => ({ sourceId: 'mock-source-b', theme: 1 })),
  ...Array.from({ length: 3 }, () => ({ sourceId: 'mock-source-b', theme: 2 })),
  ...Array.from({ length: 2 }, () => ({ sourceId: 'mock-source-a', theme: 2 })),
  { sourceId: 'mock-source-a', theme: null },
  ...Array.from({ length: 3 }, () => ({ sourceId: 'mock-source-c', theme: null })),
  ...Array.from({ length: 3 }, () => ({ sourceId: 'mock-source-d', theme: null })),
];

function makeChunk(index: number, spec: MockThemeSpec, x: number, y: number): MockThemeChunk {
  const chunkId =
    index === 0
      ? 'chunk-a'
      : index === 10
        ? 'chunk-b'
        : index === 18
          ? 'chunk-c'
          : index === 23
            ? 'chunk-d'
            : `chunk-${index}`;
  const conceptUri = MATCHED_CHUNK_INDICES.has(index) ? MOCK_CONCEPT_CHILD : undefined;
  const excerpt =
    conceptUri === MOCK_CONCEPT_CHILD
      ? `Passage about complotdenken ${index + 1}.`
      : spec.theme === null
        ? 'An unrelated remark.'
        : `Passage ${index + 1} about theme ${spec.theme + 1}.`;
  return {
    passage: passage(
      chunkId,
      spec.sourceId,
      SOURCE_TITLES[spec.sourceId] ?? `Transcript ${spec.sourceId}`,
      index,
      excerpt,
    ),
    theme: spec.theme,
    ...(conceptUri === undefined ? {} : { conceptUri }),
    x,
    y,
    facets: {
      published_at: [index % 2 === 0 ? '2024-01-15T00:00:00.000Z' : '2025-02-20T00:00:00.000Z'],
      source: [spec.sourceId],
      views: [[100, 250, 500][index % 3] ?? 100],
    },
  };
}

/** One canonical row per chunk; every response projection is derived from these rows. */
const MOCK_THEME_CHUNKS: readonly MockThemeChunk[] = MOCK_THEME_SPECS.map((spec, index) => {
  if (spec.theme !== null) {
    const [cx, cy] = CLUSTER_CENTRES[spec.theme] ?? [0, 0];
    const themeIndex = MOCK_THEME_SPECS.slice(0, index).filter(
      (row) => row.theme === spec.theme,
    ).length;
    const count = CLUSTER_COUNTS[spec.theme] ?? 1;
    const angle = (themeIndex / count) * Math.PI * 2;
    const radius = 0.08 + 0.02 * (themeIndex % 3);
    return makeChunk(index, spec, cx + Math.cos(angle) * radius, cy + Math.sin(angle) * radius);
  }
  return makeChunk(index, spec, -0.8 + (index % 6) * 0.3, -0.8 + Math.floor(index / 6) * 0.3);
});

function filteredChunks(facets: readonly FacetFilterDto[]): MockThemeChunk[] {
  validateMockFacetFilters(facets);
  return MOCK_THEME_CHUNKS.filter((chunk) => mockRecordMatchesFacets(chunk.facets, facets));
}

/** Find an original concept/chunk identity without depending on top-passage projection. */
export const mockConceptPassage = (
  conceptUri: string,
  recordId: string,
  facets: readonly FacetFilterDto[] = [],
): ThemePassage | undefined =>
  filteredChunks(facets).find(
    (chunk) => chunk.conceptUri === conceptUri && chunk.passage.chunkId === recordId,
  )?.passage;

function documentCount(chunks: readonly MockThemeChunk[]): number {
  return new Set(chunks.map((chunk) => chunk.passage.sourceId)).size;
}

function share(count: number, total: number): number {
  return total === 0 ? 0 : count / total;
}

function corpusMapPoint(chunk: MockThemeChunk): ThemeMapPoint {
  return { x: chunk.x, y: chunk.y, theme: chunk.theme, passage: chunk.passage };
}

function vocabularyMapPoint(chunk: MockThemeChunk): VocabularyMapPoint {
  return {
    x: chunk.x,
    y: chunk.y,
    ...(chunk.conceptUri === undefined ? {} : { conceptUri: chunk.conceptUri }),
    passage: chunk.passage,
  };
}

const CORPUS_THEME_DETAILS = [
  {
    id: 0,
    keywords: [
      { term: 'harbour', score: 0.31 },
      { term: 'shipping', score: 0.22 },
    ],
  },
  {
    id: 1,
    keywords: [
      { term: 'mortgage', score: 0.28 },
      { term: 'interest', score: 0.2 },
    ],
  },
  { id: 2, keywords: [{ term: 'violin', score: 0.4 }] },
] as const;

/** Deterministic fixture themes derived from one canonical chunk stream. */
export const mockCorpusThemes = (facets: readonly FacetFilterDto[] = []): CorpusThemes => {
  const chunks = filteredChunks(facets);
  const total = chunks.length;
  const themes = CORPUS_THEME_DETAILS.flatMap((detail) => {
    const matching = chunks.filter((chunk) => chunk.theme === detail.id);
    if (matching.length === 0) return [];
    return [
      {
        id: detail.id,
        chunkCount: matching.length,
        documentCount: documentCount(matching),
        share: share(matching.length, total),
        keywords: detail.keywords.map((keyword) => ({ ...keyword })),
        passages: matching.slice(0, 1).map((chunk) => chunk.passage),
        concepts: [],
      },
    ];
  }).sort((left, right) => right.chunkCount - left.chunkCount || left.id - right.id);
  const noThemeChunks = chunks.filter((chunk) => chunk.theme === null);
  const sourceIds = [...new Set(chunks.map((chunk) => chunk.passage.sourceId))];
  const documentMixtures = sourceIds.map((sourceId) => {
    const matching = chunks.filter((chunk) => chunk.passage.sourceId === sourceId);
    const counts = new Map<number | null, number>();
    for (const chunk of matching) {
      counts.set(chunk.theme, (counts.get(chunk.theme) ?? 0) + 1);
    }
    const shares = [...counts]
      .map(([theme, count]) => ({
        theme,
        chunkCount: count,
        share: share(count, matching.length),
      }))
      .sort(
        (left, right) =>
          right.chunkCount - left.chunkCount || (left.theme ?? -1) - (right.theme ?? -1),
      );
    return {
      sourceId,
      title: SOURCE_TITLES[sourceId] ?? sourceId,
      chunkCount: matching.length,
      shares,
    };
  });
  return {
    indexRevision: MOCK_THEME_INDEX_REVISION,
    fingerprint:
      facets.length === 0 ? 'mock-fingerprint' : `mock-fingerprint-${mockFacetFingerprint(facets)}`,
    algorithmVersion: 'corpus-themes-kmeans/1',
    modelId: 'mock-embedding-model',
    chunkCount: total,
    documentCount: documentCount(chunks),
    sampled: false,
    incremental: false,
    themes,
    noTheme: {
      chunkCount: noThemeChunks.length,
      documentCount: documentCount(noThemeChunks),
      share: share(noThemeChunks.length, total),
      passages: noThemeChunks.slice(0, 1).map((chunk) => chunk.passage),
    },
    documentMixtures,
    mixturesTruncated: false,
    mapPoints: chunks.map(corpusMapPoint),
    mapSampled: false,
    responseTruncated: false,
    mapPointsTruncated: false,
  };
};

export const mockCorpusThemeStatus = (
  facets: readonly FacetFilterDto[] = [],
): CorpusThemeStatus => {
  const themes = mockCorpusThemes(facets);
  return {
    indexRevision: MOCK_THEME_INDEX_REVISION,
    documentCount: themes.documentCount,
    chunkCount: themes.chunkCount,
    modelId: 'mock-embedding-model',
    profileTooWeak: false,
  };
};

/** Stable fixture identity in the same shape as the worker's full-content SHA-256. */
export const mockChunkHash = (chunkId: string): string =>
  Array.from({ length: 64 }, (_, index) =>
    ((chunkId.charCodeAt(index % chunkId.length) + index) % 16).toString(16),
  ).join('');

/** Key shared by the mock client's latest-wins decision map. */
export const mockAnalystDecisionKey = (
  vocabularyId: string,
  conceptUri: string,
  recordId: string,
  chunkHash: string,
): string => JSON.stringify([vocabularyId, conceptUri, recordId, chunkHash]);

/** Deterministic concept themes derived from the same canonical chunk stream. */
export const mockVocabularyThemes = (
  vocabularyId: string,
  facets: readonly FacetFilterDto[] = [],
  decisions: readonly AnalystDecision[] = [],
): VocabularyThemes => {
  const definitions = [
    { uri: MOCK_CONCEPT_ROOT, label: 'Radicalisering', broader: [] },
    { uri: MOCK_CONCEPT_CHILD, label: 'Complotdenken', broader: [MOCK_CONCEPT_ROOT] },
    { uri: MOCK_CONCEPT_UNUSED, label: 'Geweld', broader: [] },
  ] as const;
  const knownConcepts: ReadonlySet<string> = new Set(definitions.map(({ uri }) => uri));
  const chunks = filteredChunks(facets).map((chunk): MockThemeChunk => {
    const originalConcept = chunk.conceptUri;
    if (originalConcept === undefined) return chunk;
    const decision = decisions.find(
      (candidate) =>
        candidate.vocabularyId === vocabularyId &&
        candidate.conceptUri === originalConcept &&
        candidate.recordId === chunk.passage.chunkId &&
        candidate.chunkHash === mockChunkHash(chunk.passage.chunkId),
    );
    if (decision === undefined) return chunk;
    if (decision.decision === 'reject') {
      const { conceptUri: _rejected, ...unmatched } = chunk;
      return unmatched;
    }
    if (decision.decision === 'reassign') {
      const target = decision.targetConceptUri ?? undefined;
      if (target === undefined || !knownConcepts.has(target)) {
        const { conceptUri: _unknownTarget, ...unmatched } = chunk;
        return { ...unmatched, analystDecision: decision.decision };
      }
      return {
        ...chunk,
        conceptUri: target,
        originalConceptUri: originalConcept,
        analystDecision: decision.decision,
      };
    }
    return { ...chunk, originalConceptUri: originalConcept, analystDecision: decision.decision };
  });
  const total = chunks.length;
  const matched = chunks.filter(
    (chunk) => chunk.conceptUri !== undefined && knownConcepts.has(chunk.conceptUri),
  );
  const concepts: VocabularyConceptTheme[] = definitions.map((definition) => {
    const matching = chunks.filter((chunk) =>
      definition.uri === MOCK_CONCEPT_ROOT
        ? chunk.conceptUri === MOCK_CONCEPT_ROOT || chunk.conceptUri === MOCK_CONCEPT_CHILD
        : chunk.conceptUri === definition.uri,
    );
    const own = chunks.filter((chunk) => chunk.conceptUri === definition.uri);
    const bySource = new Map<string, MockThemeChunk>();
    for (const chunk of matching) {
      if (!bySource.has(chunk.passage.sourceId)) bySource.set(chunk.passage.sourceId, chunk);
    }
    const passages = [...bySource.values()].map((chunk, index) => ({
      confidence: index === 0 ? 0.91 : 0.81,
      passage: chunk.passage,
      chunkHash: mockChunkHash(chunk.passage.chunkId),
      originalConceptUri: chunk.originalConceptUri ?? chunk.conceptUri ?? '',
      ...(chunk.analystDecision === undefined ? {} : { decision: chunk.analystDecision }),
    }));
    return {
      conceptUri: definition.uri,
      label: definition.label,
      broader: [...definition.broader],
      chunkCount: matching.length,
      documentCount: documentCount(matching),
      ownChunkCount: own.length,
      ownDocumentCount: documentCount(own),
      share: share(matching.length, total),
      maxConfidence: passages[0]?.confidence ?? 0,
      passages,
      sourceIds: passages.map((entry) => entry.passage.sourceId),
      sourcesTruncated: false,
    };
  });
  return {
    vocabularyId,
    vocabularyName: 'Mock vocabulary',
    indexRevision: MOCK_THEME_INDEX_REVISION,
    chunkCount: total,
    documentCount: documentCount(chunks),
    matchedChunkCount: matched.length,
    matchedDocumentCount: documentCount(matched),
    unmatchedChunkCount: total - matched.length,
    labelled: true,
    concepts,
    mapPoints: chunks.map(vocabularyMapPoint),
    mapSampled: false,
    responseTruncated: false,
    mapPointsTruncated: false,
  };
};
