import { describe, expect, it } from 'vitest';

import { MockFileManagerClient } from './mock-file-manager-client';

const SOURCE = JSON.stringify({
  format: 'procyon-skos-1',
  id: 'topics',
  name: 'Topics',
  labellingConfig: {
    spreadFactor: 4.5,
    minScore: 0.35,
    maxConceptsPerChunk: 5,
    lexicalFuzzyDistance: 1,
  },
  concepts: [
    {
      uri: 'urn:concept:ai',
      prefLabels: { en: 'Artificial intelligence' },
      altLabels: {
        en: [{ text: 'AI', exact: true }, { label: 'machine learning' }],
      },
      exactAltLabels: { nl: [{ text: 'exact verborgen' }] },
      hiddenLabel: ['coded label'],
    },
  ],
});

type TestDocument = {
  format?: string;
  id: string;
  name: string;
  concepts: Array<Record<string, unknown>>;
  labellingConfig?: unknown;
  labelling_config?: unknown;
  extensions?: unknown;
};

const sourceWith = (change: (document: TestDocument) => void): string => {
  const document = JSON.parse(SOURCE) as TestDocument;
  change(document);
  return JSON.stringify(document);
};

const firstConcept = (document: TestDocument): Record<string, unknown> => {
  const concept = document.concepts[0];
  if (concept === undefined) throw new Error('Expected a fixture concept');
  return concept;
};

const secondConcept = (document: TestDocument): Record<string, unknown> => {
  const concept = document.concepts[1];
  if (concept === undefined) throw new Error('Expected a second fixture concept');
  return concept;
};

const relationshipSource = (): string => {
  const document = JSON.parse(SOURCE) as TestDocument;
  const first = firstConcept(document);
  const second = structuredClone(first);
  first.broader = [];
  first.narrower = ['urn:concept:ml', 'urn:concept:ml'];
  first.related = [];
  second.uri = 'urn:concept:ml';
  second.prefLabels = { en: 'Machine learning' };
  second.broader = ['urn:concept:ai', 'urn:concept:ai'];
  second.narrower = [];
  second.related = [];
  document.concepts.push(second);
  return JSON.stringify(document);
};

describe('mock semantic vocabulary labelling', () => {
  it('normalizes detailed labels and preserves config through export and reimport', async () => {
    const client = new MockFileManagerClient();
    const imported = await client.importSemanticVocabulary(SOURCE);
    const concept = imported.concepts[0];
    expect(concept?.altLabels.en).toEqual(['machine learning']);
    expect(concept?.exactAltLabels?.en).toEqual(['AI']);
    expect(concept?.exactAltLabels?.nl).toEqual(['exact verborgen']);
    expect(imported.labellingConfig).toEqual({
      spreadFactor: 4.5,
      minScore: 0.35,
      maxConceptsPerChunk: 5,
      lexicalFuzzyDistance: 1,
    });

    const exported = await client.exportSemanticVocabulary(imported.id);
    const document = JSON.parse(exported);
    expect(document.labellingConfig.spreadFactor).toBe(4.5);
    expect(document.workspaceIds).toBeUndefined();
    expect(document.reviewQueue).toBeUndefined();

    const reopened = new MockFileManagerClient();
    const roundTrip = await reopened.importSemanticVocabulary(exported);
    expect(roundTrip.concepts).toEqual(imported.concepts);
    expect(roundTrip.labellingConfig).toEqual(imported.labellingConfig);
  });

  it('uses explicit exact labels before detailed exact labels in the same language', async () => {
    const source = sourceWith((document) => {
      firstConcept(document).altLabels = {
        en: [{ text: 'detailed exact', exact: true }, 'embedded alternative'],
      };
      firstConcept(document).exactAltLabels = { en: ['explicit exact'] };
    });
    const client = new MockFileManagerClient();
    const imported = await client.importSemanticVocabulary(source);
    expect(imported.concepts[0]?.exactAltLabels?.en).toEqual(['explicit exact', 'detailed exact']);
    expect(imported.concepts[0]?.altLabels.en).toEqual(['embedded alternative']);

    const exported = await client.exportSemanticVocabulary(imported.id);
    const reopened = new MockFileManagerClient();
    const roundTrip = await reopened.importSemanticVocabulary(exported);
    expect(roundTrip.concepts).toEqual(imported.concepts);
  });

  it('validates lexical label limits in UTF-8 bytes', async () => {
    const accepted = new MockFileManagerClient();
    await expect(
      accepted.importSemanticVocabulary(SOURCE.replace('coded label', 'é'.repeat(128))),
    ).resolves.toBeDefined();
    const rejected = new MockFileManagerClient();
    await expect(
      rejected.importSemanticVocabulary(SOURCE.replace('coded label', 'é'.repeat(129))),
    ).rejects.toMatchObject({ code: 'invalidRequest' });
  });

  it('does not strip keycap marks during validation', async () => {
    const client = new MockFileManagerClient();
    await expect(
      client.importSemanticVocabulary(SOURCE.replace('coded label', '1\uFE0F\u20E3')),
    ).resolves.toBeDefined();
    await expect(
      new MockFileManagerClient().importSemanticVocabulary(SOURCE.replace('coded label', '\u20E3')),
    ).resolves.toBeDefined();
  });

  it('updates and validates labelling config like the backend', async () => {
    const client = new MockFileManagerClient();
    await client.importSemanticVocabulary(SOURCE);
    const updated = await client.updateSemanticVocabularyLabelling({
      vocabularyId: 'topics',
      labellingConfig: {
        spreadFactor: 2.5,
        minScore: 0.4,
        maxConceptsPerChunk: 2,
        lexicalFuzzyDistance: 2,
      },
    });
    expect(updated.labellingConfig?.spreadFactor).toBe(2.5);
    expect(updated.revision).toBe(2);

    await expect(
      client.updateSemanticVocabularyLabelling({
        vocabularyId: 'topics',
        labellingConfig: {
          spreadFactor: 2.5,
          minScore: 0.4,
          maxConceptsPerChunk: 2,
          lexicalFuzzyDistance: 3,
        },
      }),
    ).rejects.toMatchObject({ code: 'invalidRequest' });
  });

  it('accepts the same detailed labels and legacy config aliases as the backend', async () => {
    const source = sourceWith((document) => {
      delete document.labellingConfig;
      document.labelling_config = {
        spread_factor: 2.5,
        min_score: 0.4,
        max_concepts_per_chunk: 2,
        lexical_fuzzy_distance: 2,
      };
      firstConcept(document).altLabels = {
        en: [{ text: 'AI', exact: false }],
      };
    });
    const imported = await new MockFileManagerClient().importSemanticVocabulary(source);
    expect(imported.concepts[0]?.altLabels.en).toEqual(['AI']);
    expect(imported.labellingConfig).toEqual({
      spreadFactor: 2.5,
      minScore: 0.4,
      maxConceptsPerChunk: 2,
      lexicalFuzzyDistance: 2,
    });
  });

  it.each([
    [
      'null labellingConfig',
      sourceWith((document) => {
        document.labellingConfig = null;
      }),
    ],
    [
      'null numeric config field',
      sourceWith((document) => {
        document.labellingConfig = { spreadFactor: null };
      }),
    ],
    [
      'non-boolean exact',
      sourceWith((document) => {
        firstConcept(document).altLabels = {
          en: [{ text: 'AI', exact: 'true' }],
        };
      }),
    ],
    [
      'invalid exactAltLabels language',
      sourceWith((document) => {
        firstConcept(document).exactAltLabels = { en_US: ['AI'] };
      }),
    ],
    [
      'missing format',
      sourceWith((document) => {
        delete document.format;
      }),
    ],
    [
      'empty concepts',
      sourceWith((document) => {
        document.concepts = [];
      }),
    ],
    [
      'normalized-empty hidden label',
      sourceWith((document) => {
        firstConcept(document).hiddenLabel = ['\u0301'];
      }),
    ],
    [
      'normalized-empty preferred label',
      sourceWith((document) => {
        firstConcept(document).prefLabels = { en: '\u0301' };
      }),
    ],
    [
      'normalized-empty Unicode whitespace',
      sourceWith((document) => {
        firstConcept(document).hiddenLabel = ['\u0085'];
      }),
    ],
    [
      'normalized-empty FEFF',
      sourceWith((document) => {
        firstConcept(document).hiddenLabel = ['\uFEFF\u0301'];
      }),
    ],
    [
      'invalid concept uri',
      sourceWith((document) => {
        firstConcept(document).uri = 'not a uri';
      }),
    ],
    [
      'duplicate concept uri',
      sourceWith((document) => {
        document.concepts.push(structuredClone(firstConcept(document)));
      }),
    ],
  ])('rejects %s like the backend', async (_name, source) => {
    await expect(
      new MockFileManagerClient().importSemanticVocabulary(source),
    ).rejects.toMatchObject({ code: 'invalidRequest' });
  });

  it('sorts and deduplicates relationships like the backend', async () => {
    const imported = await new MockFileManagerClient().importSemanticVocabulary(
      relationshipSource(),
    );
    expect(imported.concepts.find(({ uri }) => uri === 'urn:concept:ai')?.narrower).toEqual([
      'urn:concept:ml',
    ]);
    expect(imported.concepts.find(({ uri }) => uri === 'urn:concept:ml')?.broader).toEqual([
      'urn:concept:ai',
    ]);
  });

  it.each([
    [
      'unknown relationship target',
      sourceWith((document) => {
        firstConcept(document).related = ['urn:concept:missing'];
      }),
    ],
    [
      'self relationship target',
      sourceWith((document) => {
        firstConcept(document).related = ['urn:concept:ai'];
      }),
    ],
    [
      'asymmetric hierarchy',
      (() => {
        const document = JSON.parse(relationshipSource()) as TestDocument;
        firstConcept(document).narrower = ['urn:concept:ml'];
        secondConcept(document).broader = [];
        return JSON.stringify(document);
      })(),
    ],
    [
      'hierarchy cycle',
      (() => {
        const document = JSON.parse(relationshipSource()) as TestDocument;
        firstConcept(document).broader = ['urn:concept:ml'];
        secondConcept(document).narrower = ['urn:concept:ai'];
        return JSON.stringify(document);
      })(),
    ],
  ])('rejects %s as invalidRequest', async (_name, source) => {
    await expect(
      new MockFileManagerClient().importSemanticVocabulary(source),
    ).rejects.toMatchObject({ code: 'invalidRequest' });
  });

  it.each([
    [
      'concept extension shape',
      sourceWith((document) => {
        firstConcept(document).extensions = [];
      }),
    ],
    [
      'root extension shape',
      sourceWith((document) => {
        document.extensions = [];
      }),
    ],
    [
      'extension URI',
      sourceWith((document) => {
        firstConcept(document).extensions = { 'not a uri': 'value' };
      }),
    ],
    [
      'extension size',
      sourceWith((document) => {
        firstConcept(document).extensions = {
          'https://example.test/large': 'x'.repeat(256 * 1024),
        };
      }),
    ],
  ])('rejects %s as invalidRequest', async (_name, source) => {
    await expect(
      new MockFileManagerClient().importSemanticVocabulary(source),
    ).rejects.toMatchObject({ code: 'invalidRequest' });
  });

  it('rejects sources over 16 MiB before parsing', async () => {
    const source = `${SOURCE}${' '.repeat(16 * 1024 * 1024)}`;
    await expect(
      new MockFileManagerClient().importSemanticVocabulary(source),
    ).rejects.toMatchObject({ code: 'invalidRequest' });
  });

  it('matches backend aliases and projection while retaining root extensions', async () => {
    const source = sourceWith((document) => {
      document.extensions = { 'https://example.test/license': 'CC0' };
      const concept = firstConcept(document);
      delete concept.altLabels;
      concept.alt_labels = { en: ['not a backend alias'] };
      delete concept.hiddenLabel;
      concept.hidden_label = ['also not a backend alias'];
      delete concept.exactAltLabels;
      concept.exact_alt_labels = { nl: ['snake exact'] };
      concept.spreadFactor = 99;
    });
    const client = new MockFileManagerClient();
    const imported = await client.importSemanticVocabulary(source);
    const concept = imported.concepts[0];
    expect(concept?.altLabels).toEqual({});
    expect(concept?.hiddenLabel).toEqual([]);
    expect(concept?.exactAltLabels?.nl).toEqual(['snake exact']);
    expect(concept).not.toHaveProperty('spreadFactor');
    expect(imported.extensions).toEqual({ 'https://example.test/license': 'CC0' });

    const exported = JSON.parse(await client.exportSemanticVocabulary(imported.id));
    expect(exported.extensions).toEqual({ 'https://example.test/license': 'CC0' });
    expect(exported.concepts[0].hiddenLabel).toEqual([]);
    expect(exported.concepts[0].spreadFactor).toBeUndefined();
    const reopened = await new MockFileManagerClient().importSemanticVocabulary(
      JSON.stringify(exported),
    );
    expect(reopened.extensions).toEqual(imported.extensions);
    expect(reopened.concepts).toEqual(imported.concepts);
  });

  it('emits canonical map key order like the backend', async () => {
    const source = sourceWith((document) => {
      document.extensions = {
        'https://example.test/z': 'last',
        'https://example.test/a': 'first',
      };
      const concept = firstConcept(document);
      concept.prefLabels = { nl: 'Taal', en: 'Language' };
      concept.definitions = { nl: 'Definitie', en: 'Definition' };
      concept.scopeNotes = { nl: 'Notitie', en: 'Note' };
      concept.altLabels = { nl: ['alternatief'], en: ['alternative'] };
      concept.exactAltLabels = { nl: ['exact'], en: ['exact'] };
    });
    const client = new MockFileManagerClient();
    const imported = await client.importSemanticVocabulary(source);
    const exported = JSON.parse(await client.exportSemanticVocabulary(imported.id));

    expect(Object.keys(exported.extensions)).toEqual([
      'https://example.test/a',
      'https://example.test/z',
    ]);
    for (const field of [
      'prefLabels',
      'definitions',
      'scopeNotes',
      'altLabels',
      'exactAltLabels',
    ]) {
      expect(Object.keys(exported.concepts[0][field])).toEqual(['en', 'nl']);
    }
  });

  it('emits the backend default wire shape for omitted concept fields', async () => {
    const client = new MockFileManagerClient();
    const imported = await client.importSemanticVocabulary(
      JSON.stringify({
        format: 'procyon-skos-1',
        id: 'minimal',
        name: 'Minimal',
        concepts: [{ uri: 'urn:concept:minimal', prefLabels: { en: 'Label' } }],
      }),
    );
    expect(imported.concepts[0]).toMatchObject({
      altLabels: {},
      exactAltLabels: {},
      definitions: {},
      scopeNotes: {},
      example: [],
      hiddenLabel: [],
      procyonNegativeExample: [],
      broader: [],
      narrower: [],
      related: [],
      extensions: {},
    });
    const exported = JSON.parse(await client.exportSemanticVocabulary(imported.id));
    expect(exported.extensions).toEqual({});
    expect(exported.concepts[0].hiddenLabel).toEqual([]);
  });

  it('rejects duplicate recognized fields and mixed aliases in raw JSON', async () => {
    const sources = [
      SOURCE.replace('"name":"Topics",', '"name":"Topics","name":"Duplicate",'),
      SOURCE.replace('"exactAltLabels":{', '"exactAltLabels":{},"exact_alt_labels":{'),
      SOURCE.replace('"labellingConfig":{', '"labellingConfig":{},"labelling_config":{'),
      SOURCE.replace('"text":"AI"', '"text":"AI","label":"AI"'),
    ];
    for (const source of sources) {
      await expect(
        new MockFileManagerClient().importSemanticVocabulary(source),
      ).rejects.toMatchObject({ code: 'invalidRequest' });
    }
  });

  it('validates raw numeric syntax by field type and rejects non-finite numbers', async () => {
    const invalid = [
      SOURCE.replace('"maxConceptsPerChunk":5', '"maxConceptsPerChunk":3.0'),
      SOURCE.replace('"lexicalFuzzyDistance":1', '"lexicalFuzzyDistance":2.0'),
      SOURCE.replace('"minScore":0.35', '"minScore":1e400'),
      SOURCE.replace('"minScore":0.35', '"minScore":Infinity'),
    ];
    for (const source of invalid) {
      await expect(
        new MockFileManagerClient().importSemanticVocabulary(source),
      ).rejects.toMatchObject({ code: 'invalidRequest' });
    }
    const accepted = await new MockFileManagerClient().importSemanticVocabulary(
      SOURCE.replace('"spreadFactor":4.5', '"spreadFactor":2.0'),
    );
    expect(accepted.labellingConfig?.spreadFactor).toBe(2);
  });

  it('rejects lone surrogates but accepts valid surrogate pairs', async () => {
    await expect(
      new MockFileManagerClient().importSemanticVocabulary(
        SOURCE.replace('coded label', '\\ud800'),
      ),
    ).rejects.toMatchObject({ code: 'invalidRequest' });
    await expect(
      new MockFileManagerClient().importSemanticVocabulary(
        SOURCE.replace('coded label', '\\ud83d\\ude00'),
      ),
    ).resolves.toBeDefined();
  });

  it('validates update requests before vocabulary lookup', async () => {
    const client = new MockFileManagerClient();
    await client.importSemanticVocabulary(SOURCE);
    const config = {
      spreadFactor: 2.5,
      minScore: 0.4,
      maxConceptsPerChunk: 2,
      lexicalFuzzyDistance: 2,
    };
    const requests: unknown[] = [
      { vocabularyId: 'topics' },
      { vocabularyId: 'topics', labellingConfig: null },
      { vocabulary_id: 'topics', labelling_config: config },
      { vocabularyId: 'topics', labellingConfig: { ...config, maxConceptsPerChunk: 2.5 } },
      { vocabularyId: 'missing', labellingConfig: config },
      { vocabularyId: 'bad id', labellingConfig: config },
      null,
    ];
    for (const request of requests) {
      await expect(
        client.updateSemanticVocabularyLabelling(request as never),
      ).rejects.toMatchObject({ code: 'invalidRequest' });
    }
  });

  it('retains legacy inner config aliases on update without defaulting an omitted config', async () => {
    const client = new MockFileManagerClient();
    await client.importSemanticVocabulary(SOURCE);
    const updated = await client.updateSemanticVocabularyLabelling({
      vocabularyId: 'topics',
      labellingConfig: {
        spread_factor: 2.5,
        min_score: 0.4,
        max_concepts_per_chunk: 2,
        lexical_fuzzy_distance: 2,
      } as never,
    });
    expect(updated.labellingConfig).toEqual({
      spreadFactor: 2.5,
      minScore: 0.4,
      maxConceptsPerChunk: 2,
      lexicalFuzzyDistance: 2,
    });
  });

  it('supports prototype-named language tags without raw TypeErrors', async () => {
    const source = sourceWith((document) => {
      const concept = firstConcept(document);
      concept.prefLabels = { constructor: 'Preferred', toString: 'Other' };
      concept.altLabels = {
        constructor: ['alt constructor'],
        toString: ['alt toString'],
      };
      concept.exactAltLabels = {
        constructor: ['exact constructor'],
        toString: ['exact toString'],
      };
    });
    const client = new MockFileManagerClient();
    const imported = await client.importSemanticVocabulary(source);
    const concept = imported.concepts[0];
    expect(concept?.prefLabels.constructor).toBe('Preferred');
    expect(concept?.prefLabels.toString).toBe('Other');
    expect(concept?.altLabels.constructor).toEqual(['alt constructor']);
    expect(concept?.altLabels.toString).toEqual(['alt toString']);
    expect(concept?.exactAltLabels?.constructor).toEqual(['exact constructor']);
    expect(concept?.exactAltLabels?.toString).toEqual(['exact toString']);
    const roundTrip = await new MockFileManagerClient().importSemanticVocabulary(
      await client.exportSemanticVocabulary(imported.id),
    );
    expect(roundTrip.concepts).toEqual(imported.concepts);
  });
});
