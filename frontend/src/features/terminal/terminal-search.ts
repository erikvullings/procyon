/** The terminal's find bar state and its wiring to `@xterm/addon-search` (task 0515). */
import type { ISearchOptions, ISearchResultChangeEvent } from '@xterm/addon-search';
import type { IDisposable } from '@xterm/xterm';

/** The part of `SearchAddon` the find bar uses. */
export interface SearchEngine {
  findNext(term: string, options?: ISearchOptions): boolean;
  findPrevious(term: string, options?: ISearchOptions): boolean;
  clearDecorations(): void;
  onDidChangeResults(listener: (event: ISearchResultChangeEvent) => void): IDisposable;
}

export interface SearchColours {
  /** `#RRGGBB` behind every match. */
  readonly match: string;
  /** `#RRGGBB` around the current match. */
  readonly activeBorder: string;
}

export type SearchOutcome =
  | { readonly kind: 'idle' }
  | { readonly kind: 'invalidRegex' }
  | { readonly kind: 'none' }
  /** `current` is 1-based; 0 when there are too many matches to number them. */
  | { readonly kind: 'found'; readonly current: number; readonly total: number };

export interface TerminalSearchState {
  readonly open: boolean;
  readonly query: string;
  readonly caseSensitive: boolean;
  readonly regex: boolean;
  readonly outcome: SearchOutcome;
}

function isValidRegex(source: string): boolean {
  try {
    new RegExp(source);
    return true;
  } catch {
    return false;
  }
}

/** One terminal's search. `changed` is called when the result count changes on its own. */
export function createTerminalSearch(
  engine: SearchEngine,
  colours: () => SearchColours,
  changed: () => void = () => undefined,
) {
  let open = false;
  let query = '';
  let caseSensitive = false;
  let regex = false;
  let outcome: SearchOutcome = { kind: 'idle' };

  const subscription = engine.onDidChangeResults(({ resultIndex, resultCount }) => {
    if (!open || query === '') return;
    outcome =
      resultCount === 0
        ? { kind: 'none' }
        : { kind: 'found', current: resultIndex + 1, total: resultCount };
    changed();
  });

  function options(incremental: boolean): ISearchOptions {
    const { match, activeBorder } = colours();
    return {
      caseSensitive,
      regex,
      incremental,
      // Decorations highlight every match and are what makes the addon count them.
      decorations: {
        matchBackground: match,
        activeMatchBackground: match,
        activeMatchBorder: activeBorder,
        matchOverviewRuler: match,
        activeMatchColorOverviewRuler: activeBorder,
      },
    };
  }

  function search(direction: 'next' | 'previous', incremental = false): void {
    if (query === '' || (regex && !isValidRegex(query))) {
      engine.clearDecorations();
      outcome = { kind: query === '' ? 'idle' : 'invalidRegex' };
      return;
    }
    const found =
      direction === 'next'
        ? engine.findNext(query, options(incremental))
        : engine.findPrevious(query, options(false));
    // The addon reports counts through its event; this covers a host that reports none.
    if (!found) outcome = { kind: 'none' };
  }

  return {
    get state(): TerminalSearchState {
      return { open, query, caseSensitive, regex, outcome };
    },
    open(): void {
      open = true;
      search('next', true);
    },
    close(): void {
      open = false;
      outcome = { kind: 'idle' };
      engine.clearDecorations();
    },
    setQuery(value: string): void {
      query = value;
      search('next', true);
    },
    toggle(option: 'caseSensitive' | 'regex'): void {
      if (option === 'regex') regex = !regex;
      else caseSensitive = !caseSensitive;
      search('next', true);
    },
    next: (): void => search('next'),
    previous: (): void => search('previous'),
    dispose(): void {
      subscription.dispose();
    },
  };
}

export type TerminalSearch = ReturnType<typeof createTerminalSearch>;
