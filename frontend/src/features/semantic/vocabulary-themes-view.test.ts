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
});
