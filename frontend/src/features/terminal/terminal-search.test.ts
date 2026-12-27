import type { ISearchOptions, ISearchResultChangeEvent } from '@xterm/addon-search';
import { describe, expect, it, vi } from 'vitest';
import { createTerminalSearch } from './terminal-search';

function fakeEngine(found = true) {
  const calls: { direction: string; term: string; options: ISearchOptions | undefined }[] = [];
  let report: (event: ISearchResultChangeEvent) => void = () => undefined;
  const engine = {
    findNext: (term: string, options?: ISearchOptions) => {
      calls.push({ direction: 'next', term, options });
      return found;
    },
    findPrevious: (term: string, options?: ISearchOptions) => {
      calls.push({ direction: 'previous', term, options });
      return found;
    },
    clearDecorations: vi.fn(),
    onDidChangeResults: (listener: (event: ISearchResultChangeEvent) => void) => {
      report = listener;
      return { dispose: () => undefined };
    },
  };
  return { engine, calls, report: (event: ISearchResultChangeEvent) => report(event) };
}

const colours = () => ({ match: '#112233', activeBorder: '#445566' });

describe('terminal search', () => {
  it('passes the case and regex choices to the addon, in both directions', () => {
    const { engine, calls } = fakeEngine();
    const search = createTerminalSearch(engine, colours);
    search.open();
    search.setQuery('er+or');
    search.toggle('regex');
    search.toggle('caseSensitive');
    search.next();
    search.previous();

    expect(calls.map((c) => [c.direction, c.options?.regex, c.options?.caseSensitive])).toEqual([
      ['next', false, false],
      ['next', true, false],
      ['next', true, true],
      ['next', true, true],
      ['previous', true, true],
    ]);
    expect(calls[0]?.options?.incremental).toBe(true);
    expect(calls[3]?.options?.incremental).toBe(false);
    expect(calls[0]?.options?.decorations?.activeMatchBorder).toBe('#445566');
  });

  it('counts the matches the addon reports', () => {
    const { engine, report } = fakeEngine();
    const changed = vi.fn();
    const search = createTerminalSearch(engine, colours, changed);
    search.open();
    search.setQuery('a');
    report({ resultIndex: 1, resultCount: 3 });
    expect(search.state.outcome).toEqual({ kind: 'found', current: 2, total: 3 });
    report({ resultIndex: -1, resultCount: 0 });
    expect(search.state.outcome).toEqual({ kind: 'none' });
    expect(changed).toHaveBeenCalledTimes(2);
  });

  it('does not search for an unfinished regex, and clears the highlights on close', () => {
    const { engine, calls } = fakeEngine();
    const search = createTerminalSearch(engine, colours);
    search.open();
    search.toggle('regex');
    search.setQuery('(');
    expect(search.state.outcome).toEqual({ kind: 'invalidRegex' });
    expect(calls).toEqual([]);
    engine.clearDecorations.mockClear();
    search.close();
    expect(engine.clearDecorations).toHaveBeenCalledOnce();
    expect(search.state.open).toBe(false);
  });
});
