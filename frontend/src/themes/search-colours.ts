import type { SearchColours } from '../features/terminal/terminal-search';

/** The search addon only takes `#RRGGBB`; other theme colour notations fall back. */
export function searchColours(theme: {
  readonly selection: string;
  readonly cursor: string;
}): SearchColours {
  const hex = (value: string, fallback: string) =>
    /^#[0-9a-f]{6}$/i.test(value) ? value : fallback;
  return { match: hex(theme.selection, '#515c6a'), activeBorder: hex(theme.cursor, '#d18616') };
}
