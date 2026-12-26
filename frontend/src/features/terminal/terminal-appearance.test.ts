import { describe, expect, it } from 'vitest';
import { THEMES } from '../../themes/theme-registry';
import { ansiFor, fenceLanguage } from './code-ansi';
import { xtermTheme } from './terminal-appearance';

describe('terminal appearance', () => {
  it('passes the theme’s sixteen colours, cursor and selection to xterm', () => {
    const theme = xtermTheme(THEMES.dracula);
    expect(theme).toMatchObject({
      background: THEMES.dracula.colours['--fm-surface'],
      foreground: THEMES.dracula.colours['--fm-text'],
      cursor: '#f8f8f2',
      selectionBackground: '#44475a',
      black: '#21222c',
      magenta: '#ff79c6',
      brightWhite: '#ffffff',
    });
  });

  it('picks the palette colour closest to a syntax colour', () => {
    expect(ansiFor(THEMES.dracula.syntax.keyword, THEMES.dracula)).toBe('\x1b[35m');
    expect(ansiFor(THEMES.dracula.syntax.variable, THEMES.dracula)).toBe('\x1b[39m');
  });

  it('understands fence names', () => {
    expect(fenceLanguage('TypeScript')).toBe('typescript');
    expect(fenceLanguage('bash')).toBe('shell');
    expect(fenceLanguage('')).toBe('text');
  });
});
