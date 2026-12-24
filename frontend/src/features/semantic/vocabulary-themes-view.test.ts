import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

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
});

describe('VocabularyThemesPanel analysis panels', () => {
  function mountPanel(client: MockFileManagerClient): void {
    m.mount(root, {
      view: () =>
        m(VocabularyThemesPanel, {
          client,
          scope: SCOPE,
          renderPassage: (passage) => m('li.passage', passage.title),
          onSearchSources: vi.fn(),
        }),
    });
  }

  function vocabularyClient(): MockFileManagerClient {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Subversief' } as never,
    ]);
    return client;
  }

  it('renders the timeline, source matrix and emerging concepts from the mock fixture', async () => {
    const client = vocabularyClient();
    const analysis = vi.spyOn(client, 'analyzeConceptAnalysis');
    mountPanel(client);

    await vi.waitFor(() =>
      expect(root.querySelector('.fm-vocab-analysis-timeline-svg')).not.toBeNull(),
    );
    expect(root.querySelectorAll('.fm-vocab-analysis-matrix-cell')).toHaveLength(4);
    expect(root.querySelector('.fm-vocab-analysis-emerging')?.textContent).toContain(
      'Complotdenken',
    );
    expect(analysis).toHaveBeenCalledWith(
      expect.objectContaining({ scope: SCOPE, vocabularyId: 'v1' }),
    );
  });

  it('refetches with source and concept filters when a matrix cell is clicked', async () => {
    const client = vocabularyClient();
    const analysis = vi.spyOn(client, 'analyzeConceptAnalysis');
    mountPanel(client);
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-vocab-analysis-matrix-cell')).not.toBeNull(),
    );
    const initialCalls = analysis.mock.calls.length;

    root.querySelector<HTMLButtonElement>('.fm-vocab-analysis-matrix-cell')?.click();

    await vi.waitFor(() => expect(analysis).toHaveBeenCalledTimes(initialCalls + 1));
    expect(analysis.mock.calls.at(-1)?.[0]).toMatchObject({
      sourceIds: ['mock-source-a'],
      concepts: ['https://example.test/concepts/conspiracy'],
    });
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-vocab-analysis-passages-list')).not.toBeNull(),
    );
    expect(root.querySelector('.fm-vocab-analysis-passages-list')?.textContent).toContain(
      'Port report.txt',
    );
  });

  it('refetches with weightBy and sorts analysis passages by the reach facet', async () => {
    const client = vocabularyClient();
    const analysis = vi.spyOn(client, 'analyzeConceptAnalysis');
    mountPanel(client);
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-vocab-analysis-reach select')).not.toBeNull(),
    );
    const initialCalls = analysis.mock.calls.length;
    const select = root.querySelector<HTMLSelectElement>('.fm-vocab-analysis-reach select');
    if (select === null) throw new Error('reach select is missing');
    select.value = 'viewsCount';
    select.dispatchEvent(new Event('change', { bubbles: true }));

    await vi.waitFor(() => expect(analysis).toHaveBeenCalledTimes(initialCalls + 1));
    expect(analysis.mock.calls.at(-1)?.[0]).toMatchObject({ weightBy: 'viewsCount' });
    await vi.waitFor(() => expect(root.textContent).toContain('weighted by viewsCount'));
    const passages = root.querySelector('.fm-vocab-analysis-passages-list')?.textContent ?? '';
    expect(passages.indexOf('Finance notes.txt')).toBeLessThan(passages.indexOf('Port report.txt'));
  });

  it('brushes a date range and clears it with a refetch', async () => {
    const client = vocabularyClient();
    const analysis = vi.spyOn(client, 'analyzeConceptAnalysis');
    mountPanel(client);
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-vocab-analysis-timeline-svg')).not.toBeNull(),
    );
    const initialCalls = analysis.mock.calls.length;
    const pointer = (type: string, clientX: number): void => {
      const svg = root.querySelector('.fm-vocab-analysis-timeline-svg');
      if (svg === null) throw new Error('timeline SVG is missing');
      const event = new Event(type, { bubbles: true, cancelable: true });
      Object.defineProperty(event, 'clientX', { value: clientX });
      Object.defineProperty(event, 'pointerId', { value: 1 });
      svg.dispatchEvent(event);
    };

    pointer('pointerdown', 24);
    pointer('pointermove', 320);
    pointer('pointerup', 616);

    await vi.waitFor(() => expect(analysis).toHaveBeenCalledTimes(initialCalls + 1));
    expect(analysis.mock.calls.at(-1)?.[0]).toMatchObject({
      dateFromMs: Date.UTC(2026, 0, 5),
      dateToMs: Date.UTC(2026, 0, 19),
    });
    await vi.waitFor(() => expect(root.querySelector('.fm-vocab-analysis-clear')).not.toBeNull());
    root.querySelector<HTMLButtonElement>('.fm-vocab-analysis-clear')?.click();
    await vi.waitFor(() => expect(analysis).toHaveBeenCalledTimes(initialCalls + 2));
    expect(analysis.mock.calls.at(-1)?.[0].dateFromMs).toBeUndefined();
    expect(analysis.mock.calls.at(-1)?.[0].dateToMs).toBeUndefined();
  });

  it('filters both concepts when a co-occurrence edge is chosen', async () => {
    const client = vocabularyClient();
    const analysis = vi.spyOn(client, 'analyzeConceptAnalysis');
    mountPanel(client);
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-vocab-analysis-edge-button')).not.toBeNull(),
    );
    const initialCalls = analysis.mock.calls.length;

    root.querySelector<HTMLButtonElement>('.fm-vocab-analysis-edge-button')?.click();

    await vi.waitFor(() => expect(analysis).toHaveBeenCalledTimes(initialCalls + 1));
    const request = analysis.mock.calls.at(-1)?.[0];
    expect(request).toMatchObject({
      concepts: [
        'https://example.test/concepts/conspiracy',
        'https://example.test/concepts/radicalisation',
      ],
    });
    expect(request?.sourceIds).toBeUndefined();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-vocab-analysis-passages-list')).not.toBeNull(),
    );
  });

  it('uses weighted values for timeline geometry and its axis', async () => {
    const client = vocabularyClient();
    mountPanel(client);
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-vocab-analysis-timeline-svg')).not.toBeNull(),
    );
    expect(root.querySelector('.fm-vocab-analysis-timeline-axis')?.textContent).toBe('14');
    const select = root.querySelector<HTMLSelectElement>('.fm-vocab-analysis-reach select');
    if (select === null) throw new Error('reach select is missing');
    select.value = 'viewsCount';
    select.dispatchEvent(new Event('change', { bubbles: true }));

    await vi.waitFor(() => expect(root.textContent).toContain('weighted by viewsCount'));
    expect(root.querySelector('.fm-vocab-analysis-timeline-axis')?.textContent).toBe('140');
  });

  it('scopes matrix passages to the clicked source and restores tree details', async () => {
    const client = vocabularyClient();
    mountPanel(client);
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-vocab-analysis-matrix-cell')).not.toBeNull(),
    );
    root
      .querySelector<HTMLButtonElement>(
        '.fm-vocab-analysis-matrix-cell[data-source-id="mock-source-a"][data-concept-uri="https://example.test/concepts/conspiracy"]',
      )
      ?.click();
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-vocab-analysis-passages-list')).not.toBeNull(),
    );
    const analysisDetails = root.querySelector('.fm-vocab-details.fm-vocab-analysis-passages');
    expect(analysisDetails?.textContent).toContain('Port report.txt');
    expect(analysisDetails?.textContent).not.toContain('Finance notes.txt');

    const label = [...root.querySelectorAll<HTMLButtonElement>('.fm-vocab-label')].find(
      (button) => button.textContent === 'Complotdenken',
    );
    label?.click();
    m.redraw.sync();
    expect(root.querySelector('.fm-vocab-details.fm-vocab-analysis-passages')).toBeNull();
    expect(
      root.querySelector('.fm-vocab-details-column > .fm-vocab-details')?.textContent,
    ).toContain('Complotdenken');
  });

  it('downloads the timeline CSV through a Blob object URL', async () => {
    const client = vocabularyClient();
    mountPanel(client);
    await vi.waitFor(() =>
      expect(root.querySelector('.fm-vocab-analysis-timeline-svg')).not.toBeNull(),
    );
    const originalCreate = URL.createObjectURL;
    const originalRevoke = URL.revokeObjectURL;
    const createObjectURL = vi.fn((_blob: Blob) => 'blob:concept-timeline');
    const revokeObjectURL = vi.fn();
    URL.createObjectURL = createObjectURL as typeof URL.createObjectURL;
    URL.revokeObjectURL = revokeObjectURL as typeof URL.revokeObjectURL;
    const filenames: string[] = [];
    const anchorClick = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (
      this: HTMLAnchorElement,
    ) {
      filenames.push(this.download);
    });
    try {
      const timeline = [...root.querySelectorAll('.fm-vocab-analysis-panel')].find(
        (panel) => panel.querySelector('h4')?.textContent === 'Timeline',
      );
      timeline?.querySelector<HTMLButtonElement>('.fm-vocab-analysis-export')?.click();
      expect(createObjectURL).toHaveBeenCalledOnce();
      expect(createObjectURL.mock.calls[0]?.[0]).toBeInstanceOf(Blob);
      expect(filenames).toEqual(['concept-timeline.csv']);
      expect(revokeObjectURL).toHaveBeenCalledWith('blob:concept-timeline');
    } finally {
      anchorClick.mockRestore();
      URL.createObjectURL = originalCreate;
      URL.revokeObjectURL = originalRevoke;
    }
  });
});
