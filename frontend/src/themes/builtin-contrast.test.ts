import { describe, expect, it } from 'vitest';
import { contrastRatio } from './contrast';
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
