/**
 * Highlights a line of fenced code in an assistant answer. Colours are written as the sixteen
 * indexed ANSI colours, each token taking the one closest to the active theme's syntax colour, so
 * text already in the scrollback repaints with the terminal's palette when the theme changes.
 */
import { activeTheme } from '../../themes/active-theme';
import { parseHex, type Rgb } from '../../themes/contrast';
import type { ThemeDefinition } from '../../themes/theme-registry';
import { type EditableLanguage, editableLanguageForExtension } from '../editor/editor-language';
import { highlightLine } from '../editor/line-highlight';

const DEFAULT_FOREGROUND = '\x1b[39m';
/** Red to cyan, their bright variants and grey; black and white vanish on some backgrounds. */
const CANDIDATES = [1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14] as const;

/** Fence names that are not also a file extension. */
const FENCE_ALIASES: Readonly<Record<string, string>> = {
  javascript: 'js',
  typescript: 'ts',
  python: 'py',
  rust: 'rs',
  shell: 'sh',
  console: 'sh',
  ruby: 'rb',
  csharp: 'cs',
  'c++': 'cpp',
  'c#': 'cs',
  kotlin: 'kt',
  haskell: 'hs',
  powershell: 'ps1',
  dockerfile: 'dockerfile',
};

export function fenceLanguage(info: string): EditableLanguage {
  const name = info.toLowerCase();
  const extension = FENCE_ALIASES[name] ?? name;
  return editableLanguageForExtension(extension, extension);
}

function distance(a: Rgb, b: Rgb): number {
  return (a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2 + (a[2] - b[2]) ** 2;
}

/** The escape that switches to the ANSI colour closest to `colour`, or to the default colour. */
export function ansiFor(colour: string, theme: ThemeDefinition): string {
  const target = parseHex(colour);
  let best = distance(target, parseHex(theme.terminal.foreground));
  let index: number | undefined;
  for (const candidate of CANDIDATES) {
    const d = distance(target, parseHex(theme.terminal.ansi[candidate] ?? colour));
    if (d < best) {
      best = d;
      index = candidate;
    }
  }
  if (index === undefined) return DEFAULT_FOREGROUND;
  return `\x1b[${index < 8 ? 30 + index : 82 + index}m`;
}

export function highlightedCodeAnsi(line: string, language: EditableLanguage): string {
  const theme = activeTheme();
  const body = highlightLine(line, language)
    .map((span) =>
      span.token === undefined
        ? `${DEFAULT_FOREGROUND}${span.text}`
        : `${ansiFor(theme.syntax[span.token], theme)}${span.text}`,
    )
    .join('');
  return `${body}${DEFAULT_FOREGROUND}`;
}
