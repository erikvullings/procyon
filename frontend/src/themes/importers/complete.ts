/** Fills everything a scheme leaves out, and reports what was filled. */
import { contrastRatio, mixHex } from '../contrast';
import { copyTheme, EDITABLE_COLOUR_TOKENS, type EditableColourToken } from '../custom-theme';
import { ANSI_NAMES, SYNTAX_TOKENS, type SyntaxToken } from '../syntax-tokens';
import { THEMES, type ThemeBase } from '../theme-registry';
import { type ImportResult, type SchemeColours, ThemeImportError } from './types';

/** The ANSI colour a syntax token takes when the scheme names none; absent means the text colour. */
const SYNTAX_FROM_ANSI: Partial<Record<SyntaxToken, number>> = {
  keyword: 5,
  type: 3,
  function: 4,
  string: 2,
  number: 5,
  constant: 5,
  comment: 8,
  tag: 1,
  attribute: 3,
  heading: 4,
  link: 6,
  regexp: 6,
  meta: 6,
  invalid: 1,
};

function baseOf(background: string): ThemeBase {
  return contrastRatio(background, '#000000') < contrastRatio(background, '#ffffff')
    ? 'dark'
    : 'light';
}

export function completeTheme(
  scheme: SchemeColours,
  id: string,
  fallbackName: string,
): ImportResult {
  const given = scheme.colours;
  const background = given['--fm-surface'] ?? given['--fm-background'];
  const foreground = given['--fm-text'];
  if (background === undefined && foreground === undefined) {
    throw new ThemeImportError('noColours');
  }
  const base = baseOf(background ?? (baseOf(foreground ?? '') === 'dark' ? '#ffffff' : '#000000'));
  const template = copyTheme(THEMES[base], id, scheme.name?.trim() || fallbackName);
  const builtin = (token: EditableColourToken) => template.colours[token] ?? '#000000';
  const bg = background ?? builtin('--fm-surface');
  const fg = foreground ?? builtin('--fm-text');
  const ansi = (index: number) => scheme.ansi[index];
  const accent = given['--fm-accent'] ?? ansi(4) ?? builtin('--fm-accent');
  const onAccent =
    given['--fm-on-accent'] ?? (contrastRatio(accent, bg) >= contrastRatio(accent, fg) ? bg : fg);
  const muted = mixHex(fg, bg, 0.75);
  const selection = scheme.selection ?? mixHex(accent, bg, 0.3);
  const warning = ansi(3) ?? builtin('--fm-warning');

  const derived: Record<EditableColourToken, string> = {
    '--fm-background': bg,
    '--fm-surface': bg,
    '--fm-surface-elevated': mixHex(fg, bg, 0.06),
    '--fm-text': fg,
    '--fm-text-muted': muted,
    '--fm-icon': fg,
    '--fm-icon-hover': fg,
    '--fm-border': mixHex(fg, bg, 0.25),
    '--fm-accent': accent,
    '--fm-on-accent': onAccent,
    '--fm-focus-ring': accent,
    '--fm-hover': mixHex(fg, bg, 0.1),
    '--fm-selection': selection,
    '--fm-selection-inactive': mixHex(fg, bg, 0.12),
    '--fm-editor-selection': selection,
    '--fm-tab-inactive-background': mixHex(fg, bg, 0.04),
    '--fm-default-folder-icon': warning,
    '--fm-error': ansi(1) ?? builtin('--fm-error'),
    '--fm-warning': warning,
    '--fm-success': ansi(2) ?? builtin('--fm-success'),
    '--fm-selected-row-text': warning,
    '--fm-cursor-row-background': accent,
    '--fm-cursor-row-text': onAccent,
    '--fm-cursor-selected-row-text': onAccent,
    '--fm-search-highlight': builtin('--fm-search-highlight'),
    '--fm-search-highlight-active': builtin('--fm-search-highlight-active'),
    '--fm-search-highlight-text': builtin('--fm-search-highlight-text'),
  };
  const colours = { ...derived, ...given };
  const syntax = Object.fromEntries(
    SYNTAX_TOKENS.map((token) => {
      const index = SYNTAX_FROM_ANSI[token];
      const fromAnsi = index === undefined ? fg : (ansi(index) ?? template.syntax[token] ?? fg);
      return [token, scheme.syntax[token] ?? fromAnsi];
    }),
  );
  const guessed = [
    ...EDITABLE_COLOUR_TOKENS.filter((token) => given[token] === undefined).map((token) =>
      token.replace('--fm-', ''),
    ),
    ...SYNTAX_TOKENS.filter((token) => scheme.syntax[token] === undefined),
    ...(scheme.cursor === undefined ? ['cursor'] : []),
    ...(scheme.selection === undefined ? ['terminal selection'] : []),
    ...ANSI_NAMES.filter((_, index) => scheme.ansi[index] === undefined),
  ];
  return {
    theme: {
      ...template,
      colours,
      syntax,
      terminal: {
        foreground: fg,
        background: bg,
        cursor: scheme.cursor ?? accent,
        selection,
        ansi: ANSI_NAMES.map(
          (_, index) => scheme.ansi[index] ?? template.terminal.ansi[index] ?? fg,
        ),
      },
    },
    guessed,
  };
}
