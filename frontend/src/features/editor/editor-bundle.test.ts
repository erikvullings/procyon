/** Parsers must stay out of the start-up bundle: one static import would pull its language in. */
import { describe, expect, it } from 'vitest';

const sources = import.meta.glob<string>(['../../**/*.ts', '!../../**/*.test.ts'], {
  eager: true,
  query: '?raw',
  import: 'default',
});

const STATIC_PARSER_IMPORT =
  /^(?:import|export)(?! type)[^;]*?from\s+'@codemirror\/(?:lang-|legacy-modes|lint)[^']*'/m;

describe('editor bundle', () => {
  it('loads every language parser with a dynamic import', () => {
    expect(Object.keys(sources).length).toBeGreaterThan(100);
    const offenders = Object.entries(sources)
      .filter(([, source]) => STATIC_PARSER_IMPORT.test(source))
      .map(([path]) => path);
    expect(offenders).toEqual([]);
  });
});
