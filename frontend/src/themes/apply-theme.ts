import { ThemeManager } from 'mithril-materialized';
import { publishActiveTheme } from './active-theme';
import { iconFillPaletteFor, setIconFillPalette } from './icon-fill';
import { applyThemeDefinition, resolveTheme, THEMES, type ThemeSetting } from './theme-registry';

/**
 * Paints the theme chosen in settings. Named themes keep `data-theme` on their base (light or
 * dark) so existing `[data-theme]` rules and Materialized controls still resolve correctly.
 * Call after every change of setting and whenever the system preference changes.
 */
export function applyActiveTheme(setting: ThemeSetting): void {
  ThemeManager.setTheme(setting === 'auto' ? 'auto' : THEMES[setting].base);
  const systemPrefersDark = window.matchMedia?.('(prefers-color-scheme: dark)').matches ?? false;
  const definition = resolveTheme(setting, systemPrefersDark);
  applyThemeDefinition(definition);
  setIconFillPalette(iconFillPaletteFor(definition.colours));
  publishActiveTheme(definition);
}
