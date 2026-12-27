import m from 'mithril';
import { describe, expect, it } from 'vitest';
import { findBar } from './terminal-find-bar';
import type { TerminalSearch } from './terminal-search';

describe('terminal find bar', () => {
  it('numbers the current match', () => {
    const search: TerminalSearch = {
      state: {
        open: true,
        query: 'needle',
        caseSensitive: false,
        regex: false,
        outcome: { kind: 'found', current: 1, total: 3 },
      },
      open: () => undefined,
      close: () => undefined,
      setQuery: () => undefined,
      toggle: () => undefined,
      next: () => undefined,
      previous: () => undefined,
      dispose: () => undefined,
    };
    const root = document.createElement('div');

    m.render(
      root,
      findBar(search, () => undefined),
    );

    expect(root.querySelector('.fm-terminal-find-count')?.textContent).toBe('1 of 3');
  });
});
