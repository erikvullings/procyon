import { ThemeManager } from 'mithril-materialized';
import { publishActiveTheme } from './active-theme';
import { resolveAppearance, type ThemeSettings } from './custom-theme';
import { iconFillPaletteFor, setIconFillPalette } from './icon-fill';
import { applyThemeDefinition, type ThemeSetting } from './theme-registry';

/**
 * Paints the theme chosen in settings. Named themes keep `data-theme` on their base (light or
 * dark) so existing `[data-theme]` rules and Materialized controls still resolve correctly.
 * Call after every change of setting and whenever the system preference changes.
 */
export function applyActiveTheme(setting: ThemeSetting, themes?: ThemeSettings): void {
  const systemPrefersDark = window.matchMedia?.('(prefers-color-scheme: dark)').matches ?? false;
  const definition = resolveAppearance(setting, themes, systemPrefersDark);
  // A custom theme always has a fixed base; only `auto` may keep following the system.
  const followsSystem =
    setting === 'auto' && definition.id === (systemPrefersDark ? 'dark' : 'light');
  ThemeManager.setTheme(followsSystem ? 'auto' : definition.base);
  applyThemeDefinition(definition);
  setIconFillPalette(iconFillPaletteFor(definition.colours));
  publishActiveTheme(definition);
}
