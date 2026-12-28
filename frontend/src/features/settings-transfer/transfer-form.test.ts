import { describe, expect, it } from 'vitest';
import { bundleFile, importChoices } from './transfer-form';

const entry = (name: string) => ({
  kind: 'file' as const,
  name,
  location: { providerId: 'local', uri: `file:///tmp/${name}` },
});

describe('settings transfer form', () => {
  it('offers import only for one selected zip', () => {
    expect(bundleFile([entry('a.zip')])?.uri).toBe('file:///tmp/a.zip');
    expect(bundleFile([entry('a.json')])).toBeUndefined();
    expect(bundleFile([entry('a.zip'), entry('b.zip')])).toBeUndefined();
  });

  it('imports only the sections given a mode', () => {
    expect(importChoices({ themes: 'replace', toolbar: 'skip', general: 'merge' })).toEqual([
      { section: 'general', mode: 'merge' },
      { section: 'themes', mode: 'replace' },
    ]);
  });
});
