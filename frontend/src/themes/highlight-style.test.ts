import { tags } from '@lezer/highlight';
import { describe, expect, it } from 'vitest';
import { highlightStyleFor, syntaxTokenOf, tokenHighlighter } from './highlight-style';
import { ANSI_NAMES, SYNTAX_TOKENS } from './syntax-tokens';
import { THEMES } from './theme-registry';

describe('theme syntax and terminal palettes', () => {
  it('gives every theme each syntax token, sixteen ANSI colours, cursor and selection', () => {
    for (const theme of Object.values(THEMES)) {
      expect(Object.keys(theme.syntax).sort()).toEqual([...SYNTAX_TOKENS].sort());
      expect(theme.terminal.ansi).toHaveLength(ANSI_NAMES.length);
      for (const colour of [
        ...Object.values(theme.syntax),
        ...theme.terminal.ansi,
        theme.terminal.cursor,
        theme.terminal.selection,
        theme.terminal.foreground,
        theme.terminal.background,
      ]) {
        expect(colour, theme.name).toMatch(/^#[\da-f]{6}$/i);
      }
    }
  });

  it('maps Lezer tags to tokens, preferring the more specific tag', () => {
    const tokenFor = (tag: (typeof tags)['keyword']) =>
      syntaxTokenOf(tokenHighlighter.style([tag]) ?? '');
    expect(tokenFor(tags.keyword)).toBe('keyword');
    expect(tokenFor(tags.function(tags.variableName))).toBe('function');
    expect(tokenFor(tags.definition(tags.variableName))).toBe('variable');
    expect(tokenFor(tags.lineComment)).toBe('comment');
    expect(tokenFor(tags.attributeName)).toBe('attribute');
  });

  it('builds one style per palette, using that theme’s colours', () => {
    const dracula = highlightStyleFor(THEMES.dracula);
    expect(highlightStyleFor(THEMES.dracula)).toBe(dracula);
    expect(highlightStyleFor(THEMES.nord)).not.toBe(dracula);
    expect(dracula.module?.getRules()).toContain(THEMES.dracula.syntax.keyword);
  });
});
