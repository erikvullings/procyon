import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { contrastRatio } from './contrast';
import { SYNTAX_TOKENS } from './syntax-tokens';
import { type ColourToken, THEMES } from './theme-registry';

const WCAG_AA = 4.5;

/** Every text colour with each surface it is written on. */
const PAIRS: readonly (readonly [ColourToken, ColourToken])[] = [
  ['--fm-text', '--fm-background'],
  ['--fm-text', '--fm-surface'],
  ['--fm-text', '--fm-surface-elevated'],
  ['--fm-text', '--fm-selection'],
  ['--fm-text', '--fm-editor-selection'],
  ['--fm-text-muted', '--fm-surface'],
  ['--fm-accent', '--fm-surface'],
  ['--fm-on-accent', '--fm-accent'],
  ['--fm-error', '--fm-surface'],
  ['--fm-warning', '--fm-surface'],
  ['--fm-success', '--fm-surface'],
  ['--fm-selected-row-text', '--fm-surface'],
  ['--fm-cursor-row-text', '--fm-cursor-row-background'],
  ['--fm-cursor-selected-row-text', '--fm-cursor-row-background'],
  ['--fm-search-highlight-text', '--fm-search-highlight'],
  ['--fm-search-highlight-text', '--fm-search-highlight-active'],
];

describe('built-in theme contrast', () => {
  for (const theme of Object.values(THEMES)) {
    it(`${theme.name} passes WCAG AA for its text and background pairs`, () => {
      const failing = PAIRS.map(([text, background]) => ({
        pair: `${text} on ${background}`,
        ratio: contrastRatio(theme.colours[text], theme.colours[background]),
      })).filter(({ ratio }) => ratio < WCAG_AA);
      expect(failing).toEqual([]);
    });

    it(`${theme.name} passes WCAG AA for terminal text`, () => {
      expect(
        contrastRatio(theme.terminal.foreground, theme.terminal.background),
      ).toBeGreaterThanOrEqual(WCAG_AA);
    });
  }
});

/** Our own palettes; the named schemes keep their authors' syntax colours, some below AA. */
const OWN_SYNTAX = ['light', 'dark', 'highContrastLight', 'highContrastDark'] as const;

describe('syntax colour contrast', () => {
  for (const id of OWN_SYNTAX) {
    it(`${THEMES[id].name} syntax colours pass WCAG AA on the surface`, () => {
      const theme = THEMES[id];
      const failing = SYNTAX_TOKENS.filter(
        (token) => contrastRatio(theme.syntax[token], theme.colours['--fm-surface']) < WCAG_AA,
      );
      expect(failing).toEqual([]);
    });
  }
});

describe('high contrast', () => {
  it('gives the high contrast themes at least 7:1 for body text', () => {
    for (const theme of [THEMES.highContrastLight, THEMES.highContrastDark]) {
      for (const token of ['--fm-text', '--fm-text-muted'] as const) {
        expect(
          contrastRatio(theme.colours[token], theme.colours['--fm-surface']),
        ).toBeGreaterThanOrEqual(7);
      }
    }
  });

  it('handles forced colours for panes, dialogs, focus rings and selection', () => {
    const css = readFileSync(join(process.cwd(), 'src/themes/forced-colors.css'), 'utf8');
    expect(css).toContain('@media (forced-colors: active)');
    for (const selector of ['.fm-cursor-row', '.modal', ':focus-visible', '::selection']) {
      expect(css).toContain(selector);
    }
  });
});
