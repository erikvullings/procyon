/** VS Code colour themes: the `colors` map and TextMate `tokenColors`. */
import { normaliseColour } from '../colour-values';
import type { EditableColourToken } from '../custom-theme';
import { ANSI_NAMES, SYNTAX_TOKENS, type SyntaxToken } from '../syntax-tokens';
import { isRecord } from './jsonc';
import type { SchemeColours } from './types';

/** The first key a theme defines wins. */
const COLOUR_KEYS: Partial<Record<EditableColourToken, readonly string[]>> = {
  '--fm-background': ['sideBar.background', 'editor.background'],
  '--fm-surface': ['editor.background'],
  '--fm-surface-elevated': ['editorWidget.background', 'dropdown.background'],
  '--fm-text': ['editor.foreground', 'foreground'],
  '--fm-text-muted': ['descriptionForeground', 'editorLineNumber.foreground'],
  '--fm-icon': ['icon.foreground'],
  '--fm-border': ['panel.border', 'sideBar.border', 'contrastBorder'],
  '--fm-accent': ['textLink.foreground', 'button.background', 'focusBorder'],
  '--fm-on-accent': ['button.foreground'],
  '--fm-focus-ring': ['focusBorder'],
  '--fm-hover': ['list.hoverBackground'],
  '--fm-selection': ['list.activeSelectionBackground', 'editor.selectionBackground'],
  '--fm-selection-inactive': ['list.inactiveSelectionBackground'],
  '--fm-editor-selection': ['editor.selectionBackground'],
  '--fm-tab-inactive-background': ['tab.inactiveBackground'],
  '--fm-error': ['editorError.foreground', 'errorForeground'],
  '--fm-warning': ['editorWarning.foreground', 'list.warningForeground'],
  '--fm-success': ['gitDecoration.addedResourceForeground', 'testing.iconPassed'],
  '--fm-search-highlight': ['editor.findMatchHighlightBackground'],
  '--fm-search-highlight-active': ['editor.findMatchBackground'],
};

/** TextMate scopes per token, most telling first. */
const SCOPES: Readonly<Record<SyntaxToken, readonly string[]>> = {
  keyword: ['keyword', 'storage.type', 'storage'],
  type: ['entity.name.type', 'support.type', 'entity.name.class', 'support.class'],
  function: ['entity.name.function', 'support.function'],
  variable: ['variable'],
  property: ['variable.other.property', 'support.type.property-name'],
  string: ['string'],
  number: ['constant.numeric'],
  constant: ['constant.language', 'constant', 'variable.other.constant'],
  comment: ['comment'],
  operator: ['keyword.operator'],
  tag: ['entity.name.tag'],
  attribute: ['entity.other.attribute-name'],
  heading: ['markup.heading', 'entity.name.section'],
  link: ['markup.underline.link', 'string.other.link'],
  regexp: ['string.regexp'],
  meta: ['meta.preprocessor', 'meta.decorator', 'punctuation.definition.decorator'],
  invalid: ['invalid'],
};

interface Rule {
  readonly selector: string;
  readonly colour: string;
}

function rulesOf(tokenColors: unknown, background: string): Rule[] {
  if (!Array.isArray(tokenColors)) return [];
  return tokenColors.flatMap((entry: unknown) => {
    if (!isRecord(entry) || !isRecord(entry.settings)) return [];
    const colour = normaliseColour(entry.settings.foreground, background);
    if (colour === undefined) return [];
    const scopes = Array.isArray(entry.scope)
      ? entry.scope
      : typeof entry.scope === 'string'
        ? entry.scope.split(',')
        : [];
    return scopes.flatMap((scope: unknown) =>
      typeof scope === 'string' ? [{ selector: scope.trim(), colour }] : [],
    );
  });
}

/**
 * The colour a scope gets: the longest selector that is the scope or an ancestor of it, else any
 * narrower selector. Later rules win ties, as in VS Code.
 */
function colourFor(rules: readonly Rule[], scope: string): string | undefined {
  let best: Rule | undefined;
  for (const rule of rules) {
    if (scope !== rule.selector && !scope.startsWith(`${rule.selector}.`)) continue;
    if (best === undefined || rule.selector.length >= best.selector.length) best = rule;
  }
  return (best ?? rules.findLast((rule) => rule.selector.startsWith(`${scope}.`)))?.colour;
}

export function readVsCodeTheme(theme: Record<string, unknown>): SchemeColours {
  const map = isRecord(theme.colors) ? theme.colors : {};
  const background = normaliseColour(map['editor.background']) ?? '#000000';
  const pick = (keys: readonly string[]) => {
    for (const key of keys) {
      const colour = normaliseColour(map[key], background);
      if (colour !== undefined) return colour;
    }
    return undefined;
  };
  const colours: Partial<Record<EditableColourToken, string>> = {};
  for (const [token, keys] of Object.entries(COLOUR_KEYS)) {
    const colour = pick(keys);
    if (colour !== undefined) colours[token as EditableColourToken] = colour;
  }
  const syntax: Partial<Record<SyntaxToken, string>> = {};
  const rules = rulesOf(theme.tokenColors, background);
  for (const token of SYNTAX_TOKENS) {
    for (const scope of SCOPES[token]) {
      const colour = colourFor(rules, scope);
      if (colour === undefined) continue;
      syntax[token] = colour;
      break;
    }
  }
  const cursor = pick(['terminalCursor.foreground', 'editorCursor.foreground']);
  const selection = pick(['terminal.selectionBackground', 'editor.selectionBackground']);
  return {
    ...(typeof theme.name === 'string' ? { name: theme.name } : {}),
    colours,
    syntax,
    ...(cursor === undefined ? {} : { cursor }),
    ...(selection === undefined ? {} : { selection }),
    ansi: ANSI_NAMES.map((name) =>
      pick([`terminal.ansi${name.charAt(0).toUpperCase()}${name.slice(1)}`]),
    ),
  };
}
