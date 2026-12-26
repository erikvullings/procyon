import { describe, expect, it } from 'vitest';
import { THEMES } from '../../themes/theme-registry';
import { ansiFor, fenceLanguage } from './code-ansi';
import { repaintTerminal, xtermTheme } from './terminal-appearance';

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

  it('repaints a running terminal with the new theme and font size', () => {
    const element = document.body.appendChild(document.createElement('div'));
    element.style.fontSize = '18px';
    const terminal = { options: { fontSize: 14, theme: xtermTheme(THEMES.light) } };
    expect(repaintTerminal(terminal, THEMES.nord, element)).toBe(true);
    expect(terminal.options.theme.background).toBe(THEMES.nord.terminal.background);
    expect(terminal.options.fontSize).toBe(18);
    expect(repaintTerminal(terminal, THEMES.nord, element)).toBe(false);
    element.remove();
    expect(repaintTerminal(terminal, THEMES.light, element)).toBe(false);
    expect(terminal.options.fontSize).toBe(18);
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
