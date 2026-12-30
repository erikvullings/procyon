import type {
  Case,
  ExportCaseRequest,
  ExportedCase,
  ListCasesRequest,
  ManifestCheck,
  UpdateCaseRequest,
  VerifyManifestRequest,
} from '../../models';

/** Case files held in memory. */
export class MockCases {
  private readonly byWorkspace = new Map<string, Case[]>();
  private counter = 0;

  list(request: ListCasesRequest): Case[] {
    return structuredClone(this.byWorkspace.get(request.workspaceId) ?? []);
  }

  update({ workspaceId, change }: UpdateCaseRequest): Case {
    const cases = this.byWorkspace.get(workspaceId) ?? [];
    this.byWorkspace.set(workspaceId, cases);
    const id = () => `mock-case-${++this.counter}`;
    if (change.action === 'create') {
      const created: Case = {
        id: id(),
        name: change.name,
        createdAtMs: 0,
        items: [],
        log: [{ atMs: 0, action: 'created', detail: change.name }],
      };
      cases.push(created);
      return structuredClone(created);
    }
    const index = cases.findIndex((candidate) => candidate.id === change.caseId);
    const found = cases[index];
    if (found === undefined) throw new Error('unknown case');
    let { name, items } = found;
    if (change.action === 'rename') name = change.name;
    if (change.action === 'add') {
      const { sourceId, chunkId, conceptUri } = change.item;
      items = [
        ...items,
        {
          id: id(),
          addedAtMs: 0,
          sourceId,
          chunkId,
          conceptUri: conceptUri ?? null,
          title: `${sourceId}.jsonl`,
          sourceFile: `file:///mock/${sourceId}.jsonl`,
          excerpt: `Passage ${chunkId}`,
          note: '',
          tags: [],
        },
      ];
    }
    if (change.action === 'remove') items = items.filter((item) => item.id !== change.itemId);
    if (change.action === 'annotate') {
      items = items.map((item) =>
        item.id === change.itemId ? { ...item, note: change.note, tags: change.tags } : item,
      );
    }
    const next: Case = {
      ...found,
      name,
      items,
      log: [...found.log, { atMs: 0, action: change.action, detail: name }],
    };
    cases[index] = next;
    return structuredClone(next);
  }

  export({ caseId, format, analysis }: ExportCaseRequest): ExportedCase {
    return {
      fileName: `${caseId}.${format}`,
      content: 'mock export',
      manifest: {
        procyonVersion: 'mock',
        exportedAtMs: 0,
        indexRevision: 'mock-revision',
        embeddingModel: 'mock-model',
        vocabularyId: analysis.vocabularyId,
        vocabularyDigest: 'mock-digest',
        labellingConfig: '{}',
        verifierModels: [],
        promptDigests: [],
        analysis,
        matchingRecords: 0,
        concepts: [],
        sources: [],
      },
    };
  }

  verify({ manifest }: VerifyManifestRequest): ManifestCheck {
    const reproduced = manifest.vocabularyDigest === 'mock-digest';
    return {
      reproduced,
      changes: reproduced
        ? []
        : [{ field: 'vocabularyDigest', before: manifest.vocabularyDigest, after: 'mock-digest' }],
    };
  }
}
