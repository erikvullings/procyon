/** Maps a theme to what xterm needs, so new and running terminals are painted the same way. */
import type { ITheme } from '@xterm/xterm';
import { ANSI_NAMES } from '../../themes/syntax-tokens';
import type { ThemeDefinition } from '../../themes/theme-registry';

const FALLBACK_FONT_SIZE = 12.88;

export function xtermTheme(theme: ThemeDefinition): ITheme {
  const { foreground, background, cursor, selection, ansi } = theme.terminal;
  return {
    foreground,
    background,
    cursor,
    cursorAccent: background,
    selectionBackground: selection,
    ...Object.fromEntries(ANSI_NAMES.map((name, index) => [name, ansi[index]])),
  };
}

/** The size the drawer inherits, so the terminal matches the app's own text. */
export function terminalFontSize(element: Element): number {
  const size = Number.parseFloat(getComputedStyle(element).fontSize);
  return Number.isFinite(size) ? size : FALLBACK_FONT_SIZE;
}
