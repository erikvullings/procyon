/**
 * A person's own theme: a built-in one with colours overridden. Every stored value is checked
 * before use, so a hand-edited or imported theme can at worst keep the built-in colour.
 */
import { normaliseColour } from './colour-values';
import { ANSI_NAMES, type AnsiColours, SYNTAX_TOKENS, type SyntaxPalette } from './syntax-tokens';
import {
  type ColourToken,
  resolveTheme,
  THEMES,
  type ThemeDefinition,
  type ThemeSetting,
} from './theme-registry';

/** Interface colours the theme editor offers; the rest follow from these or the base theme. */
export const EDITABLE_COLOUR_TOKENS = [
  '--fm-background',
  '--fm-surface',
  '--fm-surface-elevated',
  '--fm-text',
  '--fm-text-muted',
  '--fm-icon',
  '--fm-icon-hover',
  '--fm-border',
  '--fm-accent',
  '--fm-on-accent',
  '--fm-focus-ring',
  '--fm-hover',
  '--fm-selection',
  '--fm-selection-inactive',
  '--fm-editor-selection',
  '--fm-tab-inactive-background',
  '--fm-default-folder-icon',
  '--fm-error',
  '--fm-warning',
  '--fm-success',
  '--fm-selected-row-text',
  '--fm-cursor-row-background',
  '--fm-cursor-row-text',
  '--fm-cursor-selected-row-text',
  '--fm-search-highlight',
  '--fm-search-highlight-active',
  '--fm-search-highlight-text',
] as const satisfies readonly ColourToken[];

export type EditableColourToken = (typeof EDITABLE_COLOUR_TOKENS)[number];

export interface CustomTerminalColours {
  readonly foreground: string;
  readonly background: string;
  readonly cursor: string;
  readonly selection: string;
  readonly ansi: readonly string[];
}

export interface CustomTheme {
  readonly id: string;
  readonly name: string;
  /** Supplies every colour not overridden. */
  readonly basedOn: ThemeSetting;
  readonly colours: Readonly<Record<string, string>>;
  readonly syntax: Readonly<Record<string, string>>;
  readonly terminal: CustomTerminalColours;
}

export interface ThemeSettings {
  readonly custom: readonly CustomTheme[];
  readonly activeCustomId?: string | null;
}

/** Most custom themes the settings keep; the backend drops any past it. */
export const MAX_CUSTOM_THEMES = 64;

export const NO_CUSTOM_THEMES: ThemeSettings = { custom: [] };

function builtin(setting: ThemeSetting): ThemeDefinition {
  return setting === 'auto' ? THEMES.light : (THEMES[setting] ?? THEMES.light);
}

/** A theme's colour as `#rrggbb`, following `var(--fm-…)` references. */
function resolvedColour(theme: ThemeDefinition, token: ColourToken): string {
  const value = theme.colours[token];
  const reference = /^var\((--fm-[\w-]+)\)$/.exec(value)?.[1] as ColourToken | undefined;
  return reference === undefined
    ? (normaliseColour(value) ?? '#000000')
    : resolvedColour(theme, reference);
}

/** An editable copy of a built-in theme. */
export function copyTheme(source: ThemeDefinition, id: string, name: string): CustomTheme {
  return {
    id,
    name,
    basedOn: source.id as ThemeSetting,
    colours: Object.fromEntries(
      EDITABLE_COLOUR_TOKENS.map((token) => [token, resolvedColour(source, token)]),
    ),
    syntax: { ...source.syntax },
    terminal: { ...source.terminal, ansi: [...source.terminal.ansi] },
  };
}

export function definitionFromCustom(custom: CustomTheme): ThemeDefinition {
  const base = builtin(custom.basedOn);
  const override = (value: unknown, fallback: string) => normaliseColour(value) ?? fallback;
  const colours: Record<ColourToken, string> = { ...base.colours };
  for (const token of EDITABLE_COLOUR_TOKENS) {
    colours[token] = override(custom.colours[token], colours[token]);
  }
  // Named themes write these two out; keep them following the overridden colour.
  colours['--fm-surface-muted'] = 'var(--fm-hover)';
  colours['--fm-text-secondary'] = 'var(--fm-text-muted)';
  const syntax = Object.fromEntries(
    SYNTAX_TOKENS.map((token) => [token, override(custom.syntax[token], base.syntax[token])]),
  ) as SyntaxPalette;
  const { terminal } = custom;
  return {
    ...base,
    id: `custom:${custom.id}`,
    name: custom.name,
    colours,
    syntax,
    terminal: {
      foreground: override(terminal.foreground, base.terminal.foreground),
      background: override(terminal.background, base.terminal.background),
      cursor: override(terminal.cursor, base.terminal.cursor),
      selection: override(terminal.selection, base.terminal.selection),
      ansi: ANSI_NAMES.map((_, index) =>
        override(terminal.ansi[index], base.terminal.ansi[index] ?? '#000000'),
      ) as unknown as AnsiColours,
    },
  };
}

export function activeCustomTheme(themes: ThemeSettings | undefined): CustomTheme | undefined {
  return themes?.custom.find((theme) => theme.id === themes.activeCustomId);
}

/** The theme to paint: the chosen custom theme, else the built-in setting. */
export function resolveAppearance(
  setting: ThemeSetting,
  themes: ThemeSettings | undefined,
  systemPrefersDark: boolean,
): ThemeDefinition {
  const custom = activeCustomTheme(themes);
  return custom === undefined
    ? resolveTheme(setting, systemPrefersDark)
    : definitionFromCustom(custom);
}
