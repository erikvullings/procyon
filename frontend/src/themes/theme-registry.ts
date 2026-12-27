/**
 * Typed theme registry: the single source of truth for theme-dependent colours.
 *
 * Each theme is a complete, compile-checked token map. `applyThemeDefinition` writes the map as
 * inline custom properties on the document root, which beats every stylesheet rule and makes
 * the mithril-materialized `--mm-*` mapping independent of its own `prefers-color-scheme` block.
 * Non-colour tokens (type, spacing, radii, metrics) stay in `theme.css`.
 *
 * `light` and `dark` are written out in full. Named palettes (Claude Code, Solarized, ...) are
 * described by a small `Palette` and expanded by `paletteColours`, so adding a theme means
 * choosing about two dozen colours rather than sixty tokens. Syntax and terminal colours come
 * from `builtin-palettes.ts`.
 */

import {
  type BuiltinPalette,
  CLAUDE_CODE_PALETTE,
  DARK_PALETTE,
  DRACULA_PALETTE,
  GRUVBOX_DARK_PALETTE,
  HIGH_CONTRAST_DARK_PALETTE,
  HIGH_CONTRAST_LIGHT_PALETTE,
  LIGHT_PALETTE,
  NORD_PALETTE,
  SOLARIZED_DARK_PALETTE,
  SOLARIZED_LIGHT_PALETTE,
} from './builtin-palettes';
import type { SyntaxPalette, TerminalPalette } from './syntax-tokens';

/** Ids are the serialized settings values; they match the Rust `Theme` serde names. */
export const THEME_IDS = [
  'light',
  'dark',
  'claudeCode',
  'solarizedLight',
  'solarizedDark',
  'dracula',
  'nord',
  'gruvboxDark',
  'highContrastLight',
  'highContrastDark',
] as const;

export type ThemeId = (typeof THEME_IDS)[number];

/** The value stored in settings: follow the system, or one named theme. */
export type ThemeSetting = 'auto' | ThemeId;

const LIGHT_COLOURS = {
  '--fm-background': '#f4f6f8',
  '--fm-surface': '#ffffff',
  '--fm-surface-elevated': '#ffffff',
  '--fm-surface-muted': 'var(--fm-hover)',
  '--fm-text': '#344054',
  '--fm-text-muted': '#667085',
  '--fm-text-secondary': 'var(--fm-text-muted)',
  '--fm-icon': '#475467',
  '--fm-icon-hover': '#101828',
  '--fm-focus-ring': '#075ea8',
  '--fm-border': '#c8ced8',
  '--fm-accent': '#075ea8',
  '--fm-on-accent': '#ffffff',
  '--fm-default-folder-icon': '#946112',
  '--fm-selection': '#c9e2ff',
  '--fm-editor-selection': '#edf6ff',
  '--fm-selection-inactive': '#e2e8f0',
  '--fm-tab-inactive-background': 'var(--fm-background)',
  '--fm-search-highlight': '#ffe066',
  '--fm-search-highlight-active': '#ffb000',
  '--fm-search-highlight-text': '#111827',
  '--fm-hover': '#e9eef4',
  '--fm-error': '#b42318',
  '--fm-error-surface': 'color-mix(in srgb, var(--fm-error) 8%, transparent)',
  '--fm-warning': '#8a4b08',
  '--fm-warning-subtle': 'color-mix(in srgb, var(--fm-warning) 10%, transparent)',
  '--fm-success': '#18723c',
  '--fm-selected-row-text': '#b45309',
  '--fm-cursor-row-background': '#285fa8',
  '--fm-cursor-row-text': '#ffffff',
  '--fm-cursor-selected-row-text': '#fde68a',
  '--fm-pane-breadcrumb-background': 'var(--fm-surface-elevated)',
  '--fm-directory-row-base': 'transparent',
  '--fm-directory-row-highlight': 'transparent',
  '--fm-shadow': '0 8px 24px rgb(23 32 51 / 16%)',
  '--fm-scrim': 'rgb(0 0 0 / 32%)',
  '--fm-scrim-strong': 'rgb(0 0 0 / 35%)',
  '--fm-shadow-side': '4px 0 18px rgb(0 0 0 / 28%)',
  '--fm-disk-usage-video': '#f28038',
  '--fm-disk-usage-image': '#c47ee8',
  '--fm-disk-usage-audio': '#60c470',
  '--fm-disk-usage-archive': '#f0ba44',
  '--fm-disk-usage-binary': '#5c92ec',
  '--fm-disk-usage-code': '#48beb0',
  '--fm-disk-usage-document': '#8caade',
  '--fm-disk-usage-database': '#e86e66',
  '--fm-disk-usage-system': '#c4b092',
  '--fm-disk-usage-other': '#aaa296',
  '--fm-disk-usage-directory': '#ced2d6',
  '--fm-disk-usage-strip': '#26262b',
  '--fm-disk-usage-label': '#ffffff',
  '--fm-disk-usage-highlight': '#ffffff',
} as const satisfies Readonly<Record<`--fm-${string}`, string>>;

/** Every theme-dependent colour token. A theme missing one fails to compile. */
export type ColourToken = keyof typeof LIGHT_COLOURS;

/** mithril-materialized variables the application maps onto its own tokens. */
export type MaterializedVariable = `--mm-${string}`;

export type ThemeBase = 'light' | 'dark';

export interface ThemeDefinition {
  /** A `ThemeId` for built-ins, `custom:…` for a person's own theme. */
  readonly id: string;
  /** Human-readable name shown in the settings picker. */
  readonly name: string;
  /** Light or dark: drives `color-scheme`, the `data-theme` attribute and `resolvedTheme()`. */
  readonly base: ThemeBase;
  readonly colours: Readonly<Record<ColourToken, string>>;
  readonly materialized: Readonly<Record<MaterializedVariable, string>>;
  readonly syntax: SyntaxPalette;
  readonly terminal: TerminalPalette;
}

/** Colours that do not change with the theme (brand swatches and categorical palettes). */
export const FIXED_COLOURS = {
  '--fm-finder-tag-red': '#fc3b32',
  '--fm-finder-tag-orange': '#ff9d0a',
  '--fm-finder-tag-yellow': '#ffcc00',
  '--fm-finder-tag-green': '#67cc57',
  '--fm-finder-tag-blue': '#5596f6',
  '--fm-finder-tag-purple': '#b767cc',
  '--fm-finder-tag-gray': '#a1a1a1',
  // Extra colours only Procyon's own tags offer (Finder has seven).
  '--fm-tag-pink': '#ff6fae',
  '--fm-tag-teal': '#2bb7a9',
  '--fm-tag-brown': '#a2754a',
  '--fm-tag-indigo': '#5e5ce6',
  '--fm-window-close-hover': '#c42b1c',
  // Okabe-Ito, colour-blind safe, for the corpus themes map.
  '--fm-theme-0': '#0072b2',
  '--fm-theme-1': '#d55e00',
  '--fm-theme-2': '#009e73',
  '--fm-theme-3': '#cc79a7',
  '--fm-theme-4': '#e69f00',
  '--fm-theme-5': '#56b4e9',
  '--fm-theme-6': '#c9bc1f',
  '--fm-theme-7': '#7a5195',
  '--fm-theme-none': '#8a8f98',
} as const satisfies Readonly<Record<`--fm-${string}`, string>>;

/** The materialized mapping shared by every theme; a theme overrides individual entries. */
const MATERIALIZED_BASE = {
  '--mm-primary-color': 'var(--fm-accent)',
  '--mm-primary-color-light': 'var(--fm-selection)',
  '--mm-primary-color-dark': 'var(--fm-accent)',
  '--mm-background-color': 'var(--fm-background)',
  '--mm-surface-color': 'var(--fm-surface)',
  '--mm-card-background': 'var(--fm-surface-elevated)',
  '--mm-modal-background': 'var(--fm-surface-elevated)',
  '--mm-input-background': 'var(--fm-surface)',
  '--mm-text-primary': 'var(--fm-text)',
  '--mm-text-secondary': 'var(--fm-text-muted)',
  '--mm-border-color': 'var(--fm-border)',
  '--mm-divider-color': 'var(--fm-border)',
  '--mm-input-border': 'var(--fm-border)',
  '--mm-input-border-focus': 'var(--fm-accent)',
  '--mm-input-text': 'var(--fm-text)',
  '--mm-button-background': 'var(--fm-accent)',
  '--mm-button-text': 'var(--fm-surface)',
  '--mm-button-flat-text': 'var(--fm-accent)',
  '--mm-dropdown-hover': 'var(--fm-hover)',
  '--mm-dropdown-focus': 'var(--fm-selection-inactive)',
  '--mm-dropdown-selected': 'var(--fm-selection)',
  '--mm-row-hover': 'var(--fm-hover)',
  '--mm-error-color': 'var(--fm-error)',
} as const satisfies Readonly<Record<MaterializedVariable, string>>;

/** Dark bases put the page background on accent buttons; light bases keep the surface. */
function materializedFor(base: ThemeBase): Readonly<Record<MaterializedVariable, string>> {
  return base === 'dark'
    ? { ...MATERIALIZED_BASE, '--mm-button-text': 'var(--fm-background)' }
    : MATERIALIZED_BASE;
}

/**
 * The small set of colours a named palette chooses. Everything else in `ColourToken` is derived
 * by `paletteColours`, so every named theme stays structurally complete.
 */
export interface Palette {
  readonly base: ThemeBase;
  readonly background: string;
  readonly surface: string;
  readonly raised: string;
  readonly hover: string;
  readonly text: string;
  readonly muted: string;
  readonly border: string;
  readonly accent: string;
  readonly onAccent: string;
  readonly error: string;
  readonly warning: string;
  readonly success: string;
  readonly selectedRowText: string;
  readonly selection: string;
  readonly selectionInactive: string;
  readonly editorSelection: string;
  readonly cursorBackground: string;
  readonly cursorText: string;
  /** Marked-row name under the cursor; must contrast with `cursorBackground`. */
  readonly cursorSelectedText: string;
  readonly folder: string;
  readonly highlight: string;
  readonly highlightActive: string;
  readonly onHighlight: string;
  /** Colour alone (e.g. `rgb(0 0 0 / 40%)`) used for drop shadows and overlays. */
  readonly shadowColour: string;
  readonly scrim: string;
  /** Video, image, audio, archive, binary, code, document, database, system, other, directory, strip. */
  readonly disk: readonly [
    string,
    string,
    string,
    string,
    string,
    string,
    string,
    string,
    string,
    string,
    string,
    string,
  ];
}

/** Expands a palette into the full token map. The return type makes omissions a compile error. */
export function paletteColours(p: Palette): Readonly<Record<ColourToken, string>> {
  const [
    video,
    image,
    audio,
    archive,
    binary,
    code,
    document,
    database,
    system,
    other,
    directory,
    strip,
  ] = p.disk;
  return {
    '--fm-background': p.background,
    '--fm-surface': p.surface,
    '--fm-surface-elevated': p.raised,
    '--fm-surface-muted': p.hover,
    '--fm-text': p.text,
    '--fm-text-muted': p.muted,
    '--fm-text-secondary': p.muted,
    '--fm-icon': p.text,
    '--fm-icon-hover': p.text,
    '--fm-focus-ring': p.accent,
    '--fm-border': p.border,
    '--fm-accent': p.accent,
    '--fm-on-accent': p.onAccent,
    '--fm-default-folder-icon': p.folder,
    '--fm-selection': p.selection,
    '--fm-editor-selection': p.editorSelection,
    '--fm-selection-inactive': p.selectionInactive,
    '--fm-tab-inactive-background': p.background,
    '--fm-search-highlight': p.highlight,
    '--fm-search-highlight-active': p.highlightActive,
    '--fm-search-highlight-text': p.onHighlight,
    '--fm-hover': p.hover,
    '--fm-error': p.error,
    '--fm-error-surface': `color-mix(in srgb, var(--fm-error) 10%, transparent)`,
    '--fm-warning': p.warning,
    '--fm-warning-subtle': `color-mix(in srgb, var(--fm-warning) 10%, transparent)`,
    '--fm-success': p.success,
    '--fm-selected-row-text': p.selectedRowText,
    '--fm-cursor-row-background': p.cursorBackground,
    '--fm-cursor-row-text': p.cursorText,
    '--fm-cursor-selected-row-text': p.cursorSelectedText,
    '--fm-pane-breadcrumb-background': 'var(--fm-surface-elevated)',
    '--fm-directory-row-base': 'transparent',
    '--fm-directory-row-highlight': 'transparent',
    '--fm-shadow': `0 8px 24px ${p.shadowColour}`,
    '--fm-scrim': p.scrim,
    '--fm-scrim-strong': p.scrim,
    '--fm-shadow-side': `4px 0 18px ${p.shadowColour}`,
    '--fm-disk-usage-video': video,
    '--fm-disk-usage-image': image,
    '--fm-disk-usage-audio': audio,
    '--fm-disk-usage-archive': archive,
    '--fm-disk-usage-binary': binary,
    '--fm-disk-usage-code': code,
    '--fm-disk-usage-document': document,
    '--fm-disk-usage-database': database,
    '--fm-disk-usage-system': system,
    '--fm-disk-usage-other': other,
    '--fm-disk-usage-directory': directory,
    '--fm-disk-usage-strip': strip,
    '--fm-disk-usage-label': p.onAccent,
    '--fm-disk-usage-highlight': p.onAccent,
  };
}

/** Terminal colours sit in the app's surface, so foreground and background follow its tokens. */
function terminalFor(
  colours: Readonly<Record<ColourToken, string>>,
  palette: BuiltinPalette,
): TerminalPalette {
  return {
    foreground: colours['--fm-text'],
    background: colours['--fm-surface'],
    ...palette.terminal,
  };
}

function theme(
  id: ThemeId,
  name: string,
  base: ThemeBase,
  colours: Readonly<Record<ColourToken, string>>,
  palette: BuiltinPalette,
): ThemeDefinition {
  return {
    id,
    name,
    base,
    colours,
    materialized: materializedFor(base),
    syntax: palette.syntax,
    terminal: terminalFor(colours, palette),
  };
}

const DARK_COLOURS: Readonly<Record<ColourToken, string>> = {
  ...LIGHT_COLOURS,
  '--fm-background': '#11151a',
  '--fm-surface': '#1b2129',
  '--fm-surface-elevated': '#252d38',
  '--fm-text': '#d3dae3',
  '--fm-text-muted': '#98a3b0',
  '--fm-icon': '#c4cbd5',
  '--fm-icon-hover': '#f5f7fa',
  '--fm-focus-ring': '#79b8ff',
  '--fm-border': '#485463',
  '--fm-accent': '#79b8ff',
  '--fm-on-accent': '#11151a',
  '--fm-default-folder-icon': '#e5b864',
  '--fm-selection': '#244f78',
  '--fm-editor-selection': '#203851',
  '--fm-selection-inactive': '#343e4b',
  '--fm-tab-inactive-background': '#1d2026',
  '--fm-hover': '#29333f',
  '--fm-error': '#ff8a80',
  '--fm-warning': '#ffc46b',
  '--fm-success': '#72d69a',
  '--fm-selected-row-text': '#fbbf24',
  '--fm-cursor-row-background': '#285fa8',
  '--fm-cursor-selected-row-text': '#fde68a',
  '--fm-shadow': '0 8px 24px rgb(0 0 0 / 45%)',
  '--fm-directory-row-base': '#21252d',
  '--fm-directory-row-highlight': '#232730',
  '--fm-disk-usage-video': '#d8703a',
  '--fm-disk-usage-image': '#aa6fcc',
  '--fm-disk-usage-audio': '#52a862',
  '--fm-disk-usage-archive': '#d2a23e',
  '--fm-disk-usage-binary': '#4f7fcf',
  '--fm-disk-usage-code': '#3fa597',
  '--fm-disk-usage-document': '#7892c2',
  '--fm-disk-usage-database': '#c95f58',
  '--fm-disk-usage-system': '#a8977e',
  '--fm-disk-usage-other': '#8f897f',
  '--fm-disk-usage-directory': '#9ea3a8',
  '--fm-disk-usage-strip': '#1b1b1f',
};

const LIGHT = theme('light', 'Light', 'light', LIGHT_COLOURS, LIGHT_PALETTE);
const DARK = theme('dark', 'Dark', 'dark', DARK_COLOURS, DARK_PALETTE);

/**
 * Named palettes. Values are hand-picked from each scheme's published colours and tuned so text
 * clears WCAG AA on surfaces and selections (checked by theme.test.ts). Claude Code's palette is
 * an approximation of its warm terminal look, not an extracted copy.
 */
const NAMED_PALETTES: Readonly<
  Record<Exclude<ThemeId, 'light' | 'dark'>, [string, Palette, BuiltinPalette]>
> = {
  claudeCode: [
    'Claude Code',
    {
      base: 'dark',
      background: '#1d1b19',
      surface: '#252320',
      raised: '#2e2b27',
      hover: '#33302b',
      text: '#ebe6df',
      muted: '#aaa196',
      border: '#4a443d',
      accent: '#e08a64',
      onAccent: '#1d1b19',
      error: '#f08a7a',
      warning: '#f0c25c',
      success: '#8ad09a',
      selectedRowText: '#f5c99c',
      selection: '#4a3a2e',
      selectionInactive: '#3a332c',
      editorSelection: '#3d3128',
      cursorBackground: '#e08a64',
      cursorText: '#1d1b19',
      cursorSelectedText: '#1d1b19',
      folder: '#e6b070',
      highlight: '#d9a441',
      highlightActive: '#f0b429',
      onHighlight: '#1d1b19',
      shadowColour: 'rgb(0 0 0 / 45%)',
      scrim: 'rgb(0 0 0 / 40%)',
      disk: [
        '#e08a64',
        '#c792ea',
        '#7bc47f',
        '#e6b070',
        '#6fa8dc',
        '#5fc4b0',
        '#9aa9d6',
        '#e0736b',
        '#c9b49a',
        '#a59d93',
        '#b8b1a6',
        '#2a2723',
      ],
    },
    CLAUDE_CODE_PALETTE,
  ],
  solarizedLight: [
    'Solarized Light',
    {
      base: 'light',
      background: '#fdf6e3',
      surface: '#fdf6e3',
      raised: '#eee8d5',
      hover: '#eee8d5',
      text: '#4d6269',
      muted: '#485d64',
      border: '#c9c2aa',
      accent: '#185d91',
      onAccent: '#fdf6e3',
      error: '#b3261e',
      warning: '#7a5600',
      success: '#4f6300',
      selectedRowText: '#8a4a00',
      selection: '#d9e6e6',
      selectionInactive: '#e8e2cc',
      editorSelection: '#eee8d5',
      cursorBackground: '#1f6fa8',
      cursorText: '#fdf6e3',
      cursorSelectedText: '#fdf6e3',
      folder: '#8a6200',
      highlight: '#f5d76e',
      highlightActive: '#e8a317',
      onHighlight: '#073642',
      shadowColour: 'rgb(88 110 117 / 22%)',
      scrim: 'rgb(0 43 54 / 30%)',
      disk: [
        '#cb4b16',
        '#d33682',
        '#4f6300',
        '#b58900',
        '#268bd2',
        '#2aa198',
        '#6c71c4',
        '#a04030',
        '#8a7a5a',
        '#93a1a1',
        '#586e75',
        '#c9c2aa',
      ],
    },
    SOLARIZED_LIGHT_PALETTE,
  ],
  solarizedDark: [
    'Solarized Dark',
    {
      base: 'dark',
      background: '#002b36',
      surface: '#073642',
      raised: '#0b4352',
      hover: '#0d4a58',
      text: '#eee8d5',
      muted: '#b8c8ca',
      border: '#2c5661',
      accent: '#8cc4f0',
      onAccent: '#002b36',
      error: '#ff9d94',
      warning: '#e5b567',
      success: '#b8c93a',
      selectedRowText: '#f5c15c',
      selection: '#124f5f',
      selectionInactive: '#0a3d4b',
      editorSelection: '#0e4a5a',
      cursorBackground: '#2aa198',
      cursorText: '#002b36',
      cursorSelectedText: '#002b36',
      folder: '#d9b35a',
      highlight: '#b58900',
      highlightActive: '#cb8f00',
      onHighlight: '#002b36',
      shadowColour: 'rgb(0 20 26 / 55%)',
      scrim: 'rgb(0 20 26 / 45%)',
      disk: [
        '#cb4b16',
        '#d33682',
        '#859900',
        '#b58900',
        '#268bd2',
        '#2aa198',
        '#6c71c4',
        '#dc322f',
        '#93a1a1',
        '#839496',
        '#a4b5b8',
        '#001f27',
      ],
    },
    SOLARIZED_DARK_PALETTE,
  ],
  dracula: [
    'Dracula',
    {
      base: 'dark',
      background: '#282a36',
      surface: '#21222c',
      raised: '#343746',
      hover: '#3a3d4f',
      text: '#f8f8f2',
      muted: '#bcc5e6',
      border: '#4f5470',
      accent: '#d6b8ff',
      onAccent: '#282a36',
      error: '#ffa0a0',
      warning: '#ffb86c',
      success: '#50fa7b',
      selectedRowText: '#f1fa8c',
      selection: '#44475a',
      selectionInactive: '#383a4a',
      editorSelection: '#44475a',
      cursorBackground: '#bd93f9',
      cursorText: '#282a36',
      cursorSelectedText: '#282a36',
      folder: '#f1fa8c',
      highlight: '#f1fa8c',
      highlightActive: '#ffb86c',
      onHighlight: '#282a36',
      shadowColour: 'rgb(0 0 0 / 50%)',
      scrim: 'rgb(0 0 0 / 40%)',
      disk: [
        '#ffb86c',
        '#ff79c6',
        '#50fa7b',
        '#f1fa8c',
        '#8be9fd',
        '#69d7c4',
        '#bd93f9',
        '#ff6e6e',
        '#c4a7e7',
        '#a7b0d4',
        '#8c95b8',
        '#1d1e27',
      ],
    },
    DRACULA_PALETTE,
  ],
  nord: [
    'Nord',
    {
      base: 'dark',
      background: '#2e3440',
      surface: '#3b4252',
      raised: '#434c5e',
      hover: '#485165',
      text: '#eceff4',
      muted: '#c3cde0',
      border: '#4c566a',
      accent: '#9dd3e0',
      onAccent: '#2e3440',
      error: '#ffadb3',
      warning: '#ebcb8b',
      success: '#b5d29c',
      selectedRowText: '#ebcb8b',
      selection: '#4c566a',
      selectionInactive: '#3f4758',
      editorSelection: '#434c5e',
      cursorBackground: '#81a1c1',
      cursorText: '#2e3440',
      cursorSelectedText: '#2e3440',
      folder: '#ebcb8b',
      highlight: '#ebcb8b',
      highlightActive: '#d9a08c',
      onHighlight: '#2e3440',
      shadowColour: 'rgb(0 0 0 / 40%)',
      scrim: 'rgb(0 0 0 / 35%)',
      disk: [
        '#d08770',
        '#b48ead',
        '#a3be8c',
        '#ebcb8b',
        '#81a1c1',
        '#8fbcbb',
        '#5e81ac',
        '#e88791',
        '#9aa5b8',
        '#7b8497',
        '#b4bfd1',
        '#262b35',
      ],
    },
    NORD_PALETTE,
  ],
  gruvboxDark: [
    'Gruvbox Dark',
    {
      base: 'dark',
      background: '#282828',
      surface: '#32302f',
      raised: '#3c3836',
      hover: '#45403d',
      text: '#ebdbb2',
      muted: '#c9b9a0',
      border: '#5a524c',
      accent: '#fabd2f',
      onAccent: '#282828',
      error: '#ffb0a0',
      warning: '#ffb060',
      success: '#cdd23c',
      selectedRowText: '#fabd2f',
      selection: '#504945',
      selectionInactive: '#3c3836',
      editorSelection: '#504945',
      cursorBackground: '#fabd2f',
      cursorText: '#282828',
      cursorSelectedText: '#282828',
      folder: '#d79921',
      highlight: '#d79921',
      highlightActive: '#fabd2f',
      onHighlight: '#282828',
      shadowColour: 'rgb(0 0 0 / 50%)',
      scrim: 'rgb(0 0 0 / 40%)',
      disk: [
        '#fe8019',
        '#d3869b',
        '#b8bb26',
        '#fabd2f',
        '#83a598',
        '#8ec07c',
        '#458588',
        '#fb4934',
        '#a89984',
        '#928374',
        '#bdae93',
        '#1d2021',
      ],
    },
    GRUVBOX_DARK_PALETTE,
  ],
  highContrastLight: [
    'High Contrast Light',
    {
      base: 'light',
      background: '#ffffff',
      surface: '#ffffff',
      raised: '#ffffff',
      hover: '#e7ecf0',
      text: '#000000',
      muted: '#24292f',
      border: '#20252c',
      accent: '#0349b4',
      onAccent: '#ffffff',
      error: '#a0111f',
      warning: '#4e2c00',
      success: '#024c1a',
      selectedRowText: '#702c00',
      selection: '#b6d4ff',
      selectionInactive: '#e7ecf0',
      editorSelection: '#cfe2ff',
      cursorBackground: '#0349b4',
      cursorText: '#ffffff',
      cursorSelectedText: '#ffe07a',
      folder: '#744500',
      highlight: '#ffd33d',
      highlightActive: '#ffab00',
      onHighlight: '#000000',
      shadowColour: 'rgb(0 0 0 / 30%)',
      scrim: 'rgb(0 0 0 / 50%)',
      disk: [
        '#a04400',
        '#7b2fb5',
        '#046b2a',
        '#7a5200',
        '#0349b4',
        '#00706a',
        '#35498a',
        '#a0111f',
        '#6b5a3a',
        '#555555',
        '#66707b',
        '#1f2328',
      ],
    },
    HIGH_CONTRAST_LIGHT_PALETTE,
  ],
  highContrastDark: [
    'High Contrast Dark',
    {
      base: 'dark',
      background: '#000000',
      surface: '#000000',
      raised: '#0f1318',
      hover: '#262c36',
      text: '#ffffff',
      muted: '#e6eaef',
      border: '#bdc4cc',
      accent: '#71b7ff',
      onAccent: '#000000',
      error: '#ff9492',
      warning: '#f7c843',
      success: '#4ae168',
      selectedRowText: '#ffd866',
      selection: '#1e4a80',
      selectionInactive: '#2d333b',
      editorSelection: '#163861',
      cursorBackground: '#71b7ff',
      cursorText: '#000000',
      cursorSelectedText: '#000000',
      folder: '#f7c843',
      highlight: '#ffd33d',
      highlightActive: '#ffab00',
      onHighlight: '#000000',
      shadowColour: 'rgb(0 0 0 / 70%)',
      scrim: 'rgb(0 0 0 / 65%)',
      disk: [
        '#e07840',
        '#b070d0',
        '#48b060',
        '#d8a838',
        '#5088d8',
        '#40a898',
        '#8098c8',
        '#d06058',
        '#b09c80',
        '#989088',
        '#a8aeb4',
        '#111111',
      ],
    },
    HIGH_CONTRAST_DARK_PALETTE,
  ],
};

export const THEMES: Readonly<Record<ThemeId, ThemeDefinition>> = {
  light: LIGHT,
  dark: DARK,
  ...Object.fromEntries(
    Object.entries(NAMED_PALETTES).map(([id, [name, palette, extra]]) => [
      id,
      theme(id as ThemeId, name, palette.base, paletteColours(palette), extra),
    ]),
  ),
} as Readonly<Record<ThemeId, ThemeDefinition>>;

/** Writes a theme's tokens as inline custom properties on `root`. */
export function applyThemeDefinition(
  theme: ThemeDefinition,
  root: HTMLElement = document.documentElement,
): void {
  root.style.colorScheme = theme.base;
  for (const [name, value] of Object.entries(FIXED_COLOURS)) root.style.setProperty(name, value);
  for (const [name, value] of Object.entries(theme.colours)) root.style.setProperty(name, value);
  for (const [name, value] of Object.entries(theme.materialized)) {
    root.style.setProperty(name, value);
  }
}

/** Resolves a settings value to the theme to paint, following the system for `auto`. */
export function resolveTheme(setting: ThemeSetting, systemPrefersDark: boolean): ThemeDefinition {
  if (setting === 'auto') return THEMES[systemPrefersDark ? 'dark' : 'light'];
  return THEMES[setting];
}
