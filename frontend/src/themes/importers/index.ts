/** Reads a theme file of any supported kind, and writes Procyon's own export format. */
import type { CustomTheme } from '../custom-theme';
import { THEME_IDS, THEMES, type ThemeSetting } from '../theme-registry';
import { readBase16 } from './base16';
import { completeTheme } from './complete';
import { readItermColors } from './iterm';
import { isRecord, parseJsonWithComments } from './jsonc';
import { type ImportResult, type SchemeColours, ThemeImportError } from './types';
import { readVsCodeTheme } from './vscode';
import { readWindowsTerminalScheme } from './windows-terminal';

export { type ImportResult, ThemeImportError } from './types';

/** Marks a file written by {@link exportTheme}. */
const EXPORT_FORMAT = 'procyon-theme';

export function exportTheme(theme: CustomTheme): string {
  const { id: _, ...rest } = theme;
  return JSON.stringify({ format: EXPORT_FORMAT, version: 1, ...rest }, null, 2);
}

function readExport(json: Record<string, unknown>, id: string, name: string): ImportResult {
  const strings = (value: unknown) =>
    Object.fromEntries(
      Object.entries(isRecord(value) ? value : {}).filter(
        (entry): entry is [string, string] => typeof entry[1] === 'string',
      ),
    );
  const terminal = isRecord(json.terminal) ? json.terminal : {};
  const text = (value: unknown) => (typeof value === 'string' ? value : '');
  const basedOn = THEME_IDS.find((candidate) => candidate === json.basedOn) ?? THEMES.light.id;
  return {
    theme: {
      id,
      name: text(json.name) || name,
      basedOn: basedOn as ThemeSetting,
      colours: strings(json.colours),
      syntax: strings(json.syntax),
      terminal: {
        foreground: text(terminal.foreground),
        background: text(terminal.background),
        cursor: text(terminal.cursor),
        selection: text(terminal.selection),
        ansi: Array.isArray(terminal.ansi) ? terminal.ansi.map(text) : [],
      },
    },
    guessed: [],
  };
}

/** Throws {@link ThemeImportError} when the file is not a theme this understands. */
export function importTheme(fileName: string, text: string, id: string): ImportResult {
  const name = fileName.replace(/\.[^.]+$/, '');
  const complete = (scheme: SchemeColours) => completeTheme(scheme, id, name);
  if (/\.itermcolors$/i.test(fileName) || text.trimStart().startsWith('<?xml')) {
    return complete(readItermColors(text));
  }
  if (/\.ya?ml$/i.test(fileName)) return complete(readBase16(text));
  const json = parseJsonWithComments(text);
  if (!isRecord(json)) throw new ThemeImportError('unreadable');
  if (json.format === EXPORT_FORMAT) return readExport(json, id, name);
  if (isRecord(json.colors) || Array.isArray(json.tokenColors)) {
    return complete(readVsCodeTheme(json));
  }
  return complete(readWindowsTerminalScheme(json));
}
