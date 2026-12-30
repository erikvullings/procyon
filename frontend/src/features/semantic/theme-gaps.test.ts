import m from 'mithril';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MockFileManagerClient } from '../../api/client/mock-file-manager-client';
import { setLocale } from '../../i18n';
import type { RagScope } from '../../models';
import { ThemeGapsPanel } from './theme-gaps';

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

const button = (selector: string) => root.querySelector<HTMLButtonElement>(selector);

describe('ThemeGapsPanel', () => {
  it('lists uncovered themes, proposes one and accepts it with labelling', async () => {
    const client = new MockFileManagerClient();
    vi.spyOn(client, 'listSemanticVocabularies').mockResolvedValue([
      { id: 'v1', name: 'Topics' } as never,
    ]);
    const propose = vi.spyOn(client, 'proposeThemeConcept');
    const review = vi
      .spyOn(client, 'reviewSemanticConceptCandidate')
      .mockResolvedValue({} as never);
    const label = vi.spyOn(client, 'analyzeVocabularyThemes').mockResolvedValue({} as never);
    m.mount(root, {
      view: () =>
        m(ThemeGapsPanel, {
          client,
          scope: SCOPE,
          fingerprint: 'f1',
          facets: [],
          labelOf: (theme) => `Theme ${theme}`,
          renderPassage: () => undefined,
        }),
    });
    const details = root.querySelector('details');
    if (details === null) throw new Error('no panel');
    details.open = true;
    details.dispatchEvent(new Event('toggle'));
    await vi.waitFor(() => expect(button('.fm-gap-show')).not.toBeNull());

    button('.fm-gap-show')?.click();
    await vi.waitFor(() => expect(root.textContent).toContain('3 of 4 passages'));
    button('.fm-gap-propose')?.click();
    await vi.waitFor(() => expect(button('.fm-gap-accept')).not.toBeNull());
    expect(propose.mock.lastCall?.[0]).toMatchObject({ theme: 0, label: 'Theme 0' });

    button('.fm-gap-accept')?.click();
    await vi.waitFor(() =>
      expect(label.mock.lastCall?.[0]).toMatchObject({ backgroundLabelling: true }),
    );
    expect(review).toHaveBeenCalledWith({
      vocabularyId: 'v1',
      candidateId: 'theme-0',
      action: 'accept',
    });
  });
});
