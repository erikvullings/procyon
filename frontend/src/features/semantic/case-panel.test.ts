import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { setLocale } from '../../i18n';
import type { RagScope, ThemePassage } from '../../models';
import { CasePanel } from './case-panel';
import { createCases, manifestOf } from './cases';

let root: HTMLElement;
const SCOPE = { kind: 'entireLibrary', label: 'Library', workspaceId: 'w' } as unknown as RagScope;
const passage: ThemePassage = {
  chunkId: 'c1',
  sourceId: 's1',
  title: 'posts.jsonl',
  sourcePosition: 0,
  sectionPath: [],
  provenance: '{"kind":"jsonlRecord","line":3,"byte_offset":40}',
  excerpt: 'Een complot.',
};

beforeEach(() => {
  setLocale('en');
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

describe('CasePanel', () => {
  it('lists pinned passages, saves a note and exports with the analysis', async () => {
    const client = new MockFileManagerClient();
    const exported = vi.spyOn(client, 'exportCase');
    const cases = createCases(() => client);
    const analysis = { scope: SCOPE, vocabularyId: 'v1' };
    m.mount(root, { view: () => m(CasePanel, { cases, analysis }) });

    // Two pins before the first has finished still make one case.
    void cases.pin('w', passage, { vocabularyId: 'v1', conceptUri: 'urn:c' });
    await cases.pin('w', { ...passage, chunkId: 'c2' });
    expect(cases.list()).toHaveLength(1);
    await vi.waitFor(() => expect(root.querySelectorAll('.fm-case-item')).toHaveLength(2));

    const note = root.querySelector('textarea');
    if (note === null) throw new Error('no note field');
    note.value = 'checked';
    note.dispatchEvent(new Event('change'));
    await vi.waitFor(() => expect(cases.active()?.items[0]?.note).toBe('checked'));

    vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x');
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined);
    root.querySelector<HTMLButtonElement>('[data-export="jsonl"]')?.click();
    await vi.waitFor(() =>
      expect(exported.mock.lastCall?.[0]).toMatchObject({ format: 'jsonl', analysis }),
    );
  });

  it('reads the manifest from an exported file', () => {
    const line = JSON.stringify({ case: 'x', manifest: { vocabularyDigest: 'd' } });
    expect(manifestOf(`${line}\n{"id":1}\n`)?.vocabularyDigest).toBe('d');
    expect(manifestOf('id,line\n')).toBeUndefined();
  });
});
