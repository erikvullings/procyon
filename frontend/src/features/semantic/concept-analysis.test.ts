import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { setLocale } from '../../i18n';
import type { Period, RagScope } from '../../models';
import { ConceptAnalysisPanel } from './concept-analysis';
import { csv, timelineBars } from './concept-analysis-model';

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

describe('ConceptAnalysisPanel', () => {
  it('brushes a period and opens the records behind a cell and an edge', async () => {
    const client = new MockFileManagerClient();
    const counts = vi.spyOn(client, 'analyzeConceptCounts');
    const records = vi.spyOn(client, 'listConceptRecords');
    let period: Period | undefined;
    m.mount(root, {
      view: () =>
        m(ConceptAnalysisPanel, {
          client,
          scope: SCOPE,
          vocabularyId: 'v1',
          focus: undefined,
          facets: [],
          period,
          stance: 'promotes',
          onPeriod: (next) => {
            period = next;
          },
          renderPassage: (passage) => m('li', { key: passage.chunkId }),
        }),
    });
    await vi.waitFor(() => expect(root.querySelectorAll('.fm-analysis-bar')).toHaveLength(3));

    root.querySelector('.fm-analysis-bar')?.dispatchEvent(new MouseEvent('click'));
    m.redraw.sync();
    await vi.waitFor(() => expect(counts).toHaveBeenCalledTimes(2));
    expect(counts.mock.lastCall?.[0]).toMatchObject({
      stance: 'promotes',
      period: { fromMs: Date.UTC(2026, 0, 1), toMs: Date.UTC(2026, 0, 2) - 1 },
    });

    await vi.waitFor(() => expect(root.querySelector('.fm-analysis-cell')).not.toBeNull());
    root.querySelector<HTMLButtonElement>('.fm-analysis-cell')?.click();
    await vi.waitFor(() => expect(records).toHaveBeenCalled());
    expect(records.mock.lastCall?.[0]).toMatchObject({
      conceptUri: 'urn:c',
      source: 'channel-a',
      stance: 'promotes',
    });

    root.querySelector<HTMLButtonElement>('.fm-analysis-pairs button')?.click();
    await vi.waitFor(() =>
      expect(records.mock.lastCall?.[0]).toMatchObject({ alsoConceptUri: 'urn:d' }),
    );
  });

  it('keeps empty days as bars and defuses formulas in exports', async () => {
    const analysis = await new MockFileManagerClient().analyzeConceptCounts({
      scope: SCOPE,
      vocabularyId: 'v1',
    });
    expect(timelineBars(analysis, false).map((bar) => bar.total)).toEqual([2, 0, 18]);
    expect(timelineBars(analysis, true).at(-1)?.total).toBe(1800);
    expect(csv([['=1+1', 'a,b', -2]])).toBe(`'=1+1,"a,b",-2\r\n`);
  });
});
