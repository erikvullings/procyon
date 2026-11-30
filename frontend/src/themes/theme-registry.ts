/**
 * Typed theme registry: the single source of truth for theme-dependent colours.
 *
 * Each theme is a complete, compile-checked token map. `applyThemeDefinition` writes the map as
 * inline custom properties on the document root, which beats every stylesheet rule and makes
 * the mithril-materialized `--mm-*` mapping independent of its own `prefers-color-scheme` block.
 * Non-colour tokens (type, spacing, radii, metrics) stay in `theme.css`.
 */

/** Themes selectable today. Adding a named theme means adding an entry here. */
export type ThemeId = 'light' | 'dark';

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
  '--fm-viewer-active-control': '#ffffff',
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
  '--fm-pane-breadcrumb-background': 'var(--fm-background)',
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

/** Every theme-dependent colour token. A theme that omits one fails to compile. */
export type ColourToken = keyof typeof LIGHT_COLOURS;

/** mithril-materialized variables the application maps onto its own tokens. */
export type MaterializedVariable = `--mm-${string}`;

export interface ThemeDefinition {
  readonly id: ThemeId;
  /** Value for the document's `color-scheme`, which drives native form controls and scrollbars. */
  readonly base: 'light' | 'dark';
  readonly colours: Readonly<Record<ColourToken, string>>;
  readonly materialized: Readonly<Record<MaterializedVariable, string>>;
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

const LIGHT: ThemeDefinition = {
  id: 'light',
  base: 'light',
  colours: LIGHT_COLOURS,
  materialized: MATERIALIZED_BASE,
};

const DARK: ThemeDefinition = {
  id: 'dark',
  base: 'dark',
  colours: {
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
  },
  materialized: {
    ...MATERIALIZED_BASE,
    '--mm-button-text': 'var(--fm-background)',
  },
};

export const THEMES: Readonly<Record<ThemeId, ThemeDefinition>> = { light: LIGHT, dark: DARK };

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
