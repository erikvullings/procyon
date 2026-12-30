import { describe, expect, it, vi } from 'vitest';
import type { FileManagerClient } from '../../api/client/file-manager-client';
import type { EntrySummary } from '../../models';
import { importSkosFile, isSkosCandidate, readSkosFile } from './skos-import';

function entry(name: string, size = 10, kind: EntrySummary['kind'] = 'file'): EntrySummary {
  return {
    name,
    size,
    kind,
    location: { providerId: 'local', uri: `file:///${name}` },
  } as EntrySummary;
}

describe('skos import', () => {
  it('offers vocabulary files only', () => {
    expect(isSkosCandidate(entry('themes.json'))).toBe(true);
    expect(isSkosCandidate(entry('themes.JSONLD'))).toBe(true);
    expect(isSkosCandidate(entry('notes.txt'))).toBe(false);
    expect(isSkosCandidate(entry('folder.json', 0, 'directory'))).toBe(false);
  });

  it('reads the file in chunks and imports its text', async () => {
    const readFileRange = vi.fn(async (request: { offset: number }) => ({
      data: request.offset === 0 ? Array.from(new TextEncoder().encode('{"a":1}')) : [],
    }));
    const importSemanticVocabulary = vi.fn(async () => ({ id: 'v', name: 'V' }));
    let schemes: unknown[] = [];
    const inspectSemanticVocabulary = vi.fn(async () => ({ schemes, unknownPredicates: [] }));
    const client = {
      readFileRange,
      importSemanticVocabulary,
      inspectSemanticVocabulary,
    } as unknown as FileManagerClient;
    await expect(readSkosFile(client, entry('a.json'))).resolves.toBe('{"a":1}');
    await importSkosFile(client, entry('a.json'));
    expect(importSemanticVocabulary).toHaveBeenCalledWith('{"a":1}');
    // Several schemes: nothing is imported without a choice.
    schemes = [{}, {}];
    await expect(importSkosFile(client, entry('a.ttl'))).resolves.toBeUndefined();
    expect(importSemanticVocabulary).toHaveBeenCalledTimes(1);
  });

  it('refuses an oversized file without reading it', async () => {
    const readFileRange = vi.fn();
    const client = { readFileRange } as unknown as FileManagerClient;
    await expect(readSkosFile(client, entry('big.json', 9 * 1024 * 1024))).rejects.toThrow();
    expect(readFileRange).not.toHaveBeenCalled();
  });
});
