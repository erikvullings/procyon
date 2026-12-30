import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { setLocale } from '../../i18n';
import type { RagScope } from '../../models';
import { ConceptRecordsPanel } from './concept-records';
import { timestampOf, urlAtTime } from './concept-records-model';
import { highlightHtml } from './passage-highlight';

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

describe('ConceptRecordsPanel', () => {
  it('shows one row per record and opens it with every passage explained', async () => {
    const client = new MockFileManagerClient();
    const sentence = vi.spyOn(client, 'findBestSentence');
    m.mount(root, {
      view: () =>
        m(ConceptRecordsPanel, {
          client,
          scope: SCOPE,
          vocabularyId: 'v1',
          conceptUri: 'urn:c',
          facets: [],
          // Keyed, like the real passage row.
          renderPassage: (passage, _failed, explanation) =>
            m('li.passage', { key: passage.chunkId }, [
              `${passage.excerpt} | ${explanation.why}`,
              m('a', { href: explanation.time?.href }),
            ]),
        }),
    });
    await vi.waitFor(() => expect(root.querySelectorAll('.fm-record-row')).toHaveLength(2));
    const row = root.querySelector<HTMLButtonElement>('.fm-record-row');
    expect(row?.textContent).toContain('De grote onthulling');
    expect(row?.textContent).toContain('2 of 4 parts match (50%)');
    expect(row?.textContent).toContain('Closest to “complot”');

    row?.click();
    await vi.waitFor(() => expect(root.querySelectorAll('li.passage')).toHaveLength(2));
    await vi.waitFor(() => expect(sentence).toHaveBeenCalledTimes(2));
    expect(root.querySelector('li.passage a')?.getAttribute('href')).toBe(
      'https://youtu.be/abc?t=760',
    );
  });

  it('reads transcript markers and links only hosts that can start at a time', () => {
    expect(timestampOf('intro [1:02:03] tekst')).toEqual({ label: '1:02:03', seconds: 3723 });
    expect(timestampOf('geen tijd')).toBeUndefined();
    expect(timestampOf('[00:10] Een. [00:20] Twee.', 'Twee.')?.seconds).toBe(20);
    expect(urlAtTime('https://www.youtube.com/watch?v=x', 5)).toContain('t=5');
    expect(urlAtTime('https://example.org/video', 5)).toBeUndefined();
    expect(urlAtTime('javascript:alert(1)', 5)).toBeUndefined();
  });

  it('marks text only, never markup', () => {
    const html = highlightHtml('<p class="strong">Een strong complot.</p>', {
      sentence: 'Een strong complot.',
      term: 'strong',
    });
    expect(html).toContain('<p class="strong">');
    expect(html).toContain('<mark class="fm-best-sentence">');
    expect(highlightHtml('<p>this is <em>very</em> odd</p>', { term: 'is' })).toBe(
      '<p>this <mark class="fm-term-hit">is</mark> <em>very</em> odd</p>',
    );
    expect(highlightHtml('<p>is <em>very</em> odd</p>', { sentence: 'is very odd' })).toContain(
      '<em><mark class="fm-best-sentence">very</mark></em>',
    );
  });
});
