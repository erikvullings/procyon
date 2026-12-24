import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { setLocale } from '../../i18n';
import type { RagScope } from '../../models';
import { ThemesView } from './themes-view';
import { VocabularyThemesPanel } from './vocabulary-themes-view';

let root: HTMLElement;

const SCOPE = {
  kind: 'entireLibrary',
  label: 'Library',
  workspaceId: '22222222-2222-4222-8222-222222222222',
  selectedFiles: [],
  semanticSourceIds: [],
  enrolledRootIds: [],
} as RagScope;

beforeEach(() => {
  setLocale('en');
  root = document.createElement('div');
  document.body.appendChild(root);
});

afterEach(() => {
  m.mount(root, null);
  root.remove();
});

function input(selector: string, value: string): void {
  const field = root.querySelector<HTMLInputElement>(selector);
  if (field === null) throw new Error(`missing ${selector}`);
  field.value = value;
  field.dispatchEvent(new InputEvent('input', { bubbles: true }));
  m.redraw.sync();
}

function fillFilters(scope: string): void {
  input(`${scope} .fm-facet-filter-from`, '2024-01-01');
  input(`${scope} .fm-facet-filter-to`, '2024-12-31');
  input(`${scope} .fm-facet-filter-include`, 'mock-source-a, mock-source-b');
  input(`${scope} .fm-facet-filter-exclude`, 'social');
  input(`${scope} .fm-facet-filter-key`, 'views');
  input(`${scope} .fm-facet-filter-min`, '100');
  input(`${scope} .fm-facet-filter-max`, '500');
}

const EXPECTED_FACETS = [
  {
    key: 'published_at',
    op: 'range',
    value: { min: Date.UTC(2024, 0, 1), max: Date.UTC(2024, 11, 31, 23, 59, 59, 999) },
  },
  {
    key: 'source',
    op: 'in',
    value: { include: ['mock-source-a', 'mock-source-b'], exclude: ['social'] },
  },
  { key: 'views', op: 'range', value: { min: 100, max: 500 } },
];

describe('record facets in theme views', () => {
  it('analyses and looks up sources with the filters chosen in the themes view', async () => {
    const client = new MockFileManagerClient();
    const analyse = vi.spyOn(client, 'analyzeCorpusThemes');
    const sources = vi.spyOn(client, 'getCorpusThemeSources');
    m.mount(root, {
      view: () =>
        m(ThemesView, {
          client,
          scopes: [SCOPE],
          onOpenPassage: vi.fn(),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.querySelector('.fm-themes-row')).not.toBeNull());

    fillFilters('.fm-themes-view');
    root.querySelector<HTMLButtonElement>('.fm-facet-filters-apply')?.click();
    await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(2));
    expect(analyse.mock.calls[1]?.[0]).toMatchObject({ facets: EXPECTED_FACETS });

    await vi.waitFor(() => expect(root.querySelector('.fm-themes-row')).not.toBeNull());
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLButtonElement>('.fm-facet-filters-apply')?.disabled).toBe(
        false,
      ),
    );
    (root.querySelector('.fm-themes-row') as HTMLButtonElement).click();
    m.redraw.sync();
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLButtonElement>('.fm-themes-search')?.disabled).toBe(false),
    );
    (root.querySelector('.fm-themes-search') as HTMLButtonElement).click();
    await vi.waitFor(() => expect(sources).toHaveBeenCalled());
    expect(sources.mock.calls.at(-1)?.[0]).toMatchObject({ facets: EXPECTED_FACETS });
  });

  it('keeps the applied filter draft visible after a clusters/vocabulary round trip', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    const analyse = vi.spyOn(client, 'analyzeCorpusThemes');
    m.mount(root, {
      view: () =>
        m(ThemesView, {
          client,
          scopes: [SCOPE],
          onOpenPassage: vi.fn(),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.querySelector('.fm-themes-row')).not.toBeNull());

    input('.fm-themes-view .fm-facet-filter-include', 'mock-source-a');
    root.querySelector<HTMLButtonElement>('.fm-facet-filters-apply')?.click();
    await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(2));
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLButtonElement>('.fm-facet-filters-apply')?.disabled).toBe(
        false,
      ),
    );

    const modeButton = (label: string): HTMLButtonElement => {
      const button = [...root.querySelectorAll<HTMLButtonElement>('.fm-themes-mode')].find(
        (candidate) => candidate.textContent === label,
      );
      if (button === undefined) throw new Error(`missing ${label} mode`);
      return button;
    };
    modeButton('By vocabulary').click();
    m.redraw.sync();
    await vi.waitFor(() => expect(root.querySelector('.fm-vocab')).not.toBeNull());
    modeButton('Discovered themes').click();
    m.redraw.sync();
    await vi.waitFor(() =>
      expect(
        root.querySelector('.fm-themes-content > .fm-facet-filters .fm-facet-filter-include'),
      ).not.toBeNull(),
    );

    expect(
      root.querySelector<HTMLInputElement>(
        '.fm-themes-content > .fm-facet-filters .fm-facet-filter-include',
      )?.value,
    ).toBe('mock-source-a');
    expect(analyse.mock.calls.at(-1)?.[0]).toMatchObject({
      facets: [
        {
          key: 'source',
          op: 'in',
          value: { include: ['mock-source-a'], exclude: [] },
        },
      ],
    });
  });

  it('analyses vocabulary themes with the same date, source and numeric filters', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    const analyse = vi.spyOn(client, 'analyzeVocabularyThemes');
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: () => m('li'),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.textContent).toContain('Radicalisering'));

    fillFilters('.fm-vocab');
    root.querySelector<HTMLButtonElement>('.fm-facet-filters-apply')?.click();
    await vi.waitFor(() => expect(analyse).toHaveBeenCalledTimes(2));
    expect(analyse.mock.calls[1]?.[0]).toMatchObject({
      vocabularyId: 'v1',
      facets: EXPECTED_FACETS,
    });
  });

  it('shares filters in both directions across vocabulary mode remounts', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    const corpusAnalyse = vi.spyOn(client, 'analyzeCorpusThemes');
    const vocabularyAnalyse = vi.spyOn(client, 'analyzeVocabularyThemes');
    m.mount(root, {
      view: () =>
        m(ThemesView, {
          client,
          scopes: [SCOPE],
          onOpenPassage: vi.fn(),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.querySelector('.fm-themes-row')).not.toBeNull());

    const modeButton = (label: string): HTMLButtonElement => {
      const button = [...root.querySelectorAll<HTMLButtonElement>('.fm-themes-mode')].find(
        (candidate) => candidate.textContent === label,
      );
      if (button === undefined) throw new Error(`missing ${label} mode`);
      return button;
    };
    const sourceFilter = (source: string) => ({
      key: 'source',
      op: 'in',
      value: { include: [source], exclude: [] },
    });

    input('.fm-themes-view .fm-facet-filter-include', 'mock-source-a');
    root.querySelector<HTMLButtonElement>('.fm-facet-filters-apply')?.click();
    await vi.waitFor(() => expect(corpusAnalyse).toHaveBeenCalledTimes(2));
    await vi.waitFor(() =>
      expect(root.querySelector<HTMLButtonElement>('.fm-facet-filters-apply')?.disabled).toBe(
        false,
      ),
    );

    modeButton('By vocabulary').click();
    m.redraw.sync();
    await vi.waitFor(() => expect(vocabularyAnalyse).toHaveBeenCalledOnce());
    expect(vocabularyAnalyse.mock.calls[0]?.[0]).toMatchObject({
      facets: [sourceFilter('mock-source-a')],
    });
    expect(root.querySelector<HTMLInputElement>('.fm-vocab .fm-facet-filter-include')?.value).toBe(
      'mock-source-a',
    );

    input('.fm-vocab .fm-facet-filter-include', 'mock-source-b');
    root.querySelector<HTMLButtonElement>('.fm-vocab .fm-facet-filters-apply')?.click();
    await vi.waitFor(() => expect(vocabularyAnalyse).toHaveBeenCalledTimes(2));
    await vi.waitFor(() =>
      expect(
        root.querySelector<HTMLButtonElement>('.fm-vocab .fm-facet-filters-apply')?.disabled,
      ).toBe(false),
    );
    expect(vocabularyAnalyse.mock.calls.at(-1)?.[0]).toMatchObject({
      facets: [sourceFilter('mock-source-b')],
    });

    modeButton('Discovered themes').click();
    m.redraw.sync();
    await vi.waitFor(() => expect(corpusAnalyse).toHaveBeenCalledTimes(3));
    expect(corpusAnalyse.mock.calls.at(-1)?.[0]).toMatchObject({
      facets: [sourceFilter('mock-source-b')],
    });
    expect(
      root.querySelector<HTMLInputElement>(
        '.fm-themes-content > .fm-facet-filters .fm-facet-filter-include',
      )?.value,
    ).toBe('mock-source-b');

    modeButton('By vocabulary').click();
    m.redraw.sync();
    await vi.waitFor(() => expect(vocabularyAnalyse).toHaveBeenCalledTimes(3));
    expect(vocabularyAnalyse.mock.calls.at(-1)?.[0]).toMatchObject({
      facets: [sourceFilter('mock-source-b')],
    });
    expect(root.querySelector<HTMLInputElement>('.fm-vocab .fm-facet-filter-include')?.value).toBe(
      'mock-source-b',
    );
  });

  it('invalidates cluster export state when filters change in vocabulary mode', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    const corpusAnalyse = vi.spyOn(client, 'analyzeCorpusThemes');
    const vocabularyAnalyse = vi.spyOn(client, 'analyzeVocabularyThemes');
    m.mount(root, {
      view: () =>
        m(ThemesView, {
          client,
          scopes: [SCOPE],
          exportFolder: { providerId: 'file', uri: 'mock:///Documents/out/' },
          onOpenPassage: vi.fn(),
          onSearchSources: vi.fn(),
        }),
    });
    await vi.waitFor(() => expect(root.querySelector('.fm-themes-row')).not.toBeNull());

    const exportButton = (): HTMLButtonElement | null =>
      root.querySelector<HTMLButtonElement>('.fm-themes-breadcrumb button[aria-label="Export…"]');
    const modeButton = (label: string): HTMLButtonElement => {
      const button = [...root.querySelectorAll<HTMLButtonElement>('.fm-themes-mode')].find(
        (candidate) => candidate.textContent === label,
      );
      if (button === undefined) throw new Error(`missing ${label} mode`);
      return button;
    };
    expect(exportButton()).not.toBeNull();

    modeButton('By vocabulary').click();
    m.redraw.sync();
    await vi.waitFor(() => expect(vocabularyAnalyse).toHaveBeenCalledOnce());
    input('.fm-vocab .fm-facet-filter-include', 'mock-source-b');
    root.querySelector<HTMLButtonElement>('.fm-vocab .fm-facet-filters-apply')?.click();
    await vi.waitFor(() => expect(vocabularyAnalyse).toHaveBeenCalledTimes(2));
    await vi.waitFor(() =>
      expect(
        root.querySelector<HTMLButtonElement>('.fm-vocab .fm-facet-filters-apply')?.disabled,
      ).toBe(false),
    );
    expect(exportButton()).toBeNull();

    modeButton('Discovered themes').click();
    m.redraw.sync();
    await vi.waitFor(() => expect(corpusAnalyse).toHaveBeenCalledTimes(2));
    await vi.waitFor(() => expect(exportButton()).not.toBeNull());
  });
});
